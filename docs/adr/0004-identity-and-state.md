# ADR 0004: identity and per-user state

Status: accepted.

- **Item**: a logical movie or episode with a permanent Fenrir ID.
- **Edition**: one cut/encode of one or more items.
- **File**: where an edition currently is (library, relative path, fingerprint).
- Links between editions and items are many-to-many.
- Provider IDs are namespaced (`shoko:episode:1234`) and never the primary key.
- Watched state is per user and item. Resume position is per user and edition.
- Missing files are flagged, never deleted, so state survives moves and outages.
- Fingerprint: size plus SHA-256 of five 64 KiB samples. It is not proof of
  identical content, so a move is accepted only when exactly one vanished and
  one new file match. Ambiguous cases become new items; old state is retained.
- New content at a known path keeps the item (and watched state) under a new
  edition, so the old resume position is not applied to it.
- Duplicate copies are separate items until explicit merging exists.
- Preferences are stored per user and scope (episode, season, series, group,
  library, user). "Subtitles off" is a value; absent means inherit.
- Season and episode numbers are a **display projection** that can be rebuilt.
  All underlying episode links are kept (see `fenrir-anime`).
- Open: conflict rules for concurrent progress writes (today: last write wins).
