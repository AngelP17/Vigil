#!/usr/bin/env bash
# Runs the replay and copilot tamper tests, then the end-to-end `vigil proof`.
# Writes artifacts/latest/replay.log and artifacts/latest/proof.json.
set -euo pipefail
cd "$(dirname "$0")/.."
output=${PROOF_OUTPUT:-artifacts/latest}
mkdir -p "$output"
cargo test --locked -p vigil-core --test test_replay --test test_copilot 2>&1 | tee "$output/replay.log"
cargo run --locked -p vigil-cli -- proof --out "$output"
