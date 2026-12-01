# macOS packaging

`Info.plist` + empty entitlements feed `scripts/package-app.sh`.

```sh
mise run app                 # → ../dist/Sherpa.app
# or
bash scripts/package-app.sh
open ../dist/Sherpa.app
```

Bundle id: `com.zgotsch.sherpa` (Screen Recording TCC attaches here after first grant).
Ad-hoc codesign (`codesign --sign -`) is enough for local use; notarization is out of scope for week one.
