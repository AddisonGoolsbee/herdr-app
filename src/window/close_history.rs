use super::*;
use crate::closed_panes::{ClosedPane, GRACE_MS};

#[derive(Default)]
struct History {
    last: u64,
    restored: HashSet<u64>,
    cleanup: HashMap<u64, Instant>,
}
impl Global for History {}

fn history(cx: &mut App) -> &mut History {
    if !cx.has_global::<History>() { cx.set_global(History::default()); }
    cx.global_mut::<History>()
}

impl AppWindow {
    pub(super) fn remember_close(&mut self, pane: &str, cx: &mut Context<Self>) -> Result<Value, String> {
        let clock = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|e| e.to_string())?.as_micros() as u64;
        let log = history(cx);
        log.last = clock.max(log.last + 1);
        let ticket = log.last;
        let mut entry = ClosedPane::capture(&self.model, pane, &self.id, ticket).ok_or("No pane to close")?;
        let machine = self.model.space_of(pane).unwrap().machine.clone().unwrap_or_default();
        entry.created_ms = entry.pane.terminal().and_then(|a| self.live.get(a)).and_then(|r| r["created_ms"].as_u64());
        self.model.remove_pane(pane);
        self.model.closed_panes.entry(machine).or_default().push(entry);
        Ok(json!({"closed":pane,"ticket":ticket.to_string()}))
    }

    fn newest_close(&self, now: u64, wanted: Option<u64>, restored: &HashSet<u64>) -> Option<&ClosedPane> {
        self.model.closed_panes.values().flatten().filter(|p| !p.retiring && !p.expired(now) && !restored.contains(&p.ticket)
            && wanted.is_none_or(|id| p.ticket == id)).max_by_key(|p| p.ticket)
    }

    pub(super) fn reopen(&mut self, wanted: Option<u64>, window: &mut Window, cx: &mut Context<Self>) -> Result<Value, String> {
        let now = model::now_ms();
        let restored = history(cx).restored.clone();
        if wanted.is_some_and(|ticket| restored.contains(&ticket)) {
            return Ok(json!({"already_restored":true}));
        }
        let others: Vec<_> = cx.windows().into_iter().filter(|w| w.window_id() != window.window_handle().window_id())
            .filter_map(|w| w.downcast::<AppWindow>()).collect();
        let latest = self.newest_close(now, wanted, &restored).into_iter().chain(others.iter().filter_map(|w| w.read(cx).ok()?.newest_close(now, wanted, &restored)))
            .max_by_key(|p| p.ticket).ok_or("No pane was closed in the last minute")?;
        let ticket = latest.ticket;
        if latest.window != self.id && let Some(w) = others.iter().find(|w| w.read(cx).is_ok_and(|v| v.id == latest.window)) {
            return w.update(cx, |other, window, cx| other.restore_close(ticket, window, cx)).map_err(|e| e.to_string())?;
        }
        self.restore_close(ticket, window, cx)
    }

    fn restore_close(&mut self, ticket: u64, window: &mut Window, cx: &mut Context<Self>) -> Result<Value, String> {
        let (machine, entry) = self.model.closed_panes.iter().find_map(|(m, entries)| entries.iter().find(|p| p.ticket == ticket && !p.retiring && !p.expired(model::now_ms())).map(|p| (m.clone(), p.clone())))
            .ok_or("This pane is no longer in the close history")?;
        let on = (!machine.is_empty()).then_some(machine.as_str());
        self.require_document(on)?;
        if let Some(addr) = entry.pane.terminal() && !self.live.contains_key(addr) && !self.just_born(addr) {
            return Err("The original terminal is not available".into());
        }
        if self.model.tab_of(&entry.pane.id).is_none() {
            if entry.pane.terminal().is_some_and(|addr| self.model.pane_of(addr).is_some()) { return Err("This terminal already has a pane".into()); }
            entry.restore(&mut self.model, on.map(str::to_owned));
        } else { self.model.focus_pane(&entry.pane.id); }
        self.model.closed_panes.get_mut(&machine).unwrap().retain(|p| p.ticket != ticket);
        history(cx).restored.insert(ticket);
        self.focused_block = None;
        self.focused_pane = None;
        self.sync(window, cx);
        self.flush_documents(false, window, cx);
        window.activate_window();
        Ok(json!({"window":self.id,"pane":entry.pane.id,"terminal":entry.pane.terminal()}))
    }

    pub(super) fn expire_closes(&mut self, cx: &mut Context<Self>) {
        let now = model::now_ms();
        history(cx).restored.retain(|t| now < *t / 1000 + GRACE_MS + 10_000);
        let mut expired = Vec::new();
        history(cx).cleanup.retain(|_, at| at.elapsed() < Duration::from_secs(15));
        for (machine, entries) in &mut self.model.closed_panes {
            let Some(slot) = self.documents.get(machine).filter(|s| s.available && s.connected && !s.dirty && s.pending.is_none()) else { continue };
            let Some(doc) = &slot.document else { continue };
            entries.retain_mut(|p| {
                if !p.expired(now) { return true; }
                let Some(addr) = p.pane.terminal() else { return false };
                let Some(saved) = doc.closed_panes.iter().find(|s| s.ticket == p.ticket) else { return true };
                if !saved.retiring { p.retiring = true; return true; }
                if !history(cx).cleanup.contains_key(&p.ticket) {
                    history(cx).cleanup.insert(p.ticket, Instant::now());
                    expired.push((machine.clone(), p.ticket, addr.to_owned()));
                }
                true
            });
        }
        for (machine, ticket, addr) in expired {
            let targets = super::kill_targets(vec![addr.clone()], &self.model, &self.live, |a| super::legacy_terminal_core(a, &self.core.hello, &self.documents));
            let core = self.core.clone();
            cx.spawn(async move |this, cx| {
                let on = machine.clone();
                let result = cx.background_executor().spawn(async move {
                    let on = (!on.is_empty()).then_some(on.as_str());
                    let response = core.call("doc.get", json!({"name":"herdr-app","on":on}))?;
                    let doc: crate::mirror::Document = serde_json::from_value(response["value"].clone())?;
                    let Some(saved) = doc.closed_panes.iter().find(|p| p.ticket == ticket && p.retiring) else { return Ok(()) };
                    let Some(local) = saved.pane.terminal().filter(|id| !id.contains('/')) else { return Ok(()) };
                    if crate::mirror::qualify(local, on) != addr { return Ok(()); }
                    let mut confirmed = Model::default();
                    doc.replace(&mut confirmed, on);
                    if confirmed.pane_of(&addr).is_none() {
                        for target in targets {
                            match core.call("terminal.get", json!({"terminal":target})) {
                                Ok(r) if r["state"] == "live" => {
                                    if target == addr && saved.created_ms.is_some_and(|born| Some(born) != r["created_ms"].as_u64()) { return Ok(()); }
                                    if target != addr && r.pointer("/labels/herdr.space").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) { continue; }
                                    core.call("terminal.kill", json!({"terminal":target}))?;
                                }
                                Ok(_) => (),
                                Err(e) if crate::hc::error_kind(&e) == Some("not_found") => (),
                                Err(e) => return Err(e),
                            }
                        }
                    }
                    anyhow::Ok(())
                }).await;
                if let Err(e) = result { tracing::warn!("Could not expire pane {ticket}: {e:#}"); return; }
                let _ = this.update(cx, |this, _| {
                    if let Some(entries) = this.model.closed_panes.get_mut(&machine) { entries.retain(|p| p.ticket != ticket); }
                });
            }).detach();
        }
    }

    pub(super) fn held_for_undo(&self, addr: &str) -> bool {
        let machine = addr.split_once('/').map_or("", |(m, _)| m);
        self.model.closed_panes.get(machine).is_some_and(|entries| entries.iter().any(|p| p.pane.terminal() == Some(addr)))
    }
}
