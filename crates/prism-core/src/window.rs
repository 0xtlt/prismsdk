//! The window (or browser viewport) size, for responsive layouts.
//!
//! ```ignore
//! // Structure: a sidebar on large screens, a single column on phones.
//! if cx.breakpoint() >= Breakpoint::Expanded { two_columns() } else { one_column() }
//! // Styles: tailwind-like rules, from a width up.
//! div().flex_col().gap(12.).md(|s| s.flex_row().gap(24.))
//! ```
//!
//! Everything re-renders when the window crosses a breakpoint (rotation,
//! resize, split view) or a width an `.at_width(…)` rule uses;
//! `on_resize` gets every size change, and every change of the screen's
//! density ([`App::scale_factor`]). The breakpoints themselves move with
//! [`App::set_breakpoints`] (`Application::breakpoints([480., 900., 1280.])`).

use std::rc::Rc;

use crate::app::App;
use crate::style::Breakpoint;

type ResizeHandler = Rc<dyn Fn((f32, f32), &mut App)>;

pub(crate) struct Window {
    pub size: (f32, f32),
    pub platform: crate::platform::Platform,
    pub handlers: Vec<ResizeHandler>,
    /// Smallest widths of `Medium`, `Expanded` and `Large`.
    pub breakpoints: [f32; 3],
    /// Window widths `.at_width(…)` rules switch at (re-render when crossed).
    pub thresholds: Vec<f32>,
    // --- Safe area (#28) ---
    /// The whole window, system bars included (`size` is what they leave).
    pub full: (f32, f32),
    /// What the system's bars, cutouts and side bars cover of the window.
    pub safe_area: crate::style::Edges,
    // --- Custom window chrome (#67) ---
    /// The window fills the screen (macOS full screen).
    pub fullscreen: bool,
    /// The system's window buttons drawn over the content, if any.
    pub controls: Option<WindowControls>,
    // --- Pixel density (#343) ---
    /// Pixels per point of the screen the window is on.
    pub scale_factor: f32,
}

impl Default for Window {
    fn default() -> Self {
        // A phone until the platform says otherwise.
        Window {
            size: (390., 844.),
            platform: crate::platform::Platform::compiled(),
            handlers: Vec::new(),
            breakpoints: Breakpoint::DEFAULT_WIDTHS,
            thresholds: Vec::new(),
            full: (390., 844.),
            safe_area: crate::style::Edges::default(),
            fullscreen: false,
            controls: None,
            scale_factor: 1.,
        }
    }
}

// --- Custom window chrome (#67) ---

/// How the desktop window is framed (`Application::window_chrome`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum WindowChrome {
    /// The system's title bar above the content (the default).
    #[default]
    Standard,
    /// No title bar: the content fills the window from its top edge and the
    /// app draws its own (tabs, a sidebar reaching the top). The system's
    /// window buttons (the macOS traffic lights, Windows' caption buttons)
    /// stay, drawn over the content; mark the app's title bar with
    /// [`window_drag`](crate::Styled::window_drag) so it moves the window.
    ///
    /// macOS and Windows (whose caption buttons stay at the top right);
    /// other platforms keep their standard frame.
    Custom {
        /// Where the window buttons' top-left corner goes, in points from
        /// the window's top-left corner. `None`: where the system puts them.
        /// macOS only: Windows puts its caption buttons at the top right.
        traffic_lights: Option<crate::events::Point>,
    },
}

impl WindowChrome {
    /// The content reaches the window's top edge.
    pub fn is_custom(self) -> bool {
        matches!(self, WindowChrome::Custom { .. })
    }
}

/// Where the system's window buttons (the macOS traffic lights, Windows'
/// caption buttons) sit over the content of a window with a
/// [`WindowChrome::Custom`] chrome, in points from the window's top-left
/// corner: leave room for them in the app's title bar
/// ([`insets`](Self::insets)).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct WindowControls {
    /// Distance of their left edge from the window's left edge.
    pub x: f32,
    /// Distance of their top edge from the window's top edge.
    pub y: f32,
    /// Width of the three buttons (and the gaps between them).
    pub width: f32,
    /// Height of a button.
    pub height: f32,
}

impl WindowControls {
    /// Distance of their right edge from the window's left edge: where the
    /// app's own title bar content can start.
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    /// Distance of their bottom edge from the window's top edge.
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// The room they take at the left and right ends of a title bar as
    /// wide as the window (`window_width`, as
    /// [`App::window_size`](crate::App::window_size)): macOS's traffic
    /// lights at the left (`(right(), 0)`), Windows' caption buttons at the
    /// right (`(0, window_width - x)`).
    ///
    /// ```
    /// # use prism_core::WindowControls;
    /// let lights = WindowControls { x: 16., y: 13., width: 52., height: 14. };
    /// assert_eq!(lights.insets(800.), (68., 0.));
    /// let buttons = WindowControls { x: 662., y: 0., width: 138., height: 32. };
    /// assert_eq!(buttons.insets(800.), (0., 138.));
    /// ```
    pub fn insets(&self, window_width: f32) -> (f32, f32) {
        if self.x + self.width / 2. <= window_width / 2. {
            (self.right(), 0.)
        } else {
            (0., (window_width - self.x).max(0.))
        }
    }
}

// --- Window size limits (#352) ---

/// How small and how large the user can make the desktop window
/// (`Application::min_size`, `Application::max_size`), in points of the
/// area [`AppConfig::width`](crate::AppConfig::width) and
/// [`height`](crate::AppConfig::height) size: the window's content, as
/// [`AppConfig::window_limits`](crate::AppConfig::window_limits) resolves
/// them.
///
/// Each axis is limited on its own: a minimum of `0` and a maximum of
/// `f32::INFINITY` leave it free. The minimum wins over a smaller maximum
/// (as CSS's `min-width` over `max-width`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowLimits {
    /// The smallest width and height, `0` on an axis without a minimum.
    pub min: (f32, f32),
    /// The largest width and height, `f32::INFINITY` on an axis without a
    /// maximum. Never under [`min`](Self::min).
    pub max: (f32, f32),
}

impl WindowLimits {
    /// No limit on either axis.
    pub const NONE: WindowLimits = WindowLimits {
        min: (0., 0.),
        max: (f32::INFINITY, f32::INFINITY),
    };

    /// The limits of `min` and `max` (width, height) as the app gave them:
    /// a dimension that is not a positive, finite number of points (`0`,
    /// negative, NaN, infinite) leaves its axis free, and a maximum under
    /// the minimum is raised to it.
    ///
    /// ```
    /// # use prism_core::WindowLimits;
    /// let limits = WindowLimits::new(Some((480., 0.)), Some((400., 900.)));
    /// assert_eq!(limits.min, (480., 0.));
    /// assert_eq!(limits.max, (480., 900.));
    /// assert_eq!(limits.clamp((1280., 1000.)), (480., 900.));
    /// ```
    pub fn new(min: Option<(f32, f32)>, max: Option<(f32, f32)>) -> Self {
        let given = |v: f32| (v.is_finite() && v > 0.).then_some(v);
        let (min_w, min_h) = min.unwrap_or_default();
        let min = (given(min_w).unwrap_or(0.), given(min_h).unwrap_or(0.));
        let (max_w, max_h) = max.unwrap_or((f32::INFINITY, f32::INFINITY));
        let max = (
            given(max_w).map_or(f32::INFINITY, |v| v.max(min.0)),
            given(max_h).map_or(f32::INFINITY, |v| v.max(min.1)),
        );
        WindowLimits { min, max }
    }

    /// The window has a minimum on some axis.
    pub fn has_min(&self) -> bool {
        self.min.0 > 0. || self.min.1 > 0.
    }

    /// The window has a maximum on some axis.
    pub fn has_max(&self) -> bool {
        self.max.0.is_finite() || self.max.1.is_finite()
    }

    /// `size` (width, height) kept within the limits: the window's size at
    /// startup.
    pub fn clamp(&self, size: (f32, f32)) -> (f32, f32) {
        (
            size.0.max(self.min.0).min(self.max.0),
            size.1.max(self.min.1).min(self.max.1),
        )
    }
}

impl Default for WindowLimits {
    fn default() -> Self {
        Self::NONE
    }
}

impl App {
    /// Width and height of the area the root screen lays out in: the window
    /// minus what the system's bars, cutouts and side bars cover (see
    /// [`safe_area`](Self::safe_area)), in CSS pixels on the web and points
    /// natively. Breakpoints, `.md()`… and `.at_width(…)` resolve against
    /// this width.
    pub fn viewport(&self) -> (f32, f32) {
        self.window.size
    }

    /// The whole window, system bars included: [`viewport`](Self::viewport)
    /// plus [`safe_area`](Self::safe_area).
    pub fn window_size(&self) -> (f32, f32) {
        self.window.full
    }

    /// What the system covers on each edge of the window: status bar, home
    /// indicator, notch and cutouts, a foldable's or iPad's side bars, the
    /// tab bar beside the content, the browser's `env(safe-area-inset-*)`.
    /// Updated on rotation, fold, split view and resize (`on_resize` runs).
    pub fn safe_area(&self) -> crate::style::Edges {
        self.window.safe_area
    }

    /// The window's size class.
    pub fn breakpoint(&self) -> Breakpoint {
        Breakpoint::for_width_in(self.window.size.0, self.window.breakpoints)
    }

    /// Pixels per point of the screen the window is on (per CSS pixel on
    /// the web): 2 on a Retina Mac, 3 on most iPhones, 1 on a standard
    /// desktop screen; often fractional on Windows, Linux, Android and in a
    /// zoomed browser. 1 until the platform reports.
    ///
    /// Content an app rasterizes itself (a chart, a canvas, a document
    /// drawn with tiny-skia) is sharp at `size × scale_factor` pixels and
    /// shown at `size` points, without the work of a 2× bitmap on a 1×
    /// screen. It changes when the window moves to another screen, or the
    /// browser zooms: the app re-renders and `on_resize` handlers run.
    ///
    /// ```ignore
    /// let (w, h) = cx.viewport();
    /// let s = cx.scale_factor();
    /// let png = draw_canvas((w * s).round() as u32, (h * s).round() as u32);
    /// picture_data(png, "image/png").w(w).h(h)
    /// ```
    ///
    /// Web: `devicePixelRatio`. macOS: the window's `backingScaleFactor`.
    /// iOS, iPadOS, tvOS, visionOS: the trait collection's `displayScale`.
    /// watchOS: the screen's scale. Android: `DisplayMetrics.density`.
    /// Windows: the window's DPI ÷ 96, what XAML rasterizes at. Linux: the
    /// window's GTK scale (fractional when GTK provides it, 4.12 and later).
    pub fn scale_factor(&self) -> f32 {
        self.window.scale_factor
    }

    /// Runs `f` on every size change (crossing a breakpoint already
    /// re-renders everything), and when the screen's density changes
    /// ([`scale_factor`](Self::scale_factor): the window moved to another
    /// screen, the browser zoomed), with the same size.
    pub fn on_resize(&mut self, f: impl Fn((f32, f32), &mut App) + 'static) {
        self.window.handlers.push(Rc::new(f));
    }

    /// Whether the window fills the screen (macOS full screen; `false`
    /// elsewhere). The system's window buttons are hidden then:
    /// [`window_controls`](Self::window_controls) is `None`, so an app's
    /// title bar can drop the room it kept for them. Changes re-render.
    pub fn is_fullscreen(&self) -> bool {
        self.window.fullscreen
    }

    /// Where the system's window buttons sit over the content: `Some` only
    /// for a [`WindowChrome::Custom`] window out of full screen (macOS,
    /// Windows), while the app's own views are under them. A tab bar or
    /// navigation header along the top edge (or Windows' menu bar) keeps
    /// room for them itself: `None` then, so the app's title bar shows only
    /// where nothing else is one. Changes (navigations, bars shown or
    /// hidden, resizes) re-render.
    ///
    /// ```ignore
    /// let (left, right) = cx
    ///     .window_controls()
    ///     .map_or((0., 0.), |c| c.insets(cx.window_size().0));
    /// div().h(40.).pl(left + 12.).pr(right + 12.).window_drag().child(tabs)
    /// ```
    pub fn window_controls(&self) -> Option<WindowControls> {
        self.window.controls
    }

    /// The backend reports full screen and the window buttons' frame.
    pub(crate) fn set_window_chrome_state(
        &mut self,
        fullscreen: bool,
        controls: Option<WindowControls>,
    ) {
        if (self.window.fullscreen, self.window.controls) == (fullscreen, controls) {
            return;
        }
        self.window.fullscreen = fullscreen;
        self.window.controls = controls;
        self.refresh();
    }

    /// Sets the screen's pixels per point ([`scale_factor`](Self::scale_factor)):
    /// re-renders and runs the resize handlers when it changes, and ignores
    /// a value that is not finite and positive. Backends call it (the web
    /// backend before the app's init, so the first render has it; native
    /// backends through `Runtime::set_window_metrics`, with the size).
    pub fn set_scale_factor(&mut self, scale: f32) {
        if !scale.is_finite() || scale <= 0. || scale == self.window.scale_factor {
            return;
        }
        self.set_window_metrics(self.window.full, self.window.safe_area, scale);
    }

    pub(crate) fn set_viewport(&mut self, size: (f32, f32)) {
        self.set_window(size, crate::style::Edges::default());
    }

    /// The window is `full` large and the system covers `safe_area` of it.
    pub(crate) fn set_window(&mut self, full: (f32, f32), safe_area: crate::style::Edges) {
        self.set_window_metrics(full, safe_area, self.window.scale_factor);
    }

    /// The window's size, what the system covers of it and its screen's
    /// density, at once (a density change often resizes the window in
    /// points too): re-renders when the density, the insets or a
    /// breakpoint change, and runs the resize handlers once when anything
    /// changed, with the new size and density. A density that is not
    /// finite and positive is kept as it was.
    pub(crate) fn set_window_metrics(
        &mut self,
        full: (f32, f32),
        safe_area: crate::style::Edges,
        scale: f32,
    ) {
        let scale = if scale.is_finite() && scale > 0. {
            scale
        } else {
            self.window.scale_factor
        };
        let size = (
            (full.0 - safe_area.left - safe_area.right).max(0.),
            (full.1 - safe_area.top - safe_area.bottom).max(0.),
        );
        let rescaled = scale != self.window.scale_factor;
        if !rescaled
            && (self.window.full, self.window.safe_area, self.window.size)
                == (full, safe_area, size)
        {
            return;
        }
        let before = (self.breakpoint(), self.window.band(self.window.size.0));
        // Renders that read `safe_area()` see the new insets.
        let moved_insets = self.window.safe_area != safe_area;
        self.window.full = full;
        self.window.safe_area = safe_area;
        self.window.size = size;
        self.window.scale_factor = scale;
        if rescaled || moved_insets || (self.breakpoint(), self.window.band(size.0)) != before {
            self.refresh();
        }
        for handler in self.window.handlers.clone() {
            handler(size, self);
        }
    }
}

impl Window {
    /// How many `.at_width(…)` thresholds a window `width` wide has passed.
    pub(crate) fn band(&self, width: f32) -> usize {
        self.thresholds.iter().filter(|t| width >= **t).count()
    }

    /// Remembers the window widths `style`'s `.at_width(…)` rules switch at.
    pub(crate) fn watch_widths(&mut self, style: &crate::style::Style) {
        for w in style.window_width_thresholds() {
            if !self.thresholds.contains(&w) {
                self.thresholds.push(w);
            }
        }
    }
}

impl App {
    /// Moves the size classes: the smallest widths of `Medium`, `Expanded`
    /// and `Large` (600, 1024 and 1440 by default), in points. `.md()`,
    /// `.lg()`, `.xl()` and [`breakpoint`](Self::breakpoint) follow them,
    /// and the app re-renders when the window crosses one. Usually set with
    /// `Application::breakpoints`.
    pub fn set_breakpoints(&mut self, widths: [f32; 3]) {
        if self.window.breakpoints == widths {
            return;
        }
        self.window.breakpoints = widths;
        self.refresh();
    }

    /// The smallest widths of `Medium`, `Expanded` and `Large`, in points.
    pub fn breakpoints(&self) -> [f32; 3] {
        self.window.breakpoints
    }
}
