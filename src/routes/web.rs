use laravel::prelude::*;

use crate::http::handlers::canvas;

pub fn routes(route: &mut Router) {
    route.get("/", canvas::page);
    route.get("/how-it-works", canvas::how_it_works);

    route.fallback(async || laravel::abort(404));
}
