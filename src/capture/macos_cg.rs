//! Window-scoped capture: ScreenCaptureKit preferred, CGWindowList fallback.
//!
//! Privacy invariant is enforced here: only an allowlisted frontmost PID is imaged.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

use core_foundation::base::TCFType;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::display::{
    CGDisplay, CGPoint, CGRect, CGSize, kCGNullWindowID, kCGWindowImageBoundsIgnoreFraming,
    kCGWindowImageNominalResolution, kCGWindowListExcludeDesktopElements,
    kCGWindowListOptionIncludingWindow, kCGWindowListOptionOnScreenOnly,
};
use core_graphics::window::{self, CGWindowID};
use image::imageops::FilterType;
use image::{ImageBuffer, ImageFormat, RgbaImage};
use png::{BitDepth, ColorType, Encoder};

use crate::attention::{QuartzRect, ScreenRect};

use super::allowlist::{AllowedApp, is_allowed};
use super::backend::{CaptureError, CaptureFrame, FrontmostApp};
use super::frontmost;
use super::macos_sck::{self, SckError};

const MAX_EDGE: u32 = 1280;

/// Once SCK hard-fails (TCC / API), stick to CG for the process lifetime.
static SCK_DISABLED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub struct MacCaptureBackend {
    pub paused: bool,
}

impl MacCaptureBackend {
    pub fn with_halt_flags(paused: bool) -> Self {
        Self { paused }
    }

    pub fn probe_frontmost(&self) -> Result<Option<FrontmostApp>, CaptureError> {
        let mut front = frontmost::frontmost_app()?;
        // Cheap CGWindowList title peek (no bitmap) so cadence can see file changes.
        if let Some(app) = front.as_mut()
            && let Some(pid) = app.pid.filter(|p| *p > 0)
        {
            app.window_title = window_title_for_pid(pid).or(app.window_title.take());
        }
        Ok(front)
    }

    pub fn capture_frame(&self) -> Result<Option<CaptureFrame>, CaptureError> {
        if self.paused {
            return Err(CaptureError::Halted);
        }
        if !super::permission::screen_recording_granted() {
            return Err(CaptureError::PermissionDenied);
        }
        let Some(front) = self.probe_frontmost()? else {
            return Ok(None);
        };
        let Some(app) = is_allowed(&front.bundle_id) else {
            return Err(CaptureError::NotAllowlisted);
        };
        let Some(pid) = front.pid.filter(|p| *p > 0) else {
            return Err(CaptureError::Unavailable(
                "frontmost app has no process id".into(),
            ));
        };
        self.capture_allowed(app, front, pid)
    }

    /// Image an allowlisted editor by pid even when Sherpa is focused for Ask.
    pub fn capture_pid(&self, pid: i32) -> Result<Option<CaptureFrame>, CaptureError> {
        if self.paused {
            return Err(CaptureError::Halted);
        }
        if !super::permission::screen_recording_granted() {
            return Err(CaptureError::PermissionDenied);
        }
        if pid <= 0 {
            return Ok(None);
        }
        let Some(front) = app_for_pid(pid)? else {
            return Ok(None);
        };
        let Some(app) = is_allowed(&front.bundle_id) else {
            return Err(CaptureError::NotAllowlisted);
        };
        self.capture_allowed(app, front, pid)
    }

    fn capture_allowed(
        &self,
        app: crate::capture::allowlist::AllowedApp,
        front: FrontmostApp,
        pid: i32,
    ) -> Result<Option<CaptureFrame>, CaptureError> {
        if !SCK_DISABLED.load(Ordering::Relaxed) {
            match macos_sck::capture_window_for_pid(pid) {
                Ok(frame) => {
                    return Ok(Some(CaptureFrame {
                        app: app.clone(),
                        window_title: frame.window_title.or(front.window_title),
                        image_bytes: frame.image_png,
                        mime: "image/png",
                        window_bounds: frame.window_bounds,
                    }));
                }
                Err(SckError::Unavailable(_)) => {
                    SCK_DISABLED.store(true, Ordering::Relaxed);
                }
                Err(SckError::Soft(_)) => {
                    // Fall through to CGWindowList for this frame.
                }
            }
        }

        capture_frame_cg(app, front, pid)
    }
}

fn app_for_pid(pid: i32) -> Result<Option<FrontmostApp>, CaptureError> {
    use objc2_app_kit::NSRunningApplication;
    use objc2_foundation::NSString;

    let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else {
        return Ok(None);
    };
    let bundle_id = app
        .bundleIdentifier()
        .map(|s: objc2::rc::Retained<NSString>| s.to_string())
        .filter(|s| !s.is_empty());
    let Some(bundle_id) = bundle_id else {
        return Ok(None);
    };
    let name = app
        .localizedName()
        .map(|s: objc2::rc::Retained<NSString>| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| bundle_id.clone());
    Ok(Some(FrontmostApp {
        bundle_id,
        name,
        window_title: window_title_for_pid(pid),
        pid: Some(pid),
    }))
}

fn capture_frame_cg(
    app: AllowedApp,
    front: FrontmostApp,
    pid: i32,
) -> Result<Option<CaptureFrame>, CaptureError> {
    let (window_id, title, window_bounds) = pick_window_for_pid(pid).ok_or_else(|| {
        CaptureError::Unavailable(format!(
            "no on-screen window for {} (pid {pid})",
            app.display_name
        ))
    })?;

    let cg_image = window::create_image(
        CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(0.0, 0.0)),
        kCGWindowListOptionIncludingWindow | kCGWindowListExcludeDesktopElements,
        window_id,
        kCGWindowImageBoundsIgnoreFraming | kCGWindowImageNominalResolution,
    )
    .ok_or(CaptureError::PermissionDenied)?;

    let width = cg_image.width() as u32;
    let height = cg_image.height() as u32;
    if width == 0 || height == 0 {
        return Err(CaptureError::Unavailable("empty window image".into()));
    }

    let rgba = cg_image_to_rgba(&cg_image, width, height)?;
    let png = encode_downscaled_png(&rgba, width, height)?;

    Ok(Some(CaptureFrame {
        app,
        window_title: title.or(front.window_title),
        image_bytes: png,
        mime: "image/png",
        window_bounds,
    }))
}

/// On-screen window title for a PID without capturing pixels.
pub fn window_title_for_pid(pid: i32) -> Option<String> {
    pick_window_for_pid(pid)
        .and_then(|(_, title, _)| title)
        .filter(|t| !t.trim().is_empty())
}

fn pick_window_for_pid(pid: i32) -> Option<(CGWindowID, Option<String>, Option<ScreenRect>)> {
    let infos = window::copy_window_info(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID,
    )?;

    let mut best: Option<(CGWindowID, Option<String>, Option<ScreenRect>, i64)> = None;
    for item in infos.iter() {
        // Window info entries are CFDictionary objects.
        let dict: CFDictionary = unsafe {
            CFDictionary::wrap_under_get_rule(*item as core_foundation::dictionary::CFDictionaryRef)
        };
        let owner_pid = dict_i64(&dict, "kCGWindowOwnerPID")?;
        if owner_pid != i64::from(pid) {
            continue;
        }
        let window_id = dict_i64(&dict, "kCGWindowNumber")? as CGWindowID;
        let title = dict_string(&dict, "kCGWindowName");
        let bounds = dict_screen_rect(&dict);
        let score = if title.as_ref().is_some_and(|t| !t.is_empty()) {
            1_000_000 + i64::from(window_id)
        } else {
            i64::from(window_id)
        };
        if best.as_ref().is_none_or(|(_, _, _, s)| score > *s) {
            best = Some((window_id, title, bounds, score));
        }
    }
    best.map(|(id, title, bounds, _)| (id, title, bounds))
}

fn dict_i64(dict: &CFDictionary, key: &str) -> Option<i64> {
    let key = CFString::new(key);
    let value = dict.find(key.as_CFTypeRef())?;
    let num: CFNumber =
        unsafe { CFNumber::wrap_under_get_rule(*value as core_foundation::number::CFNumberRef) };
    num.to_i64()
}

fn dict_f64(dict: &CFDictionary, key: &str) -> Option<f64> {
    let key = CFString::new(key);
    let value = dict.find(key.as_CFTypeRef())?;
    let num: CFNumber =
        unsafe { CFNumber::wrap_under_get_rule(*value as core_foundation::number::CFNumberRef) };
    num.to_f64()
}

fn dict_string(dict: &CFDictionary, key: &str) -> Option<String> {
    let key = CFString::new(key);
    let value = dict.find(key.as_CFTypeRef())?;
    let s: CFString =
        unsafe { CFString::wrap_under_get_rule(*value as core_foundation::string::CFStringRef) };
    Some(s.to_string())
}

/// `kCGWindowBounds` is Quartz global space (origin bottom-left of primary). Convert to
/// top-left-origin desktop points so Rune placement / display targeting land correctly.
fn dict_screen_rect(dict: &CFDictionary) -> Option<ScreenRect> {
    let key = CFString::new("kCGWindowBounds");
    let value = dict.find(key.as_CFTypeRef())?;
    let bounds: CFDictionary = unsafe {
        CFDictionary::wrap_under_get_rule(*value as core_foundation::dictionary::CFDictionaryRef)
    };
    let x = dict_f64(&bounds, "X")? as f32;
    let y = dict_f64(&bounds, "Y")? as f32;
    let width = dict_f64(&bounds, "Width")? as f32;
    let height = dict_f64(&bounds, "Height")? as f32;
    let quartz = QuartzRect::new(x, y, width, height)?;
    let main_h = CGDisplay::main().bounds().size.height as f32;
    Some(quartz.to_desktop(main_h))
}

pub(crate) fn cg_image_to_rgba(
    image: &core_graphics::image::CGImage,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, CaptureError> {
    let data = image.data();
    let bytes = data.bytes();
    let stride = image.bytes_per_row();
    let bpp = image.bits_per_pixel() / 8;
    if bpp < 3 {
        return Err(CaptureError::Unavailable(format!(
            "unsupported bits_per_pixel={}",
            image.bits_per_pixel()
        )));
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    for y in 0..height as usize {
        let row = y * stride;
        for x in 0..width as usize {
            let src = row + x * bpp;
            let dst = (y * width as usize + x) * 4;
            if src + 3 >= bytes.len() || dst + 3 >= rgba.len() {
                continue;
            }
            // macOS window images are typically BGRA.
            rgba[dst] = bytes[src + 2];
            rgba[dst + 1] = bytes[src + 1];
            rgba[dst + 2] = bytes[src];
            rgba[dst + 3] = if bpp >= 4 { bytes[src + 3] } else { 255 };
        }
    }
    Ok(rgba)
}

pub(crate) fn encode_downscaled_png(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, CaptureError> {
    let img: RgbaImage = ImageBuffer::from_raw(width, height, rgba.to_vec()).ok_or_else(|| {
        CaptureError::Unavailable("rgba buffer size did not match image dimensions".into())
    })?;

    let max_edge = width.max(height);
    let resized = if max_edge > MAX_EDGE {
        let scale = MAX_EDGE as f32 / max_edge as f32;
        let nw = ((width as f32) * scale).round().max(1.0) as u32;
        let nh = ((height as f32) * scale).round().max(1.0) as u32;
        image::imageops::resize(&img, nw, nh, FilterType::Triangle)
    } else {
        img
    };

    let mut png = Vec::new();
    {
        let mut encoder = Encoder::new(Cursor::new(&mut png), resized.width(), resized.height());
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| CaptureError::Unavailable(e.to_string()))?;
        writer
            .write_image_data(resized.as_raw())
            .map_err(|e| CaptureError::Unavailable(e.to_string()))?;
    }
    if png.is_empty() {
        resized
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .map_err(|e| CaptureError::Unavailable(e.to_string()))?;
    }
    Ok(png)
}
