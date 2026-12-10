use crate::layout::Node;
use crate::model::{Model, Space, Tab};
use serde::{Deserialize, Serialize};

pub const GRACE_MS: u64 = 60_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClosedPane {
    pub ticket: u64,
    pub window: String,
    pub pane: Node,
    pub retiring: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_ms: Option<u64>,
    pub(super) space: String,
    pub(super) space_name: String,
    space_rest: serde_json::Map<String, serde_json::Value>,
    pub(super) folder: String,
    space_index: usize,
    pub(super) tab: String,
    pub(super) tab_name: String,
    tab_rest: serde_json::Map<String, serde_json::Value>,
    tab_index: usize,
    parent: Node,
    siblings: Vec<String>,
    sibling_sizes: Vec<Option<crate::layout::Size>>,
    resized: Vec<(String, Option<crate::layout::Size>, Option<crate::layout::Size>)>,
    slot: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ancestors: Vec<String>,
}

impl ClosedPane {
    pub fn capture(model: &Model, pane: &str, window: &str, ticket: u64) -> Option<Self> {
        let space = model.space_of(pane)?;
        let tab = model.tab_of(pane)?;
        let mut parent = tab.root.parent_of(pane)?.clone();
        let mut after = tab.root.clone();
        after.remove(pane)?;
        let resized = parent.children().iter().filter_map(|n| {
            let size = after.find(&n.id)?.size;
            (size != n.size).then(|| (n.id.clone(), size, n.size))
        }).collect();
        let sibling_sizes = parent.children().iter().map(|n| n.size).collect();
        let siblings: Vec<_> = parent.children_mut()?.drain(..).map(|n| n.id).collect();
        Some(Self { ticket, window: window.into(), pane: tab.root.find(pane)?.clone(), retiring: false, created_ms: None,
            space: space.id.clone(), space_name: space.name.clone(), space_rest: space.rest.clone(), folder: space.folder.clone(),
            space_index: model.spaces.iter().position(|s| s.id == space.id)?,
            tab: tab.id.clone(), tab_name: tab.name.clone(), tab_rest: tab.rest.clone(), tab_index: space.tabs.iter().position(|t| t.id == tab.id)?,
            ancestors: tab.root.path_to(&parent.id)?.into_iter().rev().skip(1).collect(),
            parent, slot: siblings.iter().position(|s| s == pane)?, siblings, sibling_sizes, resized })
    }

    pub fn expired(&self, now_ms: u64) -> bool { now_ms >= self.ticket / 1000 + GRACE_MS }

    pub fn map_ids(&mut self, map: &impl Fn(&str) -> String) {
        crate::mirror::map_node(&mut self.pane, map);
        crate::mirror::map_node(&mut self.parent, map);
        self.space = map(&self.space);
        self.tab = map(&self.tab);
        for id in &mut self.siblings { *id = map(id); }
        for id in &mut self.ancestors { *id = map(id); }
        for (id, _, _) in &mut self.resized { *id = map(id); }
    }

    pub fn restore(&self, model: &mut Model, machine: Option<String>) {
        if model.tab(&self.tab).is_none() {
            let mut tab = Tab::with_pane(&self.tab, &self.tab_name, self.pane.clone());
            tab.rest = self.tab_rest.clone();
            if self.parent.id == self.tab {
                tab.root = self.parent.clone();
                tab.root.children_mut().unwrap().push(self.pane.clone());
            }
            if let Some(s) = model.space_mut(&self.space) {
                s.tabs.insert(self.tab_index.min(s.tabs.len()), tab);
            } else {
                let space = Space { id: self.space.clone(), name: self.space_name.clone(), folder: self.folder.clone(),
                    machine, tabs: vec![tab], active: Some(self.tab.clone()), rest: self.space_rest.clone() };
                model.recent.retain(|r| r.name != self.space_name || r.folder != self.folder);
                model.spaces.insert(self.space_index.min(model.spaces.len()), space);
                model.order_spaces();
            }
        } else {
            let root = &mut model.tab_mut(&self.tab).unwrap().root;
            if let Some(children) = root.find_mut(&self.parent.id).and_then(Node::children_mut) {
                for (id, after, before) in &self.resized {
                    if let Some(n) = children.iter_mut().find(|n| n.id == *id && n.size == *after) { n.size = *before; }
                }
                let at = self.siblings[self.slot + 1..].iter().find_map(|s| children.iter().position(|c| c.find(s).is_some()))
                    .or_else(|| self.siblings[..self.slot].iter().rev().find_map(|s| children.iter().position(|c| c.find(s).is_some()).map(|i| i + 1)))
                    .unwrap_or(self.slot.min(children.len()));
                children.insert(at, self.pane.clone());
            } else if let Some((i, old)) = self.siblings.iter().enumerate().find(|(_, s)| root.find(s).is_some()) {
                let path = root.path_to(old).unwrap();
                let slot = self.ancestors.iter().find_map(|a| path.iter().position(|id| id == a).and_then(|i| path.get(i + 1))).unwrap_or(old);
                let node = root.find_mut(slot).unwrap();
                let mut sibling = std::mem::replace(node, self.parent.clone());
                node.size = sibling.size;
                sibling.size = self.sibling_sizes[i];
                let children = node.children_mut().unwrap();
                children.push(sibling);
                children.insert(usize::from(i < self.slot), self.pane.clone());
            } else {
                root.children_mut().unwrap().push(self.pane.clone());
            }
        }
        model.focus_pane(&self.pane.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout::Axis, mirror::Document};

    fn setup() -> Model {
        let mut m = Model::default();
        m.add_space("s", "work", "/tmp", Tab::new("t", "active", "a", "t1"));
        m.split("a", Axis::Row, "b", "t2");
        m.split("b", Axis::Column, "c", "t3");
        m
    }

    fn close(m: &mut Model, id: &str, window: &str, ticket: u64) -> ClosedPane {
        let entry = ClosedPane::capture(m, id, window, ticket).unwrap();
        m.remove_pane(id);
        m.closed_panes.entry(String::new()).or_default().push(entry.clone());
        entry
    }

    #[test]
    fn close_history_merges_simultaneous_window_closes_and_restores_nested_split() {
        let mut left = setup();
        let original = Document::capture(&left, None);
        let mut right = Model::default();
        original.replace(&mut right, None);
        close(&mut left, "a", "main", 1000);
        close(&mut right, "c", "2", 2000);
        let reversed = original.rebase_closes(&Document::capture(&right, None), &Document::capture(&left, None)).unwrap();
        assert_eq!(reversed, serde_json::from_value(serde_json::to_value(&reversed).unwrap()).unwrap());
        let merged = original.rebase_closes(&Document::capture(&left, None), &Document::capture(&right, None)).unwrap();
        merged.replace(&mut right, None);
        assert_eq!(right.tab("t").unwrap().root.panes().len(), 1);
        while let Some(entry) = right.closed_panes.get_mut("").unwrap().pop() { entry.restore(&mut right, None); }
        assert_eq!(Document::capture(&right, None), original);
    }

    #[test]
    fn older_client_sees_reserved_sessions_and_preserves_undo_on_a_layout_write() {
        let mut m = setup();
        let original = Document::capture(&m, None);
        for (n, pane) in ["c", "a", "b"].into_iter().enumerate() {
            close(&mut m, pane, "2", 1000 + n as u64);
            let pending = Document::capture(&m, None);
            let wire = serde_json::to_value(&pending).unwrap();
            let mut spaces = wire["spaces"].clone();
            let tab = &mut spaces[0]["tabs"][0];
            let root: Node = serde_json::from_value(tab["root"].clone()).unwrap();
            for addr in ["t1", "t2", "t3"] {
                assert_eq!(root.terminals().iter().filter(|p| p.terminal() == Some(addr)).count(), 1);
            }
            assert!(root.find(pane).unwrap().hidden);
            tab["root"] = serde_json::to_value(root).unwrap();
            let saved: Document = serde_json::from_value(serde_json::json!({"spaces": spaces})).unwrap();
            assert_eq!(pending, saved);
            saved.replace(&mut m, None);
        }
        assert!(m.spaces.is_empty());
        while let Some(entry) = m.closed_panes.get_mut("").unwrap().pop() { entry.restore(&mut m, None); }
        assert_eq!(Document::capture(&m, None), original);
    }

    #[test]
    fn restore_wraps_the_original_slot_after_its_surviving_neighbor_is_split() {
        let mut m = setup();
        let entry = close(&mut m, "c", "main", 1000);
        m.split("b", Axis::Column, "d", "t4");
        let expanded = m.tab("t").unwrap().root.parent_of("b").unwrap().id.clone();
        entry.restore(&mut m, None);
        let root = &m.tab("t").unwrap().root;
        let group = root.parent_of("c").unwrap();
        assert_eq!(group.children()[0].id, expanded);
        assert_eq!(group.children()[1].id, "c");
        assert!(group.children()[0].find("d").is_some());
    }

    #[test]
    fn close_history_restores_only_the_closed_pane_after_another_split_and_round_trip() {
        let mut m = setup();
        close(&mut m, "c", "2", 3000);
        let doc = Document::capture(&m, None);
        let mut client = Model::default();
        doc.replace(&mut client, Some("remote"));
        client.split("remote/a", Axis::Row, "remote/d", "remote/t4");
        let entry = client.closed_panes.get_mut("remote").unwrap().pop().unwrap();
        assert!(!entry.expired(60_002));
        assert!(entry.expired(60_003));
        entry.restore(&mut client, Some("remote".into()));
        assert_eq!(client.pane_of("remote/t3").as_deref(), Some("remote/c"));
        assert_eq!(client.pane_of("remote/t4").as_deref(), Some("remote/d"));
        assert_eq!(client.tab("remote/t").unwrap().root.panes().len(), 4);
    }
}
