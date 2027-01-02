# Roadmap

Phases follow specification section 31. A box is ticked only when the item is
implemented **and** tested.

## Next, in order (owner priority, 2027-01-01)
1. ~~Server image built, run and tested in CI.~~ Done 2027-01-01.
2. Owner trial on a real server and on iPhone/iPad.
3. libmpv/mpv playback on Windows (HEVC Main 10, dual audio, ASS).
4. ffprobe, stored track preferences, then remux and transcoding.

## Done 2027-01-02, tested here and in CI, not yet on a real server
- [x] Family accounts, per-person libraries, devices
- [x] Skip intro, recap and credits
- [x] Administrator's dashboard; database backup and restore
- [x] Watch history from Plex or Jellyfin
- [x] Recently added, playlists, noticing new files

## Still to build
- Secure access from outside the home (HTTPS guidance, sharing with friends)
- Phone and TV apps; libmpv playback on Windows
- Watch Together, offline downloads, Live TV, Mediarr integration
- Rearrangeable layouts (customisation addendum)

## Phase 0: research and feasibility
- [x] Research and licence survey of candidate foundations (dependency audit still open)
- [x] Architecture decision records, independently reviewed
- [x] Shared client core with web and Windows desktop renderers
- [ ] Android TV spike: emulator or device, D-pad, native player
- [ ] Apple TV spike (needs a Mac, hardware, owner approval for Apple fees)
- [ ] libmpv desktop playback spike
- [ ] Shoko read-only spike against a real server (needs URL and API key)
- [ ] Performance targets and a repeatable benchmark

## Phase 1: server foundation
Database, authentication, API, scanning, metadata providers, Docker, web admin.

## Phase 2: shared application and playback
Includes the customisation schema (specification addendum): design it before the
UI grows, so screens are built from configurable parts.
Two products (owner requirement, 2027-01-01): **Fenrir Media Server** (Docker)
and **Fenrir**, a client-only download with no server code. See DEPLOYMENT.md.
Direct Play, remux, transcoding, subtitles, track preferences, progress sync.

## Phase 3: Shoko, grouping, episode counts, segments, collections
## Phase 4: remote access, sharing, mobile and TV clients
## Phase 5: Mediarr, migration, Watch Together, downloads, Live TV, hardening

## Proposed performance targets (not yet measured)
Idle server RSS under 100 MB; idle CPU about 0%; start under 1 s; library page
of 100 items under 50 ms at 50,000 items; no re-probe of unchanged files.
