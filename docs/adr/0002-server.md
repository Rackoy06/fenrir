# ADR 0002: server shape

Status: proposed, awaiting independent review.

- One Rust binary: Tokio, Axum, SQLite (rusqlite, bundled, WAL). No extra services.
- FFmpeg/ffprobe run as child processes (jellyfin-ffmpeg in the image).
- Media mounts are read-only. The server opens media for reading only.
- Every media request is authenticated. Clients never send filesystem paths,
  only item IDs; resolved paths are re-checked against the library roots.
- Passwords: Argon2id. Session tokens: 256 random bits, stored only as SHA-256.
- TLS: terminate at a reverse proxy first; built-in TLS comes with remote access.
- Default bind 127.0.0.1:8940 natively; the container sets 0.0.0.0.
  First-run setup has no code: the first account created is the administrator
  (owner decision, 2027-01-01; server logs were too awkward to dig a code out
  of). Until then, anyone who can reach the port can claim the server.

## Added after independent review
Done in Phase 1 unless marked later:
- Compose publishes no port by default beyond an explicit LAN/loopback choice.
- Library authorisation on every item, stream and (later) artwork, manifest and
  segment request.
- Media URLs use short-lived, item-scoped tickets; API calls use bearer tokens.
  No cookies, so no CSRF surface. Revisit if cookies are introduced.
- Failed logins are rate limited.
- Later: device session list and revocation, per-user
  library grants, trusted-proxy list, race-safe root-relative file opening,
  FFmpeg protocol allow-list and job limits, backup/restore verification.
- Remote access is HTTPS only.
