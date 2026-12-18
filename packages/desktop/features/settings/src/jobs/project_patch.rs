//! Project PATCH helper for Settings jobs (moved out of `jobs.rs` for the 800-line cap).

use opencode_kit::client::Server;
use opencode_kit::model::Project;
use opencode_kit::wire_error::WireError;
use opencode_search::query::percent_encode;
use serde_json::Value;

pub(super) async fn patch_project(srv: &Server, id: &str, body: Value) -> Result<Option<Project>, WireError> {
    let path = format!("/api/project/{}", percent_encode(id));
    srv.write("PATCH", &path, Some(body)).await.map(|v| {
        opencode_kit::project::with_project_scope(srv.project_scope(), || {
            opencode_kit::model::parse_project(v.get("data").unwrap_or(&v))
        })
    })
}
