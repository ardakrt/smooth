//! Pictures in and out of memory: icons, files, bitmaps.
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Premultiplied BGRA.
#[derive(Clone, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}
impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.w, self.h)
    }
}

impl Pixels {
    pub fn rgba(&self) -> Vec<u8> {
        self.bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
    }
    /// Shrink by averaging; used for colour extraction and blurring.
    pub fn shrink(&self, w: u32, h: u32) -> Pixels {
        let (w, h) = (w.clamp(1, self.w.max(1)), h.clamp(1, self.h.max(1)));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            let (y0, y1) = (y * self.h / h, ((y + 1) * self.h / h).max(y * self.h / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * self.w / w, ((x + 1) * self.w / w).max(x * self.w / w + 1));
                let mut s = [0u32; 4];
                for yy in y0..y1 {
                    for p in self.bgra[((yy * self.w + x0) * 4) as usize..((yy * self.w + x1) * 4) as usize].as_chunks::<4>().0 {
                        for i in 0..4 {
                            s[i] += p[i] as u32;
                        }
                    }
                }
                let n = (y1 - y0) * (x1 - x0);
                out.extend(s.map(|v| (v / n) as u8));
            }
        }
        Pixels { w, h, bgra: out }
    }
    /// Three box passes: close to a Gaussian and fast.
    pub fn blur(&mut self, radius: usize) {
        let (w, h) = (self.w as usize, self.h as usize);
        if w == 0 || h == 0 || radius == 0 {
            return;
        }
        let mut tmp = vec![0u8; self.bgra.len()];
        let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, line: usize| {
            for l in 0..lines {
                let at = |i: isize| l * line + (i.clamp(0, n as isize - 1) as usize) * step;
                for c in 0..4 {
                    let r = radius as isize;
                    let mut sum: u32 = (-r..=r).map(|i| src[at(i) + c] as u32).sum();
                    for i in 0..n as isize {
                        dst[at(i) + c] = (sum / (2 * r as u32 + 1)) as u8;
                        sum = sum + src[at(i + r + 1) + c] as u32 - src[at(i - r) + c] as u32;
                    }
                }
            }
        };
        for _ in 0..3 {
            pass(&self.bgra, &mut tmp, w, h, 4, w * 4);
            pass(&tmp, &mut self.bgra, h, w, w * 4, 4);
        }
    }
}

pub(crate) fn wic() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}
/// The most pixels one picture may have, which is half a gigabyte. A file of a few bytes can claim to be any size.
pub(crate) const MOST_PIXELS: usize = 128 << 20;
/// Room for so many pixels, or an error where the program would otherwise end.
fn room(w: u32, h: u32) -> Result<Vec<u8>> {
    let n = w as usize * h as usize;
    let mut b = vec![];
    if n > MOST_PIXELS || b.try_reserve_exact(n * 4).is_err() {
        return Err(E_OUTOFMEMORY.into());
    }
    b.resize(n * 4, 0);
    Ok(b)
}
fn copy_out(f: &IWICImagingFactory, src: &IWICBitmapSource, max: u32) -> Result<Pixels> {
    unsafe {
        let (mut w, mut h) = (0, 0);
        src.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 {
            return Err(E_FAIL.into());
        }
        let mut src = src.clone();
        if max > 0 && w.max(h) > max {
            let k = max as f64 / w.max(h) as f64;
            (w, h) = (((w as f64 * k) as u32).max(1), ((h as f64 * k) as u32).max(1));
            let s = f.CreateBitmapScaler()?;
            s.Initialize(&src, w, h, WICBitmapInterpolationModeFant)?;
            src = s.cast()?;
        }
        let c = f.CreateFormatConverter()?;
        c.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut bgra = room(w, h)?;
        c.CopyPixels(std::ptr::null(), w * 4, &mut bgra)?;
        Ok(Pixels { w, h, bgra })
    }
}
/// Decode a picture file, scaled down so that its longer side is at most `max` (0: as it is).
pub fn load(path: &str, max: u32) -> Result<Pixels> {
    unsafe {
        let f = wic()?;
        let d = f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        // Icon files hold several sizes; take the biggest.
        let mut best: Option<(u32, IWICBitmapFrameDecode)> = None;
        for i in 0..d.GetFrameCount()?.min(16) {
            let fr = d.GetFrame(i)?;
            let (mut w, mut h) = (0, 0);
            fr.GetSize(&mut w, &mut h)?;
            if best.as_ref().is_none_or(|b| w > b.0) {
                best = Some((w, fr));
            }
        }
        let (_, fr) = best.ok_or(Error::from(E_FAIL))?;
        copy_out(&f, &fr.cast()?, max)
    }
}
pub fn decode(bytes: &[u8], max: u32) -> Result<Pixels> {
    unsafe {
        let f = wic()?;
        let s = f.CreateStream()?;
        s.InitializeFromMemory(bytes)?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        copy_out(&f, &d.GetFrame(0)?.cast()?, max)
    }
}
pub fn save_png(path: &std::path::Path, p: &Pixels) -> Result<()> {
    unsafe {
        let f = wic()?;
        let bmp = f.CreateBitmapFromMemory(p.w, p.h, &GUID_WICPixelFormat32bppPBGRA, p.w * 4, &p.bgra)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&bmp, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(&HSTRING::from(path.as_os_str()), GENERIC_WRITE.0)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
        let fr = fr.ok_or(Error::from(E_FAIL))?;
        fr.Initialize(None)?;
        fr.SetSize(p.w, p.h)?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        fr.SetPixelFormat(&mut fmt)?;
        fr.WriteSource(&c, std::ptr::null())?;
        fr.Commit()?;
        e.Commit()
    }
}

/// Pixels of a GDI bitmap. Frees nothing.
pub fn from_hbitmap(b: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut m = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as _)) == 0 || m.bmWidth <= 0 || m.bmHeight == 0 {
            return None;
        }
        let (w, h) = (m.bmWidth, m.bmHeight.abs());
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(bgra.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (n != 0).then_some(Pixels { w: w as u32, h: h as u32, bgra })
    }
}
fn premultiply(p: &mut Pixels) {
    for q in p.bgra.as_chunks_mut::<4>().0 {
        let a = q[3] as u32;
        for c in &mut q[..3] {
            *c = (*c as u32 * a / 255) as u8;
        }
    }
}
/// A mask-only HICON holds the AND plane above the XOR plane. Preserve the
/// inverted pixels as white ink so the tray contrast pass can adapt them.
fn mask_icon(mask: Pixels) -> Option<Pixels> {
    if mask.h < 2 || !mask.h.is_multiple_of(2) {
        return None;
    }
    let (and, xor) = mask.bgra.split_at(mask.bgra.len() / 2);
    let mut bgra = Vec::with_capacity(and.len());
    for (a, x) in and.as_chunks::<4>().0.iter().zip(xor.as_chunks::<4>().0) {
        let ink = x[0];
        let alpha = if a[0] != 0 && ink == 0 { 0 } else { 255 };
        bgra.extend_from_slice(&[ink, ink, ink, alpha]);
    }
    Some(Pixels { w: mask.w, h: mask.h / 2, bgra })
}

/// Ignore blank notification frames, including nearly invisible placeholders.
pub fn tray_ink(p: &Pixels) -> bool {
    let pixels = p.bgra.as_chunks::<4>().0.iter();
    let n = pixels.len();
    n > 0 && pixels.filter(|q| q[3] >= 32).take(n.div_ceil(128)).count() >= n.div_ceil(128)
}

pub fn from_hicon(icon: HICON) -> Option<Pixels> {
    unsafe {
        let mut i = ICONINFO::default();
        GetIconInfo(icon, &mut i).ok()?;
        let color = (!i.hbmColor.is_invalid()).then(|| from_hbitmap(i.hbmColor)).flatten();
        let mask = from_hbitmap(i.hbmMask);
        let _ = DeleteObject(i.hbmColor.into());
        let _ = DeleteObject(i.hbmMask.into());
        if i.hbmColor.is_invalid() {
            return mask_icon(mask?);
        }
        let mut p = color?;
        if p.bgra.as_chunks::<4>().0.iter().all(|q| q[3] == 0) {
            // An old icon without alpha: the mask says what is transparent.
            let m = mask?;
            for (q, m) in p.bgra.as_chunks_mut::<4>().0.iter_mut().zip(m.bgra.as_chunks::<4>().0) {
                q[3] = if m[0] == 0 { 255 } else { 0 };
            }
        }
        premultiply(&mut p);
        Some(p)
    }
}
/// Trim transparent margins, so icons from different sources end up the same size.
pub fn trim(p: Pixels) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    let on = |x: usize, y: usize| p.bgra[(y * w + x) * 4 + 3] > 12;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if on(x, y) {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 {
        return p;
    }
    // Keep it square and centred.
    let s = (x1 - x0).max(y1 - y0);
    if s * 100 >= w.max(h) * 92 {
        return p;
    }
    let (cx, cy) = (x0 + x1, y0 + y1);
    let mut out = vec![0u8; s * s * 4];
    for y in 0..s {
        for x in 0..s {
            let (sx, sy) = ((cx + 2 * x) as isize - s as isize, (cy + 2 * y) as isize - s as isize);
            let (sx, sy) = (sx / 2, sy / 2);
            if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                let i = (sy as usize * w + sx as usize) * 4;
                out[(y * s + x) * 4..][..4].copy_from_slice(&p.bgra[i..i + 4]);
            }
        }
    }
    Pixels { w: s as u32, h: s as u32, bgra: out }
}

/// Flip a monochrome tray icon when its tone clashes with the glass (`dark` = dark glass).
/// Keeps coloured pixels (e.g. notification badges) and filled coloured tiles untouched.
pub fn adapt_tray_contrast(p: &Pixels, dark: bool) -> Pixels {
    let (w, h) = (p.w as usize, p.h as usize);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    let (mut total_w, mut colored_w, mut dark_w, mut light_w) = (0u64, 0u64, 0u64, 0u64);
    for (idx, q) in p.bgra.as_chunks::<4>().0.iter().enumerate() {
        let a = q[3];
        if a < 24 {
            continue;
        }
        let (x, y) = (idx % w, idx / w);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        let au = a as u32;
        let b8 = ((q[0] as u32 * 255 + au / 2) / au).min(255);
        let g8 = ((q[1] as u32 * 255 + au / 2) / au).min(255);
        let r8 = ((q[2] as u32 * 255 + au / 2) / au).min(255);
        let chroma = r8.max(g8).max(b8) - r8.min(g8).min(b8);
        let luma = (77 * r8 + 150 * g8 + 29 * b8) >> 8;
        let wt = a as u64;
        total_w += wt;
        if chroma >= 40 {
            colored_w += wt;
        } else if luma <= 96 {
            dark_w += wt;
        } else if luma >= 180 {
            light_w += wt;
        }
    }
    if total_w == 0 || x1 <= x0 || y1 <= y0 {
        return p.clone();
    }
    let bbox_area = (x1 - x0) as u64 * (y1 - y0) as u64 * 255;
    let bbox_fill = total_w as f64 / bbox_area as f64;
    let colored = colored_w as f64 / total_w as f64;
    let (dominant, opposite) = if dark { (dark_w as f64 / total_w as f64, light_w as f64 / total_w as f64) } else { (light_w as f64 / total_w as f64, dark_w as f64 / total_w as f64) };
    let is_colored_tile = bbox_fill >= 0.70 && (colored + opposite) >= 0.06;
    let should_flip = dominant >= 0.58 && opposite < 0.08 && colored < 0.40 && !is_colored_tile;
    if !should_flip {
        return p.clone();
    }
    let mut bgra = Vec::with_capacity(p.bgra.len());
    for q in p.bgra.as_chunks::<4>().0 {
        let a = q[3];
        if a == 0 {
            bgra.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        let au = a as u32;
        let b8 = ((q[0] as u32 * 255 + au / 2) / au).min(255);
        let g8 = ((q[1] as u32 * 255 + au / 2) / au).min(255);
        let r8 = ((q[2] as u32 * 255 + au / 2) / au).min(255);
        let chroma = r8.max(g8).max(b8) - r8.min(g8).min(b8);
        let t = if chroma <= 24 {
            255u32
        } else if chroma >= 56 {
            0u32
        } else {
            (56 - chroma) * 255 / 32
        };
        for c8 in [b8, g8, r8] {
            let c_inv = 255 - c8;
            let c_new = (c8 * (255 - t) + c_inv * t + 127) / 255;
            let c_pre = ((c_new * au + 127) / 255).min(au) as u8;
            bgra.push(c_pre);
        }
        bgra.push(a);
    }
    Pixels { w: p.w, h: p.h, bgra }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trimming_keeps_the_drawing() {
        let mut p = Pixels { w: 32, h: 32, bgra: vec![0; 32 * 32 * 4] };
        for y in 12..20 {
            for x in 8..24 {
                p.bgra[(y * 32 + x) * 4 + 3] = 255;
            }
        }
        let t = trim(p);
        assert_eq!((t.w, t.h), (16, 16));
        assert_eq!(t.bgra.as_chunks::<4>().0.iter().filter(|q| q[3] == 255).count(), 8 * 16);
    }
    /// A picture of a few bytes that says it is this big, and has nothing in it.
    fn claims(w: u32, h: u32) -> Vec<u8> {
        let crc = |b: &[u8]| !b.iter().fold(!0u32, |c, x| (0..8).fold(c ^ *x as u32, |c, _| if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 }));
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let size = [w.to_be_bytes(), h.to_be_bytes()].concat();
        for (name, data) in [(b"IHDR", [&size[..], &[8, 6, 0, 0, 0]].concat()), (b"IDAT", vec![0x78, 0x9c, 3, 0, 0, 0, 0, 1]), (b"IEND", vec![])] {
            let body = [&name[..], &data[..]].concat();
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(&body);
            out.extend(crc(&body).to_be_bytes());
        }
        out
    }
    #[test]
    fn a_small_file_cannot_ask_for_all_the_memory() {
        std::thread::spawn(|| {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
            assert_eq!(decode(&claims(300, 200), 0).map(|p| (p.w, p.h, p.bgra.len())).unwrap(), (300, 200, 240_000));
            // The first was 1.6 GB, the second more than CopyPixels can be told.
            for (w, h) in [(20_000, 20_000), (34_000, 32_000)] {
                assert!(decode(&claims(w, h), 0).is_err(), "{w}x{h}");
            }
        })
        .join()
        .unwrap();
    }
    #[test]
    fn blur_keeps_brightness() {
        let mut p = Pixels { w: 40, h: 20, bgra: vec![100; 40 * 20 * 4] };
        p.blur(6);
        assert!(p.bgra.iter().all(|v| *v == 100));
        assert_eq!(p.shrink(4, 4).bgra, vec![100; 64]);
    }
    fn canvas(w: u32, h: u32) -> Pixels {
        Pixels { w, h, bgra: vec![0; (w * h * 4) as usize] }
    }
    fn put(p: &mut Pixels, x: u32, y: u32, r: u8, g: u8, b: u8, a: u8) {
        let i = ((y * p.w + x) * 4) as usize;
        let pre = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
        p.bgra[i..i + 4].copy_from_slice(&[pre(b), pre(g), pre(r), a]);
    }
    fn get(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.w + x) * 4) as usize;
        p.bgra[i..i + 4].try_into().unwrap()
    }
    fn cross(r: u8, g: u8, b: u8) -> Pixels {
        let mut p = canvas(16, 16);
        for i in 3..13 {
            for d in 7..9 {
                put(&mut p, i, d, r, g, b, 255);
                put(&mut p, d, i, r, g, b, 255);
            }
        }
        p
    }
    #[test]
    fn white_glyph_inverts_only_on_light_glass() {
        let mut p = cross(255, 255, 255);
        put(&mut p, 3, 7, 255, 255, 255, 128);
        let on_light = adapt_tray_contrast(&p, false);
        let on_dark = adapt_tray_contrast(&p, true);
        assert_eq!(get(&on_light, 7, 7), [0, 0, 0, 255]);
        assert_eq!(get(&on_light, 3, 7), [0, 0, 0, 128]);
        assert_eq!(on_dark, p);
        assert!(on_light.bgra.as_chunks::<4>().0.iter().all(|q| q[0] <= q[3] && q[1] <= q[3] && q[2] <= q[3]));
    }
    #[test]
    fn black_glyph_inverts_only_on_dark_glass() {
        let p = cross(0, 0, 0);
        assert_eq!(get(&adapt_tray_contrast(&p, true), 7, 7), [255, 255, 255, 255]);
        assert_eq!(adapt_tray_contrast(&p, false), p);
    }
    #[test]
    fn monochrome_glyph_with_red_badge_preserves_badge_color() {
        for (base, dark) in [(255u8, false), (0u8, true)] {
            let mut p = cross(base, base, base);
            for y in 11..13 {
                for x in 11..13 {
                    put(&mut p, x, y, 235, 64, 52, 255);
                }
            }
            let out = adapt_tray_contrast(&p, dark);
            let want = 255 - base;
            assert_eq!(get(&out, 7, 7), [want, want, want, 255]);
            assert_eq!(get(&out, 11, 11), [52, 64, 235, 255]);
        }
    }
    #[test]
    fn colored_tile_and_multicolor_icons_stay_untouched() {
        // White rounded-square style tile with a coloured centre.
        let mut white_tile = canvas(16, 16);
        for y in 1..15 {
            for x in 1..15 {
                put(&mut white_tile, x, y, 250, 250, 250, 255);
            }
        }
        for y in 6..10 {
            for x in 6..10 {
                put(&mut white_tile, x, y, 66, 133, 244, 255);
            }
        }
        assert_eq!(adapt_tray_contrast(&white_tile, false), white_tile);
        assert_eq!(adapt_tray_contrast(&white_tile, true), white_tile);

        // Dark tile with white and orange glyph.
        let mut dark_tile = canvas(16, 16);
        for y in 1..15 {
            for x in 1..15 {
                put(&mut dark_tile, x, y, 24, 28, 34, 255);
            }
        }
        for y in 4..12 {
            put(&mut dark_tile, 5, y, 255, 255, 255, 255);
            put(&mut dark_tile, 10, y, 255, 140, 40, 255);
        }
        assert_eq!(adapt_tray_contrast(&dark_tile, false), dark_tile);
        assert_eq!(adapt_tray_contrast(&dark_tile, true), dark_tile);

        // Pure coloured icon.
        let green = cross(46, 204, 113);
        assert_eq!(adapt_tray_contrast(&green, false), green);
        assert_eq!(adapt_tray_contrast(&green, true), green);
    }
}
