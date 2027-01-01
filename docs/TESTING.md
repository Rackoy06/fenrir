# Test results, 2027-01-01 (Windows 11, Rust 1.101)

- `cargo test`: 21 passed (grouping 4, focus 2, tracks and playback 6, server 9).
- `cargo clippy --all-targets`: no warnings; desktop UI also clean.
- `cargo test` skips the UI crate; build it with `--features desktop` or `web`.
- End to end (`tests/e2e`): on Windows, browser (Edge) and desktop client
  against a native server (`local.sh`), 21 checks passed.
- CI (GitHub Actions, run 53163757236): image built with Compose; browser player
  (Chromium) ran against the container, including persistence after restart,
  read-only media and unprivileged user. All passed. The desktop client has not
  been run against a container.
- Performance: no benchmarks yet.
- Reviews: independent architecture review and a Codex code review; findings
  were addressed or recorded in KNOWN_ISSUES.
