//! The bar: the islands and the pill at rest.
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::Align;
use smooth_core::agents::Phase;
use smooth_core::badges::Badge;
use smooth_core::color::{Color, Palette};
use smooth_core::config::{Ai, Count, Detail, DiskShows, Island, Ring};
use smooth_core::date::{countdown, minutes, Date};
use smooth_core::feeds::Sky;
use smooth_core::i18n::{plural, span, tr, weekday_short};
use smooth_core::islands::Arrangement;
use smooth_core::{rect, Rect};

pub const H: f32 = 40.0;
pub const PILL_H: f32 = 46.0;
pub const SLOT: f32 = 42.0;
/// The sprite of the mark, among those of the apps.
const START: &str = "start:";
/// The picture of a screenshot in the pill.
const SHOT_H: f32 = 34.0;
const SHOT_GAP: f32 = 6.0;
pub const SHOT_ROUND: f32 = 10.0;
pub const CODE_SIZE: (f32, f32) = (400.0, 196.0);

/// Lays things out from left to right. Without a painter it only measures.
struct Flow<'u, 'a, 'p> {
    ui: Option<&'u mut Ui<'a, 'p>>,
    sh: &'u Shared,
    c: Palette,
    x: f32,
    h: f32,
}
impl<'a, 'p> Flow<'_, 'a, 'p> {
    fn add(&mut self, w: f32, f: impl FnOnce(&mut Ui<'a, 'p>, Rect)) {
        let r = rect(self.x, 0.0, w, self.h);
        if let Some(ui) = &mut self.ui {
            f(ui, r);
        }
        self.x += w;
    }
    fn gap(&mut self, w: f32) {
        self.x += w;
    }
    fn text(&mut self, s: &str, size: f32, weight: u16, col: Color) {
        self.sized(s, s, size, weight, col);
    }
    /// Text in the space `like` would take, so that the island does not twitch with every digit.
    fn sized(&mut self, s: &str, like: &str, size: f32, weight: u16, col: Color) {
        let sw = self.sh.measure(s, size, weight, None).0;
        let lw = if s == like { sw } else { self.sh.measure(like, size, weight, None).0 };
        let w = sw.max(lw).ceil() + 1.0;
        self.add(w, |ui, r| ui.text(s, r, size, weight, col));
    }
    fn icon(&mut self, glyph: char, size: f32, col: Color) {
        self.add(size + 2.0, |ui, r| ui.p.icon(glyph, r, size, col));
    }
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, i: Island) -> (f32, f32) {
    let h = if i == Island::Pill { pill_height(st) } else { H };
    let mut f = Flow { ui: None, sh, c: st.pal, x: 0.0, h };
    island(&mut f, st, ctx, i);
    (f.x.ceil(), h)
}
pub fn pill_height(st: &State) -> f32 {
    match st.pill() {
        Pill::Toast => 62.0,
        _ => PILL_H,
    }
}
pub fn draw(ui: &mut Ui, i: Island) {
    let (st, ctx, c, h) = (ui.st, ui.ctx, ui.c, ui.p.area().h);
    let sh = ui.p.shared();
    if let Some(whole) = whole(st, i) {
        let a = ui.p.area();
        let s = ui.spot(a, &whole.0, a.h / 2.0, whole.1);
        s.alt = Act::Open(What::Menu(Menu::Bar(i)));
        s.detail = detail(st, i);
        s.take = st.shot.map(|s| s.id).filter(|_| i == Island::Pill && st.pill() == Pill::Shot);
        // Without words on it, it says them when pointed at.
        s.tip = match i {
            Island::Ai if st.cfg.ai.detail == Detail::Rings || (st.cfg.ai.detail == Detail::Accounts && (!st.cfg.ai.names || !st.cfg.ai.numbers || st.cfg.ai.rings == Ring::Dual)) => {
                Some(s.detail.clone())
            }
            Island::Steam => Some(s.detail.clone()),
            Island::ShowDesktop => Some(s.label.clone()),
            _ => None,
        };
    }
    island(&mut Flow { ui: Some(ui), sh, c, x: 0.0, h }, st, ctx, i);
    if st.editing_bar.is_some() {
        let area = ui.p.area();
        ui.p.stroke(area.inset(1.0, 1.0), h * 0.5 - 1.0, 2.0, c.accent);
        ui.p.fill(rect(area.cx() - 10.0, 3.0, 20.0, 2.5), 1.25, c.accent);
        // An icon is a grip on the whole island here, never an app launch.
        ui.out.spots.clear();
        let s = ui.spot(area, super::settings::island_name(i), h * 0.5, Act::Open(What::Menu(Menu::Bar(i))));
        s.alt = s.act.clone();
    }
}

/// Controls stay above the bar so they never cover a drag target.
pub fn editor(ui: &mut Ui) {
    let mut row = ui.p.area().inset(9.0, 9.0);
    let c = ui.c;
    let compact = row.w < 530.0;
    let done = row.cut_right(if compact { 42.0 } else { 88.0 });
    if compact {
        ui.button(done, None, "", Kind::Primary, Act::EditBar(false)).label = tr("Done").into();
        ui.p.icon(g::CHECK, done, 16.0, c.on_accent);
    } else {
        ui.button(done, Some(g::CHECK), tr("Done"), Kind::Primary, Act::EditBar(false));
    }
    row.cut_right(5.0);
    ui.icon_button(row.cut_right(36.0), g::CLOSE, tr("Cancel"), Act::CancelBarEdit).tip = Some(tr("Restore the layout from before editing").into());
    row.cut_right(7.0);
    let snap = row.cut_left(if compact { 52.0 } else { 136.0 });
    if !compact {
        ui.text(tr("Snapping"), rect(snap.x + 8.0, snap.y, snap.w - 55.0, snap.h), 13.0, 600, c.text);
    }
    ui.toggle(snap, 0.0, 12.0, ui.st.cfg.bar.snap, tr("Snapping"), Act::Set(std::rc::Rc::new(|cfg| cfg.bar.snap ^= true))).tip = Some(tr("Snap to the centre, edges and equal gaps").into());
    row.cut_left(12.0);
    ui.p.fill(row.cut_left(1.0).inset(0.0, 6.0), 0.5, c.line);
    row.cut_left(10.0);
    let actions = [
        (tr("Centre bar"), Arrangement::Center, tr("Keep the gaps and centre the group")),
        (tr("Symmetry"), Arrangement::Symmetric, tr("Match the outer margins and centre the middle island")),
        (tr("Equal gaps"), Arrangement::Distribute, tr("Space islands evenly across the screen")),
    ];
    for (r, (label, mode, tip)) in row.columns(3, 4.0).into_iter().zip(actions) {
        let button = ui.button(r, None, label, Kind::Normal, Act::Arrange(mode));
        button.tip = Some(tip.into());
    }
}

/// What an island says, in words.
fn detail(st: &State, i: Island) -> String {
    let s = &st.stats;
    match i {
        Island::Memory if s.mem_total > 0 => format!("{}, {}", percent(s.mem_used as f32 / s.mem_total as f32), bytes(s.mem_used)),
        Island::Cpu => percent(s.cpu),
        Island::Disk => s.disks.first().map_or(String::new(), |d| match st.cfg.bar.disk {
            DiskShows::Free => format!("{}: {}", d.letter, tr("{} free").replace("{}", &bytes(d.free))),
            DiskShows::Activity => format!("{}: {}", d.letter, tr("{} active").replace("{}", &percent(d.busy))),
        }),
        Island::Network => format!("{} {}, {} {}", tr("Download"), speed(s.down), tr("Upload"), speed(s.up)),
        Island::Ai => {
            let now = utc(st);
            let all: Vec<_> = on_bar(st)
                .map(|(p, w)| {
                    if st.cfg.ai.detail == Detail::Accounts && st.cfg.ai.rings == Ring::Dual {
                        if let Some((outer, Some(inner))) = p.dual(now) {
                            return format!("{} {} / {}", p.name, percent(st.cfg.ai.shown(outer.used / 100.0)), percent(st.cfg.ai.shown(inner.used / 100.0)));
                        }
                    }
                    format!("{} {}", p.name, percent(st.cfg.ai.shown(w.used / 100.0)))
                })
                .collect();
            let what = if st.cfg.ai.count == Count::Left && !all.is_empty() { format!("{} ", tr("Left:")) } else { String::new() };
            what + &all.join(", ")
        }
        Island::ScreenTime => span(st.screen.total(Date::of(st.now))),
        Island::Steam => st.steam.as_ref().map_or(String::new(), |p| {
            let mut v = vec![p.label.clone()];
            if p.total > 0 {
                v.push(format!("{} / {}", bytes(p.done), bytes(p.total)));
            } else {
                v.push(bytes(p.done));
            }
            if p.paused {
                v.push(tr("Paused").into());
            } else if p.speed > 0.0 {
                v.push(mbps(p.speed));
            }
            v.join(" · ")
        }),
        _ => String::new(),
    }
}

/// Islands that are one big button: what they are called and what they open.
fn whole(st: &State, i: Island) -> Option<(String, Act)> {
    match i {
        Island::Pill => Some(match st.pill() {
            Pill::Toast => {
                let t = st.toast.as_ref()?;
                (
                    format!("{}: {}. {}", t.note.app, t.note.title, t.note.body),
                    match &t.to {
                        To::Sender => Act::NoteOpen(t.note.id),
                        To::Thread(id) => Act::Agent(id.clone()),
                        To::Update => Act::Open(What::Update),
                    },
                )
            }
            Pill::Agents => match st.busy_agents()[..] {
                [a] => (format!("{}: {}", a.title, doing(a.phase)), Act::Agent(a.id.clone())),
                _ => ("T3 Code".into(), st.t3().map_or(Act::Toggle(What::Home), |a| Act::App(a.id.clone()))),
            },
            Pill::Shot => (tr("Screenshot").into(), Act::Open(What::Shot)),
            Pill::Code => (format!("{}: {}", tr("Copy"), st.code.as_ref()?.digits), Act::CopyCode),
            Pill::Media => (st.track.as_ref().map(|t| format!("{} – {}", t.title, t.artist))?, Act::Toggle(What::Home)),
            _ => (tr("Home").to_string(), Act::Toggle(What::Home)),
        }),
        Island::ShowDesktop => Some((super::settings::island_name(i).into(), Act::ShowDesktop)),
        Island::Status | Island::Apps | Island::Tray => None,
        _ => Some((super::settings::island_name(i).into(), Act::Toggle(What::Widget(i)))),
    }
}

/// The AI accounts on the bar, each with the limit that stands for it.
fn on_bar(st: &State) -> impl Iterator<Item = (&smooth_core::usage::Plan, smooth_core::usage::Window)> {
    let seats = smooth_core::usage::seats(&st.cfg.ai, &st.accounts);
    st.accounts.iter().zip(seats).filter(|x| x.1 == smooth_core::config::Seat::Bar).filter_map(|(p, _)| Some((p, p.main(st.cfg.ai.number, utc(st))?)))
}

pub fn percent(v: f32) -> String {
    smooth_core::i18n::percent((v.clamp(0.0, 1.0) * 100.0).round() as u32)
}
pub fn load_color(c: &Palette, v: f32) -> Color {
    if v > 0.92 {
        c.bad
    } else if v > 0.8 {
        c.warn
    } else {
        c.accent
    }
}
/// The empty part next to it. That is all there is to see of a limit with nothing left, so it has to say so.
pub fn load_track(c: &Palette, v: f32) -> Color {
    if v > 0.8 {
        load_color(c, v).alpha(0.3)
    } else {
        c.track
    }
}
/// How far a limit is used, in words.
pub fn limit(ai: &Ai, used: f32) -> String {
    let p = percent(ai.shown(used / 100.0));
    match ai.count {
        Count::Left => tr("{} left").replace("{}", &p),
        Count::Used => p,
    }
}
pub fn speed(v: f64) -> String {
    format!("{}{}", bytes(v as u64), tr("/s"))
}
pub fn mbps(bytes_per_sec: f64) -> String {
    let bits = (bytes_per_sec.max(0.0)) * 8.0;
    if bits >= 1_000_000.0 {
        format!("{:.1} Mbps", bits / 1_000_000.0)
    } else if bits >= 1_000.0 {
        format!("{:.0} Kbps", bits / 1_000.0)
    } else {
        format!("{:.0} bps", bits)
    }
}

fn gauge(f: &mut Flow, v: f32, glyph: char) {
    let c = f.c;
    f.add(24.0, |ui, r| {
        ui.p.ring(r.cx(), r.cy(), 11.0, 2.4, v, load_color(&c, v), c.track);
        ui.p.icon(glyph, r, 10.0, c.dim);
    });
}

pub fn sky_glyph(s: Sky, day: bool) -> &'static str {
    match s {
        Sky::Clear if day => "☀️",
        Sky::Clear => "🌙",
        Sky::Partly if day => "⛅",
        Sky::Partly | Sky::Cloudy => "☁️",
        Sky::Fog => "🌫️",
        Sky::Rain => "🌧️",
        Sky::Snow => "🌨️",
        Sky::Storm => "⛈️",
    }
}
pub fn degrees(st: &State, t: f32) -> String {
    let t = if st.cfg.weather.units == smooth_core::config::Units::Fahrenheit { t * 1.8 + 32.0 } else { t };
    format!("{}°", t.round() as i32)
}
pub fn net_glyph(st: &State) -> char {
    let n = &st.net;
    if n.name.is_empty() {
        g::OFFLINE
    } else if n.wireless {
        g::WIFI[n.bars.min(4) as usize]
    } else {
        g::ETHERNET
    }
}
pub fn volume_glyph(st: &State) -> char {
    let s = &st.sound;
    match (s.volume * 100.0) as u32 {
        _ if s.muted => g::MUTE,
        0 => g::VOLUME[0],
        1..=33 => g::VOLUME[1],
        34..=66 => g::VOLUME[2],
        _ => g::VOLUME[3],
    }
}
pub fn battery_glyph(b: &smooth_platform::power::Battery) -> char {
    let i = (b.percent as usize + 5) / 10;
    if b.plugged {
        g::CHARGING[i.min(10)]
    } else {
        g::BATTERY[i.min(10)]
    }
}

fn pinned_tray(st: &State) -> impl Iterator<Item = usize> + '_ {
    st.cfg.bar.tray_pins.iter().filter_map(|key| st.tray.iter().position(|t| t.available() && t.pin_key == *key))
}

fn tray(f: &mut Flow, st: &State, ctx: Ctx) {
    let pins: Vec<_> = pinned_tray(st).collect();
    if pins.is_empty() {
        return;
    }
    let slots = ((ctx.w * 0.18 / 32.0) as usize).max(2);
    let visible = if pins.len() > slots { slots - 1 } else { pins.len() };
    f.gap(5.0);
    for &i in &pins[..visible] {
        f.add(32.0, |ui, r| super::quick::tray_icon(ui, i, r.center(32.0, 32.0)));
    }
    if visible < pins.len() {
        f.add(36.0, |ui, r| {
            let q = r.center(36.0, 32.0);
            ui.center(&format!("+{}", pins.len() - visible), q, 12.0, 600, ui.c.dim);
            ui.spot(q, tr("In the background"), 11.0, Act::Open(What::Quick(Quick::Main)));
        });
    }
    f.gap(5.0);
}

fn island(f: &mut Flow, st: &State, ctx: Ctx, i: Island) {
    let c = f.c;
    let day = Date::of(st.now);
    match i {
        Island::Pill => return pill(f, st, ctx),
        Island::Apps => return apps(f, st, ctx),
        Island::Tray => return tray(f, st, ctx),
        Island::Steam if st.steam.is_none() => return,
        Island::ShowDesktop => return f.add(H, |ui, r| ui.p.icon(g::SCREEN, r, 18.0, c.text)),
        Island::Status => {
            f.gap(6.0);
            let chunk = |f: &mut Flow, label: &str, detail: String, act: Act, draw: &mut dyn FnMut(&mut Flow)| {
                let from = f.x;
                // The clickable area goes under what is drawn, so reserve it first.
                f.gap(9.0);
                draw(f);
                f.gap(9.0);
                let r = rect(from, 4.0, f.x - from, f.h - 8.0);
                if let Some(ui) = &mut f.ui {
                    let s = ui.spot(r, label, 16.0, act);
                    s.alt = Act::Open(What::Menu(Menu::Bar(i)));
                    s.detail = detail;
                }
            };
            if let Some(w) = &st.weather {
                chunk(f, tr("Weather"), degrees(st, w.temp), Act::Toggle(What::Weather), &mut |f| {
                    f.text(sky_glyph(w.sky, w.day), 14.0, 400, c.text);
                    f.gap(5.0);
                    f.text(&degrees(st, w.temp), 13.0, 600, c.text);
                });
            }
            let now = format!("{}, {}", if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name }, percent(st.sound.volume));
            chunk(f, tr("Quick settings"), now, Act::Toggle(What::Quick(Quick::Main)), &mut |f| {
                if !st.in_use.microphone.is_empty() {
                    f.icon(g::MIC, 13.0, c.warn);
                    f.gap(7.0);
                }
                if !st.in_use.camera.is_empty() {
                    f.icon(g::CAMERA, 13.0, c.good);
                    f.gap(7.0);
                }
                f.icon(net_glyph(st), 15.0, if st.net.online { c.text } else { c.dim });
                f.gap(8.0);
                f.icon(volume_glyph(st), 15.0, if st.sound.muted { c.dim } else { c.text });
                if let Some(b) = &st.battery {
                    f.gap(8.0);
                    f.icon(battery_glyph(b), 17.0, if b.percent <= 10 && !b.plugged { c.bad } else { c.text });
                    f.gap(3.0);
                    f.sized(&smooth_core::i18n::percent(b.percent), &percent(1.0), 12.5, 400, c.dim);
                }
                if let Some(m) = &st.mouse {
                    f.gap(8.0);
                    let low = m.percent <= 15 && m.charging != Some(true);
                    let ink = if st.mouse_stale {
                        c.dim
                    } else if low {
                        c.bad
                    } else {
                        c.text
                    };
                    f.icon('\u{E962}', 15.0, ink);
                    f.gap(3.0);
                    f.sized(&smooth_core::i18n::percent(m.percent), &percent(1.0), 12.5, 400, if low && !st.mouse_stale { c.bad } else { c.dim });
                    if m.charging == Some(true) && !st.mouse_stale {
                        f.gap(2.0);
                        f.icon(g::BOLT, 11.0, c.accent);
                    }
                }
            });
            let now = smooth_core::i18n::long_date(day) + ", " + &st.clock(minutes(st.now));
            chunk(f, tr("Home"), now, Act::Toggle(What::Home), &mut |f| {
                let wd = weekday_short(day.weekday());
                let date = if smooth_core::i18n::language_code() == "tr" { format!("{} {wd}", day.d) } else { format!("{wd} {}", day.d) };
                f.text(&date, 13.0, 400, c.dim);
                f.gap(7.0);
                f.sized(&st.clock(minutes(st.now)), &st.clock(20 * 60), 13.5, 600, c.text);
            });
            f.gap(6.0);
            return;
        }
        _ => {}
    }
    f.gap(10.0);
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            gauge(f, v, g::MEMORY);
            f.gap(8.0);
            f.sized(&percent(v), &percent(1.0), 13.0, 600, c.text);
            f.gap(6.0);
            f.sized(&bytes(s.mem_used), &bytes(s.mem_total), 12.5, 400, c.dim);
        }
        Island::Cpu => {
            let v = st.stats.cpu;
            f.icon(g::CPU, 15.0, c.dim);
            f.gap(7.0);
            f.sized(&percent(v), &percent(1.0), 13.0, 600, c.text);
            f.gap(8.0);
            f.add(52.0, |ui, r| {
                let mut h: Vec<f32> = st.cpu.iter().copied().collect();
                while h.len() < 30 {
                    h.insert(0, 0.0);
                }
                ui.p.chart(rect(r.x, 11.0, r.w, r.h - 22.0), &h[h.len() - 30..], 1.6, load_color(&c, v), true);
            });
        }
        Island::Disk => {
            let d = st.stats.disks.first().cloned().unwrap_or_default();
            match st.cfg.bar.disk {
                DiskShows::Free => {
                    let v = if d.total > 0 { 1.0 - d.free as f32 / d.total as f32 } else { 0.0 };
                    gauge(f, v, g::DISK);
                    f.gap(8.0);
                    f.text(&bytes(d.free), 13.0, 600, c.text);
                    f.gap(5.0);
                    f.text(tr("free"), 12.5, 400, c.dim);
                }
                DiskShows::Activity => {
                    gauge(f, d.busy, g::DISK);
                    f.gap(8.0);
                    f.sized(&percent(d.busy), &percent(1.0), 13.0, 600, c.text);
                }
            }
        }
        Island::Network => {
            for (glyph, v) in [('↓', st.stats.down), ('↑', st.stats.up)] {
                f.text(&glyph.to_string(), 13.0, 600, c.accent);
                f.gap(4.0);
                f.sized(&speed(v), "88.8 MB/s", 12.5, 400, c.text);
                f.gap(if glyph == '↓' { 8.0 } else { 0.0 });
            }
        }
        Island::Ai => {
            let mut any = false;
            let cfg = &st.cfg.ai;
            if cfg.detail == Detail::Rings && on_bar(st).next().is_some() {
                // One small thing, quiet until a limit is nearly used up. The rest is a click away.
                f.x = (f.h - 24.0) / 2.0;
                f.add(24.0, |ui, r| {
                    for (i, (_, w)) in on_bar(st).take(3).enumerate() {
                        let v = w.used / 100.0;
                        ui.p.ring(r.cx(), r.cy(), 10.6 - 3.7 * i as f32, 2.3, cfg.shown(v), if v > 0.8 { load_color(&c, v) } else { c.dim }, load_track(&c, v));
                    }
                });
                f.x += (f.h - 24.0) / 2.0;
                return;
            }
            let now = utc(st);
            for (p, w) in on_bar(st) {
                let v = w.used / 100.0;
                let shown = cfg.shown(v);
                f.gap(if any { 12.0 } else { 0.0 });
                any = true;
                if cfg.detail == Detail::Accounts {
                    let mut part = false;
                    match cfg.rings {
                        Ring::Single => {
                            f.add(20.0, |ui, r| ui.p.ring(r.cx(), r.cy(), 8.5, 3.0, shown, load_color(&c, v), load_track(&c, v)));
                            part = true;
                        }
                        Ring::Dual => {
                            let pair = p.dual(now);
                            f.add(24.0, |ui, r| match &pair {
                                Some((outer, Some(inner))) => {
                                    let (vo, vi) = (outer.used / 100.0, inner.used / 100.0);
                                    ui.p.ring(r.cx(), r.cy(), 10.0, 2.4, cfg.shown(vo), load_color(&c, vo), load_track(&c, vo));
                                    let inner_col = if vi > 0.8 { load_color(&c, vi) } else { c.accent.mix(c.text, 0.35) };
                                    ui.p.ring(r.cx(), r.cy(), 5.8, 2.2, cfg.shown(vi), inner_col, load_track(&c, vi));
                                }
                                _ => ui.p.ring(r.cx(), r.cy(), 8.5, 3.0, shown, load_color(&c, v), load_track(&c, v)),
                            });
                            part = true;
                        }
                        Ring::Off => {}
                    }
                    if cfg.logos {
                        if part {
                            f.gap(6.0);
                        }
                        f.add(16.0, |ui, r| super::widgets::ai_logo(ui, &p.maker, r.center(16.0, 16.0)));
                        part = true;
                    }
                    if cfg.names {
                        if part {
                            f.gap(if cfg.logos { 5.0 } else { 7.0 });
                        }
                        f.text(&p.name, 12.5, 400, c.dim);
                        part = true;
                    }
                    if cfg.numbers {
                        if part {
                            f.gap(if cfg.names || cfg.logos { 5.0 } else { 7.0 });
                        }
                        f.sized(&percent(shown), &percent(1.0), 13.0, 600, c.text);
                    }
                } else {
                    f.add(20.0, |ui, r| ui.p.ring(r.cx(), r.cy(), 8.5, 3.0, shown, load_color(&c, v), load_track(&c, v)));
                    f.gap(7.0);
                    if cfg.detail == Detail::Names {
                        f.text(&p.name, 12.5, 400, c.dim);
                        f.gap(5.0);
                    }
                    f.sized(&percent(shown), &percent(1.0), 13.0, 600, c.text);
                }
            }
            if !any {
                f.icon(g::BOLT, 14.0, c.dim);
                f.gap(7.0);
                f.text(tr("AI limits"), 12.5, 400, c.dim);
            } else if cfg.detail == Detail::Accounts && !cfg.numbers {
                f.gap(12.0);
                return;
            }
        }
        Island::Github => {
            let today = st.github.iter().find(|d| d.0 == day).map_or(0, |d| d.2);
            f.icon(g::CODE, 14.0, c.dim);
            f.gap(8.0);
            if smooth_core::i18n::language_code() == "tr" {
                f.text(tr("today"), 12.5, 400, c.dim);
                f.gap(5.0);
            }
            f.text(&today.to_string(), 13.0, 600, c.text);
            if smooth_core::i18n::language_code() != "tr" {
                f.gap(5.0);
                f.text(tr("today"), 12.5, 400, c.dim);
            }
            f.gap(9.0);
            for i in (0..7).rev() {
                let level = st.github.iter().find(|d| d.0 == day.add(-i)).map_or(0, |d| d.1);
                f.add(10.0, |ui, r| ui.p.fill(r.center(10.0, 10.0), 3.0, level_color(&c, level)));
                f.gap(if i > 0 { 3.0 } else { 0.0 });
            }
        }
        Island::ScreenTime => {
            for (id, _) in st.screen.top(day, 3) {
                f.add(20.0, |ui, r| ui.picture(&IconRef::App(id), r.center(20.0, 20.0)));
                f.gap(3.0);
            }
            f.gap(5.0);
            f.text(&span(st.screen.total(day)), 13.0, 600, c.text);
        }
        Island::Steam => {
            let Some(p) = &st.steam else { return };
            f.icon(if p.paused { g::PAUSE } else { g::DOWNLOAD }, 14.0, c.dim);
            f.gap(8.0);
            let w = f.sh.measure(&p.name, 12.5, 400, None).0.ceil().min(130.0) + 1.0;
            f.add(w, |ui, r| ui.text(&p.name, r, 12.5, 400, c.dim));
            if p.total > 0 {
                f.gap(9.0);
                f.add(64.0, |ui, r| {
                    let b = rect(r.x, r.cy() - 2.5, r.w, 5.0);
                    ui.p.fill(b, 2.5, c.track);
                    ui.p.fill(rect(b.x, b.y, (b.w * p.part()).max(5.0), b.h), 2.5, if p.paused { c.faint } else { c.accent });
                });
                f.gap(9.0);
                f.sized(&percent(p.part()), "88%", 13.0, 600, c.text);
            } else {
                f.gap(9.0);
                let label = if p.speed > 0.0 { mbps(p.speed) } else { bytes(p.done) };
                f.sized(&label, "888.8 Mbps", 12.5, 600, c.text);
            }
        }
        Island::Custom => {
            f.icon(g::BOLT, 14.0, c.dim);
            f.gap(8.0);
            match st.readings.iter().find(|r| r.ok) {
                Some(r) => {
                    f.text(&r.name, 12.5, 400, c.dim);
                    f.gap(6.0);
                    f.text(&format!("{}{}", r.value, if r.unit.is_empty() { String::new() } else { format!(" {}", r.unit) }), 13.0, 600, c.text);
                    let more = st.readings.iter().filter(|r| r.ok).count().saturating_sub(1);
                    if more > 0 {
                        f.gap(6.0);
                        f.text(&format!("+{more}"), 12.0, 400, c.faint);
                    }
                }
                None => f.text(tr("Custom widgets"), 12.5, 400, c.dim),
            }
        }
        Island::Wallpaper => {
            f.x = 5.0;
            f.add(74.0, |ui, r| {
                let r = r.inset(0.0, 5.0);
                match &st.wallpaper {
                    Some(b) => ui.p.image(b, r, r.h / 2.0, 1.0),
                    None => ui.p.fill(r, r.h / 2.0, c.track),
                }
            });
            f.gap(5.0);
            return;
        }
        _ => {}
    }
    f.gap(14.0);
}

/// Seconds since 1970 in UTC; the state keeps local time.
pub fn utc(_: &State) -> i64 {
    smooth_platform::util::now()
}
pub fn level_color(c: &Palette, level: u8) -> Color {
    match level {
        0 => c.track,
        n => c.accent.alpha([0.35, 0.55, 0.78, 1.0][(n as usize - 1).min(3)]),
    }
}

pub fn badge_label(name: &str, badge: Option<Badge>) -> String {
    match badge {
        Some(Badge::Count(n)) => format!("{name}, {}", tr("{} unread").replace("{}", &n.to_string())),
        Some(Badge::MoreThan(n)) => format!("{name}, {}", tr("{} unread").replace("{}", &format!("{n}+"))),
        Some(Badge::Dot) => format!("{name}, {}", tr("New activity")),
        None => name.into(),
    }
}

fn apps(f: &mut Flow, st: &State, ctx: Ctx) {
    let c = f.c;
    let icon = st.cfg.bar.icon_size;
    f.gap(5.0);
    f.add(SLOT, |ui, r| {
        let a = r.center(36.0, 32.0);
        let draw = if !st.cfg.look.logo.is_empty() { st.icon(&format!("{}{}", crate::icons::FACE, st.cfg.look.logo)).map(Drawn::Logo).unwrap_or(Drawn::Mark) } else { Drawn::Mark };
        ui.out.sprites.push(Sprite { key: START.into(), r: a.center(icon, icon), draw, magnify: true });
        let s = ui.spot(a, tr("Start"), 11.0, Act::Toggle(What::Start));
        s.alt = Act::Open(What::Menu(Menu::Power));
        s.pic = Some(START.into());
    });
    let tasks = st.tasks_on(ctx.monitor);
    let n = tasks.len().min(ctx.apps);
    for t in &tasks[..n] {
        f.add(SLOT, |ui, r| {
            let name = st.app_name(&t.id);
            let on = t.windows.contains(&st.active);
            let alert = st.alert(t);
            let open = if t.windows.is_empty() { String::new() } else { format!(", {}", plural(t.windows.len() as u64, "window", "windows")) };
            let badge = st.badge(t);
            let label = badge_label(&name, badge);
            let s = ui.spot(r.center(38.0, 34.0), &format!("{label}{open}"), 11.0, Act::App(t.id.clone()));
            s.alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
            s.tip = st.cfg.bar.labels.then_some(label);
            s.drag = Some(t.id.clone());
            s.pic = s.drag.clone();
            let icon = rect(r.cx() - icon / 2.0, r.cy() - icon / 2.0 - 1.0, icon, icon);
            let picture = st.cfg.bar.icons.get(&t.id).and_then(|path| st.icon(path)).or_else(|| st.icon(&t.id));
            let draw = Drawn::App(picture, name, badge);
            ui.out.sprites.push(Sprite { key: t.id.clone(), r: icon.inset(-APP_PAD_X, -APP_PAD_Y), draw, magnify: true });
            if !t.windows.is_empty() {
                let w = if on {
                    16.0
                } else if t.windows.len() > 1 {
                    9.0
                } else {
                    4.0
                };
                let col = if alert {
                    c.warn
                } else if on {
                    c.accent
                } else {
                    c.faint
                };
                ui.out.sprites.push(Sprite { key: format!("dot:{}", t.id), r: rect(r.cx() - w / 2.0, r.bottom() - 6.0, w, 3.4), draw: Drawn::Dot(col), magnify: false });
            }
        });
    }
    if n < tasks.len() {
        f.add(SLOT, |ui, r| {
            let alert = tasks[n..].iter().any(|t| st.alert(t));
            ui.p.icon(g::MORE, r, 16.0, if alert { c.warn } else { c.dim });
            ui.spot(r.center(36.0, 32.0), tr("More apps"), 11.0, Act::Toggle(What::Widget(Island::Apps)));
        });
    }
    f.gap(5.0);
}

/// What an agent is up to.
pub fn doing(p: Phase) -> &'static str {
    match p {
        Phase::Question => tr("Waiting for your answer"),
        Phase::Approval => tr("Waiting for your permission"),
        Phase::Failed => tr("Stopped by an error"),
        Phase::Done => tr("Finished"),
        Phase::Working | Phase::Idle => tr("At work"),
    }
}
pub fn greeting(st: &State) -> String {
    if !st.cfg.bar.greeting {
        return tr("Home").into();
    }
    let hello = match minutes(st.now) / 60 {
        5..=11 => tr("Good morning"),
        12..=17 => tr("Good afternoon"),
        18..=22 => tr("Good evening"),
        _ => tr("Good night"),
    };
    let name = if st.cfg.general.name.is_empty() { st.user.split(' ').next().unwrap_or("") } else { &st.cfg.general.name };
    if name.is_empty() {
        hello.into()
    } else {
        format!("{hello}, {name}")
    }
}
/// The colour of the album cover, if that is wanted and there is one.
pub fn music_color(st: &State) -> Color {
    st.cover
        .as_ref()
        .and_then(|c| c.2)
        .filter(|_| st.cfg.look.album_colour)
        .or_else(|| st.track.as_ref().is_some_and(|t| smooth_platform::media::is_spotify(&t.app)).then_some(smooth_core::color::rgb(0x1DB954)))
        .unwrap_or(st.pal.accent)
}

/// Where the picture of a screenshot sits in the pill.
pub fn shot_place(st: &State) -> Option<Rect> {
    let p = st.stash.get(st.shot?.id)?.picture?;
    let w = (SHOT_H * p.w as f32 / p.h.max(1) as f32).clamp(SHOT_H, 64.0).round();
    Some(rect(SHOT_GAP, (PILL_H - SHOT_H) / 2.0, w, SHOT_H))
}

#[derive(Debug, PartialEq)]
struct VolumeLayout {
    pad: f32,
    gap: f32,
    track: f32,
}
fn volume_layout(target: f32, icon_w: f32, text_w: f32) -> VolumeLayout {
    let room = |pad: f32, gap: f32| target - 2.0 * pad - 2.0 * gap - icon_w - text_w;
    if room(16.0, 12.0) >= 60.0 {
        return VolumeLayout { pad: 16.0, gap: 12.0, track: room(16.0, 12.0) };
    }
    if room(12.0, 8.0) >= 24.0 {
        return VolumeLayout { pad: 12.0, gap: 8.0, track: room(12.0, 8.0) };
    }
    let gap = 6.0;
    let pad = ((target - icon_w - text_w - gap) / 2.0).max(0.0);
    VolumeLayout { pad, gap, track: 0.0 }
}

fn pill(f: &mut Flow, st: &State, ctx: Ctx) {
    pill_body(f, st, st.pill(), ctx);
}
fn pill_body(f: &mut Flow, st: &State, which: Pill, ctx: Ctx) {
    let c = f.c;
    match which {
        Pill::Idle => {
            f.gap(18.0);
            f.add(8.0, |ui, r| ui.p.circle(r.cx(), r.cy(), 3.5, c.accent));
            f.gap(9.0);
            let label = greeting(st);
            let width = (f.sh.measure(&label, 13.5, 600, None).0.ceil() + 1.0).min(240.0);
            f.add(width, |ui, r| ui.text(&label, r, 13.5, 600, c.text));
            f.gap(20.0);
        }
        Pill::Agents => {
            let list = st.busy_agents();
            let Some(a) = list.first() else { return };
            let waits = a.phase.waits();
            f.gap(11.0);
            f.add(26.0, |ui, r| match st.t3() {
                Some(a) => ui.picture(&IconRef::App(a.id.clone()), r.center(26.0, 26.0)),
                None => ui.p.icon(g::CODE, r, 16.0, c.dim),
            });
            f.gap(10.0);
            let n = list.len() as u64;
            let title = match n {
                1 => a.title.clone(),
                _ if waits => plural(n, "agent waits for you", "agents wait for you"),
                _ => plural(n, "agent at work", "agents at work"),
            };
            let w = f.sh.measure(&title, 13.0, 600, None).0.ceil() + 2.0;
            f.add(w.clamp(60.0, 230.0), |ui, r| {
                if n > 1 {
                    return ui.text(&title, r, 13.0, 600, if waits { c.warn } else { c.text });
                }
                ui.text(&title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(doing(a.phase), rect(r.x, 23.0, r.w, 16.0), 11.5, 400, if waits { c.warn } else { c.dim });
            });
            f.gap(18.0);
        }
        Pill::Media => {
            let Some(t) = &st.track else { return };
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                match &st.cover {
                    Some(k) => ui.p.image(&k.1, r, 9.0, 1.0),
                    None => ui.picture(&IconRef::App(t.app.clone()), r),
                }
            });
            f.gap(10.0);
            // Reserve room for all five controls even when tracks or playback sources change.
            let shown = (ctx.w * 0.10).round().clamp(130.0, 190.0);
            let here = st.pill_screen == Some(ctx.monitor);
            let hovered = here && st.pill_hover;
            let alpha = if here { st.pill_btn_alpha.clamp(0.0, 1.0) } else { 0.0 };
            let content_x = 8.0 + 30.0 + 10.0;
            let cover_right = 8.0 + 30.0;
            let avail = shown + 14.0 + 26.0 + 16.0;
            let pill_right = content_x + avail;
            let clip_r = rect(cover_right + 2.0, 2.0, pill_right - cover_right - 6.0, f.h - 4.0);
            let travel = f.h;
            let text_off = -alpha * travel;
            f.add(shown, |ui, r| {
                if alpha < 0.99 {
                    let full = ui.p.measure(&t.title, 13.0, 600);
                    let second = st.lyric().unwrap_or(&t.artist);
                    let (title, artist) = if second.is_empty() { (r.offset(0.0, text_off), None) } else { (rect(r.x, 6.0 + text_off, r.w, 18.0), Some(rect(r.x, 23.0 + text_off, r.w, 16.0))) };
                    let style = Ui::style(13.0, 600, c.text, Align::Left);
                    if full > r.w && st.cfg.look.marquee && st.look.animations && alpha < 0.05 {
                        ui.out.marquee = Some((title, t.title.clone(), style));
                    } else {
                        ui.p.clip(clip_r);
                        ui.p.text(&t.title, title, style);
                        ui.p.unclip();
                    }
                    if let Some(a) = artist {
                        ui.p.clip(clip_r);
                        let sub = if st.lyric().is_some() { c.accent } else { c.dim };
                        ui.text(second, a, 11.5, 400, sub);
                        ui.p.unclip();
                    }
                }
            });
            f.gap(14.0);
            f.add(26.0, |ui, r| {
                let wave_a = (1.0 - alpha * 1.6).clamp(0.0, 1.0);
                if wave_a > 0.01 {
                    ui.out.wave = Some((r.center(26.0, 20.0), music_color(st).alpha(wave_a)));
                }
                if alpha > 0.01 || hovered {
                    use smooth_platform::media::{Cmd, Repeat};
                    let tint = music_color(st);
                    let (gl, l) = if t.playing { (g::PAUSE, tr("Pause")) } else { (g::PLAY, tr("Play")) };
                    let mut items: Vec<(char, &str, Cmd, Color, bool)> = Vec::with_capacity(5);
                    if t.can_shuffle {
                        items.push((g::SHUFFLE, tr("Shuffle"), Cmd::Shuffle, if t.shuffle { tint } else { c.dim }, false));
                    }
                    items.push((g::PREV, tr("Previous"), Cmd::Prev, c.text, false));
                    items.push((gl, l, Cmd::Toggle, c.text, true));
                    items.push((g::NEXT, tr("Next"), Cmd::Next, c.text, false));
                    if t.can_repeat {
                        let rg = if t.repeat == Repeat::One { g::REPEAT_ONE } else { g::REPEAT };
                        let rl = if t.repeat == Repeat::One { tr("Repeat one") } else { tr("Repeat") };
                        let rc = if t.repeat != Repeat::Off { tint } else { c.dim };
                        items.push((rg, rl, Cmd::Repeat, rc, false));
                    }
                    // Edge-to-edge buttons slide up from below inside the pill clip so shifting
                    // between them glides the hover highlight without flickering.
                    let btn_w = 34.0;
                    let btn_h = 32.0;
                    let ctrl_w = btn_w * items.len() as f32;
                    let x0 = (cover_right + (pill_right - cover_right - ctrl_w) / 2.0).round();
                    let y_rest = (r.h - btn_h) / 2.0;
                    let btn_off = (1.0 - alpha) * travel;
                    let ink = if c.dark { smooth_core::color::rgb(0x111114) } else { smooth_core::color::Color::WHITE };
                    ui.p.clip(clip_r);
                    for (idx, (glyph, label, cmd, col, is_play)) in items.into_iter().enumerate() {
                        let bx = x0 + idx as f32 * btn_w;
                        let br = rect(bx, y_rest + btn_off, btn_w, btn_h);
                        if is_play {
                            ui.p.circle(br.cx(), br.cy(), 15.0, col);
                            ui.p.icon(glyph, br, 13.5, ink);
                        } else {
                            let size = if matches!(cmd, Cmd::Shuffle | Cmd::Repeat) { 13.5 } else { 14.0 };
                            ui.p.icon(glyph, br, size, col);
                        }
                        if hovered {
                            ui.spot(rect(bx, y_rest, btn_w, btn_h), label, btn_h / 2.0, Act::Media(cmd));
                        }
                    }
                    ui.p.unclip();
                }
            });
            f.gap(16.0);
        }
        Pill::Timer => {
            let Some(t) = &st.timer else { return };
            let left = t.left().as_secs_f32();
            f.gap(10.0);
            f.add(28.0, |ui, r| {
                ui.p.ring(r.cx(), r.cy(), 12.0, 3.0, left / t.total.max(1) as f32, c.accent, c.track);
                ui.p.icon(if t.focus { g::FOCUS } else { g::TIMER }, r, 11.0, c.dim);
            });
            f.gap(10.0);
            f.sized(&countdown(left.ceil() as i64), &countdown(t.total), 15.0, 600, c.text);
            f.gap(8.0);
            f.text(
                if t.paused.is_some() {
                    tr("Paused")
                } else if t.focus {
                    tr("Focus")
                } else {
                    tr("Timer")
                },
                12.5,
                400,
                c.dim,
            );
            f.gap(10.0);
            f.add(30.0, |ui, r| {
                let r = r.center(30.0, 30.0);
                let (gl, l) = if t.paused.is_some() { (g::PLAY, tr("Resume")) } else { (g::PAUSE, tr("Pause")) };
                ui.icon_button(r, gl, l, Act::TimerPause);
            });
            f.gap(8.0);
        }
        Pill::Toast => {
            let Some(Toast { note: n, .. }) = &st.toast else { return };
            f.gap(16.0);
            f.add(32.0, |ui, r| match smooth_core::color::Color::parse(&n.body) {
                _ if !n.aumid.is_empty() || n.face.is_some() => ui.sender(n, r.center(34.0, 34.0)),
                Some(picked) => ui.p.fill(r.center(30.0, 30.0), 9.0, picked),
                None if n.app == smooth_core::APP => super::welcome::mark(ui, r.center(26.0, 26.0)),
                None => ui.p.icon(g::BELL, r, 20.0, c.dim),
            });
            f.gap(13.0);
            let body = n.body.replace('\n', " · ");
            let w = f.sh.measure(&n.title, 13.5, 600, None).0.max(f.sh.measure(&body, 12.5, 400, None).0).clamp(150.0, 330.0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(if n.title.is_empty() { &n.app } else { &n.title }, rect(r.x, 11.0, r.w, 20.0), 13.5, 600, c.text);
                ui.text(if body.is_empty() { &n.app } else { &body }, rect(r.x, 31.0, r.w, 18.0), 12.5, 400, c.dim);
            });
            f.gap(8.0);
            f.add(30.0, |ui, r| {
                ui.icon_button(r.center(28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
            });
            f.gap(12.0);
        }
        Pill::Shot => {
            let Some((shot, item, place)) = st.shot.and_then(|s| Some((s, st.stash.get(s.id)?, shot_place(st)?))) else { return };
            f.gap(SHOT_GAP);
            f.add(place.w, |ui, r| {
                let r = r.center(place.w, place.h);
                match item.face().and_then(|p| st.icon(&format!("{}{p}", crate::icons::BIG))) {
                    Some(b) if !shot.away => {
                        ui.p.image(&b, r, SHOT_ROUND, 1.0);
                        ui.p.stroke(r, SHOT_ROUND, 1.0, c.line);
                    }
                    // Its place, until it is there.
                    _ => ui.p.fill(r, SHOT_ROUND, c.track),
                }
            });
            f.gap(11.0);
            let (title, sub) = (tr("Screenshot"), tr("Drag it anywhere"));
            let w = f.sh.measure(title, 13.0, 600, None).0.max(f.sh.measure(sub, 11.5, 400, None).0).ceil() + 2.0;
            f.add(w, |ui, r| {
                ui.text(title, rect(r.x, 6.0, r.w, 18.0), 13.0, 600, c.text);
                ui.text(sub, rect(r.x, 23.0, r.w, 16.0), 11.5, 400, c.dim);
            });
            f.gap(20.0);
        }
        Pill::Code => {
            let Some(k) = &st.code else { return };
            f.gap(18.0);
            f.icon(g::KEY, 14.0, c.dim);
            f.gap(9.0);
            f.text(&spaced(&k.digits), 16.0, 600, c.text);
            f.gap(10.0);
            f.icon(if k.copied { g::CHECK } else { g::COPY }, 14.0, if k.copied { c.good } else { c.dim });
            f.gap(18.0);
        }
        Pill::Volume => {
            let mut base = Flow { ui: None, sh: f.sh, c: f.c, x: 0.0, h: PILL_H };
            let previous = st.pill_base();
            // With greetings off there is no idle pill to match.
            if previous != Pill::Idle || st.cfg.bar.greeting || st.editing_bar.is_some() {
                pill_body(&mut base, st, previous, ctx);
            }
            let target = if base.x > 0.0 { base.x.ceil() } else { 242.0 };
            let v = if st.sound.muted { 0.0 } else { st.sound.volume };
            let label = percent(v);
            let text_w = f.sh.measure(&label, 13.0, 600, None).0.max(f.sh.measure(&percent(1.0), 13.0, 600, None).0).ceil() + 1.0;
            let layout = volume_layout(target, 18.0, text_w);
            f.gap(layout.pad);
            f.icon(volume_glyph(st), 16.0, c.text);
            f.gap(layout.gap);
            if layout.track > 0.0 {
                f.add(layout.track, |ui, r| {
                    let b = rect(r.x, r.cy() - 3.0, r.w, 6.0);
                    ui.p.fill(b, 3.0, c.track);
                    ui.p.fill(rect(b.x, b.y, (b.w * v).max(if v > 0.0 { 6.0 } else { 0.0 }), b.h), 3.0, c.accent);
                });
                f.gap(layout.gap);
            }
            f.add(text_w, |ui, r| ui.text(&label, r, 13.0, 600, c.text));
            f.gap(layout.pad);
        }
        Pill::Next(start, title) => {
            let min = (start - st.now + 59) / 60;
            f.gap(16.0);
            f.icon(g::CALENDAR, 15.0, c.accent);
            f.gap(10.0);
            let w = f.sh.measure(&title, 13.0, 600, None).0.min(210.0).ceil() + 1.0;
            f.add(w, |ui, r| ui.text(&title, r, 13.0, 600, c.text));
            f.gap(8.0);
            f.text(&if min > 0 { tr("in {}").replace("{}", &format!("{min} {}", tr("min"))) } else { tr("now").to_string() }, 12.5, 400, c.dim);
            f.gap(18.0);
        }
    }
}

/// `482913` → `482 913`.
pub fn spaced(d: &str) -> String {
    let n = d.chars().count();
    if n < 5 || d.contains(['-', ' ']) {
        return d.into();
    }
    d.chars().take(n / 2).chain([' ']).chain(d.chars().skip(n / 2)).collect()
}

/// A one-time code from a notification.
pub fn code(ui: &mut Ui) {
    let Some(k) = &ui.st.code else { return };
    let c = ui.c;
    let mut a = ui.p.area().inset(22.0, 20.0);
    let mut head = a.cut_top(22.0);
    ui.icon_button(head.cut_right(24.0), g::CLOSE, tr("Close"), Act::Close);
    ui.p.icon(g::KEY, head.cut_left(18.0), 14.0, c.dim);
    head.cut_left(8.0);
    ui.text(&tr("Code from {}").replace("{}", &k.from), head, 13.0, 400, c.dim);
    a.cut_top(16.0);
    let row = a.cut_top(60.0);
    let n = k.digits.chars().count();
    let half = if n >= 5 { n / 2 } else { n };
    let (w, gap, mid) = (((row.w - 16.0) / n as f32 - 6.0).min(48.0), 6.0, 14.0);
    let total = n as f32 * w + (n as f32 - 1.0) * gap + if half < n { mid - gap } else { 0.0 };
    let mut x = row.cx() - total / 2.0;
    for (i, ch) in k.digits.chars().enumerate() {
        let r = rect(x, row.y, w, row.h);
        ui.p.fill(r, 13.0, if k.copied { c.good.alpha(0.22) } else { c.card });
        ui.center(&ch.to_string(), r, 28.0, 600, if k.copied { c.good } else { c.text });
        x += w + if i + 1 == half { mid } else { gap };
    }
    let b = a.cut_bottom(38.0);
    let (gl, l) = if k.copied { (g::CHECK, tr("Copied")) } else { (g::COPY, tr("Copy")) };
    ui.button(b, Some(gl), l, if k.copied { Kind::Normal } else { Kind::Primary }, Act::CopyCode);
}

#[cfg(test)]
mod tests {
    #[test]
    fn show_desktop_is_a_button_without_a_panel() {
        use super::*;
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let st = State::new(Default::default(), look);
        assert!(matches!(whole(&st, Island::ShowDesktop), Some((_, Act::ShowDesktop))));
    }

    #[test]
    fn codes_are_split_in_half() {
        assert_eq!(super::spaced("482913"), "482 913");
        assert_eq!(super::spaced("1234"), "1234");
        assert_eq!(super::spaced("AB-12-CD"), "AB-12-CD");
    }

    #[test]
    fn volume_layout_matches_target_width_across_wide_narrow_and_compact_pills() {
        let (icon_w, text_w) = (18.0, 36.0);
        let total = |l: &super::VolumeLayout| 2.0 * l.pad + icon_w + text_w + if l.track > 0.0 { 2.0 * l.gap + l.track } else { l.gap };

        let wide = super::volume_layout(280.0, icon_w, text_w);
        assert_eq!(wide.pad, 16.0);
        assert_eq!(wide.gap, 12.0);
        assert_eq!(total(&wide), 280.0);

        let narrow = super::volume_layout(145.0, icon_w, text_w);
        assert_eq!(narrow.pad, 12.0);
        assert_eq!(narrow.gap, 8.0);
        assert!(narrow.track >= 24.0);
        assert_eq!(total(&narrow), 145.0);

        let compact = super::volume_layout(105.0, icon_w, text_w);
        assert_eq!(compact.track, 0.0);
        assert_eq!(total(&compact), 105.0);
    }
}
