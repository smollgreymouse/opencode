//! Turn-mode diff fetching and root/worktree attribution.

use std::collections::{HashMap, HashSet};

use opencode_kit::client::Server;
use opencode_kit::wire_error::WireError;

use super::review::{ChangeList, RefFetchState, ReviewFetchScope, ReviewFetchSpec, filter_change_list};

const REVIEW_DIFF_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Session root metadata used to label and filter a Turn diff's extra directories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnRootTarget {
    pub root_id: String,
    pub display: String,
    pub directory: String,
    pub base_directory: String,
    pub hidden: Vec<String>,
}

pub(super) struct TurnFetch {
    pub main: ChangeList,
    pub ref_lists: Vec<(String, ChangeList)>,
    pub ref_states: Vec<(String, RefFetchState)>,
    pub root_dirs: Vec<(String, String)>,
}

async fn fetch_turn_change_list(
    server: &Server,
    url: &str,
    scope: ReviewFetchScope,
) -> Result<(ChangeList, Vec<(String, String, String, ChangeList)>), WireError> {
    let parse = |bytes: &[u8]| {
        let parsed = match scope {
            ReviewFetchScope::SummaryOnly => super::diff_json::read_json_bytes_turn_summary_only(bytes),
            ReviewFetchScope::Full => super::diff_json::read_json_bytes_turn(bytes),
        }?;
        let roots = parsed
            .roots
            .into_iter()
            .map(|root| (root.root_id, root.display, root.directory, root.changes))
            .collect::<Vec<_>>();
        Ok((parsed.files, roots))
    };
    server.get_json_within_with(url, REVIEW_DIFF_TIMEOUT, parse).await
}

fn turn_directory_label(target: Option<&TurnRootTarget>, directory: &str, fallback: &str) -> String {
    if target.is_some_and(|root| opencode_kit::path::same(&root.base_directory, directory)) {
        return "main".to_owned();
    }
    let base = opencode_kit::path::basename(directory);
    if base.is_empty() { fallback.to_owned() } else { base.to_owned() }
}

fn unique_prefix(used: &mut HashSet<String>, base: String) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    let mut n = 2u32;
    loop {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

pub(super) async fn fetch_turn(
    server: &Server,
    spec: &ReviewFetchSpec,
    url: &str,
    scope: ReviewFetchScope,
) -> Result<TurnFetch, WireError> {
    let (mut main, roots) = fetch_turn_change_list(server, url, scope).await?;
    filter_change_list(&mut main, &spec.main_hidden);
    let primary = roots.iter().fold(HashMap::<String, String>::new(), |mut acc, (root_id, _, directory, _)| {
        let selected = spec
            .turn_roots
            .iter()
            .find(|target| &target.root_id == root_id)
            .map(|target| target.directory.clone())
            .unwrap_or_else(|| directory.clone());
        acc.entry(root_id.clone()).or_insert(selected);
        acc
    });
    let mut used = HashSet::new();
    let mut ref_lists = Vec::new();
    let mut ref_states = Vec::new();
    let mut root_dirs = Vec::new();
    for (root_id, display, directory, mut parsed) in roots {
        let target = spec.turn_roots.iter().find(|target| target.root_id == root_id);
        let is_primary = primary
            .get(&root_id)
            .is_some_and(|primary| opencode_kit::path::same(primary, &directory));
        let root_base = target
            .map(|target| target.display.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or(display.as_str());
        let prefix = if is_primary {
            root_base.to_owned()
        } else {
            format!("{root_base}/{}", turn_directory_label(target, &directory, &display))
        };
        let prefix = unique_prefix(&mut used, prefix);
        let hidden = match target {
            Some(target) if opencode_kit::path::same(&target.directory, &directory) => target.hidden.as_slice(),
            _ => &[],
        };
        filter_change_list(&mut parsed, hidden);
        let count = parsed.count;
        if !parsed.meta.is_empty() {
            root_dirs.push((prefix.clone(), directory));
            ref_lists.push((prefix.clone(), parsed));
        }
        ref_states.push((prefix, RefFetchState::Ready { count }));
    }
    Ok(TurnFetch { main, ref_lists, ref_states, root_dirs })
}
