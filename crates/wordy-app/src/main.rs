//! Wordy: a private writing desk. Entry point.
// A release build on Windows is a GUI program: no console window behind it.
// Debug builds keep the console so logs and the CI launch check can read them.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod describe;
mod icons;
mod keys;
mod layout;
mod lock;
mod menus;
mod panels;
mod prefs;
mod projects;
mod side_panels;
mod startup;
mod sync;
mod unsaved;
mod updates;
mod workspace;

use std::borrow::Cow;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("wordy=info")),
        )
        .init();

    if updates::handle_args() {
        return;
    }

    let app = gpui_kit::application().with_assets(icons::WordyAssets);
    app.on_reopen(app::reopen);
    app.run(|cx| {
        load_fonts(cx);
        prefs::load_user_fonts(cx);
        gpui_kit::init(cx);
        wordy_editor::init(cx);
        app::init(cx);
        if cfg!(target_os = "macos") {
            menus::init(cx);
        }
        panels::bar::init(cx);
        let notice = updates::init(cx);
        app::open_main_window(notice, cx);
    });
}

/// The one bundled serif, used by the editor and (later) the PDF export.
fn load_fonts(cx: &mut gpui_kit::App) {
    let fonts: Vec<Cow<'static, [u8]>> = wordy_export::fonts::ALL.iter().map(|b| Cow::Borrowed(*b)).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        tracing::error!("could not load bundled fonts: {e:#}");
    }
}
