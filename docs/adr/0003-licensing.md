# ADR 0003: licences

Status: proposed. **Owner should confirm before anything is published.**

- Server-only crates (`fenrir-server`, `fenrir-anime`): GPL-3.0-or-later.
- Client and shared crates (`fenrir-domain`, `fenrir-client`, `fenrir-ui`):
  MPL-2.0, so that Apple store distribution stays possible.
- `fenrir-anime` reimplements rules from ShokoRelay (GPL-3.0, by natyusha and
  the fork owner) and must stay server-side.
- Before a release: dependency licence audit (cargo-deny) and notices file.
