# Packaging and CLI

`mise run app` builds `dist/Sherpa.app` with a stable codesign identity so Screen Recording TCC survives rebuilds. Headless CLI flags and smoke-fake are the CI entry points.

## Sub-features

- `smoke-fake` runs fake capture/Decisions checks and writes `dist/smoke/report.md`.
- `signing-stamp` skips rebuild when inputs + identity are unchanged.
- `signing-stability-script` asserts stamp determinism (and DR if an app exists).
- `mise-ci` aggregates lint, cargo test, smoke-fake, sidecar tests, signing check, stub sidecar test, and live-app E2E.
- `mise-e2e` launches the real Sherpa binary with live hooks and the testing editor.

## How to get to it (user POV)

- Terminal: `mise run smoke-fake`, `mise run app`, `mise run e2e`, `mise run ci`.
- Open `dist/Sherpa.app` after packaging.

## Driving it with scripts / mise

Preconditions:

- Stamp check: git checkout with `scripts/package-app.sh`.
- Full DR proof: Mac with codesign identity + existing or freshly built `.app`.

- **Smoke.** `mise run smoke-fake` or `cargo run -- --smoke-fake` → exit 0 + report.
- **Signing stamp.** `bash scripts/check-signing-stability.sh` → identical stamp files under `dist/verify/signing/`.
- **Optional DR.** After `mise run app` twice, confirm skip message and identical `codesign -d -r-` output.
- **CI locally.** `mise run ci`.
- **Live E2E.** `mise run e2e` → `dist/e2e/<run>/report.md`. Hosted runners without TCC still boot `install_live()` and print `SKIP_TCC` for grant-only steps.

## Gotchas

- Ad-hoc signing (`codesign --sign -`) makes TCC false-negative after rebuilds — treat as failure in the stability script.
- CI does not create signing identities; stamp determinism is the headless bar, DR is Mac-only.
