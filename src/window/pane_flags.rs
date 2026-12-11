use super::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mark { Flag, Dim }

/// Flagged and dimmed panes, shared by every window, keyed by terminal address (else pane id).
/// A pane holds at most one mark, and a flag always replaces a dim. Saved in the app home so
/// marks survive a restart. Flashes (pane.flash) live here too, so every window redraws them,
/// but only in memory.
#[derive(Default)]
struct Flags {
    marks: HashMap<String, Mark>,
    flashes: HashMap<String, Instant>,
}
impl Global for Flags {}

const FLASH: Duration = Duration::from_millis(600);

fn path() -> PathBuf {
    mods::app_dir().join("pane-marks.json")
}

fn load() -> Flags {
    let path = path();
    let Ok(text) = std::fs::read_to_string(&path) else { return Flags::default() };
    match serde_json::from_str(&text) {
        Ok(marks) => Flags { marks, ..Default::default() },
        Err(e) => {
            tracing::warn!("{}: {e}", path.display());
            Flags::default()
        }
    }
}

fn save(cx: &App) {
    let marks: BTreeMap<_, _> = cx.try_global::<Flags>().map(|f| f.marks.iter().collect()).unwrap_or_default();
    write_atomic(&path(), &(serde_json::to_string_pretty(&marks).unwrap_or_default() + "\n"));
}

pub(super) fn key(n: &Node) -> &str {
    n.terminal().unwrap_or(&n.id)
}

fn mark(key: &str, cx: &App) -> Option<Mark> {
    cx.try_global::<Flags>().and_then(|f| f.marks.get(key).copied())
}

pub(super) fn contains(key: &str, cx: &App) -> bool {
    mark(key, cx) == Some(Mark::Flag)
}

pub(super) fn dimmed(key: &str, cx: &App) -> bool {
    mark(key, cx) == Some(Mark::Dim)
}

pub(super) fn set(key: &str, on: bool, cx: &mut App) {
    if contains(key, cx) == on { return; }
    let flags = &mut cx.default_global::<Flags>().marks;
    if on { flags.insert(key.to_owned(), Mark::Flag); } else { flags.remove(key); }
    save(cx);
}

pub(super) fn dim(key: &str, on: bool, cx: &mut App) {
    if contains(key, cx) || dimmed(key, cx) == on { return; }
    let flags = &mut cx.default_global::<Flags>().marks;
    if on { flags.insert(key.to_owned(), Mark::Dim); } else { flags.remove(key); }
    save(cx);
}

/// Draws a border around the pane for a moment, to show where something landed.
pub(super) fn flash(key: &str, cx: &mut App) {
    let at = Instant::now();
    cx.default_global::<Flags>().flashes.insert(key.to_owned(), at);
    let key = key.to_owned();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(FLASH).await;
        cx.update(|cx| {
            let flashes = &mut cx.default_global::<Flags>().flashes;
            if flashes.get(&key) == Some(&at) {
                flashes.remove(&key);
            }
        });
    })
    .detach();
}

pub(super) fn flashing(key: &str, cx: &App) -> bool {
    cx.try_global::<Flags>().is_some_and(|f| f.flashes.contains_key(key))
}

#[cfg(test)]
pub(super) fn forget(cx: &mut App) {
    cx.remove_global::<Flags>();
}

pub(super) fn observe(cx: &mut Context<AppWindow>) -> Subscription {
    if !cx.has_global::<Flags>() {
        cx.set_global(load());
    }
    cx.observe_global::<Flags>(|this, cx| {
        this.publish(cx);
        cx.notify();
    })
}
