//! Horizontal layout shared by the bar and the layout editor.
use crate::config::{Bar, Island};
use crate::layout::{pin_offset, pin_row, Placed};
use std::collections::BTreeMap;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrangement {
    Center,
    Symmetric,
    Distribute,
}

/// Only the fields the drag toolbar can change. Cancelling an edit must not
/// revert unrelated settings like app pins, icon paths or the screen edge.
pub struct Edit {
    order: Vec<Island>,
    positions: BTreeMap<Island, u16>,
    snap: bool,
}

impl Edit {
    pub fn begin(bar: &Bar) -> Self {
        Self { order: bar.order.clone(), positions: bar.positions.clone(), snap: bar.snap }
    }
    pub fn restore(self, bar: &mut Bar) {
        bar.order = self.order;
        bar.positions = self.positions;
        bar.snap = self.snap;
    }
}

/// A drop within twelve logical pixels of a guide sticks to it. Return the
/// preferred centre and the guide's x coordinate. Used for both preview and release.
pub fn snap_target(row: impl Iterator<Item = Placed<Island>> + Clone, id: Island, center: f32, width: f32) -> Option<(f32, f32)> {
    let half = row.clone().find(|p| p.kind == id)?.w * 0.5;
    let mut best = None;
    let mut distance = 12.0;
    let mut offer = |target: f32, guide: f32| {
        let d = (center - target).abs();
        if d <= distance && target - half >= MARGIN && target + half <= width - MARGIN {
            best = Some((target, guide));
            distance = d;
        }
    };
    let mut first = None;
    let mut previous: Option<Placed<Island>> = None;
    for p in row.filter(|p| p.kind != id) {
        // Keep the same gap on both sides of an island between two neighbours.
        if let Some(left) = previous {
            let mid = (left.x + left.w + p.x) * 0.5;
            if p.x - (left.x + left.w) >= 2.0 * (half + GAP) {
                offer(mid, mid);
            }
        }
        let right = p.x + p.w;
        offer(right + GAP + half, right + GAP);
        offer(p.x - GAP - half, p.x - GAP);
        first.get_or_insert(p);
        previous = Some(p);
    }
    // Mirror the opposite outer margin, even when the islands have unequal widths.
    if let Some(first) = first {
        let right = width - first.x;
        if right - 2.0 * half >= first.x + first.w + GAP {
            offer(right - half, right);
        }
    }
    if let Some(last) = previous {
        let left = width - last.x - last.w;
        if left + 2.0 * half + GAP <= last.x {
            offer(left + half, left);
        }
    }
    offer(MARGIN + half, MARGIN);
    offer(width - MARGIN - half, width - MARGIN);
    offer(width * 0.5, width * 0.5);
    best
}

/// Align the current screen without bringing back hidden islands or changing their order.
pub fn arrange(bar: &mut Bar, mut row: Vec<Placed<Island>>, width: f32, mode: Arrangement) {
    let n = row.len();
    if n == 0 {
        return;
    }
    let total = row.iter().map(|p| p.w).sum::<f32>();
    let gap = ((width - total) / (n + 1) as f32).max(GAP);
    let shift = (width - row[0].x - row[n - 1].x - row[n - 1].w) * 0.5;
    let mut x = (width - total - gap * (n - 1) as f32) * 0.5;
    for (i, p) in row.iter_mut().enumerate() {
        p.x = match mode {
            Arrangement::Center => p.x + shift,
            Arrangement::Distribute => x,
            Arrangement::Symmetric if n == 1 => (width - p.w) * 0.5,
            Arrangement::Symmetric if i == 0 => MARGIN,
            Arrangement::Symmetric if i == n - 1 => width - MARGIN - p.w,
            Arrangement::Symmetric => width * i as f32 / (n - 1) as f32 - p.w * 0.5,
        }
        .round();
        x += p.w + gap;
    }
    let pivot = row[n / 2].kind;
    pin_row(&mut row, width, GAP, MARGIN, Some(pivot), |_| None);
    for p in row {
        bar.positions.insert(p.kind, pin_offset(p.x, p.w, width, MARGIN));
    }
}

/// Commit only on release. Hidden islands and their saved positions are untouched.
pub fn drop_island(bar: &mut Bar, mut row: Vec<Placed<Island>>, id: Island, center: f32, width: f32) {
    let center = if bar.snap { snap_target(row.iter().copied(), id, center, width).map_or(center, |t| t.0) } else { center };
    let Some(from) = row.iter().position(|p| p.kind == id) else { return };
    let mut held = row.remove(from);
    held.x = (center - held.w * 0.5).round();
    // A broad apps island must still reach either edge even when its centre
    // cannot cross the centre of the small island already at that edge.
    let preferred = row.partition_point(|p| p.x + p.w * 0.5 < center);
    let mut left = MARGIN;
    let mut right = width - MARGIN - held.w - row.iter().map(|p| p.w + GAP).sum::<f32>();
    let mut to = preferred;
    let mut best = f32::INFINITY;
    for n in 0..=row.len() {
        let distance = (held.x.clamp(left, right.max(left)) - held.x).abs();
        if distance < best || (distance == best && n.abs_diff(preferred) < to.abs_diff(preferred)) {
            to = n;
            best = distance;
        }
        if let Some(p) = row.get(n) {
            left += p.w + GAP;
            right += p.w + GAP;
        }
    }
    row.insert(to, held);
    pin_row(&mut row, width, GAP, MARGIN, Some(id), |_| None);
    let slots = bar.order.iter_mut().filter(|k| row.iter().any(|p| p.kind == **k));
    for (slot, p) in slots.zip(&row) {
        *slot = p.kind;
        bar.positions.insert(p.kind, pin_offset(p.x, p.w, width, MARGIN));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_restores_only_what_the_editor_changes() {
        let mut bar = Bar::default();
        let before = Edit::begin(&bar);
        bar.order.reverse();
        bar.snap = false;
        bar.positions.insert(Island::Apps, 123);
        bar.pins = Some(vec!["editor".into()]);
        before.restore(&mut bar);
        assert!(bar.snap && bar.positions.is_empty());
        assert_eq!(bar.order, Bar::default().order);
        assert_eq!(bar.pins, Some(vec!["editor".into()]));
    }
    #[test]
    fn guides_snap_to_screen_neighbours_and_reflected_margins() {
        use Island::*;
        let row = [Placed { kind: Pill, x: 50.0, w: 130.0 }, Placed { kind: Apps, x: 310.0, w: 280.0 }, Placed { kind: Status, x: 910.0, w: 140.0 }];
        let target = |id, x| snap_target(row.iter().copied(), id, x, 1200.0);
        assert_eq!(target(Apps, 609.0), Some((600.0, 600.0)));
        assert_eq!(target(Apps, 613.0), None);
        assert_eq!(target(Apps, 550.0), Some((545.0, 545.0)));
        assert_eq!(target(Pill, 80.0), Some((73.0, MARGIN)));
        assert_eq!(target(Status, 1074.0), Some((1080.0, 1150.0)));
        assert_eq!(target(Status, 1128.0), Some((1122.0, 1192.0)));
        assert_eq!(target(Apps, 330.0), Some((328.0, 188.0)));
    }

    #[test]
    fn turning_off_guides_keeps_the_precise_drop() {
        let row = vec![Placed { kind: Island::Apps, x: 8.0, w: 200.0 }];
        let mut bar = Bar::default();
        for (snap, want) in [(true, 500.0), (false, 508.0)] {
            bar.snap = snap;
            drop_island(&mut bar, row.clone(), Island::Apps, 608.0, 1200.0);
            let mut actual = row.clone();
            pin_row(&mut actual, 1200.0, GAP, MARGIN, None, |id| bar.positions.get(&id).copied());
            assert_eq!(actual[0].x, want);
        }
    }

    #[test]
    fn symmetry_and_distribution_allow_unequal_widths_and_preserve_hidden_pins() {
        use Island::*;
        let row = vec![Placed { kind: Pill, x: 50.0, w: 100.0 }, Placed { kind: Apps, x: 310.0, w: 280.0 }, Placed { kind: Status, x: 910.0, w: 140.0 }];
        let mut bar = Bar::default();
        bar.positions.insert(Cpu, 42);
        for (mode, expected) in [(Arrangement::Symmetric, [8.0, 460.0, 1052.0]), (Arrangement::Distribute, [170.0, 440.0, 890.0]), (Arrangement::Center, [100.0, 360.0, 960.0])] {
            arrange(&mut bar, row.clone(), 1200.0, mode);
            let mut actual = row.clone();
            pin_row(&mut actual, 1200.0, GAP, MARGIN, None, |id| bar.positions.get(&id).copied());
            assert_eq!(actual.iter().map(|p| p.x).collect::<Vec<_>>(), expected);
            assert_eq!(bar.positions[&Cpu], 42);
        }
    }

    #[test]
    fn free_drag_can_cross_smaller_islands_at_both_edges() {
        use Island::*;
        let mut bar = Bar { order: vec![Status, Pill, Apps, Cpu], ..Default::default() };
        bar.show(Pill, false);
        bar.positions.insert(Pill, 12345);
        let mut row = vec![Placed { kind: Status, x: 8.0, w: 140.0 }, Placed { kind: Apps, x: 200.0, w: 640.0 }, Placed { kind: Cpu, x: 1212.0, w: 60.0 }];
        drop_island(&mut bar, row.clone(), Apps, 328.0, 1280.0);
        assert_eq!(bar.order, [Apps, Pill, Status, Cpu]);
        assert_eq!(bar.positions[&Apps], 0);
        assert_eq!(bar.positions[&Pill], 12345);
        row.swap(0, 1);
        pin_row(&mut row, 1280.0, GAP, MARGIN, None, |i| bar.positions.get(&i).copied());
        assert_eq!(row[1].x, 656.0);
        drop_island(&mut bar, row, Apps, 952.0, 1280.0);
        assert_eq!(bar.order, [Status, Pill, Cpu, Apps]);
        assert_eq!(bar.positions[&Apps], u16::MAX);
        assert_eq!(bar.positions[&Pill], 12345);
    }
}
