//! Background directory-listing batches for the Files tree: multi-root canonical directory ids
//! map to their server `(location directory, relative path)` and returned entries are prefixed
//! with the root's `@<display>/` namespace before merging.

use opencode_kit::async_task::spawn_async;
use opencode_kit::client::Server;
use opencode_kit::servers::fs;

use crate::data::{FsFetch, fetch_live_dir_status};
use crate::{DirBatch, FilesHost, path_index};

/// Delivers the completed (or failed fallback) [`DirBatch`] on drop so a spawn error or worker
/// unwind never leaves `TreeLoad::Loading` or `TreeRefresh::Running` wedged.
struct DirBatchGuard {
    sender: std::sync::mpsc::Sender<DirBatch>,
    waker: Option<rune::Waker>,
    pending: Option<DirBatch>,
}

impl Drop for DirBatchGuard {
    fn drop(&mut self) {
        if let Some(batch) = self.pending.take()
            && self.sender.send(batch).is_ok()
            && let Some(w) = self.waker.take()
        {
            w();
        }
    }
}

/// Spawns one background task that lists `dirs` (canonical tree directory ids) and delivers a
/// [`DirBatch`].
pub(crate) fn spawn_dir_batch(
    host: &dyn FilesHost,
    server: Server,
    session_id: String,
    directory: String,
    dirs: Vec<String>,
    is_refresh: bool,
    generation: u64,
) {
    let dir_key = Some(path_index::DirKey::live(&server.base, &directory));
    let files = host.files();
    let (sender, waker) = (files.dir_results.0.clone(), files.waker.clone());
    files.pending_dir_batches.set(files.pending_dir_batches.get().saturating_add(1));
    let roots = files.sessions.get(&session_id).map(|ws| ws.roots.clone()).unwrap_or_default();
    let main_root = roots.first().map(crate::references::FileRoot::root_id).unwrap_or_default();
    let tasks: Vec<(String, String, String, Option<String>, bool, Vec<String>)> = dirs
        .into_iter()
        .map(|canonical| {
            let (base, rel, prefix) = crate::references::dir_target(&roots, &directory, &canonical);
            let is_main = opencode_kit::path::same(&base, &directory);
            let hidden = host.root_hidden_dirs(&session_id, &canonical, &directory);
            (canonical, base, rel, prefix, is_main, hidden)
        })
        .collect();
    let fallback = tasks.iter().map(|(canonical, ..)| (canonical.clone(), None)).collect();
    let mut guard = DirBatchGuard {
        sender,
        waker,
        pending: Some(DirBatch {
            session_id,
            dir_key,
            main_root,
            generation,
            is_refresh,
            missing_location: false,
            results: fallback,
        }),
    };
    drop(spawn_async("file-dir-list", async move {
        let mut results = Vec::with_capacity(tasks.len());
        let mut missing = false;
        for (canonical, base, rel, prefix, is_main, hidden) in tasks {
            let entries = match fetch_live_dir_status(&server, &base, &rel).await {
                FsFetch::Ok(entries) => Some(
                    entries
                        .into_iter()
                        .filter(|(path, _)| {
                            let full = if rel.is_empty() {
                                path.trim_end_matches('/').to_owned()
                            } else {
                                format!("{}/{}", rel.trim_end_matches('/'), path.trim_end_matches('/'))
                            };
                            !hidden.iter().any(|dir| {
                                let dir = dir.trim_matches('/');
                                full == dir || full.starts_with(&format!("{dir}/"))
                            })
                        })
                        .map(|(path, is_dir)| match &prefix {
                            Some(prefix) => (format!("{prefix}{path}"), is_dir),
                            None => (path, is_dir),
                        })
                        .collect(),
                ),
                FsFetch::MissingLocation => {
                    if is_main {
                        missing = true;
                    }
                    None
                }
                FsFetch::MissingPath | FsFetch::Failed => None,
            };
            results.push((canonical, entries));
        }
        if let Some(batch) = guard.pending.as_mut() {
            batch.results = results;
            batch.missing_location = missing;
        }
        drop(guard);
    }));
}

/// Invalidates the server's negative listing cache at every root's base folder.
pub(crate) fn invalidate_roots(server: &Server, directory: &str, roots: &[crate::references::FileRoot]) {
    if roots.is_empty() {
        fs::invalidate_dir(&server.base, directory, "");
        return;
    }
    for root in roots {
        fs::invalidate_dir(&server.base, &root.dir, "");
    }
}

pub(crate) fn root_dirs(roots: &[crate::references::FileRoot]) -> Vec<String> {
    if roots.is_empty() {
        return vec![String::new()];
    }
    roots.iter().map(crate::references::FileRoot::root_id).collect()
}

pub(crate) fn live_dir(host: &dyn FilesHost, sid: &str) -> Option<String> {
    host.session_directory(sid).filter(|d| !d.is_empty()).map(str::to_owned)
}

pub(crate) fn live_server_and_dir(host: &dyn FilesHost, sid: &str) -> Option<(Server, String)> {
    Some((host.live_server()?.clone(), live_dir(host, sid)?))
}

/// Whether `ws` matches the active `(server_base, directory)` for cached script-fallback reads.
pub fn script_binding_matches(ws: &crate::SessionFiles, server_base: Option<&str>, directory: Option<&str>) -> bool {
    match server_base {
        Some(base) => !base.trim_end_matches('/').is_empty()
            && directory.is_some_and(|dir| matches!(&ws.dir_binding, path_index::DirBinding::Shared(d) if d.borrow().key.matches_live(base, dir))),
        None => !matches!(&ws.dir_binding, path_index::DirBinding::Shared(d) if d.borrow().key != path_index::DirKey::fixture(directory.unwrap_or(""))),
    }
}
