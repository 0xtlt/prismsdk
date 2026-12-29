//! Build this small Rust handler separately from the installed app.
//! The native version incorrectly adds one regardless of the selected step.

#[cfg(target_arch = "wasm32")]
prism_ota::export!(advance);

#[cfg(any(test, target_arch = "wasm32"))]
fn advance((count, step): (u32, u32)) -> (u32, bool) {
    let step = step.clamp(1, 100);
    let next = (count / step)
        .saturating_add(1)
        .saturating_mul(step)
        .min(100);
    (next, next == 100)
}

#[test]
fn respects_the_selected_step_and_limit() {
    assert_eq!(advance((2, 5)), (5, false));
    assert_eq!(advance((5, 5)), (10, false));
    assert_eq!(advance((99, 5)), (100, true));
    assert_eq!(advance((u32::MAX, 0)), (100, true));
}
