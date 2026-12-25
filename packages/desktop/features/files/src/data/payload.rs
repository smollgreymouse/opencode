//! What a read of a workspace file yields: `FilePayload`, and the server reads that build it
//! (a skill's virtual file, a machine's file, a workspace file, a picture or a PDF).

use opencode_kit::client::Server;
use opencode_search::query::{encode_fs_path, percent_encode};

use super::{fetch_live_dir, is_machine_file, is_virtual_skill, normalize_path, skill_file};

#[derive(Clone, Debug)]
pub enum FilePayload {
    Text(String),
    Html { source: String, document: std::sync::Arc<crate::html::Page> },
    Table { source: String, document: std::sync::Arc<crate::delimited::Table> },
    Binary(usize),
    /// A picture file's bytes (`image::is_image`).
    Image(Vec<u8>),
    /// A PDF document's bounded bytes (`pdf::is_pdf`).
    Pdf(Vec<u8>),
    /// A PDF document exceeding `pdf::MAX_PDF_BYTES`; carries its byte length for fallback UI.
    PdfTooLarge(usize),
    /// The path named a directory rather than a file (discovered after a 404 from `/api/fs/read/`).
    Directory,
    Missing,
    /// The read failed for another reason (the server away, a sign-in page answering): the raw
    /// error, which the panel says in words and which a reopen reads again. Desktop's
    /// `FileEntryState` tells these apart too (`content-machine.ts`).
    Failed(opencode_kit::wire_error::WireError),
}

/// A skill's virtual file (`readBuiltin`, `model.tsx:257-269`, anomalyco/opencode#66201):
/// `skill://<id>/<file>` is read through the server, which loads what a skill serves on demand
/// (an MCP server's); a `/builtin/` path, and a `skill://` one on a server from before that
/// endpoint (it answers 404), has its body inline in the skills list, where official read both
/// until that change.
/// Returns `(direct_file_route, skills_list_route)` for a virtual skill path.
pub(crate) fn skill_read_routes(directory: &str, path: &str) -> (Option<String>, String) {
    let location = location(directory);
    let direct = skill_file(path).map(|rest| {
        let (id, file) = rest.split_once('/').unwrap_or((rest, ""));
        format!(
            "/api/experimental/skill/{}/file/{}?{location}",
            percent_encode(id),
            encode_fs_path(file)
        )
    });
    (direct, format!("/api/skill?{location}"))
}

async fn fetch_skill_file(server: &Server, directory: &str, path: &str) -> FilePayload {
    let (direct, list) = skill_read_routes(directory, path);
    if let Some(route) = direct {
        match server.get_bytes(&route).await {
            Ok(bytes) => return payload(path, bytes),
            Err(e) if e.status() == Some(404) => {}
            Err(e) => return FilePayload::Failed(e),
        }
    }
    let bytes = match server.get_bytes(&list).await {
        Ok(bytes) => bytes,
        Err(e) if e.status() == Some(404) => return FilePayload::Missing,
        Err(e) => return FilePayload::Failed(e),
    };
    let body = opencode_kit::servers::fs::find_skill_content_bytes(&bytes, path);
    body.map_or(FilePayload::Missing, |content| payload(path, content.into_bytes()))
}

/// The `location[directory]` query parameter for `directory`.
fn location(directory: &str) -> String {
    format!("location%5Bdirectory%5D={}", percent_encode(directory))
}

/// Elevated remote read limit for raster images (`128 MiB` native; `64 MiB` wasm32).
#[cfg(not(target_arch = "wasm32"))]
const MAX_REMOTE_IMAGE_BYTES: u64 = 128 << 20;
#[cfg(target_arch = "wasm32")]
const MAX_REMOTE_IMAGE_BYTES: u64 = 64 << 20;

/// Explicit byte budget for binary preview types that legitimately exceed the `16 MiB` inline
/// `/api/fs/read/` code-viewer cap (PDFs up to `MAX_PDF_BYTES`, images up to
/// `MAX_REMOTE_IMAGE_BYTES`).
fn file_read_limit(path: &str) -> Option<u64> {
    if crate::pdf::is_pdf(path) {
        Some(crate::pdf::MAX_PDF_BYTES as u64)
    } else if crate::image::is_image(path) {
        Some(MAX_REMOTE_IMAGE_BYTES)
    } else {
        None
    }
}

/// A read's payload: the file's bytes, `Missing` for a 404, `PdfTooLarge` when a remote PDF
/// exceeds `MAX_PDF_BYTES`, else the failure.
fn read_payload(path: &str, read: Result<Vec<u8>, opencode_kit::wire_error::WireError>) -> FilePayload {
    match read {
        Ok(bytes) => payload(path, bytes),
        Err(e) if e.status() == Some(404) => FilePayload::Missing,
        Err(opencode_kit::wire_error::WireError {
            kind: opencode_kit::wire_error::WireKind::TooLarge { limit, length },
            ..
        }) if crate::pdf::is_pdf(path) => {
            FilePayload::PdfTooLarge(usize::try_from(length.unwrap_or(limit)).unwrap_or(usize::MAX))
        }
        Err(e) => FilePayload::Failed(e),
    }
}

pub async fn fetch_live_file_payload(server: &Server, directory: &str, path: &str) -> FilePayload {
    if is_virtual_skill(path) {
        return fetch_skill_file(server, directory, path).await;
    }
    let limit = file_read_limit(path);
    if is_machine_file(path) {
        let res = match limit {
            Some(max) => server.machine_file_with_limit(path, max).await,
            None => server.machine_file(path).await,
        };
        return read_payload(path, res);
    }
    // A file outside the session's folder is read with its own folder as the Location and its
    // name as the path, as Desktop reads it (`/api/fs/read/todo.md?location[directory]=<folder>`).
    let (read_dir, read_path) = if opencode_kit::path::is_absolute(path) {
        let folder = opencode_kit::path::parent(path);
        (if folder.is_empty() { "/" } else { folder }, opencode_kit::path::basename(path))
    } else {
        (directory, path)
    };
    let url = format!("/api/fs/read/{}?{}", encode_fs_path(read_path), location(read_dir));
    let res = match limit {
        Some(max) => server.get_bytes_with_limit(&url, max).await,
        None => server.get_bytes(&url).await,
    };
    match read_payload(read_path, res) {
        FilePayload::Missing => {
            if is_live_directory(server, directory, path).await { FilePayload::Directory } else { FilePayload::Missing }
        }
        other => other,
    }
}

/// Reports whether `path` is a directory after `/api/fs/read/` returned 404.
async fn is_live_directory(server: &Server, directory: &str, path: &str) -> bool {
    if opencode_kit::path::is_absolute(path) {
        return crate::code_paths::absolute_path_is_dir(server, directory, path).await;
    }
    let target = normalize_path(path);
    if target.is_empty() || directory.is_empty() {
        return false;
    }
    let parent = opencode_kit::path::parent(&target);
    let fold = opencode_kit::path::windows(directory);
    fetch_live_dir(server, directory, parent).await.is_some_and(|entries| {
        entries.iter().any(|(p, is_dir)| *is_dir && (p == &target || (fold && p.eq_ignore_ascii_case(&target))))
    })
}

/// What the viewer shows of file `path`'s `bytes`: a picture, a table, a page, text, or a
/// binary file's size.
fn payload(path: &str, bytes: Vec<u8>) -> FilePayload {
    if crate::image::is_image(path) {
        return FilePayload::Image(bytes);
    }
    if crate::pdf::is_pdf(path) {
        return if bytes.len() > crate::pdf::MAX_PDF_BYTES {
            FilePayload::PdfTooLarge(bytes.len())
        } else {
            FilePayload::Pdf(bytes)
        };
    }
    if bytes.contains(&0) {
        return FilePayload::Binary(bytes.len());
    }
    match String::from_utf8(bytes) {
        Ok(s) => match crate::delimited::Table::parse(path, &s) {
            Some(document) => FilePayload::Table { source: s, document: document.into() },
            None => match crate::html::Page::parse(path, &s) {
                Some(document) => FilePayload::Html { source: s, document },
                None => FilePayload::Text(s),
            },
        },
        Err(e) => FilePayload::Binary(e.into_bytes().len()),
    }
}
