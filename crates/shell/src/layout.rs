//! Where the islands of one screen go.
use crate::state::{Pill, State, What};
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{BarAlign, Edge, Island};
pub use smooth_core::islands::{GAP, MARGIN};
use smooth_core::layout::{aligned, fit_apps, grow, pin_row, Item, Placed};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let cfg = &st.cfg.bar;
    let order = &cfg.order;
    let anchor = grown.map(|g| g.0);
    // A hidden anchor can still host a panel opened via a shortcut or the clock.
    let include = |i: &Island| Some(*i) == anchor || (!cfg.hidden_islands.contains(i) && (*i != Island::Pill || st.editing_bar.is_some() || cfg.greeting || st.pill() != Pill::Idle));
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    let mut items: Vec<_> = order.iter().filter(|i| include(i)).map(|i| Item { kind: *i, w: if *i == Island::Apps { 0.0 } else { bar::size(st, sh, *ctx, *i).0 } }).collect();
    // Keep the user's position in the order even when all favourite apps are closed.
    items.retain(|i| !matches!(i.kind, Island::Tray | Island::Steam) || i.w > 0.0);
    let apps = items.iter().any(|i| i.kind == Island::Apps);
    let n = st.tasks_on(ctx.monitor).len();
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
    // At the end of the row, the button for the desktop goes to the corner, where Windows has its own. The rest stays in the middle.
    let corner = items.pop_if(|i| i.kind == Island::ShowDesktop && !cfg.positions.contains_key(&Island::ShowDesktop)).map(|i| Placed { kind: i.kind, x: (ctx.w - MARGIN - i.w).floor(), w: i.w });
    let mut placed = aligned(&items, ctx.w, GAP, MARGIN, cfg.align);
    let corner = corner.filter(|c| {
        let room = placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x);
        if !room {
            items.push(Item { kind: c.kind, w: c.w });
            placed = aligned(&items, ctx.w, GAP, MARGIN, cfg.align);
        }
        room
    });
    let pinned = !cfg.positions.is_empty();
    if pinned {
        pin_row(&mut placed, corner.as_ref().map_or(ctx.w, |c| c.x - GAP + MARGIN), GAP, MARGIN, None, |id| cfg.positions.get(&id).copied());
    }
    if let Some((i, s)) = grown {
        let at = order.iter().position(|o| *o == i).unwrap_or(mid);
        let hold = if i == Island::Apps {
            0.5
        } else {
            match at.cmp(&mid) {
                Ordering::Less => 1.0,
                Ordering::Equal => 0.5,
                Ordering::Greater => 0.0,
            }
        };
        let panel_width = s.0.min(width);
        for item in items.iter_mut().filter(|item| item.kind == i) {
            item.w = panel_width;
        }
        let total = items.iter().map(|item| item.w).sum::<f32>() + GAP * items.len().saturating_sub(1) as f32;
        if total <= width && (pinned || i == Island::Apps || cfg.align != BarAlign::Center) {
            if pinned || i == Island::Apps {
                for p in placed.iter_mut().filter(|p| p.kind == i) {
                    p.x = (p.x + (p.w - panel_width) * 0.5).round();
                    p.w = panel_width;
                }
                pin_row(&mut placed, ctx.w, GAP, MARGIN, Some(i), |_| None);
            } else {
                placed = aligned(&items, ctx.w, GAP, MARGIN, cfg.align);
            }
        } else {
            placed = grow(&placed, i, panel_width, hold, ctx.w, GAP, MARGIN);
        }
    }
    // Like everything next to a panel, it leaves when there is no room for both.
    placed.extend(corner.filter(|c| placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x)));
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let line = if bottom { ctx.h - MARGIN - bar::PILL_H / 2.0 } else { MARGIN + bar::PILL_H / 2.0 };
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::pill_height(st),
            _ => bar::H,
        };
        // Panels grow away from the edge.
        (p.kind, rect(p.x, if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 }, p.w, h))
    };
    placed.into_iter().map(place).collect()
}

/// Keep the whole row clear, even when a notification makes the pill taller.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    let gap = if st.cfg.bar.magnify { 16.0 } else { 10.0 };
    let inset = MARGIN + bar::pill_height(st) + gap;
    let w = size.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
    let h = size.1.min((ctx.h - inset - MARGIN).max(1.0));
    let x = (from.cx() - w / 2.0).clamp(MARGIN, (ctx.w - w - MARGIN).max(MARGIN));
    let y = if st.cfg.bar.edge == Edge::Bottom { ctx.h - inset - h } else { inset };
    rect(x, y, w, h)
}

/// The editor floats clear of the tallest notification on either screen edge.
pub fn editor(ctx: Ctx, edge: Edge) -> Rect {
    let w = (ctx.w - 2.0 * MARGIN).clamp(1.0, 584.0);
    let h = 54.0;
    rect(((ctx.w - w) * 0.5).round(), if edge == Edge::Bottom { ctx.h - 88.0 - h } else { 88.0 }, w, h)
}

/// Closing the previous panel can move the island under the next one.
pub fn anchored(what: &What, from: Rect, places: &[(Island, Rect)]) -> Rect {
    let island = match what {
        What::Weather => Island::Status,
        What::Widget(i) if *i != Island::Apps => *i,
        _ => return from,
    };
    places.iter().find(|(k, _)| *k == island).map(|(_, r)| *r).unwrap_or(from)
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
    use smooth_core::islands::{arrange, Arrangement};
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { apps: 0, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn track_changes_keep_the_bar_still() {
        use crate::{state::What, views};
        use Island::*;
        let sh = shared();
        for width in [1366.0, 1707.0, 1920.0] {
            let (mut ctx, mut st) = screen(width, 1080.0);
            st.cfg.bar.order = vec![Disk, Memory, Cpu, Status, Apps, Pill, Ai];
            st.track = Some(smooth_platform::media::Track {
                app: "player".into(),
                title: "X".into(),
                artist: String::new(),
                cover: None,
                playing: true,
                position: 0.0,
                duration: 120.0,
                at: std::time::Instant::now(),
                can_next: true,
                can_prev: true,
                can_seek: true,
                can_shuffle: false,
                can_repeat: false,
                shuffle: false,
                repeat: smooth_platform::media::Repeat::Off,
                sources: 1,
            });
            let before = islands(&st, &sh, &mut ctx, None);
            assert!(st.hold_track(None));
            let mut paused = st.track.clone().unwrap();
            paused.playing = false;
            assert!(!st.hold_track(Some(&paused)));
            st.events.push(smooth_core::ics::Event { title: "Meeting".into(), place: String::new(), start: st.now + 600, end: st.now + 1200, all_day: false });
            assert!(st.hold_track(Some(&paused)));
            let key = views::key(&st, &What::Island(Pill));
            let track = st.track.as_mut().unwrap();
            track.title = "A long track title that needs to scroll inside the music pill".into();
            track.artist = "Artist".into();
            assert!(!st.hold_track(st.track.as_ref()));
            let after = islands(&st, &sh, &mut ctx, None);
            assert_eq!(before, after);
            assert_eq!(views::change(&key, &views::key(&st, &What::Island(Pill))), views::Change::InPlace);
        }
    }
    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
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
    fn popovers_clear_the_bar_on_both_edges() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (_, island) in &row {
                            match edge {
                                Edge::Bottom => assert!(r.bottom() + 10.0 <= island.y),
                                Edge::Top => assert!(r.y >= island.bottom() + 10.0),
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        let before = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.order.push(Island::ShowDesktop);
        let mut after = islands(&st, &sh, &mut ctx, None);
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        assert_eq!(after, before, "the others do not make room for it");
        // It gives way to a panel that needs its place.
        for (w, stays) in [(300.0, true), (1500.0, false)] {
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
            assert_eq!(v.iter().any(|(i, _)| *i == Island::ShowDesktop), stays);
        }
        // Anywhere else, and without room to stand apart, it is one of the row.
        st.cfg.bar.order.rotate_right(1);
        let v = islands(&st, &sh, &mut ctx, None);
        assert_eq!((v[0].0, v[0].1.right() + GAP), (Island::ShowDesktop, v[1].1.x));
        st.cfg.bar.order.rotate_left(1);
        let w = before.last().unwrap().1.right() - before[0].1.x + 2.0 * MARGIN + GAP + bar::H;
        let v = islands(&st, &sh, &mut screen(w, 864.0).0, None);
        assert_eq!(v[v.len() - 2].1.right() + GAP, v[v.len() - 1].1.x);
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        // One that may stand apart from the row has a test of its own.
        st.cfg.bar.order = Island::ALL.iter().copied().filter(|i| *i != Island::ShowDesktop).collect();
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
    fn alignment_controls_clear_the_islands_and_layouts_fit_on_both_edges() {
        let sh = shared();
        for width in [800.0, 1366.0, 1920.0, 2560.0] {
            let (mut ctx, mut st) = screen(width, 768.0);
            st.tasks.resize(12, Default::default());
            st.editing_bar = Some(smooth_core::islands::Edit::begin(&st.cfg.bar));
            for edge in [Edge::Top, Edge::Bottom] {
                st.cfg.bar.edge = edge;
                let tools = editor(ctx, edge);
                assert!((tools.cx() - width * 0.5).abs() <= 0.5);
                for count in [1, 2, 3, 4, Island::ALL.len()] {
                    st.cfg.bar.order = Island::ALL[..count].to_vec();
                    for mode in [Arrangement::Center, Arrangement::Symmetric, Arrangement::Distribute] {
                        let row = islands(&st, &sh, &mut ctx, None).into_iter().map(|(kind, r)| Placed { kind, x: r.x, w: r.w }).collect();
                        arrange(&mut st.cfg.bar, row, width, mode);
                        let v = islands(&st, &sh, &mut ctx, None);
                        assert!(v.windows(2).all(|pair| pair[0].1.right() + GAP <= pair[1].1.x));
                        assert!(v.iter().all(|(_, r)| r.x >= MARGIN && r.right() <= width - MARGIN && (r.bottom() < tools.y || r.y > tools.bottom())));
                        if v.len() == 1 {
                            assert!((v[0].1.cx() - width * 0.5).abs() <= 0.5);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pinned_layout_survives_panels_and_monitor_changes() {
        use Island::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.order = vec![Apps, Status, Pill];
        st.tasks.resize(8, Default::default());
        st.cfg.bar.positions = [(Apps, 3000), (Status, 45000), (Pill, 62000)].into();
        for w in [800.0, 1366.0, 1920.0, 2560.0] {
            ctx.w = w;
            for edge in [Edge::Top, Edge::Bottom] {
                st.cfg.bar.edge = edge;
                let before = islands(&st, &sh, &mut ctx, None);
                for anchor in [Apps, Pill, Status] {
                    let v = islands(&st, &sh, &mut ctx, Some((anchor, (640.0, 540.0))));
                    assert!(v.iter().any(|(k, r)| *k == anchor && r.w == 640.0));
                    assert!(v.windows(2).all(|p| p[0].1.right() + GAP <= p[1].1.x));
                    assert!(v.iter().all(|(_, r)| r.x >= MARGIN && r.right() <= w - MARGIN));
                    assert_eq!(islands(&st, &sh, &mut ctx, None), before);
                }
            }
        }
    }

    #[test]
    fn editing_reveals_a_quiet_pill_but_never_a_disabled_one() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.greeting = false;
        st.editing_bar = Some(smooth_core::islands::Edit::begin(&st.cfg.bar));
        assert!(islands(&st, &sh, &mut ctx, None).iter().any(|p| p.0 == Island::Pill));
        st.cfg.bar.show(Island::Pill, false);
        assert!(!islands(&st, &sh, &mut ctx, None).iter().any(|p| p.0 == Island::Pill));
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
