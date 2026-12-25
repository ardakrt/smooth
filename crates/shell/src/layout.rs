//! Where the islands of one screen go.
use crate::state::{Pill, State};
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{BarAlign, Edge, Island};
use smooth_core::layout::{aligned, fit_apps, grow, Item, Placed};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let cfg = &st.cfg.bar;
    let order = &cfg.order;
    let anchor = grown.map(|g| g.0);
    // A hidden anchor can still host a panel opened via a shortcut or the clock.
    let include = |i: &Island| Some(*i) == anchor || (!cfg.hidden_islands.contains(i) && (*i != Island::Pill || cfg.greeting || st.pill() != Pill::Idle));
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    let mut items: Vec<_> = order.iter().filter(|i| include(i)).map(|i| Item { kind: *i, w: if *i == Island::Apps { 0.0 } else { bar::size(st, sh, *ctx, *i).0 } }).collect();
    let apps = items.iter().any(|i| i.kind == Island::Apps);
    let n = st.tasks.len();
    let width = (ctx.w - 2.0 * MARGIN).max(1.0);
    ctx.apps = 0;
    loop {
        let others = items.iter().map(|i| i.w).sum::<f32>() + GAP * items.len().saturating_sub(1) as f32;
        let room = width - others;
        let least = 10.0 + bar::SLOT;
        if apps {
            ctx.apps = fit_apps(n, bar::SLOT, least, room);
        }
        let required = least + if n > 0 { bar::SLOT } else { 0.0 };
        let main_only = items.iter().all(|i| i.kind.fixed());
        // If only the main controls are left, keep them and put more apps in overflow.
        let fits = if apps { room >= required && (main_only || ctx.apps >= n.min(4)) } else { room >= 0.0 };
        if fits {
            break;
        }
        // Drop optional widgets before main controls, never the open panel.
        let priority = |i: &Item<Island>| (!i.kind.fixed(), order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid));
        let Some(out) = items.iter().filter(|i| Some(i.kind) != anchor && i.kind != Island::Apps).max_by_key(|i| priority(i)).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = bar::size(st, sh, *ctx, Island::Apps).0;
    }
    let mut placed = aligned(&items, ctx.w, GAP, MARGIN, cfg.align);
    if let Some((i, s)) = grown {
        let at = order.iter().position(|o| *o == i).unwrap_or(mid);
        let hold = match at.cmp(&mid) {
            Ordering::Less => 1.0,
            Ordering::Equal => 0.5,
            Ordering::Greater => 0.0,
        };
        let panel_width = s.0.min(width);
        for item in items.iter_mut().filter(|item| item.kind == i) {
            item.w = panel_width;
        }
        let total = items.iter().map(|item| item.w).sum::<f32>() + GAP * items.len().saturating_sub(1) as f32;
        placed = if cfg.align != BarAlign::Center && total <= width { aligned(&items, ctx.w, GAP, MARGIN, cfg.align) } else { grow(&placed, i, panel_width, hold, ctx.w, GAP, MARGIN) };
    }
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let line = if bottom { ctx.h - MARGIN - bar::PILL_H / 2.0 } else { MARGIN + bar::PILL_H / 2.0 };
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::size(st, sh, *ctx, Island::Pill).1,
            _ => bar::H,
        };
        // Panels grow away from the edge.
        (p.kind, rect(p.x, if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 }, p.w, h))
    };
    placed.into_iter().map(place).collect()
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let bottom = ctx.h - MARGIN - bar::PILL_H;
    let y = if st.cfg.bar.edge == Edge::Bottom { from.y.min(bottom + 3.0) - gap - s.1 } else { from.bottom().max(MARGIN + bar::PILL_H - 3.0) + gap };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    if if bottom { y > ctx.h - STRIP } else { y < STRIP } {
        return above(st, ctx, rect(x, if bottom { ctx.h - STRIP } else { STRIP }, 0.0, 0.0), s, 4.0);
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: smooth_core::config::Lang::En };
        (Ctx { apps: 0, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        st.cfg.bar.order = Island::ALL.to_vec();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn quiet_pill_only_appears_for_content_and_disabled_pill_stays_hidden() {
        use Island::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1366.0, 768.0);
        st.cfg.bar.order = vec![Status, Pill, Apps];
        st.cfg.bar.greeting = false;
        let idle = islands(&st, &sh, &mut ctx, None);
        assert_eq!(idle.len(), 2);
        assert_eq!(idle[0].1.right() + GAP, idle[1].1.x);
        st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
        assert_eq!(islands(&st, &sh, &mut ctx, None)[1].0, Pill);
        st.cfg.bar.show(Pill, false);
        assert_eq!(islands(&st, &sh, &mut ctx, None), idle);
        st.cfg.bar.show(Pill, true);
        st.volume_until = None;
        assert_eq!(islands(&st, &sh, &mut ctx, None), idle);
    }

    #[test]
    fn hidden_anchors_still_open_panels_and_leave_no_slots_when_closed() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1366.0, 768.0);
        st.tasks.resize(10, Default::default());
        for &id in Island::ALL {
            st.cfg.bar.show(id, false);
        }
        for anchor in [Island::Pill, Island::Status] {
            let open = islands(&st, &sh, &mut ctx, Some((anchor, (456.0, 600.0))));
            assert_eq!(open.len(), 1);
            assert_eq!((open[0].0, open[0].1.w, open[0].1.h), (anchor, 456.0, 600.0));
            assert!(islands(&st, &sh, &mut ctx, None).is_empty());
            assert_eq!(ctx.apps, 0);
        }
    }

    #[test]
    fn all_alignments_fit_with_long_names_and_app_overflow() {
        use Island::*;
        let sh = shared();
        for w in [800.0, 1366.0, 1920.0, 2560.0] {
            let (mut ctx, mut st) = screen(w, 768.0);
            st.cfg.general.name = "a".repeat(200);
            st.tasks.resize(90, Default::default());
            st.cfg.bar.order = vec![Status, Pill, Apps];
            st.cfg.bar.apps_left();
            for edge in [Edge::Top, Edge::Bottom] {
                st.cfg.bar.edge = edge;
                for align in [BarAlign::Left, BarAlign::Center, BarAlign::Right, BarAlign::Split] {
                    st.cfg.bar.align = align;
                    for grown in [None, Some((Pill, (456.0, 600.0))), Some((Status, (384.0, 500.0)))] {
                        let v = islands(&st, &sh, &mut ctx, grown);
                        assert!(v.windows(2).all(|p| p[0].1.right() + GAP <= p[1].1.x));
                        assert!(v.iter().all(|(_, r)| r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= 0.0 && r.bottom() <= ctx.h));
                        if let Some((anchor, size)) = grown {
                            assert!(v.iter().any(|(k, r)| *k == anchor && r.w == size.0));
                        } else {
                            assert_eq!(v.iter().map(|x| x.0).collect::<Vec<_>>(), [Apps, Status, Pill]);
                            assert!(ctx.apps < st.tasks.len());
                            if matches!(align, BarAlign::Left | BarAlign::Split) {
                                assert_eq!(v[0].1.x, MARGIN);
                            }
                            if matches!(align, BarAlign::Right | BarAlign::Split) {
                                assert_eq!(v[2].1.right(), w - MARGIN);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
