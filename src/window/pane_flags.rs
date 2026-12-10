use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Mark { Flag, Dim }

/// Flagged and dimmed panes, shared by every window, keyed by terminal address (else pane id).
/// A pane holds at most one mark, and a flag always replaces a dim.
#[derive(Default)]
struct Flags(HashMap<String, Mark>);
impl Global for Flags {}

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
}

pub(super) fn dim(key: &str, on: bool, cx: &mut App) {
    if contains(key, cx) || dimmed(key, cx) == on { return; }
    let flags = &mut cx.default_global::<Flags>().0;
    if on { flags.insert(key.to_owned(), Mark::Dim); } else { flags.remove(key); }
}

pub(super) fn observe(cx: &mut Context<AppWindow>) -> Subscription {
    cx.observe_global::<Flags>(|this, cx| {
        this.publish(cx);
        cx.notify();
    })
}
