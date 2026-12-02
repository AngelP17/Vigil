# Vigil

Vigil is a local workbench for investigating machine incidents. It combines
machine logs, maintenance tickets and operator notes into an incident queue,
records operator actions and checks the integrity of saved replay evidence.

**Maturity:** Prototype with seeded synthetic data.

## Quickstart

Run `docker compose up --build` and open
[the workbench](http://localhost:8080/dashboard). The daemon seeds the demo
database on startup. Building the image for the first time compiles the
frontend and the Rust workspace.

## Proof

Run `make proof` with stable Rust installed. It runs the replay and copilot
integration tests and saves `artifacts/latest/proof.json` and the test log.
The [claims file](docs/CLAIMS.md) maps each claim to its implementation or check.
The container job builds the image and checks the daemon, incident API and
compiled browser bundle.

## Architecture

Axum serves the React workbench and the incident API. SQLite stores incident
workflows and decision evidence. Sled stores hash-linked sensor telemetry.
Replay checks the stored decision evidence against its Merkle roots, and a
separate verifier walks the sensor chain.

See [architecture](ARCHITECTURE.md).

## Limits

The demo uses synthetic data. Replay checks the hashed evidence inside stored
entries. An external checkpoint would be required to detect deleted audit rows
or a database rewrite that also replaces the stored roots. Optional
integrations require separate setup.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, verification and PR expectations.
