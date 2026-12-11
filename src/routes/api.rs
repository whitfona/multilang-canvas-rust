use laravel::prelude::*;

use crate::http::handlers::canvas;

pub fn routes(route: &mut Router) {
    route.get("/meta", canvas::meta);
    route.get("/strokes", canvas::index);
    route.post("/strokes", canvas::store);
    route.post("/cursors", canvas::store_cursor);
}
