//! Minimizing and restoring panes, and keeping minimized ones fixed in px.
use super::*;

/// Narrower or shorter than this, a pane counts as minimized.
const MINIMIZED: f32 = 120.;
/// What `pane.restore` grows a minimized pane to: width, height.
const RESTORED: (f32, f32) = (480., 240.);

/// A split along one axis that holds the pane: its shown children's ids, measured
/// sizes and the least each may keep, and which child holds the pane.
struct Level {
    container: String,
    ids: Vec<String>,
    sizes: Vec<f32>,
    floors: Vec<f32>,
    at: usize,
}

/// What each child gives the pane's side, innermost level first. Siblings give only
/// what they have above their floor, nearest first, so none becomes minimized itself.
fn donations(levels: &[Level], mut short: f32) -> Vec<Vec<f32>> {
    levels.iter().map(|l| {
        let mut give = vec![0.; l.sizes.len()];
        let mut order: Vec<usize> = (0..l.sizes.len()).filter(|&j| j != l.at).collect();
        order.sort_by_key(|&j| (j.abs_diff(l.at), j));
        for j in order {
            if short <= 0.5 { break; }
            give[j] = (l.sizes[j] - l.floors[j]).max(0.).min(short);
            short -= give[j];
        }
        give
    }).collect()
}

/// Each level's new sizes: every grant from this level outward flows down to the pane's child.
fn restored_sizes(levels: &[Level], short: f32) -> Vec<Vec<f32>> {
    let given = donations(levels, short);
    let grants: Vec<f32> = given.iter().map(|g| g.iter().sum()).collect();
    levels.iter().enumerate().map(|(k, l)| {
        let mut sizes: Vec<f32> = l.sizes.iter().zip(&given[k]).map(|(s, g)| s - g).collect();
        sizes[l.at] = l.sizes[l.at] + grants[k..].iter().sum::<f32>();
        sizes
    }).collect()
}

/// Sizes after shrinking child `at` to `floor`, its room shared by the siblings that
/// aren't minimized, in proportion to their sizes. None when no sibling has room to take it.
fn minimized_sizes(sizes: &[f32], at: usize, floor: f32) -> Option<Vec<f32>> {
    let freed = sizes[at] - floor;
    let open: f32 = sizes.iter().enumerate().filter(|&(j, &s)| j != at && s >= MINIMIZED).map(|(_, s)| s).sum();
    if freed <= 0.5 || open <= 0. { return None; }
    Some(sizes.iter().enumerate().map(|(j, &s)| match j {
        _ if j == at => floor,
        _ if s >= MINIMIZED => s + freed * s / open,
        _ => s,
    }).collect())
}

/// A pane minimized along its split keeps a fixed px size, so new, closed or resized
/// siblings never change it.
fn pinned(n: &Node) -> bool {
    matches!(n.size, Some(Span::Px { px }) if px < MINIMIZED)
}

/// Sets each of `ids` from its `old` measured size to its `new` one. Weights keep the
/// px per weight the flexible ones had, fixed sizes stay in px, `pin` becomes fixed, and
/// a pinned pane grown out of minimized becomes flexible again.
pub(super) fn set_sizes(children: &mut [Node], ids: &[String], old: &[f32], new: &[f32], pin: Option<&str>) {
    let at: Vec<usize> = ids.iter().filter_map(|id| children.iter().position(|c| &c.id == id)).collect();
    if at.len() != ids.len() { return; }
    let fixed: Vec<bool> = at.iter().zip(new).map(|(&i, &size)| {
        let n = &children[i];
        pin == Some(n.id.as_str()) || (matches!(n.size, Some(Span::Px { .. })) && !(pinned(n) && size >= MINIMIZED))
    }).collect();
    let was_flex = |i: usize| !matches!(children[i].size, Some(Span::Px { .. }));
    let weights: f32 = at.iter().filter(|&&i| was_flex(i)).map(|&i| super::pane_size::weight(&children[i])).sum();
    let measured: f32 = at.iter().zip(old).filter(|(i, _)| was_flex(**i)).map(|(_, s)| s).sum();
    let k = if weights > 0. && measured > 0. { weights / measured } else {
        let flex: Vec<f32> = new.iter().zip(&fixed).filter(|(_, f)| !**f).map(|(s, _)| *s).collect();
        flex.len() as f32 / flex.iter().sum::<f32>().max(f32::EPSILON)
    };
    for ((&i, &size), fixed) in at.iter().zip(new).zip(fixed) {
        children[i].size = Some(if fixed { Span::Px { px: size.round() } } else { Span::Weight { weight: size * k } });
    }
}

impl AppWindow {
    pub(super) fn pane_minimized(&self, pane: &str) -> bool {
        let zoom = settings::zoom();
        self.bounds.borrow().get(pane).is_some_and(|b| f32::from(b.size.width.min(b.size.height)) / zoom < MINIMIZED)
    }

    /// Grows `pane` (in the shown tab) to RESTORED along each axis it is minimized on,
    /// taking the room from its neighbors. Nothing happens to a pane that isn't minimized.
    pub(super) fn restore_pane(&mut self, pane: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.model.active_tab().filter(|t| t.zoomed.is_none()) else { return };
        let Some(path) = tab.root.path_to(pane) else { return };
        let zoom = settings::zoom();
        let bounds = self.bounds.borrow().clone();
        let extent = |id: &str, axis: Axis| bounds.get(id).map(|b| f32::from(if axis == Axis::Row { b.size.width } else { b.size.height }) / zoom);
        let mut plans = Vec::new();
        for (axis, target) in [(Axis::Row, RESTORED.0), (Axis::Column, RESTORED.1)] {
            let Some(size) = extent(pane, axis).filter(|&s| s < MINIMIZED) else { continue };
            let levels: Option<Vec<Level>> = path.windows(2).rev().filter_map(|w| {
                let parent = tab.root.find(&w[0])?;
                (parent.axis() == Some(axis) && parent.resizable()).then_some((parent, &w[1]))
            }).map(|(parent, child)| {
                let shown: Vec<&Node> = parent.children().iter().filter(|c| !c.hidden).collect();
                Some(Level {
                    container: parent.id.clone(),
                    ids: shown.iter().map(|c| c.id.clone()).collect(),
                    sizes: shown.iter().map(|c| extent(&c.id, axis)).collect::<Option<_>>()?,
                    floors: shown.iter().map(|c| c.min.unwrap_or(0.).max(target)).collect(),
                    at: shown.iter().position(|c| &c.id == child)?,
                })
            }).collect();
            let Some(levels) = levels else { continue };
            plans.push((restored_sizes(&levels, target - size), levels));
        }
        if plans.is_empty() { return; }
        for (sizes, levels) in plans {
            for (l, sizes) in levels.iter().zip(sizes) {
                if let Some(children) = self.find_node_mut(&l.container).and_then(|n| n.children_mut()) {
                    set_sizes(children, &l.ids, &l.sizes, &sizes, None);
                }
            }
        }
        self.save();
        self.publish(cx);
    }

    /// The least a node can be along `axis`: a framed pane keeps exactly its header and border
    /// (and as much width), a split along `axis` the sum of its children.
    fn minimized_extent(&self, n: &Node, axis: Axis, frame: Option<&PaneFrame>) -> f32 {
        let shown: Vec<&Node> = n.children().iter().filter(|c| !c.hidden).collect();
        let border = |n: &Node| super::pane_size::node_border(n, false).map_or(0., |l| l.width) * 2.;
        let inner = match &n.kind {
            Kind::Block { .. } => match frame.and_then(|f| f.header.as_ref().filter(|h| !h.hover()).map(|h| (f, h))) {
                Some((f, h)) => super::pane_size::header_height(h) + f.focus.as_ref().or(f.border.as_ref()).map_or(0., |l| l.width) * 2.,
                None => 24.,
            },
            Kind::Stack { header, .. } => header.as_ref().filter(|_| axis == Axis::Column).map_or(0., super::pane_size::header_height)
                + n.active_child().map_or(0., |c| self.minimized_extent(c, axis, frame)),
            _ if n.axis() == Some(axis) => shown.iter().map(|c| self.minimized_extent(c, axis, frame)).sum::<f32>()
                + super::pane_size::separator_width(n, super::pane_size::gap(n, frame)) * shown.len().saturating_sub(1) as f32,
            _ => shown.iter().map(|c| self.minimized_extent(c, axis, frame)).fold(0., f32::max),
        };
        inner + border(n)
    }

    /// Shrinks `pane` (in the shown tab) to its header along its split, giving the room to
    /// the neighbors that aren't minimized. When every neighbor there is minimized already,
    /// the whole group is minimized one split further out instead, so no pane that has
    /// room is ever squeezed. A pane minimized either way already is left alone.
    pub(super) fn minimize_pane(&mut self, pane: &str, cx: &mut Context<Self>) {
        let Some(tab) = self.model.active_tab().filter(|t| t.zoomed.is_none()) else { return };
        let Some(path) = tab.root.path_to(pane) else { return };
        let frame = self.pane_frame().map(|f| f.style);
        let zoom = settings::zoom();
        let bounds = self.bounds.borrow().clone();
        let extent = |id: &str, axis: Axis| bounds.get(id).map(|b| f32::from(if axis == Axis::Row { b.size.width } else { b.size.height }) / zoom);
        if [Axis::Row, Axis::Column].into_iter().any(|axis| extent(pane, axis).is_none_or(|s| s < MINIMIZED)) { return; }
        let mut plan = None;
        for w in path.windows(2).rev() {
            let Some(parent) = tab.root.find(&w[0]) else { return };
            let Some(axis) = parent.axis() else { continue };
            if !parent.resizable() { return; }
            let shown: Vec<&Node> = parent.children().iter().filter(|c| !c.hidden).collect();
            let Some(at) = shown.iter().position(|c| c.id == w[1]) else { return };
            let Some(sizes) = shown.iter().map(|c| extent(&c.id, axis)).collect::<Option<Vec<f32>>>() else { return };
            let floor = self.minimized_extent(shown[at], axis, frame).max(shown[at].min.unwrap_or(0.));
            if let Some(new) = minimized_sizes(&sizes, at, floor) {
                plan = Some((parent.id.clone(), shown.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), sizes, new, shown[at].id.clone()));
                break;
            }
        }
        let Some((container, ids, old, new, pin)) = plan else { return };
        if let Some(children) = self.find_node_mut(&container).and_then(|n| n.children_mut()) {
            set_sizes(children, &ids, &old, &new, Some(&pin));
        }
        self.save();
        self.publish(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{minimized_sizes, restored_sizes, set_sizes, Level};
    use crate::layout::Size as Span;
    use crate::layout::{Content, Node};
    fn pane(id: &str) -> Node {
        Node::block(id, Content::Terminal { terminal: id.into() })
    }
    fn weight(n: &Node) -> f32 {
        match n.size { Some(Span::Weight { weight }) => weight, _ => f32::NAN }
    }
    fn level(sizes: &[f32], at: usize) -> Level {
        Level { container: "c".into(), ids: (0..sizes.len()).map(|i| i.to_string()).collect(), sizes: sizes.to_vec(), floors: vec![240.; sizes.len()], at }
    }
    #[test]
    fn takes_from_the_nearest_neighbors_above_their_floor() {
        assert_eq!(restored_sizes(&[level(&[24., 300., 900.], 0)], 216.), vec![vec![240., 240., 744.]]);
        assert_eq!(restored_sizes(&[level(&[500., 24., 500.], 1)], 216.), vec![vec![284., 240., 500.]]);
    }
    #[test]
    fn grants_from_outer_splits_reach_the_pane() {
        let inner = level(&[24., 250.], 0);
        let outer = level(&[274., 1000.], 0);
        assert_eq!(restored_sizes(&[inner, outer], 216.), vec![vec![240., 240.], vec![480., 794.]]);
    }
    #[test]
    fn grows_only_as_far_as_the_neighbors_allow() {
        assert_eq!(restored_sizes(&[level(&[24., 260.], 0)], 216.), vec![vec![44., 240.]]);
    }
    #[test]
    fn keeps_px_per_weight_and_fixed_sizes_in_px() {
        let mut children = vec![pane("a"), pane("b"), pane("c")];
        children[2].size = Some(Span::Px { px: 200. });
        set_sizes(&mut children, &["a".into(), "b".into(), "c".into()], &[500., 500., 200.], &[240., 760., 220.], None);
        assert!((weight(&children[0]) - 0.48).abs() < 1e-5 && (weight(&children[1]) - 1.52).abs() < 1e-5);
        assert_eq!(children[2].size, Some(Span::Px { px: 220. }));
    }
    #[test]
    fn minimizing_pins_the_pane_and_growing_it_unpins_it() {
        let mut children = vec![pane("a"), pane("b")];
        let ids = ["a".to_string(), "b".to_string()];
        set_sizes(&mut children, &ids, &[500., 500.], &[32., 968.], Some("a"));
        assert_eq!(children[0].size, Some(Span::Px { px: 32. }));
        assert!((weight(&children[1]) - 1.936).abs() < 1e-5);
        set_sizes(&mut children, &ids, &[32., 968.], &[112., 888.], None);
        assert_eq!(children[0].size, Some(Span::Px { px: 112. }));
        set_sizes(&mut children, &ids, &[112., 888.], &[480., 520.], None);
        assert!((weight(&children[0]) - 0.96).abs() < 1e-5 && (weight(&children[1]) - 1.04).abs() < 1e-5);
    }
    #[test]
    fn minimizing_shares_the_room_only_with_panes_that_have_it() {
        assert_eq!(minimized_sizes(&[600., 32., 300.], 0, 32.), Some(vec![32., 32., 868.]));
        assert_eq!(minimized_sizes(&[300., 200., 600.], 1, 32.), Some(vec![356., 32., 712.]));
    }
    #[test]
    fn minimizing_needs_a_neighbor_with_room() {
        assert_eq!(minimized_sizes(&[600., 32.], 0, 32.), None);
        assert_eq!(minimized_sizes(&[32., 600.], 0, 32.), None);
    }
}
