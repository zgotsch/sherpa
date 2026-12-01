//! Sherpa — macOS pair-coach companion.
//!
//! Allowlisted editors only → window capture → OpenAI Decisions
//! speak/skip (+ optional highlight) → commentary / transient attention overlay.

mod attention;
mod capture;
mod coach;
mod openai;
mod overlay;
mod secrets;
mod ui;

use std::sync::{Arc, Mutex};

use rune::{App, AppSpec, WindowHandle, WindowOptions};

use crate::coach::ControlFlags;
use crate::overlay::AttentionOverlay;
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
        flags: Arc::new(ControlFlags::default()),
    }
}

fn main() {
    let window: Arc<Mutex<Option<WindowHandle>>> = Arc::new(Mutex::new(None));
    let window_for_ready = Arc::clone(&window);
    let flags = Arc::new(ControlFlags::default());
    let flags_for_init = Arc::clone(&flags);
    let api_key_present = secrets::resolve_api_key().is_some();

    let mut app = App::new(AppSpec::new(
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
        flags: flags_for_init,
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
    });

    let attention = AttentionOverlay::attach(&mut app);
    let app_handle = app.handle();
    coach::spawn(app_handle, flags, attention);
    app.run();
}
