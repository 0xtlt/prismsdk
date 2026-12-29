<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/header-dark.png">
    <img alt="Prism" src="assets/brand/header-light.png" width="375" height="130">
  </picture>
</p>

<h3 align="center">Write a UI once in Rust. Ship native everywhere.</h3>

<p align="center">Real native views on macOS, iOS and Android. Server-rendered HTML on the web. No WebView. No WASM.</p>

<p align="center">
  <a href="https://prismsdk.dev/"><img alt="Website: prismsdk.dev" src="https://img.shields.io/badge/website-prismsdk.dev-6366f1?style=for-the-badge&labelColor=1f2430"></a>
</p>

<p align="center">
  <a href="https://crates.io/crates/prismsdk"><img alt="crates.io: prismsdk" src="https://img.shields.io/crates/v/prismsdk?style=flat&label=prismsdk&labelColor=0d1117&color=6366f1"></a>&nbsp;
  <a href="https://docs.rs/prismsdk"><img alt="docs.rs: prismsdk" src="https://img.shields.io/docsrs/prismsdk?style=flat&label=docs.rs&labelColor=0d1117&color=1f2430"></a>&nbsp;
  <a href="#platforms-in-01"><img alt="Platforms: Web · macOS · iOS · Android" src="https://img.shields.io/badge/Web%20%C2%B7%20macOS-iOS%20%C2%B7%20Android-1f2430?style=flat&labelColor=0d1117"></a>&nbsp;
  <a href="#license"><img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-1f2430?style=flat&labelColor=0d1117"></a>
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> &nbsp;·&nbsp;
  <a href="#platforms-in-01">Platforms</a> &nbsp;·&nbsp;
  <a href="#architecture">Architecture</a> &nbsp;·&nbsp;
  <a href="https://prismsdk.dev/">Docs</a>
</p>

Write a UI once in Rust (GPUI-style API), ship it as:

| Target | How it renders | Command |
|---|---|---|
| **Web** | Server-side Rust → HTML/CSS + a small JS client receiving DOM patches over a WebSocket. **No WASM.** | `prism dev web` → http://localhost:3000 |
| **macOS** | Real AppKit views (`NSView`, `NSTextField`, `NSButton`), menu bar, tray | `prism dev macos` |
| **iOS** | Real UIKit views (`UIView`, `UILabel`, `UIButton`, `UITextField`), widgets + Dynamic Island | `prism dev ios` (simulator) / `prism run ios --device "My iPhone"` |
| **Android** | Real Android views (`TextView`, `Button`, `EditText`, `Switch`), home-screen widgets, ongoing notifications | `prism dev android` (emulator or phone) |

Also, as previews: tvOS, watchOS, visionOS, Linux (GTK 4), Windows, Wear OS, Android TV and car screens.

## Platforms in 0.1

| Platform | In 0.1 | Oldest version |
|---|---|---|
| Web | supported | a current browser (tested in Chrome) |
| macOS | supported | macOS 13 |
| iOS and iPadOS | supported | iOS 17 |
| Android (phones, tablets) | supported | Android 10 (API 29) |
| tvOS | preview | tvOS 17 |
| watchOS | preview | watchOS 10 |
| visionOS | preview | visionOS 26 |
| Linux | preview | GTK 4 |
| Windows | preview | Windows 10 1809 (the Windows App SDK's minimum); tested on Windows 11 |
| Wear OS, Android TV | preview | the Android APK, Android 10 (API 29) |
| Car screens (CarPlay, Android Auto, Automotive) | preview | those of iOS and Android |

**Supported** platforms are the ones Prism 0.1 is made for: they are tested on every change, and their bugs come first. **Preview** platforms work and can be tried, with gaps listed on their page, and are less tested on real devices.

**Status: 0.x preview.** The API may change between 0.x versions (a breaking change raises the middle number, as semver allows before 1.0); the [changelog](CHANGELOG.md) lists each one. Windows is the newest backend: what is not done or not yet seen working on a PC is listed under [Windows: Not yet](docs/src/platforms/windows.md#not-yet).

**Documentation: the [Prism book](https://prismsdk.dev/)** (sources in [`docs/`](docs/src/SUMMARY.md)), and the API reference on docs.rs. Each section below is a summary of a chapter.

## Quick start

```sh
cargo install prismsdk-cli   # or, in this repository: mise run cli
prism new my-app && cd my-app
prism dev web                # rebuilds and restarts on every save, on the same screen
prism dev ios                # same, in the iOS simulator
prism run ios --device "My iPhone"
prism build macos            # release .app with widgets and icon
prism publish ios --dry-run  # App Store build, checked (see Shipping to stores)
prism dev android            # the running emulator or a USB phone
prism build windows          # a zip: the app and its WinUI runtime (from any OS)
prism devices                # simulators, paired iPhones, Android devices
```

Prism needs Rust 1.94 or later.

```rust
use prism::prelude::*;

struct Counter { count: i32 }

impl Render for Counter {
    fn render(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div().p(24.).gap(12.)
            .child(text(format!("Count: {}", self.count)).text_size(32.).bold())
            .child(button("+1").on_click(cx.listener(|this, _, _| this.count += 1)))
    }
}

fn main() {
    Application::new().title("Counter").run(|cx| cx.new_entity(|_| Counter { count: 0 }));
}
```

`Prism.toml` configures the app (name, bundle id, icon, Apple team). → [Getting started](docs/src/getting-started.md), [the `prism` command](docs/src/cli.md)

## Updating state

State lives in entities, GPUI-style; listeners re-render their entity, and only notified entities re-render. → [Updating state](docs/src/guide/state.md)

## Async, network, storage

`cx.spawn` for async work on the UI thread, `cx.background` for blocking work, `prism::http` and `cx.storage()`. → [Async, network, storage](docs/src/guide/async.md)

## Responsive

Tailwind-style breakpoints (`.md(|s| …)`, `hidden_from`, `cx.breakpoint()`), resolved in the core for every backend. → [Responsive](docs/src/guide/responsive.md)

## Platform-specific UI

`.only(Platform::MOBILE)`, `.except(…)`, `.on(Platform::Web, …)` and `cx.platform()`. → [Platform-specific UI](docs/src/guide/platform-ui.md)

## Device information

`cx.device_info()`: kind, OS version, model, screen, orientation, foldable posture, window mode, browser. → [Device information](docs/src/guide/device-info.md)

## Data: local, synced, SQL

`cx.storage()` (this device), `cx.cloud_storage()` (iCloud key-value store, Android backup) and SQL with sqlx (`prism::db`). → [Data](docs/src/guide/data.md)

## Device APIs

Permissions, location, motion, photos and camera, haptics, clipboard, share sheet, URLs. → [Device APIs](docs/src/guide/device-apis.md)

## Security: secrets, biometrics, sign-in

Secrets in the Keychain, Android Keystore, Secret Service or Windows Credential Manager; Face ID, Touch ID, fingerprint, Windows Hello and WebAuthn checks; Sign in with Apple and OAuth/OpenID Connect sign-in with PKCE. → [Security](docs/src/guide/security.md)

## Background execution

Lifecycle events, `finish_in_background`, periodic tasks even when the app is closed. → [Background execution](docs/src/guide/background.md)

## Signed app updates (experimental)

Enable the project with `prism ota init`. Ship the native build once, then package a correction spanning ordinary Rust modules with `prism ota build`. → [Signed app updates](docs/src/guide/ota.md)

## Dialogs, menus, tray

Alerts, sheets, context menus, the menu bar (macOS, Linux, Windows) and tray. → [Dialogs, menus, tray](docs/src/guide/dialogs-menus.md)

## Images, long lists, gestures

`picture` (cached), `VirtualList`, pull to refresh, swipes. → [Images, long lists, gestures](docs/src/guide/images-lists-gestures.md)

## Languages, text size, motion

`locales/*.json` turned into typed functions at build time, CLDR plurals, right-to-left layouts, Dynamic Type, Reduce Motion. → [Languages, text size, motion](docs/src/guide/i18n.md)

## Motion

Transitions, transforms, enter/exit animations, loops and `with_animation`, native on every backend. → [Motion](docs/src/guide/motion.md)

## Charts and vector drawing

Line, bar and pie charts, rings, stats and sparklines in `prism::ui`, and `shape()` for your own drawings; also in widgets, Live Activities and car screens. → [Charts and vector drawing](docs/src/guide/charts.md)

## 3D scenes

`scene3d()`: meshes, glTF models with skeletal animations, instancing, physically based materials, shadows and environment lighting, drawn by the GPU (SceneKit, WebGL 2, OpenGL ES 3, OpenGL); orbit, spin, clips, transitions and taps run on the device, and only changed nodes are sent. → [3D scenes](docs/src/guide/scene3d.md)

## Accessibility

Built in: one description per node, mapped to ARIA, `UIAccessibility`, `NSAccessibility`, GTK, Android and UI Automation. → [Accessibility](docs/src/guide/accessibility.md)

## Components (`prism::ui`)

A themed, accessible component library with three levels of customization and a native escape hatch. → [Components](docs/src/guide/components.md)

## Forms and feedback

Native sliders, pickers, date and time pickers, password fields, text areas, spinners and toasts, plus absolute positioning for overlays. → [Forms and feedback](docs/src/guide/forms.md)

## Widgets, Live Activities, Dynamic Island, notifications

System surfaces described with the same elements as the UI: widgets, Live Activities, notifications with actions, light and dark. → [Widgets, Live Activities, notifications](docs/src/guide/system-surfaces.md)

## Remote push notifications

APNs, FCM, Web Push and UnifiedPush tokens and messages in the app, and `prism-push` to send them from your server. → [Remote push notifications](docs/src/guide/push.md)

## In-app purchases

One-time unlocks through StoreKit 2 and Google Play Billing, and through your own payment provider on the web (a webhook unlocks the user's open pages). `TestStore` sells from a `.storekit` file in debug builds, without App Store Connect. → [In-app purchases](docs/src/guide/purchases.md)

## In the car (CarPlay, Android Auto, Android Automotive)

Car screens from the platforms' templates (lists, grids, panes, tabs), rebuilt when the app changes. → [In the car](docs/src/guide/car.md)

## Navigation

A URL-style router with native stacks, tabs, sheets and deep links. → [Navigation](docs/src/guide/navigation.md)

## Web: inside your server, behind a CDN

The web backend is a library: mount it in Axum (or any server), export hashed static files for a CDN, or ship the Docker image. → [Web](docs/src/platforms/web.md)

### Docker (Linux)

`docker/web.Dockerfile` builds the server, its static files and assets. → [Web: Docker](docs/src/platforms/web.md#docker-linux)

## Performance

~0 % idle CPU, local updates (one patch for one changed row), GPU-composited views. → [Performance](docs/src/performance.md)

## Architecture

`prism-core` (elements, reconciler) → patches → `prism-web` or `prism-native` and the native backends. → [Architecture](docs/src/architecture.md)

### Adding a platform

A crate implementing `prism_native::Widgets`, an entry point and one `cfg` line. → [Adding a platform](docs/src/architecture.md#adding-a-platform)

## Development

```sh
mise install        # Rust 1.99 + platform targets
mise run test       # unit tests
mise run check      # type-check every target
mise run web        # the example, restarting on save (also `mise run dev`; macos, ios, android, macos-app, device)
mise run build      # every crate and the example
mise run docs       # the book, into docs/book
mise run clean      # delete target/, docs/book and the Docker images Prism built
```

→ [Development](docs/src/development.md), [CONTRIBUTING.md](CONTRIBUTING.md), [RELEASING.md](RELEASING.md), [CHANGELOG.md](CHANGELOG.md)

## Shipping to stores

`prism build android --aab` and `prism publish android` (Google Play), `--store` builds and `prism publish` for the App Store, notarized DMGs, `.deb` packages and Docker images, each with a `--dry-run`. → [Shipping](docs/src/shipping.md)

## tvOS

The UIKit backend adapted to the Siri Remote and the focus engine. → [tvOS](docs/src/platforms/tvos.md)

## watchOS

The app runs in Rust and a SwiftUI host draws it. → [watchOS](docs/src/platforms/watchos.md)

## visionOS

The UIKit backend in a window, like an iPad app. → [visionOS](docs/src/platforms/visionos.md)

## Linux (GTK 4)

Native GTK 4 widgets placed by prism-native's flexbox; notifications, tray, menu bar. → [Linux](docs/src/platforms/linux.md)

## Android

An APK without Gradle; a small Java host shows real Android views. Phones, tablets, Wear OS, Android TV. → [Android](docs/src/platforms/android.md)

## Windows

Real WinUI 3 controls (Windows App SDK, self-contained: its runtime goes next to the app) in a Win32 window, laid out by prism-native; UI Automation from WinUI; MSVC or MinGW. Notifications, tray, menu bar, secrets and Windows Hello; `prism build windows` makes a zip. A preview to try: no installer or Store submission yet, and some system dialogs are not yet proven on screen ([Not yet](docs/src/platforms/windows.md#not-yet)). → [Windows](docs/src/platforms/windows.md)

## Status

Primitives: `div`, `text`, `button`, `text_input` (secure, keyboards, submit), `text_area`, `toggle`, `slider`, `picker`, `date_picker`, `spinner`, `scroll`, `picture`, `shape`, `scene3d`, `VirtualList`, `screen`, `Router` (stacks, tabs, sheets). Component library `prism::ui`. Accessibility on all backends. Light/dark appearance.
Widgets, Live Activities (Dynamic Island), car screens (CarPlay, Android Auto, Automotive), notifications with actions, remote push (APNs, FCM, Web Push, UnifiedPush) with a server-side sender, in-app purchases (StoreKit 2, Google Play Billing, the app's own store on the web), background tasks, device APIs (location, motion, photos, camera, haptics, clipboard, share), secure storage, biometrics, Sign in with Apple, OAuth/OIDC sign-in, alerts, context menus, tray and app menus, charts (also in widgets), async tasks, HTTP, storage, i18n/RTL, Dynamic Type, animations, `prism` CLI.
Platforms: web, macOS, iOS/iPadOS and Android (phones, tablets) are supported; tvOS, watchOS, visionOS, Linux (GTK 4), Windows, Wear OS, Android TV and car screens are previews (see [Platforms in 0.1](#platforms-in-01)).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option. Contributions are dual licensed the same way ([CONTRIBUTING.md](CONTRIBUTING.md)).
