//! Opt-in live pipeline visibility.
//!
//! Off by default. Settings → General persists the toggle in SQLite.
//! `SHERPA_DEBUG=1` enables the strip for that run without writing prefs.
//! Snapshots are published from the real decide loop / activity engine.

use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::activity::{ActivityEngine, Presence};
use crate::prefs::{self, InterruptLevel};

/// Last automatic judge, as shown in the debug strip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LastJudge {
    NoneYet,
    Spoke { reason: String, stamp: String },
    Quiet { reason: String, stamp: String },
    Error { reason: String, stamp: String },
}

impl LastJudge {
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::NoneYet => "none yet",
            Self::Spoke { .. } => "spoke",
            Self::Quiet { .. } => "stayed quiet",
            Self::Error { .. } => "error",
        }
    }

    fn reason(&self) -> &str {
        match self {
            Self::NoneYet => "",
            Self::Spoke { reason, .. }
            | Self::Quiet { reason, .. }
            | Self::Error { reason, .. } => reason,
        }
    }

    fn stamp(&self) -> &str {
        match self {
            Self::NoneYet => "",
            Self::Spoke { stamp, .. } | Self::Quiet { stamp, .. } | Self::Error { stamp, .. } => {
                stamp
            }
        }
    }

    fn wire_kind(&self) -> &'static str {
        match self {
            Self::NoneYet => "none_yet",
            Self::Spoke { .. } => "spoke",
            Self::Quiet { .. } => "quiet",
            Self::Error { .. } => "error",
        }
    }
}

/// Live runtime snapshot. Built from the real engine + decide-loop flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugSnapshot {
    pub focused_app: Option<String>,
    pub allowlisted: bool,
    pub interrupt: InterruptLevel,
    pub incoming_events: u64,
    pub batch_events: usize,
    pub presence: Presence,
    pub paused: bool,
    pub gates: Vec<&'static str>,
    pub last_judge: LastJudge,
}

impl Default for DebugSnapshot {
    fn default() -> Self {
        Self {
            focused_app: None,
            allowlisted: false,
            interrupt: InterruptLevel::OnlyWhenAsked,
            incoming_events: 0,
            batch_events: 0,
            presence: Presence::Present,
            paused: false,
            gates: Vec::new(),
            last_judge: LastJudge::NoneYet,
        }
    }
}

impl DebugSnapshot {
    pub fn to_json(&self) -> Value {
        json!({
            "focused_app": self.focused_app,
            "allowlisted": self.allowlisted,
            "interrupt": interrupt_wire(self.interrupt),
            "incoming_events": self.incoming_events,
            "batch_events": self.batch_events,
            "presence": self.presence.wire(),
            "paused": self.paused,
            "gates": self.gates,
            "judge": {
                "kind": self.last_judge.wire_kind(),
                "reason": self.last_judge.reason(),
                "stamp": self.last_judge.stamp(),
            },
        })
    }
}

/// Compact rows the portrait strip renders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugView {
    pub summary: String,
    pub focused: String,
    pub interrupt: String,
    pub events: String,
    pub window: String,
    pub gate: String,
    pub judge: String,
}

static LIVE: OnceLock<Mutex<DebugSnapshot>> = OnceLock::new();
static LAST_JUDGE: OnceLock<Mutex<LastJudge>> = OnceLock::new();

fn live_slot() -> &'static Mutex<DebugSnapshot> {
    LIVE.get_or_init(|| Mutex::new(DebugSnapshot::default()))
}

fn judge_slot() -> &'static Mutex<LastJudge> {
    LAST_JUDGE.get_or_init(|| Mutex::new(LastJudge::NoneYet))
}

fn env_flag(name: &str) -> bool {
    env_flag_enabled(&std::env::var(name).unwrap_or_default())
}

/// Parse a `SHERPA_DEBUG` value without reading process env.
pub fn env_flag_enabled(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// Effective debug chrome from explicit env + pref bits. Tests pass these in.
pub fn enabled_from(env_on: bool, pref_on: bool) -> bool {
    env_on || pref_on
}

/// `SHERPA_DEBUG=1` turns the strip on for this process only.
pub fn env_override() -> bool {
    env_flag("SHERPA_DEBUG")
}

/// Effective debug chrome: env override or the persisted Settings toggle.
pub fn enabled() -> bool {
    enabled_from(env_override(), prefs::debug_mode())
}

pub fn current() -> DebugSnapshot {
    live_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Overlay a live interrupt onto a published snapshot.
/// The decide loop can sleep up to 30s, so the strip must not wait for the next turn.
pub fn with_interrupt(mut snapshot: DebugSnapshot, interrupt: InterruptLevel) -> DebugSnapshot {
    snapshot.interrupt = interrupt;
    snapshot.gates.retain(|gate| *gate != "only_when_asked");
    if matches!(interrupt, InterruptLevel::OnlyWhenAsked) {
        let idx = snapshot
            .gates
            .iter()
            .position(|gate| *gate == "cooldown" || *gate == "AFK")
            .unwrap_or(snapshot.gates.len());
        snapshot.gates.insert(idx, "only_when_asked");
    }
    snapshot
}

/// Overlay live hook gates onto a published snapshot.
/// The decide loop can sleep up to 30s, so `hid_tap_off` / `ax_off` must follow
/// the same `HookHealth` the portrait banner reads, not the last published turn.
pub fn with_hooks(
    mut snapshot: DebugSnapshot,
    hooks: crate::hook_health::HookHealth,
) -> DebugSnapshot {
    snapshot
        .gates
        .retain(|gate| *gate != "hid_tap_off" && *gate != "ax_off");
    let mut gates = hooks.debug_gates();
    gates.append(&mut snapshot.gates);
    snapshot.gates = gates;
    snapshot
}

/// Published snapshot with the current Settings interrupt and live hook health.
pub fn with_live_overlays(snapshot: DebugSnapshot) -> DebugSnapshot {
    with_hooks(
        with_interrupt(snapshot, prefs::interrupt_level()),
        crate::hook_health::HookHealth::live(),
    )
}

/// Last published snapshot with live interrupt and live hook gates applied.
pub fn live_snapshot() -> DebugSnapshot {
    with_live_overlays(current())
}

pub fn publish(snapshot: DebugSnapshot) {
    *live_slot().lock().unwrap_or_else(|e| e.into_inner()) = snapshot;
}

pub fn last_judge() -> LastJudge {
    judge_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

pub fn note_judge_spoke(reason: impl AsRef<str>) {
    note_judge(LastJudge::Spoke {
        reason: clip_reason(reason.as_ref()),
        stamp: wall_stamp(),
    });
}

pub fn note_judge_quiet(reason: impl AsRef<str>) {
    note_judge(LastJudge::Quiet {
        reason: clip_reason(reason.as_ref()),
        stamp: wall_stamp(),
    });
}

pub fn note_judge_error(reason: impl AsRef<str>) {
    note_judge(LastJudge::Error {
        reason: clip_reason(reason.as_ref()),
        stamp: wall_stamp(),
    });
}

fn note_judge(value: LastJudge) {
    *judge_slot().lock().unwrap_or_else(|e| e.into_inner()) = value;
}

/// Build a snapshot from the live engine and the focused-app probe.
/// `last_judge` is passed in so tests do not share process-wide judge state.
pub fn from_live(
    engine: &ActivityEngine,
    focused_app: Option<&str>,
    allowlisted: bool,
    paused: bool,
    interrupt: InterruptLevel,
    now_ms: u64,
    last_judge: LastJudge,
) -> DebugSnapshot {
    let presence = engine.presence();
    DebugSnapshot {
        focused_app: focused_app
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        allowlisted,
        interrupt,
        incoming_events: engine.incoming_events(),
        batch_events: engine.open_batch_events(),
        presence,
        paused,
        gates: active_gates(
            engine,
            allowlisted,
            paused,
            interrupt,
            presence,
            now_ms,
            crate::hook_health::HookHealth::live(),
        ),
        last_judge,
    }
}

/// Test helper: same snapshot with injected hook health so `cfg(test)` live
/// taps (always off) do not paint `hid_tap_off` on unrelated cases.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn from_live_with_hooks(
    engine: &ActivityEngine,
    focused_app: Option<&str>,
    allowlisted: bool,
    paused: bool,
    interrupt: InterruptLevel,
    now_ms: u64,
    last_judge: LastJudge,
    hooks: crate::hook_health::HookHealth,
) -> DebugSnapshot {
    let presence = engine.presence();
    DebugSnapshot {
        focused_app: focused_app
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        allowlisted,
        interrupt,
        incoming_events: engine.incoming_events(),
        batch_events: engine.open_batch_events(),
        presence,
        paused,
        gates: active_gates(
            engine,
            allowlisted,
            paused,
            interrupt,
            presence,
            now_ms,
            hooks,
        ),
        last_judge,
    }
}

fn active_gates(
    engine: &ActivityEngine,
    allowlisted: bool,
    paused: bool,
    interrupt: InterruptLevel,
    presence: Presence,
    now_ms: u64,
    hooks: crate::hook_health::HookHealth,
) -> Vec<&'static str> {
    let mut gates = hooks.debug_gates();
    if paused || engine.paused() {
        gates.push("paused");
    }
    if engine.secure_input() {
        gates.push("secure_input");
    }
    if !allowlisted {
        gates.push("not_allowlisted");
    }
    if matches!(interrupt, InterruptLevel::OnlyWhenAsked) {
        gates.push("only_when_asked");
    }
    if !engine.cooldown().may_call_model(now_ms, engine.cfg()) {
        gates.push("cooldown");
    }
    if matches!(presence, Presence::Afk) {
        gates.push("AFK");
    }
    gates
}

pub fn view_model(snapshot: &DebugSnapshot) -> DebugView {
    let focused = match snapshot.focused_app.as_deref() {
        Some(name) if snapshot.allowlisted => format!("{name} · watched"),
        Some(name) => format!("{name} · not allowlisted"),
        None => "No focused app".into(),
    };
    let interrupt = snapshot.interrupt.label().to_string();
    let events = format!(
        "{} in · batch {}",
        snapshot.incoming_events, snapshot.batch_events
    );
    let window = {
        let presence = match snapshot.presence {
            Presence::Present => "present",
            Presence::Stall => "stall",
            Presence::Afk => "AFK",
        };
        if snapshot.paused {
            format!("{presence} · paused")
        } else {
            presence.to_string()
        }
    };
    let gate = if snapshot.gates.is_empty() {
        "none".into()
    } else {
        snapshot.gates.join(" · ")
    };
    let judge = match &snapshot.last_judge {
        LastJudge::NoneYet => "none yet".into(),
        other => {
            let reason = other.reason().trim();
            if reason.is_empty() {
                format!("{} · {}", other.kind_label(), other.stamp())
            } else {
                format!("{} · {} · {}", other.kind_label(), reason, other.stamp())
            }
        }
    };
    let summary = format!(
        "{} · {} · {}",
        snapshot.focused_app.as_deref().unwrap_or("No focused app"),
        snapshot.incoming_events,
        gate
    );
    DebugView {
        summary,
        focused,
        interrupt,
        events,
        window,
        gate,
        judge,
    }
}

fn interrupt_wire(level: InterruptLevel) -> &'static str {
    match level {
        InterruptLevel::OnlyWhenAsked => "only_when_asked",
        InterruptLevel::AlsoWhenStuck => "also_when_stuck",
        InterruptLevel::AlsoWhenIErr => "also_when_i_err",
    }
}

fn clip_reason(reason: &str) -> String {
    let trimmed = reason.trim();
    if trimmed.chars().count() <= 72 {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(71).collect();
    out.push('…');
    out
}

fn wall_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_local_hms(secs)
}

fn format_local_hms(unix_secs: u64) -> String {
    #[cfg(unix)]
    {
        let t = unix_secs as libc::time_t;
        let mut tm = unsafe { std::mem::zeroed::<libc::tm>() };
        // SAFETY: `tm` is a stack local; localtime_r writes into it.
        let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
        if ok {
            return format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
        }
    }
    let day = unix_secs % 86_400;
    format!("{:02}:{:02}:{:02}", day / 3600, (day % 3600) / 60, day % 60)
}

/// Deterministic still fixture for `--scene debug`.
pub fn scene_snapshot() -> DebugSnapshot {
    DebugSnapshot {
        focused_app: Some("Zed".into()),
        allowlisted: true,
        interrupt: InterruptLevel::AlsoWhenStuck,
        incoming_events: 24,
        batch_events: 8,
        presence: Presence::Stall,
        paused: false,
        gates: Vec::new(),
        last_judge: LastJudge::Quiet {
            reason: "reading".into(),
            stamp: "14:02:11".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::event::{ActivityEvent, HidSample};
    use crate::activity::{ActivityConfig, ActivityEngine};
    use crate::prefs::InterruptLevel;

    fn fresh_engine() -> ActivityEngine {
        ActivityEngine::new(ActivityConfig::default())
    }

    fn focus(engine: &mut ActivityEngine, now: u64, name: &str, allowlisted: bool) {
        engine
            .ingest(
                now,
                ActivityEvent::Focus {
                    bundle_id: name.into(),
                    title: Some("main.rs".into()),
                    pid: Some(1),
                    allowlisted,
                },
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn live(
        engine: &ActivityEngine,
        focused_app: Option<&str>,
        allowlisted: bool,
        paused: bool,
        interrupt: InterruptLevel,
        now_ms: u64,
    ) -> DebugSnapshot {
        from_live_with_hooks(
            engine,
            focused_app,
            allowlisted,
            paused,
            interrupt,
            now_ms,
            LastJudge::NoneYet,
            crate::hook_health::HookHealth::ok(),
        )
    }

    #[test]
    fn debug_off_by_default_unless_env_or_pref() {
        assert!(!crate::prefs::Prefs::default().debug_mode);
        assert!(!env_flag_enabled(""));
        assert!(!env_flag_enabled("0"));
        assert!(env_flag_enabled("1"));
        assert!(env_flag_enabled("true"));
        assert!(!enabled_from(false, false));
        assert!(enabled_from(true, false));
        assert!(enabled_from(false, true));
    }

    #[test]
    fn snapshot_tracks_focus_allowlist_and_batch_events() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        engine
            .ingest(1, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(2, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        let snap = live(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            2,
        );
        assert_eq!(snap.focused_app.as_deref(), Some("Zed"));
        assert!(snap.allowlisted);
        assert_eq!(snap.incoming_events, 3);
        assert_eq!(snap.batch_events, 2);
        assert_eq!(snap.presence, Presence::Present);
        assert!(snap.gates.is_empty());
        let vm = view_model(&snap);
        assert_eq!(vm.focused, "Zed · watched");
        assert_eq!(vm.interrupt, "Also when I seem stuck");
        assert_eq!(vm.events, "3 in · batch 2");
        assert_eq!(vm.window, "present");
        assert_eq!(vm.gate, "none");
        assert_eq!(vm.judge, "none yet");

        focus(&mut engine, 3, "com.apple.Safari", false);
        let away = live(
            &engine,
            Some("Safari"),
            false,
            false,
            InterruptLevel::AlsoWhenStuck,
            3,
        );
        assert!(!away.allowlisted);
        assert_eq!(away.batch_events, 0);
        assert!(away.gates.contains(&"not_allowlisted"));
        assert_eq!(view_model(&away).focused, "Safari · not allowlisted");
    }

    #[test]
    fn incoming_count_ignores_identical_focus_polls_and_ticks() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        let after_focus = engine.incoming_events();
        assert_eq!(after_focus, 1);
        focus(&mut engine, 1, "dev.zed.Zed", true);
        focus(&mut engine, 2, "dev.zed.Zed", true);
        engine
            .ingest(3, ActivityEvent::Tick, None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine
            .ingest(4, ActivityEvent::Tick, None)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(engine.incoming_events(), after_focus);

        engine
            .ingest(5, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(engine.incoming_events(), after_focus + 1);

        engine
            .ingest(
                6,
                ActivityEvent::Ax(crate::activity::event::AxHint {
                    pid: 1,
                    title: Some("main.rs".into()),
                    error_hint: false,
                }),
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(engine.incoming_events(), after_focus + 2);
    }

    #[test]
    fn snapshot_reports_stall_window_after_quiet_hid() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        engine
            .ingest(1, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        let stall_ms = engine.cfg().stall.as_millis() as u64;
        engine
            .ingest(1 + stall_ms, ActivityEvent::Tick, None)
            .unwrap_or_else(|e| panic!("{e}"));
        let snap = live(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            1 + stall_ms,
        );
        assert_eq!(snap.presence, Presence::Stall);
        assert_eq!(view_model(&snap).window, "stall");
    }

    #[test]
    fn gates_include_secure_input_paused_and_only_when_asked() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        engine.set_secure_input(true);
        let secure = live(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            0,
        );
        assert!(secure.gates.contains(&"secure_input"));
        assert_eq!(view_model(&secure).gate, "secure_input");

        engine.set_secure_input(false);
        engine
            .ingest(1, ActivityEvent::Pause(true), None)
            .unwrap_or_else(|e| panic!("{e}"));
        let paused = live(
            &engine,
            Some("Zed"),
            true,
            true,
            InterruptLevel::AlsoWhenStuck,
            1,
        );
        assert!(paused.gates.contains(&"paused"));
        assert_eq!(view_model(&paused).window, "present · paused");

        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        let asked = live(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::OnlyWhenAsked,
            0,
        );
        assert!(asked.gates.contains(&"only_when_asked"));
        assert_eq!(view_model(&asked).interrupt, "Only when I ask");
        assert_eq!(view_model(&asked).gate, "only_when_asked");
    }

    #[test]
    fn last_judge_records_spoke_quiet_and_error() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        let spoke = from_live_with_hooks(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            0,
            LastJudge::Spoke {
                reason: "stuck on the error title".into(),
                stamp: "14:02:11".into(),
            },
            crate::hook_health::HookHealth::ok(),
        );
        assert!(matches!(spoke.last_judge, LastJudge::Spoke { .. }));
        assert_eq!(
            view_model(&spoke).judge,
            "spoke · stuck on the error title · 14:02:11"
        );

        let quiet = from_live_with_hooks(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenIErr,
            0,
            LastJudge::Quiet {
                reason: "reading".into(),
                stamp: "14:02:12".into(),
            },
            crate::hook_health::HookHealth::ok(),
        );
        assert_eq!(
            view_model(&quiet).judge,
            "stayed quiet · reading · 14:02:12"
        );

        let err = from_live_with_hooks(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenIErr,
            0,
            LastJudge::Error {
                reason: "sidecar timeout".into(),
                stamp: "14:02:13".into(),
            },
            crate::hook_health::HookHealth::ok(),
        );
        assert_eq!(view_model(&err).judge, "error · sidecar timeout · 14:02:13");
    }

    #[test]
    fn cooldown_and_afk_show_as_gates() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        engine
            .ingest(1, ActivityEvent::Hid(HidSample::key()), None)
            .unwrap_or_else(|e| panic!("{e}"));
        engine.note_model_call(1);
        let cooling = live(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            2,
        );
        assert!(cooling.gates.contains(&"cooldown"));

        let afk_ms = engine.cfg().afk.as_millis() as u64;
        engine
            .ingest(1 + afk_ms, ActivityEvent::Tick, None)
            .unwrap_or_else(|e| panic!("{e}"));
        let afk = live(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            1 + afk_ms,
        );
        assert_eq!(afk.presence, Presence::Afk);
        assert!(afk.gates.contains(&"AFK"));
        assert_eq!(view_model(&afk).window, "AFK");
    }

    #[test]
    fn live_interrupt_overrides_stale_snapshot_without_prefs() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        let stale = live(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::OnlyWhenAsked,
            0,
        );
        assert_eq!(stale.interrupt, InterruptLevel::OnlyWhenAsked);
        assert!(stale.gates.contains(&"only_when_asked"));

        let updated = with_interrupt(stale, InterruptLevel::AlsoWhenStuck);
        assert_eq!(updated.interrupt, InterruptLevel::AlsoWhenStuck);
        assert!(!updated.gates.contains(&"only_when_asked"));
        assert_eq!(view_model(&updated).interrupt, "Also when I seem stuck");
        assert_eq!(view_model(&updated).gate, "none");
    }

    #[test]
    fn stale_hid_tap_off_clears_when_live_hook_health_is_active() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        let mut dead = crate::hook_health::HookHealth::ok();
        dead.hid_tap_active = false;
        dead.input_monitoring_granted = true;
        let stale = from_live_with_hooks(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            0,
            LastJudge::NoneYet,
            dead,
        );
        // Decide-loop snapshot from before the tap came up. Banner already
        // reads live health; Debug used to keep this stale gate.
        assert!(stale.gates.contains(&"hid_tap_off"));
        assert!(dead.im_ax_banner().is_some());

        let live = crate::hook_health::HookHealth::ok();
        assert!(live.im_ax_banner().is_none());
        assert!(live.debug_gates().is_empty());

        let shown = with_hooks(stale, live);
        assert!(
            !shown.gates.contains(&"hid_tap_off"),
            "Debug gates must follow live HookHealth, not the last published snapshot: {:?}",
            shown.gates
        );
        assert_eq!(view_model(&shown).gate, "none");
        assert_eq!(
            shown.gates.contains(&"hid_tap_off"),
            live.debug_gates().contains(&"hid_tap_off")
        );
        assert_eq!(
            shown.gates.contains(&"ax_off"),
            live.debug_gates().contains(&"ax_off")
        );
    }

    #[test]
    fn live_hook_health_adds_hid_tap_off_even_if_published_snapshot_was_healthy() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        let healthy = live(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            0,
        );
        assert!(!healthy.gates.contains(&"hid_tap_off"));

        let mut dead = crate::hook_health::HookHealth::ok();
        dead.hid_tap_active = false;
        dead.input_monitoring_granted = false;
        let shown = with_hooks(healthy, dead);
        assert!(shown.gates.contains(&"hid_tap_off"));
        assert!(dead.im_ax_banner().is_some());
        assert_eq!(
            shown.gates.contains(&"hid_tap_off"),
            dead.debug_gates().contains(&"hid_tap_off")
        );
    }

    #[test]
    fn view_copy_never_says_frontmost() {
        let snap = scene_snapshot();
        let vm = view_model(&snap);
        let blob = format!(
            "{} {} {} {} {} {} {}",
            vm.summary, vm.focused, vm.interrupt, vm.events, vm.window, vm.gate, vm.judge
        );
        let lower = blob.to_ascii_lowercase();
        assert!(!lower.contains("frontmost"));
        assert!(!lower.contains("in front"));
        assert!(vm.focused.contains("watched"));
        assert_eq!(vm.judge, "stayed quiet · reading · 14:02:11");
    }

    #[test]
    fn gates_include_hid_tap_off_and_ax_off() {
        let mut engine = fresh_engine();
        focus(&mut engine, 0, "dev.zed.Zed", true);
        let mut hooks = crate::hook_health::HookHealth::ok();
        hooks.hid_tap_active = false;
        hooks.input_monitoring_granted = false;
        let hid = from_live_with_hooks(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            0,
            LastJudge::NoneYet,
            hooks,
        );
        assert!(hid.gates.contains(&"hid_tap_off"));
        assert_eq!(view_model(&hid).gate, "hid_tap_off");

        hooks.hid_tap_active = true;
        hooks.accessibility_trusted = false;
        let ax = from_live_with_hooks(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            0,
            LastJudge::NoneYet,
            hooks,
        );
        assert!(ax.gates.contains(&"ax_off"));
        assert!(!ax.gates.contains(&"hid_tap_off"));
        assert_eq!(view_model(&ax).gate, "ax_off");
    }
}

#[cfg(test)]
mod pbt {
    use super::*;
    use crate::activity::event::ActivityEvent;
    use crate::activity::{ActivityConfig, ActivityEngine};
    use crate::capture::ScreenPermissionState;
    use crate::prefs::InterruptLevel;
    use hegel::TestCase;
    use hegel::generators as gs;

    fn draw_health(tc: &TestCase) -> crate::hook_health::HookHealth {
        let screen = match tc.draw(gs::sampled_from(vec![0u8, 1, 2])) {
            0 => ScreenPermissionState::Granted,
            1 => ScreenPermissionState::Missing,
            _ => ScreenPermissionState::SettingsOnPreflightOff,
        };
        crate::hook_health::HookHealth {
            screen,
            input_monitoring_granted: tc.draw(gs::booleans()),
            hid_tap_active: tc.draw(gs::booleans()),
            accessibility_trusted: tc.draw(gs::booleans()),
            ax_observer_attached: tc.draw(gs::booleans()),
            watched_pid: if tc.draw(gs::booleans()) { 7 } else { 0 },
        }
    }

    #[hegel::test(test_cases = 48)]
    fn overlaid_debug_gates_match_banner_hook_health(tc: TestCase) {
        let mut engine = ActivityEngine::new(ActivityConfig::default());
        engine
            .ingest(
                0,
                ActivityEvent::Focus {
                    bundle_id: "dev.zed.Zed".into(),
                    title: Some("main.rs".into()),
                    pid: Some(1),
                    allowlisted: true,
                },
                None,
            )
            .unwrap_or_else(|e| panic!("{e}"));
        let published_hooks = draw_health(&tc);
        let live_hooks = draw_health(&tc);
        let stale = from_live_with_hooks(
            &engine,
            Some("Zed"),
            true,
            false,
            InterruptLevel::AlsoWhenStuck,
            0,
            LastJudge::NoneYet,
            published_hooks,
        );
        let shown = with_hooks(stale, live_hooks);
        assert_eq!(
            shown.gates.contains(&"hid_tap_off"),
            live_hooks.hid_dead(),
            "published={:?} live_hid_dead={}",
            shown.gates,
            live_hooks.hid_dead()
        );
        assert_eq!(shown.gates.contains(&"ax_off"), live_hooks.ax_dead());
        // Banner and Debug share hid_dead / ax_dead. Screen Recording can hide
        // the IM/AX banner without clearing Debug hook gates.
        if !live_hooks.screen_blocked() && !live_hooks.hid_dead() {
            assert!(!matches!(
                live_hooks.portrait_banner().map(|b| b.kind),
                Some(
                    crate::hook_health::BannerKind::InputMissing
                        | crate::hook_health::BannerKind::InputMismatch
                        | crate::hook_health::BannerKind::Combined
                )
            ));
        }
        if !live_hooks.screen_blocked()
            && live_hooks.hid_dead()
            && live_hooks.portrait_banner().is_some()
        {
            assert!(shown.gates.contains(&"hid_tap_off"));
        }
    }
}
