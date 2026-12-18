//! Annotation keys of the multi-root Files and Review views: their `@<display>/rel` view paths map
//! to canonical keys (main root → bare `rel`, reference root → `@configAlias/rel`) and back, and a
//! canonical key resolves to the directory it reads on the server.

use rune::Tx;

use super::{App, Surface, host};

/// `(display, root_key)` pairs for the Files tree's reference roots of `sid`.
fn files_annotation_roots(s: &App, sid: &str) -> Vec<(String, String)> {
    let from_workspace: Vec<(String, String)> = s
        .kernel
        .slots
        .untracked(&crate::files::FILES)
        .sessions
        .get(sid)
        .map(|ws| ws.roots.iter().filter(|root| root.root_key != "main").map(|root| (root.display.clone(), root.root_key.clone())).collect())
        .unwrap_or_default();
    if !from_workspace.is_empty() { return from_workspace; }
    s.session_root_snapshot(sid)
        .map(|list| list.roots.iter().filter(|root| !root.is_main()).map(|root| (root.display.clone(), root.root_key.clone())).collect())
        .unwrap_or_default()
}

fn main_display_for(s: &App, sid: &str, directory: &str) -> String {
    if let Some(display) = s
        .session_root_snapshot(sid)
        .and_then(|list| list.roots.iter().find(|root| root.is_main()).map(|root| root.display.clone()))
    {
        return display;
    }
    // Stable across worktree moves: the project's canonical folder, not the session directory.
    if let Some(directory) = s
        .session_untracked(sid)
        .and_then(|info| s.project_for_session(info))
        .map(|project| project.directory.clone())
    {
        return opencode_kit::references::main_display(&directory);
    }
    opencode_kit::references::main_display(directory)
}

fn files_canonical_path(directory: &str, main: &str, roots: &[(String, String)], path: &str) -> String {
    let Some((root, rel)) = opencode_kit::references::parse_reference_path(path) else {
        return path.to_owned();
    };
    if root == main || root == opencode_kit::references::main_display(directory) {
        return rel.to_owned();
    }
    roots
        .iter()
        .find(|(display, _)| display == root)
        .map(|(_, key)| opencode_kit::references::format_reference_path(key, rel))
        .unwrap_or_else(|| path.to_owned())
}

/// The canonical annotation key for a Files internal view path of `sid`.
pub(crate) fn files_canonical_key(s: &App, sid: &str, path: &str) -> String {
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()) else {
        return path.to_owned();
    };
    let main = main_display_for(s, sid, &directory);
    files_canonical_path(&directory, &main, &files_annotation_roots(s, sid), path)
}

/// Notes for a Files surface: its view paths (`@<display>/rel`) map into canonical annotation
/// keys (main root → bare `rel`; reference root → `@configAlias/rel`).
pub(crate) fn files_notes(s: &App, sid: &str, surface: Surface) -> std::rc::Rc<host::Notes> {
    let server = s.comment_server_for_session(sid);
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()) else {
        return host::Notes::new(server, sid, surface);
    };
    let roots = files_annotation_roots(s, sid);
    let main = main_display_for(s, sid, &directory);
    let key = move |path: &str| files_canonical_path(&directory, &main, &roots, path);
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
    let root_pairs: Vec<(String, String, Vec<String>)> = if roots_loaded {
        stored
            .iter()
            .filter(|root| root.root_key != "main")
            .map(|root| {
                let mut aliases = root.aliases.clone();
                aliases.push(root.root_key.clone());
                (root.display.clone(), root.root_key.clone(), aliases)
            })
            .collect()
    } else if let Some(list) = s.session_root_snapshot(sid) {
        list.roots
            .iter()
            .filter(|root| !root.is_main())
            .map(|root| {
                let mut aliases = root.aliases.clone();
                aliases.push(root.root_key.clone());
                (root.display.clone(), root.root_key.clone(), aliases)
            })
            .collect()
    } else if files.refs_match_directory(&directory) {
        opencode_kit::references::panel_root_list(&files.refs, &directory)
            .into_iter()
            .map(|root| {
                let mut aliases = vec![root.alias.clone()];
                aliases.push(root.display.clone());
                (root.display, root.alias, aliases)
            })
            .collect()
    } else {
        Vec::new()
    };
    if let Some((alias, rel)) = opencode_kit::references::parse_reference_path(key) {
        if alias == "main" {
            let main = main_display_for(s, sid, &directory);
            return opencode_kit::references::format_reference_path(&main, rel);
        }
        return root_pairs
            .iter()
            .find(|(_, root_key, aliases)| root_key == alias || aliases.iter().any(|name| name == alias))
            .map(|(display, _, _)| format!("@{display}/{rel}"))
            .unwrap_or_else(|| key.to_owned());
    }
    if !roots_loaded && !s.live() {
        return key.to_owned();
    }
    let main = main_display_for(s, sid, &directory);
    opencode_kit::references::format_reference_path(&main, key)
}

/// Whether a Files session's reference catalog is loaded enough to map a canonical
/// `@configAlias/rel` key to its `@display/rel` document path.
fn files_ref_roots_ready(s: &App, sid: &str) -> bool {
    let Some(directory) = s.session_untracked(sid).map(|info| info.directory.clone()).filter(|dir| !dir.is_empty()) else {
        return false;
    };
    let files = s.kernel.slots.untracked(&crate::files::FILES);
    if files.sessions.get(sid).is_some_and(|ws| ws.roots.iter().any(|root| root.root_key != "main")) {
        return true;
    }
    if s.session_root_snapshot(sid).is_some_and(|list| list.roots.iter().any(|root| !root.is_main())) {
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
    let main = main_display_for(s, sid, &directory);
    let roots: Vec<(String, String)> = if let Some(list) = s.session_root_snapshot(sid) {
        list.roots
            .iter()
            .filter(|root| !root.is_main())
            .map(|root| (root.display.clone(), root.root_key.clone()))
            .collect()
    } else {
        crate::review::annotation_roots(
            &s.kernel.slots.untracked(&crate::review::REVIEW).refs,
            &directory,
        )
    };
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
    if let Some(list) = s.session_root_snapshot(sid) {
        let main = main_display_for(s, sid, &directory);
        let main_root = s.kernel.slots.untracked(&crate::review::REVIEW).sessions.get(sid)
            .and_then(|sr| sr.main_root.as_deref());
        let Some((root, rel)) = opencode_kit::references::parse_reference_path(key) else {
            return match main_root {
                Some(_) => opencode_kit::references::format_reference_path(&main, key),
                None => key.to_owned(),
            };
        };
        if root == "main" || root == main {
            return opencode_kit::references::format_reference_path(&main, rel);
        }
        if let Some(found) = list.roots.iter().find(|info| {
            !info.is_main()
                && (info.root_key == root || info.display == root || info.aliases.iter().any(|alias| alias == root))
        }) {
            return format!("@{}/{}", found.display, rel);
        }
        return key.to_owned();
    }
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
    if root == "main" {
        return Some((directory.to_owned(), rel.to_owned()));
    }
    let files = s.kernel.slots.untracked(&crate::files::FILES);
    let files_match = files
        .sessions
        .values()
        .filter(|ws| ws.roots.first().is_some_and(|main| opencode_kit::path::same(&main.dir, directory)))
        .flat_map(|ws| ws.roots.iter())
        .find(|root_entry| {
            root_entry.root_key == root
                || root_entry.display == root
                || root_entry.aliases.iter().any(|alias| alias == root)
        })
        .map(|root_entry| root_entry.dir.clone());
    if let Some(path) = files_match {
        return Some((path, rel.to_owned()));
    }
    for view in s.kernel.slots.untracked(&crate::workspace::roots::ROOTS).sessions.values() {
        if let Some(found) = view.list.roots.iter().find(|root_info| {
            !root_info.is_main()
                && (root_info.root_key == root
                    || root_info.display == root
                    || root_info.aliases.iter().any(|alias| alias == root))
        }) {
            return Some((found.directory.clone(), rel.to_owned()));
        }
    }
    let review = s.kernel.slots.untracked(&crate::review::REVIEW);
    let review_matches = review.refs_match_directory(directory);
    let path = review_matches
        .then(|| review.refs.root(root).map(|reference| reference.path.clone()))
        .flatten()
        .or_else(|| review.refs.root(root).map(|reference| reference.path.clone()))?;
    Some((path, rel.to_owned()))
}
