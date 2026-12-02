//! Dedicated Settings window — five sections in order:
//! Coach · Apps · Access · Input · Window.
//!
//! Opened from the portrait **Settings** chip or the menu-bar tray.
//! Always-on-top lives here (removed from the portrait chip). Strings are the
//! source of truth for Stageshow `sherpa-settings` copy.

use std::sync::{Arc, Mutex};

use rune::tok::{self, type_};
use rune::{
    App, AppHandle, AppSpec, Color, Cx, DisplayTarget, El, TextEdit, WindowHandle, WindowOptions,
    WindowSpec, col, el, row, text, text_input,
};

use crate::capture::{self, allowlist::AllowedApp};
use crate::prefs::{self, CoachMode, InterruptLevel, Prefs, WindowPosition, PRIVACY_STATEMENT};
use crate::secrets::{self, ApiKeySource};
use crate::ui;

pub const SETTINGS_SIZE: (f32, f32) = (440.0, 640.0);
pub const SETTINGS_MIN: (f32, f32) = (380.0, 520.0);

const TITLEBAR_H: f32 = 38.0;

pub struct SettingsState {
    pub api_key_present: bool,
    pub api_key_source: Option<ApiKeySource>,
    pub api_key_draft: TextEdit,
    pub api_key_status: String,
    pub prefs: Prefs,
    pub screen_status: String,
    pub screen_fix: String,
    pub mic_status: String,
    pub mic_fix: String,
    pub apps_status: String,
    pub portrait: Option<AppHandle<ui::State>>,
    pub portrait_window: Arc<Mutex<Option<WindowHandle>>>,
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

/// Deferred Input copy shown until voice ships. View must use this constant.
pub(crate) const INPUT_DEFERRED_COPY: &str =
    "Typing in the portrait for now. Voice comes later.";

/// What Access + Input sections render from the Settings view model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccessInputViewModel {
    pub screen_status: String,
    pub screen_fix: String,
    pub show_microphone: bool,
    pub input_note: &'static str,
}

/// Projection the Settings view uses for Access/Input (behavior surface for tests).
pub(crate) fn access_input_view_model(s: &SettingsState) -> AccessInputViewModel {
    AccessInputViewModel {
        screen_status: s.screen_status.clone(),
        screen_fix: s.screen_fix.clone(),
        show_microphone: !s.mic_status.is_empty() || !s.mic_fix.is_empty(),
        input_note: INPUT_DEFERRED_COPY,
    }
}

/// Apply Screen Recording / mic Access fields from classified permission probes.
/// Live `refresh_access` is the only production caller; tests inject probes.
pub(crate) fn apply_access_status(s: &mut SettingsState, granted: bool, settings_on: bool) {
    if granted {
        s.screen_status = "Screen Recording: on".into();
        s.screen_fix = "Sherpa can capture allowlisted editors.".into();
    } else if settings_on {
        s.screen_status = "Screen Recording needs a reset".into();
        s.screen_fix = "System Settings → Privacy & Security → Screen Recording → toggle Sherpa off, then on. Quit and reopen Sherpa, then Recheck.".into();
    } else {
        s.screen_status = "Screen Recording: off".into();
        s.screen_fix = "System Settings → Privacy & Security → Screen Recording → enable Sherpa, then return and Recheck.".into();
    }
    // Microphone deferred with voice — hide mic rows until then.
    s.mic_status.clear();
    s.mic_fix.clear();
}

fn refresh_presence(s: &mut SettingsState) {
    s.api_key_source = secrets::api_key_source();
    s.api_key_present = s.api_key_source.is_some();
}

fn refresh_access(s: &mut SettingsState) {
    refresh_presence(s);
    let granted = capture::screen_recording_granted();
    let packaged = capture::running_as_packaged_sherpa();
    let settings_on = packaged && capture::settings_appears_granted_for_sherpa() == Some(true);
    apply_access_status(s, granted, settings_on);
}

fn key_hint(s: &SettingsState) -> String {
    match s.api_key_source {
        Some(ApiKeySource::Keychain) => "API key: Keychain (com.zgotsch.sherpa)".into(),
        Some(ApiKeySource::Env) => "API key: env / .env OPENAI_API_KEY".into(),
        None => "API key: missing — paste below or keep a gitignored .env".into(),
    }
}

fn meta(content: impl Into<String>, color: Color) -> El {
    text(content)
        .font(type_::LABEL)
        .color(color)
        .w_full()
        .wrap()
}

fn section_title(label: &str, color: Color) -> El {
    text(label).font(type_::TITLE).color(color)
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

fn toggle_chip(label: &str, on: bool, on_press: impl Fn(&mut SettingsState) + 'static) -> El {
    let t = tok::theme(true);
    let fill = if on {
        tok::accent(1, true).alpha(0.28)
    } else {
        t.card
    };
    let border = if on {
        tok::accent(1, true)
    } else {
        t.card_border
    };
    el()
        .px(10.0)
        .py(6.0)
        .radius(8.0)
        .fill(fill)
        .border(1.0, border)
        .role("button")
        .label(label)
        .focusable(true)
        .on_press(on_press)
        .child(text(label).font(type_::LABEL).color(t.text))
}

fn apply_window_prefs(s: &SettingsState) {
    let Ok(guard) = s.portrait_window.lock() else {
        return;
    };
    let Some(handle) = guard.as_ref() else {
        return;
    };
    handle.set_always_on_top(s.prefs.always_on_top);
    handle.place(
        DisplayTarget::Primary,
        s.prefs.window_position.overlay_placement(),
    );
    if let Some(portrait) = &s.portrait {
        let on = s.prefs.always_on_top;
        portrait.update(move |st, _| {
            st.always_on_top = on;
        });
    }
}

fn persist(s: &mut SettingsState) {
    let snapshot = s.prefs.clone();
    s.prefs = prefs::update(|p| *p = snapshot);
}

fn view(s: &SettingsState, cx: &mut Cx<SettingsState>) -> El {
    let t = tok::theme(true);
    let insets = cx.chrome_insets();
    let mode = s.prefs.coach_mode;
    let interrupt = s.prefs.interrupt_level;
    let position = s.prefs.window_position;
    let always_on_top = s.prefs.always_on_top;
    let allowlist = s.prefs.allowlist.clone();
    let access = access_input_view_model(s);

    let mut apps_col = col().w_full().gap(6.0);
    for app in allowlist {
        let bundle = app.bundle_id.clone();
        apps_col = apps_col.child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    text(format!("{} ({})", app.display_name, app.bundle_id))
                        .font(type_::LABEL)
                        .color(t.text)
                        .grow(1.0)
                        .wrap(),
                )
                .child(action_chip("Remove", move |s| {
                    let removed = prefs::update(|p| {
                        let _ = capture::allowlist::remove_bundle(&bundle);
                        p.allowlist = capture::allowlist::current();
                        if p.allowlist.is_empty() {
                            p.allowlist = capture::allowlist::default_allowlist_entries();
                            capture::allowlist::install(p.allowlist.clone());
                        }
                    });
                    s.prefs = removed;
                    s.apps_status = format!("Removed {bundle}");
                })),
        );
    }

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
                .padding(14.0)
                .gap(14.0)
                // Privacy one-liner (replaces dogfood tip).
                .child(meta(PRIVACY_STATEMENT, t.text_secondary))
                // —— Coach ——
                .child(section_title("Coach", t.text))
                .child(meta(
                    format!(
                        "How Sherpa shows up · {}",
                        prefs::coach_mode().label()
                    ),
                    t.text_secondary,
                ))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .child(toggle_chip(CoachMode::Teaching.label(), mode == CoachMode::Teaching, |s| {
                            s.prefs.coach_mode = CoachMode::Teaching;
                            if let Some(portrait) = &s.portrait {
                                portrait.update(|st, _| {
                                    st.mode = CoachMode::Teaching;
                                });
                            }
                            persist(s);
                        }))
                        .child(toggle_chip(CoachMode::Reference.label(), mode == CoachMode::Reference, |s| {
                            s.prefs.coach_mode = CoachMode::Reference;
                            if let Some(portrait) = &s.portrait {
                                portrait.update(|st, _| {
                                    st.mode = CoachMode::Reference;
                                });
                            }
                            persist(s);
                        })),
                )
                .child(meta(
                    format!("Interrupt · {}", interrupt.label()),
                    t.text_secondary,
                ))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .child(toggle_chip(
                            InterruptLevel::OnlyWhenAsked.label(),
                            interrupt == InterruptLevel::OnlyWhenAsked,
                            |s| {
                                s.prefs.interrupt_level = InterruptLevel::OnlyWhenAsked;
                                persist(s);
                            },
                        ))
                        .child(toggle_chip(
                            InterruptLevel::AlsoWhenStuck.label(),
                            interrupt == InterruptLevel::AlsoWhenStuck,
                            |s| {
                                s.prefs.interrupt_level = InterruptLevel::AlsoWhenStuck;
                                persist(s);
                            },
                        ))
                        .child(toggle_chip(
                            InterruptLevel::AlsoWhenIErr.label(),
                            interrupt == InterruptLevel::AlsoWhenIErr,
                            |s| {
                                s.prefs.interrupt_level = InterruptLevel::AlsoWhenIErr;
                                persist(s);
                            },
                        )),
                )
                // —— Apps ——
                .child(section_title("Apps", t.text))
                .child(meta(
                    "Editors Sherpa may watch. Privacy gate checks this list on every capture.",
                    t.text_secondary,
                ))
                .child(apps_col)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .child(action_chip("Add frontmost app", |s| {
                            match capture::frontmost::frontmost_app() {
                                Ok(Some(front)) => {
                                    let app = AllowedApp::new(front.name, front.bundle_id.clone());
                                    let bundle = front.bundle_id;
                                    let added = prefs::update(|p| {
                                        let _ = capture::allowlist::add_app(app);
                                        p.allowlist = capture::allowlist::current();
                                    });
                                    s.prefs = added;
                                    s.apps_status = format!("Allowlist includes {bundle}");
                                }
                                Ok(None) => {
                                    s.apps_status = "No frontmost app to add.".into();
                                }
                                Err(err) => {
                                    s.apps_status = format!("Frontmost probe failed: {err}");
                                }
                            }
                        }))
                        .child(action_chip("Reset to six editors", |s| {
                            s.prefs = prefs::update(|p| {
                                p.allowlist = capture::allowlist::default_allowlist_entries();
                            });
                            s.apps_status = "Restored the six default editors.".into();
                        })),
                )
                .child(meta(s.apps_status.as_str(), t.text_secondary))
                // —— Access ——
                .child(section_title("Access", t.text))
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
                                    refresh_access(s);
                                    s.api_key_status = "Saved to Keychain.".into();
                                    if let Some(portrait) = &s.portrait {
                                        portrait.update(|st, _| {
                                            st.api_key_source = secrets::api_key_source();
                                            st.api_key_present = st.api_key_source.is_some();
                                        });
                                    }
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
                                    refresh_access(s);
                                    s.api_key_status = "Keychain item cleared.".into();
                                    if let Some(portrait) = &s.portrait {
                                        portrait.update(|st, _| {
                                            st.api_key_source = secrets::api_key_source();
                                            st.api_key_present = st.api_key_source.is_some();
                                        });
                                    }
                                }
                                Err(err) => {
                                    s.api_key_status = format!("Clear failed: {err}");
                                }
                            }
                        }))
                        .child(action_chip("Recheck access", |s| {
                            refresh_access(s);
                            s.api_key_status = if s.api_key_present {
                                "Key visible to Sherpa.".into()
                            } else {
                                "Still missing — Save to Keychain or use .env.".into()
                            };
                        })),
                )
                .child(meta(s.api_key_status.as_str(), t.text_secondary))
                .child(meta(access.screen_status.as_str(), t.text))
                .child(meta(access.screen_fix.as_str(), t.text_secondary))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .child(action_chip("Screen Recording…", |_| {
                            capture::open_screen_recording_settings();
                        })),
                )
                // —— Input ——
                .child(section_title("Input", t.text))
                .child(meta(access.input_note, t.text_secondary))
                // —— Window ——
                .child(section_title("Window", t.text))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .child(toggle_chip("Always on top", always_on_top, |s| {
                            s.prefs.always_on_top = !s.prefs.always_on_top;
                            persist(s);
                            apply_window_prefs(s);
                        })),
                )
                .child(meta(
                    format!("Position · {}", position.label()),
                    t.text_secondary,
                ))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .flex_wrap()
                        .child(toggle_chip(
                            WindowPosition::BottomRight.label(),
                            position == WindowPosition::BottomRight,
                            |s| {
                                s.prefs.window_position = WindowPosition::BottomRight;
                                persist(s);
                                apply_window_prefs(s);
                            },
                        ))
                        .child(toggle_chip(
                            WindowPosition::BottomLeft.label(),
                            position == WindowPosition::BottomLeft,
                            |s| {
                                s.prefs.window_position = WindowPosition::BottomLeft;
                                persist(s);
                                apply_window_prefs(s);
                            },
                        ))
                        .child(toggle_chip(
                            WindowPosition::TopRight.label(),
                            position == WindowPosition::TopRight,
                            |s| {
                                s.prefs.window_position = WindowPosition::TopRight;
                                persist(s);
                                apply_window_prefs(s);
                            },
                        ))
                        .child(toggle_chip(
                            WindowPosition::TopLeft.label(),
                            position == WindowPosition::TopLeft,
                            |s| {
                                s.prefs.window_position = WindowPosition::TopLeft;
                                persist(s);
                                apply_window_prefs(s);
                            },
                        )),
                ),
        )
}

/// Build the hidden Settings secondary window and return (app handle, bridge).
pub fn attach(
    app: &mut App<ui::State>,
    portrait_window: Arc<Mutex<Option<WindowHandle>>>,
) -> (AppHandle<SettingsState>, SettingsBridge) {
    let _ = prefs::init();
    let api_key_source = secrets::api_key_source();
    let api_key_present = api_key_source.is_some();
    let bridge = SettingsBridge::new();
    let bridge_for_ready = bridge.clone();
    let portrait_handle = app.handle();
    let portrait_window_for_init = Arc::clone(&portrait_window);

    let mut bootstrap = SettingsState {
        api_key_present,
        api_key_source,
        api_key_draft: blank_secure_draft(),
        api_key_status: if api_key_present {
            "Key visible to Sherpa.".into()
        } else {
            "Paste an OpenAI API key and Save to Keychain.".into()
        },
        prefs: prefs::current(),
        screen_status: String::new(),
        screen_fix: String::new(),
        mic_status: String::new(),
        mic_fix: String::new(),
        apps_status: String::new(),
        portrait: Some(portrait_handle),
        portrait_window: portrait_window_for_init,
    };
    refresh_access(&mut bootstrap);
    let init_state = bootstrap;

    let settings_app = App::new(AppSpec::new(
        "Sherpa Settings",
        SETTINGS_SIZE,
        || SettingsState {
            api_key_present: false,
            api_key_source: None,
            api_key_draft: blank_secure_draft(),
            api_key_status: String::new(),
            prefs: Prefs::default(),
            screen_status: String::new(),
            screen_fix: String::new(),
            mic_status: String::new(),
            mic_fix: String::new(),
            apps_status: String::new(),
            portrait: None,
            portrait_window: Arc::new(Mutex::new(None)),
        },
        view,
    ))
    .init(move || init_state)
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
    use super::*;

    fn sample_settings_state() -> SettingsState {
        SettingsState {
            api_key_present: false,
            api_key_source: None,
            api_key_draft: blank_secure_draft(),
            api_key_status: String::new(),
            prefs: Prefs::default(),
            screen_status: String::new(),
            screen_fix: String::new(),
            mic_status: "Microphone: not required yet".into(),
            mic_fix: "Voice input is not built. Sherpa will not ask for Microphone until that ships."
                .into(),
            apps_status: String::new(),
            portrait: None,
            portrait_window: Arc::new(Mutex::new(None)),
        }
    }

    #[test]
    fn settings_bridge_is_constructible() {
        let bridge = SettingsBridge::new();
        bridge.open();
    }

    #[test]
    fn access_copy_is_plain_and_hides_deferred_voice() {
        let mut s = sample_settings_state();
        // Stale mic stub copy must be cleared by the Access refresh path.
        assert!(!s.mic_status.is_empty());

        apply_access_status(&mut s, false, true);
        let mismatch = access_input_view_model(&s);
        assert_eq!(mismatch.screen_status, "Screen Recording needs a reset");
        assert!(
            !mismatch.screen_status.to_ascii_lowercase().contains("preflight"),
            "{}",
            mismatch.screen_status
        );
        assert!(
            !mismatch.screen_fix.to_ascii_lowercase().contains("preflight"),
            "{}",
            mismatch.screen_fix
        );
        assert!(
            !mismatch.show_microphone,
            "Settings Access must hide Microphone while voice is deferred"
        );
        assert!(s.mic_status.is_empty());
        assert!(s.mic_fix.is_empty());
        assert_eq!(mismatch.input_note, INPUT_DEFERRED_COPY);
        let input = mismatch.input_note.to_ascii_lowercase();
        assert!(!input.contains("stub"), "{input}");
        assert!(!input.contains("give me a hint"), "{input}");
        assert!(!input.contains("microphone"), "{input}");

        apply_access_status(&mut s, false, false);
        let off = access_input_view_model(&s);
        assert_eq!(off.screen_status, "Screen Recording: off");
        assert!(!off.show_microphone);
        assert_eq!(off.input_note, INPUT_DEFERRED_COPY);

        apply_access_status(&mut s, true, false);
        let on = access_input_view_model(&s);
        assert_eq!(on.screen_status, "Screen Recording: on");
        assert!(!on.show_microphone);
    }
}
