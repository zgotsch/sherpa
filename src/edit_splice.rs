//! Pure buffer splice math for Allow / Undo.
//!
//! No AX, no UI — unit-tested targeting, UTF-8-safe slices, and verify-after-write.

use crate::editor_bridge::{BUFFER_MISMATCH, UNDO_BUFFER_CHANGED};

/// Why a proposed `before` cannot be applied on a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetError {
    Empty,
    /// No whole-line or unique token-bounded match.
    NotFound,
    /// More than one token-bounded occurrence.
    Ambiguous,
}

impl TargetError {
    pub fn as_notice(self) -> &'static str {
        match self {
            TargetError::Empty | TargetError::NotFound => BUFFER_MISMATCH,
            TargetError::Ambiguous => AMBIGUOUS_EDIT,
        }
    }
}

pub const AMBIGUOUS_EDIT: &str =
    "That edit matches more than once on the line — nothing was written.";

pub const EDIT_NOT_KEPT: &str =
    "Editor didn't keep the edit. Nothing was changed in the buffer.";

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Token-bounded occurrences of `needle` in `hay` (byte offsets, UTF-8 safe).
pub fn token_bounded_spans(hay: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let hay_b = hay.as_bytes();
    let needle_b = needle.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while from + needle_b.len() <= hay_b.len() {
        if let Some(rel) = hay[from..].find(needle) {
            let start = from + rel;
            let end = start + needle_b.len();
            let before_ok = start == 0 || !is_ident_byte(hay_b[start - 1]);
            let after_ok = end >= hay_b.len() || !is_ident_byte(hay_b[end]);
            if before_ok && after_ok {
                out.push((start, end));
            }
            from = start + 1;
            continue;
        }
        break;
    }
    out
}

/// Resolve the exact replace span on one line.
///
/// Accepts: whole-line equality, or exactly one token-bounded occurrence.
/// Refuses empty needles, partial identifier matches (`b1` in `ab12`), and
/// ambiguous duplicates.
pub fn resolve_replace_span(line_text: &str, before: &str) -> Result<(usize, usize), TargetError> {
    if before.is_empty() {
        return Err(TargetError::Empty);
    }
    if line_text == before {
        return Ok((0, before.len()));
    }
    match token_bounded_spans(line_text, before).as_slice() {
        &[(start, end)] => Ok((start, end)),
        [] => Err(TargetError::NotFound),
        _ => Err(TargetError::Ambiguous),
    }
}

/// UTF-8-safe equality check — never panics on off-boundary indices.
pub fn span_eq(body: &str, start: usize, end: usize, expected: &str) -> bool {
    body.get(start..end) == Some(expected)
}

/// Splice `replacement` over `[start, end)`. `None` if the range is invalid UTF-8.
pub fn splice_replace(body: &str, start: usize, end: usize, replacement: &str) -> Option<String> {
    let _ = body.get(start..end)?;
    let mut out = String::with_capacity(body.len() - (end - start) + replacement.len());
    out.push_str(&body[..start]);
    out.push_str(replacement);
    out.push_str(&body[end..]);
    Some(out)
}

/// Apply `before`→`after` on a 1-based line inside a full buffer.
///
/// Returns `(new_body, abs_start, abs_end_after)` where `abs_end_after` is the
/// end of the written `after` span.
pub fn apply_on_line(
    body: &str,
    line: u32,
    before: &str,
    after: &str,
    line_span: impl Fn(&str, u32) -> Option<(usize, usize)>,
) -> Result<(String, usize, usize), String> {
    let (line_start, line_end) = line_span(body, line).ok_or_else(|| {
        "That line is past the end of the open buffer.".to_string()
    })?;
    let line_text = body
        .get(line_start..line_end)
        .ok_or_else(|| BUFFER_MISMATCH.to_string())?;
    let (rel_start, rel_end) =
        resolve_replace_span(line_text, before).map_err(|e| e.as_notice().to_string())?;
    let abs_start = line_start + rel_start;
    let abs_end = line_start + rel_end;
    if !span_eq(body, abs_start, abs_end, before) {
        return Err(BUFFER_MISMATCH.into());
    }
    let new_body = splice_replace(body, abs_start, abs_end, after)
        .ok_or_else(|| BUFFER_MISMATCH.to_string())?;
    let after_end = abs_start + after.len();
    if !span_eq(&new_body, abs_start, after_end, after) {
        return Err(EDIT_NOT_KEPT.into());
    }
    Ok((new_body, abs_start, after_end))
}

/// Undo a recorded after-span back to `before`.
pub fn undo_span(
    body: &str,
    start: usize,
    end: usize,
    before: &str,
    after: &str,
) -> Result<(String, usize, usize), String> {
    if !span_eq(body, start, end, after) {
        return Err(UNDO_BUFFER_CHANGED.into());
    }
    let new_body =
        splice_replace(body, start, end, before).ok_or_else(|| UNDO_BUFFER_CHANGED.to_string())?;
    let before_end = start + before.len();
    if !span_eq(&new_body, start, before_end, before) {
        return Err(UNDO_BUFFER_CHANGED.into());
    }
    Ok((new_body, start, before_end))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn line_span(text: &str, line: u32) -> Option<(usize, usize)> {
        if line == 0 {
            return None;
        }
        let mut start = 0usize;
        let mut current = 1u32;
        for (idx, ch) in text.char_indices() {
            if ch == '\n' {
                if current == line {
                    return Some((start, idx));
                }
                current += 1;
                start = idx + ch.len_utf8();
            }
        }
        if current == line {
            Some((start, text.len()))
        } else {
            None
        }
    }

    #[test]
    fn whole_line_match() {
        assert_eq!(
            resolve_replace_span("if s1 <> s2 then b1", "if s1 <> s2 then b1"),
            Ok((0, "if s1 <> s2 then b1".len()))
        );
    }

    #[test]
    fn unique_token_bounded() {
        assert_eq!(
            resolve_replace_span("if s1 <> s2 then b1", "b1"),
            Ok(("if s1 <> s2 then ".len(), "if s1 <> s2 then b1".len()))
        );
    }

    #[test]
    fn partial_identifier_refused() {
        assert_eq!(
            resolve_replace_span("let x = ab12", "b1"),
            Err(TargetError::NotFound)
        );
        assert_eq!(
            resolve_replace_span("ab12", "b1"),
            Err(TargetError::NotFound)
        );
    }

    #[test]
    fn duplicate_token_refused() {
        assert_eq!(
            resolve_replace_span("b1 + b1", "b1"),
            Err(TargetError::Ambiguous)
        );
    }

    #[test]
    fn empty_needle_refused() {
        assert_eq!(resolve_replace_span("abc", ""), Err(TargetError::Empty));
    }

    #[test]
    fn span_eq_multibyte_no_panic() {
        let body = "abéé";
        // Off-boundary mid-char indices must not panic.
        assert!(!span_eq(body, 2, 3, "é"));
        assert!(!span_eq(body, 1, 10, "x"));
        // Valid é spans (é is 2 bytes in UTF-8 starting at 2 and 4).
        assert!(span_eq(body, 2, 4, "é"));
        assert!(span_eq(body, 4, 6, "é"));
    }

    #[test]
    fn splice_and_undo_round_trip_multibyte() {
        let body = "pre abéé post";
        // Replace second é (bytes 7..9 if "pre " = 4, "ab" = 2, first é = 2 → start 8).
        let start = body.find("éé").expect("pair") + "é".len();
        let end = start + "é".len();
        assert!(span_eq(body, start, end, "é"));
        let (applied, a0, a1) = {
            let new = splice_replace(body, start, end, "X").expect("splice");
            let a1 = start + 1;
            assert!(span_eq(&new, start, a1, "X"));
            (new, start, a1)
        };
        let (undone, ..) = undo_span(&applied, a0, a1, "é", "X").expect("undo");
        assert_eq!(undone, body);
    }

    #[test]
    fn apply_on_line_refuses_drift() {
        let body = "line1\nab12\nline3\n";
        let err = apply_on_line(body, 2, "b1", "ZZ", line_span).unwrap_err();
        assert_eq!(err, BUFFER_MISMATCH);
    }

    #[test]
    fn apply_on_line_unique_token() {
        let body = "line1\nif s1 <> s2 then b1\nline3\n";
        let (new_body, start, end) =
            apply_on_line(body, 2, "b1", "compare", line_span).expect("apply");
        assert!(span_eq(&new_body, start, end, "compare"));
        assert!(new_body.contains("then compare\n"));
        let (undone, ..) =
            undo_span(&new_body, start, end, "b1", "compare").expect("undo");
        assert_eq!(undone, body);
    }

    #[test]
    fn undo_refuses_when_after_drifted() {
        let err = undo_span("abéé", 2, 4, "x", "nope").unwrap_err();
        assert_eq!(err, UNDO_BUFFER_CHANGED);
    }
}
