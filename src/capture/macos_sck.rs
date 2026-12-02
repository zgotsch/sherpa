//! Prefer ScreenCaptureKit for allowlisted window snapshots (macOS 14+).
//!
//! Uses `objc2-screen-capture-kit` (no Swift/Metal bridge). CGWindowList remains
//! the caller’s fallback when SCK is denied, times out, or cannot see the window.

use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use core_graphics::display::CGDisplay;
use foreign_types::ForeignType;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_graphics::CGImage as ObjcCGImage;
use objc2_foundation::NSError;
use objc2_screen_capture_kit::{
    SCContentFilter, SCScreenshotManager, SCShareableContent, SCStreamConfiguration, SCWindow,
};

use crate::attention::{QuartzRect, ScreenRect};

use super::macos_cg::{cg_image_to_rgba, encode_downscaled_png};

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(3);
/// Packed little-endian BGRA8888 (`'BGRA'`).
const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

#[derive(Debug)]
pub enum SckError {
    /// Sticky: prefer skipping SCK on later frames (TCC / API hard failure).
    Unavailable(String),
    /// Soft: fall back to CG for this frame only.
    Soft(String),
}

impl std::fmt::Display for SckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(msg) | Self::Soft(msg) => f.write_str(msg),
        }
    }
}

pub struct SckCapture {
    pub image_png: Vec<u8>,
    pub window_title: Option<String>,
    pub window_bounds: Option<ScreenRect>,
}

/// Capture one on-screen window owned by `pid` via ScreenCaptureKit.
pub fn capture_window_for_pid(pid: i32) -> Result<SckCapture, SckError> {
    let content = shareable_content()?;
    let window = pick_window_for_pid(&content, pid).ok_or_else(|| {
        SckError::Soft(format!(
            "ScreenCaptureKit has no on-screen window for pid {pid}"
        ))
    })?;

    let title = unsafe { window.title() }.map(|s| s.to_string());
    let window_bounds = unsafe { screen_rect_from_cgrect(window.frame()) };

    let filter = unsafe {
        SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window)
    };
    let config = stream_config_for_filter(&filter);

    let cg_image = capture_cg_image(&filter, &config)?;
    let width = cg_image.width() as u32;
    let height = cg_image.height() as u32;
    if width == 0 || height == 0 {
        return Err(SckError::Soft(
            "ScreenCaptureKit returned an empty image".into(),
        ));
    }
    let rgba = cg_image_to_rgba(&cg_image, width, height)
        .map_err(|e| SckError::Soft(format!("ScreenCaptureKit image decode failed: {e}")))?;
    let image_png = encode_downscaled_png(&rgba, width, height)
        .map_err(|e| SckError::Soft(format!("ScreenCaptureKit png encode failed: {e}")))?;

    Ok(SckCapture {
        image_png,
        window_title: title,
        window_bounds,
    })
}

fn stream_config_for_filter(filter: &SCContentFilter) -> Retained<SCStreamConfiguration> {
    let config = unsafe { SCStreamConfiguration::new() };
    unsafe {
        config.setShowsCursor(false);
        config.setIgnoreShadowsSingleWindow(true);
        config.setScalesToFit(false);
        config.setPixelFormat(PIXEL_FORMAT_BGRA);
        // Screen image only — never request system-audio / mic TCC.
        config.setCapturesAudio(false);
        config.setCaptureMicrophone(false);
    }

    let info = unsafe { SCShareableContent::infoForFilter(filter) };
    let scale = unsafe { info.pointPixelScale() }.max(1.0);
    let rect = unsafe { info.contentRect() };
    let width = (rect.size.width as f32 * scale).round().max(1.0) as usize;
    let height = (rect.size.height as f32 * scale).round().max(1.0) as usize;
    unsafe {
        config.setWidth(width);
        config.setHeight(height);
    }
    config
}

fn capture_cg_image(
    filter: &SCContentFilter,
    config: &SCStreamConfiguration,
) -> Result<core_graphics::image::CGImage, SckError> {
    let (tx, rx) = mpsc::channel::<Result<Retained<ObjcCGImage>, SckError>>();
    let block = RcBlock::new(move |image: *mut ObjcCGImage, err: *mut NSError| {
        if !err.is_null() {
            let msg = unsafe { (&*err).localizedDescription().to_string() };
            let kind = if looks_like_hard_failure(&msg) {
                SckError::Unavailable(msg)
            } else {
                SckError::Soft(msg)
            };
            let _ = tx.send(Err(kind));
            return;
        }
        if image.is_null() {
            let _ = tx.send(Err(SckError::Soft(
                "ScreenCaptureKit returned a null CGImage".into(),
            )));
            return;
        }
        match unsafe { Retained::retain(image) } {
            Some(image) => {
                let _ = tx.send(Ok(image));
            }
            None => {
                let _ = tx.send(Err(SckError::Soft(
                    "failed to retain ScreenCaptureKit CGImage".into(),
                )));
            }
        }
    });

    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            filter,
            config,
            Some(&block),
        );
    }

    let retained = rx
        .recv_timeout(CAPTURE_TIMEOUT)
        .map_err(|_| SckError::Soft("ScreenCaptureKit capture timed out".into()))??;
    Ok(into_core_graphics_image(retained))
}

fn into_core_graphics_image(image: Retained<ObjcCGImage>) -> core_graphics::image::CGImage {
    // Both wrappers own a CGImageRef; transfer retain count into core-graphics.
    let raw = Retained::into_raw(image);
    unsafe { core_graphics::image::CGImage::from_ptr(raw.cast()) }
}

fn shareable_content() -> Result<Retained<SCShareableContent>, SckError> {
    let (tx, rx) = mpsc::channel::<Result<Retained<SCShareableContent>, SckError>>();
    let block = RcBlock::new(move |content: *mut SCShareableContent, err: *mut NSError| {
        if content.is_null() {
            let msg = if err.is_null() {
                "ScreenCaptureKit returned no shareable content".to_string()
            } else {
                unsafe { (&*err).localizedDescription().to_string() }
            };
            let kind = if looks_like_hard_failure(&msg) {
                SckError::Unavailable(msg)
            } else {
                SckError::Soft(msg)
            };
            let _ = tx.send(Err(kind));
            return;
        }
        match unsafe { Retained::retain(content) } {
            Some(content) => {
                let _ = tx.send(Ok(content));
            }
            None => {
                let _ = tx.send(Err(SckError::Unavailable(
                    "failed to retain SCShareableContent".into(),
                )));
            }
        }
    });

    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true,
            true,
            &block,
        );
    }

    rx.recv_timeout(CAPTURE_TIMEOUT)
        .map_err(|_| SckError::Soft("ScreenCaptureKit shareable content timed out".into()))?
}

fn pick_window_for_pid(content: &SCShareableContent, pid: i32) -> Option<Retained<SCWindow>> {
    let windows = unsafe { content.windows() };
    let mut best: Option<(Retained<SCWindow>, i64)> = None;
    for i in 0..windows.count() {
        let window = windows.objectAtIndex(i);
        let on_screen = unsafe { window.isOnScreen() };
        if !on_screen {
            continue;
        }
        let Some(owner) = (unsafe { window.owningApplication() }) else {
            continue;
        };
        let owner_pid = unsafe { owner.processID() };
        if owner_pid != pid {
            continue;
        }
        let window_id = unsafe { window.windowID() };
        let titled = unsafe { window.title() }.is_some_and(|t| !t.to_string().trim().is_empty());
        let score = if titled {
            1_000_000 + i64::from(window_id)
        } else {
            i64::from(window_id)
        };
        if best.as_ref().is_none_or(|(_, s)| score > *s) {
            best = Some((window, score));
        }
    }
    best.map(|(window, _)| window)
}

fn screen_rect_from_cgrect(frame: objc2_core_foundation::CGRect) -> Option<ScreenRect> {
    // SCWindow.frame is Quartz global space (origin bottom-left of primary), same as
    // kCGWindowBounds — convert to top-left desktop points for the overlay.
    let quartz = QuartzRect::new(
        frame.origin.x as f32,
        frame.origin.y as f32,
        frame.size.width as f32,
        frame.size.height as f32,
    )?;
    let main_h = CGDisplay::main().bounds().size.height as f32;
    Some(quartz.to_desktop(main_h))
}

fn looks_like_hard_failure(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("tcc")
        || lower.contains("declined")
        || lower.contains("not authorized")
        || lower.contains("permission")
        || lower.contains("denied")
}
