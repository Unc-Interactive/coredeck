#!/usr/bin/env sh
# Upsert an AI agent session row into a JSON file watched by CoreDeck (macOS / Linux).
# Usage: ./report-session.sh ./sessions.json my-id claude "Train LoRA" WORKING "Epoch 3/10" [pr_number]
set -eu

FILE="${1:?sessions.json path required}"
ID="${2:?session id required}"
TOOL="${3:-agent}"
TITLE="${4:?title required}"
STATUS="${5:-WORKING}"
NOTE="${6:-}"
PR="${7:-}"

python3 - "$FILE" "$ID" "$TOOL" "$TITLE" "$STATUS" "$NOTE" "$PR" <<'PY'
import datetime, json, os, sys

path, sid, tool, title, status, note, pr = sys.argv[1:8]
os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
rows = []
if os.path.isfile(path):
    try:
        with open(path, "r", encoding="utf-8") as f:
            data = json.load(f)
            rows = data if isinstance(data, list) else ([data] if data else [])
    except Exception:
        rows = []

now = datetime.datetime.now(datetime.timezone.utc).isoformat().replace("+00:00", "Z")
started = next((r.get("started") for r in rows if r.get("id") == sid and r.get("started")), now)
rows = [r for r in rows if r.get("id") != sid]
entry = {
    "id": sid,
    "tool": tool.lower(),
    "title": title,
    "status": status.upper(),
    "note": note,
    "started": started,
    "updated": now,
}
if pr:
    entry["pr"] = pr
rows.append(entry)
with open(path, "w", encoding="utf-8") as f:
    json.dump(rows, f, indent=2)
PY
