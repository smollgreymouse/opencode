//! The project's config reference roots for the Files panel's multi-root tree: fetched once per
//! `(server, session directory)` into the shared kit catalog and refreshed on `reference.updated`.

use opencode_kit::async_task::AsyncLatest;
use opencode_kit::references::{self, ReferenceCatalog, ReferenceInfo};
use opencode_kit::wire_error::WireError;

use crate::FilesHost;

/// A landed reference-catalog fetch, keyed by the `(server_base, directory)` it was asked for.
pub(crate) struct FilesRefsAnswer {
    pub(crate) key: (String, String),
    pub(crate) result: Result<Vec<ReferenceInfo>, WireError>,
}

/// The normalized `(server_base, directory)` a catalog fetch is scoped to.
fn refs_key(server_base: &str, directory: &str) -> (String, String) {
    let trimmed = opencode_kit::path::trim(directory);
    let dir = if opencode_kit::path::windows(trimmed) {
        trimmed.replace('\\', "/").to_ascii_lowercase()
    } else {
        trimmed.to_owned()
    };
    (server_base.trim_end_matches('/').to_owned(), dir)
}

/// Asks the server for the session directory's reference roots once per `(server, directory)`.
pub fn prefetch_references(host: &mut dyn FilesHost, directory: &str) {
    if directory.is_empty() {
        return;
    }
    let Some(srv) = host.live_server().cloned() else { return };
    let key = refs_key(&srv.base, directory);
    if host.files().refs_asked.as_ref() == Some(&key) {
        return;
    }
    if host.files().refs_key.as_ref() != Some(&key) {
        let pane = host.files_mut();
        pane.refs_key = Some(key.clone());
        pane.refs = ReferenceCatalog::default();
    }
    if !host.files().refs.is_idle() {
        return;
    }
    let dir = directory.to_owned();
    let pane = host.files_mut();
    pane.refs_asked = Some(key.clone());
    pane.refs.mark_loading();
    pane.refs_fetch.request((key, dir), move |(key, dir)| async move {
        FilesRefsAnswer { key, result: references::list(&srv, &dir).await }
    });
}

/// Lands a reference-catalog answer: only the key still asked for applies (a rebound panel drops
/// stale answers).
pub(crate) fn apply_fetched_refs(host: &mut dyn FilesHost, answer: FilesRefsAnswer) -> bool {
    if host.files().refs_asked.as_ref() != Some(&answer.key) {
        return false;
    }
    host.files_mut().refs_asked = None;
    match answer.result {
        Ok(infos) => host.files_mut().refs.load(&infos),
        Err(_) => host.files_mut().refs.mark_failed(),
    }
    true
}

/// `reference.updated` arrived: the Files catalog invalidates and re-asks on the next shown
/// session.
pub fn note_references_updated(host: &mut dyn FilesHost) -> bool {
    let refetch = host.files_mut().refs.invalidate();
    if refetch {
        host.files_mut().refs_asked = None;
    }
    refetch
}
