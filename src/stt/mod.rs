//! On-device speech-to-text for Right ⌥ hold-to-talk.
//!
//! Production uses Apple’s Speech framework with
//! `requiresOnDeviceRecognition = true` (no cloud transcription). Tests inject
//! a recording backend so behavior can be asserted without a microphone.

use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "macos")]
mod macos;

/// Microphone / speech authorization as Sherpa surfaces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicPermission {
    /// Not asked yet — first hold may prompt.
    Undetermined,
    /// Person denied; amber Access + notice.
    Denied,
    Granted,
}

impl MicPermission {
    pub fn is_granted(self) -> bool {
        matches!(self, Self::Granted)
    }

    pub fn needs_permission(self) -> bool {
        !matches!(self, Self::Granted)
    }
}

/// Why hold-to-talk cannot start a real listening session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    NeedsMicPermission,
    MicDenied,
    SpeechDenied,
    OnDeviceUnavailable,
    AlreadyListening,
    Engine(String),
}

impl StartError {
    pub fn notice(&self) -> String {
        match self {
            Self::NeedsMicPermission => {
                "Needs Microphone — allow Sherpa, then hold Right ⌥ again.".into()
            }
            Self::MicDenied => {
                "Microphone is off — Privacy & Security › Microphone › Sherpa.".into()
            }
            Self::SpeechDenied => {
                "Speech Recognition is off — Privacy & Security › Speech Recognition › Sherpa."
                    .into()
            }
            Self::OnDeviceUnavailable => {
                "On-device speech isn’t available for this Mac’s language.".into()
            }
            Self::AlreadyListening => "Already listening.".into(),
            Self::Engine(msg) => msg.clone(),
        }
    }
}

/// Result of ending a listen session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopResult {
    /// Final on-device transcript (may be empty).
    pub transcript: String,
    /// True only when audio was recognized by a real STT backend (never demo/fake).
    pub from_real_speech: bool,
}

/// Speech-input backend. Production = macOS on-device; tests = [`RecordingStt`].
pub trait SpeechInput: Send + Sync {
    fn mic_permission(&self) -> MicPermission;
    fn speech_permission(&self) -> MicPermission;
    /// Combined readiness for Settings Access (mic row).
    fn access_mic_permission(&self) -> MicPermission {
        match (self.mic_permission(), self.speech_permission()) {
            (MicPermission::Granted, MicPermission::Granted) => MicPermission::Granted,
            (MicPermission::Denied, _) | (_, MicPermission::Denied) => MicPermission::Denied,
            _ => MicPermission::Undetermined,
        }
    }
    fn on_device_available(&self) -> bool;
    /// Prompt only when undetermined (first use). No-op if already decided.
    fn request_permissions_if_needed(&self);
    fn start_listening(&self, on_partial: PartialCallback) -> Result<(), StartError>;
    fn stop_listening(&self) -> StopResult;
    fn is_listening(&self) -> bool;
}

pub type PartialCallback = Box<dyn Fn(String) + Send + Sync>;

/// Test double: only sends when `arm_transcript` was set (simulates real speech).
#[cfg(test)]
pub struct RecordingStt {
    mic: Mutex<MicPermission>,
    speech: Mutex<MicPermission>,
    on_device: Mutex<bool>,
    listening: Mutex<bool>,
    /// When set before stop, treated as real speech.
    armed: Mutex<Option<String>>,
    partials: Mutex<Vec<String>>,
    started: Mutex<u32>,
    stopped: Mutex<u32>,
    requested: Mutex<u32>,
}

#[cfg(test)]
impl Default for RecordingStt {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
impl RecordingStt {
    pub fn new() -> Self {
        Self {
            mic: Mutex::new(MicPermission::Granted),
            speech: Mutex::new(MicPermission::Granted),
            on_device: Mutex::new(true),
            listening: Mutex::new(false),
            armed: Mutex::new(None),
            partials: Mutex::new(Vec::new()),
            started: Mutex::new(0),
            stopped: Mutex::new(0),
            requested: Mutex::new(0),
        }
    }

    pub fn with_mic(self, p: MicPermission) -> Self {
        *self.mic.lock().unwrap_or_else(|e| e.into_inner()) = p;
        self
    }

    #[allow(dead_code)]
    pub fn with_speech(self, p: MicPermission) -> Self {
        *self.speech.lock().unwrap_or_else(|e| e.into_inner()) = p;
        self
    }

    pub fn with_on_device(self, ok: bool) -> Self {
        *self.on_device.lock().unwrap_or_else(|e| e.into_inner()) = ok;
        self
    }

    /// Arm a transcript that `stop_listening` will return as real speech.
    pub fn arm_transcript(&self, text: impl Into<String>) {
        *self.armed.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.into());
    }

    pub fn start_count(&self) -> u32 {
        *self.started.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[allow(dead_code)]
    pub fn stop_count(&self) -> u32 {
        *self.stopped.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[allow(dead_code)]
    pub fn request_count(&self) -> u32 {
        *self.requested.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
impl SpeechInput for RecordingStt {
    fn mic_permission(&self) -> MicPermission {
        *self.mic.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn speech_permission(&self) -> MicPermission {
        *self.speech.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn on_device_available(&self) -> bool {
        *self.on_device.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn request_permissions_if_needed(&self) {
        *self.requested.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        let mut mic = self.mic.lock().unwrap_or_else(|e| e.into_inner());
        if *mic == MicPermission::Undetermined {
            *mic = MicPermission::Granted;
        }
        let mut speech = self.speech.lock().unwrap_or_else(|e| e.into_inner());
        if *speech == MicPermission::Undetermined {
            *speech = MicPermission::Granted;
        }
    }

    fn start_listening(&self, on_partial: PartialCallback) -> Result<(), StartError> {
        if *self.listening.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(StartError::AlreadyListening);
        }
        match self.mic_permission() {
            MicPermission::Undetermined => return Err(StartError::NeedsMicPermission),
            MicPermission::Denied => return Err(StartError::MicDenied),
            MicPermission::Granted => {}
        }
        match self.speech_permission() {
            MicPermission::Undetermined => return Err(StartError::NeedsMicPermission),
            MicPermission::Denied => return Err(StartError::SpeechDenied),
            MicPermission::Granted => {}
        }
        if !self.on_device_available() {
            return Err(StartError::OnDeviceUnavailable);
        }
        *self.listening.lock().unwrap_or_else(|e| e.into_inner()) = true;
        *self.started.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        if let Some(text) = self.armed.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            on_partial(text.clone());
            self.partials
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(text);
        }
        Ok(())
    }

    fn stop_listening(&self) -> StopResult {
        let was = *self.listening.lock().unwrap_or_else(|e| e.into_inner());
        *self.listening.lock().unwrap_or_else(|e| e.into_inner()) = false;
        if was {
            *self.stopped.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        }
        let transcript = self
            .armed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_default();
        let from_real_speech = was && !transcript.trim().is_empty();
        StopResult {
            transcript,
            from_real_speech,
        }
    }

    fn is_listening(&self) -> bool {
        *self.listening.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Unavailable / non-macOS stub — never claims speech worked.
#[cfg(not(target_os = "macos"))]
pub struct UnavailableStt;

#[cfg(not(target_os = "macos"))]
impl SpeechInput for UnavailableStt {
    fn mic_permission(&self) -> MicPermission {
        MicPermission::Denied
    }
    fn speech_permission(&self) -> MicPermission {
        MicPermission::Denied
    }
    fn on_device_available(&self) -> bool {
        false
    }
    fn request_permissions_if_needed(&self) {}
    fn start_listening(&self, _: PartialCallback) -> Result<(), StartError> {
        Err(StartError::OnDeviceUnavailable)
    }
    fn stop_listening(&self) -> StopResult {
        StopResult {
            transcript: String::new(),
            from_real_speech: false,
        }
    }
    fn is_listening(&self) -> bool {
        false
    }
}

static BACKEND: OnceLock<Mutex<Option<Box<dyn SpeechInput>>>> = OnceLock::new();

fn slot() -> &'static Mutex<Option<Box<dyn SpeechInput>>> {
    BACKEND.get_or_init(|| Mutex::new(None))
}

fn ensure_default() {
    let mut guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        #[cfg(target_os = "macos")]
        {
            *guard = Some(Box::new(macos::MacOsStt::new()));
        }
        #[cfg(not(target_os = "macos"))]
        {
            *guard = Some(Box::new(UnavailableStt));
        }
    }
}

/// Install a test backend (replaces production). Call only under `SHERPA_TEST_MODE`.
#[cfg(test)]
pub fn install_for_test(backend: Box<dyn SpeechInput>) {
    *slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(backend);
}

#[cfg(test)]
pub fn reset_for_test() {
    *slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn with_backend<R>(f: impl FnOnce(&dyn SpeechInput) -> R) -> R {
    ensure_default();
    let guard = slot().lock().unwrap_or_else(|e| e.into_inner());
    match guard.as_ref() {
        Some(backend) => f(backend.as_ref()),
        None => unreachable!("stt backend installed by ensure_default"),
    }
}

pub fn mic_permission() -> MicPermission {
    with_backend(|b| b.access_mic_permission())
}

/// Speech Recognition TCC only (Settings Access row).
pub fn speech_permission() -> MicPermission {
    with_backend(|b| b.speech_permission())
}

pub fn on_device_available() -> bool {
    with_backend(|b| b.on_device_available())
}

pub fn request_permissions_if_needed() {
    with_backend(|b| b.request_permissions_if_needed())
}

pub fn start_listening(on_partial: PartialCallback) -> Result<(), StartError> {
    with_backend(|b| b.start_listening(on_partial))
}

pub fn stop_listening() -> StopResult {
    with_backend(|b| b.stop_listening())
}

pub fn is_listening() -> bool {
    with_backend(|b| b.is_listening())
}

/// Open System Settings → Privacy › Microphone (best-effort).
pub fn open_microphone_settings() {
    #[cfg(target_os = "macos")]
    {
        let urls = [
            "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Microphone",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_stt_only_marks_real_speech_when_armed() {
        let stt = RecordingStt::new();
        assert!(stt.start_listening(Box::new(|_| {})).is_ok());
        let empty = stt.stop_listening();
        assert!(!empty.from_real_speech);
        assert!(empty.transcript.is_empty());

        stt.arm_transcript("sort by custom comparison");
        assert!(stt.start_listening(Box::new(|_| {})).is_ok());
        let got = stt.stop_listening();
        assert!(got.from_real_speech);
        assert_eq!(got.transcript, "sort by custom comparison");
    }

    #[test]
    fn undetermined_mic_does_not_start_without_request() {
        let stt = RecordingStt::new().with_mic(MicPermission::Undetermined);
        let err = stt.start_listening(Box::new(|_| {}));
        assert_eq!(err, Err(StartError::NeedsMicPermission));
        assert_eq!(stt.start_count(), 0);
    }

    #[test]
    fn denied_and_no_on_device_are_honest() {
        let denied = RecordingStt::new().with_mic(MicPermission::Denied);
        assert_eq!(
            denied.start_listening(Box::new(|_| {})),
            Err(StartError::MicDenied)
        );
        let cloud = RecordingStt::new().with_on_device(false);
        assert_eq!(
            cloud.start_listening(Box::new(|_| {})),
            Err(StartError::OnDeviceUnavailable)
        );
    }

    #[test]
    fn hold_release_with_recording_stt_queues_only_real_speech() {
        install_for_test(Box::new(RecordingStt::new()));
        let backend = RecordingStt::new();
        backend.arm_transcript("fix the sort");
        install_for_test(Box::new(backend));

        let mut state = crate::interactions::InteractionState::default();
        assert_eq!(
            crate::interactions::begin_hold(
                &mut state,
                crate::prefs::InputModality::VoiceAndTyping,
                false,
                false,
                false,
            ),
            crate::interactions::HoldOutcome::StartStt
        );
        assert!(start_listening(Box::new(|_| {})).is_ok());
        assert!(is_listening());
        let stop = stop_listening();
        let release = crate::interactions::finish_listening(&mut state, Some(stop));
        assert!(crate::interactions::may_send_heard_as_ask(&release));
        reset_for_test();
    }
}
