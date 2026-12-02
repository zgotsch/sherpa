//! Week-one spoken commentary via macOS `say` (system speech).
//!
//! Speaks only when the coach shows a real comment. Pause stops any in-flight
//! utterance and blocks new ones.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};

static SPEAKER: OnceLock<Speaker> = OnceLock::new();

pub fn speaker() -> &'static Speaker {
    SPEAKER.get_or_init(Speaker::new)
}

pub struct Speaker {
    child: Mutex<Option<Child>>,
}

impl Speaker {
    fn new() -> Self {
        Self {
            child: Mutex::new(None),
        }
    }

    /// Speak `text` if non-empty. Replaces any current utterance.
    /// TTS / `say` deferred to v2 — portrait Sherpa card is the surface for now.
    #[allow(dead_code)]
    pub fn speak(&self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed == "(no comment text)" {
            return;
        }
        self.stop();

        let mut child = match Command::new("say")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(err) => {
                eprintln!("sherpa: system speech (`say`) unavailable: {err}");
                return;
            }
        };

        if let Some(mut stdin) = child.stdin.take()
            && let Err(err) = stdin.write_all(trimmed.as_bytes())
        {
            eprintln!("sherpa: speech stdin write failed: {err}");
            let _ = child.kill();
            let _ = child.wait();
            return;
        }
        // Dropping stdin (above) closes the pipe so `say` starts speaking.

        if let Ok(mut slot) = self.child.lock() {
            *slot = Some(child);
        }
    }

    /// Stop any in-flight utterance (pause / new comment / shutdown).
    pub fn stop(&self) {
        let Ok(mut slot) = self.child.lock() else {
            return;
        };
        if let Some(mut child) = slot.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_placeholder_are_noops() {
        let s = Speaker::new();
        s.speak("");
        s.speak("   ");
        s.speak("(no comment text)");
        assert!(s.child.lock().ok().is_some_and(|c| c.is_none()));
    }
}
