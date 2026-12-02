//! Dedicated Settings window (API key + dogfood config out of the portrait).
//!
//! Opened from the portrait **Settings** chip or the menu-bar tray.

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{
    App, AppHandle, AppSpec, Color, Cx, El, TextEdit, WindowHandle, WindowOptions, WindowSpec, col,
    el, row, text, text_input,
};

use crate::secrets::{self, ApiKeySource};

pub const SETTINGS_SIZE: (f32, f32) = (420.0, 360.0);
pub const SETTINGS_MIN: (f32, f32) = (360.0, 300.0);

const TITLEBAR_H: f32 = 38.0;

pub struct SettingsState {
    pub api_key_present: bool,
    pub api_key_source: Option<ApiKeySource>,
    pub api_key_draft: TextEdit,
    pub api_key_status: String,
}

/// Shared open/close bridge so portrait, tray, and coach can raise Settings.
#[derive(Clone, Default)]
pub struct SettingsBridge {
    window: Arc<Mutex<Option<WindowHandle>>>,
}

impl SettingsBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(&self, handle: WindowHandle) {
        if let Ok(mut slot) = self.window.lock() {
            *slot = Some(handle);
        }
    }

    pub fn open(&self) {
        if let Ok(guard) = self.window.lock()
            && let Some(handle) = guard.as_ref()
        {
            handle.open();
        }
    }
}

fn blank_secure_draft() -> TextEdit {
    TextEdit::new("").secure()
}

fn refresh_presence(s: &mut SettingsState) {
    s.api_key_source = secrets::api_key_source();
    s.api_key_present = s.api_key_source.is_some();
}

fn key_hint(s: &SettingsState) -> String {
    match s.api_key_source {
        Some(ApiKeySource::Keychain) => "Source: Keychain (com.zgotsch.sherpa)".into(),
        Some(ApiKeySource::Env) => "Source: env / .env OPENAI_API_KEY (Keychain preferred)".into(),
        None => "Source: missing — paste below or keep a gitignored .env".into(),
    }
}

fn meta(content: impl Into<String>, color: Color) -> El {
    text(content)
        .font(type_::LABEL)
        .color(color)
        .w_full()
        .wrap()
}

fn action_chip(label: &str, on_press: impl Fn(&mut SettingsState) + 'static) -> El {
    let t = tok::theme(true);
    el()
        .px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(tok::accent(1, true).alpha(0.18))
        .border(1.0, tok::accent(1, true))
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn view(s: &SettingsState, cx: &mut Cx<SettingsState>) -> El {
    let t = tok::theme(true);
    let insets = cx.chrome_insets();
    col()
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(
            el()
                .w_full()
                .h(insets.height.max(TITLEBAR_H))
                .border_sides([0.0, 0.0, 0.5, 0.0], t.card_border.alpha(0.7))
                .window_drag()
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .center()
                        .window_drag()
                        .child(
                            text("Settings")
                                .font(type_::LABEL)
                                .color(t.text_secondary),
                        ),
                ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .padding(16.0)
                .gap(12.0)
                .child(text("OpenAI API key").font(type_::TITLE).color(t.text))
                .child(meta(
                    "Paste once · saved to Keychain for Sherpa.app relaunches. Never logged.",
                    t.text_secondary,
                ))
                .child(meta(key_hint(s), t.text_secondary))
                .child(
                    text_input(&s.api_key_draft, type_::BODY)
                        .key("settings-api-key")
                        .single_line()
                        .secure()
                        .w_full()
                        .padding(8.0)
                        .radius(8.0)
                        .fill(t.card)
                        .border(1.0, t.card_border)
                        .placeholder("sk-…", t.text_secondary)
                        .label("OpenAI API key")
                        .on_edit(|s: &mut SettingsState| &mut s.api_key_draft),
                )
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .child(action_chip("Save to Keychain", |s| {
                            let draft = s.api_key_draft.text.trim().to_string();
                            s.api_key_draft = blank_secure_draft();
                            match secrets::save_api_key(&draft) {
                                Ok(()) => {
                                    refresh_presence(s);
                                    s.api_key_status = "Saved to Keychain.".into();
                                }
                                Err(err) => {
                                    s.api_key_status = format!("Save failed: {err}");
                                }
                            }
                        }))
                        .child(action_chip("Clear Keychain", |s| {
                            s.api_key_draft = blank_secure_draft();
                            match secrets::clear_api_key() {
                                Ok(()) => {
                                    refresh_presence(s);
                                    s.api_key_status = "Keychain item cleared.".into();
                                }
                                Err(err) => {
                                    s.api_key_status = format!("Clear failed: {err}");
                                }
                            }
                        }))
                        .child(action_chip("Refresh", |s| {
                            refresh_presence(s);
                            s.api_key_status = if s.api_key_present {
                                "Key visible to Sherpa.".into()
                            } else {
                                "Still missing — Save to Keychain or use .env.".into()
                            };
                        })),
                )
                .child(meta(s.api_key_status.as_str(), t.text_secondary))
                .child(meta(
                    "Dogfood tip: portrait Comment now forces a Speak this turn \
                     (bypasses Decisions Skip) while an allowlisted editor is focused.",
                    t.text_secondary,
                )),
        )
}

/// Build the hidden Settings secondary window and return (app handle, bridge).
pub fn attach(app: &mut App<crate::ui::State>) -> (AppHandle<SettingsState>, SettingsBridge) {
    let api_key_source = secrets::api_key_source();
    let api_key_present = api_key_source.is_some();
    let bridge = SettingsBridge::new();
    let bridge_for_ready = bridge.clone();

    let settings_app = App::new(AppSpec::new(
        "Sherpa Settings",
        SETTINGS_SIZE,
        || SettingsState {
            api_key_present: false,
            api_key_source: None,
            api_key_draft: blank_secure_draft(),
            api_key_status: String::new(),
        },
        view,
    ))
    .init(move || SettingsState {
        api_key_present,
        api_key_source,
        api_key_draft: blank_secure_draft(),
        api_key_status: if api_key_present {
            "Key visible to Sherpa.".into()
        } else {
            "Paste an OpenAI API key and Save to Keychain.".into()
        },
    })
    .window_options(WindowOptions {
        visible: false,
        resizable: true,
        min_size: Some(SETTINGS_MIN),
        ..Default::default()
    })
    .titlebar(rune::Titlebar::new(TITLEBAR_H))
    .on_ready(move |handle| {
        bridge_for_ready.bind(handle.clone());
    });

    let (settings_handle, window) = app.window(
        WindowSpec::from_app("settings", settings_app).options(WindowOptions {
            visible: false,
            resizable: true,
            min_size: Some(SETTINGS_MIN),
            ..Default::default()
        }),
    );
    // Bind immediately too — on_ready may race tray/portrait presses.
    bridge.bind(window);
    (settings_handle, bridge)
}

#[cfg(test)]
mod tests {
    #[test]
    fn settings_bridge_is_constructible() {
        let bridge = super::SettingsBridge::new();
        // No window yet — open is a no-op.
        bridge.open();
    }
}
