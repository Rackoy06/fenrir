# FENRIR — Complete Project Specification and Development Instructions

## 1. Project identity

**Project name:** Fenrir  
**Server application:** Fenrir Media Server  
**Client application:** Fenrir  
**Project directory:** `fenrir`

Fenrir is named after the wolf from Norse mythology, representing power, speed and freedom.

Fenrir is intended to be a complete, modern, free and open-source self-hosted media server and playback ecosystem.

The primary purpose of this project is personal use, including use by my family and friends. Friends should also be able to deploy and operate their own independent Fenrir servers.

This is not a commercial project. Popularity, monetisation and market share are not objectives.

Permanent logo design and visual branding will be completed later. Use temporary original branding until further instructions are provided.

## 2. Project philosophy

The following principles are fundamental and must not be compromised:

- The consumer comes first.
- Completely free and open-source software.
- No subscriptions.
- No monetisation.
- No premium features.
- No advertisements.
- No mandatory cloud accounts.
- No mandatory centralised infrastructure.
- No unnecessary telemetry.
- Full ownership and control over personal media.
- High performance and low resource consumption.
- Consistent functionality across supported devices.
- Security and privacy by design.
- Independence from commercial media server providers.

All functionality implemented by Fenrir must be freely available.

Where third-party platforms or external providers impose unavoidable costs, licensing restrictions or distribution fees, document them clearly and investigate alternatives.

Do not introduce recurring infrastructure expenses without explicit approval.

## 3. Overall objective

Build a complete alternative to Plex that combines:

- The maturity and openness of Jellyfin.
- The functionality and usability that users appreciate in Plex.
- The performance and memory safety of Rust.
- A modern and original application interface.
- Native Shoko integration.
- One shared application codebase across supported platforms.
- Optional integration with Mediarr.

Fenrir should eventually be capable of replacing Plex completely in my existing self-hosted environment.

This includes both the server and all client applications, not simply a web interface or Jellyfin skin.

Use Plex as a functional and usability benchmark, including its library behaviour, playback features, episode counts, remote access and settings organisation.

Develop an original, visually distinct interface rather than copying proprietary Plex assets, code or its exact visual design.

## 4. Jellyfin and existing open-source foundations

Investigate Jellyfin as a potential technical foundation before beginning implementation.

Relevant repositories and projects include:

- https://github.com/jellyfin/jellyfin
- https://github.com/jellyfin/jellyfin-web
- Jellyfin client applications.
- Jellyfin FFmpeg integration.
- Existing open-source media playback libraries.
- Existing open-source intro and credit detection projects.
- https://github.com/Rackoy06/ShokoRelay

Jellyfin is written primarily in C#/.NET, whereas Fenrir should be Rust-first.

Determine which components should be:

- Reused directly where appropriate.
- Temporarily integrated.
- Independently reimplemented in Rust.
- Replaced with more suitable existing libraries.
- Used only as architectural or behavioural references.

Do not blindly translate the entire Jellyfin codebase into Rust.

Prefer mature, proven implementations where rewriting them would introduce unnecessary complexity or security risks.

Audit all software licences and dependencies. Comply with applicable licensing requirements, including retaining required attribution and source availability obligations.

Do not incorporate proprietary Plex source code, artwork or other proprietary assets.

## 5. Programming language and technical architecture

Rust should be the primary programming language for Fenrir.

Prioritise Rust for:

- Media server.
- API.
- Authentication.
- Library management.
- Database integration.
- Background workers.
- Metadata processing.
- Playback coordination.
- Shared client logic.
- Platform integrations where practical.

Investigate suitable technologies, including but not limited to:

- Tokio.
- Axum.
- SQLite.
- Dioxus.
- Slint.
- WebAssembly.
- FFmpeg.
- libmpv.
- libass.
- Native operating system playback APIs.

Do not treat these candidates as mandatory dependencies. Research and select technologies according to compatibility, security, performance, maintainability, maturity and licensing.

Avoid unnecessarily introducing additional languages or separate runtimes.

Where another language is technically required for platform-specific functionality, isolate that implementation behind a shared Rust interface.

Use a modular architecture so that individual components could eventually be rewritten in BlooD or another language without replacing the entire ecosystem.

Benchmark actual performance. Do not assume that adopting Rust alone guarantees improved performance.

## 6. Universal client application

One of the most important requirements is to maintain a single shared client application codebase throughout the ecosystem.

Do not independently build substantially different applications for desktop, mobile and television unless absolutely necessary.

All applications should share:

- Application logic.
- API interactions.
- User interface components.
- Design system.
- Navigation structure.
- Settings.
- Playback behaviour.
- Terminology.
- User preferences.
- Library presentation.
- Feature availability.

The same user should be able to move between desktop, mobile and television without needing to learn a substantially different application.

Use responsive layouts that adjust to screen sizes, viewing distances and input methods while maintaining a consistent experience.

Support the following primary platforms:

- Windows.
- macOS.
- Linux.
- Web browsers.
- Android.
- iOS.
- iPadOS.
- Android TV.
- Google TV.
- Amazon Fire TV and Fire Stick.
- Apple TV.

Investigate secondary platforms:

- Samsung Tizen.
- LG webOS.
- Roku.
- Chromecast.
- Other smart televisions and streaming devices.

Support mouse, keyboard, touchscreens, television remote controls, directional navigation and accessibility features.

Accept that some platforms require platform-specific playback engines, distribution methods or user-interface adaptations.

Maintain feature parity wherever technically possible.

Before committing to a UI framework, demonstrate that the chosen architecture can realistically support desktop, web, mobile and television applications.

Television compatibility must be investigated at the beginning of the project, not postponed until the desktop application is complete.

Maintain an explicit platform compatibility matrix and document any limitations.

## 7. Fenrir Media Server

Develop a standalone media server with a built-in web management interface.

The server must support Docker deployment and be suitable for:

- TrueNAS SCALE.
- Unraid.
- Linux.
- NAS systems.
- Docker Compose.
- Dockge.
- Other self-hosted environments.

Provide:

- Multi-stage Docker builds.
- Minimal production container images.
- Persistent configuration storage.
- Configurable media directories.
- Configurable metadata directories.
- Configurable cache directories.
- Separate transcoding directories.
- Hardware acceleration.
- Health checks.
- Environment variable configuration.
- Graceful shutdown.
- Database backup and restoration.
- Configurable network settings.
- Configurable ports.
- Clear installation documentation.

Use a sensible default port that avoids known conflicts where practical, with manual configuration and clear handling of unavailable ports.

The web interface should provide both the regular media viewing experience and a restricted administrative management area.

Administrators should be able to manage the entire server remotely without needing terminal access for normal operations.

Build the frontend into the production server package where practical to simplify installation and deployment.

## 8. User interface and experience

Develop a modern, responsive, original media-focused interface.

Take functional inspiration from Plex, particularly its:

- Library navigation.
- Home screen organisation.
- Episode counts.
- Poster presentation.
- Season presentation.
- Continue Watching.
- Playback controls.
- Settings organisation.
- Server management.
- Library pinning.
- Collections.

Fenrir should have a consistent, polished interface rather than appearing as a collection of separately developed applications.

Provide:

- Configurable home screens.
- User-customisable library ordering.
- Optional library pinning.
- Responsive poster grids.
- Adjustable poster sizes.
- Light and dark themes.
- Accessible colour schemes.
- Smooth but lightweight animations.
- Fast navigation.
- Keyboard navigation.
- Television remote navigation.
- Clear playback and server status indicators.

Avoid unnecessary animations, background effects or visual complexity that negatively affect low-powered devices.

Temporary branding should be easily replaceable from a central configuration.

## 9. Media library support

Support:

- Movies.
- Television.
- Anime.
- Music.
- Music videos.
- Documentaries.
- Home videos.
- Personal media.
- Audiobooks.
- Other configurable library types.

Implement:

- Automatic library scanning.
- Scheduled scanning.
- Filesystem change detection.
- Incremental scanning.
- Multiple library directories.
- Metadata identification.
- Manual media matching.
- Rematching.
- Local metadata files.
- Collections.
- Smart collections.
- Playlists.
- Custom sorting.
- Advanced filtering.
- Configurable library permissions.

Prefer incremental scanning and avoid unnecessary full-library rescans.

Media libraries must support read-only mounts.

Fenrir must not automatically rename, move, modify or delete source media unless explicitly instructed and authorised by the administrator.

By default, Fenrir is a media serving and consumption application, not a media file organisation application.

## 10. Metadata and artwork

Investigate appropriate metadata providers, including:

- TMDB.
- TVDB.
- AniDB.
- MusicBrainz.
- Local NFO files.
- Local artwork.
- Additional configurable providers.

Support:

- Posters.
- Backgrounds.
- Logos.
- Season posters.
- Episode thumbnails.
- Cast and crew.
- Descriptions.
- Genres.
- Ratings.
- Release dates.
- Production information.
- Trailers.
- Extras.

Metadata provider priorities must be configurable.

Automatic artwork selection should be deterministic and predictable.

Provide an option to automatically select the highest-ranked poster from the preferred metadata provider, rather than seemingly random artwork.

Manual poster selections, artwork overrides and metadata corrections must remain unchanged during subsequent library scans and metadata refreshes unless explicitly reset.

Cache metadata and artwork efficiently.

## 11. Episode counts and library behaviour

Implement accurate and intuitive episode counts comparable to the functionality users appreciate in Plex.

Support:

- Unwatched episode count badges.
- Watched indicators.
- Partially watched indicators.
- Season-level episode counts.
- Series-level episode counts.
- Franchise-level episode counts.
- Recently Added.
- Continue Watching.
- Next Up.
- Recently Released.
- Recently Watched.
- Collections.

Episode counts must reflect the individual user's watch status.

Watching an episode on any device must immediately or promptly update the relevant counts across other connected devices.

Provide options controlling the display of missing and unreleased episodes.

Do not display misleading episode counts when metadata is incomplete or episodes are not available.

## 12. Native Shoko Server integration

This is a fundamental requirement for Fenrir.

Implement the functionality of my existing Shoko Relay fork directly into Fenrir so that an external plugin, Plex scanner or generated Shoko Relay virtual filesystem is not required.

Reference:

https://github.com/Rackoy06/ShokoRelay

Investigate the `shoko-groups` branch and the existing Shoko Group Structure functionality.

The intended behaviour is:

- One Fenrir television series per Shoko group when group-based presentation is enabled.
- Individual Shoko entries displayed as seasons or equivalent grouped entries.
- Related anime seasons, movies, OVAs and specials presented together.
- Preserve Shoko group ordering.
- Preserve Shoko titles.
- Preserve Shoko posters and artwork.
- Preserve Shoko metadata.
- Maintain accurate episode counts.
- Avoid forcing every special or movie into Season 0.
- Avoid displaying every related anime entry as an independent library item when grouping is enabled.

For example, a Shoko group containing three television seasons, two movies and one OVA should be capable of appearing as one series in Fenrir, with all six components displayed within that series according to the Shoko group structure.

Provide configurable anime library modes:

1. Standard metadata-based anime management.
2. Shoko-managed libraries.
3. Franchise-based grouping.
4. Individual anime entries.

Implement direct integration with supported Shoko APIs.

Support:

- Shoko library discovery.
- Configurable file path mapping.
- Shoko metadata retrieval.
- Shoko group discovery.
- Automatic updates when Shoko changes.
- Stable media identifiers.
- Graceful handling of temporary Shoko unavailability.
- Preservation of watched status and progress.
- Accurate anime-specific episode numbering.

Shoko remains responsible for organising, renaming and moving its media files.

Fenrir should access Shoko libraries in read-only mode by default.

Never directly modify Shoko databases.

Watched-status synchronisation from Fenrir back to Shoko must be disabled by default and separately configurable.

Shoko must remain completely optional for users who do not use it.

## 13. Audio and subtitle preference persistence

This is another fundamental requirement.

When a user selects an audio or subtitle track on one episode of a television series, Fenrir should remember that selection and automatically select the equivalent track for subsequent episodes.

The behaviour should be consistent with the useful series-level audio and subtitle preferences found in Plex.

Preferences must persist across:

- Episodes.
- Seasons.
- Viewing sessions.
- Devices.
- Client applications.

Store preferences centrally on the server and maintain them separately for each user.

Support the following preference hierarchy:

1. Individual episode.
2. Season.
3. Series.
4. Anime franchise or Shoko group.
5. Library.
6. Global user preferences.

When changing tracks, allow the user to choose whether the change applies only to the current media item or future episodes of the series.

Disabling subtitles must also be remembered.

Match equivalent tracks using:

- Language.
- Track title.
- Forced status.
- Default status.
- Commentary status.
- Accessibility indicators.
- Subtitle type.
- Audio characteristics where relevant.

Do not rely exclusively on track numbers because track ordering can differ between media files.

For dual-audio anime, distinguish between:

- English audio.
- Japanese audio.
- Full subtitles.
- Signs and Songs.
- Forced subtitles.
- Commentary.
- Other language combinations.

Provide configurable fallback behaviour when the preferred track does not exist.

Do not silently select an inappropriate subtitle or audio track.

Synchronise these preferences across every supported client.

## 14. Universal playback engine

Develop robust media playback using mature, appropriately licensed libraries and platform-native hardware acceleration where available.

Support common formats, including:

- MKV.
- MP4.
- H.264.
- H.265/HEVC.
- HEVC Main 10.
- AV1.
- VP9.
- AAC.
- AC3.
- EAC3.
- FLAC.
- Opus.
- DTS.
- TrueHD where supported.

Investigate support for:

- HDR10.
- HDR10+.
- Dolby Vision.
- Dolby Atmos.
- Surround-sound passthrough.
- Hardware decoding.
- Hardware encoding.

Support:

- Multiple audio tracks.
- Multiple subtitle tracks.
- Multiple media versions.
- Chapters.
- Playback speed controls.
- Accurate seeking.
- Audio synchronisation.
- Subtitle synchronisation.
- Audio passthrough.
- Picture-in-picture where supported.

Maintain client capability profiles.

Do not unnecessarily implement video codecs from scratch.

Document device-specific playback limitations accurately.

## 15. Direct Play and transcoding

Direct Play should be prioritised wherever the client and network support it.

The preferred playback hierarchy should be:

1. Direct Play.
2. Direct Stream or remux.
3. Audio-only transcoding.
4. Video transcoding.

Do not unnecessarily transcode video when audio transcoding or container remuxing is sufficient.

Original quality should be preferred by default on compatible devices and connections.

Provide configurable local and remote playback quality.

Support hardware transcoding technologies where technically appropriate:

- Intel Quick Sync.
- NVIDIA NVENC/NVDEC.
- AMD hardware acceleration.
- VA-API.
- VideoToolbox.
- Other supported platform technologies.

Hardware transcoding must be completely free within Fenrir.

The playback dashboard should explain:

- Current playback method.
- Original media format.
- Output format.
- Video transcoding.
- Audio transcoding.
- Subtitle rendering method.
- Reason for transcoding.
- Bandwidth usage.
- Resolution.
- Hardware acceleration status.

Provide administrator controls for transcoding permissions, quality limits and resource limits.

## 16. Subtitle rendering

Support common subtitle formats, including:

- ASS.
- SSA.
- SRT.
- WebVTT.
- PGS.
- Other supported embedded and external formats.

Accurate ASS subtitle rendering is particularly important for anime.

Support:

- Subtitle positioning.
- Fonts.
- Formatting.
- Typesetting.
- Signs and Songs.
- Forced subtitles.
- Subtitle styling.
- Synchronisation adjustments.

Prioritise client-side subtitle rendering to avoid unnecessary video transcoding.

Investigate libass and suitable platform-specific alternatives.

## 17. Built-in intro, recap and credit detection

Provide automatic media segment detection directly within Fenrir without requiring external plugins or paid features.

Support:

- Intro detection.
- Opening sequence detection.
- Outro detection.
- Credit detection.
- Recap detection.
- Post-credit scene detection.
- Manual segment markers.
- Administrator corrections.

Investigate audio fingerprinting, visual analysis and existing appropriately licensed detection implementations.

Allow users to configure each detected segment independently:

- Never skip.
- Show a manual skip button.
- Automatically skip.

Support anime-specific opening and ending sequences.

Store detected segments centrally on the server.

Segment skipping must work consistently across all clients.

Avoid repeating expensive detection operations unnecessarily.

Support incremental detection, scheduled background processing, cancellation, resuming and configurable resource limits.

Allow detection thresholds and confidence levels to be exposed where appropriate.

Do not automatically skip post-credit scenes.

These features must be included in the standard, free installation.

## 18. Advanced playback features

Implement:

- Continue Watching.
- Next Episode autoplay.
- Configurable autoplay countdown.
- Watching progress synchronisation.
- Resume playback.
- Watched and unwatched status.
- Configurable watched thresholds.
- Watch history.
- Watch Together.
- Synchronised group playback.
- Offline downloads on compatible devices.
- Download quality settings.
- Download storage management.
- Playback bookmarks.
- Play queues.
- Shuffle.
- Repeat.
- Chapter thumbnails.
- Timeline preview thumbnails.
- Casting where supported.
- Picture-in-picture.
- Background audio playback where supported.

Investigate support for Live TV and DVR functionality.

All implemented functionality must remain free.

## 19. Remote access

Remote access should be straightforward for ordinary consumers, with convenience comparable to Plex wherever practical.

Support:

- Automatic local server discovery.
- Direct remote access.
- Optional automatic port forwarding using supported protocols.
- Manual port forwarding.
- IPv4.
- IPv6.
- HTTPS.
- Custom domains.
- Reverse proxies.
- Dynamic DNS.
- VPN-based connections.
- Multiple independently hosted servers.
- Automatic reconnection.
- Server invitations.
- Remote connection diagnostics.

Investigate secure solutions for restrictive networks and CGNAT, including:

- NAT traversal.
- Peer-to-peer connection establishment.
- Self-hosted rendezvous services.
- Self-hosted relays.
- Optional external relay services where explicitly configured.

Do not require a centralised Fenrir account or cloud service.

Direct remote access must be preferred where available.

Clearly indicate whether a connection is local, direct remote, VPN-based or relayed.

Do not assume that external relay bandwidth or infrastructure is freely available.

The core remote access experience must not depend on me operating expensive public infrastructure.

Automatic port forwarding must be an explicit administrator-controlled feature.

Do not expose unauthenticated or insecure services to the public internet.

## 20. User accounts and sharing

Support:

- Local administrator accounts.
- Local user accounts.
- Independent user profiles.
- Secure password authentication.
- Secure session management.
- Optional multi-factor authentication.
- Device authorisation.
- Device management.
- Server invitations.
- Family and friend sharing.
- Library-specific permissions.
- Content restrictions.
- Parental controls.
- User-specific bandwidth limits.
- User-specific transcoding permissions.
- Multiple independent servers.

Each user must have independent:

- Watching progress.
- Watch history.
- Audio preferences.
- Subtitle preferences.
- Interface preferences.
- Playback preferences.
- Library permissions.

No external account must be required for local server operation.

## 21. Server administration dashboard

Provide a comprehensive, intuitive administration interface.

Include:

- Active playback sessions.
- Connected users and devices.
- Direct Play sessions.
- Direct Stream sessions.
- Transcoding sessions.
- Transcoding reasons.
- CPU usage.
- RAM usage.
- Disk usage.
- Network usage.
- Hardware acceleration information.
- Server logs.
- Library scanning progress.
- Metadata refresh progress.
- Intro detection progress.
- Background task management.
- Remote access status.
- Server configuration.
- Backup management.
- Database health.
- Update notifications.

Store useful usage statistics locally.

Do not transmit private analytics externally by default.

## 22. Performance and resource efficiency

Fenrir must be suitable for both low-powered and high-performance servers.

My existing home server uses TrueNAS SCALE and currently has relatively limited CPU resources, so efficiency is particularly important.

Design for:

- Low idle RAM usage.
- Low idle CPU usage.
- Fast server startup.
- Fast library navigation.
- Large media libraries.
- At least tens of terabytes of media.
- Multiple concurrent streams.
- Efficient database queries.
- Appropriate indexes.
- Lazy loading.
- Paginated APIs.
- Virtualised poster grids.
- Efficient image caching.
- Incremental updates.
- Configurable background worker concurrency.
- Avoiding repeated media probing.
- Prioritising active playback over background tasks.

Support storing databases, metadata and caches on SSDs while storing media on separate HDD arrays.

Investigate configurable background workload limits so that intro detection, thumbnail extraction or scanning does not disrupt active streams.

Create repeatable performance benchmarks.

Compare Fenrir against equivalent workloads where possible rather than making unsupported performance claims.

## 23. Mediarr integration

Fenrir should eventually support optional integration with my separate open-source Mediarr project.

Mediarr is responsible for media acquisition, discovery, requests and automation.

Fenrir is responsible for media serving, organisation, playback and consumption.

Potential integration features include:

- Media requests directly from Fenrir.
- Watchlist synchronisation.
- Discovery of new movies and television.
- Missing content requests.
- New season notifications.
- Related anime release notifications.
- Download and acquisition status.
- Notifications when requested media becomes available.

Use documented APIs and keep integrations modular.

Fenrir must remain fully usable without Mediarr.

Mediarr must remain fully usable with other compatible media servers.

Do not modify the Mediarr project without explicit authorisation.

## 24. Migration from Plex and Jellyfin

Investigate migration functionality to help existing users move to Fenrir without losing their established libraries and preferences.

Where legitimately accessible, support importing:

- Library definitions.
- Watch history.
- Watched and unwatched states.
- Playback progress.
- Collections.
- Playlists.
- Custom posters.
- Metadata overrides.
- Audio preferences.
- Subtitle preferences.
- User preferences where technically possible.

Migration must be non-destructive.

Never modify a source server's database or media files without explicit authorisation.

Provide:

- Dry-run previews.
- Migration reports.
- Stable media matching.
- Error reporting.
- Duplicate handling.
- Backup and rollback procedures.

Document which metadata and preferences cannot be reliably migrated.

## 25. Security and data protection

Security must be considered throughout development.

Implement:

- Secure password hashing.
- Secure authentication tokens.
- Proper access control.
- Input validation.
- Rate limiting.
- TLS support.
- Secure secret storage.
- Dependency auditing.
- Filesystem permission enforcement.
- Protection against path traversal.
- Protection against unauthorised media access.
- Safe database migrations.
- Secure remote access.
- Graceful failure handling.

Never store secrets in source control.

Provide clear procedures for backup and restoration.

The default configuration must prioritise safety.

Fenrir must never risk damaging a user's existing media library.

## 26. Repository and architecture

Use a modular repository structure, preferably a Rust Cargo workspace where appropriate.

Separate components logically into:

- Server.
- Shared client core.
- Shared user interface.
- Playback coordination.
- Playback engines.
- Platform adapters.
- Metadata providers.
- Library management.
- Shoko integration.
- Anime grouping.
- Authentication.
- Remote access.
- Media segment detection.
- Transcoding.
- Database.
- API contracts.
- Migration tools.
- Mediarr integration.
- Deployment.
- Documentation.
- Tests.
- Benchmarks.

This is a suggested modular structure rather than a mandatory directory layout.

Establish clear interfaces between components.

Avoid premature fragmentation into unnecessarily large numbers of services.

Prioritise a simple deployment experience and maintainability.

## 27. Testing and verification

Implement comprehensive:

- Unit tests.
- Integration tests.
- API tests.
- Playback tests.
- Security tests.
- Database tests.
- Migration tests.
- User-interface tests.
- Platform compatibility tests.
- Performance benchmarks.
- Regression tests.

Pay particular attention to:

- Large media libraries.
- Multiple simultaneous streams.
- Low-powered servers.
- HEVC Main 10 playback.
- ASS subtitle rendering.
- Dual-audio anime.
- Shoko group ordering.
- Accurate episode counts.
- Persistent subtitle preferences.
- Persistent audio preferences.
- Intro and credit detection.
- Automatic skipping.
- Remote access.
- Interrupted connections.
- Database recovery.
- Read-only media mounts.

Do not declare functionality complete unless it has been appropriately tested.

Use synthetic or legitimately supplied test media.

Clearly distinguish implemented functionality from verified functionality and experimental functionality.

## 28. T3 development workflow

Use T3 as the project coordination environment.

Where multiple AI agents are available, establish the following responsibilities:

### Primary implementation agent

Responsible for:

- Architecture.
- Implementation.
- Documentation.
- Testing.
- Technical research.
- Resolving defects.
- Delivering working software.

### Independent review agent

Responsible for:

- Architecture review.
- Code review.
- Security review.
- Performance review.
- Testing verification.
- Licensing considerations.
- Challenging assumptions.
- Identifying missing functionality.

Use the existing T3 agent communication capabilities to collaborate directly wherever possible.

The primary implementation agent should consult the review agent about important technical decisions instead of repeatedly interrupting me.

The review agent should independently assess the work rather than automatically approving it.

Continue the implementation, review, correction and verification cycle until the relevant checkpoint is satisfactorily completed.

Do not create unnecessary additional agent threads or repeatedly reread the entire repository when existing project context is sufficient.

Be mindful of context consumption and model usage.

If agent-to-agent communication is unavailable, document that limitation rather than pretending collaboration has occurred.

## 29. Documentation and progress tracking

Maintain central project documentation containing:

- Complete project specification.
- Implementation roadmap.
- Architecture overview.
- Architecture decision records.
- Feature tracker.
- Known issues.
- Platform compatibility matrix.
- Testing results.
- Performance benchmarks.
- Licensing information.
- Deployment instructions.

Suggested primary specification location:

`docs/FENRIR_SPECIFICATION.md`

If supported by the available T3 capabilities, maintain a separate progress dashboard or update thread.

At meaningful development checkpoints, provide:

- Completed functionality.
- Screenshots where relevant.
- Implemented architecture.
- Test results.
- Known issues.
- Current development focus.
- Upcoming milestones.

Avoid requiring me to repeatedly request status updates.

Use factual progress updates rather than speculative completion percentages.

## 30. User approval requirements

Proceed autonomously with ordinary implementation decisions consistent with this specification.

Request my approval before:

- Fundamentally changing the project vision.
- Introducing mandatory paid dependencies or services.
- Introducing recurring infrastructure expenses.
- Making destructive changes.
- Modifying production systems.
- Modifying existing media files.
- Modifying Shoko databases.
- Modifying Mediarr or unrelated projects.
- Publishing public releases.
- Pushing commits to external repositories.
- Permanently selecting branding or a logo.
- Accessing sensitive production credentials or private systems beyond the agreed scope.

Do not interrupt me unnecessarily for ordinary technical choices that can be researched, tested and independently reviewed.

Document significant decisions and the reasons for making them.

## 31. Development roadmap

### Phase 0 — Research and feasibility

- Investigate Jellyfin and existing open-source implementations.
- Audit relevant licences.
- Evaluate Rust architecture.
- Evaluate shared cross-platform UI frameworks.
- Prototype universal media playback.
- Investigate television compatibility.
- Investigate Shoko integration.
- Investigate secure remote access.
- Establish performance targets.
- Identify major technical limitations.
- Establish the repository architecture.

### Phase 1 — Server foundation

- Rust media server.
- Database.
- Authentication.
- Server API.
- Library scanning.
- Metadata providers.
- Docker deployment.
- Web administration.
- Basic library functionality.

### Phase 2 — Shared application and playback

- Shared client core.
- Shared user interface.
- Desktop and web clients.
- Direct Play.
- Direct Stream.
- Transcoding.
- Subtitle rendering.
- Audio and subtitle preferences.
- Watching progress synchronisation.

### Phase 3 — Advanced library and playback functionality

- Native Shoko integration.
- Anime grouping.
- Accurate episode counts.
- Persistent series audio and subtitle preferences.
- Intro detection.
- Credit detection.
- Recap detection.
- Automatic skipping.
- Advanced metadata management.
- Collections and playlists.

### Phase 4 — Remote access and platform expansion

- Secure remote access.
- Family and friend sharing.
- Android.
- iOS.
- Android TV.
- Fire TV.
- Apple TV.
- Platform compatibility verification.

### Phase 5 — Ecosystem expansion

- Optional Mediarr integration.
- Plex and Jellyfin migration utilities.
- Watch Together.
- Offline downloads.
- Additional smart television platforms.
- Live TV and DVR.
- Accessibility improvements.
- Performance optimisation.
- Production hardening.

The roadmap may be refined after initial research.

Do not postpone cross-platform feasibility testing until Phase 4. Validate it during Phase 0 and maintain compatibility throughout development.

## 32. Definition of success

Fenrir should eventually allow me to replace Plex without losing the functionality I currently rely on.

It should provide:

- One consistent media experience across supported platforms.
- A lightweight and efficient self-hosted server.
- Straightforward Docker installation.
- Native Shoko integration without requiring Shoko Relay.
- Correct anime franchise presentation.
- Accurate episode counts.
- Predictable artwork selection.
- Persistent audio and subtitle preferences.
- Automatic intro and credit skipping.
- Reliable Direct Play.
- Free hardware transcoding.
- Secure remote access.
- Family and friend sharing.
- Optional Mediarr integration.
- No subscription or premium feature restrictions.

The project must remain suitable for personal use regardless of whether it becomes popular with other users.

## Initial task

Begin by inspecting the Fenrir project workspace and determining whether it is empty or contains existing implementation work.

Create the central project specification at `docs/FENRIR_SPECIFICATION.md` using this document as the authoritative starting point.

Create the initial implementation roadmap and research documentation.

Investigate how Jellyfin and other appropriately licensed projects can accelerate development without compromising Fenrir's Rust-first architecture or universal client objectives.

Determine the most appropriate architecture through research and practical prototypes.

Prioritise demonstrating that desktop, web, mobile and television clients can share substantial application and interface code while supporting reliable native media playback.

Coordinate with the independent review agent where available.

Identify technical risks, incompatible requirements and platform restrictions. Propose practical solutions while preserving the project vision.

Use temporary original branding and do not spend development time creating a permanent logo.

Once the initial architecture has been sufficiently researched, documented, tested and reviewed, proceed autonomously with implementation according to the agreed roadmap.

The objective is to build a genuinely functional, secure, maintainable and complete media server ecosystem, not merely an attractive prototype.

**Fenrir — Unleash your media.**
---

## Addendum, 2027-01-01 (owner clarification, relayed by the Codex side thread)

Fenrir is two separate products. **Fenrir Media Server** is the Docker image
that owns libraries, database, authentication, Shoko, scanning, streaming and
transcoding, and the server admin web UI (it may host the browser player).
**Fenrir** is a standalone client download that connects to an existing server.
It runs without Docker and ships with no server process, server database, media
scanner or server mode. It still does normal browsing and playback. Client code
and API contracts are shared across platforms behind a clear dependency boundary.

## Addendum, 2027-01-01: deep interface customisation (owner requirement)

A first-class design requirement on **every** player app: PC, web, mobile and TV.

- Users can rearrange the interface and change colours, layout and appearance.
  Jellyfin's custom CSS is the benchmark for flexibility.
- The server administrator can enable or disable syncing. When enabled,
  customisation follows the user's account across devices. Local customisation
  always works.
- Presets can be exported and imported, including onto a different server.
  They carry settings only: no credentials, server-specific IDs or watch history.
- Users can change the colours of the Fenrir logo, but cannot remove it or
  replace it with their own. This applies to presets and custom styling too.

Design direction (proposed by the agents, not yet built): a versioned,
platform-neutral appearance and layout schema in the client core, applied by
both web and native renderers; validation on import; optional per-platform
overrides; layouts that keep remote-control focus usable on TVs. Arbitrary CSS
can only be an optional extra for web renderers.

## Addendum, 2027-01-01 (owner): first-run setup

No setup code and no reading server logs. The first account created on a new
server is its administrator.

## Addendum, 2027-01-01 (owner): libraries

Movies, TV and Anime exist by default, in that order; using any of them is
optional. Users can reorder them, and more libraries can be added. Libraries are
managed in Settings, and navigation is a sidebar. Each library has a type
(movies, TV, anime or other) that decides which settings it offers; anime
libraries can link to Shoko for metadata and ordering. A library appears in
the sidebar only once it has a folder.

## Addendum, 2027-01-01 (owner): colours

The default is dark. There is no separate light theme or light/dark switch
(this replaces "light and dark themes" in section 8); people who want other
colours set them through customisation.

## Addendum, 2027-01-01 (owner): ease of use

Ease of use is a priority in everything, settings especially: keep the number of
presses to a minimum. Save changes as they are made rather than behind a Save
button, and go straight to the thing the user asked for. Removing something that
loses watch history still asks for confirmation.

## Addendum, 2027-01-01 (owner): metadata and media pages

Metadata works the Jellyfin way, at no cost to the user: TMDB with a key built
in (an own key is optional), and Shoko for anime when built. Each film, show
and episode can be refreshed, edited and re-matched. Opening one shows its
description, cast and ratings. Posters carry a watched tick in the top right,
as in Plex, and shows carry a count of unwatched episodes.

## Addendum, 2027-01-01 (owner): browsing

The logo in the top left is the Home button. Home shows Continue watching and
then one sideways strip, with arrows, per library; a library's own page shows
everything as a grid. Movie libraries have a Collections tab. Pointing at a
poster dims it and puts Play in the middle, with editing under a "⋮" button;
clicking elsewhere opens its page (description, rating, cast, recommended).
Where nothing can hover, as on a TV, clicking opens the page, which has Play.
The full name is used wherever it fits; the single F only where it does not,
such as app icons.

## Addendum, 2027-01-01 (owner): layout and updating

- Take layout and sizing cues from Plex's apps: poster size, library headers,
  and a media page with large artwork washed behind it.
- Simple yet sophisticated, immaculately styled, and understandable to someone
  who is not technical.
- A poster's episode-count badge is enough; no count is repeated under the title.
- Metadata can be refreshed for a whole library, not only one item at a time.
