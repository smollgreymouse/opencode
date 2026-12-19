//! The project's config reference roots for the Files panel's multi-root tree: fetched once per
//! `(server, session directory)` into the shared kit catalog and refreshed on `reference.updated`.

use opencode_kit::references::{self, ReferenceCatalog, ReferenceInfo};
use opencode_kit::wire_error::WireError;

use crate::FilesHost;

/// Ordering of the Files tree's root folders: the main root pinned first (default) or every root
/// by name (main included).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RootSort {
    #[default]
    MainFirst,
    Name,
}

impl RootSort {
    pub fn parse(value: &str) -> Self {
        if value == "name" { Self::Name } else { Self::MainFirst }
    }
}

/// One root of a session's Files tree: the main workspace directory (first, `alias: None`) or a
/// local reference root (`alias: Some(<config alias>)`). `display` is the unique tree name; tree
/// paths of every root are namespaced `@<display>/<rel>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRoot {
    pub display: String,
    pub alias: Option<String>,
    pub dir: String,
    pub api_id: String,
    pub root_key: String,
    pub base_name: String,
    pub worktree_name: Option<String>,
    pub aliases: Vec<String>,
}

impl FileRoot {
    /// The canonical directory id of this root in the Files tree (`@<display>`).
    pub fn root_id(&self) -> String {
        format!("@{}", self.display)
    }

    /// The root row's display name: its base name plus its selected worktree (`base · main`
    /// or `base · worktree`).
    pub fn row_label(&self) -> String {
        let base = if self.base_name.is_empty() { self.display.as_str() } else { self.base_name.as_str() };
        match self.worktree_name.as_deref().filter(|name| !name.is_empty()) {
            Some(worktree) => format!("{base} · {worktree}"),
            None => base.to_owned(),
        }
    }
}

/// A path resolved to the server-side `(directory, relative path)` it lives at.
pub struct ResolvedPath {
    /// The `location[directory]` to read/list/watch against (the root's absolute folder).
    pub directory: String,
    /// The path relative to `directory` (root prefix stripped).
    pub path: String,
    /// The display root for a namespaced `@<display>/…` path; `None` for bare paths.
    pub root: Option<String>,
    /// The reference's stable config alias (annotations); `None` for the main root.
    pub alias: Option<String>,
}

/// The roots of `sid`'s Files tree, main root first, from the reference catalog when it belongs
/// to this session's `(server, directory)`.
pub(crate) fn session_roots(host: &dyn FilesHost, sid: &str) -> Vec<FileRoot> {
    let Some(dir) = host.session_directory(sid).filter(|d| !d.is_empty()) else { return Vec::new() };
    if let Some(list) = host.session_root_snapshot(sid)
        && !list.roots.is_empty()
    {
        let roots: Vec<FileRoot> = list
            .roots
            .iter()
            .map(|root| FileRoot {
                display: root.display.clone(),
                alias: if root.is_main() { None } else { root.aliases.first().cloned() },
                dir: root.directory.clone(),
                api_id: root.root_id.clone(),
                root_key: root.root_key.clone(),
                base_name: root.base_name.clone(),
                worktree_name: root.worktree_name.clone(),
                aliases: root.aliases.clone(),
            })
            .collect();
        if !roots.is_empty() {
            return roots;
        }
    }
    let main_display = references::main_display(dir);
    let main = FileRoot {
        display: main_display.clone(),
        alias: None,
        dir: dir.to_owned(),
        api_id: "main".to_owned(),
        root_key: "main".to_owned(),
        base_name: main_display,
        worktree_name: None,
        aliases: Vec::new(),
    };
    let matching = host.live_server().is_some_and(|srv| {
        host.files().refs_key.as_ref().is_some_and(|(base, key_dir)| {
            base == srv.base.trim_end_matches('/') && opencode_kit::path::same(key_dir, dir)
        })
    });
    if matching && !host.files().refs.roots().is_empty() {
        let mut roots = vec![main];
        for root in references::panel_root_list(&host.files().refs, dir) {
            let base = references::main_display(&root.path);
            roots.push(FileRoot {
                display: root.display,
                alias: Some(root.alias.clone()),
                dir: root.path,
                api_id: format!("ref-{}", root.alias),
                root_key: root.alias.clone(),
                base_name: base,
                worktree_name: None,
                aliases: vec![root.alias],
            });
        }
        return roots;
    }
    vec![main]
}

/// Whether `sid`'s stored tree roots are the current ones for its session directory.
fn stored_roots(host: &dyn FilesHost, sid: &str) -> Vec<FileRoot> {
    let stored = host.files().sessions.get(sid).map(|ws| ws.roots.clone()).unwrap_or_default();
    let Some(dir) = host.session_directory(sid).filter(|d| !d.is_empty()) else { return stored };
    if stored.first().is_some_and(|main| main.alias.is_none() && opencode_kit::path::same(&main.dir, dir)) {
        stored
    } else {
        session_roots(host, sid)
    }
}

/// Updates `sid`'s stored tree roots from the current reference catalog; returns whether they
/// changed.
pub(crate) fn sync_roots(host: &mut dyn FilesHost, sid: &str) -> bool {
    let computed = session_roots(host, sid);
    if computed.is_empty() {
        return false;
    }
    let revision = host.session_root_snapshot(sid).map(|list| list.revision);
    let (previous, stale) = {
        let ws = host.files_mut().sessions.entry(sid.to_owned()).or_default();
        ws.roots_revision = revision;
        if ws.roots == computed {
            return false;
        }
        let previous: Vec<String> = ws.roots.iter().map(FileRoot::root_id).collect();
        let stale: Vec<String> = ws
            .roots
            .iter()
            .filter(|old| {
                !computed
                    .iter()
                    .any(|new| new.root_id() == old.root_id() && opencode_kit::path::same(&new.dir, &old.dir))
            })
            .map(FileRoot::root_id)
            .collect();
        for root in &computed {
            let id = root.root_id();
            if !previous.contains(&id) {
                ws.expanded_dirs.insert(id);
            }
        }
        ws.roots = computed;
        (previous, stale)
    };
    if !stale.is_empty() {
        host.files_mut().purge_roots(sid, &stale);
        if let Some(ws) = host.files_mut().sessions.get_mut(sid) {
            for root in &ws.roots {
                let id = root.root_id();
                if previous.contains(&id) && stale.contains(&id) {
                    ws.expanded_dirs.insert(id);
                }
            }
        }
    }
    true
}

/// Maps a canonical tree directory id (`@<display>` or `@<display>/<sub>`) to the server's
/// `(location directory, path relative to it, entry prefix)`, or a legacy bare path unchanged.
pub(crate) fn dir_target(roots: &[FileRoot], directory: &str, dir: &str) -> (String, String, Option<String>) {
    if let Some(root) = roots.iter().find(|root| root.root_id() == dir) {
        return (root.dir.clone(), String::new(), Some(format!("{}/", root.root_id())));
    }
    if let Some((display, rel)) = references::parse_reference_path(dir)
        && let Some(root) = roots.iter().find(|root| root.display == display)
    {
        return (root.dir.clone(), rel.to_owned(), Some(format!("@{display}/")));
    }
    (directory.to_owned(), dir.to_owned(), None)
}

/// A bare workspace-relative path names a file of the main root: with a namespaced tree it
/// becomes `@<main_display>/<path>` so tabs, documents, and tree selection share one id. Before
/// the tree loads on a live session the main display still comes from the session directory.
pub(crate) fn canonical_open_path(host: &dyn FilesHost, sid: &str, path: &str) -> String {
    if references::parse_reference_path(path).is_some() || crate::data::is_outside(path) {
        return path.to_owned();
    }
    let main = host
        .files()
        .sessions
        .get(sid)
        .and_then(|ws| ws.roots.first())
        .map(|root| root.display.clone())
        .or_else(|| {
            host.is_live()
                .then(|| host.session_directory(sid))
                .flatten()
                .filter(|dir| !dir.is_empty())
                .map(references::main_display)
        });
    match main {
        Some(display) => references::format_reference_path(&display, path),
        None => path.to_owned(),
    }
}

/// Resolves a Files path to the server folder and relative path it names: namespaced
/// `@<display>/<rel>` paths map through the session roots; bare paths keep the session folder.
pub fn resolve(host: &dyn FilesHost, sid: &str, path: &str) -> Option<ResolvedPath> {
    if let Some((display, rel)) = references::parse_reference_path(path) {
        let roots = stored_roots(host, sid);
        let root = roots.iter().find(|root| root.display == display)?;
        return Some(ResolvedPath {
            directory: root.dir.clone(),
            path: rel.to_owned(),
            root: Some(display.to_owned()),
            alias: root.alias.clone(),
        });
    }
    let dir = host.session_directory(sid)?;
    if !dir.is_empty() {
        return Some(ResolvedPath {
            directory: dir.to_owned(),
            path: path.to_owned(),
            root: None,
            alias: None,
        });
    }
    (!crate::data::is_virtual(path) && opencode_kit::path::is_absolute(path)).then(|| ResolvedPath {
        directory: String::new(),
        path: path.to_owned(),
        root: None,
        alias: None,
    })
}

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
    if !(host.files().refs.is_idle() || host.files().refs.is_failed()) {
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
        Ok(infos) => {
            host.files_mut().refs.load(&infos);
            let matching: Vec<String> = host
                .files()
                .sessions
                .keys()
                .filter(|sid| {
                    host.session_directory(sid)
                        .is_some_and(|dir| opencode_kit::path::same(dir, &answer.key.1))
                })
                .cloned()
                .collect();
            for sid in matching {
                let before: Vec<String> = host
                    .files()
                    .sessions
                    .get(&sid)
                    .map(|ws| ws.roots.iter().map(FileRoot::root_id).collect())
                    .unwrap_or_default();
                if sync_roots(host, &sid) {
                    spawn_added_roots(host, &sid);
                    rebuild_ready_tree(host, &sid);
                    // A restored tab under a root that arrived with this catalog was waiting as a
                    // loading placeholder; its path resolves now, so read it.
                    let added: Vec<String> = host
                        .files()
                        .sessions
                        .get(&sid)
                        .map(|ws| {
                            ws.roots.iter().map(FileRoot::root_id).filter(|id| !before.contains(id)).collect()
                        })
                        .unwrap_or_default();
                    let pending: Vec<String> = host
                        .files()
                        .sessions
                        .get(&sid)
                        .map(|ws| {
                            ws.docs
                                .iter()
                                .filter(|(path, doc)| {
                                    added.iter().any(|root| path.starts_with(&format!("{root}/")))
                                        && doc.content().is_loading()
                                })
                                .map(|(path, _)| path.clone())
                                .collect()
                        })
                        .unwrap_or_default();
                    for path in pending {
                        crate::ops::read_file(host, &sid, &path, false);
                    }
                }
            }
        }
        Err(_) => host.files_mut().refs.mark_failed(),
    }
    true
}

/// Lists any roots of `sid`'s tree that have not been listed yet, after the catalog added them.
pub(crate) fn spawn_added_roots(host: &mut dyn FilesHost, sid: &str) {
    let Some(srv) = host.live_server().cloned() else { return };
    let Some(directory) = host.session_directory(sid).map(str::to_owned).filter(|d| !d.is_empty()) else { return };
    let (roots, listed) = host
        .files()
        .sessions
        .get(sid)
        .map(|ws| (ws.roots.clone(), ws.listed_dirs.clone()))
        .unwrap_or_default();
    if roots.is_empty() {
        return;
    }
    let dirs: Vec<String> = roots
        .iter()
        .map(FileRoot::root_id)
        .filter(|id| !listed.contains(id))
        .collect();
    if dirs.is_empty() {
        return;
    }
    crate::ops::spawn_dir_batch(host, srv, sid.to_owned(), directory, dirs, false, 0);
}

/// Rebuilds `sid`'s tree at once when it is already ready, after its roots or root expansion
/// changed without a listing batch to follow.
pub(crate) fn rebuild_ready_tree(host: &mut dyn FilesHost, sid: &str) {
    let ready = host
        .files()
        .sessions
        .get(sid)
        .is_some_and(|ws| ws.tree_load.is_ready());
    if ready && let Some(ws) = host.files_mut().sessions.get_mut(sid) {
        ws.rebuild_tree();
        host.touch_files();
    }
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
