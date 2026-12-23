//! Drop HID / AX / focus samples that fail the allowlist + pause + secure-input gate.

use super::event::{ActivityEvent, HidSample};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyDrop {
    Paused,
    NotAllowlisted,
    SecureInput,
}

#[derive(Debug, Clone)]
pub struct PrivacyGate {
    pub paused: bool,
    pub allowlisted: bool,
    pub secure_input: bool,
}

impl PrivacyGate {
    pub fn live(paused: bool, allowlisted: bool, secure_input: bool) -> Self {
        Self {
            paused,
            allowlisted,
            secure_input,
        }
    }

    /// `None` means the event may enter the open batch / SQLite buffer.
    pub fn admit(&self, event: &ActivityEvent) -> Result<(), PrivacyDrop> {
        if self.paused {
            return Err(PrivacyDrop::Paused);
        }
        match event {
            ActivityEvent::Pause(_) | ActivityEvent::Tick => Ok(()),
            ActivityEvent::Hid(sample) => self.admit_hid(sample),
            ActivityEvent::Focus { allowlisted, .. } => {
                if *allowlisted {
                    Ok(())
                } else {
                    Err(PrivacyDrop::NotAllowlisted)
                }
            }
            ActivityEvent::Ax(_) => {
                if self.allowlisted {
                    Ok(())
                } else {
                    Err(PrivacyDrop::NotAllowlisted)
                }
            }
        }
    }

    fn admit_hid(&self, sample: &HidSample) -> Result<(), PrivacyDrop> {
        if sample.secure || self.secure_input {
            return Err(PrivacyDrop::SecureInput);
        }
        if !self.allowlisted {
            return Err(PrivacyDrop::NotAllowlisted);
        }
        Ok(())
    }
}

/// True when a stored summary looks like raw typed characters rather than a count.
pub fn summary_has_typed_chars(summary: &str) -> bool {
    // Compact summaries use tokens like `key×12` / `del×3`. Quoted or `typed:` payloads are banned.
    let lower = summary.to_ascii_lowercase();
    lower.contains("typed:")
        || lower.contains("chars:")
        || lower.contains("unicode:")
        || summary.contains('"')
}
