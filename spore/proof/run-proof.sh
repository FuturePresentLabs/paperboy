#!/usr/bin/env bash
# Disposable-root lifecycle proof for dev.fpl.paperboy.
# Real loam binary, unsigned-dev only, /tmp root, fixtures only.
# No fleet host, no screen, no Feedly token, no network required
# (adapter health/status/latest answer from the fixture projection,
# then from a seeded demo state if PAPERBOY_BIN is set).
set -u
LOAM="${LOAM:-$HOME/workspace/build-spike/loam/target/debug/loam}"
HERE="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d /tmp/paperboy-proof.XXXXXX)"
ROOT="$WORK/root"
echo "WORK=$WORK"
echo "LOAM=$LOAM"
fail=0
run() { echo "--- $*"; "$@" 2>&1; echo "rc=$?"; }
expect_rc() { local want="$1"; shift; echo "--- $* (expect rc=$want)";
  "$@" >"$WORK/last.out" 2>&1; local rc=$?; cat "$WORK/last.out"; echo "rc=$rc";
  [ "$rc" = "$want" ] || { echo "PROOF-FAIL rc $rc != $want"; fail=1; }; }

cp -R "$HERE" "$WORK/paperboy-v1"
run "$LOAM" plugin pack "$WORK/paperboy-v1"
DIGEST1="$("$LOAM" plugin pack "$WORK/paperboy-v1")"
echo "digest_v1=$DIGEST1"
# Unsigned without the dev flag must refuse (Q6 honest shape).
expect_rc 1 "$LOAM" plan "$WORK/paperboy-v1" --root "$ROOT" --json
expect_rc 1 "$LOAM" install "$WORK/paperboy-v1" --root "$ROOT"
run "$LOAM" install "$WORK/paperboy-v1" --root "$ROOT" --allow-unsigned-dev
run "$LOAM" status --root "$ROOT" --json
run "$LOAM" operations --root "$ROOT" --json
"$LOAM" doctor --root "$ROOT" --json > "$WORK/doctor.json" 2>&1
echo "doctor_rc=$? (registration timestamp bug expected as only issue, if any)"
cat "$WORK/doctor.json"
python3 - "$WORK/doctor.json" <<'PYEOF' || fail=1
import json, sys
try:
    d = json.load(open(sys.argv[1]))
except Exception as e:
    print("doctor json unparseable:", e); raise SystemExit(1)
kinds = [i["kind"] for i in d.get("issues", [])]
assert all(k == "registration_missing_or_stale" for k in kinds), kinds
print("doctor_issues_only_registration_timestamp_bug=yes" if kinds else "doctor_clean=yes")
PYEOF

ENTRY="$(find "$ROOT/.loam/generations" -path '*tools/paperboy-node.js' | head -n 1)"
echo "installed_entry=$ENTRY"
[ -n "$ENTRY" ] || { echo "PROOF-FAIL no installed adapter"; fail=1; }
# Fixture projection: health (shared, no counts), latest absent shared,
# latest present private. Explicit temp data dir so no real state leaks in.
export PAPERBOY_DATA_DIR="$WORK/data"
run node "$ENTRY" health
run node "$ENTRY" latest
run node "$ENTRY" latest --audience private
run node "$ENTRY" status --audience private

# User data that uninstall must preserve.
mkdir -p "$ROOT/user-data/dev.fpl.paperboy"
echo "fixture-user-data" > "$ROOT/user-data/dev.fpl.paperboy/projection.json"

# Update: bump version in a copy; previous generation retained.
cp -R "$HERE" "$WORK/paperboy-v2"
python3 - "$WORK/paperboy-v2" <<'PY'
import pathlib, re, sys
d = pathlib.Path(sys.argv[1])
t = (d/"spore.toml").read_text()
t = re.sub(r'version = "(\d+)\.(\d+)\.(\d+)"',
           lambda m: f'version = "{m.group(1)}.{m.group(2)}.{int(m.group(3))+1}"',
           t, count=1)
(d/"spore.toml").write_text(t)
PY
DIGEST2="$("$LOAM" plugin pack "$WORK/paperboy-v2")"
echo "digest_v2=$DIGEST2"
run "$LOAM" update "$WORK/paperboy-v2" --root "$ROOT" --allow-unsigned-dev
run "$LOAM" status --root "$ROOT" --json
run "$LOAM" rollback dev.fpl.paperboy --root "$ROOT"
RB_DIGEST="$("$LOAM" status --root "$ROOT" --json | python3 -c "
import json,sys
d=json.load(sys.stdin)
print([i['package_digest'] for i in d['installs'] if i['id']=='dev.fpl.paperboy'][0])")"
echo "rollback_digest=$RB_DIGEST"
[ "$RB_DIGEST" = "$DIGEST1" ] || { echo "PROOF-FAIL rollback digest"; fail=1; }
run "$LOAM" uninstall dev.fpl.paperboy --root "$ROOT"
if [ -f "$ROOT/user-data/dev.fpl.paperboy/projection.json" ]; then
  echo "user_data_preserved=yes"
else
  echo "PROOF-FAIL user data gone"; fail=1
fi
run "$LOAM" status --root "$ROOT" --json
echo "PROOF_RESULT=$([ $fail = 0 ] && echo PASS || echo FAIL)"
echo "WORK_KEPT=$WORK"
exit $fail
