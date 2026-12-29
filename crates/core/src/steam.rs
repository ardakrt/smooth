//! How far Steam is with a download. Its manifests of games say so only once it stops, but the log names every
//! depot it starts on, and next to the download is a file with one entry for each piece that has arrived.
//! Adapted from Smooth Light (https://github.com/RuslanAdyghe/smooth-liquid-glass) by RuslanAdyghe.
use std::collections::VecDeque;

/// What one entry of that file takes: the name of the piece and what became of it. The head of the file is as long.
pub const ENTRY: u64 = 24;
/// A piece is up to 1 MB before it is packed.
const PIECE: u64 = 900_000;
/// The speed is that of the last so many seconds, from one heap of pieces to another.
const SPAN: f64 = 12.0;
/// Without a new heap for so long, it is getting slower.
const LATE: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Depot {
    pub id: u32,
    pub manifest: u64,
    pub pieces: u64,
}

/// What the log has said so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Log {
    pub app: u32,
    pub running: bool,
    /// Begun, but not going on at the moment.
    pub paused: bool,
    /// Bytes that were there when it started or went on, and all of them.
    pub had: u64,
    pub total: u64,
    pub depots: Vec<Depot>,
    /// Another number for every start.
    pub start: u32,
}
impl Log {
    pub fn line(&mut self, l: &str) {
        let l = l.split_once("] ").map_or(l, |x| x.1).trim();
        if let Some(rest) = l.strip_prefix("Downloading ") {
            let mut w = rest.split_whitespace();
            let (Some(Ok(pieces)), Some("chunks"), Some("for"), Some("depot"), Some(Ok(id))) = (w.next().map(str::parse), w.next(), w.next(), w.next(), w.next().map(str::parse)) else { return };
            let Some(Ok(manifest)) = w.next().map(|m| m.trim_matches(['(', ')']).parse()) else { return };
            if self.running {
                self.depots.retain(|d| d.id != id);
                self.depots.push(Depot { id, manifest, pieces });
            }
            return;
        }
        let Some((id, what)) = l.strip_prefix("AppID ").and_then(|r| r.split_once(' ')) else { return };
        let Ok(id) = id.parse::<u32>() else { return };
        if let Some(r) = what.strip_prefix("update started : download ") {
            let Some((had, total)) = r.split([',', ' ']).next().and_then(|n| n.split_once('/')) else { return };
            let (Ok(had), Ok(total)) = (had.parse(), total.parse()) else { return };
            *self = Log { app: id, running: total > 0, paused: false, had, total, depots: vec![], start: self.start.wrapping_add(1) };
        } else if id == self.app {
            if let Some(s) = what.strip_prefix("state changed : ") {
                let begun = s.contains("Update Started") && self.total > 0;
                let on = s.contains("Update Running");
                self.running = on && (begun || self.running);
                self.paused = begun && !on;
            } else if what.starts_with("update canceled") || what.strip_prefix("App update changed : ").is_some_and(|s| s.starts_with("None") || s.contains("Stopping")) {
                self.running = false;
            }
        }
    }
}

/// What the pieces of a depot weigh as they are sent, by the manifest Steam keeps of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weights {
    /// The start of the name of a piece, and its bytes. In order.
    each: Vec<(u64, u32)>,
    pub bytes: u64,
    pub pieces: u64,
}
impl Weights {
    pub fn read(manifest: &[u8]) -> Option<Weights> {
        const FILES: u32 = 0x71F6_17D0;
        const ABOUT: u32 = 0x1F48_12BE;
        let word = |at: usize| Some(u32::from_le_bytes(manifest.get(at..at.checked_add(4)?)?.try_into().ok()?));
        let mut each = vec![];
        let mut at = 0usize;
        loop {
            let (kind, len) = (word(at)?, word(at + 4)? as usize);
            let body = manifest.get(at + 8..(at + 8).checked_add(len)?)?;
            match kind {
                FILES => {
                    fields(body, |k, _, file| {
                        if k == 1 {
                            fields(file, |k, _, piece| {
                                if k == 6 {
                                    let (mut name, mut size) = (None, 0);
                                    fields(piece, |k, n, b| match k {
                                        1 => name = key(b),
                                        5 => size = n as u32,
                                        _ => {}
                                    });
                                    each.extend(name.map(|n| (n, size)));
                                }
                            });
                        }
                    });
                }
                ABOUT => {
                    let (mut bytes, mut pieces) = (0, 0);
                    fields(body, |k, n, _| match k {
                        6 => bytes = n,
                        7 => pieces = n,
                        _ => {}
                    })?;
                    each.sort_unstable();
                    each.dedup();
                    each.shrink_to_fit();
                    return (bytes > 0 && pieces > 0).then_some(Weights { each, bytes, pieces });
                }
                _ => {}
            }
            at += 8 + len;
        }
    }
    /// The bytes of the pieces these entries name.
    pub fn arrived(&self, entries: &[u8]) -> u64 {
        let one = |e: &[u8]| key(e).and_then(|n| self.each.binary_search_by_key(&n, |x| x.0).ok()).map_or(0, |i| self.each[i].1 as u64);
        entries.as_chunks::<{ ENTRY as usize }>().0.iter().map(|e| one(e)).sum()
    }
}
fn key(name: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(name.get(..8)?.try_into().ok()?))
}
/// Every field of a message: its number, and its value or its bytes. None if it is broken.
fn fields<'a>(mut b: &'a [u8], mut f: impl FnMut(u64, u64, &'a [u8])) -> Option<()> {
    fn number(b: &mut &[u8]) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let (first, rest) = b.split_first()?;
            *b = rest;
            n |= ((first & 127) as u64) << shift;
            if first < &128 {
                return Some(n);
            }
        }
        None
    }
    while !b.is_empty() {
        let k = number(&mut b)?;
        let (value, len) = match k & 7 {
            0 => (number(&mut b)?, 0),
            1 => (0, 8),
            2 => (0, usize::try_from(number(&mut b)?).ok()?),
            5 => (0, 4),
            _ => return None,
        };
        f(k >> 3, value, b.get(..len)?);
        b = &b[len..];
    }
    Some(())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Steam,
    Browser,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    pub app: u32,
    pub name: String,
    /// Where the download came from (e.g. `"Steam"`, `"Chrome"`, `"Firefox"`).
    pub label: String,
    pub source: Source,
    /// Local path for browser downloads so the panel can reveal it in Explorer.
    pub path: String,
    pub done: u64,
    pub total: u64,
    pub paused: bool,
    /// Bytes a second downloaded, once that is known.
    pub speed: f64,
    /// Bytes a second written to disk, once that is known.
    pub disk_speed: f64,
}
impl Progress {
    pub fn part(&self) -> f32 {
        (self.done as f64 / self.total.max(1) as f64).clamp(0.0, 1.0) as f32
    }
    /// Seconds remaining when both total size and speed are known.
    pub fn left(&self) -> Option<i64> {
        (self.total > 0 && self.speed >= 1000.0).then(|| (self.total.saturating_sub(self.done) as f64 / self.speed) as i64)
    }
}

/// Identifies a partial browser download file by extension and returns `(display_name, default_browser)`.
pub fn classify_partial(file_name: &str) -> Option<(&str, &'static str)> {
    let lower = file_name.to_ascii_lowercase();
    for (ext, browser) in [(".crdownload", "Chromium"), (".opdownload", "Opera"), (".part", "Firefox")] {
        if lower.ends_with(ext) && file_name.len() > ext.len() {
            return Some((&file_name[..file_name.len() - ext.len()], browser));
        }
    }
    None
}

/// Turns pieces into bytes and a speed.
#[derive(Default)]
pub struct Meter {
    start: u32,
    /// The entries are only those since it went on.
    anew: bool,
    done: u64,
    seen: VecDeque<(f64, u64)>,
}
impl Meter {
    /// `arrived`: bytes there are of a depot, if it has such a file. `whole`: what it weighs. `now`: in seconds.
    pub fn step(&mut self, log: &Log, now: f64, arrived: impl Fn(u32) -> Option<u64>, whole: impl Fn(&Depot) -> Option<u64>) -> Progress {
        if self.start != log.start {
            *self = Meter { start: log.start, ..Default::default() };
        }
        let last = log.depots.len().saturating_sub(1);
        // One depot after the other: those before the last are complete.
        let sum: u64 = log.depots.iter().enumerate().map(|(n, d)| arrived(d.id).unwrap_or_else(|| if n < last { whole(d).unwrap_or(d.pieces * PIECE) } else { 0 })).sum();
        self.anew |= !log.depots.is_empty() && sum < log.had / 10 * 9;
        let done = if self.anew { log.had + sum } else { sum.max(log.had) };
        self.done = self.done.max(done.min(log.total));
        if self.seen.back().is_none_or(|l| l.1 != self.done || now - l.0 >= LATE) {
            self.seen.push_back((now, self.done));
        }
        while self.seen.len() > 2 && now - self.seen[1].0 >= SPAN {
            self.seen.pop_front();
        }
        let ((from, was), (to, is)) = (self.seen[0], self.seen[self.seen.len() - 1]);
        let speed = if to - from >= 3.0 { (is - was) as f64 / (to - from) } else { 0.0 };
        Progress {
            app: log.app,
            name: String::new(),
            label: "Steam".into(),
            source: Source::Steam,
            path: String::new(),
            done: self.done,
            total: log.total,
            paused: log.paused,
            speed: if log.paused { 0.0 } else { speed },
            disk_speed: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(t: &str) -> Log {
        let mut l = Log::default();
        t.lines().for_each(|x| l.line(x));
        l
    }
    const START: &str = "[2026-12-28 18:41:08] AppID 10 App update changed : Running Update,Preallocating,
[2026-12-28 18:41:08] AppID 10 App update changed : Running Update,
[2026-12-28 18:41:08] AppID 10 update started : download 0/15800851152, store 0/0, reuse 0/0, delta 0/0, stage 0/18136647237\x20
[2026-12-28 18:41:08] AppID 10 state changed : Update Required,Update Queued,Update Running,Update Started,
[2026-12-28 18:41:08] AppID 10 App update changed : Running Update,Downloading,Staging,
[2026-12-28 18:41:08] Downloading 17526 chunks for depot 11 (2896635594008003607)
[2026-12-28 18:41:20] Current download rate: 210.175 Mbps
";

    #[test]
    fn the_log_tells_what_is_running() {
        let l = log(START);
        assert_eq!((l.app, l.running, l.had, l.total), (10, true, 0, 15_800_851_152));
        assert_eq!(l.depots, [Depot { id: 11, manifest: 2896635594008003607, pieces: 17526 }]);
        for end in [
            "[x] AppID 10 state changed : Update Required,Update Queued,Update Started, (Suspended)",
            "[x] AppID 10 state changed : Fully Installed,",
            "[x] AppID 10 update canceled : Priority (Suspended)",
            "[x] AppID 10 App update changed : None",
            "[x] AppID 10 App update changed : Running Update,Downloading,Staging,Stopping,",
        ] {
            assert!(!log(&format!("{START}{end}")).running, "{end}");
        }
        for on in ["[x] AppID 99 App update changed : None", "[x] AppID 10 App update changed : Running Update,", "", "AppID", "AppID x y", "Downloading", "Downloading 3 chunks for depot", "] "] {
            assert!(log(&format!("{START}{on}")).running, "{on}");
        }
        // Nothing to fetch, nothing to show.
        assert!(!log("[x] AppID 5 update started : download 0/0, store 0/0").running);
    }
    #[test]
    fn a_pause_is_not_the_end() {
        let pause = "
[x] AppID 10 update canceled : Disabled (Suspended)
[x] AppID 10 App update changed : Running Update,Downloading,Staging,Stopping,
[x] AppID 10 App update changed : None
[x] AppID 10 state changed : Update Required,Update Queued,Update Started, (Suspended)
[x] AppID 10 scheduler finished : staying in schedule (result Suspended, state 0x40a)";
        let l = log(&format!("{START}{pause}"));
        assert!(l.paused && !l.running && l.depots.len() == 1);
        let p = Meter::default().step(&l, 0.0, |_| Some(4_106_151_728), |_| None);
        assert!(p.paused && p.speed == 0.0 && p.done == 4_106_151_728);
        // Before it says how much there is, it says that it goes on.
        let l = log(&format!("{START}{pause}\n[x] AppID 10 state changed : Update Required,Update Queued,Update Running,Update Started,"));
        assert!(l.running && !l.paused);
        for end in ["Uninstalled,", "Fully Installed,", "Fully Installed,Update Queued,"] {
            let l = log(&format!("{START}{pause}\n[x] AppID 10 state changed : {end}"));
            assert!(!l.running && !l.paused, "{end}");
        }
    }
    #[test]
    fn a_manifest_says_what_it_weighs() {
        fn var(mut n: u64, to: &mut Vec<u8>) {
            while n > 127 {
                to.push(n as u8 | 128);
                n >>= 7;
            }
            to.push(n as u8);
        }
        fn part(k: u8, b: &[u8]) -> Vec<u8> {
            let mut v = vec![k << 3 | 2];
            var(b.len() as u64, &mut v);
            v.extend(b);
            v
        }
        let piece = |n: u8, size: u64| {
            let mut v = part(1, &[n; 20]);
            v.push(5 << 3);
            var(size, &mut v);
            part(6, &v)
        };
        // Two files that share a piece.
        let mut files = part(1, &[part(1, b"a.txt"), piece(1, 1000), piece(2, 500)].concat());
        files.extend(part(1, &[piece(2, 500), piece(3, 70_000)].concat()));
        let mut about = vec![0x08, 0xAC, 0x02, 0x12, 2, 9, 9, 0x30];
        var(71_500, &mut about);
        about.push(0x38);
        var(3, &mut about);
        let mut m = vec![];
        for (kind, b) in [(0x71F6_17D0u32, &files), (0x1F48_12BE, &about)] {
            m.extend(kind.to_le_bytes());
            m.extend((b.len() as u32).to_le_bytes());
            m.extend(b);
        }
        let w = Weights::read(&m).unwrap();
        assert_eq!((w.bytes, w.pieces, w.each.len()), (71_500, 3, 3));
        let entry = |n: u8| [[n; 20].as_slice(), &[4, 1, 0, 0]].concat();
        assert_eq!(w.arrived(&[entry(3), entry(1)].concat()), 71_000);
        assert_eq!(w.arrived(&[entry(9), entry(2), vec![2; 11]].concat()), 500);
        assert_eq!(w.arrived(&[]), 0);
        for cut in 0..m.len() {
            assert_eq!(Weights::read(&m[..cut]), None);
        }
        assert_eq!(Weights::read(&[0xff; 64]), None);
    }
    #[test]
    fn bytes_become_a_speed() {
        const EACH: u64 = 901_566;
        let l = log(START);
        let of = |_: &Depot| Some(15_800_851_152);
        let mut m = Meter::default();
        let mut last = Progress::default();
        for s in 0..60 {
            last = m.step(&l, s as f64, |_| Some(s / 2 * 64 * EACH), of);
        }
        assert!((last.speed / 28_850_000.0 - 1.0).abs() < 0.08, "{}", last.speed);
        assert!((last.part() - 29.0 * 64.0 / 17526.0).abs() < 1e-3);
        assert!((400..=560).contains(&last.left().unwrap()), "{:?}", last.left());
        // Heaps every two or three seconds, looked at every two: the speed does not jump about.
        let (mut u, mut low, mut high) = (Meter::default(), f64::MAX, 0.0f64);
        for s in (0..120).step_by(2) {
            let p = u.step(&l, s as f64, |_| Some((s as f64 / 2.3) as u64 * 72 * EACH), of);
            if s > 20 {
                (low, high) = (low.min(p.speed), high.max(p.speed));
            }
        }
        assert!(high / low < 1.3, "{low} {high}");
        // And it stops when nothing comes.
        let mut speed = f64::MAX;
        for s in (120..160).step_by(2) {
            speed = u.step(&l, s as f64, |_| Some(51 * 72 * EACH), of).speed;
        }
        assert_eq!(speed, 0.0);
        let end = m.step(&l, 60.0, |_| Some(15_800_851_152), of);
        assert_eq!((end.done, end.part()), (end.total, 1.0));
        // It never goes back.
        assert_eq!(m.step(&l, 61.0, |_| None, of).done, end.total);
    }
    #[test]
    fn going_on_counts_what_was_there() {
        let l = log("[x] AppID 10 update started : download 6000/10000, store 0/0\n[x] Downloading 40 chunks for depot 11 (5)");
        let of = |_: &Depot| Some(4000);
        // The entries from before are still there, or it has begun another list.
        assert_eq!(Meter::default().step(&l, 0.0, |_| Some(6100), of).done, 6100);
        let mut m = Meter::default();
        assert_eq!(m.step(&l, 0.0, |_| Some(100), of).done, 6100);
        assert_eq!(m.step(&l, 1.0, |_| Some(3900), of).done, 9900);
        // The next depot begins; the one before is complete and its list may be gone.
        let l = log("[x] AppID 10 update started : download 0/10000, store 0/0\n[x] Downloading 40 chunks for depot 11 (5)\n[x] Downloading 60 chunks for depot 12 (6)");
        assert_eq!(Meter::default().step(&l, 0.0, |d| (d == 12).then_some(1000), of).done, 5000);
    }
    #[test]
    fn classifies_browser_partial_files() {
        assert_eq!(classify_partial("game.zip.crdownload"), Some(("game.zip", "Chromium")));
        assert_eq!(classify_partial("ISO.part"), Some(("ISO", "Firefox")));
        assert_eq!(classify_partial("setup.exe.opdownload"), Some(("setup.exe", "Opera")));
        assert_eq!(classify_partial(".crdownload"), None);
        assert_eq!(classify_partial("done.zip"), None);
    }
}
