//! Kernel feature registration for the Files panel engine: its slots, the video lightbox overlay
//! and the polls it schedules.

use opencode_kernel::{Feature, KernelBuilder};

use super::{FILES, html_preview, pdf, split};
use crate::App;

/// Kernel feature registration for the Files panel engine.
pub struct FilesFeature;

impl Feature<App> for FilesFeature {
    fn id(&self) -> &'static str {
        "feature.files"
    }

    fn register(&self, builder: &mut KernelBuilder<App>) {
        builder.register_slot(&split::WORKSPACE_CODE_SPLIT);
        #[cfg(not(all(target_arch = "wasm32", rune_wasm_split)))]
        builder.register_slot(&FILES);
        builder.register_slot(&pdf::PDF_PREVIEWS);
        builder.register_slot(&html_preview::HTML_PREVIEWS);
        builder.register_overlay(
            opencode_kernel::OverlayRegistration::<App>::new("overlay.files.video")
                .with_render(crate::overlays::layer::MEDIA_LIGHTBOX, |s, cx| {
                    split::ready_module(s).map_or_else(Vec::new, |m| {
                        (m.render_video_overlay)(s, &crate::palette::pal(s.dark(cx)), cx)
                    })
                })
                .above("overlay.tool_details")
                .with_key(|s, ev, tx| split::ready_module(s).is_some_and(|m| (m.key_video_overlay)(s, ev, tx))),
        );
        builder.add_setup("files.split_waker", |s, w| {
            rune::split::set_stale_build_waker(w.clone());
            s.kernel.slots.get_or_default_mut_untracked(&split::WORKSPACE_CODE_SPLIT).set_waker(w.clone());
            #[cfg(not(all(target_arch = "wasm32", rune_wasm_split)))]
            split::init_eager(s, w);
            #[cfg(all(target_arch = "wasm32", rune_wasm_split))]
            let _ = w;
        });
        // Precaution: reads `active_session_id()`, which `jobs.poll` closures may mutate.
        builder
            .schedule(crate::tick::stage::INGEST_PAGES, "files.reply_links", |s, _, tx| {
                split::ready_module(s).is_some_and(|m| (m.poll_reply_links)(s, tx))
            })
            .after("jobs.poll");
        builder
            .schedule(crate::tick::stage::REACT_PANELS, "files.split", |s, _, tx| {
                #[cfg(all(target_arch = "wasm32", rune_wasm_split))]
                crate::surfaces::code_view::install_workspace_code_unicode_when_loaded();
                let changed = split::poll(s, tx);
                #[cfg(all(target_arch = "wasm32", rune_wasm_split))]
                crate::surfaces::code_view::install_workspace_code_unicode_when_loaded();
                changed
            })
            .after("panels.poll");
        // Known/precaution: `files.poll` (`finish_file_link`) can open a side tab mutating
        // `panels::SIDE`, while `review.poll` reads `side_open()` (`should_refresh_on_poll`).
        builder
            .schedule(crate::tick::stage::REACT_PANELS, "files.poll", |s, _, tx| {
                #[cfg(all(target_arch = "wasm32", rune_wasm_split))]
                crate::surfaces::code_view::install_workspace_code_unicode_when_loaded();
                crate::plugin_host::native::files::poll(s, tx)
            })
            .after("review.poll");
    }
}
