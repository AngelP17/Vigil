# Independently retained evidence checkpoints

Legacy incident replay checks each surviving audit row against its stored root.
Legacy telemetry verification checks a chain reachable from the stored sensor
head. Neither result proves that previously recorded evidence is still present.

A trusted checkpoint is a small JSON file you capture during a known-good period
and retain separately from the database being verified. Protect it against both
replacement and rollback, for example in an independently controlled,
versioned backup. The checkpoint is not signed, and Vigil cannot establish how
you obtained it or verify anything that was never captured.

## Telemetry prefix

Run this against an offline copy or with the daemon stopped. Both commands open
the Sled store, so don't point them at a live daemon's database.

~~~sh
vigil --db-path ./plant-a checkpoint-telemetry --sensor press -o /trusted/press-001.json
vigil --db-path ./plant-a verify --sensor press --checkpoint /trusted/press-001.json
~~~

Version 1 binds the sensor ID, captured head hash and chain length. Verification
requires the captured head to be in the current valid chain with the original
prefix length, so valid appends pass and a shorter or divergent prefix fails.
This proves nothing about uncheckpointed records and does not establish
which node authored each reading. It is not a substitute for store-level backup.

## Incident snapshot

~~~sh
vigil --incident-db ./plant-a/vigil.db checkpoint-incident --incident ID -o /trusted/incident-001.json
vigil --incident-db ./plant-a/vigil.db verify-incident --incident ID --checkpoint /trusted/incident-001.json
~~~

Version 1 commits to all current decision audit and operator action rows for the
specified incident from one read-only SQLite snapshot, including row counts,
IDs, timestamps, metadata, exact stored JSON bytes and reason/action text.
The hash uses a domain prefix and length framing. Row order is deterministic,
not a claim about event causality. This command requires at least one audit row.
Equality is exact: an added legitimate action also requires a new checkpoint
after review. The command does not validate external source truth, record
completeness before capture, or unreferenced SQLite tables. Legacy replay
keeps the same response format.

## Replication is not part of this proof

The existing mesh reports peer roots and presence only. It does not transfer
samples, converge after partitions, share audit checkpoints, or support
concurrent writers for a sensor. A bounded next step is a single-writer-per-sensor
protocol with authenticated peer identity, per-sensor ordered ranges, and a
durable validated cursor. Verify sensor identity, hash and parent continuity
before accepting a range; advance the head only after durable commit. Refuse
and surface conflicting histories without deleting either branch. Test two
isolated persistent nodes with interruption, retry, duplicate delivery,
restart and divergent writers before claiming partition recovery. This design
is a proposal, not implemented behavior or a production guarantee.
