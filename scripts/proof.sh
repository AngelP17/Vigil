#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
output=${PROOF_OUTPUT:-artifacts/latest}
mkdir -p "$output"
status=0
verdict=PASS
cargo test -p vigil-core --test test_replay --test test_copilot >"$output/replay.log" 2>&1 || status=$?
if ((status != 0)); then verdict=FAIL; fi
printf '{"scope":"seeded incident replay and copilot","verdict":"%s","exit_code":%d}\n' "$verdict" "$status" >"$output/proof.json"
cat "$output/replay.log"
exit "$status"
