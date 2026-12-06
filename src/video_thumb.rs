//! Static video frame thumbnail extraction for Rika using Windows Shell
//! `IShellItemImageFactory` (`SHCreateItemFromParsingName` + `GetImage`),
//! converting the returned `HBITMAP` to PNG bytes with a bounded LRU cache.

use std::collections::HashMap;
use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::core::GUID;

// =========================================================================
// Constants & Win32 / COM Declarations (zero Cargo.toml dependency churn)
// =========================================================================

pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "wmv", "m4v", "flv", "ts", "m2ts", "3gp", "ogv", "mpg",
    "mpeg", "asf", "vob",
];

pub const DEFAULT_THUMB_SIZE: u32 = 256;
pub const MIN_THUMB_SIZE: u32 = 64;
pub const MAX_THUMB_SIZE: u32 = 512;

const MAX_CACHE_ENTRIES: usize = 256;
const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024; // 32 MiB cap
const MAX_BITMAP_DIM: u32 = 4096;

/// `MIDL_INTERFACE("bcc18b79-ba16-442f-80c4-8a59c30c463b")`
const IID_ISHELL_ITEM_IMAGE_FACTORY: GUID = GUID {
    data1: 0xBCC1_8B79,
    data2: 0xBA16,
    data3: 0x442F,
    data4: [0x80, 0xC4, 0x8A, 0x59, 0xC3, 0x0C, 0x46, 0x3B],
};

const SIIGBF_RESIZETOFIT: i32 = 0x0;
const SIIGBF_BIGGERSIZEOK: i32 = 0x1;
const SIIGBF_THUMBNAILONLY: i32 = 0x8;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHCreateItemFromParsingName(
        psz_path: *const u16,
        pbc: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> i32;
}

// =========================================================================
// RAII Win32 / COM Guards (zero handle or COM leaks)
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ComInitState {
    Initialized,
    ChangedMode,
    Failed,
}

struct ComGuard {
    initialized: bool,
}

impl ComGuard {
    fn init_sta() -> (Self, ComInitState) {
        let hr = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        if hr >= 0 {
            (Self { initialized: true }, ComInitState::Initialized)
        } else if hr == RPC_E_CHANGED_MODE {
            (Self { initialized: false }, ComInitState::ChangedMode)
        } else {
            (Self { initialized: false }, ComInitState::Failed)
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

#[repr(C)]
struct ComObject {
    vtable: *const *const c_void,
}

struct ComReleaseGuard(*mut ComObject);

impl Drop for ComReleaseGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let release: unsafe extern "system" fn(*mut ComObject) -> u32 =
                    std::mem::transmute(*(*self.0).vtable.add(2));
                release(self.0);
            }
        }
    }
}

struct GdiObjectGuard(HGDIOBJ);

impl Drop for GdiObjectGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0);
            }
        }
    }
}

struct ScreenDcGuard(HDC);

impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ReleaseDC(std::ptr::null_mut(), self.0);
            }
        }
    }
}

struct CompatDcGuard(HDC);

impl Drop for CompatDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
}

// =========================================================================
// Extension, Size & Path Security Helpers
// =========================================================================

/// Reason a candidate path was rejected for video thumbnail extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbPathError {
    /// Empty or contains NUL bytes (HTTP 400).
    BadRequest,
    /// Disallowed path (UNC/network, traversal, non-video ext, or Rika config dir) (HTTP 403).
    Forbidden,
    /// Valid local video path syntax, but file does not exist or is not a regular file (HTTP 404).
    NotFound,
}

/// Returns `true` if `ext` (with or without leading dot, any ASCII case) is a supported video extension.
pub fn is_video_extension(ext: &str) -> bool {
    let clean = ext.trim().trim_start_matches('.');
    if clean.is_empty() {
        return false;
    }
    VIDEO_EXTENSIONS
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(clean))
}

fn has_video_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(is_video_extension)
}

/// Clamps a requested thumbnail dimension to `64..=512`.
pub fn clamp_thumb_size(requested: u32) -> u32 {
    requested.clamp(MIN_THUMB_SIZE, MAX_THUMB_SIZE)
}

/// Rounds a clamped thumbnail dimension to a bounded cache bucket (`64`, `128`, `256`, or `512`).
fn thumb_size_bucket(clamped: u32) -> u32 {
    if clamped <= 64 {
        64
    } else if clamped <= 128 {
        128
    } else if clamped <= 256 {
        256
    } else {
        512
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Strips `\\?\` ONLY when it wraps a local drive path (`\\?\C:\...`).
/// Returns `None` for UNC paths (`\\server\...`, `//server/...`, `\\?\UNC\...`) and device paths (`\\.\...`).
fn strip_local_verbatim_only(raw: &str) -> Option<&str> {
    if raw
        .as_bytes()
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(br"\\?\UNC\"))
    {
        return None;
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
            return Some(rest);
        }
        return None;
    }
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return None;
    }
    Some(raw)
}

fn is_local_drive_lexically(path: &str) -> bool {
    let Some(stripped) = strip_local_verbatim_only(path) else {
        return false;
    };
    let b = stripped.as_bytes();
    if !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
    {
        return false;
    }
    // Reject NTFS alternate data streams (e.g. `C:\dir\secret.txt:fake.mp4`) and stray colons.
    !stripped[2..].contains(':')
}

fn is_local_drive_canon(canon: &Path) -> bool {
    let s = canon.to_string_lossy();
    is_local_drive_lexically(&s)
}

fn strip_verbatim_for_shell(canon: &Path) -> String {
    let s = canon.to_string_lossy();
    if let Some(rest) = strip_local_verbatim_only(&s) {
        rest.to_string()
    } else {
        s.into_owned()
    }
}

/// Validates `raw` for safe local video thumbnail extraction and returns its canonical path.
///
/// Security guarantees:
/// - Rejects empty / whitespace / NUL-containing paths (`BadRequest`)
/// - Strictly rejects UNC/network/device paths, relative paths, `..` traversal, NTFS ADS,
///   virtual Rika paths (`__*`), and non-video extensions BEFORE touching the filesystem
///   (preventing SMB/NTLM credential leaks over custom protocol requests)
/// - Verifies the canonical target exists, is a regular file, still resolves to a local drive
///   with a video extension (blocking symlinks to UNC shares or non-video files), and is NOT
///   inside Rika's config directory.
pub fn validate_video_thumb_path(
    raw: &str,
    active_dirs: Option<&[PathBuf]>,
) -> Result<PathBuf, ThumbPathError> {
    if raw.contains('\0') {
        return Err(ThumbPathError::BadRequest);
    }
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return Err(ThumbPathError::BadRequest);
    }
    if trimmed.starts_with("__") {
        return Err(ThumbPathError::Forbidden);
    }
    if !is_local_drive_lexically(trimmed) {
        return Err(ThumbPathError::Forbidden);
    }
    let candidate = Path::new(trimmed);
    if candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(ThumbPathError::Forbidden);
    }
    if !has_video_extension(candidate) {
        return Err(ThumbPathError::Forbidden);
    }

    let canon = std::fs::canonicalize(candidate).map_err(|_| ThumbPathError::NotFound)?;

    // Re-verify post-canonicalization to defeat symlinks/junctions pointing to UNC or non-video files.
    if !is_local_drive_canon(&canon) || !has_video_extension(&canon) {
        return Err(ThumbPathError::Forbidden);
    }

    // Never serve anything inside Rika's own config directory.
    if let Ok(cfg_dir_canon) = std::fs::canonicalize(crate::config::config_dir())
        && canon.starts_with(&cfg_dir_canon)
    {
        return Err(ThumbPathError::Forbidden);
    }

    // Check allowed location: inside an actively browsed local directory or valid local drive.
    let in_active_dir = active_dirs
        .map(|dirs| dirs.iter().any(|d| canon.starts_with(d)))
        .unwrap_or(false);
    if !in_active_dir && !is_local_drive_canon(&canon) {
        return Err(ThumbPathError::Forbidden);
    }

    let meta = std::fs::metadata(&canon).map_err(|_| ThumbPathError::NotFound)?;
    if !meta.is_file() {
        return Err(ThumbPathError::NotFound);
    }

    Ok(canon)
}

/// Returns `true` if `path` is a safe, existing local video file allowed for thumbnail extraction.
#[allow(dead_code)]
pub fn is_safe_video_thumb_path(path: &str) -> bool {
    validate_video_thumb_path(path, None).is_ok()
}

// =========================================================================
// Bounded LRU In-Memory Thumbnail Cache
// =========================================================================

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ThumbCacheKey {
    canon_path_lower: String,
    mtime_ms: u128,
    file_size: u64,
    size_bucket: u32,
}

struct CacheEntry {
    data: Option<Vec<u8>>,
    bytes: usize,
    last_used: u64,
}

struct BoundedThumbCache {
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    clock: u64,
    entries: HashMap<ThumbCacheKey, CacheEntry>,
}

impl BoundedThumbCache {
    fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries,
            max_bytes,
            total_bytes: 0,
            clock: 0,
            entries: HashMap::new(),
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.wrapping_add(1);
        self.clock
    }

    fn get(&mut self, key: &ThumbCacheKey) -> Option<Option<Vec<u8>>> {
        let tick = self.next_tick();
        let entry = self.entries.get_mut(key)?;
        entry.last_used = tick;
        Some(entry.data.clone())
    }

    fn insert(&mut self, key: ThumbCacheKey, value: Option<Vec<u8>>) {
        let new_bytes = value.as_ref().map_or(0, Vec::len);
        if new_bytes > self.max_bytes || self.max_entries == 0 {
            return;
        }

        if let Some(old) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes);
        }

        while self.entries.len() >= self.max_entries
            || self.total_bytes.saturating_add(new_bytes) > self.max_bytes
        {
            let Some(victim_key) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim_key) {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }

        let tick = self.next_tick();
        self.total_bytes = self.total_bytes.saturating_add(new_bytes);
        self.entries.insert(
            key,
            CacheEntry {
                data: value,
                bytes: new_bytes,
                last_used: tick,
            },
        );
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

static VIDEO_THUMB_CACHE: OnceLock<Mutex<BoundedThumbCache>> = OnceLock::new();

fn thumb_cache() -> &'static Mutex<BoundedThumbCache> {
    VIDEO_THUMB_CACHE
        .get_or_init(|| Mutex::new(BoundedThumbCache::new(MAX_CACHE_ENTRIES, MAX_CACHE_BYTES)))
}

// =========================================================================
// Pixel Conversion, Aspect-Preserving Downscale & PNG Encoding
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PixelFormat {
    Rgb,
    Rgba,
}

fn fit_dimensions(src_w: u32, src_h: u32, max_dim: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_dim == 0 {
        return (src_w, src_h);
    }
    if src_w <= max_dim && src_h <= max_dim {
        return (src_w, src_h);
    }
    let scale = (max_dim as f64 / src_w as f64).min(max_dim as f64 / src_h as f64);
    let dst_w = ((src_w as f64 * scale).round() as u32).clamp(1, max_dim);
    let dst_h = ((src_h as f64 * scale).round() as u32).clamp(1, max_dim);
    (dst_w, dst_h)
}

/// Converts 32-bit Windows DIB BGRA scanlines into RGB or straight RGBA.
///
/// Many Windows video thumbnail handlers return 32-bit `BI_RGB` bitmaps whose alpha byte is
/// zeroed (`0x00RRGGBB`) or opaque (`0xFFRRGGBB`). Valid premultiplied alpha is un-premultiplied
/// to straight RGBA; XRGB/opaque/invalid-alpha bitmaps are emitted cleanly as opaque RGB.
fn bgra_to_pixels(bgra: &[u8]) -> (PixelFormat, Vec<u8>) {
    let mut all_alpha_zero = true;
    let mut all_alpha_opaque = true;
    let mut has_invalid_premul = false;

    for px in bgra.chunks_exact(4) {
        let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
        if a != 0 {
            all_alpha_zero = false;
        }
        if a != 255 {
            all_alpha_opaque = false;
        }
        if r > a || g > a || b > a {
            has_invalid_premul = true;
        }
    }

    if all_alpha_zero || all_alpha_opaque || has_invalid_premul {
        let mut rgb = Vec::with_capacity((bgra.len() / 4) * 3);
        for px in bgra.chunks_exact(4) {
            rgb.push(px[2]);
            rgb.push(px[1]);
            rgb.push(px[0]);
        }
        return (PixelFormat::Rgb, rgb);
    }

    let mut rgba = Vec::with_capacity(bgra.len());
    for px in bgra.chunks_exact(4) {
        let (b, g, r, a) = (px[0], px[1], px[2], px[3]);
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(&[r, g, b, 255]);
        } else {
            let a32 = a as u32;
            let unpremul = |c: u8| -> u8 { ((c as u32 * 255 + a32 / 2) / a32).min(255) as u8 };
            rgba.extend_from_slice(&[unpremul(r), unpremul(g), unpremul(b), a]);
        }
    }
    (PixelFormat::Rgba, rgba)
}

fn downscale_area(
    format: PixelFormat,
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    if src_w == dst_w && src_h == dst_h {
        return src.to_vec();
    }

    match format {
        PixelFormat::Rgb => {
            let mut dst = vec![0u8; (dst_w as usize) * (dst_h as usize) * 3];
            for dy in 0..dst_h {
                let y0 = ((dy as u64 * src_h as u64) / dst_h as u64) as u32;
                let y1 = (((dy as u64 + 1) * src_h as u64).div_ceil(dst_h as u64) as u32)
                    .max(y0 + 1)
                    .min(src_h);
                for dx in 0..dst_w {
                    let x0 = ((dx as u64 * src_w as u64) / dst_w as u64) as u32;
                    let x1 = (((dx as u64 + 1) * src_w as u64).div_ceil(dst_w as u64) as u32)
                        .max(x0 + 1)
                        .min(src_w);
                    let (mut sr, mut sg, mut sb, mut count) = (0u64, 0u64, 0u64, 0u64);
                    for sy in y0..y1 {
                        let row = (sy as usize) * (src_w as usize) * 3;
                        for sx in x0..x1 {
                            let idx = row + (sx as usize) * 3;
                            sr += src[idx] as u64;
                            sg += src[idx + 1] as u64;
                            sb += src[idx + 2] as u64;
                            count += 1;
                        }
                    }
                    let out = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 3;
                    if count > 0 {
                        dst[out] = ((sr + count / 2) / count).min(255) as u8;
                        dst[out + 1] = ((sg + count / 2) / count).min(255) as u8;
                        dst[out + 2] = ((sb + count / 2) / count).min(255) as u8;
                    }
                }
            }
            dst
        }
        PixelFormat::Rgba => {
            let mut dst = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
            for dy in 0..dst_h {
                let y0 = ((dy as u64 * src_h as u64) / dst_h as u64) as u32;
                let y1 = (((dy as u64 + 1) * src_h as u64).div_ceil(dst_h as u64) as u32)
                    .max(y0 + 1)
                    .min(src_h);
                for dx in 0..dst_w {
                    let x0 = ((dx as u64 * src_w as u64) / dst_w as u64) as u32;
                    let x1 = (((dx as u64 + 1) * src_w as u64).div_ceil(dst_w as u64) as u32)
                        .max(x0 + 1)
                        .min(src_w);
                    let (mut pr, mut pg, mut pb, mut sa, mut count) =
                        (0u64, 0u64, 0u64, 0u64, 0u64);
                    for sy in y0..y1 {
                        let row = (sy as usize) * (src_w as usize) * 4;
                        for sx in x0..x1 {
                            let idx = row + (sx as usize) * 4;
                            let a = src[idx + 3] as u64;
                            pr += src[idx] as u64 * a;
                            pg += src[idx + 1] as u64 * a;
                            pb += src[idx + 2] as u64 * a;
                            sa += a;
                            count += 1;
                        }
                    }
                    let out = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
                    if count > 0 && sa > 0 {
                        dst[out] = ((pr + sa / 2) / sa).min(255) as u8;
                        dst[out + 1] = ((pg + sa / 2) / sa).min(255) as u8;
                        dst[out + 2] = ((pb + sa / 2) / sa).min(255) as u8;
                        dst[out + 3] = ((sa + count / 2) / count).min(255) as u8;
                    }
                }
            }
            dst
        }
    }
}

fn encode_png(format: PixelFormat, pixels: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(8192);
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(match format {
            PixelFormat::Rgb => png::ColorType::Rgb,
            PixelFormat::Rgba => png::ColorType::Rgba,
        });
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(pixels).ok()?;
    }
    Some(out)
}

fn hbitmap_to_png(hbm: HBITMAP, max_dim: u32) -> Option<Vec<u8>> {
    if hbm.is_null() {
        return None;
    }

    let mut bm: BITMAP = unsafe { std::mem::zeroed() };
    let got = unsafe {
        GetObjectW(
            hbm as HGDIOBJ,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bm as *mut BITMAP as *mut c_void,
        )
    };
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight == 0 {
        return None;
    }

    let src_w = bm.bmWidth as u32;
    let src_h = bm.bmHeight.unsigned_abs();
    if src_w == 0 || src_h == 0 || src_w > MAX_BITMAP_DIM || src_h > MAX_BITMAP_DIM {
        return None;
    }

    let screen_dc = ScreenDcGuard(unsafe { GetDC(std::ptr::null_mut()) });
    if screen_dc.0.is_null() {
        return None;
    }
    let mem_dc = CompatDcGuard(unsafe { CreateCompatibleDC(screen_dc.0) });
    if mem_dc.0.is_null() {
        return None;
    }

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: src_w as i32,
            biHeight: -(src_h as i32), // Top-down scanlines regardless of source DIB orientation
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [unsafe { std::mem::zeroed() }; 1],
    };

    let byte_len = (src_w as usize).checked_mul(src_h as usize)?.checked_mul(4)?;
    let mut bgra = vec![0u8; byte_len];
    let lines = unsafe {
        GetDIBits(
            mem_dc.0,
            hbm,
            0,
            src_h,
            bgra.as_mut_ptr() as *mut c_void,
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        return None;
    }

    let (format, pixels) = bgra_to_pixels(&bgra);
    let (dst_w, dst_h) = fit_dimensions(src_w, src_h, max_dim);
    if (dst_w, dst_h) != (src_w, src_h) {
        let resized = downscale_area(format, &pixels, src_w, src_h, dst_w, dst_h);
        encode_png(format, &resized, dst_w, dst_h)
    } else {
        encode_png(format, &pixels, src_w, src_h)
    }
}

// =========================================================================
// Windows Shell IShellItemImageFactory Extraction
// =========================================================================

fn extract_video_hbitmap_on_sta(shell_path: &str, target_size: u32) -> Option<GdiObjectGuard> {
    let path_w = to_wide_null(shell_path);
    let mut factory_ptr: *mut c_void = std::ptr::null_mut();
    let hr = unsafe {
        SHCreateItemFromParsingName(
            path_w.as_ptr(),
            std::ptr::null_mut(),
            &IID_ISHELL_ITEM_IMAGE_FACTORY,
            &mut factory_ptr,
        )
    };
    if hr < 0 || factory_ptr.is_null() {
        return None;
    }
    let factory = ComReleaseGuard(factory_ptr as *mut ComObject);

    let get_image: unsafe extern "system" fn(*mut ComObject, SIZE, i32, *mut HBITMAP) -> i32 =
        unsafe { std::mem::transmute(*(*factory.0).vtable.add(3)) };

    let requested = SIZE {
        cx: target_size as i32,
        cy: target_size as i32,
    };

    // 1. Primary: thumbnail-only with larger cached bitmap allowed (avoids redundant shell scaling)
    let mut hbm: HBITMAP = std::ptr::null_mut();
    let hr1 = unsafe {
        get_image(
            factory.0,
            requested,
            SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            &mut hbm,
        )
    };
    if hr1 >= 0 && !hbm.is_null() {
        return Some(GdiObjectGuard(hbm as HGDIOBJ));
    }

    // 2. Fallback: thumbnail-only with resize-to-fit (some providers reject BIGGERSIZEOK)
    hbm = std::ptr::null_mut();
    let hr2 = unsafe {
        get_image(
            factory.0,
            requested,
            SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT,
            &mut hbm,
        )
    };
    if hr2 >= 0 && !hbm.is_null() {
        return Some(GdiObjectGuard(hbm as HGDIOBJ));
    }

    None
}

fn extract_video_thumb_png_uncached(shell_path: &str, target_size: u32) -> Option<Vec<u8>> {
    let (_com_guard, state) = ComGuard::init_sta();
    match state {
        ComInitState::Initialized => {
            let hbm_guard = extract_video_hbitmap_on_sta(shell_path, target_size)?;
            hbitmap_to_png(hbm_guard.0 as HBITMAP, target_size)
        }
        ComInitState::ChangedMode => {
            // Caller thread is MTA; Shell thumbnail handlers often require an STA apartment.
            let path_owned = shell_path.to_string();
            std::thread::Builder::new()
                .name("rika-video-thumb-sta".into())
                .spawn(move || {
                    let (_guard, st) = ComGuard::init_sta();
                    if st != ComInitState::Initialized {
                        return None;
                    }
                    let hbm_guard = extract_video_hbitmap_on_sta(&path_owned, target_size)?;
                    hbitmap_to_png(hbm_guard.0 as HBITMAP, target_size)
                })
                .ok()?
                .join()
                .ok()
                .flatten()
        }
        ComInitState::Failed => None,
    }
}

/// Extracts a static video frame thumbnail as PNG bytes for an already-validated canonical local path,
/// backed by a bounded LRU in-memory cache keyed by canonical path + mtime + file size + size bucket.
pub fn get_video_thumb_png_canonical(canon_path: &Path, requested_size: u32) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(canon_path).ok()?;
    if !meta.is_file() {
        return None;
    }

    let clamped = clamp_thumb_size(requested_size);
    let bucket = thumb_size_bucket(clamped);
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let file_size = meta.len();

    // Shell APIs (`SHCreateItemFromParsingName`) reject `\\?\` verbatim prefixes on standard paths.
    let shell_path = strip_verbatim_for_shell(canon_path);
    let cache_key = ThumbCacheKey {
        canon_path_lower: shell_path.to_lowercase(),
        mtime_ms,
        file_size,
        size_bucket: bucket,
    };

    if let Ok(mut guard) = thumb_cache().lock()
        && let Some(cached) = guard.get(&cache_key)
    {
        return cached;
    }

    let png_opt = extract_video_thumb_png_uncached(&shell_path, bucket);

    if let Ok(mut guard) = thumb_cache().lock() {
        guard.insert(cache_key, png_opt.clone());
    }

    png_opt
}

/// Validates `file_path` and extracts a static video frame thumbnail as PNG bytes.
#[allow(dead_code)]
pub fn get_video_thumb_png(file_path: &str, requested_size: u32) -> Option<Vec<u8>> {
    let canon = validate_video_thumb_path(file_path, None).ok()?;
    get_video_thumb_png_canonical(&canon, requested_size)
}

// =========================================================================
// Unit Tests
// =========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_video_extension_allowlist() {
        for ext in [
            "mp4", "MP4", ".mkv", "webm", "mov", "avi", "wmv", "m4v", "flv", "ts", "m2ts", "3gp",
            "ogv", "mpg", "mpeg", "asf", "vob", " .WebM ",
        ] {
            assert!(is_video_extension(ext), "expected video extension: {ext}");
        }

        for non_video in [
            "", ".", "png", "jpg", "jpeg", "gif", "mp3", "flac", "wav", "txt", "rs", "exe", "ini",
            "json", "zip", "mp4.txt", "pdf",
        ] {
            assert!(
                !is_video_extension(non_video),
                "expected non-video extension: {non_video}"
            );
        }
    }

    #[test]
    fn test_size_clamping_and_bucketing() {
        assert_eq!(clamp_thumb_size(0), 64);
        assert_eq!(clamp_thumb_size(32), 64);
        assert_eq!(clamp_thumb_size(64), 64);
        assert_eq!(clamp_thumb_size(256), 256);
        assert_eq!(clamp_thumb_size(512), 512);
        assert_eq!(clamp_thumb_size(4096), 512);

        assert_eq!(thumb_size_bucket(64), 64);
        assert_eq!(thumb_size_bucket(96), 128);
        assert_eq!(thumb_size_bucket(128), 128);
        assert_eq!(thumb_size_bucket(200), 256);
        assert_eq!(thumb_size_bucket(256), 256);
        assert_eq!(thumb_size_bucket(300), 512);
        assert_eq!(thumb_size_bucket(512), 512);
    }

    #[test]
    fn test_path_security_rejections_and_local_acceptance() {
        // Empty / whitespace / NUL -> BadRequest
        assert_eq!(validate_video_thumb_path("", None), Err(ThumbPathError::BadRequest));
        assert_eq!(validate_video_thumb_path("   ", None), Err(ThumbPathError::BadRequest));
        assert_eq!(
            validate_video_thumb_path("C:\\Videos\\clip\0.mp4", None),
            Err(ThumbPathError::BadRequest)
        );
        assert!(!is_safe_video_thumb_path(""));
        assert!(!is_safe_video_thumb_path("C:\\Videos\\clip\0.mp4"));

        // UNC / network / device paths -> Forbidden (never hits filesystem/SMB)
        for bad in [
            r"\\evil-server\share\clip.mp4",
            "//evil-server/share/clip.mp4",
            r"\\?\UNC\evil-server\share\clip.mp4",
            r"\\.\C:\Videos\clip.mp4",
            r"\Windows\clip.mp4",
            "/etc/clip.mp4",
            "__PC__",
            "__GDRIVE__/root/clip.mp4",
            "__TRASH__::123",
        ] {
            assert_eq!(
                validate_video_thumb_path(bad, None),
                Err(ThumbPathError::Forbidden),
                "must reject {bad}"
            );
            assert!(!is_safe_video_thumb_path(bad));
        }

        // Relative / traversal / NTFS ADS / non-ASCII relative -> Forbidden (and never panics on UTF-8)
        for bad in [
            "clip.mp4",
            "aВидео.mp4",
            r".\clip.mp4",
            r"..\clip.mp4",
            r"C:\Videos\..\secret.mp4",
            r"C:clip.mp4",
            r"C:\Videos\secret.txt:fake.mp4",
        ] {
            assert_eq!(
                validate_video_thumb_path(bad, None),
                Err(ThumbPathError::Forbidden),
                "must reject traversal/invalid path {bad}"
            );
            assert!(!is_safe_video_thumb_path(bad));
        }

        // Non-video extensions -> Forbidden
        for bad in [
            r"C:\Windows\win.ini",
            r"C:\Windows\System32\notepad.exe",
            r"C:\Users\photo.png",
            r"C:\Users\no_extension",
            r"C:\Users\.mp4",
        ] {
            assert_eq!(
                validate_video_thumb_path(bad, None),
                Err(ThumbPathError::Forbidden),
                "must reject non-video {bad}"
            );
            assert!(!is_safe_video_thumb_path(bad));
        }

        // Valid local video syntax, missing file -> NotFound (and is_safe_video_thumb_path = false)
        let missing = std::env::temp_dir().join(format!(
            "rika_missing_video_{}.mp4",
            std::process::id()
        ));
        let missing_s = missing.to_string_lossy().into_owned();
        assert_eq!(
            validate_video_thumb_path(&missing_s, None),
            Err(ThumbPathError::NotFound)
        );
        assert!(!is_safe_video_thumb_path(&missing_s));

        // Existing local temp .mp4 file -> Accepted; directory named .mp4 -> NotFound
        let base = std::env::temp_dir().join(format!("rika_vthumb_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let fake_dir = base.join("folder.mp4");
        std::fs::create_dir_all(&fake_dir).unwrap();
        assert_eq!(
            validate_video_thumb_path(&fake_dir.to_string_lossy(), None),
            Err(ThumbPathError::NotFound)
        );
        assert!(!is_safe_video_thumb_path(&fake_dir.to_string_lossy()));

        let dummy_video = base.join("sample.mp4");
        std::fs::write(&dummy_video, b"not-a-real-mp4").unwrap();
        assert!(is_safe_video_thumb_path(&dummy_video.to_string_lossy()));
        assert!(validate_video_thumb_path(&dummy_video.to_string_lossy(), None).is_ok());

        // Corrupt/unparseable dummy .mp4 must cleanly return None (no panic, no handle leak)
        assert!(get_video_thumb_png(&dummy_video.to_string_lossy(), 256).is_none());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_bounded_lru_cache_eviction_by_entries_and_bytes() {
        let mut cache = BoundedThumbCache::new(3, 10);
        let mk = |name: &str| ThumbCacheKey {
            canon_path_lower: name.to_string(),
            mtime_ms: 1000,
            file_size: 42,
            size_bucket: 256,
        };

        cache.insert(mk("a.mp4"), Some(vec![1, 2, 3, 4])); // 4 bytes
        cache.insert(mk("b.mp4"), Some(vec![5, 6, 7, 8])); // 8 bytes
        // Touch a.mp4 so b.mp4 becomes LRU
        assert_eq!(cache.get(&mk("a.mp4")), Some(Some(vec![1, 2, 3, 4])));

        // Inserting 4 more bytes exceeds 10-byte limit -> evicts LRU ("b.mp4")
        cache.insert(mk("c.mp4"), Some(vec![9, 10, 11, 12]));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 8);
        assert_eq!(cache.get(&mk("b.mp4")), None);
        assert_eq!(cache.get(&mk("a.mp4")), Some(Some(vec![1, 2, 3, 4])));
        assert_eq!(cache.get(&mk("c.mp4")), Some(Some(vec![9, 10, 11, 12])));

        // Negative cache entry (`None`) uses 0 bytes and still obeys entry count cap
        cache.insert(mk("d.mp4"), None);
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&mk("d.mp4")), Some(None));

        // 4th entry evicts oldest entry ("a.mp4" was touched before "c.mp4" and "d.mp4")
        cache.insert(mk("e.mp4"), None);
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&mk("a.mp4")), None);
    }

    #[test]
    fn test_bgra_conversion_downscale_and_png_encoding() {
        // 1. All-zero alpha (Windows XRGB video frame) -> opaque RGB PNG
        let xrgb_bgra = vec![
            10, 20, 30, 0, // pixel (0,0): R=30, G=20, B=10
            40, 50, 60, 0, // pixel (1,0): R=60, G=50, B=40
            70, 80, 90, 0, // pixel (0,1): R=90, G=80, B=70
            100, 110, 120, 0, // pixel (1,1): R=120, G=110, B=100
        ];
        let (fmt, pixels) = bgra_to_pixels(&xrgb_bgra);
        assert_eq!(fmt, PixelFormat::Rgb);
        assert_eq!(pixels, vec![30, 20, 10, 60, 50, 40, 90, 80, 70, 120, 110, 100]);

        let down = downscale_area(fmt, &pixels, 2, 2, 1, 1);
        assert_eq!(down, vec![75, 65, 55]);

        let png_bytes = encode_png(fmt, &pixels, 2, 2).expect("PNG encode must succeed");
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoder = png::Decoder::new(png_bytes.as_slice());
        let reader = decoder.read_info().expect("PNG header must decode");
        assert_eq!(reader.info().width, 2);
        assert_eq!(reader.info().height, 2);
        assert_eq!(reader.info().color_type, png::ColorType::Rgb);

        // 2. Premultiplied BGRA with transparent corner -> straight RGBA PNG
        let premul = vec![
            0, 0, 0, 0, // transparent
            64, 32, 128, 128, // 50% alpha premultiplied -> R~255, G~64, B~128
        ];
        let (fmt2, px2) = bgra_to_pixels(&premul);
        assert_eq!(fmt2, PixelFormat::Rgba);
        assert_eq!(&px2[0..4], &[0, 0, 0, 0]);
        assert_eq!(px2[4], 255);
        assert!((px2[5] as i32 - 64).abs() <= 1);
        assert!((px2[6] as i32 - 128).abs() <= 1);
        assert_eq!(px2[7], 128);

        // 3. Aspect-preserving fit_dimensions
        assert_eq!(fit_dimensions(1920, 1080, 256), (256, 144));
        assert_eq!(fit_dimensions(1080, 1920, 256), (144, 256));
        assert_eq!(fit_dimensions(160, 90, 256), (160, 90));
    }
}
