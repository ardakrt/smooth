//! Settings. Each page is a list of rows; every change applies at once.
use super::bar::{limit, utc};
use super::welcome::mark;
use crate::state::*;
use crate::ui::*;
use smooth_core::config::*;
use smooth_core::date::minutes;
use smooth_core::i18n::{plural, tr};
use smooth_core::release::Version;
use smooth_core::usage::seats;
use smooth_core::{rect, Rect};
use std::rc::Rc;

pub const W: f32 = 880.0;
pub const H: f32 = 620.0;
const NAV: f32 = 216.0;
const ROW_PAD: f32 = 16.0;
const ROW_RADIUS: f32 = 14.0;

fn page(p: Page) -> (char, &'static str) {
    match p {
        Page::General => (g::SETTINGS, tr("General")),
        Page::Look => (g::BRUSH, tr("Appearance")),
        Page::Bar => (g::APPS, tr("Bar")),
        Page::Islands => (g::WINDOW, tr("Islands")),
        Page::Home => (g::HOME, tr("Home panel")),
        Page::Search => (g::SEARCH, tr("Start and search")),
        Page::Alerts => (g::BELL, tr("Notifications")),
        Page::Keys => (g::KEYBOARD, tr("Shortcuts")),
        Page::Ai => (g::BOLT, tr("AI limits")),
        Page::Feeds => (g::GLOBE, tr("Weather and accounts")),
        Page::Privacy => (g::SHIELD, tr("Privacy")),
        Page::About => (g::INFO, tr("About")),
    }
}

pub fn draw(ui: &mut Ui, p: Page) {
    let c = ui.c;
    let mut a = ui.p.area();
    let mut nav = a.cut_left(NAV).inset(12.0, 14.0);
    let mut top = nav.cut_top(46.0);
    top.cut_left(8.0);
    mark(ui, top.cut_left(22.0).center(20.0, 20.0));
    top.cut_left(10.0);
    ui.text(smooth_core::APP, top, 15.0, 600, c.text);
    nav.cut_top(6.0);
    let step = (nav.h / Page::ALL.len() as f32).min(40.0);
    for x in Page::ALL {
        let r = nav.cut_top(step).inset(0.0, 1.5);
        let on = x == p;
        let (gl, name) = page(x);
        if on {
            ui.out.ring = Some((r, 12.0));
        }
        ui.spot(r, name, 12.0, Act::Open(What::Settings(x))).role = Role::Radio(on);
        let mut q = r.inset(11.0, 0.0);
        ui.p.icon(gl, q.cut_left(18.0), 15.0, if on { c.accent } else { c.dim });
        q.cut_left(11.0);
        ui.text(name, q, 13.0, if on { 600 } else { 400 }, c.text);
        if x == Page::About && ui.st.update.newer().is_some() {
            ui.p.circle(r.right() - 14.0, r.cy(), 3.5, c.accent);
        }
    }
    ui.p.fill(rect(a.x, a.y + 16.0, 1.0, a.h - 32.0), 0.0, c.line);
    let mut a = a.inset(26.0, 16.0);
    let mut head = a.cut_top(42.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::CLOSE, tr("Close"), Act::Close);
    if p == Page::Islands && ui.st.cfg.bar.visible().next().is_some() {
        head.cut_right(12.0);
        let label = tr("Drag mode");
        let w = (ui.p.measure(label, 13.0, 600) + 52.0).min(head.w * 0.60);
        let edit = ui.button(head.cut_right(w).inset(0.0, 4.0), Some(g::EDIT), label, Kind::Primary, Act::EditBar(true));
        edit.tip = Some(tr("Drag on the bar, then select Done to lock positions").into());
    }
    ui.text(page(p).1, head, 20.0, 600, c.text);
    a.cut_top(8.0);
    // Measure the page by laying it out without painting.
    let h = {
        let mut l = List { ui, a: rect(0.0, 0.0, a.w, 1e5), dry: true };
        rows(&mut l, p);
        1e5 - l.a.h
    };
    ui.out.body = Some((a, h + 12.0));
}

pub fn body(ui: &mut Ui, p: Page) {
    let a = ui.p.area();
    rows(&mut List { ui, a, dry: false }, p);
}

struct List<'u, 'a, 'p> {
    ui: &'u mut Ui<'a, 'p>,
    a: Rect,
    dry: bool,
}

type Pick<'x> = (&'x str, bool, Change);

impl List<'_, '_, '_> {
    fn section(&mut self, s: &str) {
        self.a.cut_top(8.0);
        let r = self.a.cut_top(28.0);
        if !self.dry {
            self.ui.text(s, r.inset(4.0, 0.0), 12.5, 600, self.ui.c.dim);
        }
    }
    /// Inline controls use the padded content area. A switch uses the entire card.
    fn row(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        self.card(title, sub, ctl).map(|r| r.inset(ROW_PAD, 0.0))
    }
    fn card(&mut self, title: &str, sub: &str, ctl: f32) -> Option<Rect> {
        let r = self.a.cut_top(if sub.is_empty() { 50.0 } else { 62.0 }).inset(0.0, 3.0);
        if self.dry {
            return None;
        }
        let c = self.ui.c;
        self.ui.p.fill(r, ROW_RADIUS, c.card);
        let q = r.inset(ROW_PAD, 0.0);
        let w = q.w - ctl - 14.0;
        if sub.is_empty() {
            self.ui.text(title, rect(q.x, q.y, w, q.h), 13.5, 400, c.text);
        } else {
            self.ui.text(title, rect(q.x, q.y + 9.0, w, 20.0), 13.5, 400, c.text);
            self.ui.text(sub, rect(q.x, q.y + 29.0, w, 18.0), 12.0, 400, c.faint);
        }
        Some(r)
    }
    fn toggle(&mut self, title: &str, sub: &str, on: bool, f: fn(&mut Config)) {
        self.switch(title, sub, on, Act::Set(Rc::new(f)));
    }
    fn switch(&mut self, title: &str, sub: &str, on: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 44.0) {
            self.ui.toggle(r, ROW_PAD, ROW_RADIUS, on, title, act);
        }
    }
    fn pick(&mut self, title: &str, sub: &str, items: &[Pick]) {
        self.choose(title, sub, &items.iter().map(|(l, on, f)| (l.to_string(), *on, Act::Set(f.clone()))).collect::<Vec<_>>());
    }
    fn choose(&mut self, title: &str, sub: &str, items: &[(String, bool, Act)]) {
        let w = items.iter().map(|i| self.ui.p.measure(&i.0, 12.5, 600)).fold(0.0, f32::max) + 26.0;
        let w = (w * items.len() as f32).min((self.a.w - 2.0 * ROW_PAD) * 0.62);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 17.0, w, 34.0);
        let from = self.ui.out.spots.len();
        self.ui.segments(r, items);
        // Whoever cannot see the row hears which one it is.
        self.ui.out.spots[from..].iter_mut().for_each(|s| s.detail = title.into());
    }
    /// A choice among many, which opens as a menu under the pointer.
    fn select(&mut self, title: &str, sub: &str, label: &str, widest: f32, menu: Menu) {
        let w = (widest + 52.0).min((self.a.w - 2.0 * ROW_PAD) * 0.5);
        let Some(q) = self.row(title, sub, w) else { return };
        let r = rect(q.right() - w, q.cy() - 16.0, w, 32.0);
        self.ui.p.icon(g::DOWN, rect(r.right() - 30.0, r.y, 20.0, r.h), 12.0, self.ui.c.dim);
        self.ui.button(r.inset(0.0, 0.0), None, label, Kind::Normal, Act::Open(What::Menu(menu))).detail = title.into();
    }
    fn collapse(&mut self, title: &str, sub: &str, open: bool, act: Act) {
        if let Some(r) = self.card(title, sub, 28.0) {
            let q = r.inset(ROW_PAD, 0.0);
            let ch = if open { g::DOWN } else { g::RIGHT };
            self.ui.p.icon(ch, rect(q.right() - 18.0, q.cy() - 9.0, 18.0, 18.0), 13.0, self.ui.c.dim);
            self.ui.spot(r, title, ROW_RADIUS, act);
        }
    }
    fn button(&mut self, title: &str, sub: &str, label: &str, act: Act) {
        let w = self.ui.p.measure(label, 13.0, 600) + 32.0;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.button(rect(q.right() - w, q.cy() - 16.0, w, 32.0), None, label, Kind::Normal, act).detail =
                [title, sub].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect::<Vec<_>>().join(", ");
        }
    }
    fn field(&mut self, title: &str, sub: &str, f: Field, hint: &str) {
        let w = (self.a.w - 2.0 * ROW_PAD) * 0.36;
        if let Some(q) = self.row(title, sub, w) {
            self.ui.field(rect(q.right() - w, q.cy() - 17.0, w, 34.0), f, hint, None, 13.0);
            if let Some(s) = self.ui.out.spots.last_mut() {
                s.detail = title.into();
            }
        }
    }
    fn note(&mut self, s: &str) {
        let w = self.a.w - 8.0;
        let h = self.ui.p.shared().measure(s, 12.5, 400, Some(w)).1;
        let r = self.a.cut_top(h + 12.0);
        if !self.dry {
            self.ui.para(s, rect(r.x + 4.0, r.y + 4.0, w, h), 12.5, self.ui.c.dim);
        }
    }
}

macro_rules! picks {
    ($cur:expr, $a:ident . $b:ident; $($label:expr => $val:expr),+ $(,)?) => {
        &[$(($label, $cur == $val, Rc::new(|c: &mut Config| c.$a.$b = $val) as Change)),+]
    };
}

pub fn island_name(i: Island) -> &'static str {
    match i {
        Island::Status => tr("Clock and status"),
        Island::Tray => tr("Tray icons"),
        Island::Pill => tr("Pill"),
        Island::Apps => tr("Apps"),
        Island::Memory => tr("Memory"),
        Island::Cpu => tr("Processor"),
        Island::Disk => tr("Disks"),
        Island::Network => tr("Network"),
        Island::Ai => tr("AI limits"),
        Island::Github => "GitHub",
        Island::ScreenTime => tr("Screen time"),
        Island::Wallpaper => tr("Wallpaper"),
        Island::ShowDesktop => tr("Show desktop"),
        Island::Steam => tr("Download notifier"),
        Island::Custom => tr("Custom widgets"),
    }
}

fn rows(l: &mut List, p: Page) {
    let st = l.ui.st;
    let cfg = &st.cfg;
    match p {
        Page::General => {
            l.section(tr("Basics"));
            let all = smooth_core::i18n::locales();
            let label = smooth_core::i18n::find(&cfg.general.language).map_or(tr("Auto"), |l| l.name());
            let widest = all.iter().map(|l| l.name()).chain([tr("Auto")]).map(|n| l.ui.p.measure(n, 13.0, 600)).fold(0.0, f32::max);
            l.select(tr("Language"), "", label, widest, Menu::Language);
            l.field(tr("What to call you"), "", Field::Name, st.user.split(' ').next().unwrap_or(""));
            l.pick(tr("Size"), "", picks!(cfg.general.size, general.size; tr("Small") => Size::Small, tr("Normal") => Size::Normal, tr("Large") => Size::Large, tr("Larger") => Size::Larger));
            l.pick(tr("Clock"), "", picks!(cfg.general.clock, general.clock; tr("Automatic") => Clock::Auto, tr("24 h") => Clock::H24, tr("12 h") => Clock::H12));
            l.toggle(tr("Week starts on Monday"), "", cfg.general.week_starts_monday, |c| c.general.week_starts_monday ^= true);
            l.section("Windows");
            l.switch(tr("Start with Windows"), "", st.autostart, Act::Autostart(!st.autostart));
            l.toggle(tr("Replace the taskbar"), tr("The Windows taskbar hides while this runs"), cfg.general.replace_taskbar, |c| c.general.replace_taskbar ^= true);
            l.toggle(tr("Step aside for games"), tr("Hides the bar in full-screen games. Win and Alt+Tab follow your shortcut settings"), cfg.games.step_aside, |c| c.games.step_aside ^= true);
            l.toggle(tr("Switch Glass to Blur in fullscreen"), tr("Uses lighter Blur and prunes memory when a game or fullscreen app is active"), cfg.games.blur_in_fullscreen, |c| {
                c.games.blur_in_fullscreen ^= true
            });
        }
        Page::Look => {
            l.section(tr("Glass"));
            l.pick(tr("Theme"), "", picks!(cfg.look.theme, look.theme; tr("Dark") => Theme::Dark, tr("Light") => Theme::Light, tr("Like Windows") => Theme::Auto));
            l.pick(
                tr("Background"),
                tr("Live blurs what is behind; wallpaper costs less"),
                picks!(cfg.look.glass, look.glass; tr("Live") => Glass::Live, tr("Wallpaper") => Glass::Wallpaper, tr("Solid") => Glass::Solid),
            );
            let mat_items = [
                (tr("Blur").to_string(), cfg.look.material == Material::Blur, Act::Set(Rc::new(|c: &mut Config| c.look.material = Material::Blur))),
                ("Liquid Glass".to_string(), cfg.look.material == Material::Glass, if cfg.look.material == Material::Glass { Act::None } else { Act::Open(What::Menu(Menu::GlassWarning)) }),
            ];
            l.choose(
                tr("Material"),
                if cfg.look.material == Material::Glass { tr("Liquid Glass with bevel refraction, dispersion and directional light") } else { tr("Classic frosted blur surface") },
                &mat_items,
            );
            if let Some(q) = l.row(tr("Tint"), tr("How strongly the glass is coloured"), 230.0) {
                let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                l.ui.slider(r, (cfg.look.tint - 0.3) / 0.65, None, tr("Tint"), Slide::Tint);
            }
            if cfg.look.material == Material::Glass {
                let amount = smooth_core::i18n::percent(cfg.look.glass_intensity.round() as u32);
                if let Some(q) = l.row(tr("Glass intensity"), tr("Optical effect without changing the tint"), 254.0) {
                    let r = rect(q.right() - 246.0, q.cy() - 15.0, 190.0, 30.0);
                    l.ui.slider(r, cfg.look.glass_intensity / 100.0, None, tr("Glass intensity"), Slide::GlassIntensity);
                    l.ui.center(&amount, rect(r.right() + 6.0, r.y, 50.0, 30.0), 13.0, 600, l.ui.c.text);
                }
                let open = st.glass_open;
                l.collapse(tr("Liquid Glass options"), tr("Refraction, depth, dispersion, frost, light and splay"), open, Act::ToggleGlassOptions);
                if open {
                    for (title, sub, value, slide) in [
                        (tr("Refraction"), tr("Curved-bevel lens bending"), cfg.look.glass_refraction / 100.0, Slide::GlassRefraction),
                        (tr("Depth"), tr("Thickness of the refractive edge"), (cfg.look.glass_depth - 4.0) / 56.0, Slide::GlassDepth),
                        (tr("Dispersion"), tr("RGB chromatic split along the rim"), cfg.look.glass_dispersion / 100.0, Slide::GlassDispersion),
                        (tr("Frost"), tr("Diffusion blur inside the glass"), cfg.look.glass_frost / 24.0, Slide::GlassFrost),
                        (tr("Light angle"), tr("Direction of the specular highlight"), (cfg.look.glass_light_angle + 180.0) / 360.0, Slide::GlassLightAngle),
                        (tr("Light intensity"), tr("Brightness of the rim highlight"), cfg.look.glass_light_intensity / 100.0, Slide::GlassLightIntensity),
                        (tr("Splay"), tr("Inner bevel sheen spread"), cfg.look.glass_splay / 100.0, Slide::GlassSplay),
                        (tr("Border"), tr("Hairline rim opacity (0 removes it)"), cfg.look.glass_border / 100.0, Slide::GlassBorder),
                    ] {
                        if let Some(q) = l.row(title, sub, 230.0) {
                            let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                            l.ui.slider(r, value, None, title, slide);
                        }
                    }
                }
            } else if cfg.look.glass != Glass::Solid {
                if let Some(q) = l.row(tr("Blur"), tr("Backdrop diffusion radius (0 disables blur)"), 230.0) {
                    let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                    l.ui.slider(r, cfg.look.blur as f32 / 24.0, None, tr("Blur"), Slide::Blur);
                }
            }
            let background_hint = if !cfg.general.replace_taskbar || cfg.bar.hide != Hide::Never || !cfg.bar.reserve_space {
                tr("Requires a fixed bar with space reserved")
            } else {
                tr("Fill the gaps with the theme colour when a window meets the bar")
            };
            l.toggle(tr("Taskbar background"), background_hint, cfg.bar.taskbar_background, |c| c.bar.taskbar_background ^= true);
            if cfg.bar.taskbar_background {
                let title = tr("Background opacity");
                if let Some(q) = l.row(title, "", 254.0) {
                    let r = rect(q.right() - 246.0, q.cy() - 15.0, 190.0, 30.0);
                    l.ui.slider(r, cfg.bar.taskbar_opacity as f32 / 100.0, None, title, Slide::TaskbarOpacity);
                    let amount = smooth_core::i18n::percent(cfg.bar.taskbar_opacity);
                    l.ui.center(&amount, rect(r.right() + 6.0, r.y, 50.0, 30.0), 13.0, 600, l.ui.c.text);
                }
            }
            l.toggle(tr("Shadow"), tr("Soft dark glow behind the bar and panels"), cfg.look.shadow, |c| c.look.shadow ^= true);
            if cfg.look.shadow {
                if let Some(q) = l.row(tr("Shadow radius"), tr("How far the shadow spreads and blurs"), 230.0) {
                    let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                    l.ui.slider(r, cfg.look.shadow_radius / 64.0, None, tr("Shadow radius"), Slide::ShadowRadius);
                }
                if let Some(q) = l.row(tr("Shadow opacity"), tr("How dark the shadow is"), 230.0) {
                    let r = rect(q.right() - 220.0, q.cy() - 15.0, 220.0, 30.0);
                    l.ui.slider(r, cfg.look.shadow_opacity, None, tr("Shadow opacity"), Slide::ShadowOpacity);
                }
            }
            accent(l);
            if cfg.look.logo.is_empty() {
                l.button("Logo", tr("Replace the Smooth logo with your own image"), tr("Choose…"), Act::ChooseLogo);
            } else {
                l.button("Logo", &smooth_platform::util::file_stem(&cfg.look.logo), tr("Original logo"), Act::Set(Rc::new(|c| c.look.logo.clear())));
            }
            l.field(tr("Typeface"), tr("Name of an installed font; empty for the system one"), Field::Font, "Segoe UI");
            l.section(tr("Motion"));
            l.pick(tr("Character"), "", picks!(cfg.look.style, look.style; tr("Springy") => MotionStyle::Springy, tr("Calm") => MotionStyle::Calm));
            l.pick(tr("Speed"), "", picks!(cfg.look.speed, look.speed; tr("Relaxed") => MotionSpeed::Relaxed, tr("Normal") => MotionSpeed::Normal, tr("Snappy") => MotionSpeed::Snappy));
            l.pick(
                tr("Press style"),
                tr("How app icons respond when pressed"),
                picks!(cfg.look.press, look.press; tr("Bubbly") => PressStyle::Bubbly, "macOS" => PressStyle::Macos, "Windows" => PressStyle::Windows),
            );
            l.toggle(tr("Scroll long titles"), "", cfg.look.marquee, |c| c.look.marquee ^= true);
            l.toggle(tr("Colour from the album cover"), "", cfg.look.album_colour, |c| c.look.album_colour ^= true);
            if !st.look.animations {
                l.note(tr("Animation effects are switched off in Windows, so everything appears at once here too."));
            }
        }
        Page::Islands => islands(l),
        Page::Bar => {
            l.section(tr("Position"));
            l.pick(tr("Place on the screen"), "", picks!(cfg.bar.edge, bar.edge; tr("Bottom") => Edge::Bottom, tr("Top") => Edge::Top));
            l.toggle(tr("On every screen"), "", cfg.bar.all_screens, |c| c.bar.all_screens ^= true);
            if cfg.bar.all_screens {
                l.pick(
                    tr("Open apps"),
                    tr("On the bar of each screen"),
                    picks!(cfg.bar.apps_on, bar.apps_on; tr("All") => AppsOn::Everywhere, tr("All on main") => AppsOn::MainAndOwn, tr("Only its own") => AppsOn::Own),
                );
            }
            l.toggle(tr("Floating panels"), tr("Open panels without moving the icons on the bar"), cfg.bar.floating_panels, |c| c.bar.floating_panels ^= true);
            let auto = cfg.bar.hide != Hide::Never;
            let hint = if auto { tr("Touch the edge of the screen to bring it back") } else { tr("The bar stays visible outside full screen") };
            l.toggle(tr("Automatically hide the taskbar"), hint, auto, |c| c.bar.toggle_auto_hide());
            if auto {
                l.pick(tr("When to hide"), "", picks!(cfg.bar.hide, bar.hide; tr("When in the way") => Hide::Covered, tr("Always") => Hide::Always));
            }
            match cfg.bar.hide {
                Hide::Never => l.toggle(tr("Keep space for the bar"), tr("Maximised windows end above it"), cfg.bar.reserve_space, |c| c.bar.reserve_space ^= true),
                _ if !cfg.bar.enabled(Island::Pill) => {}
                Hide::Covered => l.note(tr("The bar leaves while a window reaches it. The pill still comes out for notifications, codes and the volume.")),
                Hide::Always => l.note(tr("The pill still comes out for notifications, codes and the volume.")),
            }
            l.toggle(tr("Mouse battery"), tr("A wireless mouse's charge beside the laptop's, asked of its dongle every few minutes"), cfg.bar.mouse_battery, |c| c.bar.mouse_battery ^= true);
            let downloads = cfg.bar.enabled(Island::Steam);
            l.switch(tr("Download notifier"), tr("Show active Steam and browser downloads"), downloads, Act::Set(Rc::new(move |c| c.bar.show(Island::Steam, !downloads))));
            l.button(tr("Islands"), tr("Visibility, order and greeting"), tr("Arrange islands"), Act::Open(What::Settings(Page::Islands)));
            l.button(tr("Tray icons"), "", tr("Choose"), Act::Open(What::Quick(Quick::Tray)));
            if cfg.bar.enabled(Island::Disk) {
                l.pick(tr("On the disk island"), "", picks!(cfg.bar.disk, bar.disk; tr("Free space") => DiskShows::Free, tr("Activity") => DiskShows::Activity));
            }
            l.section(tr("Apps"));
            let hint = if st.badges.disabled { tr("Turned off in Windows") } else { tr("Follows Windows and app settings") };
            l.button(tr("Notification badges"), hint, tr("Windows settings"), Act::Url("ms-settings:taskbar".into()));
            l.toggle(tr("Middle-click to close an app"), tr("Closes all its windows instead of opening a new one"), cfg.bar.middle_click_closes, |c| c.bar.middle_click_closes ^= true);
            if let Some(q) = l.row(tr("App icon size"), "", 250.0) {
                let size = cfg.bar.icon_size;
                let slider = rect(q.right() - 198.0, q.cy() - 14.0, 132.0, 28.0);
                let range = Bar::ICON_SIZE_MAX - Bar::ICON_SIZE_MIN;
                l.ui.slider(slider, (size - Bar::ICON_SIZE_MIN) / range, None, tr("App icon size"), Slide::IconSize);
                let color = l.ui.c.text;
                l.ui.right(&format!("{} px", size as u32), rect(q.right() - 58.0, q.y, 58.0, q.h), 12.5, 400, color);
            }
            l.toggle(tr("Magnify icons"), "", cfg.bar.magnify, |c| c.bar.magnify ^= true);
            l.toggle(tr("Show names while pointing"), "", cfg.bar.labels, |c| c.bar.labels ^= true);
            for id in &cfg.bar.hidden_apps {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Hidden from the bar"), tr("Show again"), Act::Set(Rc::new(move |c| c.bar.hidden_apps.retain(|x| *x != k))));
            }
        }
        Page::Home => {
            l.section(tr("What the pill opens"));
            l.toggle(tr("Music"), "", cfg.home.media, |c| c.home.media ^= true);
            l.toggle(tr("Prefer Spotify"), tr("Follow Spotify when multiple media players are open"), cfg.home.prefer_spotify, |c| c.home.prefer_spotify ^= true);
            l.toggle(tr("Lyrics"), tr("Synced words from LRCLIB; sends the song title and artist"), cfg.home.lyrics, |c| c.home.lyrics ^= true);
            l.toggle(tr("Timer and focus"), "", cfg.home.timer, |c| c.home.timer ^= true);
            l.toggle(tr("Stash"), tr("Remembers what you copied"), cfg.home.stash, |c| c.home.stash ^= true);
            l.toggle(tr("To do"), "", cfg.home.todo, |c| c.home.todo ^= true);
            l.toggle(tr("Notifications"), "", cfg.home.notifications, |c| c.home.notifications ^= true);
            l.toggle(tr("Calendar"), "", cfg.home.calendar, |c| c.home.calendar ^= true);
            l.section(tr("Focus"));
            l.pick(tr("Length"), "", picks!(cfg.home.focus_minutes, home.focus_minutes; "15" => 15, "25" => 25, "45" => 45, "60" => 60, "90" => 90));
        }
        Page::Search => {
            l.section(tr("Search"));
            l.pick(
                tr("Search the web with"),
                "",
                picks!(cfg.search.engine, search.engine; "Google" => Engine::Google, "DuckDuckGo" => Engine::DuckDuckGo, "Bing" => Engine::Bing, "Brave" => Engine::Brave),
            );
            l.toggle(tr("Find files"), tr("Uses the index Windows already keeps"), cfg.search.files, |c| c.search.files ^= true);
            l.section(tr("Start"));
            start_in_apps(l);
            l.toggle(tr("Show recent files"), "", cfg.search.recent, |c| c.search.recent ^= true);
            l.toggle(tr("Show all apps"), tr("Without them only the pinned ones; search still finds everything"), cfg.search.all_apps, |c| c.search.all_apps ^= true);
            l.section(tr("Good to know"));
            l.note(tr("Type a sum to calculate it, “timer 10” to start a timer, “yt”, “gh”, “wiki” or “maps” and a few words to search there."));
        }
        Page::Alerts => {
            l.section(tr("Notifications"));
            l.toggle(tr("Do not disturb"), tr("New ones wait quietly in the home panel"), cfg.alerts.do_not_disturb, |c| c.alerts.do_not_disturb ^= true);
            l.toggle(tr("Show in the pill"), "", cfg.alerts.in_pill, |c| c.alerts.in_pill ^= true);
            l.pick(tr("For how long"), "", picks!(cfg.alerts.seconds, alerts.seconds; tr("4 s") => 4, tr("6 s") => 6, tr("10 s") => 10, tr("20 s") => 20));
            l.toggle(tr("Offer login codes"), tr("A code from a message is one click from the clipboard"), cfg.alerts.codes, |c| c.alerts.codes ^= true);
            l.toggle(tr("Screenshots"), tr("They wait in the pill for a moment, to be dragged where you need them"), cfg.alerts.shots, |c| c.alerts.shots ^= true);
            l.section("T3 Code");
            l.pick(
                tr("Agents"),
                if st.found.t3.is_some() { tr("The pill tells, a click opens the thread") } else { tr("T3 Code is not on this computer") },
                picks!(cfg.alerts.agents, alerts.agents; tr("Off") => Agents::Off, tr("When needed") => Agents::Needed, tr("Also when done") => Agents::All),
            );
            l.section(tr("From other programs"));
            for id in &cfg.alerts.muted {
                let k = id.clone();
                l.button(&st.app_name(id), tr("Muted"), tr("Unmute"), Act::Set(Rc::new(move |c| c.alerts.muted.retain(|x| *x != k))));
            }
            if st.notes_denied {
                l.button(tr("Windows is not sharing notifications"), tr("Allow access in Windows settings"), tr("Open settings"), Act::Url("ms-settings:privacy-notifications".into()));
            }
            l.button(tr("Windows shows its own banners too"), tr("You can switch them off there"), tr("Open settings"), Act::Url("ms-settings:notifications".into()));
        }
        Page::Keys => {
            l.section(tr("Taken over from Windows"));
            l.toggle(tr("Windows key"), tr("Start, Win+1–9, Win+A, Win+N, Win+B, Win+S"), cfg.general.win_key, |c| c.general.win_key ^= true);
            l.toggle("Alt+Tab", tr("Live window switcher; type to filter, Del closes"), cfg.general.alt_tab, |c| c.general.alt_tab ^= true);
            l.toggle(tr("Volume keys"), tr("The pill shows the volume instead of the Windows bubble"), cfg.general.media_keys, |c| c.general.media_keys ^= true);
            l.toggle(
                "Win+V",
                if cfg.feeds.clipboard { tr("What you copied, with pictures and a search") } else { tr("Needs “Remember what I copy”, under Privacy") },
                cfg.general.clips_key,
                |c| c.general.clips_key ^= true,
            );
            l.section(tr("All shortcuts"));
            for (k, t) in [
                ("Win", tr("Start and search")),
                ("Win + 1…9", tr("Open or switch to an app on the bar")),
                ("Win + Shift + 1…9", tr("New window of that app")),
                ("Win + A", tr("Quick settings")),
                ("Win + N", tr("Notifications")),
                ("Win + B", tr("Apps in the background")),
                ("Win + V", tr("What you copied")),
                ("Win + Ctrl + V", tr("Sound")),
                ("Alt + Tab", tr("Switch windows")),
                ("Ctrl + ↵", tr("Open a result as administrator")),
                ("Esc", tr("Close")),
            ] {
                if let Some(q) = l.row(t, "", 190.0) {
                    let w = l.ui.p.measure(k, 12.5, 600) + 20.0;
                    let r = rect(q.right() - w, q.cy() - 13.0, w, 26.0);
                    l.ui.p.fill(r, 8.0, l.ui.c.track);
                    l.ui.center(k, r, 12.5, 600, l.ui.c.dim);
                }
            }
            l.note(tr("While a window that runs as administrator is in front, Windows keeps these keys to itself."));
        }
        Page::Ai => {
            l.section(tr("Where the numbers come from"));
            match st.found.t3 {
                Some(n) => {
                    let sub = format!("{} {}", tr("Found:"), plural(n as u64, "account with limits", "accounts with limits"));
                    l.toggle("T3 Code", &sub, cfg.ai.t3, |c| c.ai.t3 ^= true)
                }
                None => {
                    l.row("T3 Code", tr("Not on this PC. It knows the limits of all accounts you use in it"), 0.0);
                }
            }
            let (now, sub) = match (cfg.ai.claude, st.claude_ready, st.found.claude) {
                (true, true, _) => (Claude::Code, tr("Connected: limits update while you use it")),
                (true, _, true) => (Claude::App, tr("Claude Code also tells when limits start over")),
                (false, _, true) => (Claude::Off, tr("Nothing is read")),
                _ => (Claude::Off, tr("Reads your limits from Claude Code, never your account")),
            };
            let mut ways = vec![(tr("Off"), Claude::Off), (tr("App"), Claude::App), ("Claude Code", Claude::Code)];
            ways.retain(|w| w.1 != Claude::App || st.found.claude);
            l.choose("Claude", sub, &ways.into_iter().map(|(n, c)| (n.to_string(), now == c, Act::Claude(c))).collect::<Vec<_>>());
            l.toggle("Codex", tr("Reads what it writes down on this PC"), cfg.ai.codex, |c| c.ai.codex ^= true);
            if st.found.antigravity {
                l.toggle("Antigravity", tr("Reads your limits from the Antigravity CLI"), cfg.ai.antigravity, |c| c.ai.antigravity ^= true);
            } else {
                l.row("Antigravity", tr("Not on this PC. Install the Antigravity CLI to read its limits"), 0.0);
            }
            for (i, s) in cfg.ai.sources.iter().enumerate() {
                let name = if s.starts_with("https://") { short_url(s) } else { smooth_platform::util::file_stem(s) };
                let sub = match st.found.own.get(i) {
                    Some(0) => tr("No limits in there").to_string(),
                    Some(n) => plural(*n as u64, "account with limits", "accounts with limits"),
                    None => String::new(),
                };
                let gone = s.clone();
                l.button(&name, &sub, tr("Remove"), Act::Set(Rc::new(move |c| c.ai.sources.retain(|x| *x != gone))));
            }
            l.field(tr("Something else"), tr("A JSON file or an https:// address"), Field::Limits, "C:\\…\\limits.json");
            l.button(tr("Example of such a file"), tr("Any program or script can write one"), tr("Copy"), Act::Copy(EXAMPLE.into()));
            if !st.accounts.is_empty() {
                l.section(tr("Accounts"));
                for (p, seat) in st.accounts.iter().zip(seats(&cfg.ai, &st.accounts)) {
                    let used = p.main(cfg.ai.number, utc(st)).map_or(String::new(), |w| limit(&cfg.ai, w.used));
                    let sub = if p.maker == p.name { used } else { format!("{}, {used}", p.maker) };
                    let to = |s: Seat| -> Change {
                        let id = p.id.clone();
                        Rc::new(move |c: &mut Config| {
                            c.ai.accounts.insert(id.clone(), s);
                        })
                    };
                    l.pick(&p.name, &sub, &[(tr("On the bar"), Seat::Bar), (tr("In the panel"), Seat::Panel), (tr("Hidden"), Seat::Hidden)].map(|(n, s)| (n, seat == s, to(s))));
                }
            }
            l.section(tr("On the bar"));
            l.pick(
                tr("How much to show"),
                tr("A click always shows everything"),
                picks!(cfg.ai.detail, ai.detail; tr("Only rings") => Detail::Rings, tr("Numbers") => Detail::Numbers, tr("Names too") => Detail::Names, tr("Accounts") => Detail::Accounts),
            );
            if cfg.ai.detail == Detail::Accounts {
                l.pick(
                    tr("Rings"),
                    if cfg.ai.rings == Ring::Dual { tr("Outer: week, inner: session") } else { "" },
                    picks!(cfg.ai.rings, ai.rings; tr("Off") => Ring::Off, tr("Single") => Ring::Single, tr("Dual") => Ring::Dual),
                );
                l.toggle(tr("Show logo"), "", cfg.ai.logos, |c| c.ai.logos ^= true);
                l.toggle(tr("Show name"), "", cfg.ai.names, |c| c.ai.names ^= true);
                l.toggle(tr("Show percentage"), "", cfg.ai.numbers, |c| c.ai.numbers ^= true);
            }
            l.pick(tr("Numbers and rings show"), "", picks!(cfg.ai.count, ai.count; tr("What is left") => Count::Left, tr("What is used") => Count::Used));
            l.pick(tr("Which limit"), "", picks!(cfg.ai.number, ai.number; tr("The most used") => Number::Fullest, tr("Session") => Number::Session, tr("Week") => Number::Week));
            let on = cfg.bar.enabled(Island::Ai);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| c.bar.show(Island::Ai, !on))));
            l.section(tr("Notifications"));
            l.toggle(tr("Tell me about my limits"), tr("When one is nearly used up, and when it is back"), cfg.ai.warn, |c| c.ai.warn ^= true);
        }
        Page::Feeds => {
            l.section(tr("Weather"));
            match &cfg.weather.town {
                Some(t) => l.button(&t.name, &t.region, tr("Remove"), Act::Set(Rc::new(|c| c.weather.town = None))),
                None => {
                    l.field(tr("Town"), tr("Weather comes from Open-Meteo once you choose one"), Field::Town, tr("Search for a town"));
                    for t in st.towns.iter().take(6) {
                        l.button(&t.name, &t.region, tr("Choose"), Act::Town(t.clone()));
                    }
                }
            }
            l.pick(tr("Units"), "", picks!(cfg.weather.units, weather.units; "°C" => Units::Celsius, "°F" => Units::Fahrenheit));
            l.section(tr("Calendars"));
            for (i, u) in cfg.feeds.calendars.iter().enumerate() {
                l.button(
                    &short_url(u),
                    tr("Refreshes every half hour"),
                    tr("Remove"),
                    Act::Set(Rc::new(move |c| {
                        if i < c.feeds.calendars.len() {
                            c.feeds.calendars.remove(i);
                        }
                    })),
                );
            }
            l.field(tr("Add a calendar"), tr("Private .ics address from Google, Outlook or Apple"), Field::Calendar, "https://…");
            l.section(tr("Custom widgets"));
            if cfg.widgets.is_empty() {
                l.note(tr("Add [[widgets]] entries to config.toml: name, source (JSON file or https address), path, unit and link. At most twelve, refreshed at most every five minutes."));
            } else {
                for w in &cfg.widgets {
                    l.row(&w.name, &w.source, 0.0);
                }
            }
            let on = cfg.bar.enabled(Island::Custom);
            l.switch(tr("Show this island"), "", on, Act::Set(Rc::new(move |c| c.bar.show(Island::Custom, !on))));
            l.section(tr("Accounts"));
            l.field("GitHub", tr("Shows public contributions of this user"), Field::Github, tr("User name"));
        }
        Page::Privacy => {
            l.section(tr("What stays here"));
            l.note(tr("There is no account and no tracking. Notes, clipboard and screen time live in one folder on this PC and are never sent anywhere."));
            l.note(tr("Login codes are forgotten when Smooth closes, unless you pin one. Notifications are only read while the home panel, the pill or login codes need them."));
            l.toggle(tr("Remember what I copy"), tr("Passwords from password managers are always skipped"), cfg.feeds.clipboard, |c| c.feeds.clipboard ^= true);
            l.section(tr("What goes online"));
            l.note(tr("GitHub is asked for new versions, unless you switch that off. The rest only if you switch it on: weather (Open-Meteo), calendars at the addresses you add, public contributions from GitHub. Web searches open in your browser."));
            l.button(tr("Your data"), "", tr("Open folder"), Act::Url(smooth_platform::util::data_dir().to_string_lossy().into_owned()));
        }
        Page::About => {
            l.section(&format!("{}  ·  {}", smooth_core::APP, smooth_core::release::REPO));
            let u = &st.update;
            let title = format!("{} {}", tr("Version"), Version::own());
            let last = || u.looked.map_or(String::new(), |t| tr("looked at {}").replace("{}", &st.clock(minutes(t))));
            match (&u.stage, u.newer()) {
                (Stage::Fetching(progress), _) => drop(l.row(&title, &format!("{} · {}", tr("Fetching the new version"), smooth_core::i18n::percent((progress * 100.0).round())), 0.0)),
                (Stage::Ready, _) => drop(l.row(&title, tr("Starting it"), 0.0)),
                (_, Some(r)) => {
                    if let Stage::Failed(error) = &u.stage {
                        l.button(&title, tr("That did not work"), tr("Try again"), Act::Update);
                        l.note(error);
                        l.button(tr("Download"), &format!("{} · {}", smooth_core::release::REPO, r.version), "GitHub", Act::Url(r.page.clone()));
                    } else {
                        l.button(&title, &tr("Smooth {} is here").replace("{}", &r.version.to_string()), tr("Update now"), Act::Update);
                    }
                    l.button(tr("New version"), &r.version.to_string(), tr("See what is new"), Act::Open(What::Update));
                }
                (Stage::Looking, _) => drop(l.row(&title, tr("Looking for a new version…"), 0.0)),
                (Stage::Failed(e), _) => l.button(&title, e, tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) if u.looked.is_some() => l.button(&title, &format!("{} · {}", tr("This is the newest version"), last()), tr("Look again"), Act::LookForUpdate),
                (Stage::Rest, None) => l.button(&title, "", tr("Look for a new one"), Act::LookForUpdate),
            }
            l.toggle(tr("Look for new versions"), tr("Asks GitHub a few times a day; nothing is installed by itself"), cfg.general.updates, |c| c.general.updates ^= true);
            l.note(tr("Free software under the GPL 3.0 licence. An independent project, not connected with Microsoft."));
            l.button(tr("Quit"), tr("The Windows taskbar comes back at once"), tr("Quit"), Act::Quit);
        }
    }
}

fn island_icon(i: Island) -> char {
    match i {
        Island::Tray => g::PIN,
        Island::Status => g::CLOCK,
        Island::Pill => g::HOME,
        Island::Apps => g::APPS,
        Island::Memory => g::MEMORY,
        Island::Cpu => g::CPU,
        Island::Disk => g::DISK,
        Island::Network => g::NETWORK,
        Island::Ai => g::BOLT,
        Island::Github => g::CODE,
        Island::ScreenTime => g::TIMER,
        Island::Wallpaper => g::PICTURE,
        Island::ShowDesktop => g::SCREEN,
        Island::Steam => g::DOWNLOAD,
        Island::Custom => g::CODE,
    }
}

/// Diagram of the configured order, including the pill when it is waiting for a notification.
fn preview(l: &mut List, active: &[Island]) {
    use smooth_core::layout::{aligned, Item};
    let area = l.a.cut_top(64.0).inset(0.0, 4.0);
    if l.dry {
        return;
    }
    let ui = &mut l.ui;
    let c = ui.c;
    ui.p.fill(area, 16.0, c.well);
    if active.is_empty() {
        ui.center(tr("Reopen Smooth to get back to settings."), area, 12.0, 400, c.dim);
        return;
    }
    let gap = 5.0;
    let space = area.w - 28.0;
    let mut items: Vec<_> = active.iter().map(|&kind| Item { kind, w: ui.p.measure(island_name(kind), 12.0, 600).ceil() + 45.0 }).collect();
    let labels = items.iter().map(|p| p.w + gap).sum::<f32>() - gap <= space;
    if !labels {
        let step = (space / active.len() as f32 - gap).min(40.0);
        for p in &mut items {
            p.w = step;
        }
    }
    let bar = &ui.st.cfg.bar;
    let mut row = aligned(&items, area.w, gap, 14.0, bar.align);
    if !bar.positions.is_empty() {
        smooth_core::layout::pin_row(&mut row, area.w, gap, 14.0, None, |id| bar.positions.get(&id).copied());
    }
    for p in row {
        let r = rect(area.x + p.x, area.cy() - 15.0, p.w, 30.0);
        let accent = p.kind == Island::Apps;
        ui.p.fill(r, 14.0, if accent { c.accent } else { c.raised });
        let fg = if accent { c.on_accent } else { c.text };
        let name = island_name(p.kind);
        let icon = if labels {
            let mut q = r.inset(10.0, 0.0);
            let icon = q.cut_left(16.0);
            q.cut_left(7.0);
            ui.text(name, q, 12.0, 600, fg);
            icon
        } else {
            r
        };
        ui.p.icon(island_icon(p.kind), icon, 14.0, fg);
        let spot = ui.spot(r, name, 13.0, Act::Open(What::Menu(Menu::Preview(p.kind))));
        spot.tip = (!labels).then(|| name.into());
        spot.alt = spot.act.clone();
    }
}

fn start_in_apps(l: &mut List) {
    let st = l.ui.st;
    let hint = if !st.cfg.bar.enabled(Island::Apps) {
        tr("When Apps is hidden, Start opens in the pill")
    } else if !st.cfg.general.win_key {
        tr("Enable the Windows key in Shortcuts to use it here")
    } else {
        tr("The Windows key and the Start button use the apps island")
    };
    l.toggle(tr("Open Start in Apps"), hint, st.cfg.bar.start_in_apps, |c| c.bar.start_in_apps ^= true);
}

fn islands(l: &mut List) {
    let bar = &l.ui.st.cfg.bar;
    let active: Vec<_> = bar.visible().collect();
    let hidden: Vec<_> = Island::ALL.iter().copied().filter(|&i| !bar.enabled(i) && (i != Island::Tray || !bar.tray_pins.is_empty())).collect();
    let c = l.ui.c;
    preview(l, &active);
    let manual = !bar.positions.is_empty();
    let pick = |label, align| (label, !manual && bar.align == align, Rc::new(move |cfg: &mut Config| cfg.bar.align_to(align)) as Change);
    l.pick(
        tr("Alignment"),
        if manual { tr("Positions locked") } else { "" },
        &[pick(tr("Left"), BarAlign::Left), pick(tr("Centre"), BarAlign::Center), pick(tr("Right"), BarAlign::Right), pick(tr("Split"), BarAlign::Split)],
    );
    let buttons = l.a.cut_top(44.0).inset(0.0, 4.0).columns(3, 8.0);
    if !l.dry {
        for (r, (label, action)) in buttons.into_iter().zip([(tr("Apps on the left"), Bar::apps_left as fn(&mut Bar)), (tr("Minimal"), Bar::minimal), (tr("Reset layout"), Bar::reset_layout)]) {
            l.ui.button(r, None, label, Kind::Normal, Act::Set(Rc::new(move |cfg| action(&mut cfg.bar))));
        }
    }
    start_in_apps(l);
    if bar.enabled(Island::Pill) {
        l.toggle(tr("Show greeting"), tr("When off, the idle pill disappears"), bar.greeting, |cfg| cfg.bar.greeting ^= true);
    }
    if !active.is_empty() {
        l.section(tr("On the bar"));
        for (n, &i) in active.iter().enumerate() {
            let row = l.a.cut_top(44.0).inset(0.0, 2.0);
            if l.dry {
                continue;
            }
            let name = island_name(i);
            l.ui.p.fill(row, 13.0, c.card);
            let mut q = row.inset(15.0, 0.0);
            l.ui.p.icon(island_icon(i), q.cut_left(20.0), 15.0, c.accent);
            q.cut_left(12.0);
            let switch = q.cut_right(50.0);
            q.cut_right(12.0);
            let right = q.cut_right(38.0);
            let left = q.cut_right(38.0);
            l.ui.text(name, q, 13.5, 400, c.text);
            for (r, glyph, label, forward, enabled) in [(left, g::LEFT, tr("Move left"), false, n > 0), (right, g::RIGHT, tr("Move right"), true, n + 1 < active.len())] {
                if enabled {
                    let s = l.ui.icon_button(r.center(34.0, 34.0), glyph, label, Act::Set(Rc::new(move |cfg| cfg.bar.shift(i, forward))));
                    s.detail = name.into();
                    s.tip = Some(label.into());
                } else {
                    l.ui.p.icon(glyph, r, 15.0, c.faint.alpha(0.35));
                }
            }
            l.ui.toggle(switch, 0.0, ROW_RADIUS, true, name, Act::Set(Rc::new(move |cfg| cfg.bar.show(i, false))));
        }
    }
    if !hidden.is_empty() {
        l.section(tr("Hidden from the bar"));
        for pair in hidden.chunks(2) {
            let row = l.a.cut_top(44.0).inset(0.0, 2.0);
            if l.dry {
                continue;
            }
            for (&i, r) in pair.iter().zip(row.columns(2, 8.0)) {
                l.ui.p.fill(r, 13.0, c.card);
                let mut q = r.inset(14.0, 0.0);
                l.ui.p.icon(island_icon(i), q.cut_left(20.0), 15.0, c.dim);
                q.cut_left(10.0);
                q.cut_right(48.0);
                l.ui.text(island_name(i), q, 13.0, 400, c.dim);
                l.ui.toggle(r, 14.0, ROW_RADIUS, false, island_name(i), Act::Set(Rc::new(move |cfg| cfg.bar.show(i, true))));
            }
        }
    }
    l.a.cut_top(8.0);
    if manual {
        l.note(tr("Choose an alignment or a preset to clear saved positions."));
    } else {
        l.note(tr("Drag the Start button to move the whole apps island. Drag individual icons to reorder apps."));
    }
}

/// Limits from anywhere, in the format of `usage::own`.
const EXAMPLE: &str = r#"{"name": "Budget", "windows": [{"label": "Tokens", "used": 40, "of": 200, "resets_at": "2027-02-01", "minutes": 43200}]}"#;

fn accent(l: &mut List) {
    let st = l.ui.st;
    let cur = st.cfg.look.accent.clone();
    let Some(q) = l.row(tr("Accent"), tr("Automatic follows the wallpaper"), 321.0) else { return };
    let c = l.ui.c;
    let choices = ["", "windows", "#7aa2f7", "#a78bfa", "#f472b6", "#fb7185", "#fb923c", "#facc15", "#4ade80", "#2dd4bf"];
    let mut x = q.right();
    for hex in choices.iter().rev() {
        let r = rect(x - 28.0, q.cy() - 13.0, 26.0, 26.0);
        x -= 31.0;
        let letter = match *hex {
            "" => "A",
            "windows" => "W",
            _ => "",
        };
        let own = st.look.accent.filter(|_| *hex == "windows").map(|c| smooth_core::color::readable(smooth_core::color::rgb(c)));
        let col = own.or(smooth_core::color::Color::parse(hex)).unwrap_or(st.accent);
        l.ui.p.circle(r.cx(), r.cy(), 10.0, col);
        if !letter.is_empty() {
            l.ui.center(letter, r, 11.0, 600, smooth_core::color::rgb(0x101014));
        }
        if *hex == cur {
            l.ui.p.ring(r.cx(), r.cy(), 12.6, 1.8, 1.0, c.text, c.text);
        }
        let v = hex.to_string();
        let name = match *hex {
            "" => tr("Automatic"),
            "windows" => tr("As in Windows"),
            _ => hex,
        };
        l.ui.spot(r, name, 13.0, Act::Set(Rc::new(move |c| c.look.accent = v.clone()))).role = Role::Radio(*hex == cur);
    }
}

fn short_url(u: &str) -> String {
    let host = u.split("//").nth(1).unwrap_or(u).split('/').next().unwrap_or(u);
    format!("{host}/…")
}
