//! [`FilesPane`] construction, split from the crate root for the 800-line file cap.

use super::*;

impl Default for FilesPane {
    fn default() -> Self {
        Self {
            sessions: HashMap::new(),
            shared_dirs: HashMap::new(),
            replies: Default::default(),
            media: Default::default(),
            spoken_match: None,
            empty_doc: CodeDocState::default(),
            empty_session: SessionFiles::default(),
            filter: TextEdit::new(""),
            wrap: markdown::WrapPrefs::default(),
            read_width: markdown::ReadWidth::default(),
            reads: Default::default(),
            read_servers: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            auth_videos: Default::default(),
            downloads: Default::default(),
            watches: Default::default(),
            shown: None,
            shown_watched: None,
            shown_side_open: false,
            last_vis_stamp: std::cell::Cell::new(None),
            deferred_trims: std::cell::Cell::new(poll::TrimDeferred::None),
            shown_visible: Vec::new(),
            shown_session: None,
            shown_trees: Vec::new(),
            dir_results: std::sync::mpsc::channel(),
            pending_dir_batches: std::cell::Cell::new(0),
            find_fetches: HashMap::new(),
            find_seq: 0,
            deferred_search: None,
            refs: opencode_kit::references::ReferenceCatalog::default(),
            refs_key: None,
            refs_asked: None,
            refs_fetch: opencode_kit::async_task::AsyncLatest::default(),
            images: None,
            image_seq: 0,
            doc_seq: 0,
            mounted_image_pins: VecDeque::new(),
            pending_mounted_images: Default::default(),
            pending_script_reads: Default::default(),
            mounted_script_pins: Default::default(),
            waker: None,
            spare_zoom: rune_kit::StageZoom::default(),
            stage_size: Default::default(),
            fullscreen_video: None,
            window_full_screen: std::cell::Cell::new(false),
            restoring_window_fs: std::cell::Cell::new(false),
        }
    }
}
