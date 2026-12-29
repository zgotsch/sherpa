# Screen Recording permission

Sherpa preflights Screen Recording before capture. Missing or mismatched Screen Recording uses the same top portrait banner as Input Monitoring and Accessibility. CLI flags expose headless checks for packaging and dogfood.

## Sub-features

- `check-flag` prints `screen_recording_granted=true|false` and exits 0/1.
- `diagnose-flag` prints a multi-line probe and exits 0 (granted), 1 (missing), 2 (mismatch).
- `classify` maps preflight + Settings evidence without false-positive mismatch when Settings is off.
- `recheck-chip` re-runs preflight from the portrait when blocked.

## How to get to it (user POV)

- Focus an allowlisted editor with Screen Recording off.
- Click **Screen Recording…** / **Recheck**.
- Run terminal flags against `cargo run` or `dist/Sherpa.app/.../MacOS/sherpa`.

## Driving it with CLI / cargo

Preconditions:

- Classifier unit tests: any macOS/CI agent.
- Meaningful grant/deny exit codes: Mac with the binary identity under test.
- Mismatch repair UX: packaged `Sherpa.app` signed with stable identity.

- **Classifier.** `cargo test classify_` and `cargo test diagnose_` in `permission` tests.
- **Check flag.** `cargo run -- --check-screen-permission`; capture stdout + exit code into evidence.
- **Diagnose flag.** `cargo run -- --diagnose-screen-permission`; require keys `preflight=`, `state=`, `bundle_id=com.zgotsch.sherpa`.
- **Packaged diagnose (Mac).** `dist/Sherpa.app/Contents/MacOS/sherpa --diagnose-screen-permission`.

## Gotchas

- `cargo run` TCC identity is the terminal/IDE, not `com.zgotsch.sherpa`.
- Unreadable TCC.db ⇒ `settings_grant=unknown`, classified as Missing — never mismatch.
- Granting/revoking in System Settings is manual Tier C.
