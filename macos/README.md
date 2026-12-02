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
