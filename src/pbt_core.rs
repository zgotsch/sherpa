//! Hegel properties for allowlist matching, SQLite round-trips, cadence, and splice math.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hegel::TestCase;
use hegel::generators as gs;

use crate::cadence::{Cadence, FocusSnapshot, MIN_DECIDE_INTERVAL};
use crate::capture::allowlist::{self, AllowedApp};
use crate::edit_splice::{splice_replace, utf8_to_utf16_offset, utf16_len, utf16_to_utf8_offset};
use crate::prefs::{Appearance, CoachMode, InterruptLevel, Prefs, WindowPosition};
use crate::store::{self, HistoryEntry, YourPlace};

static DB_SEQ: AtomicU64 = AtomicU64::new(0);

fn must<T>(result: Result<T, String>, what: &str) -> T {
    result.unwrap_or_else(|e| panic!("{what}: {e}"))
}

fn temp_db(tag: &str) -> (PathBuf, rusqlite::Connection) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = DB_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "sherpa-hegel-core-{tag}-{}-{nanos}-{seq}.db",
        std::process::id()
    ));
    let conn = must(store::open_at(&path, None), "open");
    (path, conn)
}

fn remove_db(path: &PathBuf) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("db-wal"));
    let _ = std::fs::remove_file(path.with_extension("db-shm"));
}

#[hegel::test(test_cases = 32)]
fn allowlist_match_is_case_insensitive_and_exact(tc: TestCase) {
    allowlist::with_defaults(|| {
        let defaults = allowlist::default_allowlist_entries();
        let known = tc.draw(gs::sampled_from(
            defaults
                .iter()
                .map(|a| a.bundle_id.clone())
                .collect::<Vec<_>>(),
        ));
        let upper = tc.draw(gs::booleans());
        let flipped = if upper {
            known.to_ascii_uppercase()
        } else {
            known.to_ascii_lowercase()
        };
        assert!(
            allowlist::is_allowed(&flipped).is_some(),
            "allowlist must match {flipped} from {known}"
        );
        let unknown = tc.draw(gs::sampled_from(vec![
            "com.apple.Safari".to_string(),
            "com.spotify.client".to_string(),
            format!("{known}.evil"),
            String::new(),
        ]));
        assert!(
            allowlist::is_allowed(&unknown).is_none(),
            "off-list bundle {unknown} must not match"
        );
    });
}

#[hegel::test(test_cases = 20)]
fn sqlite_prefs_place_history_round_trip(tc: TestCase) {
    let (path, conn) = temp_db("prefs");
    let mode = tc.draw(gs::sampled_from(vec![
        CoachMode::ExplainAsWeGo,
        CoachMode::JustTheAnswer,
    ]));
    let interrupt = tc.draw(gs::sampled_from(vec![
        InterruptLevel::OnlyWhenAsked,
        InterruptLevel::AlsoWhenStuck,
        InterruptLevel::AlsoWhenIErr,
    ]));
    let appearance = tc.draw(gs::sampled_from(vec![
        Appearance::System,
        Appearance::Light,
        Appearance::Dark,
    ]));
    let position = tc.draw(gs::sampled_from(vec![
        WindowPosition::BottomRight,
        WindowPosition::BottomLeft,
        WindowPosition::TopRight,
        WindowPosition::TopLeft,
    ]));
    let extra = tc.draw(gs::booleans());
    let mut allow = Prefs::default().allowlist;
    if extra {
        allow.push(AllowedApp::new("Demo", "com.example.Demo"));
    }
    let prefs = Prefs {
        coach_mode: mode,
        interrupt_level: interrupt,
        appearance,
        window_position: position,
        always_on_top: tc.draw(gs::booleans()),
        allowlist: allow.clone(),
        ..Prefs::default()
    };
    must(store::save_prefs_conn(&conn, &prefs), "save prefs");
    let place = YourPlace {
        place: tc.draw(gs::sampled_from(vec![
            "auth middleware".to_string(),
            "parser".to_string(),
            String::new(),
        ])),
        user_set: tc.draw(gs::booleans()),
        prompted: tc.draw(gs::booleans()),
    };
    must(store::save_your_place_conn(&conn, &place), "save place");
    drop(conn);
    let conn = must(store::open_at(&path, None), "reopen");
    let loaded = must(store::load_prefs_conn(&conn), "load prefs");
    assert_eq!(loaded.coach_mode, mode);
    assert_eq!(loaded.interrupt_level, interrupt);
    assert_eq!(loaded.appearance, appearance);
    assert_eq!(loaded.window_position, position);
    assert_eq!(loaded.always_on_top, prefs.always_on_top);
    if extra {
        assert!(
            loaded
                .allowlist
                .iter()
                .any(|a| a.bundle_id == "com.example.Demo")
        );
    }
    assert_eq!(
        must(store::load_your_place_conn(&conn), "load place"),
        place
    );

    let n = tc.draw(gs::integers::<usize>().min_value(1).max_value(16));
    let mut entries = Vec::new();
    for i in 0..n {
        entries.push(HistoryEntry {
            context: format!("Zed · f{i}.rs"),
            body: format!("note {i}"),
            attention: i % 2 == 0,
        });
    }
    must(store::replace_history_conn(&conn, &entries), "history");
    let loaded_hist = must(store::load_history_conn(&conn), "load history");
    assert!(loaded_hist.len() <= store::HISTORY_CAP);
    if n <= store::HISTORY_CAP {
        assert_eq!(loaded_hist, entries);
    } else {
        assert_eq!(loaded_hist, entries[n - store::HISTORY_CAP..]);
    }
    remove_db(&path);
}

#[hegel::test(test_cases = 24)]
fn cadence_rate_limit_holds_under_arbitrary_gaps(tc: TestCase) {
    let mut cadence = Cadence::default();
    let t0 = Instant::now();
    let first = cadence.observe(
        t0,
        FocusSnapshot {
            bundle_id: "dev.zed.Zed".into(),
            window_title: Some("main.rs".into()),
        },
    );
    assert!(first.is_some(), "first allowlisted focus must trigger");
    let gap_ms = tc.draw(gs::integers::<u64>().max_value(40_000));
    let second = cadence.observe(
        t0 + Duration::from_millis(gap_ms),
        FocusSnapshot {
            bundle_id: "com.microsoft.VSCode".into(),
            window_title: Some("app.ts".into()),
        },
    );
    if gap_ms < MIN_DECIDE_INTERVAL.as_millis() as u64 {
        assert!(
            second.is_none(),
            "cadence must hold the second event inside the min interval"
        );
        let after = cadence.observe(
            t0 + MIN_DECIDE_INTERVAL + Duration::from_millis(1),
            FocusSnapshot {
                bundle_id: "com.microsoft.VSCode".into(),
                window_title: Some("app.ts".into()),
            },
        );
        assert!(
            after.is_some(),
            "deferred switch must fire once the min interval elapses"
        );
    } else {
        assert!(
            second.is_some(),
            "switch after the min interval must trigger"
        );
    }
}

#[hegel::test(test_cases = 40)]
fn utf16_offsets_round_trip_on_char_boundaries(tc: TestCase) {
    let corpus = tc.draw(gs::sampled_from(vec![
        "plain".to_string(),
        "xéy".to_string(),
        "a—b".to_string(),
        "a😀b".to_string(),
        "pré é fin".to_string(),
        format!(
            "{}{}",
            tc.draw(gs::sampled_from(vec!["fn ", "let ", ""])),
            tc.draw(gs::sampled_from(vec!["main", "parse_é", "😀ok"]))
        ),
    ]));
    let units: usize = corpus.chars().map(char::len_utf16).sum();
    assert_eq!(utf16_len(&corpus), units);
    for (byte, _) in corpus.char_indices() {
        let u16 = utf8_to_utf16_offset(&corpus, byte);
        let back = utf16_to_utf8_offset(&corpus, u16);
        assert_eq!(
            back, byte,
            "utf16 round-trip failed in {corpus:?} at {byte}"
        );
    }
    let end = utf8_to_utf16_offset(&corpus, corpus.len());
    assert_eq!(utf16_to_utf8_offset(&corpus, end), corpus.len());
    if let Some((start, _)) = corpus.char_indices().next() {
        let spliced = splice_replace(&corpus, start, start, "Z");
        assert!(spliced.is_some());
    }
}
