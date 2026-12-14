use laravel::prelude::*;

use crate::http::handlers::{canvas, guesses};

pub fn routes(route: &mut Router) {
    route.get("/meta", canvas::meta);
    route.get("/strokes", canvas::index);
    route.post("/strokes", canvas::store);
    route.delete("/strokes", canvas::clear);
    route.post("/cursors", canvas::store_cursor);
    route.post("/guesses", guesses::store);
}
