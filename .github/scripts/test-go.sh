#!/usr/bin/env bash
set -o pipefail
log=$(mktemp)
trap 'rm -f "$log"' EXIT
if go test "$@" 2>&1 | tee "$log"; then
  exit 0
else
  status=$?
fi
python - "$log" <<'PY' || true
import sys
from pathlib import Path

lines = Path(sys.argv[1]).read_bytes().decode("utf-8", errors="replace").split("\n")
races = [i for i, line in enumerate(lines) if "WARNING: DATA RACE" in line][:2]
failures = [i for i, line in enumerate(lines) if line.lstrip().startswith(("--- FAIL:", "panic:", "fatal error:"))][:3]
snippets = [lines[max(i - 2, 0):i + 33] for i in races]
snippets += [lines[max(i - 1, 0):i + 8] for i in failures]
for snippet in snippets or [lines[-18:]]:
    message = "\n".join(snippet).strip()[:3500] or "Go tests failed without output."
    escaped = message.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    print("::error::" + escaped)
PY
exit "$status"
