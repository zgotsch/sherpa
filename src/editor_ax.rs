//! macOS Accessibility (AX) seam for editor cursor jumps and Allow/Undo edits.
//!
//! Targets the last allowlisted editor pid (not frontmost — Sherpa may be front
//! after a click). Verifies AXDocument / AXTitle against the requested file
//! before moving or writing anything. Uses a collapsed caret and scrolls the
//! line into view. Activate-wait sleeps must run off the UI thread: callers
//! spawn a worker that invokes this module, then post only resulting state
//! through `AppHandle::update` (never AX inside `update`).

#![cfg(target_os = "macos")]

use std::ffi::c_void;
use std::ptr;
use std::time::{Duration, Instant};

use core_foundation::base::{CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};

use std::sync::Mutex;

use crate::edit_splice::{self, EDIT_NOT_KEPT};
use crate::editor_bridge::{
    ApplyResult, EditProposal, JumpResult, SelectionRange, BUFFER_MISMATCH, FILE_NOT_OPEN,
    NO_EDITOR, NOTHING_TO_UNDO, UNDO_BUFFER_CHANGED, UNEXPECTED_EDIT, UNEXPECTED_UNDO,
};
use crate::store::{self, AppliedEditRow};

/// Honest copy when Accessibility is off. UI paints this amber (`theme.you`).
pub const NEEDS_ACCESSIBILITY: &str =
    "Needs Accessibility — turn on Sherpa in Privacy & Security › Accessibility, then retry Show line.";

pub const NO_TEXT_VIEW: &str =
    "Couldn't reach the editor text. Click into the file, then retry Show line.";

pub const LINE_OUT_OF_RANGE: &str = "That line is past the end of the open buffer.";

pub const EDITOR_ACTIVATE_TIMEOUT: &str =
    "Couldn't bring the editor forward. Click the editor, then retry Show line.";

#[derive(Debug, Clone)]
struct AppliedRecord {
    file: String,
    line: u32,
    before: String,
    after: String,
    /// Byte offsets into AXValue of the replaced span (UTF-8, same as jump math).
    start: usize,
    end: usize,
    editor_pid: i32,
    applied_at: i64,
}

static LAST_APPLY: Mutex<Option<AppliedRecord>> = Mutex::new(None);
static LOADED_PERSIST: Mutex<bool> = Mutex::new(false);

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn ensure_persist_loaded() {
    let Ok(mut loaded) = LOADED_PERSIST.lock() else {
        return;
    };
    if *loaded {
        return;
    }
    *loaded = true;
    if let Some(row) = store::load_applied_edit()
        && !row.undone
        && let Ok(mut slot) = LAST_APPLY.lock()
    {
        *slot = Some(AppliedRecord {
            file: row.file,
            line: row.line,
            before: row.before,
            after: row.after,
            start: row.start_offset,
            end: row.end_offset,
            editor_pid: row.editor_pid,
            applied_at: row.applied_at,
        });
    }
}

fn persist_record(record: &AppliedRecord) {
    store::save_applied_edit(&AppliedEditRow {
        file: record.file.clone(),
        line: record.line,
        before: record.before.clone(),
        after: record.after.clone(),
        start_offset: record.start,
        end_offset: record.end,
        editor_pid: record.editor_pid,
        applied_at: record.applied_at,
        undone: false,
    });
}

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

impl From<CfRange> for SelectionRange {
    fn from(r: CfRange) -> Self {
        SelectionRange {
            location: r.location,
            length: r.length,
        }
    }
}

impl From<SelectionRange> for CfRange {
    fn from(r: SelectionRange) -> Self {
        CfRange {
            location: r.location,
            length: r.length,
        }
    }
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

pub use crate::editor_bridge::file_matches_window;

fn copy_attr(element: CFTypeRef, name: &str) -> Option<CFTypeRef> {
    let mut out: CFTypeRef = ptr::null();
    let attr = ax_attr(name);
    let err =
        unsafe { AXUIElementCopyAttributeValue(element, attr.as_CFTypeRef(), &mut out) };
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

fn set_string_attr(element: CFTypeRef, name: &str, value: &str) -> bool {
    let cf = CFString::new(value);
    set_attr(element, name, cf.as_CFTypeRef())
}

fn perform_action(element: CFTypeRef, name: &str) -> bool {
    let action = ax_attr(name);
    unsafe { AXUIElementPerformAction(element, action.as_CFTypeRef()) == AX_ERROR_SUCCESS }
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
    use core_foundation::array::CFArray;
    let array: CFArray = unsafe { CFArray::wrap_under_create_rule(value as _) };
    let mut out = Vec::with_capacity(array.len() as usize);
    for ptr in array.get_all_values() {
        if ptr.is_null() {
            continue;
        }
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

/// Line number (1-based) for an AX UTF-16 caret offset into `text`.
fn line_index_for_utf16_offset(text: &str, utf16_offset: usize) -> u32 {
    let byte_off = edit_splice::utf16_to_utf8_offset(text, utf16_offset);
    let mut line = 1u32;
    for (i, ch) in text.char_indices() {
        if i >= byte_off {
            break;
        }
        if ch == '\n' {
            line = line.saturating_add(1);
        }
    }
    line.max(1)
}

/// UTF-8 byte offset of the start of a 1-based line.
fn utf8_offset_for_line(text: &str, line: u32) -> Option<usize> {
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

/// AX UTF-16 caret offset of the start of a 1-based line.
fn utf16_offset_for_line(text: &str, line: u32) -> Option<usize> {
    let byte = utf8_offset_for_line(text, line)?;
    Some(edit_splice::utf8_to_utf16_offset(text, byte))
}

fn release(el: CFTypeRef) {
    if !el.is_null() {
        unsafe {
            core_foundation::base::CFRelease(el);
        }
    }
}

fn frontmost_pid() -> Option<i32> {
    let workspace = NSWorkspace::sharedWorkspace();
    workspace
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

/// Activate the editor and wait until it is frontmost before any AX read.
fn activate_editor(pid: i32) -> Result<(), String> {
    const TIMEOUT: Duration = Duration::from_millis(800);
    const STEP: Duration = Duration::from_millis(40);

    let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else {
        return Err(NO_EDITOR.into());
    };
    let _ = app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    if frontmost_pid() == Some(pid) {
        return Ok(());
    }
    let start = Instant::now();
    while start.elapsed() < TIMEOUT {
        std::thread::sleep(STEP);
        if frontmost_pid() == Some(pid) {
            return Ok(());
        }
        let _ = app.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    }
    Err(EDITOR_ACTIVATE_TIMEOUT.into())
}

fn focused_window(app: CFTypeRef) -> Option<CFTypeRef> {
    if let Some(window) = copy_attr(app, "AXFocusedWindow") {
        return Some(window);
    }
    copy_attr(app, "AXMainWindow")
}

fn window_matches_file(window: CFTypeRef, file: &str) -> bool {
    let document = get_string_attr(window, "AXDocument");
    let title = get_string_attr(window, "AXTitle");
    file_matches_window(file, document.as_deref(), title.as_deref())
}

fn focused_or_window_text(app: CFTypeRef, window: CFTypeRef) -> Option<CFTypeRef> {
    if let Some(focused) = copy_attr(app, "AXFocusedUIElement") {
        if let Some(role) = get_string_attr(focused, "AXRole")
            && role_is_text(&role)
            && get_string_attr(focused, "AXValue").is_some()
        {
            return Some(focused);
        }
        if let Some(found) = find_text_element(focused, 0) {
            release(focused);
            return Some(found);
        }
        release(focused);
    }
    find_text_element(window, 0)
}

/// Set a collapsed caret at a UTF-16 offset. Returns whether scroll-into-view succeeded.
fn set_collapsed_caret_and_scroll(text_el: CFTypeRef, utf16_offset: usize) -> Result<bool, String> {
    let range = CfRange {
        location: utf16_offset as i64,
        length: 0, // collapsed caret — never a 1-char selection
    };
    let value = make_range_value(range).ok_or_else(|| NO_TEXT_VIEW.to_string())?;
    let ok = set_attr(text_el, "AXSelectedTextRange", value);
    release(value);
    if !ok {
        return Err(NO_TEXT_VIEW.into());
    }
    // Confirm AX kept the UTF-16 caret we asked for (same flaw as ranged replace).
    let Some(got) = get_range_attr(text_el, "AXSelectedTextRange") else {
        return Err(NO_TEXT_VIEW.into());
    };
    if got.location != range.location || got.length != 0 {
        return Err(NO_TEXT_VIEW.into());
    }
    Ok(scroll_range_into_view(text_el, range))
}

/// Prefer AXVisibleCharacterRange; fall back to AXScrollToVisible. Never claim
/// success when both fail.
fn scroll_range_into_view(text_el: CFTypeRef, range: CfRange) -> bool {
    if let Some(vis) = make_range_value(range) {
        let ok = set_attr(text_el, "AXVisibleCharacterRange", vis);
        release(vis);
        if ok {
            return true;
        }
    }
    perform_action(text_el, "AXScrollToVisible")
}

fn ensure_trusted() -> Result<(), String> {
    if trusted() {
        return Ok(());
    }
    let _ = ensure_accessibility_prompt();
    if trusted() {
        Ok(())
    } else {
        Err(NEEDS_ACCESSIBILITY.into())
    }
}

fn with_matched_text_element<T>(
    file: &str,
    pid: i32,
    body: impl FnOnce(CFTypeRef) -> Result<T, String>,
) -> Result<T, String> {
    ensure_trusted()?;
    activate_editor(pid)?;
    let app = unsafe { AXUIElementCreateApplication(pid) };
    if app.is_null() {
        return Err(NO_EDITOR.into());
    }
    let result = (|| {
        let window = focused_window(app).ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        // Verify file BEFORE reading or moving the caret.
        if !window_matches_file(window, file) {
            release(window);
            return Err(FILE_NOT_OPEN.into());
        }
        let text_el =
            focused_or_window_text(app, window).ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        release(window);
        let out = body(text_el);
        release(text_el);
        out
    })();
    release(app);
    result
}

/// Jump the last allowlisted editor caret to `line` (1-based) after file verify.
pub fn jump_to_line(file: &str, line: u32, pid: i32) -> Result<JumpResult, String> {
    if line == 0 {
        return Err(LINE_OUT_OF_RANGE.into());
    }
    with_matched_text_element(file, pid, |text_el| {
        let body = get_string_attr(text_el, "AXValue").ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        let was_cf = get_range_attr(text_el, "AXSelectedTextRange").unwrap_or(CfRange {
            location: 0,
            length: 0,
        });
        // AX reports UTF-16 units — convert before line math on the UTF-8 body.
        let was_line = line_index_for_utf16_offset(&body, was_cf.location.max(0) as usize);
        let Some(utf16_offset) = utf16_offset_for_line(&body, line) else {
            return Err(LINE_OUT_OF_RANGE.into());
        };
        let scrolled = set_collapsed_caret_and_scroll(text_el, utf16_offset)?;
        Ok(JumpResult {
            file: file.to_string(),
            line,
            was_line: Some(was_line),
            was_range: Some(was_cf.into()),
            editor_pid: Some(pid),
            scrolled,
        })
    })
}

/// Restore a prior selection (Back) with the same file / app verification.
///
/// `range` is UTF-16 (as previously read from AX).
pub fn restore_selection(file: &str, range: SelectionRange, pid: i32) -> Result<(), String> {
    with_matched_text_element(file, pid, |text_el| {
        let cf: CfRange = range.into();
        let value = make_range_value(cf).ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        let ok = set_attr(text_el, "AXSelectedTextRange", value);
        release(value);
        if !ok {
            return Err(NO_TEXT_VIEW.into());
        }
        let Some(got) = get_range_attr(text_el, "AXSelectedTextRange") else {
            return Err(NO_TEXT_VIEW.into());
        };
        if got.location != cf.location || got.length != cf.length {
            return Err(NO_TEXT_VIEW.into());
        }
        // Same scroll contract as jump — fail honestly if neither path works.
        if !scroll_range_into_view(text_el, cf) {
            return Err(
                "Restored the caret, but couldn't scroll it into view.".into(),
            );
        }
        Ok(())
    })
}


fn line_span(text: &str, line: u32) -> Option<(usize, usize)> {
    let start = utf8_offset_for_line(text, line)?;
    let end = utf8_offset_for_line(text, line.saturating_add(1)).unwrap_or(text.len());
    // Exclude trailing newline from the editable span.
    let mut end = end;
    if end > start && text.as_bytes().get(end - 1) == Some(&b'\n') {
        end -= 1;
    }
    Some((start, end))
}

/// Prefer ranged replace; fall back to whole-buffer AXValue.
///
/// `utf8_start`/`utf8_old_len` are UTF-8 byte offsets into `body` (for string math);
/// AXSelectedTextRange is set in UTF-16 units. Re-reads the range after set and
/// aborts (returns false) on mismatch before writing AXSelectedText.
fn write_span(
    text_el: CFTypeRef,
    body: &str,
    utf8_start: usize,
    utf8_old_len: usize,
    new_text: &str,
) -> bool {
    let utf16_start = edit_splice::utf8_to_utf16_offset(body, utf8_start);
    let old_slice = body.get(utf8_start..utf8_start + utf8_old_len).unwrap_or("");
    let utf16_len = edit_splice::utf16_len(old_slice);
    let range = CfRange {
        location: utf16_start as i64,
        length: utf16_len as i64,
    };
    let Some(value) = make_range_value(range) else {
        return false;
    };
    let range_ok = set_attr(text_el, "AXSelectedTextRange", value);
    release(value);
    if !range_ok {
        return false;
    }
    let Some(got) = get_range_attr(text_el, "AXSelectedTextRange") else {
        return false;
    };
    if got.location != range.location || got.length != range.length {
        return false;
    }
    set_string_attr(text_el, "AXSelectedText", new_text)
}

fn verify_span_or_honest(
    before: &str,
    verified: &str,
    utf8_start: usize,
    utf8_end: usize,
    expected: &str,
    unchanged_msg: &str,
    changed_msg: &str,
) -> Result<(), String> {
    if edit_splice::span_eq(verified, utf8_start, utf8_end, expected) {
        return Ok(());
    }
    if verified == before {
        Err(unchanged_msg.into())
    } else {
        Err(changed_msg.into())
    }
}

fn write_buffer(text_el: CFTypeRef, body: &str) -> bool {
    set_string_attr(text_el, "AXValue", body)
}

/// Apply an Allow-approved line edit after file verify. Stores undo record.
pub fn apply_edit(proposal: &EditProposal, pid: i32) -> Result<ApplyResult, String> {
    ensure_persist_loaded();
    if proposal.line == 0 {
        return Err(LINE_OUT_OF_RANGE.into());
    }
    with_matched_text_element(&proposal.file, pid, |text_el| {
        let body = get_string_attr(text_el, "AXValue").ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        let (new_body, abs_start, after_end) = edit_splice::apply_on_line(
            &body,
            proposal.line,
            &proposal.before,
            &proposal.after,
            line_span,
        )?;
        let old_len = proposal.before.len();
        // Re-verify the live span immediately before writing.
        let live = get_string_attr(text_el, "AXValue").ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        if !edit_splice::span_eq(&live, abs_start, abs_start + old_len, &proposal.before) {
            return Err(BUFFER_MISMATCH.into());
        }
        let wrote_range = write_span(text_el, &live, abs_start, old_len, &proposal.after);
        if !wrote_range && !write_buffer(text_el, &new_body) {
            return Err(NO_TEXT_VIEW.into());
        }
        // Confirm the editor kept the edit before claiming Applied.
        let verified =
            get_string_attr(text_el, "AXValue").ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        verify_span_or_honest(
            &live,
            &verified,
            abs_start,
            after_end,
            &proposal.after,
            EDIT_NOT_KEPT,
            UNEXPECTED_EDIT,
        )?;
        let caret_utf16 = edit_splice::utf8_to_utf16_offset(&verified, after_end);
        let _ = set_collapsed_caret_and_scroll(text_el, caret_utf16);
        let record = AppliedRecord {
            file: proposal.file.clone(),
            line: proposal.line,
            before: proposal.before.clone(),
            after: proposal.after.clone(),
            start: abs_start,
            end: after_end,
            editor_pid: pid,
            applied_at: now_unix(),
        };
        persist_record(&record);
        if let Ok(mut slot) = LAST_APPLY.lock() {
            *slot = Some(record);
        }
        Ok(ApplyResult {
            file: proposal.file.clone(),
            line: proposal.line,
            applied: true,
            note: format!("Applied to line {}", proposal.line),
        })
    })
}

/// Undo the last successful Allow apply when the buffer still matches.
pub fn undo_last_apply(pid: i32) -> Result<(), String> {
    ensure_persist_loaded();
    let record = {
        let Ok(slot) = LAST_APPLY.lock() else {
            return Err(NOTHING_TO_UNDO.into());
        };
        slot.clone()
    };
    let Some(record) = record else {
        return Err(NOTHING_TO_UNDO.into());
    };
    if record.editor_pid != pid {
        return Err(NO_EDITOR.into());
    }
    with_matched_text_element(&record.file, pid, |text_el| {
        let body = get_string_attr(text_el, "AXValue").ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        let (new_body, start, before_end) = edit_splice::undo_span(
            &body,
            record.start,
            record.end,
            &record.before,
            &record.after,
        )?;
        // Re-verify immediately before writing.
        let live = get_string_attr(text_el, "AXValue").ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        if !edit_splice::span_eq(&live, record.start, record.end, &record.after) {
            return Err(UNDO_BUFFER_CHANGED.into());
        }
        let old_len = record.after.len();
        let wrote_range = write_span(text_el, &live, start, old_len, &record.before);
        if !wrote_range && !write_buffer(text_el, &new_body) {
            return Err(NO_TEXT_VIEW.into());
        }
        let verified =
            get_string_attr(text_el, "AXValue").ok_or_else(|| NO_TEXT_VIEW.to_string())?;
        // Unchanged → honest “nothing was reverted”; drifted → UNEXPECTED_UNDO (not the same claim).
        verify_span_or_honest(
            &live,
            &verified,
            start,
            before_end,
            &record.before,
            UNDO_BUFFER_CHANGED,
            UNEXPECTED_UNDO,
        )?;
        let caret_utf16 = edit_splice::utf8_to_utf16_offset(&verified, before_end);
        let _ = set_collapsed_caret_and_scroll(text_el, caret_utf16);
        if let Ok(mut slot) = LAST_APPLY.lock() {
            *slot = None;
        }
        store::mark_applied_edit_undone();
        Ok(())
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn line_math_round_trips() {
        let text = "a\nb\nc\n";
        assert_eq!(line_index_for_utf16_offset(text, 0), 1);
        assert_eq!(line_index_for_utf16_offset(text, 2), 2);
        assert_eq!(utf8_offset_for_line(text, 1), Some(0));
        assert_eq!(utf8_offset_for_line(text, 2), Some(2));
        assert_eq!(utf8_offset_for_line(text, 3), Some(4));
        assert_eq!(utf8_offset_for_line(text, 9), None);
        assert_eq!(utf16_offset_for_line(text, 2), Some(2));
    }

    #[test]
    fn line_math_utf16_before_target() {
        // é / — / 😀 before the newline shift UTF-8 vs UTF-16 line starts.
        let text = "é—😀\ntarget\n";
        let utf8 = utf8_offset_for_line(text, 2).expect("line 2");
        let utf16 = utf16_offset_for_line(text, 2).expect("line 2 utf16");
        assert_eq!(&text[utf8..utf8 + "target".len()], "target");
        // Line1 = é(1) + —(1) + 😀(2) + \n(1) = 5 UTF-16 units.
        assert_eq!(utf16, 5);
        assert_ne!(utf8, utf16);
        assert_eq!(line_index_for_utf16_offset(text, utf16), 2);
        assert_eq!(line_index_for_utf16_offset(text, 0), 1);
    }

    #[test]
    fn verify_span_distinguishes_unchanged_vs_unexpected() {
        let before = "hello world";
        assert!(verify_span_or_honest(before, "hello Xorld", 6, 7, "w", "unchanged", "changed")
            .unwrap_err()
            .contains("changed"));
        assert_eq!(
            verify_span_or_honest(before, before, 6, 7, "X", "unchanged", "changed").unwrap_err(),
            "unchanged"
        );
        assert!(verify_span_or_honest(before, "hello Xorld", 6, 7, "X", "u", "c").is_ok());
    }

    #[test]
    fn undo_verify_uses_unexpected_undo_when_buffer_drifted() {
        // Apply-side unchanged vs drifted.
        assert_eq!(
            verify_span_or_honest(
                "after-text",
                "after-text",
                0,
                5,
                "prior",
                EDIT_NOT_KEPT,
                UNEXPECTED_EDIT,
            )
            .unwrap_err(),
            EDIT_NOT_KEPT
        );
        assert_eq!(
            verify_span_or_honest(
                "after-text",
                "weird-text",
                0,
                5,
                "prior",
                EDIT_NOT_KEPT,
                UNEXPECTED_EDIT,
            )
            .unwrap_err(),
            UNEXPECTED_EDIT
        );
        // Undo-side: drifted buffer must not claim “Nothing was reverted”.
        let err = verify_span_or_honest(
            "after-text",
            "weird-text",
            0,
            5,
            "prior",
            UNDO_BUFFER_CHANGED,
            UNEXPECTED_UNDO,
        )
        .unwrap_err();
        assert_eq!(err, UNEXPECTED_UNDO);
        assert!(!err.to_ascii_lowercase().contains("nothing was reverted"));
        assert_eq!(
            verify_span_or_honest(
                "after-text",
                "after-text",
                0,
                5,
                "prior",
                UNDO_BUFFER_CHANGED,
                UNEXPECTED_UNDO,
            )
            .unwrap_err(),
            UNDO_BUFFER_CHANGED
        );
    }

    #[test]
    fn file_matches_rejects_extension_prefix_and_lying_title() {
        // Document alone: .ml must not match .mli even when title says .ml.
        assert!(!file_matches_window(
            "day07.ml",
            Some("file:///Users/z/proj/day07.mli"),
            Some("day07.ml — Advent")
        ));
        assert!(!file_matches_window(
            "main.rs",
            Some("file:///Users/z/proj/domain.rs"),
            Some("main.rs — Cursor")
        ));
        assert!(file_matches_window(
            "day07.ml",
            Some("file:///Users/z/proj/day07.ml"),
            None
        ));
        // No document → whole-token title only.
        assert!(file_matches_window(
            "day07.ml",
            None,
            Some("day07.ml — Advent")
        ));
        assert!(!file_matches_window(
            "day07.ml",
            None,
            Some("day07.mli — Advent")
        ));
    }
}
