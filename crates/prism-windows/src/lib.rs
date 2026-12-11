//! # prism-windows
//!
//! WinUI 3 backend. One Win32 window per app window, whose client area is
//! a XAML island (`DesktopWindowXamlSource`) of the Windows App SDK,
//! self-contained: the SDK's runtime goes next to the app (see
//! `build.rs`), nothing is installed. Every Prism node becomes XAML
//! elements: real WinUI controls (`Button`, `TextBox`, `ToggleSwitch`,
//! `Slider`, `ComboBox`, `CalendarDatePicker`, `SelectorBar`…) and text
//! (`TextBlock`), laid out with prism-native's flexbox like the other
//! native backends and placed in `Canvas`es; boxes, gradients, borders,
//! shadows and transforms map to XAML brushes, `Border`s and Composition,
//! animations to Composition keyframe animations; dialogs and sheets have
//! `ContentDialog`'s look, popovers are `Flyout`s, alerts `ContentDialog`s.
//! WinUI's own UI Automation peers expose the tree to screen readers;
//! custom peers give the views Prism draws itself their role and states.
//!
//! WinUI renders through DWM, so only in a desktop session: over SSH
//! (session 0) the tree is built and laid out but nothing shows.
//!
//! Modules:
//!
//! | | |
//! |---|---|
//! | `imp` | `run`, the window, the message loop, dispatch / commit |
//! | `host` | starting WinUI in a Win32 process; the XAML island |
//! | `outer` | the `Application`, aggregated so the control styles load |
//! | `winui` | the generated WinUI projection, conversions |
//! | `widgets` | `prism_native::Widgets` over XAML |
//! | `view` | one node's XAML elements: box, children, content, bars |
//! | `style` | backgrounds, gradients, borders, radii, shadows, transforms |
//! | `decor` | inset shadows, conic gradients, sides of several colors, rounded clips |
//! | `defer` | off-screen content joins XAML's layout after the first frame |
//! | `stacking` | paint order (`z_index`, sticky views) apart from the reading and Tab order |
//! | `clip` | clips whose corners differ (a Direct2D path for Composition) |
//! | `fieldicon` | a one-line field's leading icon |
//! | `motion` | transitions, enter and exit poses, loops, moving frames |
//! | `overlay` | sheets and dialogs (`ContentDialog`'s look), popovers (`Flyout`) |
//! | `alert` | `cx.show_alert` as a `ContentDialog` |
//! | `a11y`, `peers` | roles, states, live regions and dialogs for UI Automation; custom automation peers |
//! | `tips` | tooltips, a truncated text's full content while it is trimmed |
//! | `text` | `TextBlock`s from `StyledText`; measuring |
//! | `underline`, `underlay` | underlines XAML cannot draw (colors, lines), drawn over the text |
//! | `controls` | Prism's controls as WinUI controls, their events and sizes |
//! | `bars` | a stack's header, a tab bar |
//! | `events` | clicks, hover and press, focus, scrolling, menus |
//! | `refresh` | pull to refresh (`RefreshContainer`), F5 and Ctrl+R |
//! | `pointer` | pointer, drags, swipes, wheel |
//! | `edit` | a rich input's editing hooks: copy, cut, paste, clicks, the selection's rectangle |
//! | `chips` | a rich input's chips as pictures in its text (Direct2D) |
//! | `across` | a mouse drag across a selection group's fields |
//! | `carets` | other people's carets, a selection group's highlights, over text fields |
//! | `boxed` | delegates boxed for `AddHandler` (a control's handled events) |
//! | `drops` | files dragged from Explorer onto `on_drop_files` targets |
//! | `stream` | a remote video read by HTTP ranges with the app's headers |
//! | `web`, `media`, `rich` | web views (WebView2), videos, rich inputs |
//! | `links` | what a web view may open outside the app: popups, links (S41) |
//! | `scene3d`, `dxgl` | 3D scenes: prism-native's OpenGL renderer, in WGL, to a swap chain |
//! | `keyboard` | key presses for Prism's key listeners |
//! | `keyview` | views listening to keys take the keyboard focus |
//! | `titlebar` | custom window chrome: no title bar, drag regions, caption buttons |
//! | `smoke`, `inject`, `touch` | `PRISM_CLICK` (real mouse input too), `PRISM_SNAPSHOT`… |
//! | `perf`, `profile` | `PRISM_TRACE`: where startup and update time goes; `PRISM_PROFILE`: the UI thread's stacks |
//! | `capture`, `wic` | `PrintWindow` and WIC: snapshots, pictures |
//! | `images` | decoding pictures |
//! | `package` | what a shipped app brings: its icon, its assets |
//! | `services` | `PlatformServices`, routing to the modules below |
//! | `pickers` | file, folder and photo pickers, the save dialog |
//! | `notify`, `toast` | app notifications (Windows App SDK) |
//! | `taskbar` | the badge on the taskbar button |
//! | `security` | Credential Manager, Windows Hello, loopback sign-in |
//! | `webauthn`, `passkey` | passkeys: `webauthn.dll`; the WebAuthn JSON, client data, errors |
//! | `location` | `Geolocator`: positions, watches, the location setting |
//! | `camera` | taking a photo with the Camera app's capture UI |
//! | `share` | the Share dialog (`DataTransferManager` for a window) |
//! | `haptics` | a vibration device's waveforms |
//! | `sensors` | motion: accelerometer, gyrometer, inclinometer |
//! | `probe`, `device` | which device APIs the PC has, asked in the background from startup; their pure parts |
//! | `seal` | biometric secrets: sealed with a key only Windows Hello gives back |
//! | `tray`, `icons` | notification area icons and their menus |
//! | `menubar`, `accel` | the window's menu bar, keyboard accelerators |
//! | `clipboard` | the clipboard in all its types |
//! | `fonts`, `faces` | bundled and run-time fonts, a family's files |
//! | `shell` | the services' hidden window: modal UI, timers, threads |
//! | `system` | theme, accent, locale, DPI |
//! | `scene`, `keys`, `fluent`, `paint`, `toast`, `accel`, `access`, `pinch`, `seal`, `passkey`, `device`, `clicks`, `lifecycle`, `cursors`, `chrome`, `dates`, `inputs`, `monitor`, `faces`, `underline`, `links`, `limits` | pure helpers, tested on every host |

// Roles and states for UI Automation: no Win32, tested everywhere.
mod access;
// High contrast's forced colors: no Win32, tested everywhere.
mod contrast;
// Menu shortcuts as accelerators: no Win32, tested everywhere.
#[cfg(target_os = "windows")]
mod a11y;
mod accel;
#[cfg(target_os = "windows")]
mod across;
#[cfg(target_os = "windows")]
mod alert;
#[cfg(target_os = "windows")]
mod bars;
#[cfg(target_os = "windows")]
mod boxed;
#[cfg(target_os = "windows")]
mod camera;
#[cfg(target_os = "windows")]
mod capture;
#[cfg(target_os = "windows")]
mod carets;
#[cfg(target_os = "windows")]
mod chips;
// Clicks counted in quick series: no Win32, tested everywhere.
mod clicks;
#[cfg(target_os = "windows")]
mod clip;
#[cfg(target_os = "windows")]
mod clipboard;
#[cfg(target_os = "windows")]
mod controls;
#[cfg(target_os = "windows")]
mod datebox;
// A date picker's arithmetic: no Win32, tested everywhere.
mod dates;
#[cfg(target_os = "windows")]
mod decor;
#[cfg(target_os = "windows")]
mod defer;
// Positions, privacy settings, haptic patterns, motion samples: no WinRT,
// tested everywhere.
mod device;
#[cfg(target_os = "windows")]
mod drops;
#[cfg(target_os = "windows")]
mod dxgl;
#[cfg(target_os = "windows")]
mod edit;
// A drawing's blurs, shadows, masks and placements: no Win32, tested everywhere.
mod effects;
#[cfg(target_os = "windows")]
mod events;
// Which file of a font family draws a weight: no Win32, tested everywhere.
mod faces;
#[cfg(target_os = "windows")]
mod fieldicon;
// Theme colors and control metrics: no Win32, tested everywhere.
mod fluent;
#[cfg(target_os = "windows")]
mod fonts;
#[cfg(target_os = "windows")]
mod haptics;
#[cfg(target_os = "windows")]
mod host;
#[cfg(target_os = "windows")]
mod icons;
#[cfg(target_os = "windows")]
mod images;
#[cfg(target_os = "windows")]
mod imp;
#[cfg(target_os = "windows")]
mod inject;
// Text inputs' scopes and suggestions: no Win32, tested everywhere.
mod inputs;
#[cfg(target_os = "windows")]
mod keyboard;
#[cfg(target_os = "windows")]
mod keyview;
#[cfg(target_os = "windows")]
mod titlebar;
// Key names and icon glyphs: no Win32, tested everywhere.
mod keys;
// The lifecycle phase from the window: no Win32, tested everywhere.
mod lifecycle;
// The window's smallest and largest sizes: no Win32, tested everywhere.
mod limits;
// The pointer's shape over views: no Win32, tested everywhere.
mod cursors;
// Custom window chrome's drag regions: no Win32, tested everywhere.
mod chrome;
// What a web view opens outside the app: no Win32, tested everywhere.
mod links;
#[cfg(target_os = "windows")]
mod location;
#[cfg(target_os = "windows")]
mod media;
#[cfg(target_os = "windows")]
mod menubar;
// The screen's size, density and refresh rate: no Win32, tested everywhere.
#[cfg(target_os = "windows")]
mod frames;
mod monitor;
#[cfg(target_os = "windows")]
mod motion;
#[cfg(target_os = "windows")]
mod notify;
#[cfg(target_os = "windows")]
mod outer;
#[cfg(target_os = "windows")]
mod overlay;
#[cfg(target_os = "windows")]
mod package;
// Remote push (WNS) for MSIX packages.
#[cfg(target_os = "windows")]
mod peers;
#[cfg(target_os = "windows")]
mod push;
// Conic gradient pixels, per-side border outlines: no Win32, tested everywhere.
mod paint;
// Passkeys' WebAuthn JSON, client data and errors: no Win32, tested everywhere.
mod passkey;
#[cfg(target_os = "windows")]
mod perf;
#[cfg(target_os = "windows")]
mod pickers;
// Two-finger pinches: no Win32, tested everywhere.
mod pinch;
#[cfg(target_os = "windows")]
mod pointer;
#[cfg(target_os = "windows")]
mod probe;
#[cfg(target_os = "windows")]
mod profile;
#[cfg(target_os = "windows")]
mod refresh;
#[cfg(target_os = "windows")]
mod rich;
// The tree's model: no Win32, tested everywhere.
mod scene;
#[cfg(target_os = "windows")]
mod scene3d;
// Secrets only Windows Hello opens: no Win32, tested everywhere.
mod seal;
#[cfg(target_os = "windows")]
mod security;
#[cfg(target_os = "windows")]
mod sensors;
#[cfg(target_os = "windows")]
mod services;
#[cfg(target_os = "windows")]
mod share;
#[cfg(target_os = "windows")]
mod shell;
#[cfg(target_os = "windows")]
mod smoke;
#[cfg(target_os = "windows")]
mod stacking;
#[cfg(target_os = "windows")]
mod stream;
#[cfg(target_os = "windows")]
mod style;
#[cfg(target_os = "windows")]
mod suggest;
#[cfg(target_os = "windows")]
mod system;
// A table's grid for UI Automation: no Win32, tested everywhere.
mod table;
#[cfg(target_os = "windows")]
mod taskbar;
#[cfg(all(test, target_os = "windows"))]
mod temp_dir;
#[cfg(target_os = "windows")]
mod text;
// Notifications as toast XML: no Win32, tested everywhere.
#[cfg(target_os = "windows")]
mod tips;
mod toast;
#[cfg(target_os = "windows")]
mod touch;
#[cfg(target_os = "windows")]
mod tray;
// Underlines Prism draws (colors, lines): no Win32, tested everywhere.
#[cfg(target_os = "windows")]
mod underlay;
mod underline;
// Drawings that are more than flat paths, as pictures (Direct2D).
#[cfg(target_os = "windows")]
mod vector;
#[cfg(target_os = "windows")]
mod view;
#[cfg(target_os = "windows")]
mod web;
#[cfg(target_os = "windows")]
mod webauthn;
#[cfg(target_os = "windows")]
mod wic;
#[cfg(target_os = "windows")]
mod widgets;
#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
mod winui;

#[cfg(target_os = "windows")]
pub use imp::run;
