# Fenrir: working notes

Read `docs/FENRIR_SPECIFICATION.md`, `docs/ROADMAP.md` and `docs/KNOWN_ISSUES.md` first.

- Owner priority: server in Docker first, then player clients. iPhone/iPad start
  as a home-screen web app.
- Two products: server (Docker image) and a client with no server code.
- Public repo: github.com/Rackoy06/fenrir. Commit nothing personal or secret.
- No local Docker: the image is built, tested and published by GitHub Actions.
- Never touch the production NAS or media without explicit approval.
- Checks: `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`, `tests/e2e`.
- Keep Rust build output out of OneDrive (local `.cargo/config.toml`, ignored).
