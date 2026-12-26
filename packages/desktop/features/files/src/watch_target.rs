//! Server watch targets for open files: outside absolute paths watch their parent folder; bare
//! and namespaced `@<display>/…` workspace paths resolve through the session's Files roots.

use opencode_kit::async_task::spawn_async;
use opencode_kit::client::Server;
use opencode_search::query::percent_encode;
use serde_json::json;

use crate::FilesHost;

pub(crate) enum WatchPath {
    Workspace,
    Outside { dir: String, name: String },
}

pub(crate) fn parse_watch_path(path: &str) -> Option<WatchPath> {
    let drive = path.as_bytes().get(1) == Some(&b':');
    if path.is_empty()
        || crate::data::is_virtual(path)
        || browser_policy::is_unc_or_device_path_for(path, drive)
    {
        return None;
    }
    let norm = crate::data::document_path(path);
    if norm.is_empty() {
        return None;
    }
    if opencode_kit::path::is_absolute(&norm) {
        let rooted = norm.starts_with('/') || norm.as_bytes().get(2) == Some(&b'/');
        if !rooted {
            return None;
        }
        let folder = opencode_kit::path::parent(&norm);
        let name = opencode_kit::path::basename(&norm);
        if folder.is_empty() || name.is_empty() || name == folder {
            return None;
        }
        return Some(WatchPath::Outside {
            dir: folder.to_owned(),
            name: name.to_owned(),
        });
    }
    let _ = norm;
    Some(WatchPath::Workspace)
}

/// Whether `path` names a file that a live server can watch once the session's folder (if needed)
/// is known: workspace-relative and rooted outside paths are watchable; virtual (`skill://`,
/// `/builtin/`), paired-machine, UNC/device, and root-only paths are not.
pub fn watchable_path(path: &str) -> bool {
    parse_watch_path(path).is_some()
}

/// The `(server, folder, relative_path)` watched for `sid`'s file `path`, when watchable now.
pub(crate) fn target(host: &dyn FilesHost, sid: &str, path: &str) -> Option<(Server, String, String)> {
    if !host.is_live() {
        return None;
    }
    let server = host.live_server()?.clone();
    match parse_watch_path(path)? {
        WatchPath::Outside { dir, name } => Some((server, dir, name)),
        WatchPath::Workspace => {
            let resolved = crate::references::resolve(host, sid, path)?;
            (!resolved.directory.is_empty()).then_some((server, resolved.directory, resolved.path))
        }
    }
}

pub(crate) fn send(server: &Server, method: &'static str, directory: &str, path: &str) {
    let server = server.clone();
    let path = path.to_owned();
    let url = format!(
        "/api/experimental/fs/watch?location%5Bdirectory%5D={}",
        percent_encode(directory)
    );
    drop(spawn_async("file-watch", async move {
        drop(server.write(method, &url, Some(json!({ "path": path }))).await);
    }));
}
