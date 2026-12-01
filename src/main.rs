//! Sherpa — macOS pair-coach companion (MVP scaffold).
//!
//! Portrait window chrome is live. Capture and OpenAI paths are stubbed behind
//! traits so the next milestones can fill them without reshaping the UI shell.

#![forbid(unsafe_code)]

mod capture;
mod openai;
mod secrets;
mod ui;

use std::sync::{Arc, Mutex};

use rune::{App, AppSpec, WindowHandle, WindowOptions};

use crate::capture::{CaptureBackend, StubCaptureBackend};
use crate::openai::{
    CommentaryClient, CommentaryRequest, DecisionsClient, DecisionsRequest, SpeakDecision,
    StubCommentaryClient, StubDecisionsClient,
};
use crate::ui::{PrivacyStatus, State, view};

fn placeholder_state() -> State {
    State {
        muted: false,
        paused: false,
        always_on_top: false,
        privacy: PrivacyStatus::Idle,
        comment: ui::PLACEHOLDER_COMMENT.to_string(),
        api_key_present: false,
        last_frontmost: None,
        window: Arc::new(Mutex::new(None)),
    }
}

/// Keeps stub modules linked and documents the intended control-plane call order.
fn scaffold_loop_touchpoints() {
    let backend = StubCaptureBackend::default();
    let _ = CaptureBackend::frontmost_app(&backend);
    let decisions = StubDecisionsClient;
    let commentary = StubCommentaryClient;
    let req = DecisionsRequest::speak_gate("data:image/png;base64,", "Zed", Some("main.rs"));
    let _ = DecisionsClient::decide(&decisions, &req);
    let speak = SpeakDecision::Speak {
        situation: "exploring".into(),
        confidence: 0.8,
    };
    let c_req = CommentaryRequest::tech_lead_blurb("data:image/png;base64,", "Zed", &speak);
    let _ = CommentaryClient::generate(&commentary, &c_req);
}

fn main() {
    let window: Arc<Mutex<Option<WindowHandle>>> = Arc::new(Mutex::new(None));
    let window_for_ready = Arc::clone(&window);
    let api_key_present = secrets::resolve_api_key().is_some();

    // Touch stubs so `cargo check` keeps the scaffolding honest without network I/O.
    scaffold_loop_touchpoints();

    App::new(AppSpec::new(
        "Sherpa",
        ui::PORTRAIT_SIZE,
        placeholder_state,
        view,
    ))
    .init(move || State {
        muted: false,
        paused: false,
        always_on_top: false,
        privacy: PrivacyStatus::Idle,
        comment: ui::PLACEHOLDER_COMMENT.to_string(),
        api_key_present,
        last_frontmost: None,
        window: Arc::clone(&window),
    })
    .window_options(WindowOptions {
        always_on_top: false,
        resizable: true,
        min_size: Some(ui::PORTRAIT_MIN),
        max_size: Some(ui::PORTRAIT_MAX),
        ..Default::default()
    })
    .on_ready(move |handle| {
        if let Ok(mut slot) = window_for_ready.lock() {
            *slot = Some(handle.clone());
        }
    })
    .run();
}
