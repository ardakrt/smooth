//! Follows a download of Steam by the files it writes. Only reads.
//! Adapted from Smooth Light (https://github.com/RuslanAdyghe/smooth-liquid-glass) by RuslanAdyghe.
use crate::apps::steam_libs;
use crate::image::Pixels;
use smooth_core::steam::{Log, Meter, Progress, Weights, ENTRY};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Nothing written for so long: Steam has gone without a word.
const SILENT: Duration = Duration::from_secs(180);

pub struct Watch {
    file: PathBuf,
    at: u64,
    log: Log,
    meter: Meter,
    begun: Instant,
    /// What is known of the download that is running.
    of: u32,
    lib: Option<PathBuf>,
    name: String,
    picture: Option<Arc<Pixels>>,
    depots: HashMap<(u32, u64), Arrivals>,
    last_disk: Option<(Instant, u64)>,
}
/// The pieces of a depot.
struct Arrivals {
    weights: Option<Weights>,
    /// How far its list is read, and what that came to.
    at: u64,
    bytes: Option<u64>,
}
impl Arrivals {
    /// Read what has been added to the list.
    fn read(&mut self, list: &Path) -> Option<SystemTime> {
        let Ok(mut f) = File::open(list) else {
            (self.at, self.bytes) = (0, None);
            return None;
        };
        let m = f.metadata().ok()?;
        if m.len() < self.at {
            self.at = 0;
        }
        if self.at == 0 {
            (self.at, self.bytes) = (ENTRY, Some(0));
        }
        let fresh = m.len().saturating_sub(self.at) / ENTRY * ENTRY;
        let mut b = vec![];
        f.seek(SeekFrom::Start(self.at)).ok()?;
        f.take(fresh).read_to_end(&mut b).ok()?;
        let fresh = b.len() as u64 / ENTRY;
        self.at += fresh * ENTRY;
        let came = self.weights.as_ref().map_or(fresh * 900_000, |w| w.arrived(&b));
        self.bytes = self.bytes.map(|n| n + came);
        m.modified().ok()
    }
}
impl Watch {
    /// None without Steam.
    pub fn new() -> Option<Watch> {
        let root = steam_libs().into_iter().next()?;
        let file = root.join("logs").join("content_log.txt");
        Some(Watch { file, at: 0, log: Log::default(), meter: Meter::default(), begun: Instant::now(), of: 0, lib: None, name: String::new(), picture: None, depots: HashMap::new(), last_disk: None })
    }
    /// The wide picture of the game that is downloading, as Steam keeps it for its library.
    pub fn picture(&self) -> Option<Arc<Pixels>> {
        self.picture.clone()
    }
    /// Read what has been added to the log.
    fn read(&mut self) -> Option<SystemTime> {
        let mut f = File::open(&self.file).ok()?;
        let m = f.metadata().ok()?;
        if m.len() < self.at {
            // It has begun another one.
            self.at = 0;
        }
        if m.len() > self.at {
            f.seek(SeekFrom::Start(self.at)).ok()?;
            let mut r = BufReader::with_capacity(64 << 10, f);
            let mut line = vec![];
            while let Ok(n) = r.read_until(b'\n', &mut line) {
                if line.last() != Some(&b'\n') {
                    // Nothing more, or the rest is yet to be written.
                    break;
                }
                self.at += n as u64;
                self.log.line(&String::from_utf8_lossy(&line));
                line.clear();
            }
        }
        m.modified().ok()
    }
    pub fn look(&mut self) -> Option<Progress> {
        let mut heard = self.read()?;
        if !self.log.running && !self.log.paused || !awake() {
            self.depots.clear();
            self.last_disk = None;
            return None;
        }
        if self.of != self.log.start {
            self.depots.clear();
            self.last_disk = None;
            let manifest = format!("steamapps/appmanifest_{}.acf", self.log.app);
            let found = steam_libs().into_iter().find_map(|l| Some((std::fs::read_to_string(l.join(&manifest)).ok()?, l)));
            let (text, lib) = found?;
            self.of = self.log.start;
            self.picture = None;
            self.name = smooth_core::feeds::vdf(&text, "name").first().map_or(String::new(), |n| n.to_string());
            self.lib = Some(lib);
        }
        let lib = self.lib.as_ref()?;
        let root = self.file.parent()?.parent()?;
        for d in &self.log.depots {
            let a = self.depots.entry((d.id, d.manifest)).or_insert_with(|| Arrivals {
                weights: std::fs::read(root.join(format!("depotcache/{}_{}.manifest", d.id, d.manifest))).ok().and_then(|m| Weights::read(&m)),
                at: 0,
                bytes: None,
            });
            if let Some(t) = a.read(&lib.join(format!("steamapps/downloading/state_{}_{}.patch", self.log.app, d.id))) {
                heard = heard.max(t);
            }
        }
        if self.picture.is_none() {
            self.picture = banner(&root.join(format!("appcache/librarycache/{}", self.log.app))).and_then(|f| crate::image::load(&f.to_string_lossy(), 460).ok()).map(Arc::new);
        }
        if !self.log.paused && SystemTime::now().duration_since(heard).is_ok_and(|t| t > SILENT) {
            return None;
        }
        let depots = &self.depots;
        let arrived = |id: u32| depots.iter().find(|(k, _)| k.0 == id).and_then(|(_, a)| a.bytes);
        let whole = |d: &smooth_core::steam::Depot| depots.get(&(d.id, d.manifest)).and_then(|a| a.weights.as_ref()).map(|w| w.bytes);
        let p = self.meter.step(&self.log, self.begun.elapsed().as_secs_f64(), arrived, whole);
        let disk_speed = if self.log.paused {
            self.last_disk = None;
            0.0
        } else {
            let now_t = Instant::now();
            match (steam_written_bytes(), self.last_disk) {
                (Some(now_b), Some((prev_t, prev_b))) => {
                    let dt = now_t.duration_since(prev_t).as_secs_f64();
                    if dt >= 0.5 {
                        self.last_disk = Some((now_t, now_b));
                        now_b.saturating_sub(prev_b) as f64 / dt
                    } else {
                        0.0
                    }
                }
                (Some(now_b), None) => {
                    self.last_disk = Some((now_t, now_b));
                    0.0
                }
                (None, _) => {
                    self.last_disk = None;
                    0.0
                }
            }
        };
        Some(Progress { name: self.name.clone(), disk_speed, ..p })
    }
}

/// The file is in the folder of the game or in one below it.
fn banner(dir: &Path) -> Option<PathBuf> {
    let mut dirs = vec![dir.to_path_buf()];
    dirs.extend(std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
    ["library_header.jpg", "header.jpg"].iter().find_map(|n| dirs.iter().map(|d| d.join(n)).find(|f| f.is_file()))
}

/// Whether Steam is there. It takes its number back when it closes.
fn awake() -> bool {
    crate::util::reg_u32(windows::Win32::System::Registry::HKEY_CURRENT_USER, r"Software\Valve\Steam\ActiveProcess", "pid").is_some_and(|p| p != 0)
}
/// Cumulative bytes written to disk by Steam's main process.
fn steam_written_bytes() -> Option<u64> {
    let pid = crate::util::reg_u32(windows::Win32::System::Registry::HKEY_CURRENT_USER, r"Software\Valve\Steam\ActiveProcess", "pid")?;
    if pid == 0 {
        return None;
    }
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetProcessIoCounters, OpenProcess, IO_COUNTERS, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut io = IO_COUNTERS::default();
        let ok = GetProcessIoCounters(h, &mut io).is_ok();
        let _ = CloseHandle(h);
        ok.then_some(io.WriteTransferCount)
    }
}
/// Hold all downloads, or let them go on, as the button in Steam does. A Steam that is running takes the word from a second one.
pub fn hold(on: bool) {
    let Some(root) = steam_libs().into_iter().next().filter(|_| awake()) else { return };
    let _ = std::process::Command::new(root.join("steam.exe")).args(["+app_download_enable", if on { "0" } else { "1" }]).spawn();
}
