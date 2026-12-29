# The `prism` command

`prism` creates, runs, bundles and live-restarts Prism apps. Install it with
`cargo install prismsdk-cli` (or `mise run cli` in a checkout).

```text
prism new <name> [--prism <path>]       Create a project
prism run <target> [options]            Build and run
prism dev <target> [options]            Run, rebuild and restart on save (keeps the screen)
prism build <target> [options]          Build release artifacts
prism publish <target> [options]        Upload a store build (or notarize, macOS --direct)
prism ota <init|build>                  Configure or build a signed Rust update
prism config [--flavor <name>]          Print the resolved, validated Prism.toml
prism devices                           List simulators, emulators and devices
```

Targets: `web`, `macos`, `ios`, `tvos`, `watchos`, `visionos`, `android`,
`linux`, `windows`.

| Option | |
|---|---|
| `--flavor <name>` | build flavor from `[flavor.<name>]` in `Prism.toml` (fallback: `PRISM_FLAVOR`; independent of `--release`) |
| `--device <name\|udid>` | iOS: a real iPhone or iPad (signed with your team); Android: an `adb` serial (`emulator-5554`, a phone) |
| `--sim <name\|udid>` | iOS, tvOS, watchOS, visionOS: a simulator |
| `--release` | optimized build (`prism build` always is) |
| `--path </route>` | start on this screen |
| `--bundle` | macOS: run as a full `.app` (widgets, notifications) |
| `--port <port>` | web: listen on this port |
| `--target <triple>` | Windows: the Rust target of `prism build windows` (default: this PC's toolchain; off Windows `x86_64-pc-windows-gnu`) |

`prism new` uses path dependencies when it finds a Prism checkout (`--prism`,
or the one the command was installed from), and the crates.io release of the
same version otherwise.

On Windows, `prism run windows` and `prism dev windows` build and start the
app (`prism dev` stops it before each rebuild: Windows locks a running
program). `prism build windows` makes a zip of one folder: the release
executable (icon, version information and manifest inside, no console
window), the Windows App SDK runtime and the app's assets. It builds on
Windows, and from macOS or Linux it cross-compiles with MinGW-w64, or in
Docker without it ([Windows › Running and
shipping](platforms/windows.md#running-and-shipping)).

The bundling scripts and the platform sources (the Swift bridge and widget
extension, the Android Java host) are embedded in the binary and written under
`<target dir>/prism/platform` when they change, so projects need nothing else.

## Signed updates

`prism ota check [--flavor <name>] [--code-only]` compiles the app
and checks startup without a private key or an `[updates]` section.
It lists detected native methods and reports when the first render
requires an installed build. It also runs automatically before signing.

`prism ota init --url <https-url> --key <new-file>` creates an external
signing key and adds `[updates]` to `Prism.toml`. Ship the enabled native
build once. Edit ordinary Rust files and run
`prism ota build --revision <n> --key <file> [--flavor <name>] [--code-only]`
to create one signed package to serve at that URL. The CLI includes the
project's pictures and runtime fonts by default. Pass `--code-only` to
skip the assets directory. See [signed app updates](guide/ota.md) for
compatibility, testing and recovery.

## `Prism.toml`

Next to the project's `Cargo.toml`:

```toml
[app]
name = "Counter"              # display name
package = "counter"           # cargo package (default: the Cargo.toml's)
bundle_id = "com.example.counter"  # dot-separated words: letters, digits, _ and -
version = "1.0.0"             # default: the Cargo.toml's
icon = "icon.png"             # 1024×1024 PNG
# locales = "locales"         # translations directory
orientations = ["portrait"]   # iPhone and Android (default: every one), see below

[permissions]                 # why the app asks (shown by the system), see below
location = "Shows todos near you."
camera = "Takes a photo for a todo."

[privacy]                     # the App Store privacy manifest, see below
tracking = false              # NSPrivacyTracking
# tracking_domains = ["ads.example.com"]  # needed when tracking = true
# manifest = "PrivacyInfo.xcprivacy"      # merged in (the default when it exists)

[privacy.apis]                # required-reason APIs of the app's own code
user_defaults = ["CA92.1"]

[privacy.collected]           # data the app or its server collects
email_address = ["app_functionality", "linked"]

[store]                       # in-app purchases (see In-app purchases)
enabled = true                # Android: bundles Google Play Billing

[ios]
# bundle_id = "com.example.counter-ios"  # optional per-platform override (default: [app] bundle_id)
team = "ABCDE12345"           # Apple team for real devices
simulator = "iPhone 17"       # default simulator
device = "My iPhone"          # default device (instead of a simulator)
icloud = true                 # iCloud key-value storage (cloud_storage)
associated_domains = ["webcredentials:example.com", "applinks:example.com"]  # passkeys, universal links
deployment_target = "17.0"    # oldest iOS/iPadOS (the default)

[macos]                       # likewise [tvos] (17.0), [watchos] (10.0), [visionos] (26.0)
# bundle_id = "com.example.counter-mac"  # optional per-platform override (also [tvos], [watchos], [visionos])
deployment_target = "13.0"

[android]
# bundle_id = "com.example.counter_app"  # optional Android applicationId (alias: `package`; default: [app] bundle_id)
# version_code = 7                       # instead of [app] build
# track = "internal"                     # `prism publish android` (internal, alpha, beta, production)

[linux]
# bundle_id = "com.example.counter-linux"  # optional per-platform override (default: [app] bundle_id)

[windows]
# bundle_id = "com.example.counter-win"    # optional per-platform override (default: [app] bundle_id)
publisher = "Example Ltd"     # the executable's CompanyName (default: Cargo.toml's first author)

[network]
allow_http = ["preview.localhost"]  # plain-HTTP hosts and their subdomains
allow_http_dev = ["192.168.1.20"]   # the same, in development builds only

[web]
islands = ["islands/chart"]   # WASM island crates (see Islands)
island_budget_kb = 40         # gzip per island: `prism build web` fails above it

[env]                         # public compile-time config (read via env! / option_env!)
API_URL = "http://localhost:8080"

[flavor.prod]                 # overrides base config recursively; arrays replace
push.apns_environment = "production"
network.allow_http_dev = []

[flavor.prod.env]
API_URL = "https://api.example.com"
```

Every platform section (`[ios]`, `[macos]`, `[android]`, `[linux]`, `[windows]`,
`[tvos]`, `[watchos]`, `[visionos]`) accepts an optional `bundle_id` that
overrides `[app] bundle_id` for that platform (falling back to `[app] bundle_id`
when unset or empty). `[ios] bundle_id` applies only to iOS/iPadOS and does not
carry over to `tvos`, `watchos`, or `visionos` (each has its own section).
`[android]` also accepts `package` as an alias for `bundle_id` (set only one of
the two); Android identifiers must be at most 223 bytes, use dot-separated
segments starting with an ASCII letter followed by letters, digits or `_`, and
must not use Java reserved keywords or `true` / `false` / `null` as segments.

### Build flavors

Define named `[flavor.<name>]` tables in `Prism.toml` (lowercase ASCII names matching `[a-z0-9][a-z0-9_-]*`) to keep development, staging, and production configurations side by side:

```toml
[app]
name = "My App Dev"
bundle_id = "com.example.myapp.dev"
default_store_flavor = "prod"

[push]
enabled = true
apns_environment = "development"

[network]
allow_http_dev = ["192.168.1.20"]

[env]
API_URL = "http://localhost:8080"

[flavor.prod]
app.name = "My App"
app.bundle_id = "com.example.myapp"
push.apns_environment = "production"
network.allow_http_dev = []

[flavor.prod.env]
API_URL = "https://api.example.com"
```

Select a flavor with `--flavor <name>` or the `PRISM_FLAVOR` environment variable (`--flavor` always wins). `--flavor` is independent of `--release`, and `prism config [--flavor <name>]` prints the resolved, validated TOML to stdout.

- **Merge semantics:** base config is merged with `[flavor.<name>]` before derived defaults are computed. Tables merge recursively key by key; scalars and arrays replace (so `network.allow_http_dev = []` clears base dev hosts). Nested `[flavor.<name>.flavor]` is rejected. If a flavor changes `[app] bundle_id` while the base manifest sets a per-platform `bundle_id` (or `[android] package`) that the flavor does not override, `prism` warns that the platform still inherits the base ID.
- **Strict validation:** every declared `[flavor.*]` table is validated on every `prism` command (not only the selected flavor), and unknown keys fail fast so typos in `[flavor.prod]` are caught during local dev runs.
- **Compile-time `[env]` and `PRISM_FLAVOR`:** resolved `[env]` entries are passed to Cargo/rustc so Rust code can read them with `env!()` or `option_env!()`. `PRISM_FLAVOR` is exported when a flavor is active and explicitly unset otherwise (`option_env!("PRISM_FLAVOR")` evaluates to `Some("prod")` or `None`). Reserved build-control names (`PRISM_*`, `CARGO_*`, `RUSTFLAGS`, `RUSTC*`, and `PATH`) cannot be set in `[env]`. Manifest `[env]` keys override ambient shell variables (with a warning). `[env]` is compiled into the binary and is for **public build configuration only**: never put signing keys, passwords, or private secrets in `[env]` (keys containing `SECRET`, `PRIVATE_KEY`, `PASSWORD`, `PASSWD`, `TOKEN`, or `API_KEY` trigger a warning).
- **Store safety:** projects with no `[flavor.*]` tables continue working unchanged. When `[flavor.*]` tables are defined, `--store`, `android --aab` (`prism build` / `prism run`), and `prism publish` resolve `--flavor`, then `PRISM_FLAVOR`, then `[app] default_store_flavor`, and fail with an error if none is set. Store/publish builds in flavor-enabled projects also fail if Apple push is enabled (`[push] enabled = true`) with resolved `apns_environment = "development"` or if resolved `[network] allow_http_dev` is non-empty.
- **Artifact isolation:** flavored builds write platform manifests and packages under `target/<platform>/flavors/<name>/` so switching flavors cannot reuse stale manifests or bundles from another flavor.

`[app] orientations` locks the app to some orientations (#310): any of
`"portrait"`, `"portrait_upside_down"`, `"landscape"` (both),
`"landscape_left"` and `"landscape_right"` (the device's top on the right or on
the left: iOS's `UIInterfaceOrientationLandscapeLeft` and `…Right`). On iPhone
they become `UISupportedInterfaceOrientations` (default: portrait and both
landscapes); iPad keeps every orientation, which its multitasking needs. On
Android they become the activity's `android:screenOrientation`, following the
user's rotation lock: `portrait`, `userPortrait` (both portraits),
`userLandscape`, `landscape`, `reverseLandscape`, or `fullUser` for all four;
portrait and landscape mixed otherwise leaves the system's default. Android 16
ignores the lock on large screens (600 dp wide and more), as it does for every
app targeting it.

`[network] allow_http` lists the hosts the app may reach over plain HTTP
(#152), such as a development server shown in a `web_view`: Apple platforms
refuse `http://` by default (App Transport Security) and so does Android
(cleartext traffic, since API 28). Each host and its subdomains get an
exception: `NSAppTransportSecurity` › `NSExceptionDomains` with
`NSExceptionAllowsInsecureHTTPLoads` in the iOS, iPadOS, tvOS, visionOS,
watchOS and macOS `Info.plist`, and a `network_security_config` with
`cleartextTrafficPermitted` on Android. An IP address (which ATS exceptions
cannot name) turns on `NSAllowsLocalNetworking` instead. Give hosts only,
without a scheme, port or path. App Review asks why a shipped app loads plain
HTTP: keep it to development hosts.

`[network] allow_http_dev` takes the same hosts, checked the same way, for
development builds only (#187): `prism run` and `prism dev` without `--release`
add them; `prism build`, `--release` and `prism publish` leave them out, so a
store build carries no exception for a laptop's address. A host in both lists
is allowed everywhere.

### Permissions

`[permissions]` names the protected resources the app asks for, each with the
text the system shows when it asks. `prism` knows these names and refuses
others:

| Name | Apple (Info.plist) | Android | Mac App Store sandbox, Windows |
|---|---|---|---|
| `location` | `NSLocationWhenInUseUsageDescription` | `ACCESS_FINE_LOCATION`, `ACCESS_COARSE_LOCATION` | location; `location` |
| `location_always` | `NSLocationAlwaysAndWhenInUseUsageDescription` | `ACCESS_BACKGROUND_LOCATION` | location; `location` |
| `camera` | `NSCameraUsageDescription` | `CAMERA` | camera; `webcam` |
| `microphone` | `NSMicrophoneUsageDescription` | `RECORD_AUDIO` | audio input; `microphone` |
| `photos` | `NSPhotoLibraryUsageDescription`, `NSPhotoLibraryAddUsageDescription` | — (the photo picker asks none) | photos library |
| `motion` | `NSMotionUsageDescription` | — | — |
| `face_id` | `NSFaceIDUsageDescription` | — | — |
| `contacts` | `NSContactsUsageDescription` | `READ_CONTACTS` | address book |
| `calendars`, `reminders` | `NSCalendarsFullAccessUsageDescription`, `NSRemindersFullAccessUsageDescription` (and the older keys) | `READ_CALENDAR`, `WRITE_CALENDAR` (calendars) | calendars |
| `bluetooth` | `NSBluetoothAlwaysUsageDescription` | `BLUETOOTH_SCAN`, `BLUETOOTH_CONNECT` | bluetooth; `bluetooth` |
| `speech` | `NSSpeechRecognitionUsageDescription` | `RECORD_AUDIO` | audio input |
| `tracking` | `NSUserTrackingUsageDescription` (App Tracking Transparency) | `com.google.android.gms.permission.AD_ID` | — |
| `health` | `NSHealthShareUsageDescription`, `NSHealthUpdateUsageDescription` | — | — |
| `nfc` | `NFCReaderUsageDescription` | `NFC` | —; `proximity` |
| `media_library` | `NSAppleMusicUsageDescription` | `READ_MEDIA_AUDIO` | — |
| `homekit`, `siri`, `local_network` | `NSHomeKitUsageDescription`, `NSSiriUsageDescription`, `NSLocalNetworkUsageDescription` | — | — |

App Store Connect wants a purpose string for every protected API the binary
references, whether the app calls it or not (ITMS-90683). So on Apple
platforms Prism's code for location, the camera, the microphone, the photo
library and Face ID is compiled in only when `[permissions]` declares it:
`prism` turns on prismsdk's feature for each (`location`, `location-always`,
`camera`, `microphone`, `photo-library`, `face-id`) through the key the app
depends on prismsdk under (`--features prism/location,…`). An app built
without `prism` lists them in its `Cargo.toml`
(`prism = { …, features = ["location"] }`). Without one, the API fails with a
message naming the `[permissions]` entry, and `capabilities()` reports the
resource unavailable. The Apple bundlers also look for protected APIs a crate
brings without its text (`CLLocationManager`, `CNContactStore`,
`HKHealthStore`…): App Store builds stop on one, other builds warn.

### Privacy manifest

Every Apple bundle Prism makes carries a `PrivacyInfo.xcprivacy` (#318):
the app and its widget extension, on iOS, iPadOS, tvOS, visionOS, watchOS
and macOS. It declares the [required-reason APIs](https://developer.apple.com/documentation/bundleresources/describing-use-of-required-reason-api)
each binary references, which the bundler finds in the binary itself (the
functions, constants and selectors Apple lists), and Prism gives the reasons
of its own uses:

| Category | Reason | Prism's use |
|---|---|---|
| `FileTimestamp` | `C617.1` | metadata of files in the app's containers (`std::fs`, assets, caches) |
| `SystemBootTime` | `35F9.1` | time between the app's events (animations, frames) |
| `DiskSpace` | `E174.1` | SQLite checks the volume before it writes (`db`) |

The other categories, `UserDefaults` and `ActiveKeyboards`, are the app's own
(a crate it depends on): it gives their reasons under `[privacy.apis]`
(`user_defaults`, `active_keyboards`, also `file_timestamp`, `system_boot_time`
and `disk_space` for reasons of its own), checked against Apple's list. An App
Store build for the iOS family stops when a category the binary references has
no reason, since App Store Connect rejects it (ITMS-91053); other builds warn.

`[privacy]` fills the rest of the app's manifest: `tracking` and
`tracking_domains` (Apple wants at least one domain when the app tracks, and
`tracking` under `[permissions]` for the prompt), and `[privacy.collected]`,
one line per [collected data type](https://developer.apple.com/documentation/bundleresources/describing-data-use-in-privacy-manifests)
(`email_address`, `name`, `precise_location`, `crash_data`,
`product_interaction`…) with its purposes (`third_party_advertising`,
`developer_advertising`, `analytics`, `product_personalization`,
`app_functionality`, `other`) and the flags `linked` (to the user's identity)
and `tracking`. A `PrivacyInfo.xcprivacy` next to `Prism.toml` (or the file
`[privacy] manifest` names) is merged in: its entries join Prism's, which
lets an app declare a reason or key Prism doesn't know yet.

`prism run|dev|build web` builds the [islands](guide/islands.md) for
`wasm32-unknown-unknown` with a size profile, runs wasm-bindgen as a library
(no CLI to install), runs `wasm-opt -Oz` when it is on `PATH`, prints each
island's raw / gzip / brotli size, and passes them to the server
(`PRISM_ISLANDS_DIR`). `prism dev` rebuilds them on save.

`prism` sets the deployment targets (`IPHONEOS_DEPLOYMENT_TARGET`,
`TVOS_DEPLOYMENT_TARGET`, `WATCHOS_DEPLOYMENT_TARGET`, `XROS_DEPLOYMENT_TARGET`,
`MACOSX_DEPLOYMENT_TARGET`) for every `cargo` it runs, from these keys or the
defaults; a variable already set in the environment wins. The app's
`build.rs` calls `prism_build::link_app()` (`prism new` writes it), so builds
without `prism` link the same way ([iOS](platforms/ios.md#deployment-target)).
On Windows it also embeds the app's icon, version information and manifest
and links release builds without a console; `prism` passes it `Prism.toml`'s
name, version, build, bundle id, publisher, description and icon
(`PRISM_APP_NAME`, `PRISM_VERSION`, `PRISM_BUILD`, `PRISM_BUNDLE_ID`,
`PRISM_PUBLISHER`, `PRISM_DESCRIPTION`, `PRISM_ICON`), and a plain `cargo
build` takes the `Cargo.toml`'s ([Windows › What the executable
says](platforms/windows.md#what-the-executable-says)).

The widget extension (iOS, iPadOS, visionOS, macOS) is built, signed and
embedded, with its provisioning profile and App Group, only when the app
registers a widget or (iOS) declares Live Activities with
`cx.enable_live_activities()`. Android generates one widget receiver per
registered widget, so none without widgets.

## What the bundlers ask the app

What goes into a bundle depends on what the app declares when it starts: its
assets directory, widgets, background tasks, Live Activities, widget buttons
and car screen. Before building for iOS, tvOS, watchOS, visionOS or Android,
`prism` builds the app for the computer it runs on and starts it once with
`PRISM_DESCRIBE=all`. `Application::run` then runs the app's `init`, prints
one JSON object and exits, without opening a window or starting a backend:

```json
{"assets": "/…/assets", "widgets": [{"kind": "todos", …}], "background": [{"id": "sync", "kind": "refresh"}],
 "live_activities": true, "widget_actions": true, "car": false}
```

The questions can also be asked one at a time (`PRISM_DESCRIBE=assets`,
`widgets`, `background`, `live_activities`, `widget_actions`, `car`). An
unknown question exits with status 2 instead of starting the app.

So the app must compile and reach `Application::run` on the computer that
bundles it, but it does not need Prism's native backend there. An app that
enables the backend only for its device targets keeps `prism` on every
target and turns `native` on per target:

```toml
[dependencies]
prism = { package = "prismsdk", version = "0.7", default-features = false }

[target.'cfg(target_os = "ios")'.dependencies]
prism = { package = "prismsdk", version = "0.7", features = ["native"] }
```

Its Mac build then compiles without AppKit and answers the bundler from the
core; started without `PRISM_DESCRIBE`, it stops with « no backend for this
target ». Dependencies the app takes only on the device go under the same
`[target.…]` table, and the code that uses them under the same `cfg`.

## Environment

| Variable | |
|---|---|
| `PRISM_FLAVOR` | build flavor fallback when `--flavor` is not passed; also exported to Cargo/rustc when a flavor is active |
| `PRISM_PORT`, `PRISM_HOST` | web server address |
| `PRISM_PUBLIC_ORIGIN` | the web app's public origin behind a proxy (`https://app.example.com`) |
| `PRISM_SIM` | simulator (name or UDID); simulators are slimmed with `simslim` when installed |
| `PRISM_PROFILE` | provisioning profile for real Apple devices (found automatically otherwise) |
| `PRISM_PATH` | start screen (`/todos/1`) |
| `PRISM_LOCALE`, `PRISM_TEXT_SCALE` | language and text size, for testing |
| `PRISM_RELEASE=1` | release build |
| `PRISM_WINDOWS_SUBSYSTEM` | Windows: `windows` (no console) or `console`, whatever the profile (default: `windows` for release builds) |
| `PRISM_ANDROID_AUTOMOTIVE=1` | build for a car running Android |
| `PRISM_ANDROID_KEYSTORE`, `PRISM_ANDROID_KEYSTORE_PASS`, `PRISM_ANDROID_KEY_ALIAS` | Android release signing |

Web servers also read `PRISM_BASE_PATH`, `PRISM_ASSET_URL`,
`PRISM_DATA_DIR` ([Web](platforms/web.md)), `PRISM_ISLANDS_DIR` and
`PRISM_STRICT_CSP=1` ([Islands](guide/islands.md)). The development hooks
(`PRISM_CLICK`, `PRISM_SNAPSHOT`…) are in [Development](development.md).
