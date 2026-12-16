//! The Windows 11 (Fluent) colors Prism's own views and bars use beside
//! the WinUI controls: WinUI 3's theme colors (`*FillColor*`,
//! `*StrokeColor*` resources) for light and dark, the system accent, and
//! the controls' metrics (for measuring them). No Win32 types.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use prism_core::Color;

use crate::contrast::{Forced, Scheme, SystemColors};

const fn rgba(hex: u32, a: f32) -> Color {
    Color {
        r: ((hex >> 16) & 0xff) as f32 / 255.,
        g: ((hex >> 8) & 0xff) as f32 / 255.,
        b: (hex & 0xff) as f32 / 255.,
        a,
        dark: None,
    }
}

const fn rgb(hex: u32) -> Color {
    rgba(hex, 1.)
}

/// The system accent color's shades (`AccentPalette` in the registry):
/// WinUI fills with `dark1` in light mode and `light2` in dark mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accent {
    pub light2: Color,
    pub light1: Color,
    pub base: Color,
    pub dark1: Color,
    pub dark2: Color,
}

impl Default for Accent {
    /// Windows 11's default blue.
    fn default() -> Accent {
        Accent {
            light2: rgb(0x60CDFF),
            light1: rgb(0x0093F9),
            base: rgb(0x0078D4),
            dark1: rgb(0x005FB8),
            dark2: rgb(0x004C87),
        }
    }
}

impl Accent {
    /// From the 32 bytes of `HKCU\…\Explorer\Accent\AccentPalette`: eight
    /// RGBA colors, lightest first (light3, light2, light1, base, dark1,
    /// dark2, dark3, unused).
    pub fn from_palette(bytes: &[u8]) -> Option<Accent> {
        if bytes.len() < 28 {
            return None;
        }
        let c = |i: usize| {
            let p = &bytes[i * 4..i * 4 + 3];
            rgb(((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32)
        };
        Some(Accent {
            light2: c(1),
            light1: c(2),
            base: c(3),
            dark1: c(4),
            dark2: c(5),
        })
    }
}

/// WinUI 3's theme colors, resolved for light or dark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// `SolidBackgroundFillColorBase`: the window (Mica's fallback).
    pub window: Color,
    /// `LayerFillColorDefault` over the window: headers, tab bars.
    pub layer: Color,
    /// `CardBackgroundFillColorDefault`.
    pub card: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    pub text_disabled: Color,
    /// `ControlFillColorDefault`, `…Secondary` (hover), `…Tertiary` (pressed).
    pub control: Color,
    pub control_hover: Color,
    pub control_pressed: Color,
    pub control_disabled: Color,
    /// `ControlFillColorInputActive`: a focused text box.
    pub input_active: Color,
    /// `ControlStrokeColorDefault` and `…Secondary` (a control's bottom edge).
    pub stroke: Color,
    pub stroke_secondary: Color,
    /// `ControlStrongStrokeColorDefault`: check boxes, a text box's
    /// underline, the off toggle's outline.
    pub strong_stroke: Color,
    /// `ControlStrongFillColorDefault`: the off toggle's knob, slider rails.
    pub strong_fill: Color,
    /// `ControlAltFillColorSecondary`: the off toggle's inside.
    pub alt_fill: Color,
    /// `SubtleFillColorSecondary` / `…Tertiary`: hovered and pressed
    /// navigation items, bar buttons.
    pub subtle_hover: Color,
    pub subtle_pressed: Color,
    pub divider: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_pressed: Color,
    /// `TextOnAccentFillColorPrimary`.
    pub on_accent: Color,
    /// The two-tone keyboard focus ring.
    pub focus_outer: Color,
    pub focus_inner: Color,
    /// Scroll bar thumbs.
    pub scrollbar: Color,
    /// The selection highlight of text fields.
    pub selection: Color,
    /// A contrast theme is on: the app's colors give way to its system
    /// colors (`contrast.rs`), here for one node (`Win::palette_for`).
    pub forced: Option<Forced>,
}

impl Palette {
    pub fn new(dark: bool, accent: Accent) -> Palette {
        if dark {
            let a = accent.light2;
            Palette {
                dark,
                window: rgb(0x202020),
                layer: rgb(0x272727),
                card: rgba(0xFFFFFF, 0.0512),
                text: rgb(0xFFFFFF),
                text_secondary: rgba(0xFFFFFF, 0.786),
                text_tertiary: rgba(0xFFFFFF, 0.545),
                text_disabled: rgba(0xFFFFFF, 0.363),
                control: rgba(0xFFFFFF, 0.0605),
                control_hover: rgba(0xFFFFFF, 0.0837),
                control_pressed: rgba(0xFFFFFF, 0.0326),
                control_disabled: rgba(0xFFFFFF, 0.0419),
                input_active: rgba(0x1E1E1E, 0.7),
                stroke: rgba(0xFFFFFF, 0.0698),
                stroke_secondary: rgba(0xFFFFFF, 0.0930),
                strong_stroke: rgba(0xFFFFFF, 0.544),
                strong_fill: rgba(0xFFFFFF, 0.544),
                alt_fill: rgba(0x000000, 0.1),
                subtle_hover: rgba(0xFFFFFF, 0.0605),
                subtle_pressed: rgba(0xFFFFFF, 0.0419),
                divider: rgba(0xFFFFFF, 0.0837),
                accent: a,
                accent_hover: Color { a: 0.9, ..a },
                accent_pressed: Color { a: 0.8, ..a },
                on_accent: rgb(0x000000),
                focus_outer: rgb(0xFFFFFF),
                focus_inner: rgba(0x000000, 0.7),
                scrollbar: rgba(0xFFFFFF, 0.545),
                selection: accent.light1,
                forced: None,
            }
        } else {
            let a = accent.dark1;
            Palette {
                dark,
                window: rgb(0xF3F3F3),
                layer: rgb(0xF9F9F9),
                card: rgba(0xFFFFFF, 0.7),
                text: rgba(0x000000, 0.894),
                text_secondary: rgba(0x000000, 0.62),
                text_tertiary: rgba(0x000000, 0.447),
                text_disabled: rgba(0x000000, 0.361),
                control: rgba(0xFFFFFF, 0.7),
                control_hover: rgba(0xF9F9F9, 0.5),
                control_pressed: rgba(0xF9F9F9, 0.3),
                control_disabled: rgba(0xF9F9F9, 0.3),
                input_active: rgb(0xFFFFFF),
                stroke: rgba(0x000000, 0.0578),
                stroke_secondary: rgba(0x000000, 0.1622),
                strong_stroke: rgba(0x000000, 0.447),
                strong_fill: rgba(0x000000, 0.447),
                alt_fill: rgba(0x000000, 0.0241),
                subtle_hover: rgba(0x000000, 0.0373),
                subtle_pressed: rgba(0x000000, 0.0241),
                divider: rgba(0x000000, 0.0803),
                accent: a,
                accent_hover: Color { a: 0.9, ..a },
                accent_pressed: Color { a: 0.8, ..a },
                on_accent: rgb(0xFFFFFF),
                focus_outer: rgba(0x000000, 0.894),
                focus_inner: rgb(0xFFFFFF),
                scrollbar: rgba(0x000000, 0.447),
                selection: accent.base,
                forced: None,
            }
        }
    }

    /// A contrast theme's palette: its system colors everywhere (WinUI's
    /// `HighContrast` theme resources), the app's colors forced to them.
    pub fn high_contrast(sys: SystemColors) -> Palette {
        let dark = sys.dark();
        let clear = Color::TRANSPARENT;
        Palette {
            dark,
            window: sys.window,
            layer: sys.window,
            card: sys.window,
            text: sys.window_text,
            text_secondary: sys.window_text,
            text_tertiary: sys.window_text,
            text_disabled: sys.gray_text,
            control: sys.button_face,
            control_hover: sys.button_face,
            control_pressed: sys.button_face,
            control_disabled: sys.window,
            input_active: sys.window,
            stroke: sys.button_text,
            stroke_secondary: sys.button_text,
            strong_stroke: sys.window_text,
            strong_fill: sys.window_text,
            alt_fill: sys.window,
            subtle_hover: clear,
            subtle_pressed: clear,
            divider: sys.window_text,
            accent: sys.highlight,
            accent_hover: sys.highlight,
            accent_pressed: sys.highlight,
            on_accent: sys.highlight_text,
            focus_outer: sys.window_text,
            focus_inner: sys.window,
            scrollbar: sys.window_text,
            selection: sys.highlight,
            forced: Some(Forced {
                sys,
                scheme: Scheme::default(),
                // What the app's colors were made for.
                reference: Palette::new(dark, Accent::default()).window,
            }),
        }
    }

    /// The variant of an adaptive color for this theme.
    pub fn resolve(&self, c: Color) -> Color {
        if self.dark {
            c.dark_variant()
        } else {
            c.light_variant()
        }
    }

    /// A background or gradient color of the app's.
    pub fn fill(&self, c: Color) -> Color {
        let c = self.resolve(c);
        self.forced.map_or(c, |f| f.fill(c))
    }

    /// A text or icon color of the app's.
    pub fn ink(&self, c: Color) -> Color {
        let c = self.resolve(c);
        self.forced.map_or(c, |f| f.ink(c))
    }

    /// A link's color in a text.
    pub fn link(&self, c: Color) -> Color {
        let c = self.resolve(c);
        self.forced.map_or(c, |f| f.sys.hotlight)
    }

    /// A border or outline color of the app's.
    pub fn edge(&self, c: Color) -> Color {
        let c = self.resolve(c);
        self.forced.map_or(c, |f| f.edge(c))
    }

    /// A shadow's color: none under a contrast theme.
    pub fn shadow(&self, c: Color) -> Color {
        if self.forced.is_some() {
            Color::TRANSPARENT
        } else {
            self.resolve(c)
        }
    }

    /// A bar's tint (`Style::tint`: the router's, else the app's accent
    /// color) in place of the system accent: none under a contrast theme,
    /// whose highlight color wins.
    pub fn tint(&self, c: Option<Color>) -> Option<Color> {
        c.filter(|_| self.forced.is_none()).map(|c| self.resolve(c))
    }

    /// A drawing's fill or stroke (shapes, charts): kept while it shows on
    /// the contrast theme's background, else the text's color.
    pub fn graphic(&self, c: Color) -> Color {
        let c = self.resolve(c);
        match self.forced {
            Some(f) if crate::contrast::contrast(c.with_alpha(1.), f.sys.window) < 3. => f.ink(c),
            _ => c,
        }
    }

    /// A text field's placeholder foreground color: WinUI's
    /// `TextFillColorTertiary` (`text_tertiary`) when using the theme's own
    /// text color, or the app's `text_color` scaled by the same tertiary
    /// alpha ratio (preserving its RGB hue). Under a contrast theme, `ink`
    /// keeps the system's readable foreground color.
    pub fn placeholder(&self, text_color: Option<Color>) -> Color {
        match text_color {
            Some(c) => {
                let c = self.resolve(c);
                let factor = self.text_tertiary.a / self.text.a.max(f32::EPSILON);
                self.ink(c.with_alpha((c.a * factor).clamp(0., 1.)))
            }
            None => self.ink(self.text_tertiary),
        }
    }

    /// A disabled text field's placeholder foreground color: WinUI's
    /// `TextFillColorDisabled` (`text_disabled`), or the app's `text_color`
    /// scaled by the same disabled alpha ratio. Under a contrast theme, this
    /// stays `gray_text`.
    pub fn placeholder_disabled(&self, text_color: Option<Color>) -> Color {
        if self.forced.is_some() {
            return self.text_disabled;
        }
        match text_color {
            Some(c) => {
                let c = self.resolve(c);
                let factor = self.text_disabled.a / self.text.a.max(f32::EPSILON);
                c.with_alpha((c.a * factor).clamp(0., 1.))
            }
            None => self.text_disabled,
        }
    }
}

/// WinUI 3 lightweight styling keys for a text field's placeholder
/// foreground (`TextBox`, `PasswordBox`, `RichEditBox`): normal, pointer
/// over, focused, and disabled states.
pub const FIELD_PLACEHOLDER: [&str; 4] = [
    "TextControlPlaceholderForeground",
    "TextControlPlaceholderForegroundPointerOver",
    "TextControlPlaceholderForegroundFocused",
    "TextControlPlaceholderForegroundDisabled",
];

/// Control metrics, view units (DIPs), from WinUI 3's styles.
pub mod metrics {
    /// A button's padding: left, top, right, bottom (`ButtonPadding`).
    pub const BUTTON_PADDING: (f32, f32, f32, f32) = (11., 5., 11., 6.);
    pub const CONTROL_HEIGHT: f32 = 32.;
    /// A text box's padding (`TextControlThemePadding`).
    pub const FIELD_PADDING: (f32, f32, f32, f32) = (10., 5., 6., 6.);
    pub const TOGGLE: (f32, f32) = (40., 20.);
    pub const CHECKBOX: f32 = 20.;
    pub const SPINNER: f32 = 32.;
}

/// `a` over `b`, straight alpha.
#[cfg(test)]
fn over(a: Color, b: Color) -> Color {
    let out_a = a.a + b.a * (1. - a.a);
    if out_a <= 0. {
        return Color::TRANSPARENT;
    }
    let mix = |x: f32, y: f32| (x * a.a + y * b.a * (1. - a.a)) / out_a;
    Color {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: out_a,
        dark: None,
    }
}

/// Relative luminance (WCAG) of an opaque color.
#[cfg(test)]
fn luminance(c: Color) -> f32 {
    let l = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_palette_from_registry_bytes() {
        let mut bytes = Vec::new();
        for (i, rgb) in [
            [0x99, 0xEB, 0xFF],
            [0x4C, 0xC2, 0xFF],
            [0x00, 0x91, 0xF8],
            [0x00, 0x78, 0xD4],
            [0x00, 0x67, 0xC0],
            [0x00, 0x3E, 0x92],
            [0x00, 0x1A, 0x68],
            [0xF7, 0x63, 0x0C],
        ]
        .iter()
        .enumerate()
        {
            bytes.extend_from_slice(rgb);
            bytes.push(i as u8);
        }
        let a = Accent::from_palette(&bytes).unwrap();
        assert_eq!(a.base, rgb(0x0078D4));
        assert_eq!(a.dark1, rgb(0x0067C0));
        assert_eq!(a.light2, rgb(0x4CC2FF));
        assert!(Accent::from_palette(&bytes[..10]).is_none());
    }

    #[test]
    fn themes_pick_the_right_accent_and_contrast() {
        let a = Accent::default();
        let light = Palette::new(false, a);
        let dark = Palette::new(true, a);
        assert_eq!(light.accent, a.dark1);
        assert_eq!(dark.accent, a.light2);
        let bg = |p: &Palette| luminance(over(p.window, Color::WHITE));
        assert!(bg(&light) > 0.8 && bg(&dark) < 0.05);
        // Text on accent stays readable.
        assert!(luminance(light.accent) < 0.2 && light.on_accent == Color::WHITE);
        assert!(luminance(dark.accent) > 0.4 && dark.on_accent == rgb(0));
    }

    #[test]
    fn adaptive_colors_resolve_per_theme() {
        let c = Color::adaptive(rgb(0xFFFFFF), rgb(0x111111));
        assert_eq!(
            Palette::new(false, Accent::default()).resolve(c),
            rgb(0xFFFFFF)
        );
        assert_eq!(
            Palette::new(true, Accent::default()).resolve(c),
            rgb(0x111111)
        );
    }

    #[test]
    fn tints_resolve_and_give_way_to_contrast_themes() {
        let c = Color::adaptive(rgb(0xAA0000), rgb(0xFF6666));
        assert_eq!(Palette::new(false, Accent::default()).tint(None), None);
        assert_eq!(
            Palette::new(false, Accent::default()).tint(Some(c)),
            Some(rgb(0xAA0000))
        );
        assert_eq!(
            Palette::new(true, Accent::default()).tint(Some(c)),
            Some(rgb(0xFF6666))
        );
        let dusk = SystemColors::theme("dusk").unwrap();
        assert_eq!(Palette::high_contrast(dusk).tint(Some(c)), None);
    }

    #[test]
    fn compositing() {
        let half = Color {
            a: 0.5,
            ..Color::BLACK
        };
        let c = over(half, Color::WHITE);
        assert!((c.r - 0.5).abs() < 1e-6 && c.a == 1.);
        assert_eq!(
            over(Color::TRANSPARENT, Color::TRANSPARENT),
            Color::TRANSPARENT
        );
    }

    #[test]
    fn field_placeholder_resource_keys_cover_all_states() {
        assert_eq!(
            FIELD_PLACEHOLDER,
            [
                "TextControlPlaceholderForeground",
                "TextControlPlaceholderForegroundPointerOver",
                "TextControlPlaceholderForegroundFocused",
                "TextControlPlaceholderForegroundDisabled",
            ]
        );
    }

    #[test]
    fn placeholder_is_clearly_dimmer_than_typed_text_and_readable() {
        let a = Accent::default();
        for pal in [Palette::new(true, a), Palette::new(false, a)] {
            let typed = pal.ink(pal.text);
            let ph = pal.placeholder(None);
            let ph_disabled = pal.placeholder_disabled(None);
            // Clearly dimmer than typed text and WinUI's default secondary brush.
            assert!(ph.a < typed.a * 0.65);
            assert!(ph.a < pal.text_secondary.a);
            assert!(ph_disabled.a < ph.a);
            // Still readable on the window surface.
            let bg = over(pal.window, Color::WHITE);
            let ph_on_bg = over(ph, bg);
            let typed_on_bg = over(typed, bg);
            let ratio = crate::contrast::contrast(ph_on_bg, bg);
            let typed_ratio = crate::contrast::contrast(typed_on_bg, bg);
            assert!(ratio < typed_ratio * 0.5);
            if pal.dark {
                assert!(ratio >= 4.5, "dark placeholder contrast too low: {ratio}");
            } else {
                assert!(ratio >= 3.0, "light placeholder contrast too low: {ratio}");
            }
        }
    }

    #[test]
    fn placeholder_dims_custom_text_color_preserving_hue_and_adapting_theme() {
        let a = Accent::default();
        let light = Palette::new(false, a);
        let dark = Palette::new(true, a);

        // Single custom hue: RGB stays intact, alpha drops proportionally.
        let custom = rgb(0x3B82F6);
        for pal in [light, dark] {
            let ph = pal.placeholder(Some(custom));
            assert_eq!((ph.r, ph.g, ph.b), (custom.r, custom.g, custom.b));
            assert!(ph.a > 0.4 && ph.a < 0.6);
            let ph_dis = pal.placeholder_disabled(Some(custom));
            assert_eq!(
                (ph_dis.r, ph_dis.g, ph_dis.b),
                (custom.r, custom.g, custom.b)
            );
            assert!(ph_dis.a < ph.a);
        }

        // Adaptive custom text color resolves for each theme independently.
        let adaptive = Color::adaptive(rgba(0x1E293B, 0.9), rgba(0xE2E8F0, 1.0));
        let ph_light = light.placeholder(Some(adaptive));
        let ph_dark = dark.placeholder(Some(adaptive));
        let exp_light = rgb(0x1E293B);
        let exp_dark = rgb(0xE2E8F0);
        assert_eq!(
            (ph_light.r, ph_light.g, ph_light.b),
            (exp_light.r, exp_light.g, exp_light.b)
        );
        assert_eq!(
            (ph_dark.r, ph_dark.g, ph_dark.b),
            (exp_dark.r, exp_dark.g, exp_dark.b)
        );
        assert!((ph_light.a - 0.9 * (light.text_tertiary.a / light.text.a)).abs() < 1e-5);
        assert!((ph_dark.a - dark.text_tertiary.a).abs() < 1e-5);

        // Matches the theme default when given the palette's own text color.
        assert_eq!(dark.placeholder(Some(dark.text)), dark.placeholder(None));
        assert_eq!(light.placeholder(Some(light.text)), light.placeholder(None));
    }

    #[test]
    fn placeholder_respects_high_contrast_themes() {
        let dusk = SystemColors::theme("dusk").unwrap();
        let pal = Palette::high_contrast(dusk);
        assert_eq!(pal.placeholder(None), dusk.window_text);
        assert_eq!(pal.placeholder(Some(rgb(0x3B82F6))), dusk.window_text);
        assert_eq!(pal.placeholder_disabled(None), dusk.gray_text);
        assert_eq!(
            pal.placeholder_disabled(Some(rgb(0x3B82F6))),
            dusk.gray_text
        );
    }
}
