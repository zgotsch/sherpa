//! Sanitized activity events. HID samples never carry typed characters.

/// HID class used for presence and mechanical batching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HidKind {
    Key,
    Pointer,
    Click,
    Scroll,
}

/// One HID sample after the privacy filter. No unicode / typed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HidSample {
    pub kind: HidKind,
    /// Command-Z (undo) — keycode only, never the resulting buffer text.
    pub undo: bool,
    /// Backspace / forward-delete keycodes.
    pub delete: bool,
    /// Secure Event Input was on; sample must be dropped.
    pub secure: bool,
}

impl HidSample {
    pub fn key() -> Self {
        Self {
            kind: HidKind::Key,
            undo: false,
            delete: false,
            secure: false,
        }
    }

    pub fn delete() -> Self {
        Self {
            kind: HidKind::Key,
            undo: false,
            delete: true,
            secure: false,
        }
    }

    pub fn undo() -> Self {
        Self {
            kind: HidKind::Key,
            undo: true,
            delete: false,
            secure: false,
        }
    }

    pub fn scroll() -> Self {
        Self {
            kind: HidKind::Scroll,
            undo: false,
            delete: false,
            secure: false,
        }
    }

    pub fn pointer() -> Self {
        Self {
            kind: HidKind::Pointer,
            undo: false,
            delete: false,
            secure: false,
        }
    }
}

/// Allowlisted-app AX observation (title / error hint). Never carries buffer text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AxHint {
    pub pid: i32,
    pub title: Option<String>,
    pub error_hint: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivityEvent {
    Hid(HidSample),
    Focus {
        bundle_id: String,
        title: Option<String>,
        pid: Option<i32>,
        allowlisted: bool,
    },
    Ax(AxHint),
    Pause(bool),
    /// Synthetic clock advance used by replay and stall/AFK deadlines.
    Tick,
}

/// Why the decide loop woke. Idle waits produce [`Wake::Deadline`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    Hid,
    Focus,
    Ax,
    Control,
    Deadline,
}
