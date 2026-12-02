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
import os, re, subprocess, sys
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

# Phrases that must each make scan() fail (CI self-test matrix).
INJECTION_MATRIX = [
    "Your AI Coach.",
    "coached by Sherpa",
    "coaching",
    "tutoring",
    "teaching",
    "pair-coach",
    "Tutor",
    "MENTOR",
    "student",
]

PROBE_REL = "harness/pi-durable/test/_coaching_language_probe.txt"


def mask_line(line: str) -> str:
    out = line
    for rx, repl in MASKS:
        out = rx.sub(repl, out)
    return out


DEFERRED_FILES = {
    "src/coach.rs",
    "harness/pi-durable/src/coach-extension.mjs",
    "scripts/check-coaching-language.sh",
}


def should_skip(rel: str) -> bool:
    if rel in DEFERRED_FILES:
        return True
    if any(p in rel for p in ("/node_modules/", "/target/", "/data/")):
        return True
    if rel.endswith((".png", ".jpg", ".jpeg", ".webp", ".lock", ".sqlite")):
        return True
    return False


def git_files(tree: str) -> list[str]:
    out = subprocess.check_output(["git", "ls-files", tree], cwd=root, text=True)
    return [ln for ln in out.splitlines() if ln]


def parse_rg_hit(hit: str, known_rel: str) -> tuple[str, str, str] | None:
    """Parse path:line:content. rg -n on a single file drops path unless -H."""
    if known_rel and hit.startswith(f"{known_rel}:"):
        rest = hit[len(known_rel) + 1 :]
        line_no, sep, line = rest.partition(":")
        if not sep or not line_no.isdigit():
            return None
        return known_rel, line_no, line
    parts = hit.split(":", 2)
    if len(parts) == 3 and parts[1].isdigit():
        return parts[0], parts[1], parts[2]
    # line:content only — recover using the path we passed to rg.
    if len(parts) == 2 and parts[0].isdigit():
        return known_rel, parts[0], parts[1]
    return None


def scan_file(rel: str) -> list[str]:
    """Return violation lines for one relative path. Always pass -H for path:line:content."""
    path = root / rel
    if not path.is_file():
        return []
    r = subprocess.run(
        ["rg", "-H", "-n", "-i", "--pcre2", pattern.pattern, "--", rel],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if r.returncode not in (0, 1):
        print(r.stderr, file=sys.stderr)
        raise RuntimeError(f"rg failed on {rel}")
    if r.returncode == 1 or not r.stdout:
        return []
    hits: list[str] = []
    for raw in r.stdout.splitlines():
        parsed = parse_rg_hit(raw, rel)
        if not parsed:
            continue
        file_rel, line_no, line = parsed
        if pattern.search(mask_line(line)):
            hits.append(f"coaching-language: {file_rel}:{line_no}:{line}")
    return hits


def scan(tree: str) -> int:
    fail = 0
    for rel in git_files(tree):
        if should_skip(rel):
            continue
        for msg in scan_file(rel):
            print(msg)
            fail = 1
    return fail


def _git_add(rel: str) -> None:
    subprocess.check_call(["git", "add", "-f", "--", rel], cwd=root)


def _git_unstage_and_remove(rel: str) -> None:
    probe = root / rel
    subprocess.run(
        ["git", "rm", "-f", "--cached", "--", rel],
        cwd=root,
        capture_output=True,
    )
    if probe.exists():
        probe.unlink()


def self_test() -> None:
    """Inject banned phrases into a tracked harness path; scan() must fail each one."""
    probe = root / PROBE_REL
    probe.parent.mkdir(parents=True, exist_ok=True)
    try:
        for phrase in INJECTION_MATRIX:
            probe.write_text(f"lint-probe: {phrase}\n", encoding="utf-8")
            _git_add(PROBE_REL)
            # Must exercise scan() over harness/ (not a private regex-only check).
            rc = scan("harness")
            if rc == 0:
                print(
                    f"coaching-language: self-test scan() stayed clean after injecting {phrase!r}",
                    file=sys.stderr,
                )
                sys.exit(1)
            print(f"ok: self-test scan() failed on {phrase!r}")
    finally:
        _git_unstage_and_remove(PROBE_REL)
    print("ok: self-test injection matrix failed as required")


self_test()
fail = scan("src") | scan("harness")
if fail:
    print("coaching-language lint failed (see paths above)", file=sys.stderr)
    sys.exit(1)
print("ok: coaching-language lint clean (src/ + harness/)")
sys.exit(0)
PY
