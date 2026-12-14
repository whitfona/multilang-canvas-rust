use std::time::Instant;

use laravel::http::client;
use laravel::prelude::*;
use laravel::redis::{self, Commands};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::canvas::{env, now_ms, publish};

pub struct Model {
    pub id: &'static str,
    pub label: &'static str,
    pub provider: &'static str,
}

pub const MODELS: [Model; 5] = [
    Model { id: "claude-haiku-5-5", label: "Claude Haiku 5.5", provider: "Anthropic" },
    Model { id: "openai/gpt-6-sol", label: "GPT-6 Sol", provider: "OpenAI" },
    Model { id: "google/gemma-4-31b", label: "Gemma 4", provider: "Google" },
    Model { id: "xai/grok-4-7", label: "Grok 4.7", provider: "xAI" },
    Model { id: "moonshotai/kimi-k3-1-highspeed", label: "Kimi K3.1", provider: "Moonshot" },
];

const INSTRUCTIONS: &str = "You are playing Pictionary at a Laravel meetup. People draw quick sketches together on a shared canvas. \
    Guess what the sketch shows in at most 8 words. If the canvas is empty or only scribbles, say so playfully.";
const QUESTION: &str = "What does this sketch show?";
const PNG_PREFIX: &str = "data:image/png;base64,";
const COOLDOWN_MS: i64 = 4_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GuessRequest {
    client_id: String,
    model: String,
    image: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Guess {
    id: String,
    client_id: String,
    model: &'static str,
    model_label: &'static str,
    provider: &'static str,
    adapter: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    guess: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ms: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    created_at: Option<String>,
}

pub fn models() -> Value {
    MODELS.iter().map(|m| json!({ "id": m.id, "label": m.label, "provider": m.provider })).collect()
}

pub fn gateway_key() -> String {
    env("LARAVEL_CLOUD_MODEL_GATEWAY_API_KEY", "")
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let input = request
        .content()
        .and_then(|body| serde_json::from_slice::<GuessRequest>(body).ok());
    let model = input.as_ref().and_then(|i| MODELS.iter().find(|m| m.id == i.model));
    let (Some(input), Some(model)) = (input, model) else {
        return Ok(message(StatusCode::UNPROCESSABLE_ENTITY, "The guess request is invalid."));
    };
    let Some(image) = input.image.strip_prefix(PNG_PREFIX) else {
        return Ok(message(StatusCode::UNPROCESSABLE_ENTITY, "The guess request is invalid."));
    };
    if input.client_id.is_empty() || input.client_id.len() > 64 || input.image.len() > 1_000_000 {
        return Ok(message(StatusCode::UNPROCESSABLE_ENTITY, "The guess request is invalid."));
    }

    let key = gateway_key();
    if key.is_empty() {
        return Ok(message(StatusCode::SERVICE_UNAVAILABLE, "The Model Gateway isn't attached to this environment."));
    }

    // One guess per window across all three apps, so a busy room can't drain the credits.
    let window = format!("canvas:ai:{}", now_ms() / COOLDOWN_MS);
    let mut redis = redis::default_connection()?;
    if redis.incr(&window, 1).await? > 1 {
        return Ok(message(StatusCode::TOO_MANY_REQUESTS, "Someone just asked the AI. Try again in a few seconds."));
    }
    redis.expire(&window, 10).await?;

    let mut guess = Guess {
        id: laravel::str::uuid().to_string(),
        client_id: input.client_id,
        model: model.id,
        model_label: model.label,
        provider: model.provider,
        adapter: "rust",
        guess: None,
        error: None,
        ms: None,
        created_at: None,
    };
    publish("ai.thinking", &guess).await;

    let started = Instant::now();
    let status = match ask(&key, model.id, image).await {
        Ok(answer) => {
            guess.guess = Some(answer);
            StatusCode::CREATED
        }
        Err(error) => {
            laravel::report(error);
            guess.error = Some(format!("{} didn't answer. Try another model.", model.label));
            StatusCode::BAD_GATEWAY
        }
    };
    guess.ms = Some(started.elapsed().as_millis());
    guess.created_at = Some(laravel::now().timestamp().strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string());
    publish("ai.guessed", &guess).await;

    Ok((status, Json(json!({ "guess": guess }))).into_response())
}

// Claude models speak the Anthropic Messages format; every other model speaks OpenAI Chat Completions.
async fn ask(key: &str, model: &str, image: &str) -> laravel::Result<String> {
    let url = env("LARAVEL_CLOUD_MODEL_GATEWAY_URL", "https://gateway.laravel.cloud");
    let url = url.trim_end_matches('/');

    let text = if model.starts_with("claude-") {
        let response: Value = client::post(format!("{url}/v1/anthropic/v1/messages"))
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .timeout(15.seconds())
            .json(json!({
                "model": model,
                "max_tokens": 400,
                "system": INSTRUCTIONS,
                "messages": [{ "role": "user", "content": [
                    { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": image } },
                    { "type": "text", "text": QUESTION },
                ]}],
            }))
            .ensure_successful()
            .await?
            .json()?;

        response["content"]
            .as_array()
            .and_then(|blocks| blocks.iter().find(|b| b["type"] == "text"))
            .and_then(|b| b["text"].as_str())
            .unwrap_or_default()
            .to_string()
    } else {
        let response: Value = client::post(format!("{url}/v1/openai/v1/chat/completions"))
            .token(key)
            .timeout(15.seconds())
            .json(json!({
                "model": model,
                "max_completion_tokens": 400,
                "messages": [
                    { "role": "system", "content": INSTRUCTIONS },
                    { "role": "user", "content": [
                        { "type": "text", "text": QUESTION },
                        { "type": "image_url", "image_url": { "url": format!("{PNG_PREFIX}{image}") } },
                    ]},
                ],
            }))
            .ensure_successful()
            .await?
            .json()?;

        response["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string()
    };

    let text = text.trim();
    if text.is_empty() {
        return Err(laravel::Error::msg("the model returned an empty answer"));
    }

    Ok(if text.chars().count() > 120 { format!("{}...", text.chars().take(117).collect::<String>()) } else { text.to_string() })
}

fn message(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "message": message }))).into_response()
}
