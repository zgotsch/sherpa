//! macOS on-device STT via SFSpeechRecognizer + AVAudioEngine.
//!
//! Always sets `requiresOnDeviceRecognition = true`. If the recognizer cannot
//! run on-device, start fails honestly (no cloud fallback).

#![cfg(target_os = "macos")]

use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_avf_audio::{
    AVAudioApplication, AVAudioApplicationRecordPermission, AVAudioEngine, AVAudioPCMBuffer,
    AVAudioTime,
};
use objc2_foundation::{NSError, NSLocale};
use objc2_speech::{
    SFSpeechAudioBufferRecognitionRequest, SFSpeechRecognitionResult, SFSpeechRecognizer,
    SFSpeechRecognizerAuthorizationStatus, SFSpeechRecognitionTask,
};

use super::{MicPermission, PartialCallback, SpeechInput, StartError, StopResult};

type TapBlock = RcBlock<dyn Fn(NonNull<AVAudioPCMBuffer>, NonNull<AVAudioTime>)>;
type ResultBlock = RcBlock<dyn Fn(*mut SFSpeechRecognitionResult, *mut NSError)>;

struct LiveSession {
    engine: Retained<AVAudioEngine>,
    request: Retained<SFSpeechAudioBufferRecognitionRequest>,
    task: Retained<SFSpeechRecognitionTask>,
    /// Kept alive for the audio-thread tap callback.
    _tap: TapBlock,
    /// Kept alive for Speech result callbacks.
    _handler: ResultBlock,
    transcript: Arc<Mutex<String>>,
}

// SAFETY: start/stop are serialized on `session`; Apple documents audio-thread taps.
unsafe impl Send for LiveSession {}
unsafe impl Sync for LiveSession {}

pub struct MacOsStt {
    session: Mutex<Option<LiveSession>>,
}

impl MacOsStt {
    pub fn new() -> Self {
        Self {
            session: Mutex::new(None),
        }
    }
}

fn map_mic(p: AVAudioApplicationRecordPermission) -> MicPermission {
    if p == AVAudioApplicationRecordPermission::Granted {
        MicPermission::Granted
    } else if p == AVAudioApplicationRecordPermission::Denied {
        MicPermission::Denied
    } else {
        MicPermission::Undetermined
    }
}

fn map_speech(s: SFSpeechRecognizerAuthorizationStatus) -> MicPermission {
    match s {
        SFSpeechRecognizerAuthorizationStatus::Authorized => MicPermission::Granted,
        SFSpeechRecognizerAuthorizationStatus::Denied
        | SFSpeechRecognizerAuthorizationStatus::Restricted => MicPermission::Denied,
        _ => MicPermission::Undetermined,
    }
}

fn current_mic() -> MicPermission {
    let app = unsafe { AVAudioApplication::sharedInstance() };
    map_mic(unsafe { app.recordPermission() })
}

fn current_speech() -> MicPermission {
    map_speech(unsafe { SFSpeechRecognizer::authorizationStatus() })
}

fn make_recognizer() -> Option<Retained<SFSpeechRecognizer>> {
    let locale = NSLocale::currentLocale();
    unsafe { SFSpeechRecognizer::initWithLocale(SFSpeechRecognizer::alloc(), &locale) }
}

impl SpeechInput for MacOsStt {
    fn mic_permission(&self) -> MicPermission {
        current_mic()
    }

    fn speech_permission(&self) -> MicPermission {
        current_speech()
    }

    fn on_device_available(&self) -> bool {
        let Some(recognizer) = make_recognizer() else {
            return false;
        };
        unsafe { recognizer.isAvailable() && recognizer.supportsOnDeviceRecognition() }
    }

    fn request_permissions_if_needed(&self) {
        if current_mic() == MicPermission::Undetermined {
            let block = RcBlock::new(|_: Bool| {});
            unsafe {
                AVAudioApplication::requestRecordPermissionWithCompletionHandler(&block);
            }
        }
        if current_speech() == MicPermission::Undetermined {
            let block = RcBlock::new(|_: SFSpeechRecognizerAuthorizationStatus| {});
            unsafe {
                SFSpeechRecognizer::requestAuthorization(&block);
            }
        }
    }

    fn start_listening(&self, on_partial: PartialCallback) -> Result<(), StartError> {
        {
            let guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_some() {
                return Err(StartError::AlreadyListening);
            }
        }

        match current_mic() {
            MicPermission::Undetermined => return Err(StartError::NeedsMicPermission),
            MicPermission::Denied => return Err(StartError::MicDenied),
            MicPermission::Granted => {}
        }
        match current_speech() {
            MicPermission::Undetermined => return Err(StartError::NeedsMicPermission),
            MicPermission::Denied => return Err(StartError::SpeechDenied),
            MicPermission::Granted => {}
        }

        let Some(recognizer) = make_recognizer() else {
            return Err(StartError::OnDeviceUnavailable);
        };
        if !unsafe { recognizer.supportsOnDeviceRecognition() } {
            return Err(StartError::OnDeviceUnavailable);
        }
        if !unsafe { recognizer.isAvailable() } {
            return Err(StartError::Engine(
                "Speech recognizer isn’t available right now.".into(),
            ));
        }

        let request = unsafe { SFSpeechAudioBufferRecognitionRequest::new() };
        unsafe {
            request.setShouldReportPartialResults(true);
            request.setRequiresOnDeviceRecognition(true);
        }

        let transcript = Arc::new(Mutex::new(String::new()));
        let transcript_for_handler = Arc::clone(&transcript);
        let on_partial = Arc::new(on_partial);
        let on_partial_handler = Arc::clone(&on_partial);

        let handler: ResultBlock = RcBlock::new(
            move |result: *mut SFSpeechRecognitionResult, _error: *mut NSError| {
                if result.is_null() {
                    return;
                }
                let result = unsafe { &*result };
                let text = unsafe { result.bestTranscription().formattedString() }.to_string();
                if let Ok(mut slot) = transcript_for_handler.lock() {
                    *slot = text.clone();
                }
                on_partial_handler(text);
            },
        );

        let task = unsafe {
            recognizer.recognitionTaskWithRequest_resultHandler(&request, &handler)
        };

        let engine = unsafe { AVAudioEngine::new() };
        let input = unsafe { engine.inputNode() };
        let format = unsafe { input.outputFormatForBus(0) };

        let request_for_tap = request.clone();
        let tap: TapBlock = RcBlock::new(
            move |buffer: NonNull<AVAudioPCMBuffer>, _when: NonNull<AVAudioTime>| {
                let buffer = unsafe { buffer.as_ref() };
                unsafe {
                    request_for_tap.appendAudioPCMBuffer(buffer);
                }
            },
        );

        unsafe {
            // installTap copies/retains the block; we also keep `_tap` for the session.
            input.installTapOnBus_bufferSize_format_block(
                0,
                1024,
                Some(&format),
                RcBlock::as_ptr(&tap),
            );
            engine.prepare();
        }
        if let Err(err) = unsafe { engine.startAndReturnError() } {
            let msg = err.localizedDescription().to_string();
            unsafe {
                input.removeTapOnBus(0);
            }
            return Err(StartError::Engine(format!(
                "Couldn't start the microphone: {msg}"
            )));
        }

        let mut guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(LiveSession {
            engine,
            request,
            task,
            _tap: tap,
            _handler: handler,
            transcript,
        });
        Ok(())
    }

    fn stop_listening(&self) -> StopResult {
        let session = {
            let mut guard = self.session.lock().unwrap_or_else(|e| e.into_inner());
            guard.take()
        };
        let Some(session) = session else {
            return StopResult {
                transcript: String::new(),
                from_real_speech: false,
            };
        };

        let input = unsafe { session.engine.inputNode() };
        unsafe {
            input.removeTapOnBus(0);
            session.engine.stop();
            session.request.endAudio();
            // Prefer finish so the final result can settle; cancel if hang.
            session.task.finish();
        }
        // Brief yield for the final handler — hold-to-talk already has the
        // latest partial in `transcript` from on-device partials.
        std::thread::sleep(std::time::Duration::from_millis(30));
        unsafe {
            session.task.cancel();
        }

        let transcript = session
            .transcript
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .trim()
            .to_string();
        let from_real_speech = !transcript.is_empty();
        StopResult {
            transcript,
            from_real_speech,
        }
    }

    fn is_listening(&self) -> bool {
        self.session
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }
}
