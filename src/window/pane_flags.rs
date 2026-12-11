use super::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mark { Flag, Dim }

/// Flagged and dimmed panes, shared by every window, keyed by terminal address (else pane id).
/// A pane holds at most one mark, and a flag always replaces a dim. Saved in the app home so
/// marks survive a restart.
#[derive(Default)]
struct Flags(HashMap<String, Mark>);
impl Global for Flags {}

fn path() -> PathBuf {
    mods::app_dir().join("pane-marks.json")
}

fn load() -> Flags {
    let path = path();
    let Ok(text) = std::fs::read_to_string(&path) else { return Flags::default() };
    match serde_json::from_str(&text) {
        Ok(marks) => Flags(marks),
        Err(e) => {
            tracing::warn!("{}: {e}", path.display());
            Flags::default()
        }
    }
}

fn save(cx: &App) {
    let marks: BTreeMap<_, _> = cx.try_global::<Flags>().map(|f| f.0.iter().collect()).unwrap_or_default();
    write_atomic(&path(), &(serde_json::to_string_pretty(&marks).unwrap_or_default() + "\n"));
}

pub(super) fn key(n: &Node) -> &str {
    n.terminal().unwrap_or(&n.id)
}

fn mark(key: &str, cx: &App) -> Option<Mark> {
    cx.try_global::<Flags>().and_then(|f| f.0.get(key).copied())
}

pub(super) fn contains(key: &str, cx: &App) -> bool {
    mark(key, cx) == Some(Mark::Flag)
}

pub(super) fn dimmed(key: &str, cx: &App) -> bool {
    mark(key, cx) == Some(Mark::Dim)
}

pub(super) fn set(key: &str, on: bool, cx: &mut App) {
    if contains(key, cx) == on { return; }
    let flags = &mut cx.default_global::<Flags>().0;
    if on { flags.insert(key.to_owned(), Mark::Flag); } else { flags.remove(key); }
    save(cx);
}

pub(super) fn dim(key: &str, on: bool, cx: &mut App) {
    if contains(key, cx) || dimmed(key, cx) == on { return; }
    let flags = &mut cx.default_global::<Flags>().0;
    if on { flags.insert(key.to_owned(), Mark::Dim); } else { flags.remove(key); }
    save(cx);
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
