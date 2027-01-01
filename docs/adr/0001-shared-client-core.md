# ADR 0001: share the client below the renderer

Status: accepted as a working direction (2026-review applied). The playback
composition and TV parts are **not proven** yet.

## Decision
- `fenrir-client`: state, view models, navigation intent, API access, playback
  decisions. No UI dependency.
- `fenrir-ui`: Dioxus renderer for browsing and settings on web, Windows, macOS,
  Linux, Android, Android TV, Fire OS, iOS, and Vega OS through Amazon's WebView.
- **The playback screen belongs to the platform.** Each engine supplies its own
  video surface, subtitle plane and, where overlay on the WebView fails, native
  controls driven by the same action/state contract.
- **tvOS:** a thin SwiftUI/UIKit + AVKit shell over the Rust core. Focus on TV
  platforms belongs to the platform; the core only names actions and what to
  restore. This adds Swift, isolated behind the core (specification section 5).
- The renderer owns focus and accessibility. `fenrir-client::focus` is a helper
  for web/WebView renderers, which have no usable remote-control focus.

## Update 2027-01-01 (owner)
iPhone and iPad start as the web player added to the Home Screen, which needs no
Apple fee. Limits: Safari codecs only, no downloads. Apple TV has no browser, so
it still needs the native shell.

## Gates (a target is "supported" only after passing on that target)
Fixtures: dual-audio HEVC Main 10 MKV, font-heavy ASS, PGS. Check subtitle
layout after seek, track switching, HDR output, fullscreen/resume, and focus
returning to the originating item.

| Target | Open question |
|---|---|
| Windows | WebView2 controls over a libmpv surface (do this first) |
| Linux | libmpv render API with WebKitGTK, X11 and Wayland |
| macOS / iOS | native controls and ASS alongside AVKit or libmpv |
| Android TV | Media3 `SurfaceView` with native overlay |
| tvOS | AVKit needs fMP4/HLS remux; AVKit overlays are user-invoked, so ASS needs its own plane or burn-in |

## Alternatives
- One GPU renderer everywhere (Dioxus Native is experimental; Makepad and Slint
  unproven on TV): would need its own TV, accessibility and web proof.
- `react-native-tvos`: has a real TV path but adds a JavaScript runtime. Revisit
  only if the tvOS shell duplicates too much.
