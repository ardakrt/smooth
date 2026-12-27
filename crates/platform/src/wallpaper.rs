//! The desktop picture: which it is, what it looks like, and changing it.
use crate::image::{self, Pixels};
use crate::util::take;
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;

fn desktop() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

/// The picture shown at a point of the desktop, or a plain colour if there is none.
pub enum Picture {
    File(String),
    Colour(u8, u8, u8),
}
pub fn current(x: i32, y: i32) -> Picture {
    let read = || -> Result<Picture> {
        unsafe {
            let d = desktop()?;
            let mut path = String::new();
            let mut monitor = String::new();
            for i in 0..d.GetMonitorDevicePathCount()? {
                let m = d.GetMonitorDevicePathAt(i)?;
                let r: RECT = d.GetMonitorRECT(PCWSTR(m.0)).unwrap_or_default();
                let here = x >= r.left && x < r.right && y >= r.top && y < r.bottom;
                let (id, p) = if here { (m.to_string().unwrap_or_default(), d.GetWallpaper(PCWSTR(m.0)).map(take).unwrap_or_default()) } else { (String::new(), String::new()) };
                CoTaskMemFree(Some(m.0 as _));
                if here {
                    monitor = id;
                    path = p;
                    break;
                }
            }
            if let Some(we) = crate::wallpaper_engine::active(&monitor) {
                return Ok(Picture::File(we));
            }
            if path.is_empty() {
                path = d.GetWallpaper(PCWSTR::null()).map(take).unwrap_or_default();
            }
            if !path.is_empty() && std::path::Path::new(&path).is_file() {
                return Ok(Picture::File(path));
            }
            // Live wallpapers leave a copy of a frame here, and so does Windows itself.
            if let Some(a) = std::env::var_os("APPDATA") {
                let p = std::path::Path::new(&a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
                if !path.is_empty() && p.is_file() {
                    return Ok(Picture::File(p.to_string_lossy().into_owned()));
                }
            }
            let c = d.GetBackgroundColor()?.0;
            Ok(Picture::Colour(c as u8, (c >> 8) as u8, (c >> 16) as u8))
        }
    };
    read().unwrap_or(Picture::Colour(20, 22, 30))
}

/// Captures the live screen (including open apps, browsers, videos, and Wallpaper Engine)
/// through the Windows Magnification API using `MW_FILTERMODE_EXCLUDE` so Smooth's own
/// overlay windows are omitted from Smooth's capture *without* setting `WDA_EXCLUDEFROMCAPTURE`.
/// That keeps Smooth completely visible in screenshots (`Win+Shift+S`, PrintScreen, OBS, etc.).
pub struct MagCapture {
    w: i32,
    h: i32,
    host: windows::Win32::Foundation::HWND,
    mag: windows::Win32::Foundation::HWND,
    exclude: Vec<isize>,
}

const MW_FILTERMODE_EXCLUDE: u32 = 0;

#[repr(C)]
#[derive(Clone, Copy)]
struct MagImageHeader {
    width: u32,
    height: u32,
    format: [u8; 16],
    stride: u32,
    offset: u32,
    cb_size: usize,
}

type MagImageScalingCallback = Option<
    unsafe extern "system" fn(
        hwnd: windows::Win32::Foundation::HWND,
        srcdata: *mut std::ffi::c_void,
        srcheader: MagImageHeader,
        destdata: *mut std::ffi::c_void,
        destheader: MagImageHeader,
        unclipped: RECT,
        clipped: RECT,
        dirty: windows::Win32::Graphics::Gdi::HRGN,
    ) -> windows::core::BOOL,
>;

#[link(name = "magnification")]
extern "system" {
    fn MagInitialize() -> windows::core::BOOL;
    fn MagUninitialize() -> windows::core::BOOL;
    fn MagSetWindowSource(hwnd: windows::Win32::Foundation::HWND, rect: RECT) -> windows::core::BOOL;
    fn MagSetWindowFilterList(hwnd: windows::Win32::Foundation::HWND, dw_filter_mode: u32, count: i32, phwnd: *const windows::Win32::Foundation::HWND) -> windows::core::BOOL;
    fn MagSetImageScalingCallback(hwnd: windows::Win32::Foundation::HWND, callback: MagImageScalingCallback) -> windows::core::BOOL;
}

thread_local! {
    static MAG_INIT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MAG_BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static MAG_WANT: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
    static MAG_GOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

unsafe extern "system" fn mag_scaling_cb(
    _hwnd: windows::Win32::Foundation::HWND,
    srcdata: *mut std::ffi::c_void,
    srcheader: MagImageHeader,
    _destdata: *mut std::ffi::c_void,
    _destheader: MagImageHeader,
    _unclipped: RECT,
    _clipped: RECT,
    _dirty: windows::Win32::Graphics::Gdi::HRGN,
) -> windows::core::BOOL {
    use windows::core::BOOL;
    if srcdata.is_null() || srcheader.width == 0 || srcheader.height == 0 {
        return BOOL(1);
    }
    let (ww, wh) = MAG_WANT.get();
    if ww <= 0 || wh <= 0 {
        return BOOL(1);
    }
    let row_bytes = (srcheader.width as usize) * 4;
    let stride = srcheader.stride as usize;
    let offset = srcheader.offset as usize;
    let need = offset.saturating_add(stride.saturating_mul(srcheader.height as usize));
    if stride < row_bytes || need > srcheader.cb_size {
        return BOOL(1);
    }
    let cw = (srcheader.width as i32).min(ww) as usize;
    let ch = (srcheader.height as i32).min(wh) as usize;
    let dst_row = ww as usize * 4;
    let dst_len = dst_row * wh as usize;
    MAG_BUF.with_borrow_mut(|buf| {
        // Reuse initialized bytes. Only growing the buffer needs zero filling.
        buf.resize(dst_len, 0);
        let base = (srcdata as *const u8).add(offset);
        if cw == ww as usize && ch == wh as usize && stride == dst_row {
            std::ptr::copy_nonoverlapping(base, buf.as_mut_ptr(), dst_len);
        } else {
            let copy = cw * 4;
            for r in 0..ch {
                let row_dst = buf.as_mut_ptr().add(r * dst_row);
                std::ptr::copy_nonoverlapping(base.add(r * stride), row_dst, copy);
                if copy < dst_row {
                    std::ptr::write_bytes(row_dst.add(copy), 0, dst_row - copy);
                }
            }
            if ch < wh as usize {
                std::ptr::write_bytes(buf.as_mut_ptr().add(ch * dst_row), 0, (wh as usize - ch) * dst_row);
            }
        }
        // Alpha channel is never read by Liquid Glass (GPU or CPU fallback), so skip the
        // ~1.9M-iteration per-frame CPU loop setting `px[3] = 255`.
    });
    MAG_GOT.set(true);
    BOOL(1)
}

impl MagCapture {
    pub fn new(w: i32, h: i32, exclude: &[isize]) -> Option<Self> {
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::*;
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            let count = MAG_INIT.get();
            if count == 0 && !MagInitialize().as_bool() {
                return None;
            }
            MAG_INIT.set(count + 1);
            let hinst = GetModuleHandleW(None).ok().map(Into::into);
            let host = match CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, w!("Static"), w!("SmoothMagHost"), WS_POPUP, 0, 0, w, h, None, None, hinst, None)
            {
                Ok(hwnd) => hwnd,
                Err(_) => {
                    let c = MAG_INIT.get().saturating_sub(1);
                    MAG_INIT.set(c);
                    if c == 0 {
                        let _ = MagUninitialize();
                    }
                    return None;
                }
            };
            let _ = SetLayeredWindowAttributes(host, COLORREF(0), 0, LWA_ALPHA);
            let mag = match CreateWindowExW(WINDOW_EX_STYLE(0), w!("Magnifier"), w!("SmoothMag"), WS_CHILD | WS_VISIBLE, 0, 0, w, h, Some(host), None, hinst, None) {
                Ok(hwnd) => hwnd,
                Err(_) => {
                    let _ = DestroyWindow(host);
                    let c = MAG_INIT.get().saturating_sub(1);
                    MAG_INIT.set(c);
                    if c == 0 {
                        let _ = MagUninitialize();
                    }
                    return None;
                }
            };
            if !MagSetImageScalingCallback(mag, Some(mag_scaling_cb)).as_bool() {
                let _ = DestroyWindow(host);
                let c = MAG_INIT.get().saturating_sub(1);
                MAG_INIT.set(c);
                if c == 0 {
                    let _ = MagUninitialize();
                }
                return None;
            }
            let mut cap = Self { w, h, host, mag, exclude: Vec::new() };
            cap.set_excluded(exclude);
            Some(cap)
        }
    }

    pub fn set_excluded(&mut self, exclude: &[isize]) {
        use windows::Win32::Foundation::HWND;
        if self.exclude == exclude {
            return;
        }
        self.exclude = exclude.to_vec();
        let mut list: Vec<HWND> = Vec::with_capacity(exclude.len() + 1);
        list.push(self.host);
        for &h in exclude {
            if h != 0 {
                list.push(HWND(h as _));
            }
        }
        unsafe {
            let _ = MagSetWindowFilterList(self.mag, MW_FILTERMODE_EXCLUDE, list.len() as i32, list.as_ptr());
        }
    }

    pub fn capture_into(&self, x: i32, y: i32, bgra: &mut Vec<u8>) -> bool {
        let needed = self.w as usize * self.h as usize * 4;
        bgra.resize(needed, 0);
        // Swap the caller's recycled buffer directly into MAG_BUF so the callback writes
        // straight into it with zero heap allocation and zero redundant memset(0).
        MAG_BUF.with_borrow_mut(|buf| std::mem::swap(buf, bgra));
        MAG_WANT.set((self.w, self.h));
        MAG_GOT.set(false);
        let src = RECT { left: x, top: y, right: x + self.w, bottom: y + self.h };
        let ok = unsafe { MagSetWindowSource(self.mag, src).as_bool() } && MAG_GOT.get();
        MAG_WANT.set((0, 0));
        MAG_BUF.with_borrow_mut(|buf| std::mem::swap(buf, bgra));
        ok
    }

    pub fn dims(&self) -> (i32, i32) {
        (self.w, self.h)
    }
}

impl Drop for MagCapture {
    fn drop(&mut self) {
        use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
        unsafe {
            let _ = DestroyWindow(self.host);
            let c = MAG_INIT.get().saturating_sub(1);
            MAG_INIT.set(c);
            if c == 0 {
                let _ = MagUninitialize();
            }
        }
    }
}

/// Reusable GDI capture context that avoids allocating/freeing a full-screen DC & bitmap every frame.
pub struct ScreenCapture {
    w: i32,
    h: i32,
    screen_dc: windows::Win32::Graphics::Gdi::HDC,
    mem_dc: windows::Win32::Graphics::Gdi::HDC,
    bmp: windows::Win32::Graphics::Gdi::HBITMAP,
    old: windows::Win32::Graphics::Gdi::HGDIOBJ,
}

impl ScreenCapture {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        use windows::Win32::Graphics::Gdi::*;
        if w <= 0 || h <= 0 {
            return None;
        }
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return None;
            }
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            let bmp = CreateCompatibleBitmap(screen_dc, w, h);
            let old = SelectObject(mem_dc, bmp.into());
            Some(Self { w, h, screen_dc, mem_dc, bmp, old })
        }
    }

    /// Captures `(x, y, w, h)` into `bgra` (resized only if dimensions changed).
    pub fn capture_into(&self, x: i32, y: i32, bgra: &mut Vec<u8>) -> bool {
        use windows::Win32::Graphics::Gdi::*;
        let needed = self.w as usize * self.h as usize * 4;
        if bgra.len() != needed {
            bgra.resize(needed, 0);
        }
        unsafe {
            if BitBlt(self.mem_dc, 0, 0, self.w, self.h, Some(self.screen_dc), x, y, SRCCOPY).is_err() {
                return false;
            }
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: self.w, biHeight: -self.h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            if GetDIBits(self.mem_dc, self.bmp, 0, self.h as u32, Some(bgra.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS) == 0 {
                return false;
            }
            for px in bgra.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
            true
        }
    }

    pub fn dims(&self) -> (i32, i32) {
        (self.w, self.h)
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        use windows::Win32::Graphics::Gdi::*;
        unsafe {
            SelectObject(self.mem_dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem_dc);
            ReleaseDC(None, self.screen_dc);
        }
    }
}

/// Captures the live screen rectangle `(x, y, w, h)` including open app windows, browsers,
/// videos, and Wallpaper Engine. Callers must enable `WDA_EXCLUDEFROMCAPTURE` on overlay windows
/// so Smooth never captures itself.
pub fn capture_screen(x: i32, y: i32, w: i32, h: i32) -> Option<Pixels> {
    use windows::Win32::Graphics::Gdi::*;
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, w, h);
        let old = SelectObject(mem_dc, bmp.into());
        let ok = BitBlt(mem_dc, 0, 0, w, h, Some(screen_dc), x, y, SRCCOPY).is_ok();
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        let mut got = 0;
        if ok {
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            got = GetDIBits(mem_dc, bmp, 0, h as u32, Some(bgra.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        }
        SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        if !ok || got == 0 {
            return None;
        }
        for px in bgra.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        Some(Pixels { w: w as u32, h: h as u32, bgra })
    }
}

/// Captures the live desktop behind Smooth (`Progman` + Wallpaper Engine DX11 + desktop icons)
/// for the monitor rectangle `(x, y, w, h)` without `WDA_EXCLUDEFROMCAPTURE` or any feedback loop.
/// Returns `None` if `Progman` cannot be read or produces an all-black frame.
pub fn capture_desktop(x: i32, y: i32, w: i32, h: i32) -> Option<Pixels> {
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect};
    const PW_RENDERFULLCONTENT: u32 = 2;
    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: windows::Win32::Foundation::HWND, hdcblt: HDC, nflags: u32) -> windows::core::BOOL;
    }
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let progman = FindWindowW(w!("Progman"), None).ok()?;
        let mut pr = RECT::default();
        GetWindowRect(progman, &mut pr).ok()?;
        let pw = pr.right - pr.left;
        let ph = pr.bottom - pr.top;
        if pw <= 0 || ph <= 0 {
            return None;
        }
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        let bmp = CreateCompatibleBitmap(screen_dc, pw, ph);
        let old = SelectObject(mem_dc, bmp.into());
        let ok = PrintWindow(progman, mem_dc, PW_RENDERFULLCONTENT).as_bool();
        let mut bgra = vec![0u8; pw as usize * ph as usize * 4];
        let mut got = 0;
        if ok {
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: pw, biHeight: -ph, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            got = GetDIBits(mem_dc, bmp, 0, ph as u32, Some(bgra.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        }
        SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        if !ok || got == 0 {
            return None;
        }
        // Reject blank/black captures (e.g. locked session or unavailable DX surface).
        let (pwu, phu) = (pw as usize, ph as usize);
        let mut nonblack = 0usize;
        for sy in [phu / 6, phu / 3, phu / 2, (phu * 2) / 3, (phu * 5) / 6] {
            for sx in [pwu / 6, pwu / 3, pwu / 2, (pwu * 2) / 3, (pwu * 5) / 6] {
                let i = (sy.min(phu - 1) * pwu + sx.min(pwu - 1)) * 4;
                if bgra[i] > 0 || bgra[i + 1] > 0 || bgra[i + 2] > 0 {
                    nonblack += 1;
                }
            }
        }
        if nonblack < 3 {
            return None;
        }
        // Crop to the requested monitor rect (clamped inside Progman's virtual desktop rect).
        let cx = (x - pr.left).clamp(0, (pw - 1).max(0));
        let cy = (y - pr.top).clamp(0, (ph - 1).max(0));
        let cw = w.min(pw - cx).max(1) as usize;
        let ch = h.min(ph - cy).max(1) as usize;
        // Ensure opaque alpha for every pixel so premultiplied composition stays solid.
        if cx == 0 && cy == 0 && cw == pwu && ch == phu {
            for px in bgra.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
            return Some(Pixels { w: pwu as u32, h: phu as u32, bgra });
        }
        let mut cropped = Vec::with_capacity(cw * ch * 4);
        for row in 0..ch {
            let start = ((cy as usize + row) * pwu + cx as usize) * 4;
            let slice = &bgra[start..start + cw * 4];
            for px in slice.as_chunks::<4>().0 {
                cropped.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        Some(Pixels { w: cw as u32, h: ch as u32, bgra: cropped })
    }
}

/// The desktop at `w`×`h`, cropped the way Windows fills the screen.
pub fn pixels(p: &Picture, w: u32, h: u32) -> Pixels {
    let plain = |r: u8, g: u8, b: u8| Pixels { w, h, bgra: [b, g, r, 255].repeat((w * h) as usize) };
    match p {
        Picture::Colour(r, g, b) => plain(*r, *g, *b),
        Picture::File(f) => match image::load(f, w.max(h) * 2) {
            Ok(i) => crop(&i, w, h),
            Err(_) => plain(20, 22, 30),
        },
    }
}
fn crop(i: &Pixels, w: u32, h: u32) -> Pixels {
    let k = (w as f32 / i.w as f32).max(h as f32 / i.h as f32);
    let (sw, sh) = ((w as f32 / k) as u32, (h as f32 / k) as u32);
    let (x, y) = ((i.w - sw.min(i.w)) / 2, (i.h - sh.min(i.h)) / 2);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h {
        let sy = (y + (r as f32 / k) as u32).min(i.h - 1);
        for c in 0..w {
            let sx = (x + (c as f32 / k) as u32).min(i.w - 1);
            let at = ((sy * i.w + sx) * 4) as usize;
            out.extend_from_slice(&i.bgra[at..at + 4]);
        }
    }
    Pixels { w, h, bgra: out }
}

pub fn set(path: &str) -> bool {
    set_on(path, None)
}

pub fn set_on(path: &str, monitor: Option<u32>) -> bool {
    if smooth_core::wallpaper_engine::is_project(path) {
        return crate::wallpaper_engine::set(path, monitor);
    }
    unsafe { desktop().and_then(|d| d.SetWallpaper(PCWSTR::null(), &HSTRING::from(path))).is_ok() }
}

/// All active wallpaper paths (Wallpaper Engine projects when running, plus Windows monitor wallpapers).
pub fn active_all() -> Vec<String> {
    let mut out = crate::wallpaper_engine::active_projects();
    if let Ok(d) = desktop() {
        unsafe {
            if let Ok(n) = d.GetMonitorDevicePathCount() {
                for i in 0..n {
                    let Ok(m) = d.GetMonitorDevicePathAt(i) else { continue };
                    let p = d.GetWallpaper(PCWSTR(m.0)).map(take).unwrap_or_default();
                    CoTaskMemFree(Some(m.0 as _));
                    if !p.is_empty() && std::path::Path::new(&p).is_file() && !out.iter().any(|x| smooth_core::wallpaper_engine::same_path(x, &p)) {
                        out.push(p);
                    }
                }
            }
            if let Ok(p) = d.GetWallpaper(PCWSTR::null()).map(take) {
                if !p.is_empty() && std::path::Path::new(&p).is_file() && !out.iter().any(|x| smooth_core::wallpaper_engine::same_path(x, &p)) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Pictures and Wallpaper Engine projects to choose from, as `(path, label)`.
pub fn choices_named(max_engine: usize, max_windows: usize) -> Vec<(String, String)> {
    let mut out = crate::wallpaper_engine::choices(max_engine);
    for p in choices(max_windows) {
        let label = crate::util::file_stem(&p);
        if !out.iter().any(|(x, _)| smooth_core::wallpaper_engine::same_path(x, &p)) {
            out.push((p, label));
        }
    }
    // Always keep currently active wallpapers present even in very large libraries.
    for p in active_all() {
        if !std::path::Path::new(&p).is_file() || out.iter().any(|(x, _)| smooth_core::wallpaper_engine::same_path(x, &p)) {
            continue;
        }
        let label = if smooth_core::wallpaper_engine::is_project(&p) { crate::wallpaper_engine::title_of(&p).unwrap_or_else(|| crate::util::file_stem(&p)) } else { crate::util::file_stem(&p) };
        out.insert(0, (p, label));
    }
    out
}

/// Pictures to choose from: next to the current one, in Pictures\Wallpapers, and the ones that come with Windows.
pub fn choices(max: usize) -> Vec<String> {
    let mut dirs = vec![];
    if let Picture::File(f) = current(0, 0) {
        dirs.extend(std::path::Path::new(&f).parent().filter(|p| !p.ends_with("Themes")).map(|p| p.to_path_buf()));
    }
    if let Some(h) = std::env::var_os("USERPROFILE") {
        dirs.push(std::path::Path::new(&h).join(r"Pictures\Wallpapers"));
    }
    if let Some(w) = std::env::var_os("WINDIR") {
        let web = std::path::Path::new(&w).join(r"Web\Wallpaper");
        dirs.extend(std::fs::read_dir(web).into_iter().flatten().flatten().map(|d| d.path()));
    }
    let mut out: Vec<String> = vec![];
    for d in dirs {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.path())
            .filter(|p| p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "bmp", "webp", "jxl"].contains(&e.to_string_lossy().to_lowercase().as_str())))
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        v.sort();
        for p in v {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.truncate(max);
    out
}
