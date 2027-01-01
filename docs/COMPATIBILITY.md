# Platform compatibility

| Platform | Route (ADR 0001) | State |
|---|---|---|
| Web (Edge) | Dioxus web | Verified with synthetic WebM |
| Windows | Dioxus desktop + libmpv | UI verified; libmpv not started |
| macOS, Linux | same | Not built |
| Android, Android TV, Fire OS | Dioxus WebView + Media3 | Not built (needs Android SDK) |
| iOS, iPadOS | Home-screen web app first (owner, 2027-01-01); native later if needed | Implemented; phone-size emulation only, no Apple device |
| Apple TV | SwiftUI/UIKit + AVKit over Rust core | Not built (needs Mac, hardware, fee approval) |
| Fire TV on Vega OS | web UI in Vega WebView | Not investigated beyond vendor docs |
| Tizen, webOS | web build | Not investigated |
| Roku, Chromecast | none chosen | Not investigated |

Television compatibility is **not yet demonstrated**. Arrow-key navigation in a
desktop browser is not evidence about TV hardware.
