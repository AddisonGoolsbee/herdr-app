//! A restart that swaps instead of blinking: started with
//! `HERDR_APP_HANDOFF=<pid of the running Herdr>`, the new one takes over the
//! home's socket, opens its windows hidden, shows each once its tab and
//! terminals are attached, and stops the old Herdr after the first frame of
//! the last one. The old windows stay on screen until then.

use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

static OLD: AtomicI32 = AtomicI32::new(0);
static WAITING: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "macos")]
static OLD_CONTROL: std::sync::Mutex<Option<std::os::unix::net::UnixStream>> = std::sync::Mutex::new(None);

/// Reads the old Herdr's pid and removes it from the environment, so
/// programs this Herdr starts don't inherit it.
pub fn take() {
    let pid = std::env::var("HERDR_APP_HANDOFF").ok().and_then(|s| s.parse::<i32>().ok()).filter(|p| *p > 0);
    // SAFETY: still single threaded; nothing else reads the environment yet.
    unsafe { std::env::remove_var("HERDR_APP_HANDOFF") };
    if cfg!(target_os = "macos") && let Some(pid) = pid {
        #[cfg(target_os = "macos")]
        {
            *OLD_CONTROL.lock().unwrap() = std::os::unix::net::UnixStream::connect(crate::mods::app_dir().join("herdr-app.sock")).ok();
        }
        OLD.store(pid, Ordering::Relaxed);
    }
}

pub fn active() -> bool {
    OLD.load(Ordering::Relaxed) > 0
}

/// A window opening hidden, to wait for.
pub fn expect_window() {
    WAITING.fetch_add(1, Ordering::Relaxed);
}

#[cfg(target_os = "macos")]
pub fn present(window: &gpui::Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::AppKit(h) = handle.as_raw()
    {
        // GPUI owns the NSView for the lifetime of this window handle.
        let view = unsafe { h.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
        if let Some(native) = view.window() { native.orderBack(None); }
    }
}

#[cfg(target_os = "macos")]
fn old_front_window(pid: i32) -> Option<String> {
    use std::io::{BufRead, BufReader, Write};
    let mut stream = OLD_CONTROL.lock().unwrap().take()?;
    stream.set_read_timeout(Some(std::time::Duration::from_millis(500))).ok()?;
    stream.write_all(b"{\"status\":true}\n").ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let status: serde_json::Value = serde_json::from_str(&line).ok()?;
    if status["pid"].as_i64()? != i64::from(pid) { return None; }
    Some(status["window"].as_str()?.to_owned())
}

pub fn shown(_cx: &mut gpui::App) {
    if WAITING.fetch_sub(1, Ordering::Relaxed) != 1 {
        return;
    }
    let pid = OLD.swap(0, Ordering::Relaxed);
    #[cfg(target_os = "macos")]
    if pid > 0 {
        let old_front = old_front_window(pid);
        let front_pid = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication().map(|app| app.processIdentifier());
        if front_pid == Some(pid) && let Some(id) = old_front
            && let Some(w) = _cx.windows().into_iter().filter_map(|w| w.downcast::<crate::window::AppWindow>()).find(|w| w.read(_cx).is_ok_and(|v| v.id() == id))
        {
            let _ = w.update(_cx, |_, window, cx| { window.activate_window(); cx.activate(true); });
        }
        if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
            tracing::warn!("cannot stop the old Herdr {pid}: {}", std::io::Error::last_os_error());
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = pid;
}
