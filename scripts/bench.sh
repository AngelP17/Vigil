#!/usr/bin/env bash
# Reproducible storage benchmark: chain writes and full-chain verification.
# Usage: scripts/bench.sh [output-file]
# Writes raw output, hardware and toolchain details to benchmarks/results/.
set -euo pipefail

cd "$(dirname "$0")/.."
out="${1:-benchmarks/results/$(date -u +%Y-%m-%d)-$(uname -s | tr '[:upper:]' '[:lower:]').txt}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cargo build --release -p vigil-cli --quiet
bin=./target/release/vigil-cli

elapsed() { awk -v s="$1" -v e="$2" 'BEGIN { printf "%.3f", e - s }'; }

{
  echo "# Vigil storage benchmark"
  echo "date_utc: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "commit: $(git rev-parse --short HEAD 2>/dev/null || echo unknown)$(git diff --quiet HEAD 2>/dev/null || echo -dirty)"
  echo "rustc: $(rustc --version)"
  echo "os: $(uname -srm)"
  if command -v lscpu >/dev/null; then
    echo "cpu: $(lscpu | awk -F: '/Model name/ {gsub(/^ +/, "", $2); print $2; exit}')"
    echo "cpus: $(nproc)"
  elif command -v sysctl >/dev/null; then
    echo "cpu: $(sysctl -n machdep.cpu.brand_string 2>/dev/null || echo unknown)"
    echo "cpus: $(sysctl -n hw.ncpu)"
  fi
  echo
  for count in 10000 100000; do
    db="$work/db-$count"
    echo "## $count records"
    "$bin" --db-path "$db" bench --count "$count" 2>/dev/null | tail -1
    start=$EPOCHREALTIME
    "$bin" --db-path "$db" verify -s bench 2>/dev/null | tail -1
    echo "verify wall time: $(elapsed "$start" "$EPOCHREALTIME") s"
    echo
  done
  echo "## end-to-end proof"
  start=$EPOCHREALTIME
  "$bin" proof --out "$work/proof" >/dev/null 2>&1 && verdict=PASS || verdict=FAIL
  echo "proof verdict: $verdict, wall time: $(elapsed "$start" "$EPOCHREALTIME") s"
} | tee "$out"
