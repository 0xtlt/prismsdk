//! Native widgets adapt to width, hover, press, focus and group states
//! between renders. Transport the resolved styles, never Rust closures.
use super::{Condition, Style};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::rc::Rc;

pub(crate) fn serialize<S: Serializer>(style: &Style, serializer: S) -> Result<S::Ok, S::Error> {
    let widths: Vec<_> = style
        .own_width_thresholds()
        .into_iter()
        .map(|width| {
            let mut variant = style.resolve_own_width(width);
            variant.resolve_width_states(style);
            (width, variant)
        })
        .collect();
    (style, widths).serialize(serializer)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Style, D::Error> {
    let (mut style, widths) = <(Style, Vec<(f32, Style)>)>::deserialize(deserializer)?;
    style.restore_states();
    for (width, mut variant) in widths {
        variant.restore_states();
        // Width bands are cumulative. The last matching one already
        // includes every refinement for smaller widths.
        style.responsive.0.push((
            Condition::OwnWidth(width),
            Rc::new(move |_| variant.clone()),
        ));
    }
    Ok(style)
}

impl Style {
    // Layer resolved differences in Interaction::ALL order, so e.g. a press
    // changing opacity doesn't clear a hover changing the background. The
    // exhaustive pattern makes adding a style field a compile-time check.
    #[rustfmt::skip]
    pub(crate) fn apply_changes(&mut self, base: &Style, changed: &Style) {
        macro_rules! fields {
            ($($field:ident,)*) => {
                let Style { responsive: _, states: _, $($field: _,)* } = base;
                $(if base.$field != changed.$field {
                    self.$field.clone_from(&changed.$field);
                })*
            };
        }
        fields! {
            display_none, direction, wrap, align_items, align_self, justify_content, gap,
            padding, margin, margin_auto, position, inset, width, height, min_width, min_height,
            max_width, max_height, flex_grow, flex_shrink, flex_basis, order, background,
            corner_radius, rounded_corners, border_width, border_color, opacity, text_color,
            font_size, font_weight, text_align, transform, transition, animations, platforms,
            grid, grid_columns, grid_rows, grid_auto_rows, col_start, col_span, row_start,
            row_span, gap_x, gap_y, aspect_ratio, scroll_axis, scrollbar, font_family, italic,
            line_height, letter_spacing, text_transform, underline, strikethrough,
            tabular_numbers, max_lines, no_wrap, text_wrap, shadows, border_sides, border_style,
            clip, gradient, backdrop_blur, cursor, group, group_name, z_index, translate_percent,
            hit_test, inert, border_none, padding_set, tint, window_drag,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Interaction, Patch, Style, Styled};

    #[test]
    fn native_interactions_and_width_survive_an_app_frame() {
        let style = Style::default()
            .hover(|s| s.gap(7.))
            .active(|s| s.opacity(0.6))
            .group_hover_named("row", |s| s.z_index(3))
            .when_width_at_least(500., |s| s.p(16.))
            .when_width_at_least(600., |s| s.gap(10.))
            .resolve(Default::default());
        let payload = serde_json::to_vec(&Patch::SetStyle { id: 1, style }).unwrap();
        let Patch::SetStyle { style, .. } = serde_json::from_slice(&payload).unwrap() else {
            unreachable!()
        };
        assert_eq!(style.own_width_thresholds(), [500., 600.]);
        assert!(style.states.used().contains(Interaction::Active));
        assert!(style.states.uses_named(Interaction::GroupHover, "row"));
        let wide = style.resolve_own_width(750.);
        assert_eq!(wide.gap, 10.);
        assert_eq!(wide.padding.left, 16.);
        let pressed = wide.interacted_in(
            crate::Interactions::NONE
                .with(Interaction::Active, true)
                .with(Interaction::Hover, true),
            &[("row".into(), Interaction::GroupHover.into())],
        );
        assert_eq!(pressed.gap, 7.);
        assert_eq!(pressed.z_index, 3);
        assert_eq!(pressed.opacity, 0.6);
        assert_eq!(pressed.padding.left, 16.);
        assert_eq!(style.resolve_own_width(300.).padding.left, 0.);
    }
}
