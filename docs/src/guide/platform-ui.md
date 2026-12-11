# Platform-specific UI

```rust
text("Swipe left to delete").only(Platform::MOBILE)       // iOS, Android
text("Right-click for more").except(Platform::MOBILE)     // macOS, Windows, Linux, web
apple_pay_button().only(Platform::APPLE)
div().p(16.).on(Platform::Web, |s| s.p(24.)).md(|s| s.flex_row())   // combine with breakpoints

match cx.platform() {
    Platform::Ios | Platform::Android => mobile_onboarding(),
    Platform::Web => landing_page(),
    _ => desktop_welcome(),
}
```

Platforms: `Ios`, `Android`, `Macos`, `Windows`, `Linux`, `Web`; sets with `|` or `Platform::MOBILE`, `DESKTOP`, `APPLE`, `NATIVE` (all but web). Excluded elements are left out of the tree (no hidden view). `cx.platform()` is the runtime platform (`Web` for the web backend, even on a phone browser: use breakpoints for screen size); `prism::PLATFORM` is the same at compile time. For code that only compiles on one platform, use `cfg`: `#[cfg(target_os = "ios")]`, `#[cfg(feature = "web")]` (your app's feature), or per-platform files with `#[cfg_attr(target_os = "ios", path = "share_ios.rs")]`.

## Desktop window chrome

`Application::window_chrome(WindowChrome::Custom { traffic_lights })` removes
the title bar on macOS and Windows so the app draws its own; `.window_drag()`
marks the regions that move the window. The empty part of the window's top
row moves it as well: a tab bar or navigation header along the top edge, and
on Windows the menu bar's row, which holds the caption buttons. `cx.window_controls()` /
`cx.is_fullscreen()` say how much room the window's buttons need
(`insets(width)`: the traffic lights at the left, Windows' caption buttons at
the right). `window_controls()` is `Some` only while the app's own views are
under the buttons: with a tab bar, a navigation header or (on Windows) a menu
bar up there, that bar is the title bar and the app draws none. Other
platforms ignore them. See
[macOS › Custom window chrome](../platforms/macos.md#custom-window-chrome) and
[Windows › Custom window chrome](../platforms/windows.md#custom-window-chrome).

## Desktop window size

```rust
Application::new()
    .size(1280., 820.)        // the window's content at startup, in points
    .min_size(480., 320.)     // the user cannot make it smaller…
    .max_size(1920., 1200.)   // …or larger
    .run(|cx| cx.new_entity(|_| Notes::default()));
```

`min_size` keeps a layout that cannot hold under some size from being
clipped: the window stops shrinking there. Both are in points of the
window's content, as `size`, which they keep the first window within. A
dimension that is not a positive, finite number (`0`, NaN, `f32::INFINITY`)
leaves its axis free: `.min_size(480., 0.)` limits the width only. The
minimum wins over a smaller maximum.

| | `min_size` | `max_size` |
|---|---|---|
| macOS | `contentMinSize` | `contentMaxSize` (zoom included) |
| Windows | `ptMinTrackSize` (`WM_GETMINMAXINFO`) at the window's DPI, frame included; 320 × 240 without one | `ptMaxTrackSize` and the maximized size |
| Linux | the GTK window's size request | the size at startup only (GTK 4 has no maximum window size) |

iOS, Android, watchOS and the web ignore them: the system or the browser
sizes the app.
