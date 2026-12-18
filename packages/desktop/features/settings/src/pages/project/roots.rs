//! Project › Roots: manage the project's OpenCode-side multi-root reference directories
//! (`experimental.references` on `Project.UpdateInput`). Config-document and Harr references are
//! not edited here; panels merge them through `/api/reference`.

use opencode_i18n::t;
use opencode_kit::model::{ManagedReference, Project, project_meta};
use opencode_kit::servers::ServerKey;
use opencode_ui::palette::{Pal, kit};
use opencode_ui::widgets;
use rune::{Align, El, TextEdit, TextStyle, Tx, col, row, text};
use rune_kit::{ButtonVariant, TextInput};
use rune_theme_opencode::icons as ic;
use serde_json::{Value, json};

use crate::host::SettingsHost;
use crate::pages::{Page, header_with, page};

use super::{Field, Tab};

const LABEL: TextStyle = TextStyle::new(13.0, 530.0).lh(16.0);
const COPY: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0);

#[derive(Default)]
pub struct Row {
    pub alias: TextEdit,
    pub path: String,
    pub description: TextEdit,
}

#[derive(Default)]
pub struct State {
    pub server: Option<ServerKey>,
    pub project_id: String,
    pub dir: String,
    pub rows: Vec<Row>,
    pub sent: Vec<ManagedReference>,
    pub saving: bool,
    pub failed: bool,
    pub error: Option<String>,
}

impl State {
    fn set_from(&mut self, refs: &[ManagedReference]) {
        self.rows = refs
            .iter()
            .map(|r| Row {
                alias: TextEdit::new(&r.name),
                path: r.path.clone(),
                description: TextEdit::new(&r.description),
            })
            .collect();
        self.sent = refs.to_vec();
    }
}

/// Fills the Roots editor for `dir`'s project on the active server when it opens or switches.
pub(crate) fn load(s: &mut dyn SettingsHost, dir: &str) {
    let server = s.active_server_key();
    let Some(x) = super::project(s, dir).cloned() else { return };
    let st = &mut s.settings_pages_mut().project.roots;
    if st.server.as_ref() == Some(&server) && st.project_id == x.id && st.dir == dir {
        return;
    }
    let refs = project_meta(&x.id).references;
    st.server = Some(server);
    st.project_id = x.id;
    st.dir = dir.to_owned();
    st.set_from(&refs);
    st.saving = false;
    st.failed = false;
    st.error = None;
}

/// The server accepted the roots patch for `id`: resync the rows and clear save state.
pub(crate) fn apply_saved(s: &mut dyn SettingsHost, id: &str) {
    let st = &mut s.settings_pages_mut().project.roots;
    if st.project_id != id {
        return;
    }
    let refs = project_meta(id).references;
    st.set_from(&refs);
    st.saving = false;
    st.failed = false;
    st.error = None;
}

/// The server rejected the roots patch: show the message under the editor.
pub(crate) fn apply_failed(s: &mut dyn SettingsHost, id: &str, message: String) {
    let st = &mut s.settings_pages_mut().project.roots;
    if st.project_id != id {
        return;
    }
    st.saving = false;
    st.failed = true;
    st.error = Some(message);
}

fn alias_from_path(path: &str) -> String {
    let base = opencode_kit::path::basename(path);
    let cleaned: String = base
        .chars()
        .map(|ch| {
            if ch == '/' || ch == '\\' || ch.is_whitespace() || ch == '`' || ch == ',' {
                '-'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() { "root".to_owned() } else { trimmed.to_owned() }
}

fn add_folder<H: SettingsHost + 'static>(s: &mut H, tx: &mut Tx) {
    let st = &s.settings_pages().project.roots;
    let (server, dir, project_id) = match (st.server.clone(), st.dir.clone(), st.project_id.clone()) {
        (Some(server), dir, id) if !id.is_empty() => (server, dir, id),
        _ => return,
    };
    let options = rune::FileDialogOptions {
        title: t!("project.settings.roots.add").into(),
        directory: (!dir.is_empty()).then(|| std::path::PathBuf::from(&dir)),
        ..Default::default()
    };
    tx.open_folder(options, move |s: &mut H, result, tx| {
        let Ok(Some(path)) = result else { return };
        let path = path.to_string_lossy().into_owned();
        let alias = alias_from_path(&path);
        let st = &mut s.settings_pages_mut().project.roots;
        if st.server.as_ref() != Some(&server) || st.project_id != project_id {
            return;
        }
        st.rows.push(Row { alias: TextEdit::new(&alias), path, description: TextEdit::new("") });
        tx.instant();
    });
}

fn remove_row<H: SettingsHost + 'static>(s: &mut H, index: usize, tx: &mut Tx) {
    let st = &mut s.settings_pages_mut().project.roots;
    if index < st.rows.len() {
        st.rows.remove(index);
        tx.instant();
    }
}

fn save<H: SettingsHost + 'static>(s: &mut H, tx: &mut Tx) {
    let server = s.active_server_key();
    let st = &s.settings_pages().project.roots;
    if st.saving || st.project_id.is_empty() {
        return;
    }
    let (id, dir) = (st.project_id.clone(), st.dir.clone());
    let page_roots = matches!(&s.settings_pages().page, Page::Project(page_dir, Tab::Roots) if page_dir == &dir);
    let dialog_roots = s
        .settings_pages()
        .project
        .edit_dialog
        .as_ref()
        .is_some_and(|d| d.dir == dir && d.tab == Tab::Roots);
    if !page_roots && !dialog_roots {
        return;
    }
    let references: Vec<Value> = st
        .rows
        .iter()
        .filter(|row| !row.alias.text.trim().is_empty() || !row.path.is_empty())
        .map(|row| {
            let mut obj = serde_json::Map::new();
            obj.insert("name".into(), json!(row.alias.text.trim()));
            obj.insert("path".into(), json!(row.path));
            let description = row.description.text.trim();
            if !description.is_empty() {
                obj.insert("description".into(), json!(description));
            }
            Value::Object(obj)
        })
        .collect();
    let st = &mut s.settings_pages_mut().project.roots;
    st.saving = true;
    st.failed = false;
    st.error = None;
    tx.instant();
    super::patch(s, server, &id, Field::Roots, json!({ "experimental": { "references": references } }));
}

fn text_button<H: SettingsHost + 'static>(p: &Pal, key: String, label: String, run: impl Fn(&mut H, &mut Tx) + 'static) -> El {
    widgets::button(label, ButtonVariant::GhostMuted)
        .on_press(move |s: &mut H, tx: &mut Tx| run(s, tx))
        .build(&kit(p))
        .key(key)
}

/// The Roots tab body: managed roots editor, add/save actions and any save error.
pub(crate) fn view<H: SettingsHost + 'static>(s: &H, p: &Pal, x: &Project) -> El {
    let title = t!("project.settings.roots.title");
    let desc = t!("project.settings.roots.description");
    page(p, "settings-project-roots-page", header_with(p, &title, &desc, None), body(s, p, x))
}

/// The Roots editor without the page header, shared by the tab and the Edit project modal.
pub(crate) fn body<H: SettingsHost + 'static>(s: &H, p: &Pal, x: &Project) -> El {
    let st = &s.settings_pages().project.roots;
    let _ = x;
    let save_button = widgets::button(t!("project.settings.roots.save"), ButtonVariant::Neutral)
        .on_press(|s: &mut H, tx: &mut Tx| save(s, tx))
        .build(&kit(p));
    let mut body = col().key("settings-project-roots-body").w_full().padding(16.0).gap(16.0)
        .child(text(t!("project.settings.roots.description")).font(COPY).color(p.muted).wrap());
    let mut card = col()
        .key("settings-project-roots-list")
        .w_full()
        .radius(8.0)
        .fill(p.layer1)
        .box_shadow(Pal::ring_in(p.border_muted))
        .clip_rounded(8.0);
    if st.rows.is_empty() {
        card = card.child(
            col()
                .key("settings-project-roots-empty")
                .w_full()
                .px(16.0)
                .py(20.0)
                .child(text(t!("project.settings.roots.empty")).font(COPY).color(p.muted).wrap()),
        );
    } else {
        for (i, row_state) in st.rows.iter().enumerate() {
            let alias_input = TextInput::new(&row_state.alias)
                .placeholder(t!("project.settings.roots.alias"))
                .label(t!("project.settings.roots.alias"))
                .width(Some(180.0))
                .text_style(LABEL)
                .height(28.0)
                .on_edit(move |s: &mut H| &mut s.settings_pages_mut().project.roots.rows[i].alias)
                .build(&kit(p))
                .key(format!("settings-root-alias-{i}"));
            let description_input = TextInput::new(&row_state.description)
                .placeholder(t!("project.settings.roots.descriptionLabel"))
                .label(t!("project.settings.roots.descriptionLabel"))
                .width(Some(220.0))
                .text_style(LABEL)
                .height(28.0)
                .on_edit(move |s: &mut H| &mut s.settings_pages_mut().project.roots.rows[i].description)
                .build(&kit(p))
                .key(format!("settings-root-description-{i}"));
            let remove = text_button::<H>(p, format!("settings-root-remove-{i}"), t!("project.settings.roots.remove").to_owned(), move |s, tx| {
                remove_row(s, i, tx)
            });
            let entry = col()
                .key(format!("settings-root-row-{i}"))
                .w_full()
                .px(16.0)
                .py(12.0)
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .align(Align::Center)
                        .child(alias_input)
                        .child(text(row_state.path.clone()).font(COPY).color(p.muted).grow(1.0).shrink().min_w(0.0).truncate())
                        .child(remove),
                )
                .child(description_input)
                .children((i + 1 < st.rows.len()).then(|| rune::el().w_full().h(0.5).fill(p.border)));
            card = card.child(entry);
        }
    }
    body = body.child(card);
    let actions = row().w_full().gap(8.0).align(Align::Center)
        .child(
            widgets::button(t!("project.settings.roots.add"), ButtonVariant::Neutral)
                .icon(&ic::PLUS)
                .on_press(|s: &mut H, tx: &mut Tx| add_folder(s, tx))
                .build(&kit(p)),
        )
        .child(rune::spacer())
        .child(save_button);
    body = body.child(actions);
    if st.saving {
        body = body.child(text(t!("project.settings.roots.saving")).font(COPY).color(p.muted));
    }
    if let Some(error) = &st.error {
        body = body.child(
            text(error.clone())
                .key("settings-project-roots-error")
                .role("alert")
                .font(COPY)
                .color(p.danger)
                .wrap(),
        );
    }
    body
}
