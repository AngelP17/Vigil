# Contributing to Vigil

Use stable Rust and Node.js 24. Run `make proof` to produce the replay
verdict and `cargo test --workspace` for the full backend suite. Frontend
changes should pass `npm ci` and `npm run build` from `apps/web`.

Use `docker compose up --build` to check the frontend against the running
daemon. Open localhost:8080 and use the seeded demo data. Describe which
behavior changed in your PR and link any claim to its test or proof artifact.
