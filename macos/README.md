# macOS packaging

`Info.plist` + empty entitlements feed `scripts/package-app.sh`.

```sh
mise run app                 # → ../dist/Sherpa.app
# or
bash scripts/package-app.sh
open ../dist/Sherpa.app
```

Bundle id: `com.zgotsch.sherpa` (fixed).

## Code signing (TCC)

`mise run app` does **not** ad-hoc sign (`codesign --sign -`). Ad-hoc pins Screen
Recording TCC to the binary **cdhash**, so every rebuild looked like a new app:
System Settings could still show Sherpa granted while
`CGPreflightScreenCaptureAccess` returned false and the UI re-prompted.

Identity preference:

1. `SHERPA_CODESIGN_IDENTITY` (if set and valid)
2. A valid **Apple Development** identity on the keychain search list
3. Else a dogfood self-signed **`Sherpa Local`** cert in
   `~/Library/Keychains/sherpa-signing.keychain-db`
   (`scripts/ensure-codesign-identity.sh`)

That yields a stable designated requirement:

```text
identifier "com.zgotsch.sherpa" and certificate leaf = H"<stable>"
```

Unchanged binary / plist / entitlements / sidecar lockfile + same identity →
package script skips assemble/codesign. Signing uses **no `--deep`** so nested
`.so` files under `node_modules` do not each hit the keychain.

Notarization / Developer ID distribution is out of scope for week one.

## Settings on, preflight off

After switching signing identity (e.g. ad-hoc → Sherpa Local), System Settings can
still show **Sherpa** allowed under Screen Recording while
`CGPreflightScreenCaptureAccess` returns **false** for the running process. The
old TCC row’s `csreq` no longer matches the new designated requirement.

Sherpa detects that mismatch when packaged as `Sherpa.app` by combining:

1. `CGPreflightScreenCaptureAccess` (process truth)
2. Best-effort read of system/user `TCC.db` for
   `kTCCServiceScreenCapture` / `com.zgotsch.sherpa` with `auth_value = 2`
   (Settings still “on”). Unreadable TCC.db → `unknown`, not denied.

If preflight is false **and** Settings/TCC still looks granted (`auth_value = 2`),
the portrait switches to **Fix Screen Recording** and walks through: toggle
Sherpa **off → on**, fully quit, relaunch (`mise run app`), then **Recheck**.
It does **not** keep calling `CGRequestScreenCaptureAccess`.

If Settings is **off** (or TCC is unreadable), the portrait stays on **Needs
Screen Recording** / enable copy — even after one failed system prompt. Prompt
throttling must never reuse the “looks granted / stale TCC” path.

```sh
# Headless probe (no UI, no prompt)
../dist/Sherpa.app/Contents/MacOS/sherpa --diagnose-screen-permission
# exit 0 granted · 1 missing · 2 settings_on_preflight_off
```
