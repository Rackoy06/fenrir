# Known issues and limits

- Docker image (x86-64 only) tested only in CI, not on TrueNAS or Unraid.
- No TLS. Use on a trusted LAN only.
- A first scan of a large library shows nothing until it finishes, with no
  progress count.
- A new server belongs to whoever creates the first account. Sign up as soon as
  it starts.
- Sound a browser cannot play (AC3, DTS, TrueHD) is converted to AAC and files
  that will not open are repackaged, picture untouched.
- The picture is converted (to 1080p H.264 at most) only for a device that
  cannot decode it. Without a graphics device passed in, the processor does it,
  and a weak one may not keep up with 4K or HEVC. HDR10 and HLG are
  tone-mapped when converted (not checked on a real HDR screen or film);
  Dolby Vision without an HDR10 layer may show wrong colours. There is no quality or
  bandwidth setting. Hardware conversion has not been tried on real hardware.
- Subtitles: text tracks inside the file, and `.srt`, `.ass`, `.ssa` or `.vtt`
  files beside it with the same name (`Film.en.srt`). Files must be UTF-8.
  Picture subtitles (PGS, DVD) and subtitles in a separate folder are not
  offered.
- Styled (ASS) subtitles keep their look in web browsers only. They show as
  plain text in the Windows client and on iPhone, whose full screen shows the
  video with Apple's own controls. A font that is not
  inside the file is replaced, and Japanese or Chinese text then may not show. Turning them on reads the whole file, so a large film takes a while
  the first time, and they are read again after a server restart.
- A conversion starts ten seconds before the resume point. Skipping beyond what
  has been converted starts it again from there. It uses disk space up to about the size of the film, in
  `/config/transcode`, until you leave the player.
- No intro or credit skipping, and no picture previews on the timeline.
- Season posters and casts longer than twenty appear after **Update all
  details**. Shoko seasons use the show's poster.
- Native playback engines (libmpv, Media3, AVPlayer) not started.
- No filesystem-triggered scans.
- Without Shoko, anime is matched on TMDB like other TV, which is often wrong
  about its seasons and numbering. Episodes need `S01E02` or `1x02` in the name.
- Shoko: never run against a real server yet (written for Shoko 6). It is read
  after each scan, not when Shoko changes. A large collection takes several
  requests per series. Watched status is not sent either way. A file covering
  several episodes is listed once. Missing episodes are not shown. Shoko's
  address is used over plain HTTP unless you type `https://`.
- Recommended and Collections list only what is in your library, so both stay
  empty until it holds related titles. Shoko anime has no collections.
- The Windows program file itself has no icon yet, only its window.
- The first automatic match can be wrong; use **Change match** on its page.
- Change match on a show replaces edits made to its episodes.
- Renaming a show's folder loses its match and edits.
- Metadata is in English only. It is not re-fetched on a schedule, so ratings
  are as they were when fetched.
- Uploaded posters are files in `/config/artwork`; database backups do not
  include them. Season posters cannot be changed.
- IMDb's episode file is large (about 50 MB) and is fetched again, at most
  daily, when new episodes arrive. Rotten Tomatoes scores arrive at most 900 a
  day, so a large library takes several days.
- Posters are served without sign-in (their names are TMDB's public ones).
- The TMDB key inside a published image can be extracted by anyone who has it.
- Very long libraries are fetched whole, 500 at a time; no virtualised grid.
- Search looks at film and show names only, not episodes or cast.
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
- The administrator cannot see other people's devices (changing their password
  signs them out). No backup tooling.
- Customisation covers colours only: nothing can be moved or rearranged, and
  there is no light preset. The Windows client does not keep colours between
  runs unless the server syncs them.

- Arrow keys move within the poster grid only; the sidebar needs Tab, a pointer
  or touch.
- Anime filler is matched by exact show title.
- Intro and credit finding has only been tried on made-up sound, not real
  episodes. It compares each episode with up to three neighbours in its season,
  so a season with one episode gets nothing, and an opening that differs in
  every episode is not found. Recaps come from chapters only. Listening reads
  the first ten and last five minutes of each episode once; it waits while
  anything is being converted, but not for a file being played as it is.
- Files holding several episodes are not listened to.
- Restoring a backup takes effect when the container is restarted. It signs
  everyone out, and does not include downloaded artwork, which is fetched again.
  Backups sit in the same folder as the database: download one now and then if
  that disk is the only copy.
- "Now playing" is what players report. One that is closed without saying so
  stays listed for five minutes.
- Bringing history over from Plex or Jellyfin is tested against stand-ins, not
  real servers. Titles are matched by file name, then by show, season and
  episode, or by film name and year; anything ambiguous is left alone. A Plex
  token carries the history of the person it belongs to. Ratings, playlists and
  collections are not brought over.
- New files are noticed about a minute after they stop changing, when written
  on the server's own machine. Files added to a network share from elsewhere,
  and folders the system will not watch, wait for the scheduled scan.
- Playlists hold up to 500 entries, are private to their
  owner, and are reordered one place at a time.
- "Bring them over" reads the other server again, so if something was watched
  between looking and bringing, that comes too.
- While downloads keep arriving, a library is rescanned at most every five
  minutes.
