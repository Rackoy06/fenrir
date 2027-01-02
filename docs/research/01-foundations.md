# Research: foundations, licences, platforms (2027-01-01)

Status words used here: **checked** (read from the primary source), **reported**
(third-party pages, not confirmed against a vendor source), **unverified**.

## Upstream projects (licence per GitHub API, checked)

| Project | Licence | How Fenrir uses it |
|---|---|---|
| jellyfin / jellyfin-web / jellyfin-androidtv | GPL-2.0 | Behavioural reference only. No code copied: treat as GPL-2.0-only until a file says otherwise, which cannot be combined with GPL-3.0 code. |
| jellyfin-ffmpeg | GPL-2+/3+ as packaged (debian/copyright) | Run as a separate process. Best source of hardware-transcode patches and builds. |
| Swiftfin | MPL-2.0 | Reference for Apple TV playback behaviour. |
| intro-skipper | GPL-3.0 | Reference for chromaprint-based segment detection. |
| Shokofin, ShokoServer | MIT | Reference for the Shoko REST and SignalR APIs. |
| ShokoRelay (user's fork, `shoko-groups`) | GPL-3.0 | Grouping rules (the owner's own addition to the fork) reimplemented in `fenrir-anime`. |
| libass | ISC | Subtitle rendering. |
| mpv / libmpv | GPL by default, LGPL build option | Desktop player. Ship only an LGPL build, or keep it a separate process. |
| Dioxus | Apache-2.0 / MIT | UI candidate. |
| Makepad | MIT | UI candidate for tvOS. |
| Slint | GPL-3.0 / royalty-free / commercial | Royalty-free tier excludes embedded; TV classification unverified. |

## Why Jellyfin is a reference and not the base

Forking it means a C#/.NET server, which contradicts Rust-first, and it brings
the per-platform client split the specification rejects (web, Android TV in
Kotlin, Swiftfin in Swift). The useful acceleration is: jellyfin-ffmpeg as a
binary, its device-profile and transcode-reason behaviour as a model, and its
database as a migration source. A Jellyfin-compatible API shim would give
third-party TV clients early, but it pins Fenrir's data model to Jellyfin's;
not planned.

## Platform restrictions that shape the design

1. **tvOS has no WebView** (reported, consistent across sources). An HTML UI in
   a WebView cannot run on Apple TV.
2. **New Fire TV sticks run Vega OS**, which cannot install Android APKs
   (reported). Amazon documents a Vega WebView for web apps, including HEVC
   Main 10 and HDR on the current device (checked: developer.amazon.com/docs/vega),
   so the web UI in a thin wrapper is the candidate route. Older and Plus/Max
   models run Fire OS (Android).
3. **Apple distribution** for iOS and Apple TV needs the paid Developer Program
   (about USD 99 a year) to avoid the 7-day expiry of free personal-team
   provisioning, and a Mac to build. Recurring cost: **needs the owner's
   approval**. macOS apps can be distributed without it, with a Gatekeeper prompt.
4. **Android developer verification** is rolling out (reported: from 2026-09-30
   in some regions, globally 2027). A free limited-distribution account with a
   device cap, and an advanced flow for unverified apps, are reported.
5. **GPL and the App Store conflict.** Client code must be MPL-2.0 (or carry an
   App Store exception) and must not include third-party GPL code.
6. **Samsung Tizen / LG webOS** run web apps, so the web build is the route.
   **Roku** needs BrightScript: out of scope unless that changes.
7. **Browsers** cannot play most MKV files or render ASS natively: remux or
   transcode, plus libass compiled to WebAssembly.

## Still unverified (needs a spike before it is relied on)

- wgpu / Dioxus Native / Slint / Makepad on real Apple TV.
- D-pad and performance behaviour of a Dioxus WebView on a low-end Android TV.
- libmpv inside or under a Dioxus window (Windows, macOS, Linux, Android).
- Which Fire TV models the intended users own.
- Vega OS app options for a Rust core.
