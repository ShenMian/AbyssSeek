use nsh_core::platform::{Idiom, Os};
use nsh_core::prelude::*;

/// Whether the surface uses the mobile shell. The headless test host reports
/// iOS Phone by default even for desktop-sized surfaces; a desktop-sized
/// surface without a mobile OS or pad idiom stays on the desktop shell.
pub fn is_mobile() -> bool {
    if nsh_core::element::is_desktop() {
        return false;
    }
    if os() == Os::Ios
        && idiom() == Idiom::Phone
        && window().width.0 >= 720.0
        && window().height.0 >= 520.0
    {
        return false;
    }
    true
}

pub const SIDEBAR_WIDTH: f32 = 261.0;
pub const MOBILE_DRAWER_MAX_WIDTH: f32 = 326.0;
const DRAWER_SWIPE_SLOP: f32 = 12.0;
const DRAWER_SWIPE_FAIL: f32 = 24.0;

/// The sidebar's width: the fixed desktop rail, or the mobile
/// drawer's `min(326, 80% of the screen)`.
pub fn sidebar_width() -> f32 {
    if is_mobile() {
        (window().width.0 * 0.8).min(MOBILE_DRAWER_MAX_WIDTH)
    } else {
        SIDEBAR_WIDTH
    }
}

pub fn drawer_swipe_activation(direction: PanDirection) -> PanActivation {
    PanActivation::default()
        .direction(direction)
        .active_offset_x(px(DRAWER_SWIPE_SLOP))
        .fail_offset_y(px(DRAWER_SWIPE_FAIL))
}
