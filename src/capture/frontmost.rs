//! Frontmost application identity via NSWorkspace.

use super::backend::{CaptureError, FrontmostApp};

#[cfg(target_os = "macos")]
pub fn frontmost_app() -> Result<Option<FrontmostApp>, CaptureError> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::NSString;

    let workspace = NSWorkspace::sharedWorkspace();
    let Some(app) = workspace.frontmostApplication() else {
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
    let pid = app.processIdentifier();
    Ok(Some(FrontmostApp {
        bundle_id,
        name,
        window_title: None,
        pid: Some(pid),
    }))
}

#[cfg(not(target_os = "macos"))]
pub fn frontmost_app() -> Result<Option<FrontmostApp>, CaptureError> {
    Err(CaptureError::Unavailable(
        "frontmost detection is macOS-only".into(),
    ))
}
