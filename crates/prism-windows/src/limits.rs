//! The window's smallest and largest sizes (#352) for `WM_GETMINMAXINFO`:
//! the app's limits on its content (`Application::min_size`, `max_size`),
//! in DIPs, turned into the pixels of the whole window at its scale, frame
//! included. No Win32 types: tested on every host.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use prism_core::WindowLimits;

/// The smallest content when the app sets no minimum on an axis, in DIPs.
pub const DEFAULT_MIN: (f32, f32) = (320., 240.);

/// The window's tracking sizes in pixels, frame included
/// (`ptMinTrackSize`, `ptMaxTrackSize`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    /// The smallest width and height.
    pub min: (i32, i32),
    /// The largest width and height; `None` on an axis without a maximum
    /// (the system's stays).
    pub max: (Option<i32>, Option<i32>),
}

/// The tracking sizes of a window whose content has `limits` (DIPs), at
/// `scale` pixels per DIP, in a frame (borders, title bar, menu) of
/// `frame` pixels across and down. An axis without a minimum keeps
/// [`DEFAULT_MIN`], under its maximum if there is one.
pub fn track(limits: WindowLimits, scale: f32, frame: (i32, i32)) -> Track {
    let px = |dips: f32, frame: i32| ((dips * scale).round() as i32).saturating_add(frame);
    let min = |given: f32, default: f32, max: f32| {
        if given > 0. { given } else { default.min(max) }
    };
    let max = |v: f32, frame: i32| v.is_finite().then(|| px(v, frame));
    Track {
        min: (
            px(min(limits.min.0, DEFAULT_MIN.0, limits.max.0), frame.0),
            px(min(limits.min.1, DEFAULT_MIN.1, limits.max.1), frame.1),
        ),
        max: (max(limits.max.0, frame.0), max(limits.max.1, frame.1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_limits_the_window_keeps_its_default_minimum() {
        let t = track(WindowLimits::NONE, 1., (16, 39));
        assert_eq!(t.min, (320 + 16, 240 + 39));
        assert_eq!(t.max, (None, None));
        // At 150 %: the content's DIPs scale, the frame is already pixels.
        let t = track(WindowLimits::NONE, 1.5, (20, 50));
        assert_eq!(t.min, (480 + 20, 360 + 50));
    }

    #[test]
    fn the_app_limits_the_content_at_the_window_scale() {
        let limits = WindowLimits::new(Some((480., 320.)), Some((1920., 1200.)));
        let t = track(limits, 1.25, (18, 45));
        assert_eq!(t.min, (600 + 18, 400 + 45));
        assert_eq!(t.max, (Some(2400 + 18), Some(1500 + 45)));
        // A minimum under the default one: the app's.
        let small = WindowLimits::new(Some((200., 100.)), None);
        assert_eq!(track(small, 1., (0, 0)).min, (200, 100));
    }

    #[test]
    fn an_axis_without_limits_keeps_the_default_under_the_maximum() {
        // A minimum width only; a maximum height under the default minimum.
        let limits = WindowLimits::new(Some((480., 0.)), Some((f32::INFINITY, 200.)));
        let t = track(limits, 2., (0, 0));
        assert_eq!(t.min, (960, 400));
        assert_eq!(t.max, (None, Some(400)));
        assert!(t.min.1 <= t.max.1.unwrap());
    }

    #[test]
    fn equal_limits_make_one_size_at_any_scale() {
        let limits = WindowLimits::new(Some((333.3, 250.5)), Some((333.3, 250.5)));
        for scale in [1., 1.25, 1.5, 1.75, 2., 3.] {
            let t = track(limits, scale, (16, 39));
            assert_eq!(Some(t.min.0), t.max.0, "{scale}");
            assert_eq!(Some(t.min.1), t.max.1, "{scale}");
        }
    }

    #[test]
    fn huge_limits_do_not_overflow() {
        let limits = WindowLimits::new(Some((1e30, 1e30)), Some((1e30, 1e30)));
        let t = track(limits, 4., (100, 100));
        assert_eq!(t.min, (i32::MAX, i32::MAX));
        assert_eq!(t.max, (Some(i32::MAX), Some(i32::MAX)));
    }
}
