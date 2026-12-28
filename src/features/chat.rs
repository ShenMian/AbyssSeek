use nsh_core::prelude::*;

use crate::app::layout::is_mobile;
use crate::app::store::AppStore;
use crate::features::composer::composer;
use crate::features::messages::message_list;
use crate::features::queue_tray::queue_tray;
use crate::ui;
use crate::ui::theme::*;

/// The composer column's capped width at a window width; the message
/// list's floating controls align to the same column.
pub(crate) fn composer_column_width(window_width: f32) -> f32 {
    if window_width <= 1023.0 {
        648.0
    } else {
        776.0
    }
}

fn welcome_message(locale: nsh_core::platform::Locale) -> impl IntoElement {
    view()
        .flex_col()
        .items_center()
        .child(ui::welcome_logo())
        .child(
            text(nsh_core::t!("welcome.message.chat.250808", locale = locale.as_str()))
                .mt(px(16.0))
                .mb(px(21.0))
                .text_2xl()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .text_center(),
        )
}

pub fn welcome(store: AppStore, window_width: Signal<f32>) -> impl IntoElement {
    let locale = store.locale();
    if is_mobile() {
        return view()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .items_center()
            .child(
                view()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .items_center()
                    .justify_center()
                    .px(px(16.0))
                    .child(welcome_message(locale)),
            )
            .child(
                view()
                    .flex_shrink_0()
                    .w_full()
                    .items_center()
                    .px(px(16.0))
                    .pt(px(6.0))
                    .pb(px(8.0))
                    .child(
                        view()
                            .w_full()
                            .max_w(move || px(composer_column_width(window_width.get())))
                            .child(composer().session_key(SharedString::from("")).home(true)),
                    ),
            );
    }
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .pb(px(64.0))
        .child(
            view()
                .w_full()
                .max_w(move || {
                    if window_width.get() <= 1023.0 {
                        px(712.0)
                    } else {
                        px(840.0)
                    }
                })
                .px(px(32.0))
                .items_center()
                .child(welcome_message(locale))
                .child(
                    view()
                        .w_full()
                        .child(composer().session_key(SharedString::from("")).home(true)),
                ),
        )
}

pub fn session_view(store: AppStore, session_id: String, window_width: Signal<f32>) -> impl IntoElement {
    let terminal = is_terminal();
    let footer_height = signal(px(if terminal { 0.0 } else { 120.0 }));
    let footer = view().items_center();
    let footer = if terminal {
        footer.flex_shrink_0().px(px(16.0))
    } else {
        footer
            .absolute()
            .left(px(0.0))
            // Leave the list's scrollbar strip at the right edge uncovered,
            // so its thumb can run to the bottom beside this footer.
            .right(px(12.0))
            .bottom(px(0.0))
            .pl(px(16.0))
            .pr(px(4.0))
            .bg_linear_to_b()
            .gradient_from(AdaptiveColor::TRANSPARENT)
            .gradient_from_position(percentage(0.0))
            .gradient_via(AdaptiveColor::TRANSPARENT)
            .gradient_via_position(percentage(0.3))
            .gradient_to(bg)
            .gradient_to_position(percentage(0.3))
            .on_layout(move |bounds: &Bounds<Points>| {
                let height = bounds.size.height.0;
                if (footer_height.get_untracked().0 - height).abs() > 0.5 {
                    footer_height.set(px(height));
                }
            })
    };
    view()
        .flex_1()
        .min_h(px(0.0))
        .relative()
        .child(message_list(store, session_id.clone(), window_width, footer_height))
        .child(
            footer.child(
                view()
                    .w_full()
                    .max_w(move || px(composer_column_width(window_width.get())))
                    .flex_col()
                    .pt(px(6.0))
                    .pb(px(8.0))
                    .child(queue_tray(store, session_id.clone()))
                    .child(
                        composer()
                            .session_key(SharedString::from(session_id))
                            .home(false),
                    ),
            ),
        )
}
