#!/usr/bin/env bash
# Ban coaching/tutor product language in src/ + harness/.
# Allowlisted exact tokens (masked before match) — TODO rename wave:
#   coach.rs | coach-extension.mjs | /v1/coach/turn | CoachMode | coach_mode
# Deferred files named by those tokens are not content-scanned.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

if ! command -v rg >/dev/null 2>&1; then
  echo "coaching-language: rg (ripgrep) is required" >&2
  exit 1
fi

export SHERPA_COACH_LINT_ROOT="$root"
python3 - <<'PY'
import os, re, subprocess, sys, tempfile
from pathlib import Path

root = Path(os.environ["SHERPA_COACH_LINT_ROOT"])
pattern = re.compile(
    r"(?i)\b(coach\w*|teach\w*|tutor\w*|mentor|learner|student|pair-coach)\b"
)

# Exact allowlisted tokens + path/API refs to deferred files/ids.
MASKS = [
    (re.compile(r"/v1/coach/turn"), "§A_TURN§"),
    (re.compile(r"coach-extension\.mjs"), "§A_EXT§"),
    (re.compile(r"coach\.rs"), "§A_FILE§"),
    (re.compile(r"CoachMode"), "§A_ENUM§"),
    (re.compile(r"coach_mode"), "§A_KEY§"),
    (re.compile(r"\bmod coach\b"), "§A_MOD§"),
    (re.compile(r"crate::coach\b"), "§A_CRATE§"),
    (re.compile(r"(?<![A-Za-z0-9_])coach::"), "§A_PATH§::"),
]


def mask_line(line: str) -> str:
    out = line
    for rx, repl in MASKS:
        out = rx.sub(repl, out)
    return out


SKIP_FILES = {
    "src/coach.rs",
    "harness/pi-durable/src/coach-extension.mjs",
    "scripts/check-coaching-language.sh",
}


def should_skip(rel: str) -> bool:
    if rel in SKIP_FILES:
        return True
    if any(p in rel for p in ("/node_modules/", "/target/", "/data/")):
        return True
    if rel.endswith((".png", ".jpg", ".jpeg", ".webp", ".lock", ".sqlite")):
        return True
    return False


def git_files(tree: str) -> list[str]:
    out = subprocess.check_output(["git", "ls-files", tree], cwd=root, text=True)
    return [ln for ln in out.splitlines() if ln]


def self_test() -> None:
    with tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False) as f:
        f.write("this line has a coach leftover\n")
        path = f.name
    try:
        text = Path(path).read_text()
        if not pattern.search(mask_line(text)):
            print("coaching-language: self-test did not catch injected 'coach'", file=sys.stderr)
            sys.exit(1)
    finally:
        Path(path).unlink(missing_ok=True)
    print("ok: self-test inject fails as required")


def scan(tree: str) -> int:
    fail = 0
    for rel in git_files(tree):
        if should_skip(rel):
            continue
        path = root / rel
        if not path.is_file():
            continue
        # Use relative path so rg -n lines are rel:line:content (no abs-path colons).
        r = subprocess.run(
            ["rg", "-n", "-i", "--pcre2", pattern.pattern, "--", rel],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if r.returncode not in (0, 1):
            print(r.stderr, file=sys.stderr)
            return 1
        if r.returncode == 1 or not r.stdout:
            continue
        for hit in r.stdout.splitlines():
            # rel:line:content
            parts = hit.split(":", 2)
            if len(parts) < 3:
                continue
            _p, line_no, line = parts
            if pattern.search(mask_line(line)):
                print(f"coaching-language: {rel}:{line_no}:{line}")
                fail = 1
    return fail


self_test()
fail = scan("src") | scan("harness")
if fail:
    print("coaching-language lint failed (see paths above)", file=sys.stderr)
    sys.exit(1)
print("ok: coaching-language lint clean (src/ + harness/)")
sys.exit(0)
PY
