# Feature tracker (2027-01-01)

**Verified**: automated test passed. **Implemented**: code exists, not verified
in its target setting. Anything not listed is not started.

| Feature | State |
|---|---|
| First account becomes admin, Argon2id login, login limiting, logout | Verified (unit/API tests) |
| Default Movies, TV and Anime libraries, custom libraries, per-user order and hiding, sidebar and Settings | Verified (API and end-to-end tests) |
| Edit a library: rename, several folders, scan | Verified (API tests; adding a folder end to end) |
| Drag (or arrow keys on the handle) to reorder libraries | Verified in Chromium; not on a touch screen |
| Scheduled scanning (hourly by default) | Scan and setting verified; the timer itself is not tested |
| Library types (movies, TV, anime, other); no type-specific settings work yet | Verified (API tests) |
| Choose library folders by browsing the server, or paste a path | Verified (API and end-to-end tests) |
| One tile per show in TV and anime libraries, opening to its episodes (no season level) | Verified (API and end-to-end tests) |
| Audio conversion to AAC and MKV repackaging (HLS) | Verified with an AC3 test film in Chrome-family browsers; not on Apple devices |
| Posters, titles, descriptions, ratings and cast from TMDB (films, shows, episodes) | Verified against a stand-in TMDB; not yet with a real library |
| Media page with Play/Resume, mark watched, edit, refresh and change match | Verified (end-to-end; change match by API test) |
| Update all details for a whole library, keeping chosen matches and edited text | Verified (API and end-to-end tests); Shoko libraries not tried against a real Shoko |
| Choose audio track and text subtitles, remembered per show | Verified (end-to-end, synthetic file); not on a real library, TV or Apple device |
| Styled (ASS) subtitles with the file's own fonts, in web browsers | Verified in Chromium with a synthetic file; not on a real release, TV or Safari |
| Colour themes: presets, own colours, share as text, optional per-account sync | Verified (API and end-to-end tests); layout rearranging not built |
| Convert the picture only when a device cannot decode it; looks at a file as its page opens | Decision tested; software conversion tried in CI and locally; graphics hardware not tried |
| Remove from Continue watching / mark unwatched; menus stay on screen | Browser tested |
| TheTVDB for shows TMDB does not have (needs a key) | Tested against a stand-in; not yet against TheTVDB itself |
| Player with its own controls: whole-film timeline, skip 10s/30s, audio, subtitles, speed, next episode with countdown | Browser tested; not on a phone, TV or Apple device |
| Compact or expanded series view; expanded glides to the season being watched | Browser tested; the glide not checked by a test |
| Progress bars on part-watched posters; optional smooth switching | Browser tested in part |
| Film and episode pages: file facts, rest of the season, full cast and recommendations in scrolling rows | Browser tested |
| Per-viewer hiding of anime filler (lists from animefillerlist.com), in lists, counts, Continue watching and next episode; every list on the site is saved, checked weekly and kept if the site goes away | Tested against a stand-in; not yet against the real site |\n| Marking several films, shows, seasons or episodes watched or unwatched at once | Verified in Chromium |
| Search by film or show name across libraries; lists of any length | Verified (API and end-to-end tests); more than 500 items not tried |
| Plex-style layout, consistent controls and plain wording | Verified in Chromium and the Windows client; no TV, phone or Apple device yet |
| Watched tick and unwatched-episode count on posters | Verified (end-to-end) |
| Link an anime library to Shoko: groups as shows, series as seasons, its titles, artwork and cast | Verified against a stand-in Shoko; not yet against a real one |
| Home: Continue watching, then a scrolling strip per library; the logo goes home | Verified (API and end-to-end) |
| Collections tab in movie libraries (film series with two or more films) | Verified (API and end-to-end, stand-in TMDB) |
| Recommended on film and show pages, from your own library | Verified (API and end-to-end for films) |
| Play in the middle of a poster and a "⋮" menu on hover; touch and TV open the page instead | Verified in Chromium; not on a real phone or TV |
| F app icon for browser tab, home screen and Windows window | Icons served; not checked on a device |
| IMDb ratings (from its published files) and Rotten Tomatoes (through OMDb with your own free key), named on each page, each able to be hidden per person | Tested against stand-ins; not yet against IMDb or OMDb |
| Change a poster (from TMDB or your own picture), kept through refreshes, with Automatic to undo | Browser and API tested against a stand-in |
| Expanded series view: a bar to jump to any season | Browser tested |
| Own TMDB key in Settings | Verified (API tests) |
| Sort by title or date added, unwatched-only filter | Verified (API and end-to-end tests) |
| Per-user library access, admin-only management | Verified (API tests) |
| Family accounts in Settings: add, remove, set passwords, choose libraries; change own password; see and sign out devices | Verified (API and end-to-end tests) |
| Skip intro, recap and credits: from chapter names, by comparing episodes' sound, or set by hand; button or automatic, per viewer | Verified with synthetic files (server and browser tests); not yet on real releases |
| Administrator's dashboard: who is watching and how, library sizes, scan and listening progress | Verified by API and browser tests |
| Database backups: daily and on demand, download, restore at restart | Verified by API and browser tests; restore not yet tried in the container |
| Bring watch history over from Plex or Jellyfin, with a preview first | Verified against stand-ins; not yet against a real Plex or Jellyfin |
| New files picked up by watching library folders; "Recently added" rows on Home | Verified with a local folder; not yet inside the container on a NAS |
| Private playlists: add from a page or a selection, reorder, play through | Verified by API and browser tests |
| Incremental read-only scan; rename, outage and replacement handling | Verified (API tests) |
| Direct file streaming with ranges and revocable tickets | Verified |
| Per-user watched state, resume position, unwatched counts | Verified (API); UI verified for progress badge |
| Browser player: sign in, add library, browse, play, keyboard navigation | Verified in headless Edge |
| Windows client against the same server | Verified on this PC, debug build, no installer |
| Track preference matching, playback method decision | Verified as pure functions only; not wired to server or player |
| Docker image and Compose | Verified in CI (Linux x86-64): build, browse, play, restart, read-only media; not yet run on a NAS |
| Installable web app, remembered sign-in, phone layout | Verified in Chromium; no Apple device yet |
| Linux server | Verified in the container |
