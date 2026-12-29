//! Where pictures come from. A key is an app id, a path, or one of these prefixes.
use smooth_platform::image::Pixels;
use smooth_platform::{apps, image, wins};
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

/// Pixels of an app icon; depends on how fine the screens are.
pub static SIZE: AtomicI32 = AtomicI32::new(64);

/// Pictures that came with notifications.
pub const FACE: &str = "face:";

/// Pictures to look at closely: only a few of them are kept.
pub const BIG: &str = "big:";

/// Slow; runs on a worker thread. `window` is one of the app's, if it has any.
pub fn load(key: &str, window: Option<isize>) -> Option<Pixels> {
    if let Some(p) = key.strip_prefix("preview:") {
        return apps::preview(p, 256);
    }
    if let Some(p) = key.strip_prefix(BIG) {
        return image::load(p, crate::jobs::BIG).ok().or_else(|| apps::preview(p, 256));
    }
    if let Some(p) = key.strip_prefix("wall:") {
        let img = if smooth_core::wallpaper_engine::is_project(p) { smooth_platform::wallpaper_engine::preview_of(p).unwrap_or_default() } else { p.to_string() };
        if img.is_empty() {
            return None;
        }
        return image::load(&img, 280).ok();
    }
    if let Some(p) = key.strip_prefix(FACE) {
        return image::load(p, 128).ok();
    }
    if let Some(owner) = key.strip_prefix("tray-owner:") {
        let (handle, exe) = owner.split_once(':')?;
        let handle = handle.parse::<isize>().ok()?;
        // Only ask for the current owner's own artwork, even if Windows reused a handle.
        let pid = wins::pid(smooth_platform::util::hwnd(handle));
        if pid == 0 || (!exe.is_empty() && smooth_platform::util::process_path(pid).as_deref() != Some(exe)) {
            return None;
        }
        return wins::icon(handle).filter(image::tray_ink).or_else(|| (!exe.is_empty()).then(|| apps::icon(exe, 32)).flatten().filter(image::tray_ink));
    }
    if key.starts_with("tray:") || key.is_empty() {
        return None;
    }
    let ext = std::path::Path::new(key).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // An icon chosen by the user.
    if key.contains(":\\") && ["png", "jpg", "jpeg", "ico", "webp", "bmp"].contains(&ext.as_str()) {
        return image::load(key, 96).ok();
    }
    // Without an icon in the program Windows would only give a blank one.
    let own = window.filter(|_| ext == "exe" && !apps::has_icon(key)).and_then(wins::icon);
    own.or_else(|| apps::icon(key, SIZE.load(Relaxed))).or_else(|| apps::sender_icon(key))
}
