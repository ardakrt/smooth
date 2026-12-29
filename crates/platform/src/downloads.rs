//! Read-only watcher for active Chromium-based and Firefox-based browser downloads.
use crate::sqlite::Db;
use smooth_core::steam::{classify_partial, Progress, Source};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

/// Ignore partial files that have not changed in this long.
const STALE: Duration = Duration::from_secs(120);
/// Retry reading browser metadata at most this often while size, browser, or final filename is unknown.
const META_RETRY: Duration = Duration::from_secs(2);
/// Seconds between Windows FILETIME epoch (1601-01-01) and Unix epoch (1970-01-01).
const FILETIME_EPOCH_OFFSET_SECS: u64 = 11_644_473_600;

struct SeenFile {
    at: Instant,
    bytes: u64,
    speed: f64,
    total: u64,
    browser: String,
    display_name: String,
    meta_at: Option<Instant>,
    /// Avoids re-reading large browser History DBs whose modified timestamp hasn't changed.
    db_mtimes: HashMap<PathBuf, SystemTime>,
}

#[derive(Default)]
pub struct Watch {
    dir: Option<PathBuf>,
    seen: HashMap<PathBuf, SeenFile>,
}

impl Watch {
    pub fn new() -> Self {
        Self { dir: downloads_dir(), seen: HashMap::new() }
    }

    pub fn look(&mut self) -> Option<Progress> {
        let dir = self.dir.clone().or_else(|| {
            self.dir = downloads_dir();
            self.dir.clone()
        })?;
        let now_sys = SystemTime::now();
        let now = Instant::now();
        let entries = std::fs::read_dir(&dir).ok()?;
        let mut best: Option<(SystemTime, Option<SystemTime>, PathBuf, String, String, u64)> = None;
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else { continue };
            let Some((display, browser)) = classify_partial(file_name) else { continue };
            let (display, browser) = (display.to_string(), browser.to_string());
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let Ok(modified) = meta.modified() else { continue };
            if now_sys.duration_since(modified).is_ok_and(|age| age > STALE) {
                continue;
            }
            let created = meta.created().ok();
            let size = meta.len();
            if best.as_ref().is_none_or(|b| modified > b.0) {
                best = Some((modified, created, path, display, browser, size));
            }
        }
        let Some((_, created, path, fallback_name, default_browser, done)) = best else {
            self.seen.clear();
            return None;
        };
        self.seen.retain(|p, _| p == &path);
        let initial_name = friendly_fallback_name(&fallback_name);
        let state = self.seen.entry(path.clone()).or_insert_with(|| SeenFile {
            at: now,
            bytes: done,
            speed: 0.0,
            total: 0,
            browser: default_browser.clone(),
            display_name: initial_name.clone(),
            meta_at: None,
            db_mtimes: HashMap::new(),
        });
        let dt = now.duration_since(state.at).as_secs_f64();
        if dt >= 0.5 {
            state.speed = done.saturating_sub(state.bytes) as f64 / dt;
            state.bytes = done;
            state.at = now;
        }
        let needs_meta = state.total == 0 || is_generic_browser(&state.browser) || state.display_name == "Download";
        if needs_meta && state.meta_at.is_none_or(|t| now.duration_since(t) >= META_RETRY) {
            state.meta_at = Some(now);
            let is_firefox = default_browser == "Firefox";
            let raw_name = path.file_name().and_then(|s| s.to_str()).unwrap_or(&fallback_name);
            let created_us = created.and_then(to_chromium_micros);
            let meta = if is_firefox { lookup_firefox_meta(&fallback_name, &mut state.db_mtimes) } else { lookup_chromium_meta(raw_name, &fallback_name, created_us, &mut state.db_mtimes) };
            if let Some((total, label, real_name)) = meta {
                if total > 0 {
                    state.total = total;
                }
                state.browser = label;
                if let Some(n) = real_name.filter(|s| !s.is_empty()) {
                    state.display_name = n;
                }
            } else if is_generic_browser(&state.browser) {
                if let Some(app) = detect_running_browser(is_firefox) {
                    state.browser = app.to_string();
                }
            }
        }
        // Stable synthetic ID per path so speed history resets cleanly on a new file.
        let app = path_id(&path);
        Some(Progress {
            app,
            name: state.display_name.clone(),
            label: state.browser.clone(),
            source: Source::Browser,
            path: path.to_string_lossy().into_owned(),
            done,
            total: state.total,
            paused: false,
            speed: state.speed,
            disk_speed: state.speed,
        })
    }
}

fn friendly_fallback_name(name: &str) -> String {
    if name.to_ascii_lowercase().starts_with("unconfirmed ") {
        "Download".to_string()
    } else {
        name.to_string()
    }
}

fn to_chromium_micros(t: SystemTime) -> Option<u64> {
    let unix = t.duration_since(UNIX_EPOCH).ok()?;
    Some((unix.as_secs() + FILETIME_EPOCH_OFFSET_SECS) * 1_000_000 + unix.subsec_micros() as u64)
}

fn is_generic_browser(label: &str) -> bool {
    matches!(label, "Chromium" | "Browser")
}

fn path_id(path: &Path) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for b in path.to_string_lossy().as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash | 0x8000_0000
}

/// Resolves the user's real Downloads folder from Windows Shell Folders.
fn downloads_dir() -> Option<PathBuf> {
    if let Some(raw) = crate::util::reg_text(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders", "{374DE290-123F-4565-9164-39C4925E467B}") {
        let expanded = expand_env(&raw);
        let p = PathBuf::from(expanded);
        if p.is_dir() {
            return Some(p);
        }
    }
    let home = std::env::var_os("USERPROFILE")?;
    let p = PathBuf::from(home).join("Downloads");
    p.is_dir().then_some(p)
}

fn expand_env(raw: &str) -> String {
    let mut out = String::from(raw);
    for key in ["USERPROFILE", "HOMEPATH", "LOCALAPPDATA"] {
        let token = format!("%{key}%");
        if out.to_ascii_uppercase().contains(&token) {
            if let Ok(val) = std::env::var(key) {
                let start = out.to_ascii_uppercase().find(&token).unwrap();
                out.replace_range(start..start + token.len(), &val);
            }
        }
    }
    out
}

/// Enumerates `(browser_name, History_db_path)` across common Chromium browsers and profiles.
fn chromium_histories() -> Vec<(&'static str, PathBuf)> {
    let mut out = Vec::new();
    let mut push_profiles = |name: &'static str, user_data: PathBuf| {
        if !user_data.is_dir() {
            return;
        }
        let default = user_data.join("Default").join("History");
        if default.is_file() {
            out.push((name, default));
        }
        let root_hist = user_data.join("History");
        if root_hist.is_file() {
            out.push((name, root_hist));
        }
        if let Ok(entries) = std::fs::read_dir(&user_data) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() && e.file_name().to_string_lossy().starts_with("Profile ") {
                    let h = p.join("History");
                    if h.is_file() {
                        out.push((name, h));
                    }
                }
            }
        }
    };
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        for (name, rel) in [
            ("Chrome", r"Google\Chrome\User Data"),
            ("Chrome Beta", r"Google\Chrome Beta\User Data"),
            ("Chrome Dev", r"Google\Chrome Dev\User Data"),
            ("Chrome Canary", r"Google\Chrome SxS\User Data"),
            ("Edge", r"Microsoft\Edge\User Data"),
            ("Edge Beta", r"Microsoft\Edge Beta\User Data"),
            ("Edge Dev", r"Microsoft\Edge Dev\User Data"),
            ("Edge Canary", r"Microsoft\Edge SxS\User Data"),
            ("Brave", r"BraveSoftware\Brave-Browser\User Data"),
            ("Vivaldi", r"Vivaldi\User Data"),
            ("Arc", r"Arc\User Data"),
            ("Helium", r"imput\Helium\User Data"),
            ("Thorium", r"Thorium\User Data"),
            ("Comet", r"Perplexity\Comet\User Data"),
            ("Dia", r"Dia\User Data"),
            ("Chromium", r"Chromium\User Data"),
        ] {
            push_profiles(name, local.join(rel));
        }
        // Store-packaged Arc puts User Data under Packages\TheBrowserCompany.Arc_*.
        if let Ok(pkgs) = std::fs::read_dir(local.join("Packages")) {
            for e in pkgs.flatten() {
                if e.file_name().to_string_lossy().starts_with("TheBrowserCompany.Arc_") {
                    push_profiles("Arc", e.path().join(r"LocalCache\Local\Arc\User Data"));
                }
            }
        }
    }
    if let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) {
        push_profiles("Opera GX", roaming.join(r"Opera Software\Opera GX Stable"));
        push_profiles("Opera", roaming.join(r"Opera Software\Opera Stable"));
    }
    out
}

/// Queries local read-only Chromium `History` databases for browser name, total bytes, and final filename.
fn lookup_chromium_meta(raw_name: &str, target_name: &str, created_us: Option<u64>, db_mtimes: &mut HashMap<PathBuf, SystemTime>) -> Option<(u64, String, Option<String>)> {
    let raw_needle = raw_name.to_ascii_lowercase();
    let target_needle = target_name.to_ascii_lowercase();
    let is_unconfirmed = raw_needle.starts_with("unconfirmed ");
    let mut histories: Vec<_> = chromium_histories()
        .into_iter()
        .filter_map(|(b, h)| {
            let mtime = std::fs::metadata(&h).ok()?.modified().ok()?;
            Some((mtime, b, h))
        })
        .collect();
    // Check the most recently modified browser databases first.
    histories.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
    for (mtime, browser, hist) in histories {
        // Skip profiles whose History DB hasn't changed since we last scanned them.
        if db_mtimes.get(&hist).is_some_and(|prev| *prev == mtime) {
            continue;
        }
        // Only inspect History files touched recently when resolving an unconfirmed download.
        if is_unconfirmed && SystemTime::now().duration_since(mtime).is_ok_and(|age| age > Duration::from_secs(600)) {
            db_mtimes.insert(hist.clone(), mtime);
            continue;
        }
        db_mtimes.insert(hist.clone(), mtime);
        let found = Db::open(&hist).and_then(|db| db.rows(c"SELECT target_path, current_path, total_bytes, state, start_time FROM downloads ORDER BY start_time DESC LIMIT 12", 0)).and_then(|rows| {
            // 1) Exact match on current_path or target_path.
            let exact = rows.iter().find_map(|r| {
                let target = r.first()?;
                let current = r.get(1)?;
                let total = r.get(2)?.parse::<u64>().unwrap_or(0);
                let tl = target.to_ascii_lowercase();
                let cl = current.to_ascii_lowercase();
                if cl.ends_with(&raw_needle) || (!is_unconfirmed && tl.ends_with(&target_needle)) {
                    let real_name = Path::new(target).file_name().and_then(|s| s.to_str()).map(str::to_string);
                    return Some((total, browser.to_string(), real_name));
                }
                None
            });
            if exact.is_some() {
                return exact;
            }
            // 2) Active `Unconfirmed *.crdownload`: Chromium often leaves `current_path` empty in History
            //    until completion, so match by active state (0) + recent start_time.
            if is_unconfirmed {
                return rows.iter().find_map(|r| {
                    let target = r.first()?;
                    let current = r.get(1)?;
                    let total = r.get(2)?.parse::<u64>().unwrap_or(0);
                    let state = r.get(3)?.parse::<i64>().unwrap_or(-1);
                    let start_us = r.get(4)?.parse::<u64>().unwrap_or(0);
                    if state != 0 || target.is_empty() || !current.is_empty() {
                        return None;
                    }
                    if let Some(c_us) = created_us {
                        if start_us.abs_diff(c_us) > 120_000_000 {
                            return None;
                        }
                    }
                    let real_name = Path::new(target).file_name().and_then(|s| s.to_str()).map(str::to_string);
                    Some((total, browser.to_string(), real_name))
                });
            }
            None
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

/// Queries local read-only Firefox-family `places.sqlite` databases for browser name and total bytes.
fn lookup_firefox_meta(target_name: &str, db_mtimes: &mut HashMap<PathBuf, SystemTime>) -> Option<(u64, String, Option<String>)> {
    let roaming = PathBuf::from(std::env::var_os("APPDATA")?);
    let needle = target_name.to_ascii_lowercase();
    let encoded_needle = needle.replace(' ', "%20");
    for (browser, rel) in [("Firefox", r"Mozilla\Firefox\Profiles"), ("Zen", r"zen\Profiles"), ("LibreWolf", r"LibreWolf\Profiles"), ("Floorp", r"Floorp\Profiles"), ("Waterfox", r"Waterfox\Profiles")]
    {
        let Ok(entries) = std::fs::read_dir(roaming.join(rel)) else { continue };
        for entry in entries.flatten() {
            let db_path = entry.path().join("places.sqlite");
            let Ok(mtime) = std::fs::metadata(&db_path).and_then(|m| m.modified()) else { continue };
            if db_mtimes.get(&db_path).is_some_and(|prev| *prev == mtime) {
                continue;
            }
            db_mtimes.insert(db_path.clone(), mtime);
            let found = Db::open(&db_path)
                .and_then(|db| {
                    db.rows(
                        c"SELECT a.content, b.content FROM moz_annos a \
                          JOIN moz_anno_attributes na ON na.id = a.anno_attribute_id AND na.name = 'downloads/metaData' \
                          JOIN moz_annos b ON b.place_id = a.place_id \
                          JOIN moz_anno_attributes nb ON nb.id = b.anno_attribute_id AND nb.name = 'downloads/destinationFileURI' \
                          ORDER BY a.dateAdded DESC LIMIT 10",
                        0,
                    )
                })
                .and_then(|rows| {
                    rows.into_iter().find_map(|r| {
                        let meta = r.first()?;
                        let uri = r.get(1)?.to_ascii_lowercase();
                        if !uri.ends_with(&needle) && !uri.contains(&encoded_needle) {
                            return None;
                        }
                        let total = parse_json_u64(meta, "\"fileSize\":").unwrap_or(0);
                        Some((total, browser.to_string(), None))
                    })
                });
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

/// Fallback when no browser history database matched yet: if exactly one browser family app is running, return its name.
fn detect_running_browser(is_firefox: bool) -> Option<&'static str> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    let table: &[(&str, &str)] = if is_firefox {
        &[("firefox.exe", "Firefox"), ("zen.exe", "Zen"), ("librewolf.exe", "LibreWolf"), ("floorp.exe", "Floorp"), ("waterfox.exe", "Waterfox")]
    } else {
        &[
            ("chrome.exe", "Chrome"),
            ("msedge.exe", "Edge"),
            ("brave.exe", "Brave"),
            ("vivaldi.exe", "Vivaldi"),
            ("opera.exe", "Opera"),
            ("opera_gx.exe", "Opera GX"),
            ("arc.exe", "Arc"),
            ("helium.exe", "Helium"),
            ("thorium.exe", "Thorium"),
            ("comet.exe", "Comet"),
            ("dia.exe", "Dia"),
        ]
    };
    let mut found: Option<&'static str> = None;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let exe = crate::util::text(&entry.szExeFile).to_ascii_lowercase();
                if let Some((_, label)) = table.iter().find(|(p, _)| *p == exe) {
                    match found {
                        None => found = Some(*label),
                        Some(prev) if prev != *label => {
                            let _ = CloseHandle(snap);
                            return None;
                        }
                        _ => {}
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    found
}

fn parse_json_u64(json: &str, key: &str) -> Option<u64> {
    let rest = json.split_once(key)?.1.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_unconfirmed_temp_names_until_resolved() {
        assert_eq!(friendly_fallback_name("Unconfirmed 909369"), "Download");
        assert_eq!(friendly_fallback_name("EpicGamesLauncherSetup.exe"), "EpicGamesLauncherSetup.exe");
    }

    #[test]
    fn converts_system_time_to_chromium_epoch() {
        let t = UNIX_EPOCH + Duration::from_secs(1);
        assert_eq!(to_chromium_micros(t), Some((FILETIME_EPOCH_OFFSET_SECS + 1) * 1_000_000));
    }
}
