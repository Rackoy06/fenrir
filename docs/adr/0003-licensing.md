# ADR 0003: licences

Status: applied when the owner made the repository public (2027-01-01).

- Server-only crates (`fenrir-server`, `fenrir-anime`): GPL-3.0-or-later.
- Client and shared crates (`fenrir-domain`, `fenrir-client`, `fenrir-ui`):
  MPL-2.0, so that Apple store distribution stays possible.
- `fenrir-anime` reimplements rules from ShokoRelay (GPL-3.0, by natyusha and
  the fork owner) and must stay server-side.
- The server image includes Debian's FFmpeg (GPL). The browser player includes
  hls.js (Apache-2.0), with its licence beside it.
- Before a release: dependency licence audit (cargo-deny) and notices file.
