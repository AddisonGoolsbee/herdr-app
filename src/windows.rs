//! The app's windows: which is which, and where each keeps what is its own.

use gpui::*;
use std::path::PathBuf;

/// The first window. Later ones are numbered: "2", "3", ...
pub const MAIN: &str = "main";

/// Where the window `id` keeps what is its own: its place (`window.json`),
/// what it showed (`view.json`), the windows its layouts keep (`windows.json`)
/// and the clicks on its layouts (`layouts/.state/`). The main window's is the
/// home itself; everything else in the home is every window's.
pub fn dir(id: &str) -> PathBuf {
    let home = crate::mods::app_dir();
    if id == MAIN { home } else { home.join("windows").join(id) }
}

/// Opens the window `id`, on a connected core.
pub fn open(core: std::sync::Arc<crate::hc::Core>, id: &str, cx: &mut App) {
    let (window_bounds, display_id) = crate::place::Kept::load(id).initial(cx);
    let options = WindowOptions {
        window_bounds: Some(window_bounds),
        display_id,
        // macOS: always see-through, so a layout can draw its own title bar
        // live; the app drags the window (window/titlebar.rs).
        titlebar: Some(TitlebarOptions {
            title: Some("Herdr".into()),
            // Windows: hidden for good (it can't change live); the app draws it.
            appears_transparent: cfg!(any(target_os = "macos", windows)),
            traffic_light_position: cfg!(target_os = "macos").then(|| point(px(12.0), px(7.0))),
        }),
        app_owns_titlebar_drag: cfg!(target_os = "macos"),
        // Linux: open with the title bar the shipped layouts draw. Turning the
        // system's off on the first render, while KWin maps the window, shrinks
        // it to 20x20; turning it on later (a "system" layout) is fine.
        window_decorations: Some(WindowDecorations::Client),
        // Herdr Dev and other side-by-side builds get their own dock icon.
        app_id: Some(std::env::var("HERDR_APP_ID").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "herdr-app".into())),
        ..Default::default()
    };
    let id = id.to_owned();
    cx.open_window(options, |window, cx| cx.new(|cx| crate::window::AppWindow::new(core, id, window, cx)))
        .expect("cannot open the Herdr window");
    cx.activate(true);
}
