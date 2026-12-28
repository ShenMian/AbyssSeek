use nsh_base::button;
use nsh_core::{element::ScrollEvent, prelude::*};

use crate::domain::scroll_nav::ScrollNavItem;
use nsh_core::platform::Locale;
use crate::ui::theme::*;

/// Hover-expanded rail listing the session's user turns (web ScrollNav).
///
/// Collapsed it is a 34px strip of ticks at the right edge; expanded it is a
/// 240px card. Titles and branch badges only paint while expanded.
pub fn scroll_nav(
    locale: Locale,
    items: Memo<Vec<ScrollNavItem>>,
    active_id: Memo<Option<String>>,
    area_size: Signal<(f32, f32)>,
    footer_height: Signal<Points>,
    on_select: impl Fn(ScrollNavItem) + Copy + 'static,
) -> impl IntoElement {
    let expanded = signal(false);
    let nav_ref = element_ref();
    let nav_metrics = signal(None::<ScrollEvent>);
    let positioned = stored(false);
    let terminal = is_terminal();
    let over = stored((false, false));
    let card_bounds = stored(None::<Bounds<Points>>);
    let terminal_row = if terminal {
        nsh_core::element::cell_size().map_or(16.0, |size| size.height.0)
    } else {
        30.0
    };
    let terminal_bridge = if terminal {
        nsh_core::element::cell_size().map_or(8.0, |size| size.width.0) + 48.0
    } else {
        0.0
    };
    let holds = move |pos: Point<Points>| {
        over.with(|state| state.0 || state.1)
            || card_bounds.with(|bounds| {
                bounds.is_some_and(|bounds| {
                    let left = bounds.origin.x.0;
                    let right = bounds.origin.x.0 + bounds.size.width.0 + terminal_bridge;
                    let top = bounds.origin.y.0;
                    let bottom = bounds.origin.y.0 + bounds.size.height.0;
                    pos.x.0 >= left && pos.x.0 <= right && pos.y.0 >= top && pos.y.0 <= bottom
                })
            })
    };
    let close_if_out = move |pos: Point<Points>| {
        if !holds(pos) {
            expanded.set(false);
        }
    };

    let count = computed(move || items.with(Vec::len));
    let active_position = computed(move || {
        let active = active_id.get();
        items.with(|items| {
            items
                .iter()
                .position(|item| Some(item.message_id.as_str()) == active.as_deref())
                .map(|index| index + 1)
        })
    });
    let available_h = computed(move || {
        (area_size.with(|size| size.1) - footer_height.with(|height| height.0)).max(0.0)
    });
    let visible = computed(move || {
        if count.get() < 2 {
            return false;
        }
        if terminal {
            available_h.get() >= 2.0 * terminal_row
        } else {
            area_size.with(|size| size.0) >= 768.0 && available_h.get() >= 150.0
        }
    });

    // Keep the active row inside the rail's own viewport, centered when it
    // falls outside (with a little tolerance, like the web rail).
    effect(move || {
        let Some(active) = active_id.get() else {
            return;
        };
        let Some(index) = items.with(|items| {
            items
                .iter()
                .position(|item| item.message_id == active)
        }) else {
            return;
        };
        if !visible.get() || (terminal && !expanded.get()) {
            return;
        }
        let step = if terminal { terminal_row } else { 30.0 };
        let pad = if terminal { 0.0 } else { 15.0 };
        let tolerance = if terminal { terminal_row } else { 12.0 };
        let outside = match nav_metrics.get_untracked() {
            Some(metrics) if metrics.size.height.0 > 0.0 => {
                let top = pad + index as f32 * step;
                let view_top = metrics.offset.y.0;
                let view_bottom = view_top + metrics.size.height.0;
                top < view_top - tolerance || top + step > view_bottom + tolerance
            }
            _ => true,
        };
        if !outside {
            return;
        }
        let scroll = move || {
            // Place the rail for a freshly opened session without panning
            // down from the top; later follows keep the scroll animation.
            let animate = positioned.replace(true) && motion_allowed();
            nav_ref.scroll_to_index(index as u32, percentage(0.5), px(0.0), animate);
        };
        if nav_ref.node().is_some() {
            scroll();
        } else if terminal {
            // The overlay list mounts with the expanded card after this
            // effect runs; scroll it once the next frame has laid it out.
            spawn(async move {
                next_frame().await;
                if expanded.get_untracked() && nav_ref.node().is_some() {
                    let animate = positioned.replace(true) && motion_allowed();
                    nav_ref.scroll_to_index(index as u32, percentage(0.5), px(0.0), animate);
                }
            });
        }
    });

    if terminal {
        let rail_ref = element_ref();
        return when(move || visible.get(), move || {
            cleanup(move || {
                over.with(|state| *state = (false, false));
                expanded.set(false);
            });
            view()
                .absolute()
                .top_0()
                .bottom(move || Length::from(footer_height.get()))
                .right(px(16.0))
                .w(px(48.0))
                .z_index(6)
                .flex_col()
                .items_center()
                .justify_center()
                .on_mouse_enter(move |_: &MouseEvent| {
                    over.with(|state| state.0 = true);
                    nav_metrics.set(None);
                    expanded.set(true);
                })
                .on_mouse_leave(move |event: &MouseEvent| {
                    over.with(|state| state.0 = false);
                    close_if_out(event.page_position);
                })
                .element_ref(&rail_ref)
                .child(when(move || !expanded.get(), move || {
                    button()
                        .test_id("scroll-nav-toggle")
                        .accessibility_label(nsh_core::t!(
                            "scroll.nav",
                            locale = locale.as_str()
                        ))
                        .on_press(move || {
                            nav_metrics.set(None);
                            expanded.set(true);
                        })
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .px(px(0.0))
                        .py(px(0.0))
                        .rounded(px(0.0))
                        .bg(AdaptiveColor::TRANSPARENT)
                        .hover(|style| style.bg(AdaptiveColor::TRANSPARENT))
                        .focus_visible(focus_ring)
                        .cursor(Cursor::Pointer)
                        .child(
                            text(move || {
                                format!(
                                    "{}/{}",
                                    active_position.get().unwrap_or(0),
                                    count.get()
                                )
                            })
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .font_weight(FontWeight::MEDIUM)
                            .tabular_nums()
                            .text_color(primary),
                        )
                }))
                .child(when(move || expanded.get(), move || {
                    cleanup(move || {
                        over.with(|state| state.1 = false);
                        card_bounds.replace(None);
                    });
                    let card_h = count.get() as f32 * terminal_row;
                    let max_h = (available_h.get() - 2.0 * terminal_row).max(terminal_row);
                    overlay()
                        .anchor(&rail_ref)
                        .placement(Placement::Left)
                        .align(Align::Center)
                        .offset(px(8.0))
                        .margin(px(8.0))
                        .w(px(320.0))
                        .h(px(card_h.min(max_h)))
                        .bg(scroll_nav_card_bg)
                        .on_layout(move |bounds: &Bounds<Points>| {
                            card_bounds.replace(Some(*bounds));
                        })
                        .on_mouse_enter(move |_: &MouseEvent| {
                            over.with(|state| state.1 = true);
                        })
                        .on_mouse_leave(move |event: &MouseEvent| {
                            over.with(|state| state.1 = false);
                            close_if_out(event.page_position);
                        })
                        .on_cancel(move || expanded.set(false))
                        .on_press_outside(move |_: &Point<Points>| expanded.set(false))
                        .flex_col()
                        .overflow_hidden()
                        .child(
                            list(
                                move || items.with(Vec::len),
                                move |at| nav_row(at, items, active_id, expanded, true, on_select),
                            )
                            .key_at(move |index| {
                                items.with(|items| {
                                    items
                                        .get(index)
                                        .map(|item| item.message_id.clone())
                                        .unwrap_or_default()
                                })
                            })
                            .element_ref(&nav_ref)
                            .test_id("scroll-nav-list")
                            .estimated_item_size(px(terminal_row))
                            .content_padding_top(px(0.0))
                            .content_padding_bottom(px(0.0))
                            .scrollbar(false)
                            .on_scroll(move |event: &ScrollEvent| nav_metrics.set(Some(*event)))
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full(),
                        )
                }))
        })
        .into_element();
    }

    let card_h = computed(move || {
        let content = 30.0 + 30.0 * count.get() as f32;
        content.min(300.0).min(available_h.get().max(0.0))
    });
    let card_top = computed(move || ((available_h.get() - card_h.get()) / 2.0).max(0.0));
    let bg_h = computed(move || (available_h.get() - 8.0).clamp(0.0, 292.0));
    let bg_top = computed(move || ((available_h.get() - bg_h.get()) / 2.0).max(0.0));

    when(move || visible.get(), move || {
        view()
            .absolute()
            .top_0()
            .bottom(move || Length::from(footer_height.get()))
            .right(px(16.0))
            .w(px(34.0))
            .z_index(6)
            .role(AccessibilityRole::Group)
            .label(nsh_core::t!("scroll.nav", locale = locale.as_str()))
            .on_mouse_enter(move |_: &MouseEvent| expanded.set(true))
            .on_mouse_leave(move |_: &MouseEvent| expanded.set(false))
            .child(
                view()
                    .absolute()
                    .right_0()
                    .top(move || px(bg_top.get()))
                    .w(px(34.0))
                    .h(move || px(bg_h.get()))
                    .rounded(px(16.0))
                    .bg(scroll_nav_bg)
                    .backdrop_blur(px(5.0)),
            )
            .child(
                view()
                    .absolute()
                    .right_0()
                    .top(move || px(card_top.get()))
                    .w(px(240.0))
                    .h(move || px(card_h.get()))
                    .rounded(px(16.0))
                    .shadow(soft_shadows())
                    .opacity(move || if expanded.get() { 1.0_f32 } else { 0.0_f32 })
                    .pointer_events(PointerEvents::None)
                    .transition_all()
                    .duration(200.0),
            )
            .child(
                view()
                    .absolute()
                    .right_0()
                    .top(move || px(card_top.get()))
                    .w(px(240.0))
                    .h(move || px(card_h.get()))
                    .rounded(px(16.0))
                    .overflow_hidden()
                    .flex_col()
                    .border_1()
                    .border_color(move || {
                        if expanded.get() {
                            border()
                        } else {
                            AdaptiveColor::TRANSPARENT
                        }
                    })
                    .bg(move || {
                        if expanded.get() {
                            scroll_nav_card_bg()
                        } else {
                            AdaptiveColor::TRANSPARENT
                        }
                    })
                    .pointer_events(move || {
                        if expanded.get() {
                            PointerEvents::Auto
                        } else {
                            PointerEvents::None
                        }
                    })
                    .transition_all()
                    .duration(200.0)
                    .child(
                        list(
                            move || items.with(Vec::len),
                            move |at| nav_row(at, items, active_id, expanded, false, on_select),
                        )
                        .key_at(move |index| {
                            items.with(|items| {
                                items
                                    .get(index)
                                    .map(|item| item.message_id.clone())
                                    .unwrap_or_default()
                            })
                        })
                        .element_ref(&nav_ref)
                        .test_id("scroll-nav-list")
                        .estimated_item_size(px(30.0))
                        .content_padding_top(px(15.0))
                        .content_padding_bottom(px(15.0))
                        .scrollbar(false)
                        .on_scroll(move |event: &ScrollEvent| nav_metrics.set(Some(*event)))
                        .flex_1()
                        .min_h(px(0.0))
                        .w_full(),
                    ),
            )
    })
    .into_element()
}

fn nav_row(
    at: Position,
    items: Memo<Vec<ScrollNavItem>>,
    active_id: Memo<Option<String>>,
    expanded: Signal<bool>,
    terminal: bool,
    on_select: impl Fn(ScrollNavItem) + Copy + 'static,
) -> impl IntoElement {
    let item = computed(move || items.with(|items| items.get(at.index()).cloned()));
    let is_active = computed(move || {
        let active = active_id.get();
        item.with(|item| {
            item.as_ref()
                .is_some_and(|item| Some(item.message_id.as_str()) == active.as_deref())
        })
    });
    let title = computed(move || {
        item.with(|item| {
            item.as_ref()
                .map(|item| item.title.clone())
                .unwrap_or_default()
        })
    });
    let badge_text = computed(move || {
        item.with(|item| {
            item.as_ref()
                .map(|item| format!("{}/{}", item.branch_at, item.branches))
                .unwrap_or_default()
        })
    });
    let has_branches =
        computed(move || item.with(|item| item.as_ref().is_some_and(|i| i.branches > 1)));
    let hovered = signal(false);

    if terminal {
        return view()
            .w_full()
            .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
            .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
            .child(
                button()
                    .on_press(move || {
                        if let Some(item) = item.get_untracked() {
                            on_select(item);
                            expanded.set(false);
                        }
                    })
                    .accessibility_label(move || Some(SharedString::from(title.get())))
                    .selected(move || is_active.get())
                    .selected_style(|s| {
                        s.bg(AdaptiveColor::TRANSPARENT)
                            .border_color(AdaptiveColor::TRANSPARENT)
                    })
                    .px(px(0.0))
                    .pl(px(8.0))
                    .pr(px(8.0))
                    .gap_1()
                    .flex_row()
                    .items_center()
                    .h(px(26.0))
                    .w_full()
                    .rounded(px(6.0))
                    .bg(AdaptiveColor::TRANSPARENT)
                    .hover(|s| s.bg(AdaptiveColor::TRANSPARENT))
                    .focus_visible(focus_ring)
                    .cursor(Cursor::Pointer)
                    .child(dynamic(move || {
                        text(move || title.get())
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(13.0))
                            .line_height(px(18.0))
                            .font_weight(if is_active.get() {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(move || {
                                if is_active.get() {
                                    primary()
                                } else if hovered.get() {
                                    fg()
                                } else {
                                    tertiary()
                                }
                            })
                            .number_of_lines(1)
                            .into_element()
                    }))
                    .child(when(move || has_branches.get(), move || {
                        text(move || badge_text.get())
                            .flex_shrink_0()
                            .text_size(px(11.0))
                            .line_height(px(18.0))
                            .font_weight(FontWeight::MEDIUM)
                            .tabular_nums()
                            .text_color(move || {
                                if is_active.get() {
                                    primary()
                                } else {
                                    caption()
                                }
                            })
                    })),
            )
            .into_element();
    }

    view()
        .w_full()
        .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
        .child(
            button()
                .on_press(move || {
                    if let Some(item) = item.get_untracked() {
                        on_select(item);
                    }
                })
                .accessibility_label(move || Some(SharedString::from(title.get())))
                .selected(move || is_active.get())
                .selected_style(|s| {
                    s.bg(AdaptiveColor::TRANSPARENT)
                        .border_color(AdaptiveColor::TRANSPARENT)
                })
                .px(px(0.0))
                .pl(px(24.0))
                .pr(px(8.0))
                .flex_row()
                .items_center()
                .justify_end()
                .h(px(30.0))
                .w_full()
                .rounded(px(8.0))
                .bg(AdaptiveColor::TRANSPARENT)
                .hover(|s| s.bg(AdaptiveColor::TRANSPARENT))
                .focus_visible(focus_ring)
                .cursor(Cursor::Pointer)
                .child(when(move || has_branches.get(), move || {
                    view()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .gap(px(1.0))
                        .mr(px(4.0))
                        .px(px(4.0))
                        .py(px(1.5))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(move || {
                            if is_active.get() {
                                ghost_active_border()
                            } else {
                                border()
                            }
                        })
                        .bg(move || {
                            if is_active.get() {
                                ghost_active_fill()
                            } else if hovered.get() {
                                markdown_citation()
                            } else {
                                markdown_tag()
                            }
                        })
                        .text_color(move || {
                            if is_active.get() {
                                primary()
                            } else if hovered.get() {
                                tertiary()
                            } else {
                                caption()
                            }
                        })
                        .opacity(move || if expanded.get() { 1.0_f32 } else { 0.0_f32 })
                        .transition_opacity()
                        .duration(100.0)
                        .child(
                            text(move || badge_text.get())
                                .text_size(px(9.0))
                                .line_height(px(10.0))
                                .font_weight(FontWeight::MEDIUM)
                                .tabular_nums(),
                        )
                }))
                .child(dynamic(move || {
                    text(move || title.get())
                        .flex_shrink(1.0)
                        .min_w(px(0.0))
                        .mr(px(12.0))
                        .text_size(px(13.0))
                        .line_height(px(20.0))
                        .font_weight(if is_active.get() {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(move || {
                            if is_active.get() {
                                primary()
                            } else if hovered.get() {
                                fg()
                            } else {
                                tertiary()
                            }
                        })
                        .opacity(move || if expanded.get() { 1.0_f32 } else { 0.0_f32 })
                        .transition_opacity()
                        .duration(100.0)
                        .number_of_lines(1)
                        .into_element()
                }))
                .child(
                    view()
                        .w(px(16.0))
                        .h(px(20.0))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .child(
                            view()
                                .rounded(px(4.0))
                                .bg(move || {
                                    if is_active.get() {
                                        primary()
                                    } else if hovered.get() {
                                        fg()
                                    } else {
                                        border_strong()
                                    }
                                })
                                .w(move || px(if is_active.get() { 12.0 } else { 8.0 }))
                                .h(move || px(if is_active.get() { 3.0 } else { 2.0 }))
                                .transition_all()
                                .duration(200.0),
                        ),
                ),
        )
        .into_element()
}
