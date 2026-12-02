//! macOS Accessibility (AX) seam for editor cursor jumps.
//!
//! Show line reads the focused allowlisted editor's text view, records the prior
//! caret line, then moves the selection to the requested line. Requires
//! Accessibility permission — never claims a jump when trust or AX fails.

#![cfg(target_os = "macos")]

use std::ffi::c_void;
use std::ptr;

use core_foundation::base::{CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;

use crate::capture::{frontmost, is_allowed};
use crate::editor_bridge::JumpResult;

/// Honest copy when Accessibility is off. UI paints this amber (`theme.you`).
pub const NEEDS_ACCESSIBILITY: &str =
    "Needs Accessibility — turn on Sherpa in Privacy & Security › Accessibility, then retry Show line.";

pub const NO_EDITOR: &str =
    "No allowlisted editor in front. Focus VS Code, Zed, or Cursor, then Show line.";

pub const NO_TEXT_VIEW: &str =
    "Couldn't reach the editor text. Click into the file, then retry Show line.";

pub const LINE_OUT_OF_RANGE: &str = "That line is past the end of the open buffer.";

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attribute: CFTypeRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementSetAttributeValue(
        element: CFTypeRef,
        attribute: CFTypeRef,
        value: CFTypeRef,
    ) -> i32;
    fn AXUIElementPerformAction(element: CFTypeRef, action: CFTypeRef) -> i32;
    fn AXValueCreate(value_type: u32, value: *const c_void) -> CFTypeRef;
    fn AXValueGetValue(value: CFTypeRef, value_type: u32, value_ptr: *mut c_void) -> u8;
    fn AXValueGetType(value: CFTypeRef) -> u32;
}

const AX_ERROR_SUCCESS: i32 = 0;
const AX_VALUE_CF_RANGE: u32 = 4; // kAXValueTypeCFRange

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct CfRange {
    location: i64,
    length: i64,
}

fn ax_attr(name: &str) -> CFString {
    CFString::new(name)
}

fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Prompt once (system sheet) if not yet trusted. Returns current trust state.
pub fn ensure_accessibility_prompt() -> bool {
    if trusted() {
        return true;
    }
    let dict: CFDictionary<CFString, CFBoolean> = CFDictionary::from_CFType_pairs(&[(
        CFString::new("AXTrustedCheckOptionPrompt"),
        CFBoolean::true_value(),
    )]);
    unsafe { AXIsProcessTrustedWithOptions(dict.as_CFTypeRef()) != 0 }
}

pub fn accessibility_trusted() -> bool {
    trusted()
}

/// Open System Settings → Privacy & Security → Accessibility (best-effort).
pub fn open_accessibility_settings() {
    let urls = [
        "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility",
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
    ];
    for url in urls {
        let ok = std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map(|mut child| child.wait().map(|s| s.success()).unwrap_or(false))
            .unwrap_or(false);
        if ok {
            return;
        }
    }
}

fn copy_attr(element: CFTypeRef, name: &str) -> Option<CFTypeRef> {
    let mut out: CFTypeRef = ptr::null();
    let attr = ax_attr(name);
    let err = unsafe {
        AXUIElementCopyAttributeValue(element, attr.as_CFTypeRef(), &mut out)
    };
    if err != AX_ERROR_SUCCESS || out.is_null() {
        None
    } else {
        Some(out)
    }
}

fn set_attr(element: CFTypeRef, name: &str, value: CFTypeRef) -> bool {
    let attr = ax_attr(name);
    unsafe { AXUIElementSetAttributeValue(element, attr.as_CFTypeRef(), value) == AX_ERROR_SUCCESS }
}

fn cfstring_to_string(value: CFTypeRef) -> Option<String> {
    if value.is_null() {
        return None;
    }
    let s = unsafe { CFString::wrap_under_get_rule(value as _) };
    let out = s.to_string();
    if out.is_empty() { None } else { Some(out) }
}

fn get_string_attr(element: CFTypeRef, name: &str) -> Option<String> {
    let value = copy_attr(element, name)?;
    let s = cfstring_to_string(value);
    unsafe {
        core_foundation::base::CFRelease(value);
    }
    s
}

fn get_range_attr(element: CFTypeRef, name: &str) -> Option<CfRange> {
    let value = copy_attr(element, name)?;
    let mut range = CfRange::default();
    let ok = unsafe {
        AXValueGetType(value) == AX_VALUE_CF_RANGE
            && AXValueGetValue(
                value,
                AX_VALUE_CF_RANGE,
                &mut range as *mut _ as *mut c_void,
            ) != 0
    };
    unsafe {
        core_foundation::base::CFRelease(value);
    }
    ok.then_some(range)
}

fn make_range_value(range: CfRange) -> Option<CFTypeRef> {
    let value = unsafe { AXValueCreate(AX_VALUE_CF_RANGE, &range as *const _ as *const c_void) };
    if value.is_null() { None } else { Some(value) }
}

fn children(element: CFTypeRef) -> Vec<CFTypeRef> {
    let Some(value) = copy_attr(element, "AXChildren") else {
        return Vec::new();
    };
    // AXChildren is a CFArray of AXUIElementRef.
    use core_foundation::array::CFArray;
    let array: CFArray = unsafe { CFArray::wrap_under_create_rule(value as _) };
    let mut out = Vec::with_capacity(array.len() as usize);
    for ptr in array.get_all_values() {
        if ptr.is_null() {
            continue;
        }
        // Retain so dropping the array does not invalidate children we keep.
        unsafe {
            core_foundation::base::CFRetain(ptr);
        }
        out.push(ptr as CFTypeRef);
    }
    out
}

fn role_is_text(role: &str) -> bool {
    matches!(
        role,
        "AXTextArea" | "AXTextField" | "AXComboBox" | "AXSearchField"
    ) || role.contains("Text")
}

fn find_text_element(root: CFTypeRef, depth: u32) -> Option<CFTypeRef> {
    if depth > 12 {
        return None;
    }
    if let Some(role) = get_string_attr(root, "AXRole")
        && role_is_text(&role)
        && get_string_attr(root, "AXValue").is_some()
    {
        unsafe {
            core_foundation::base::CFRetain(root);
        }
        return Some(root);
    }
    for child in children(root) {
        if let Some(found) = find_text_element(child, depth + 1) {
            unsafe {
                core_foundation::base::CFRelease(child);
            }
            return Some(found);
        }
        unsafe {
            core_foundation::base::CFRelease(child);
        }
    }
    None
}

fn line_index_for_offset(text: &str, offset: usize) -> u32 {
    let mut line = 1u32;
    for (i, ch) in text.char_indices() {
        if i >= offset {
            break;
        }
        if ch == '\n' {
            line = line.saturating_add(1);
        }
    }
    line.max(1)
}

fn offset_for_line(text: &str, line: u32) -> Option<usize> {
    if line == 0 {
        return None;
    }
    if line == 1 {
        return Some(0);
    }
    let mut current = 1u32;
    for (i, ch) in text.char_indices() {
        if ch == '\n' {
            current = current.saturating_add(1);
            if current == line {
                return Some(i + ch.len_utf8());
            }
        }
    }
    None
}

fn release(el: CFTypeRef) {
    if !el.is_null() {
        unsafe {
            core_foundation::base::CFRelease(el);
        }
    }
}

fn focused_or_window_text(app: CFTypeRef) -> Option<CFTypeRef> {
    if let Some(focused) = copy_attr(app, "AXFocusedUIElement") {
        if let Some(role) = get_string_attr(focused, "AXRole")
            && role_is_text(&role)
            && get_string_attr(focused, "AXValue").is_some()
        {
            return Some(focused);
        }
        // Walk from focused ancestor / children.
        if let Some(found) = find_text_element(focused, 0) {
            release(focused);
            return Some(found);
        }
        release(focused);
    }
    if let Some(window) = copy_attr(app, "AXFocusedWindow") {
        let found = find_text_element(window, 0);
        release(window);
        return found;
    }
    // Last resort: main window.
    if let Some(window) = copy_attr(app, "AXMainWindow") {
        let found = find_text_element(window, 0);
        release(window);
        return found;
    }
    None
}

fn editor_pid() -> Result<i32, String> {
    let front = frontmost::frontmost_app().map_err(|e| format!("{e}"))?;
    if let Some(app) = front
        && is_allowed(&app.bundle_id).is_some()
        && let Some(pid) = app.pid
    {
        return Ok(pid);
    }
    Err(NO_EDITOR.into())
}

fn jump_in_text_element(text_el: CFTypeRef, file: &str, line: u32) -> Result<JumpResult, String> {
    let body = get_string_attr(text_el, "AXValue").ok_or_else(|| NO_TEXT_VIEW.to_string())?;
    let was = get_range_attr(text_el, "AXSelectedTextRange")
        .map(|r| line_index_for_offset(&body, r.location.max(0) as usize))
        .unwrap_or(1);
    let Some(offset) = offset_for_line(&body, line) else {
        return Err(LINE_OUT_OF_RANGE.into());
    };
    // Prefer a collapsed caret; if the line has content, select the first char so
    // editors that ignore zero-length ranges still move.
    let line_len = body[offset..]
        .chars()
        .take_while(|c| *c != '\n')
        .count()
        .min(1);
    let range = CfRange {
        location: offset as i64,
        length: line_len as i64,
    };
    let value = make_range_value(range).ok_or_else(|| NO_TEXT_VIEW.to_string())?;
    let ok = set_attr(text_el, "AXSelectedTextRange", value);
    release(value);
    if !ok {
        return Err(NO_TEXT_VIEW.into());
    }
    // Best-effort scroll / raise without claiming failure if unsupported.
    let show = ax_attr("AXShowMenu"); // unused; keep action attempt mild
    let _ = show;
    let action = ax_attr("AXConfirm");
    let _ = unsafe { AXUIElementPerformAction(text_el, action.as_CFTypeRef()) };
    // Prefer AXRaise on the element when present.
    let raise = ax_attr("AXRaise");
    let _ = unsafe { AXUIElementPerformAction(text_el, raise.as_CFTypeRef()) };

    Ok(JumpResult {
        file: file.to_string(),
        line,
        was_line: Some(was),
    })
}

/// Jump the focused allowlisted editor caret to `line` (1-based).
pub fn jump_to_line(file: &str, line: u32) -> Result<JumpResult, String> {
    if line == 0 {
        return Err(LINE_OUT_OF_RANGE.into());
    }
    if !trusted() {
        // One system prompt; if still denied, return amber copy.
        let _ = ensure_accessibility_prompt();
        if !trusted() {
            return Err(NEEDS_ACCESSIBILITY.into());
        }
    }
    let pid = editor_pid()?;
    let app = unsafe { AXUIElementCreateApplication(pid) };
    if app.is_null() {
        return Err(NO_EDITOR.into());
    }
    let result = (|| {
        let text_el = focused_or_window_text(app).ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        let jump = jump_in_text_element(text_el, file, line);
        release(text_el);
        jump
    })();
    release(app);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_math_round_trips() {
        let text = "a\nb\nc\n";
        assert_eq!(line_index_for_offset(text, 0), 1);
        assert_eq!(line_index_for_offset(text, 2), 2);
        assert_eq!(offset_for_line(text, 1), Some(0));
        assert_eq!(offset_for_line(text, 2), Some(2));
        assert_eq!(offset_for_line(text, 3), Some(4));
        assert_eq!(offset_for_line(text, 9), None);
    }

    #[test]
    fn needs_accessibility_copy_is_actionable() {
        assert!(NEEDS_ACCESSIBILITY.contains("Accessibility"));
        assert!(NEEDS_ACCESSIBILITY.contains("Privacy"));
    }
}
