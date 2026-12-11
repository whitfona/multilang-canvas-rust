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
    app.post_json(
        "/api/strokes",
        json!({ "clientId": "c1", "brush": "laser", "color": "#b7410e", "width": 8, "points": [[10, 10]] }),
    )
    .await
    .assert_status(422);
}
