# Contributing to Vigil

Thanks for taking a look. Small, focused pull requests are the easiest to review and merge.

## Setup

You need Rust 1.89+ (`rustup`), Node.js 22 or newer and npm.

```bash
git clone https://github.com/AngelP17/Vigil && cd Vigil
cargo test --workspace                     # backend tests, about a minute on first build
make proof                                 # replay tests plus the end-to-end proof, should print six PASS lines
cargo run -p vigil-cli -- daemon --port 8080
```

Frontend work:

```bash
cd apps/web
npm ci
npm run dev        # Vite dev server, proxies to the daemon
npm run lint
npm test
npm run build      # then copy apps/web/dist/* into crates/vigil-web/static/ if you change the UI
```

## Where things live

- `crates/vigil-core` storage, rules, incidents, replay and copilot
- `crates/vigil-web` Axum API, mesh endpoint, static UI
- `crates/vigil-cli` the `vigil` binary, including `proof` and `bench`
- `apps/web` React workbench source
- `docs/CLAIMS.md` every public claim and what proves it

## Before you open a pull request

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p vigil-cli -- proof
```

and, if you touched `apps/web`, `npm run lint && npm test && npm run build`.

## Ground rules

- If you change behavior, add or update a test. If you add a claim to the README, add a row to `docs/CLAIMS.md` with its evidence.
- Keep the replay success string exactly `Valid Merkle path - data untampered`; the UI and docs depend on it.
- The copilot stays read-only: it may summarize and answer, never take operator actions.
- Core detection, replay and the dashboard must keep working with no external services.
- Do not hand-edit files in `crates/vigil-web/static/assets/`; rebuild them from `apps/web`.

## Good first issues

Issues labeled [good first issue](https://github.com/AngelP17/Vigil/issues?q=is%3Aopen+label%3A%22good+first+issue%22) have clear acceptance criteria and touch one area. Comment on one before you start so two people don't pick the same thing.
