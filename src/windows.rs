//! The app's windows: which is which, and where each keeps what is its own.

use crate::window::AppWindow;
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

pub fn restore(core: std::sync::Arc<crate::hc::Core>, cx: &mut App) {
    for id in to_restore() {
        open(core.clone(), &id, cx);
    }
}

fn main_closed() -> PathBuf {
    dir(MAIN).join("windows/main.closed")
}

pub(super) fn to_restore() -> Vec<String> {
    let mut ids = kept();
    if ids.is_empty() || !main_closed().exists() {
        ids.insert(0, MAIN.into());
    }
    ids
}

/// The numbered windows that have a folder, lowest first: the ones open at
/// the last quit (a window closed for good is forgotten).
pub fn kept() -> Vec<String> {
    let entries = std::fs::read_dir(crate::mods::app_dir().join("windows")).into_iter().flatten().flatten();
    let mut ids: Vec<u32> = entries
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.parse().ok().filter(|n: &u32| *n >= 2 && n.to_string() == name)
        })
        .collect();
    ids.sort();
    ids.into_iter().map(|n| n.to_string()).collect()
}

/// The ids of the open windows. `this`, the window asking, is in the middle
/// of an update and can't be read: it comes as given.
pub fn ids(this: &str, cx: &App) -> Vec<String> {
    let mut ids: Vec<String> = cx.windows().into_iter().filter_map(|w| Some(w.downcast::<AppWindow>()?.read(cx).ok()?.id().to_owned())).collect();
    ids.push(this.to_owned());
    ids.sort_by_key(|id| (id != MAIN, id.parse::<u32>().ok()));
    ids.dedup();
    ids
}

/// Whether an app window other than `window` is open.
pub fn others_open(window: &Window, cx: &App) -> bool {
    let this = window.window_handle().window_id();
    cx.windows().into_iter().any(|w| w.window_id() != this && w.downcast::<AppWindow>().is_some())
}

/// A new window starts as a copy of the window `from`: what it showed and
/// the clicks on its layouts (not the windows its layouts keep). Its place
/// is the caller's to write. Returns its id: the lowest number from 2 that no
/// open window and no kept folder has.
pub fn copy(from: &str, cx: &App) -> String {
    let open = ids(from, cx);
    let id = (2u32..).map(|n| n.to_string()).find(|id| !open.contains(id) && !dir(id).exists()).expect("a free window number");
    let (src, dst) = (dir(from), dir(&id));
    let _ = std::fs::create_dir_all(dst.join("layouts/.state"));
    let _ = std::fs::copy(src.join("view.json"), dst.join("view.json"));
    let _ = std::fs::copy(src.join("zoom.json"), dst.join("zoom.json"));
    for e in std::fs::read_dir(src.join("layouts/.state")).into_iter().flatten().flatten() {
        let _ = std::fs::copy(e.path(), dst.join("layouts/.state").join(e.file_name()));
    }
    id
}

/// A numbered window closed for good: its folder goes.
pub fn forget(id: &str) {
    if id == MAIN {
        if !kept().is_empty() {
            let _ = std::fs::write(main_closed(), []);
        }
    } else {
        let _ = std::fs::remove_dir_all(dir(id));
    }
}

/// Opens the window `id`, on a connected core.
pub fn open(core: std::sync::Arc<crate::hc::Core>, id: &str, cx: &mut App) {
    if id == MAIN {
        let _ = std::fs::remove_file(main_closed());
    }
    let (window_bounds, display_id) = crate::place::Kept::load(id).initial(cx);
    let hidden = crate::handoff::active();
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
        show: !hidden,
        focus: !hidden,
        ..Default::default()
    };
    let id = id.to_owned();
    cx.open_window(options, |window, cx| cx.new(|cx| {
        let mut w = crate::window::AppWindow::new(core, id, window, cx);
        if hidden {
            crate::handoff::expect_window();
            w.show_when_ready(window, cx);
        }
        w
    }))
    .expect("cannot open the Herdr window");
    if !hidden {
        cx.activate(true);
    }
}
