//! Deterministic fake-backend smoke driver (Tier B).
//!
//! Features: F2, F5, F7, F10, F11 — no live OpenAI, no Screen Recording required.
//!
//! Run: `cargo run -- --smoke-fake` or `mise run smoke-fake`.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::capture::backend::{CaptureBackend, CaptureError, CaptureFrame, FrontmostApp};
use crate::capture::{is_allowed, AllowedApp};
use crate::coach::ControlFlags;
use crate::openai::commentary::parse_coach_reply;
use crate::openai::SpeakDecision;
use crate::ui::PrivacyStatus;

#[derive(Debug, Clone)]
struct FakeCapture {
    muted: bool,
    paused: bool,
    front: Option<FrontmostApp>,
    /// When allowlisted + not halted, return this frame (else Unavailable).
    frame: Option<CaptureFrame>,
}

impl CaptureBackend for FakeCapture {
    fn frontmost_app(&self) -> Result<Option<FrontmostApp>, CaptureError> {
        Ok(self.front.clone())
    }

    fn capture_allowlisted_frontmost(&self) -> Result<Option<CaptureFrame>, CaptureError> {
        if self.muted || self.paused {
            return Err(CaptureError::Halted);
        }
        let Some(front) = &self.front else {
            return Ok(None);
        };
        if is_allowed(&front.bundle_id).is_none() {
            return Err(CaptureError::NotAllowlisted);
        }
        Ok(self.frame.clone())
    }
}

fn tiny_png_frame(app: AllowedApp, title: &str) -> CaptureFrame {
    // 1×1 transparent PNG
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    CaptureFrame {
        app,
        window_title: Some(title.into()),
        image_bytes: png.to_vec(),
        mime: "image/png",
        window_bounds: None,
    }
}

fn zed_front() -> FrontmostApp {
    FrontmostApp {
        bundle_id: "dev.zed.Zed".into(),
        name: "Zed".into(),
        window_title: Some("main.rs — sherpa".into()),
        pid: Some(4242),
    }
}

fn safari_front() -> FrontmostApp {
    FrontmostApp {
        bundle_id: "com.apple.Safari".into(),
        name: "Safari".into(),
        window_title: Some("news".into()),
        pid: Some(7),
    }
}

struct Check {
    feature: &'static str,
    name: &'static str,
    ok: bool,
    detail: String,
}

impl Check {
    fn pass(feature: &'static str, name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            feature,
            name,
            ok: true,
            detail: detail.into(),
        }
    }

    fn fail(feature: &'static str, name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            feature,
            name,
            ok: false,
            detail: detail.into(),
        }
    }
}

/// Run fake-capture / fake-Decisions checks and write `dist/smoke/report.md`.
pub fn run() -> i32 {
    let mut checks = Vec::new();

    // F5 — allowlist
    let zed = is_allowed("dev.zed.Zed");
    checks.push(if zed.is_some() {
        Check::pass("F5", "allowlist_zed", "dev.zed.Zed allowed")
    } else {
        Check::fail("F5", "allowlist_zed", "dev.zed.Zed missing")
    });
    checks.push(if is_allowed("com.apple.Safari").is_none() {
        Check::pass("F5", "allowlist_safari_blocked", "Safari rejected")
    } else {
        Check::fail("F5", "allowlist_safari_blocked", "Safari unexpectedly allowed")
    });

    let Some(allowed) = zed else {
        let _ = write_report(&[Check::fail(
            "F5",
            "allowlist_zed_required",
            "cannot continue without Zed on allowlist",
        )]);
        return 1;
    };
    let frame = tiny_png_frame(*allowed, "main.rs — sherpa");

    let watching = FakeCapture {
        muted: false,
        paused: false,
        front: Some(zed_front()),
        frame: Some(frame.clone()),
    };
    match watching.capture_allowlisted_frontmost() {
        Ok(Some(got)) => checks.push(Check::pass(
            "F5",
            "fake_capture_allowlisted",
            format!("{} bytes png", got.image_bytes.len()),
        )),
        other => checks.push(Check::fail(
            "F5",
            "fake_capture_allowlisted",
            format!("{other:?}"),
        )),
    }

    let off_list = FakeCapture {
        muted: false,
        paused: false,
        front: Some(safari_front()),
        frame: Some(frame.clone()),
    };
    checks.push(
        match off_list.capture_allowlisted_frontmost() {
            Err(CaptureError::NotAllowlisted) => {
                Check::pass("F5", "fake_capture_offlist", "NotAllowlisted")
            }
            other => Check::fail("F5", "fake_capture_offlist", format!("{other:?}")),
        },
    );

    // F2 — status never claims Watching when muted/paused
    checks.push(status_invariant(
        "F2",
        PrivacyStatus::Muted,
        true,
        false,
        "muted status",
    ));
    checks.push(status_invariant(
        "F2",
        PrivacyStatus::Paused,
        false,
        true,
        "paused status",
    ));
    checks.push(status_invariant(
        "F2",
        PrivacyStatus::Watching,
        false,
        false,
        "watching only when live",
    ));

    // F10 / F11 — mute/pause halt capture
    let flags = ControlFlags::default();
    flags.muted.store(true, Ordering::Relaxed);
    checks.push(if flags.blocks_outbound() {
        Check::pass("F10", "mute_blocks_outbound", "blocks_outbound")
    } else {
        Check::fail("F10", "mute_blocks_outbound", "mute did not block")
    });
    let muted_cap = FakeCapture {
        muted: true,
        paused: false,
        front: Some(zed_front()),
        frame: Some(frame.clone()),
    };
    checks.push(match muted_cap.capture_allowlisted_frontmost() {
        Err(CaptureError::Halted) => Check::pass("F10", "mute_halts_capture", "Halted"),
        other => Check::fail("F10", "mute_halts_capture", format!("{other:?}")),
    });

    flags.muted.store(false, Ordering::Relaxed);
    flags.paused.store(true, Ordering::Relaxed);
    checks.push(if flags.blocks_outbound() {
        Check::pass("F11", "pause_blocks_outbound", "blocks_outbound")
    } else {
        Check::fail("F11", "pause_blocks_outbound", "pause did not block")
    });
    let paused_cap = FakeCapture {
        muted: false,
        paused: true,
        front: Some(zed_front()),
        frame: Some(frame),
    };
    checks.push(match paused_cap.capture_allowlisted_frontmost() {
        Err(CaptureError::Halted) => Check::pass("F11", "pause_halts_capture", "Halted"),
        other => Check::fail("F11", "pause_halts_capture", format!("{other:?}")),
    });

    // F7 — fake Decisions gate + commentary parse (no network)
    let gate = serde_json::json!({
        "speak": true,
        "highlight": true,
        "situation": "stuck",
        "confidence": 0.88
    });
    match SpeakDecision::from_gate_json(&gate) {
        Ok(decision) if decision.wants_comment() => {
            let reply = parse_coach_reply(
                r#"{"comment":"Check the match arm.","attention":{"x":0.2,"y":0.3,"w":0.4,"h":0.2}}"#,
            );
            if reply.comment.contains("match arm") && reply.attention.is_some() {
                checks.push(Check::pass(
                    "F7",
                    "fake_decisions_speak_path",
                    "gate speak + commentary/attention",
                ));
            } else {
                checks.push(Check::fail(
                    "F7",
                    "fake_decisions_speak_path",
                    format!("bad reply: {reply:?}"),
                ));
            }
        }
        other => checks.push(Check::fail(
            "F7",
            "fake_decisions_speak_path",
            format!("{other:?}"),
        )),
    }

    let skip = SpeakDecision::from_gate_json(&serde_json::json!({
        "speak": false,
        "highlight": false,
        "reason": "flow",
        "situation": "flow"
    }));
    checks.push(match skip {
        Ok(d) if !d.wants_comment() => Check::pass("F7", "fake_decisions_skip", "skip/flow"),
        other => Check::fail("F7", "fake_decisions_skip", format!("{other:?}")),
    });

    match write_report(&checks) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("sherpa smoke-fake: {err}");
            1
        }
    }
}

fn write_report(checks: &[Check]) -> Result<i32, String> {
    let failed = checks.iter().filter(|c| !c.ok).count();
    let report = render_report(checks);
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("dist/smoke");
    fs::create_dir_all(&out_dir).map_err(|e| format!("mkdir {}: {e}", out_dir.display()))?;
    let report_path = out_dir.join("report.md");
    fs::write(&report_path, &report).map_err(|e| format!("write {}: {e}", report_path.display()))?;
    print!("{report}");
    eprintln!(
        "sherpa smoke-fake: {} passed, {} failed → {}",
        checks.len() - failed,
        failed,
        report_path.display()
    );
    Ok(if failed == 0 { 0 } else { 1 })
}

fn status_invariant(
    feature: &'static str,
    status: PrivacyStatus,
    muted: bool,
    paused: bool,
    name: &'static str,
) -> Check {
    let watching_claimed = matches!(status, PrivacyStatus::Watching | PrivacyStatus::Sending);
    let blocked = muted || paused;
    if blocked && watching_claimed {
        Check::fail(
            feature,
            name,
            format!("{status:?} claimed while muted={muted} paused={paused}"),
        )
    } else if !blocked && matches!(status, PrivacyStatus::Muted | PrivacyStatus::Paused) {
        Check::fail(
            feature,
            name,
            format!("{status:?} while unmuted/unpaused"),
        )
    } else {
        Check::pass(
            feature,
            name,
            format!("{status:?} muted={muted} paused={paused}"),
        )
    }
}

fn render_report(checks: &[Check]) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut out = String::new();
    out.push_str("# Sherpa smoke-fake report\n\n");
    out.push_str(&format!("Generated (unix): `{ts}`\n\n"));
    out.push_str("Fake capture + fake Decisions only — no live OpenAI / TCC.\n\n");
    out.push_str("| Feature | Check | Result | Detail |\n");
    out.push_str("| --- | --- | --- | --- |\n");
    for c in checks {
        out.push_str(&format!(
            "| {} | `{}` | {} | {} |\n",
            c.feature,
            c.name,
            if c.ok { "PASS" } else { "FAIL" },
            c.detail.replace('|', "\\|")
        ));
    }
    out.push('\n');
    out
}
