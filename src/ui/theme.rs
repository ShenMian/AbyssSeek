use nsh_base::theme;
use nsh_core::Color;
use nsh_core::element::StyleRefinement;
use nsh_core::prelude::*;

pub const MOTION_INSTANT_MS: f32 = 150.0;
pub const MOTION_FAST_MS: f32 = 200.0;
pub const MOTION_SEND_FLIGHT_MS: f32 = 320.0;
pub const MOTION_SEND_FLIGHT_FADE_MS: f32 = 140.0;
pub const SPIN_MS: f32 = 600.0;
pub const TITLE_BAR_HEIGHT: f32 = 60.0;

pub fn is_terminal() -> bool {
    idiom() == nsh_core::platform::Idiom::Terminal
}

pub fn control_fill(fill: AdaptiveColor) -> AdaptiveColor {
    if is_terminal() { AdaptiveColor::TRANSPARENT } else { fill }
}

pub fn custom(name: &'static str) -> AdaptiveColor {
    let current = theme();
    current.color(name).unwrap_or(current.foreground)
}

pub fn bg() -> AdaptiveColor {
    theme().background
}
pub fn fg() -> AdaptiveColor {
    theme().foreground
}
pub fn card() -> AdaptiveColor {
    theme().card
}
pub fn primary() -> AdaptiveColor {
    theme().primary
}
pub fn primary_fg() -> AdaptiveColor {
    theme().primary_foreground
}
pub fn secondary() -> AdaptiveColor {
    theme().secondary
}
pub fn secondary_fg() -> AdaptiveColor {
    theme().secondary_foreground
}
pub fn muted() -> AdaptiveColor {
    theme().muted
}
pub fn muted_fg() -> AdaptiveColor {
    theme().muted_foreground
}
pub fn tertiary() -> AdaptiveColor {
    custom("tertiary")
}
pub fn caption() -> AdaptiveColor {
    custom("caption")
}
pub fn dimmed() -> AdaptiveColor {
    custom("dimmed")
}
pub fn markdown_citation() -> AdaptiveColor {
    custom("markdown-citation")
}
pub fn markdown_placeholder() -> AdaptiveColor {
    custom("markdown-placeholder")
}
pub fn markdown_tag() -> AdaptiveColor {
    custom("markdown-tag")
}
pub fn border_subtle() -> AdaptiveColor {
    custom("border-subtle")
}
pub fn border_strong() -> AdaptiveColor {
    custom("border-strong")
}
pub fn skeleton() -> AdaptiveColor {
    custom("skeleton")
}
pub fn accent() -> AdaptiveColor {
    theme().accent
}
pub fn destructive() -> AdaptiveColor {
    theme().destructive
}
pub fn destructive_hover() -> AdaptiveColor {
    custom("destructive-hover")
}
pub fn destructive_fg() -> AdaptiveColor {
    AdaptiveColor::new(white(), white())
}
pub fn tooltip_fg() -> AdaptiveColor {
    AdaptiveColor::new(white(), rgb(0xf9fafb))
}
pub fn border() -> AdaptiveColor {
    theme().border
}
pub fn ring() -> AdaptiveColor {
    theme().ring
}
pub fn sidebar_bg() -> AdaptiveColor {
    theme().sidebar
}
pub fn sidebar_fg() -> AdaptiveColor {
    theme().sidebar_foreground
}
pub fn sidebar_active() -> AdaptiveColor {
    custom("sidebar-active")
}
pub fn sidebar_active_fg() -> AdaptiveColor {
    custom("sidebar-active-fg")
}
pub fn sidebar_hover() -> AdaptiveColor {
    custom("sidebar-hover")
}
pub fn sidebar_border() -> AdaptiveColor {
    theme().sidebar_border
}
pub fn scrollbar_bg() -> AdaptiveColor {
    custom("scrollbar-bg")
}
pub fn primary_hover() -> AdaptiveColor {
    custom("primary-hover")
}
pub fn secondary_hover() -> AdaptiveColor {
    custom("secondary-hover")
}
pub fn ghost_hover() -> AdaptiveColor {
    custom("ghost-hover")
}
pub fn ghost_active() -> AdaptiveColor {
    custom("ghost-active")
}
pub fn ghost_active_fill() -> AdaptiveColor {
    custom("ghost-active-fill")
}
pub fn ghost_active_border() -> AdaptiveColor {
    custom("ghost-active-border")
}
pub fn ghost_active_hover() -> AdaptiveColor {
    custom("ghost-active-hover")
}
pub fn hover_accent() -> AdaptiveColor {
    custom("hover-accent")
}
pub fn danger_hover() -> AdaptiveColor {
    custom("danger-hover")
}
pub fn bubble() -> AdaptiveColor {
    custom("bubble")
}
pub fn composer_bg() -> AdaptiveColor {
    custom("composer")
}
pub fn code_bg() -> AdaptiveColor {
    custom("code")
}
pub fn code_banner() -> AdaptiveColor {
    custom("code-banner")
}
pub fn code_divider() -> AdaptiveColor {
    custom("code-divider")
}
pub fn code_text() -> AdaptiveColor {
    custom("code-text")
}
pub fn table_header() -> AdaptiveColor {
    custom("table-header")
}
pub fn table_border() -> AdaptiveColor {
    custom("table-border")
}
pub fn link() -> AdaptiveColor {
    custom("link")
}
pub fn backdrop() -> AdaptiveColor {
    custom("backdrop")
}
pub fn layer_2() -> AdaptiveColor {
    custom("layer-2")
}
pub fn settings_bg() -> AdaptiveColor {
    custom("settings-bg")
}
pub fn border_inverted() -> AdaptiveColor {
    custom("border-inverted")
}
pub fn border_thin() -> AdaptiveColor {
    custom("border-thin")
}
pub fn menu_bg() -> AdaptiveColor {
    custom("menu")
}
pub fn tooltip_bg() -> AdaptiveColor {
    custom("tooltip")
}
pub fn toast_bg() -> AdaptiveColor {
    custom("toast")
}
pub fn toast_fg() -> AdaptiveColor {
    custom("toast-foreground")
}
pub fn input_major() -> AdaptiveColor {
    custom("input-major")
}
pub fn login_input() -> AdaptiveColor {
    custom("login-input")
}
pub fn tts_loading_bar() -> AdaptiveColor {
    custom("tts-loading-bar")
}
pub fn contrast_fill() -> AdaptiveColor {
    custom("contrast-fill")
}
pub fn primary_inverted() -> AdaptiveColor {
    custom("primary-inverted")
}
pub fn drag_mask() -> AdaptiveColor {
    custom("drag-mask")
}
pub fn scroll_nav_bg() -> AdaptiveColor {
    custom("scroll-nav-bg")
}
pub fn scroll_nav_card_bg() -> AdaptiveColor {
    custom("scroll-nav-card-bg")
}
pub fn button_floating() -> AdaptiveColor {
    custom("button-floating")
}
pub fn button_floating_hover() -> AdaptiveColor {
    custom("button-floating-hover")
}

pub fn home_shadows() -> [BoxShadow; 3] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(4.0),
            blur: px(12.0),
            spread: px(0.0),
            color: Color::rgba(0, 0, 0, 5),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(2.0),
            blur: px(2.0),
            spread: px(0.0),
            color: Color::rgba(72, 104, 178, 3),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(30.0),
            blur: px(60.0),
            spread: px(0.0),
            color: Color::rgba(72, 104, 178, 8),
            inset: false,
        },
    ]
}
/// Focus ring used by all app controls.
pub fn focus_ring(s: StyleRefinement) -> StyleRefinement {
    s.outline(px(2.0))
        .outline_color(ring)
        .outline_offset(px(0.0))
}

/// Inset focus ring used by select triggers and settings controls.
pub fn focus_ring_inset(s: StyleRefinement) -> StyleRefinement {
    s.inset_ring(px(2.0)).inset_ring_color(ring)
}

pub fn new_chat_shadows() -> [BoxShadow; 3] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(-2.0),
            blur: px(2.0),
            spread: px(0.0),
            color: Color::rgba(72, 104, 178, 10),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(2.0),
            blur: px(2.0),
            spread: px(0.0),
            color: Color::rgba(106, 111, 117, 23),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(2.0),
            spread: px(0.0),
            color: Color::rgba(72, 104, 178, 20),
            inset: false,
        },
    ]
}

pub fn new_chat_hover_shadows() -> [BoxShadow; 3] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(4.0),
            blur: px(4.0),
            spread: px(0.0),
            color: Color::rgba(72, 104, 178, 10),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(-3.0),
            blur: px(4.0),
            spread: px(0.0),
            color: Color::rgba(72, 104, 178, 10),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(6.0),
            blur: px(6.0),
            spread: px(0.0),
            color: Color::rgba(106, 111, 117, 26),
            inset: false,
        },
    ]
}

pub fn new_chat_dark_shadows() -> [BoxShadow; 2] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(1.0),
            blur: px(1.0),
            spread: px(0.0),
            color: Color::rgba(255, 255, 255, 26),
            inset: true,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(2.0),
            blur: px(4.0),
            spread: px(0.0),
            color: Color::rgba(106, 111, 117, 20),
            inset: false,
        },
    ]
}

pub fn toast_shadows() -> [BoxShadow; 2] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(0.0),
            blur: px(4.0),
            spread: px(2.0),
            color: Color::rgba(0, 0, 0, 10),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(4.0),
            blur: px(16.0),
            spread: px(0.0),
            color: Color::rgba(0, 0, 0, 26),
            inset: false,
        },
    ]
}

pub fn soft_shadows() -> [BoxShadow; 2] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(4.0),
            blur: px(10.0),
            spread: px(0.0),
            color: Color::rgba(0, 0, 0, 5),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(2.0),
            blur: px(4.0),
            spread: px(0.0),
            color: Color::rgba(0, 0, 0, 10),
            inset: false,
        },
    ]
}

pub fn modal_shadows() -> [BoxShadow; 3] {
    [
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(0.0),
            blur: px(1.0),
            spread: px(0.0),
            color: Color::rgba(0, 0, 0, 51),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(0.0),
            blur: px(4.0),
            spread: px(0.0),
            color: Color::rgba(0, 0, 0, 5),
            inset: false,
        },
        BoxShadow {
            offset_x: px(0.0),
            offset_y: px(12.0),
            blur: px(32.0),
            spread: px(0.0),
            color: Color::rgba(0, 0, 0, 20),
            inset: false,
        },
    ]
}

pub fn motion_allowed() -> bool {
    !reduce_motion()
}

#[cfg(test)]
mod tests {
    #[test]
    fn theme_parses_markdown_tokens_and_syntax_palette() {
        let (theme, ignored) =
            nsh_base::Theme::from_json_lenient(include_str!("../../theme.json"))
                .expect("theme.json parses");
        assert!(ignored.is_empty(), "{ignored:?}");
        let tokens = theme.tokens();
        assert_eq!(
            tokens.color("code-text"),
            Some(nsh_core::prelude::AdaptiveColor::rgb(0x545557, 0xe5e5e5))
        );
        assert_eq!(
            tokens.color("table-border"),
            Some(nsh_core::prelude::AdaptiveColor::rgb(0xdcdcdc, 0x3c3c3d))
        );
        assert_eq!(
            tokens.color("syntax-keyword"),
            Some(nsh_core::prelude::AdaptiveColor::rgb(0xa626a4, 0xc678dd))
        );
        assert_eq!(
            tokens.color("syntax-string"),
            Some(nsh_core::prelude::AdaptiveColor::rgb(0x50a14f, 0x98c379))
        );
        assert_eq!(
            tokens.color("syntax-comment"),
            Some(nsh_core::prelude::AdaptiveColor::rgb(0xa0a1a7, 0x5c6370))
        );
        assert_eq!(tokens.number("syntax-comment-italic"), Some(1.0));
    }
}
