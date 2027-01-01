use opencode_kit::client::Server;
use opencode_kit::model::{ConsoleMcp, PluginInfo, SkillInfo, console_mcps};
use opencode_kit::path::{same as same_path, trim as trim_path};

use super::ep_ok;

pub(super) async fn load_plugins(srv: &Server, dir: Option<&str>) -> Result<Vec<PluginInfo>, ()> {
    ep_ok(srv.list_plugins(dir).await).map(Option::unwrap_or_default)
}

pub(super) async fn load_skills(srv: &Server, dir: Option<&str>) -> Option<Vec<SkillInfo>> {
    srv.list_skills(dir).await.ok().map(|ep| ep.into_option().unwrap_or_default())
}

pub(super) fn is_default_dir(dir: &str, default_dir: Option<&str>) -> bool {
    let dir = trim_path(dir);
    dir.is_empty() || default_dir.is_some_and(|d| !d.is_empty() && same_path(dir, trim_path(d)))
}

pub(super) async fn load_console_sources(
    srv: &Server,
    active_dir: Option<&str>,
    default_dir: Option<&str>,
) -> Result<Vec<ConsoleMcp>, ()> {
    let Some(entries) = ep_ok(srv.config_entries(None).await)? else { return Ok(Vec::new()) };
    let active = match active_dir.filter(|d| !is_default_dir(d, default_dir)) {
        Some(dir) => ep_ok(srv.config_entries(Some(dir)).await)?,
        None => None,
    };
    Ok(console_mcps(&entries, active.as_deref()))
}
