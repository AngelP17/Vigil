# Claims and evidence

| Claim | Evidence | Scope |
|---|---|---|
| Seeded machine logs, tickets and notes produce incidents | `crates/vigil-core/src/simulation.rs`, `assembles_replay_payload` | Synthetic local data |
| Replay verifies hashes of stored audit entries | `make proof`, `crates/vigil-core/tests/test_replay.rs` | Detects changed or removed evidence inside a hashed timeline |
| Copilot answers are checked during replay | `edited_copilot_answer_fails_replay_verification` | Verifies the stored response and snapshot |
| An empty audit log reports no records to verify | `incident_without_audit_records_is_not_reported_as_verified` | Whole-row deletion is outside the integrity guarantee |
| Telemetry has its own per-sensor hash chain | `crates/vigil-core/src/merkle.rs`, `test_verify_chain` | Starting from the stored head; separate from replay |
| The daemon serves a rebuilt frontend from its image | Container smoke job in `.github/workflows/ci.yml` | Local Docker runtime with seeded data |
