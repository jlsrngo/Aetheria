
pub mod line_diff;

use axum::{routing::post, Router};

pub fn router() -> Router {
    Router::new()
        .route("/api/desktop/line-diff", post(line_diff::handle_line_diff))
}
