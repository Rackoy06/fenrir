# Known issues and limits

- Docker image (x86-64 only) tested only in CI, not on TrueNAS or Unraid.
- No TLS. Use on a trusted LAN only.
- A first scan of a large library shows nothing until it finishes, with no
  progress count.
- A new server belongs to whoever creates the first account. Sign up as soon as
  it starts.
- Sound a browser cannot play (AC3, DTS, TrueHD) is converted to AAC and files
  that will not open are repackaged, picture untouched. No video transcoding,
  subtitles or audio track choice: the default track is used.
- A conversion starts a minute before the resume point and its timeline grows as
  it goes. It uses disk space up to about the size of the film, in
  `/config/transcode`, until you leave the player.
- Native playback engines (libmpv, Media3, AVPlayer) not started.
- No metadata, artwork or filesystem-triggered scans.
- UI shows only the first 500 items; no virtualised grid.
- Browsers keep the session token in local storage (30 days), so script injected
  into the page could read it. The desktop client does not remember sign-in.
- Home-screen web app has no offline support. Not tested on a real iPhone/iPad.
- Safari cannot play MKV; until remuxing exists, many files will not play there.
- Stream tickets appear in the URL (a reverse proxy may log them) and are lost
  on server restart.
- Stream path check and file open are separate steps; someone able to write to
  the media folder could race them.
- File identity is sampled, not a full hash. Ambiguous renames become new items.
- Database calls run on async threads; not load tested.
- No Content-Security-Policy yet (the UI uses `document::eval`).
- No device list, session revocation by admin, or backup tooling.
- Preferences are not stored yet (ADR 0004 describes the model).

- Arrow keys move within the poster grid only; the sidebar needs Tab, a pointer
  or touch.
