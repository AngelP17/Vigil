# Claims and evidence

Every claim Vigil makes publicly (README, website) is listed here with the code, test or command that backs it. Status is one of **proven** (an automated test or the proof command checks it), **inspected** (true by reading the code, no automated check yet) or **not claimed** (a known gap, stated so nobody assumes it).

Run everything marked proven with:

```bash
cargo test --workspace
make proof          # replay/copilot tests, then `vigil-cli proof`
```

| Claim | Evidence | Status |
|---|---|---|
| Detects `temp_spike`, `vibration_anomaly` and `multi_machine_cascade` | `crates/vigil-core/src/rules.rs`; `crates/vigil-core/tests/test_rules.rs`; proof check `detection` | proven |
| `multi_machine_cascade` needs three machines inside five minutes of telemetry time, not detection time | `crates/vigil-core/tests/test_rules.rs` (`cascade_needs_three_machines_inside_five_minutes_of_telemetry_time`, `failures_hours_apart_are_not_a_cascade`) | proven |
| Ingests machine logs, maintenance tickets and operator notes | `crates/vigil-core/src/simulation.rs` (`seed_demo_environment`); proof check `detection` | proven |
| Demo data includes nulls, duplicates, delayed and out-of-order readings, and conflicting notes | `crates/vigil-core/src/simulation.rs` lines with `Value::Null`, `duplicate_marker`, `delay_seconds`, "out of order", "may conflict" | inspected |
| Invalid events are rejected and counted | `IncidentPipelineSummary.invalid_events`; proof check `detection` reports the count | proven |
| Five operator actions: acknowledge, assign maintenance, reroute, override, resolve | `crates/vigil-web/tests/operator_actions.rs`; real action and detail routes verify all five statuses and recorded fields | proven in authenticated router integration |
| Every replay re-verifies every audit entry (detection timelines and copilot answers) | `crates/vigil-core/src/audit.rs` (`expected_root`, `get_replay`); `tests/test_replay.rs`; proof check `replay_verifies` | proven |
| Editing stored evidence makes replay fail | `tests/test_replay.rs` (`edited_timeline_fails_replay_verification`, `removed_timeline_entry_fails_replay_verification`, `edits_outside_the_timeline_fail_replay_verification`); `tests/test_copilot.rs` (`edited_copilot_answer_fails_replay_verification`); proof check `replay_detects_tampering` | proven |
| An incident with no audit entries is never reported as verified | `tests/test_replay.rs` (`incident_without_audit_records_is_not_reported_as_verified`) | proven |
| Telemetry is SHA3-256 hash-chained per sensor | `crates/vigil-core/src/types.rs` (`calculate_hash`); `merkle.rs` (`verify_chain`); proof check `telemetry_chains_verify` | proven |
| Editing a stored telemetry value is detected, also when the record's own hash is recomputed | `store.rs` (`check_key`); `crates/vigil-core/tests/test_store_integrity.rs`; proof check `telemetry_detects_tampering` | proven |
| Unreadable or edited telemetry, a missing database table and an invalid reading are errors, not empty or healthy answers | `crates/vigil-web/tests/no_false_ok.rs` | proven |
| A cut-off, incomplete or diverged telemetry archive is refused on import | `crates/vigil-sync/tests/car_import.rs` | proven |
| Losing captured sensor history is detected when a trusted checkpoint is provided | `checkpoint-telemetry`, `verify --checkpoint`; core checkpoint and CLI tests | tested by checkpoint tests; not claimed for unanchored history |
| Changes to captured incident audit or action rows are detected with a trusted checkpoint | `checkpoint-incident`, `verify-incident`; core checkpoint test | tested by checkpoint tests; legacy replay is not independently anchored |
| Nodes discover each other over HTTP and report each other's telemetry root | `crates/vigil-web/src/lib.rs` (`receive_gossip`, `spawn_mesh_announcer`); `crates/vigil-web/tests/mesh.rs`; proof check `mesh_announcements` | proven |
| Mesh rejects unauthenticated peers when a token is set, and fails closed when auth is required without one | `crates/vigil-web/tests/mesh.rs` (`wrong_mesh_token_is_rejected`, `auth_mode_without_mesh_token_fails_closed`) | proven |
| Mesh replicates telemetry between nodes | not implemented: only roots are exchanged | not claimed |
| Incident detail shows the detection followed by operator actions in time order | `crates/vigil-web/src/api.rs` (`get_incident_detail`); `crates/vigil-web/tests/incident_detail.rs` | proven |
| The UI never shows sample data as if it were live | `apps/web/src/lib/api.ts` (`fallbackToSample`, writes throw instead of faking success; replay, copilot and exports have no sample data, checked by `apps/web/test/no-false-ok.test.ts`); `apps/web/src/components/SampleDataBanner.tsx`; `capture-all.mjs` refuses to screenshot sample data | inspected |
| The replay box shows a pass only for the exact verified verdict | `apps/web/src/lib/replay.ts`; `apps/web/test/no-false-ok.test.ts` | proven |
| Copilot never takes operator actions | `crates/vigil-core/src/copilot.rs` has no write path; its answers are only appended to the audit log | inspected |
| `VIGIL_REQUIRE_AUTH` guards the operator action route | `crates/vigil-web/tests/operator_actions.rs`: no session gets 401, signed-in operator can record actions | proven for this route; other write paths not covered by this test |
| `VIGIL_ENFORCE_TENANT_SCOPE` scopes signed-in operators on incident list, detail and actions | `crates/vigil-web/tests/operator_actions.rs`: two tenant fixtures, own incident listed, other incident unavailable and unchanged | proven for list/detail/actions with authentication enabled; other surfaces not covered by this test |
| No required SaaS, cloud database or LLM API | Outbound HTTP exists only for optional Slack webhooks and mesh peers you configure (`reqwest` usage in `crates/vigil-web`) | inspected |
| Builds on Rust 1.89+ | `rust-version` in each crate; CI job `msrv` | proven in CI |
| `docker compose up --build` serves the UI and API | `Dockerfile`; CI job `container-smoke` builds the image, checks health, incidents and the served JS asset, and drives the workbench in a browser (`demo/screenshots/workbench-smoke.mjs`) | proven in CI |
| Write throughput and verification speed figures in the README | `scripts/bench.sh`; raw output in `benchmarks/results/` | reproducible, hardware-specific |

## Replay trust boundaries

A detection's root covers its full snapshot, rule and reasoning text. Entries written by earlier versions committed to timeline leaves only, and are still checked only that far. The Merkle construction duplicates an odd final leaf, so an old entry's root alone does not commit to the number of leaves. Verification of surviving rows also cannot establish that a whole row was deleted. Do not treat the existing verdict as authenticated incident completeness. The optional incident checkpoint in [the checkpoint guide](EVIDENCE_CHECKPOINTS.md) binds a deterministic, exact snapshot of audit and action rows, including row counts and incident identity. It requires independently trusted retention and does not add an authenticated event sequence or establish causal ordering. The replay response format is unchanged.
