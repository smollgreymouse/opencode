//! Hydration of a changed file's full text through the review path boundary.

use opencode_code_view::data::review::fetch_live_file_text;
use opencode_kit::client::Server;

use crate::{FetchedFileText, ReviewHost};

pub(super) fn spawn_file_text_fetch(
    host: &mut dyn ReviewHost,
    srv: Server,
    sid: String,
    directory: String,
    path: String,
) {
    // Internal path is `@root/rel` (bare main in Turn); resolve the real server directory
    // and relative path through the fetched review's root mapping.
    let root_dirs = host
        .review()
        .sessions
        .get(&sid)
        .map(|sr| sr.root_dirs.clone())
        .unwrap_or_default();
    let target = crate::review_read_target(&host.review().refs, &directory, &root_dirs, &path);
    let server_base = srv.base.clone();
    let dir_key = crate::dir_key(&directory);
    let review = host.review_mut();
    review.file_fetch_session = Some(sid.clone());
    review.file_fetch.request(
        (sid, server_base, dir_key, path, target),
        move |(session_id, server_base, dir_key, path, target)| async move {
            let content = match target {
                Some((dir, rel)) => fetch_live_file_text(&srv, &dir, &rel).await,
                None => None,
            };
            FetchedFileText { session_id, server_base, dir_key, path, content }
        },
    );
}
