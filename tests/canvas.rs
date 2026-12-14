use laravel::testing::prelude::*;
use serde_json::json;

#[laravel::test]
async fn the_canvas_page_is_served_by_rust(app: Application) {
    app.get("/")
        .await
        .assert_ok()
        .assert_see("Laravel Cloud Canvas")
        .assert_header("x-served-by", "rust");
}

#[laravel::test]
async fn meta_identifies_the_rust_backend(app: Application) {
    app.get("/api/meta").await.assert_ok().assert_json(json!({ "adapter": "rust" }));
}

#[laravel::test]
async fn an_unknown_brush_is_rejected(app: Application) {
    app.post("/api/strokes")
        .json(json!({ "clientId": "c1", "brush": "laser", "color": "#b7410e", "width": 8, "points": [[10, 10]] }))
        .await
        .assert_status(422);
}

#[laravel::test]
async fn a_model_outside_the_allowed_list_is_rejected(app: Application) {
    app.post("/api/guesses")
        .json(json!({ "clientId": "c1", "model": "claude-opus-5-5", "image": "data:image/png;base64,iVBORw0KGgo=" }))
        .await
        .assert_status(422);
}

#[laravel::test]
async fn clearing_the_canvas_removes_every_stroke(app: Application) {
    app.post("/api/strokes")
        .json(json!({ "clientId": "c1", "brush": "round", "color": "#b7410e", "width": 8, "points": [[10, 10]] }))
        .await
        .assert_status(201);
    app.get("/api/strokes").await.assert_json_count_at("strokes", 1);

    app.delete("/api/strokes").json(json!({ "clientId": "c2" })).await.assert_status(202);

    app.get("/api/strokes").await.assert_json_count_at("strokes", 0);
}
