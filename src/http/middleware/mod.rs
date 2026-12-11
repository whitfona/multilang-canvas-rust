mod handle_inertia_requests;

use laravel::http::{Next, middleware};
use laravel::prelude::*;

pub use handle_inertia_requests::HandleInertiaRequests;

#[middleware]
pub async fn served_by(request: Request, next: Next) -> Response {
    next.run(request).await.with_header("x-served-by", "rust")
}
