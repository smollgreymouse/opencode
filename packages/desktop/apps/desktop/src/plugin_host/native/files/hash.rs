//! The state `Workspace.Version*` hashes for a session: the tree header, every open document's
//! reading state (scroll, zoom, find) and the maps that hold them.

use std::hash::{Hash, Hasher};

use crate::App;

/// Streams `StageZoom`'s `Debug` output directly into `h` without heap allocation (its `zoom`,
/// `pan`, `gesture`, and `geom` fields are private inside `rune_kit`).
fn hash_stage_zoom(zoom: &rune_kit::StageZoom, h: &mut impl Hasher) {
    use std::fmt::Write as _;
    struct HashFmt<'a, H>(&'a mut H);
    impl<H: Hasher> std::fmt::Write for HashFmt<'_, H> {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            self.0.write(s.as_bytes());
            Ok(())
        }
    }
    let ok = write!(HashFmt(h), "{zoom:?}").is_ok();
    h.write_u8(if ok { 0xff } else { 0xfe });
}

pub(super) fn hash_tree_header(w: &crate::files::SessionFiles, h: &mut impl Hasher) {
    (
        w.tree_load.is_ready(),
        w.tree_load.is_failed(),
        w.tree_rev,
        w.tree.visible_len(),
        w.known_files.len(),
        w.known_dirs.len(),
        w.expanded_dirs.len(),
        &w.search,
        &w.highlighted_filter_path,
    )
        .hash(h);
}

pub(super) fn hash_doc_state(
    w: &crate::files::SessionFiles,
    path: &str,
    d: &opencode_code_view::CodeDocState,
    h: &mut impl Hasher,
) {
    (
        d.rev,
        d.content(),
        d.wrap(),
        d.line_count(),
        d.find_open(),
        d.match_count(),
        d.active_match_index(),
        d.text().len(),
        (rune_kit::syntax::web_ready_generation(), rune_kit::mermaid::web_ready_generation()),
    )
        .hash(h);
    (&d.find_input.text, d.find_input.focused).hash(h);
    if d.find_open() {
        w.file_matches(path, d).hash(h);
    }
}

pub(super) fn hash_image_state(img: &crate::files::image::FileImage, h: &mut impl Hasher) {
    let shown = img.shown();
    (shown.id(), shown.is_ready(), shown.size(), img.shows()).hash(h);
    hash_stage_zoom(&img.zoom, h);
}

pub(super) fn hash_pdf_state(app: &App, session: &str, path: &str, pdf: &opencode_feature_files::pdf::FilePdf, h: &mut impl Hasher) {
    (pdf.size, pdf.bytes.is_some(), crate::surfaces::files::pdf::doc_version_stamp(app, session, path)).hash(h);
}

pub(super) fn hash_path_map<V>(
    map: &std::collections::HashMap<String, V>,
    mut f: impl FnMut(&str, &V, &mut std::hash::DefaultHasher),
    h: &mut impl Hasher,
) {
    let mut acc = super::super::UnorderedHash::default();
    for (path, val) in map {
        let mut eh = std::hash::DefaultHasher::new();
        path.hash(&mut eh);
        f(path, val, &mut eh);
        acc.insert_hash(eh.finish());
    }
    acc.finish_into(h);
}
