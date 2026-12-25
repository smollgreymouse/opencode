//! Annotation keys of the multi-root Files and Review views: their `@<display>/rel` view paths map
//! to canonical keys (main root → bare `rel`, reference root → `@configAlias/rel`) and back, and a
//! canonical key resolves to the directory it reads on the server.

use rune::Tx;

use super::{App, Surface, host};

/// `(display, alias)` pairs for the Files tree's reference roots of `sid`.
fn files_annotation_roots(s: &App, sid: &str) -> Vec<(String, String)> {
    s.kernel
        .slots
        .untracked(&crate::files::FILES)
        .sessions
        .get(sid)
        .map(|ws| {
            ws.roots
                .iter()
                .filter_map(|root| root.alias.as_ref().map(|alias| (root.display.clone(), alias.clone())))
                .collect()
        })
        .unwrap_or_default()
}

fn files_canonical_path(directory: &str, roots: &[(String, String)], path: &str) -> String {
    let main = opencode_kit::references::main_display(directory);
    let Some((root, rel)) = opencode_kit::references::parse_reference_path(path) else {
        return path.to_owned();
    };
    if root == main {
        return rel.to_owned();
    }
    roots
        .iter()
        .find(|(display, _)| display == root)
        .map(|(_, alias)| opencode_kit::references::format_reference_path(alias, rel))
        .unwrap_or_else(|| path.to_owned())
}

/// The canonical annotation key for a Files internal view path of `sid`.
pub(crate) fn files_canonical_key(s: &App, sid: &str, path: &str) -> String {
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()) else {
        return path.to_owned();
    };
    files_canonical_path(&directory, &files_annotation_roots(s, sid), path)
}

/// Notes for a Files surface: its view paths (`@<display>/rel`) map into canonical annotation
/// keys (main root → bare `rel`; reference root → `@configAlias/rel`).
pub(crate) fn files_notes(s: &App, sid: &str, surface: Surface) -> std::rc::Rc<host::Notes> {
    let server = s.comment_server_for_session(sid);
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()) else {
        return host::Notes::new(server, sid, surface);
    };
    let roots = files_annotation_roots(s, sid);
    let key = move |path: &str| files_canonical_path(&directory, &roots, path);
    host::Notes::mapped(server, sid, surface, std::rc::Rc::new(key))
}

/// The Files surface's internal doc path for a canonical annotation key (the inverse of
/// [`files_notes`]): bare main keys become `@<main_display>/key` when the tree is namespaced;
/// `@configAlias/rel` becomes `@<display>/rel`; outside and virtual paths stay as they are.
pub(crate) fn files_doc_path(s: &App, sid: &str, key: &str) -> String {
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()).filter(|dir| !dir.is_empty()) else {
        return key.to_owned();
    };
    if crate::files::data::is_outside(key) {
        return key.to_owned();
    }
    let files = s.kernel.slots.untracked(&crate::files::FILES);
    let stored = files.sessions.get(sid).map(|ws| ws.roots.as_slice()).unwrap_or(&[]);
    let roots_loaded = !stored.is_empty();
    let alias_pairs: Vec<(String, String)> = if roots_loaded {
        stored
            .iter()
            .filter_map(|root| root.alias.as_ref().map(|alias| (root.display.clone(), alias.clone())))
            .collect()
    } else if files.refs_match_directory(&directory) {
        opencode_kit::references::panel_root_list(&files.refs, &directory)
            .into_iter()
            .map(|root| (root.display, root.alias))
            .collect()
    } else {
        Vec::new()
    };
    if let Some((alias, rel)) = opencode_kit::references::parse_reference_path(key) {
        return alias_pairs
            .iter()
            .find(|(_, config_alias)| config_alias == alias)
            .map(|(display, _)| format!("@{display}/{rel}"))
            .unwrap_or_else(|| key.to_owned());
    }
    if !roots_loaded && !s.live() {
        return key.to_owned();
    }
    let main = opencode_kit::references::main_display(&directory);
    opencode_kit::references::format_reference_path(&main, key)
}

/// Whether a Files session's reference catalog is loaded enough to map a canonical
/// `@configAlias/rel` key to its `@display/rel` document path.
fn files_ref_roots_ready(s: &App, sid: &str) -> bool {
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()).filter(|dir| !dir.is_empty()) else {
        return false;
    };
    let files = s.kernel.slots.untracked(&crate::files::FILES);
    if files.sessions.get(sid).is_some_and(|ws| ws.roots.iter().any(|root| root.alias.is_some())) {
        return true;
    }
    files.refs_match_directory(&directory) && (files.refs.is_ready() || !files.refs.roots().is_empty())
}

/// Opens the source file of a File-surface comment card. A reference key (`@configAlias/rel`)
/// opened before the session's reference catalog loaded waits a few frames for the catalog:
/// the Files tree prefetch is requested now, and the open runs once the alias→display mapping
/// exists (or after the bounded wait, falling back to the raw key).
pub(super) fn open_files_comment_source(s: &mut App, sid: &str, key: &str, tx: &mut Tx) {
    if opencode_kit::references::parse_reference_path(key).is_some() && !files_ref_roots_ready(s, sid) {
        s.ensure_workspace_files(sid);
        schedule_files_comment_open(s, sid.to_owned(), key.to_owned(), 0);
        return;
    }
    let doc = files_doc_path(s, sid, key);
    s.open_workspace_file_source(sid, &doc, false, None, false, tx);
}

fn schedule_files_comment_open(s: &mut App, sid: String, key: String, attempt: u32) {
    s.later(Box::new(move |s, tx| {
        if attempt < 300 && !files_ref_roots_ready(s, &sid) {
            schedule_files_comment_open(s, sid.clone(), key.clone(), attempt + 1);
            return;
        }
        let doc = files_doc_path(s, &sid, &key);
        s.open_workspace_file_source(&sid, &doc, false, None, false, tx);
    }));
}

/// Notes for a review surface: its view paths (`@root/rel`) map into canonical annotation keys
/// (main root → bare `rel`; reference root → `@configAlias/rel`; bare Turn paths stay).
pub(crate) fn review_notes(s: &App, sid: &str, surface: Surface) -> std::rc::Rc<host::Notes> {
    let server = s.comment_server_for_session(sid);
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()) else {
        return host::Notes::new(server, sid, surface);
    };
    let main = opencode_kit::references::main_display(&directory);
    let roots = crate::review::annotation_roots(
        &s.kernel.slots.untracked(&crate::review::REVIEW).refs,
        &directory,
    );
    let key = move |path: &str| {
        let Some((root, rel)) = opencode_kit::references::parse_reference_path(path) else {
            return path.to_owned();
        };
        if root == main {
            return rel.to_owned();
        }
        roots
            .iter()
            .find(|(display, _)| display == root)
            .map(|(_, alias)| opencode_kit::references::format_reference_path(alias, rel))
            .unwrap_or_else(|| path.to_owned())
    };
    host::Notes::mapped(server, sid, surface, std::rc::Rc::new(key))
}

/// The review's internal doc path for a canonical annotation key (the inverse of [`review_notes`]).
pub(crate) fn review_doc_path(s: &App, sid: &str, key: &str) -> String {
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()) else {
        return key.to_owned();
    };
    let review = s.kernel.slots.untracked(&crate::review::REVIEW);
    let main_root = review.sessions.get(sid).and_then(|sr| sr.main_root.as_deref());
    crate::review::annotation_doc_path(&review.refs, &directory, main_root, key)
}

/// The `(directory, relative path)` a canonical annotation key reads on the server: a main-root
/// key resolves in the session directory; a reference key `@configAlias/rel` resolves in that
/// reference root's own path (from the review's catalog).
pub(crate) fn annotation_read_target(s: &App, directory: &str, key: &str) -> Option<(String, String)> {
    let Some((root, rel)) = opencode_kit::references::parse_reference_path(key) else {
        return Some((directory.to_owned(), key.to_owned()));
    };
    let review = s.kernel.slots.untracked(&crate::review::REVIEW);
    let review_matches = review.refs_match_directory(directory);
    let path = review_matches
        .then(|| review.refs.root(root).map(|reference| reference.path.clone()))
        .flatten()
        .or_else(|| {
            s.kernel
                .slots
                .untracked(&crate::files::FILES)
                .sessions
                .values()
                .filter(|ws| ws.roots.first().is_some_and(|main| opencode_kit::path::same(&main.dir, directory)))
                .flat_map(|ws| ws.roots.iter())
                .find(|root_entry| root_entry.alias.as_deref() == Some(root))
                .map(|root_entry| root_entry.dir.clone())
        })
        .or_else(|| review.refs.root(root).map(|reference| reference.path.clone()))?;
    Some((path, rel.to_owned()))
}
