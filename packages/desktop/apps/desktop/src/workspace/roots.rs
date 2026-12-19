//! Session-scoped worktree root switcher state for Files and Review.

use std::collections::{HashMap, HashSet};

use opencode_i18n::t;
use opencode_kit::references::{RootSwitchView, SessionRoot, SessionRootList};
use opencode_kernel::Slot;
use opencode_ui::popup::{Item, Menu};
use rune::Tx;

use crate::App;

#[derive(Clone, Debug, Default)]
pub struct RootsView {
    pub server_base: String,
    pub list: SessionRootList,
    pub worktrees: HashMap<String, Vec<String>>,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct RootsState {
    pub sessions: HashMap<String, RootsView>,
    pub asked: HashSet<(String, String)>,
}

pub static ROOTS: Slot<RootsState> = Slot::new();

fn server_base(app: &App) -> Option<String> {
    app.live_server_ref().map(|server| server.base.trim_end_matches('/').to_owned())
}

fn same_path(left: &str, right: &str) -> bool {
    opencode_kit::path::same(left, right)
}

fn worktree_label(root: &SessionRoot, directory: &str) -> String {
    if !root.is_main() && same_path(directory, &root.configured_directory) && !same_path(directory, &root.base_directory) {
        format!("{} · {}", root.base_name, root.display)
    } else if same_path(directory, &root.base_directory) {
        format!("{} · main", root.base_name)
    } else {
        let name = opencode_kit::path::basename(directory.trim_end_matches(['/', '\\']));
        format!("{} · {}", root.base_name, name)
    }
}

impl App {
    pub(crate) fn session_root_snapshot(&self, sid: &str) -> Option<&SessionRootList> {
        if !crate::session::meta::flags::any_server_flag(self, "worktree_roots") {
            return None;
        }
        let base = server_base(self)?;
        let state = self.kernel.slots.get(&ROOTS);
        let view = state.sessions.get(sid)?;
        (view.server_base == base && !view.list.roots.is_empty()).then_some(&view.list)
    }

    pub(crate) fn ensure_session_roots(&mut self, sid: &str) {
        if !crate::session::meta::flags::any_server_flag(self, "worktree_roots") {
            return;
        }
        let Some(server) = self.live_server_cloned() else { return };
        let base = server.base.trim_end_matches('/').to_owned();
        let key = (base.clone(), sid.to_owned());
        {
            let state = self.kernel.slots.get(&ROOTS);
            if state.asked.contains(&key) {
                return;
            }
            if state
                .sessions
                .get(sid)
                .is_some_and(|view| view.server_base == base && (view.loaded || view.loading))
            {
                return;
            }
        }
        {
            let state = self.kernel.slots.get_mut(&ROOTS);
            state.asked.insert(key.clone());
            let view = state.sessions.entry(sid.to_owned()).or_default();
            view.server_base = base.clone();
            view.loading = true;
            view.error = None;
        }
        let sid_async = sid.to_owned();
        let sid_apply = sid.to_owned();
        let base_apply = base.clone();
        self.job_async(move |srv| async move {
            let result = srv.session_roots(&sid_async).await;
            let mut worktrees = HashMap::new();
            if let Ok(list) = &result {
                for root in &list.roots {
                    if !root.is_git || root.project_id.is_empty() {
                        continue;
                    }
                    let body = serde_json::json!({ "projectID": root.project_id });
                    let _ = srv.write("POST", "/api/worktree/refresh", Some(body)).await;
                    if let Ok((dirs, _managed)) = srv.worktrees(&root.project_id, &root.base_directory).await {
                        let mut all = vec![root.base_directory.clone()];
                        for dir in dirs {
                            if !all.iter().any(|item| same_path(item, &dir)) {
                                all.push(dir);
                            }
                        }
                        if !all.iter().any(|item| same_path(item, &root.configured_directory)) {
                            all.push(root.configured_directory.clone());
                        }
                        worktrees.insert(root.root_id.clone(), all);
                    }
                }
            }
            let result = result.map_err(|error| error.to_string());
            Box::new(move |s: &mut App, tx: &mut Tx| {
                apply(s, &sid_apply, &base_apply, result, worktrees, tx);
            }) as crate::jobs::Apply
        });
    }

    pub(crate) fn root_switch_view(&self, sid: &str, key: &str) -> Option<RootSwitchView> {
        if !crate::session::meta::flags::any_server_flag(self, "worktree_roots") {
            return None;
        }
        let base = server_base(self)?;
        let state = self.kernel.slots.get(&ROOTS);
        let view = state.sessions.get(sid)?;
        if view.server_base != base || view.list.roots.is_empty() {
            return None;
        }
        let root = view.list.roots.iter().find(|root| root.matches_selector(key))?;
        Some(RootSwitchView {
            root_id: root.root_id.clone(),
            root_key: root.root_key.clone(),
            label: root.row_label(),
            detail: root.worktree_name.clone().unwrap_or_else(|| "main".to_owned()),
            selected_directory: root.directory.clone(),
            is_main: root.is_main(),
            can_switch: root.is_git,
        })
    }

    pub(crate) fn open_root_switch_menu(&mut self, sid: &str, key: &str, anchor: &str, tx: &mut Tx) {
        if !crate::session::meta::flags::any_server_flag(self, "worktree_roots") {
            return;
        }
        let Some(base) = server_base(self) else { return };
        let (root, worktrees) = {
            let state = self.kernel.slots.get(&ROOTS);
            let Some(view) = state.sessions.get(sid).filter(|view| view.server_base == base) else { return };
            let Some(root) = view.list.roots.iter().find(|root| root.matches_selector(key)).cloned() else {
                return;
            };
            let worktrees = view.worktrees.get(&root.root_id).cloned().unwrap_or_default();
            (root, worktrees)
        };
        if !root.is_git {
            crate::status_toast::fail(self, t!("rune.files.root.switchTitle").to_owned(), t!("rune.files.root.notGit").to_owned());
            return;
        }
        let mut menu = Menu::new(root.row_label()).min_width(220.0).gap(2.0);
        let mut seen = HashSet::new();
        for entry in &root.history {
            let directory = entry.directory.as_str();
            if !seen.insert(directory.to_owned()) {
                continue;
            }
            menu = menu.item(
                Item::new(format!("switch:{directory}"), worktree_label(&root, directory))
                    .checked(same_path(directory, &root.directory)),
            );
        }
        let all: Vec<String> = worktrees
            .into_iter()
            .filter(|directory| seen.insert(directory.clone()))
            .collect();
        if !all.is_empty() || !root.is_main() {
            let mut submenu = Menu::new(t!("rune.files.root.allWorktrees")).min_width(220.0).gap(2.0);
            for directory in all {
                submenu = submenu.item(
                    Item::new(format!("switch:{directory}"), worktree_label(&root, &directory))
                        .checked(same_path(&directory, &root.directory)),
                );
            }
            menu = menu.submenu("all-worktrees", t!("rune.files.root.allWorktrees"), submenu);
        }
        menu = menu
            .separator()
            .item(Item::new("create", t!("rune.files.root.createWorktree")));
        let sid = sid.to_owned();
        let root_id = root.root_id.clone();
        let is_main = root.is_main();
        let project_id = root.project_id.clone();
        let directory = root.directory.clone();
        crate::popup::open(self, menu, anchor.to_owned(), tx, move |s: &mut App, picked, tx| {
            let Some(picked) = picked else { return };
            if let Some(target) = picked.strip_prefix("switch:") {
                switch_root(s, &sid, &root_id, is_main, target, tx);
            } else if picked == "create" {
                create_root_worktree(s, &sid, &root_id, is_main, &project_id, &directory, tx);
            }
        });
    }
}

fn apply(
    s: &mut App,
    sid: &str,
    base: &str,
    result: Result<SessionRootList, String>,
    worktrees: HashMap<String, Vec<String>>,
    tx: &mut Tx,
) {
    {
        let state = &mut s.kernel.slots.get_mut(&ROOTS);
        state.asked.remove(&(base.to_owned(), sid.to_owned()));
        let view = state.sessions.entry(sid.to_owned()).or_default();
        if view.server_base != base {
            view.server_base = base.to_owned();
        }
        view.loading = false;
        match result {
            Ok(list) => {
                view.list = list;
                view.worktrees = worktrees;
                view.loaded = true;
                view.error = None;
            }
            Err(error) => {
                view.loaded = false;
                view.error = Some(error);
            }
        }
    }
    tx.instant();
}

fn normalized_dir(value: &str) -> String {
    let mut trimmed = value.trim().trim_end_matches(['/', '\\']).replace('\\', "/");
    if cfg!(target_os = "windows") { trimmed.make_ascii_lowercase(); }
    trimmed
}

fn inside(child: &str, parent: &str) -> bool {
    let (child, parent) = (normalized_dir(child), normalized_dir(parent));
    child != parent && child.strip_prefix(&parent).is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) fn hidden_root_dirs(s: &App, sid: &str, canonical: &str, _directory: &str) -> Vec<String> {
    let Some(base) = server_base(s) else { return Vec::new() };
    let state = s.kernel.slots.untracked(&ROOTS);
    let Some(view) = state.sessions.get(sid).filter(|view| view.server_base == base) else {
        return Vec::new();
    };
    let Some(root) = view.list.roots.iter().find(|root| {
        let key = canonical.split('/').next().unwrap_or(canonical).trim_start_matches('@');
        root.matches_selector(key)
    }) else {
        return Vec::new();
    };
    let root_dir = normalized_dir(&root.directory);
    let mut hidden: Vec<String> = Vec::new();
    for other in &view.list.roots {
        if other.root_id != root.root_id && inside(&other.configured_directory, &root_dir) {
            hidden.push(other.configured_directory.clone());
        }
    }
    if let Some(worktrees) = view.worktrees.get(&root.root_id) {
        for dir in worktrees {
            if inside(dir, &root_dir) {
                hidden.push(dir.clone());
            }
        }
    }
    for other in &view.list.roots {
        if other.project_id == root.project_id && other.root_id != root.root_id {
            if let Some(worktrees) = view.worktrees.get(&other.root_id) {
                for dir in worktrees {
                    if inside(dir, &root_dir) {
                        hidden.push(dir.clone());
                    }
                }
            }
        }
    }
    let prefix = format!("{root_dir}/");
    let mut relative: Vec<String> = hidden
        .into_iter()
        .filter(|dir| inside(dir, &root_dir))
        .filter_map(|dir| normalized_dir(&dir).strip_prefix(&prefix).map(str::to_owned))
        .collect();
    relative.sort();
    relative.dedup();
    relative
}

pub(crate) fn invalidate(s: &mut App, sid: Option<&str>) {
    {
        let state = &mut s.kernel.slots.get_mut(&ROOTS);
        if let Some(sid) = sid {
            state.asked.retain(|(_, id)| id != sid);
            if let Some(view) = state.sessions.get_mut(sid) {
                view.loaded = false;
            }
        } else {
            state.asked.clear();
            for view in state.sessions.values_mut() {
                view.loaded = false;
            }
        }
    }
}

fn apply_list(s: &mut App, sid: &str, base: &str, list: SessionRootList, tx: &mut Tx) {
    let worktrees = {
        let state = s.kernel.slots.get(&ROOTS);
        state.sessions.get(sid).map(|view| view.worktrees.clone()).unwrap_or_default()
    };
    apply(s, sid, base, Ok(list), worktrees, tx);
}

fn switch_root(s: &mut App, sid: &str, root_id: &str, is_main: bool, directory: &str, tx: &mut Tx) {
    let Some(base) = server_base(s) else { return };
    let sid_async = sid.to_owned();
    let sid_apply = sid.to_owned();
    let directory_async = directory.to_owned();
    let root_async = root_id.to_owned();
    tx.instant();
    s.job_async(move |srv| async move {
        let result: Result<Option<SessionRootList>, String> = if is_main {
            srv.move_session(&sid_async, &directory_async)
                .await
                .map(|_| None)
                .map_err(|error| error.to_string())
        } else {
            srv.session_root_switch(&sid_async, &root_async, &directory_async)
                .await
                .map(Some)
                .map_err(|error| error.to_string())
        };
        Box::new(move |s: &mut App, tx: &mut Tx| {
            match result {
                Ok(Some(list)) => apply_list(s, &sid_apply, &base, list, tx),
                Ok(None) => {
                    invalidate(s, Some(&sid_apply));
                    s.ensure_session_roots(&sid_apply);
                    tx.instant();
                }
                Err(error) => crate::status_toast::fail(s, t!("rune.files.root.switchFailed").to_owned(), error),
            }
        }) as crate::jobs::Apply
    });
}

fn create_root_worktree(
    s: &mut App,
    sid: &str,
    root_id: &str,
    is_main: bool,
    project_id: &str,
    from: &str,
    tx: &mut Tx,
) {
    let Some(base) = server_base(s) else { return };
    let sid_async = sid.to_owned();
    let sid_apply = sid.to_owned();
    let root_async = root_id.to_owned();
    let project_async = project_id.to_owned();
    let from_async = from.to_owned();
    tx.instant();
    s.job_async(move |srv| async move {
        let result: Result<Option<SessionRootList>, String> = async {
            let created = srv
                .create_worktree(&project_async, &from_async, None)
                .await
                .map_err(|error| error.to_string())?;
            if is_main {
                srv.move_session(&sid_async, &created)
                    .await
                    .map(|_| None)
                    .map_err(|error| error.to_string())
            } else {
                srv.session_root_switch(&sid_async, &root_async, &created)
                    .await
                    .map(Some)
                    .map_err(|error| error.to_string())
            }
        }
        .await;
        Box::new(move |s: &mut App, tx: &mut Tx| match result {
            Ok(Some(list)) => apply_list(s, &sid_apply, &base, list, tx),
            Ok(None) => {
                invalidate(s, Some(&sid_apply));
                s.ensure_session_roots(&sid_apply);
                tx.instant();
            }
            Err(error) => crate::status_toast::fail(s, t!("rune.files.root.createFailed").to_owned(), error),
        }) as crate::jobs::Apply
    });
}
