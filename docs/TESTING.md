# Test results, 2027-01-01 (Windows 11, Rust 1.101)

- `cargo test`: 21 passed (grouping 4, focus 2, tracks and playback 6, server 9).
- `cargo clippy --all-targets`: no warnings; desktop UI also clean.
- `cargo test` skips the UI crate; build it with `--features desktop` or `web`.
- End to end (headless Edge via playwright-core; script not yet in the repo):
  release server plus synthetic 6 s WebM files. Browser player and Windows
  client each signed in, listed 5 items, moved focus with arrow keys, played,
  returned to the same tile and showed progress. Screenshots in `screenshots/`.
- Performance: no benchmarks yet.
- Reviews: independent architecture review and a Codex code review; findings
  were addressed or recorded in KNOWN_ISSUES.
