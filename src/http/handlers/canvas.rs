use std::time::{SystemTime, UNIX_EPOCH};

use laravel::broadcast;
use laravel::http::{Created, File};
use laravel::prelude::*;
use laravel::redis::{self, Commands};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const STROKES_KEY: &str = "canvas:strokes";
const STROKE_TTL_MS: i64 = 10_000;
const CHANNEL: &str = "canvas";
const BRUSHES: [&str; 4] = ["round", "marker", "spray", "pixel"];

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stroke {
    #[serde(default)]
    id: String,
    client_id: String,
    brush: String,
    color: String,
    width: i64,
    points: Vec<[i64; 2]>,
    #[serde(default)]
    adapter: String,
    #[serde(default)]
    created_at: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cursor {
    client_id: String,
    x: Option<i64>,
    y: Option<i64>,
    #[serde(default)]
    adapter: String,
}

pub async fn page() -> File {
    File::new("public/canvas/index.html")
}

pub async fn how_it_works() -> File {
    File::new("public/canvas/how-it-works.html")
}

pub async fn meta() -> Json<Value> {
    Json(json!({
        "adapter": "rust",
        "framework": format!("Laravel for Rust {}", laravel::VERSION),
        "runtime": "Rust",
        "instance": std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).unwrap_or_default(),
        "region": env("CANVAS_REGION", "local"),
        "links": {
            "php": env("CANVAS_PHP_URL", "#"),
            "rust": env("CANVAS_RUST_URL", "/"),
            "go": env("CANVAS_GO_URL", "#"),
        },
        "ai": { "enabled": !super::guesses::gateway_key().is_empty(), "models": super::guesses::models() },
        "reverb": reverb(),
    }))
}

pub async fn index() -> laravel::Result<Json<Value>> {
    let cutoff = now_ms() - STROKE_TTL_MS;
    let mut redis = redis::default_connection()?;
    redis.zrembyscore(STROKES_KEY, "-inf", cutoff).await?;

    let strokes = redis
        .zrangebyscore(STROKES_KEY, cutoff, "+inf")
        .await?
        .iter()
        .filter_map(|member| serde_json::from_str::<Value>(member).ok())
        .collect::<Vec<_>>();

    Ok(Json(json!({ "strokes": strokes })))
}

pub async fn store(request: Request) -> laravel::Result<Response> {
    let Some(mut stroke) = parse::<Stroke>(&request) else {
        return Ok(invalid("The stroke is invalid."));
    };
    if let Some(message) = invalid_stroke(&stroke) {
        return Ok(invalid(message));
    }

    let now = now_ms();
    stroke.id = laravel::str::uuid().to_string();
    stroke.adapter = "rust".into();
    stroke.created_at = laravel::now().timestamp().strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();

    let mut redis = redis::default_connection()?;
    redis.zadd(STROKES_KEY, serde_json::to_string(&stroke)?, now).await?;
    redis.zrembyscore(STROKES_KEY, "-inf", now - STROKE_TTL_MS).await?;

    publish("stroke.created", &stroke).await;

    Ok(Created(json!({ "stroke": stroke })).into_response())
}

pub async fn clear(request: Request) -> laravel::Result<Response> {
    let Some(cursor) = parse::<Cursor>(&request) else {
        return Ok(invalid("The client id is invalid."));
    };
    if cursor.client_id.is_empty() || cursor.client_id.len() > 64 {
        return Ok(invalid("The client id is invalid."));
    }

    let mut redis = redis::default_connection()?;
    redis.del(STROKES_KEY).await?;

    publish("canvas.cleared", &json!({ "clientId": cursor.client_id, "adapter": "rust" })).await;

    Ok((StatusCode::ACCEPTED, Json(json!({}))).into_response())
}

pub async fn store_cursor(request: Request) -> Response {
    let Some(mut cursor) = parse::<Cursor>(&request) else {
        return invalid("The cursor is invalid.");
    };
    let in_range = |v: Option<i64>| v.is_none_or(|v| (0..=2000).contains(&v));
    if cursor.client_id.is_empty() || cursor.client_id.len() > 64 || !in_range(cursor.x) || !in_range(cursor.y) {
        return invalid("The cursor is invalid.");
    }
    cursor.adapter = "rust".into();

    publish("cursor.moved", &cursor).await;

    (StatusCode::ACCEPTED, Json(json!({}))).into_response()
}

// A Reverb hiccup should not fail the request; the stroke is already saved.
pub(super) async fn publish<P: Serialize + Sync>(event: &str, payload: &P) {
    if let Err(error) = broadcast::public(CHANNEL).send_now(event, payload).await {
        laravel::report(error);
    }
}

fn parse<T: for<'de> Deserialize<'de>>(request: &Request) -> Option<T> {
    serde_json::from_slice(request.content()?).ok()
}

fn invalid(message: &str) -> Response {
    (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "message": message }))).into_response()
}

fn invalid_stroke(s: &Stroke) -> Option<&'static str> {
    let is_color = s.color.len() == 7
        && s.color.starts_with('#')
        && s.color[1..].chars().all(|c| c.is_ascii_hexdigit());

    if s.client_id.is_empty() || s.client_id.len() > 64 {
        Some("The client id is invalid.")
    } else if !BRUSHES.contains(&s.brush.as_str()) {
        Some("The selected brush is invalid.")
    } else if !is_color {
        Some("The color field format is invalid.")
    } else if !(1..=64).contains(&s.width) {
        Some("The width must be between 1 and 64.")
    } else if s.points.is_empty() || s.points.len() > 400 {
        Some("The points field must have between 1 and 400 items.")
    } else if s.points.iter().flatten().any(|v| !(0..=2000).contains(v)) {
        Some("The points must be between 0 and 2000.")
    } else {
        None
    }
}

fn reverb() -> Value {
    let key = env("REVERB_APP_KEY", "");
    if env("BROADCAST_CONNECTION", "") != "reverb" || key.is_empty() {
        return Value::Null;
    }

    json!({
        "key": key,
        "host": env("REVERB_HOST", "localhost"),
        "port": env("REVERB_PORT", "443").parse::<u16>().unwrap_or(443),
        "scheme": env("REVERB_SCHEME", "https"),
        "channel": CHANNEL,
    })
}

pub(super) fn env(name: &str, fallback: &str) -> String {
    std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| fallback.to_string())
}

pub(super) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or_default()
}
