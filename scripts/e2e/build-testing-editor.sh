#!/usr/bin/env bash
# Build the scriptable AppKit testing editor + non-allowlisted sibling app.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${SHERPA_E2E_APP_DIR:-$ROOT/dist/e2e}"
SRC="$ROOT/harness/testing-editor"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "build-testing-editor: macOS required" >&2
  exit 1
fi
if ! command -v swiftc >/dev/null; then
  echo "build-testing-editor: swiftc missing (Xcode CLT)" >&2
  exit 1
fi

mkdir -p "$OUT"
BIN="$OUT/SherpaTestingEditor.bin"
swiftc -O -o "$BIN" "$SRC/main.swift" -framework AppKit -framework Foundation

package() {
  local name="$1" plist="$2" exe="$3"
  local app="$OUT/${name}.app"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS"
  cp "$plist" "$app/Contents/Info.plist"
  cp "$BIN" "$app/Contents/MacOS/$exe"
  chmod +x "$app/Contents/MacOS/$exe"
  echo "built $app"
}

package "SherpaTestingEditor" "$SRC/Info.plist" "SherpaTestingEditor"
package "SherpaTestingOther" "$SRC/Info-Other.plist" "SherpaTestingOther"
