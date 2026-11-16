//! Where a window was: its size, its place on which display, and whether it
//! was maximized or full screen. Kept in its `window.json` so the next start
//! opens it the same way.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{App, Bounds, DisplayId, Pixels, Task, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

/// The first start's size.
const FIRST: (f32, f32) = (1280.0, 820.0);
/// Writes wait for a drag or resize to settle.
const SETTLE: Duration = Duration::from_millis(400);
/// How far right and down a new window opens from the one it copies.
const CASCADE: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Windowed,
    Maximized,
    Fullscreen,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    state: State,
    /// x, y, width, height of the window when not maximized (what un-maximizing
    /// goes back to), in the display's coordinates.
    bounds: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display: Option<String>,
}

/// One window's place: as last seen, and the folder its `window.json` is in.
pub struct Kept {
    dir: PathBuf,
    /// Written to disk once it settles.
    now: Option<Place>,
}

fn uuid(d: &dyn gpui::PlatformDisplay) -> Option<String> {
    d.uuid().ok().map(|u| u.to_string())
}

impl Kept {
    /// The place of the window `id`, as its last run left it.
    pub fn load(id: &str) -> Self {
        let dir = crate::windows::dir(id);
        let now = std::fs::read_to_string(dir.join("window.json")).ok().and_then(|s| serde_json::from_str(&s).ok());
        Kept { dir, now }
    }

    /// How to open the window: last time's place if its display is still there and
    /// the window's corner is on it, else last time's size centered; maximized or
    /// full screen as it was. Linux: always centered (Wayland doesn't let a window
    /// place itself, and X11 window managers shift it by their frame each time).
    pub fn initial(&self, cx: &App) -> (WindowBounds, Option<DisplayId>) {
        let Some(p) = self.now.clone() else {
            return (WindowBounds::Windowed(Bounds::centered(None, size(px(FIRST.0), px(FIRST.1)), cx)), None);
        };
        let [x, y, w, h] = p.bounds;
        let (w, h) = (w.max(480.0), h.max(320.0));
        let display = p.display.as_deref().and_then(|want| cx.displays().into_iter().find(|d| uuid(d.as_ref()).as_deref() == Some(want)));
        let at = point(px(x), px(y));
        let bounds = match &display {
            Some(d) if !cfg!(target_os = "linux") && d.bounds().contains(&at) => Bounds::new(at, size(px(w), px(h))),
            _ => Bounds::centered(display.as_ref().map(|d| d.id()), size(px(w), px(h)), cx),
        };
        let wb = match p.state {
            State::Windowed => WindowBounds::Windowed(bounds),
            State::Maximized => WindowBounds::Maximized(bounds),
            State::Fullscreen => WindowBounds::Fullscreen(bounds),
        };
        (wb, display.map(|d| d.id()))
    }

    /// Notes where the window is now; the place to write if it changed.
    fn note(&mut self, window: &Window, cx: &App) -> Option<Place> {
        let (state, b): (State, Bounds<Pixels>) = match window.inner_window_bounds() {
            WindowBounds::Windowed(b) => (State::Windowed, b),
            WindowBounds::Maximized(b) => (State::Maximized, b),
            WindowBounds::Fullscreen(b) => (State::Fullscreen, b),
        };
        let display = window.display(cx).and_then(|d| uuid(d.as_ref()));
        // Maximized on X11 reports the maximized size: keep the windowed one.
        let bounds = match (state, self.now.as_ref()) {
            (State::Windowed, _) | (_, None) => [f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height)],
            (_, Some(prev)) => prev.bounds,
        };
        let place = Place { state, bounds, display };
        if self.now.as_ref() == Some(&place) || b.size.width <= px(0.0) {
            return None;
        }
        self.now = Some(place.clone());
        Some(place)
    }

    /// After the window moved or resized: written once it settles (the task
    /// replaces the last one, which cancels it).
    pub fn changed(&mut self, window: &Window, cx: &App) -> Option<Task<()>> {
        let p = self.note(window, cx)?;
        let (dir, ex) = (self.dir.clone(), cx.background_executor().clone());
        Some(cx.background_executor().spawn(async move {
            ex.timer(SETTLE).await;
            write(&dir, &p);
        }))
    }

    /// Writes where the window `to`, a copy of this one, opens: the same size
    /// and display, a step right and down.
    pub fn cascade(&mut self, to: &str, window: &Window, cx: &App) {
        self.note(window, cx);
        if let Some(mut p) = self.now.clone() {
            p.bounds[0] += CASCADE;
            p.bounds[1] += CASCADE;
            write(&crate::windows::dir(to), &p);
        }
    }

    /// Writes it now (the window is closing).
    pub fn save(&mut self, window: &Window, cx: &App) {
        self.note(window, cx);
        if let Some(p) = &self.now {
            write(&self.dir, p);
        }
    }
}

fn write(dir: &Path, p: &Place) {
    if let Ok(s) = serde_json::to_string_pretty(p) {
        let _ = std::fs::create_dir_all(dir);
        let _ = crate::persist::write_atomic(&dir.join("window.json"), s + "\n");
    }
}
