use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use nsh_core::prelude::*;

mod assistant;
mod blocks;
mod preview;
mod user;

pub use preview::preview_overlay;

use assistant::assistant_row;
use user::user_row;
use crate::app::layout::is_mobile;
use crate::app::store::{AppStore, ToastKind};
use crate::domain::scroll_nav::{ScrollNavItem, active_nav_index, scroll_nav_items};
use crate::domain::settings::NavStyle;
use crate::domain::tree_nav::tree_nav_from_session;
use crate::domain::types::Message;
use crate::features::scroll_nav::scroll_nav;
use crate::features::tree_nav::tree_nav;
use crate::ui::{self, IconName, SCROLLBAR_GUTTER, theme::*};

pub(super) const THINKING_PREVIEW_MAX_HEIGHT: f32 = 130.0;

/// Ease-out time constant of the frame-synced auto-scroll follow.
const FOLLOW_EASE_SECS: f32 = 0.11;

pub(super) fn action_button_size() -> ui::ButtonSize {
    if is_mobile() {
        ui::ButtonSize::Md
    } else {
        ui::ButtonSize::Xs
    }
}

pub fn message_list(
    store: AppStore,
    session_id: String,
    window_width: Signal<f32>,
    footer_height: Signal<Points>,
) -> impl IntoElement {
    let sid = session_id.clone();
    let list_key = session_id.clone();
    let visible = computed(move || {
        let _ = store.branch_revision.get();
        store.visible_message_ids(&sid)
    });
    let sid_nav = session_id.clone();
    let nav_items = computed(move || {
        let _ = store.branch_revision.get();
        store
            .session_by_id_untracked(&sid_nav)
            .map(|session| scroll_nav_items(&session))
            .unwrap_or_default()
    });
    let sid_tree = session_id.clone();
    let tree_nav_model = computed(move || {
        let _ = store.branch_revision.get();
        store
            .session_by_id_untracked(&sid_tree)
            .map(|session| tree_nav_from_session(&session))
            .unwrap_or_default()
    });
    let last_message_id = computed(move || {
        visible.with(|messages| {
            messages
                .last()
                .cloned()
                .unwrap_or_default()
        })
    });
    let sid_last_live = session_id.clone();
    let last_live = computed(move || {
        let id = last_message_id.get();
        !id.is_empty() && store.message_is_live(&sid_last_live, &id)
    });
    let sid_watch = session_id.clone();
    effect(move || {
        let _ = last_message_id.get();
        store.close_search_panel();
    });
    let mobile = is_mobile();
    let list_ref = element_ref();
    let answer_metrics = signal((0.0_f32, 0.0_f32));
    let content_height = signal(0.0_f32);
    // Keeps the old content height while the thinking preview folds, so
    // the shorter content does not clamp the view upward.
    let hold_padding = signal(0.0_f32);
    let hold_total = signal(0.0_f32);
    let anchored_id = signal(None::<String>);
    let tracking_live = signal(false);
    let reply_live = signal(false);
    let detached = signal(false);
    let anim_offset = Rc::new(Cell::new(0.0_f32));
    let locale = store.locale();
    let scroll_metrics = signal(None::<nsh_core::element::ScrollEvent>);
    let area_size = signal((0.0_f32, 0.0_f32));
    let viewable_rows = signal(None::<(usize, usize)>);
    let clicked_target = signal(None::<String>);
    let tree_scroll_target = signal(None::<String>);
    let focus_applied = signal(None::<u64>);
    let focus_session_id = session_id.clone();
    let scroll_progress = computed(move || {
        scroll_metrics.with(|metrics| match metrics {
            Some(event) => {
                let range = event.content_size.height.0 - event.size.height.0;
                if range <= 1.0 {
                    1.0
                } else {
                    (event.offset.y.0 / range).clamp(0.0, 1.0)
                }
            }
            None => 1.0,
        })
    });
    let spy_active = computed(move || {
        let items = nav_items.get();
        let index = active_nav_index(&items, viewable_rows.get(), scroll_progress.get())?;
        items.get(index).map(|item| item.message_id.clone())
    });
    // A clicked row stays highlighted until the scroll-spy reaches it (or
    // the user scrolls themselves), so the jump does not flicker through
    // the turns it passes.
    let nav_active_id = computed(move || {
        if let Some(clicked) = clicked_target.get()
            && nav_items.with(|items| {
                items.iter().any(|item| item.message_id == clicked)
            })
        {
            return Some(clicked);
        }
        spy_active.get()
    });
    effect(move || {
        let active = spy_active.get();
        if let Some(clicked) = clicked_target.get()
            && active.as_deref() == Some(clicked.as_str())
        {
            clicked_target.set(None);
        }
    });
    let on_nav_select = move |item: ScrollNavItem| {
        clicked_target.set(Some(item.message_id.clone()));
        detached.set(true);
        list_ref.scroll_to_index(
            item.message_index as u32,
            percentage(0.0),
            px(0.0),
            motion_allowed(),
        );
    };
    let tree_session_id = stored(session_id.clone());
    let on_tree_select = move |message_id: String| {
        if !store.reveal_message(&tree_session_id.get(), &message_id) {
            return;
        }
        clicked_target.set(Some(message_id.clone()));
        detached.set(true);
        tree_scroll_target.set(Some(message_id));
    };
    // The floating back-to-bottom button shows while the viewport sits
    // more than the list's follow-end threshold above the tail.
    let away_from_bottom = computed(move || {
        scroll_metrics.with(|metrics| {
            metrics.is_some_and(|event| {
                event.content_size.height.0 - event.offset.y.0 - event.size.height.0 > 40.0
            })
        })
    });
    // A scroll upward is the user's (a wheel, a drag, the scrollbar): the
    // live reply stops being followed, as its wheel and drag listeners do.
    watch_scroll(move || list_ref.node(), move |event: &ScrollEvent| {
        let moved_up = scroll_metrics.with(|last| {
            last.is_some_and(|last| event.offset.y.0 < last.offset.y.0 - 0.5)
        });
        scroll_metrics.set(Some(*event));
        // A clamp back to the end (the content shrank under the viewport,
        // e.g. the thinking preview collapsing as the answer starts) moves
        // the offset up without the user scrolling; so does our follower.
        let at_end = event.offset.y.0
            >= event.content_size.height.0 - event.size.height.0 - 1.0;
        let self_moving = tracking_live.get_untracked();
        let live = last_message_id.with_untracked(|id| {
            !id.is_empty() && store.message_is_live(&sid_watch, id)
        });
        if moved_up && !at_end && !self_moving && live {
            detached.set(true);
            clicked_target.set(None);
        }
    });
    let anim_for_anchor = Rc::clone(&anim_offset);
    effect(move || {
        let id = last_message_id.get();
        if id.is_empty() {
            return;
        }
        let live = last_live.get();
        if anchored_id.get_untracked().as_deref() != Some(id.as_str()) {
            anchored_id.set(Some(id));
            detached.set(false);
            answer_metrics.set((0.0, 0.0));
            hold_padding.set(0.0);
            hold_total.set(0.0);
            tracking_live.set(live);
            if live {
                let current = scroll_metrics
                    .get_untracked()
                    .map_or_else(|| anim_for_anchor.get(), |event| event.offset.y.0);
                anim_for_anchor.set(current);
            }
        }
        reply_live.set(live);
    });
    effect(move || {
        let Some(target) = tree_scroll_target.get() else {
            return;
        };
        let Some(index) = visible.with(|messages| {
            messages.iter().position(|message| message == &target)
        }) else {
            return;
        };
        tree_scroll_target.set(None);
        detached.set(true);
        let list = list_ref;
        after_answer(move || {
            if list.node().is_some() {
                list.scroll_to_index(index as u32, percentage(0.0), px(0.0), motion_allowed());
            }
        });
    });
    effect(move || {
        let Some(focus) = store.message_focus.get() else {
            return;
        };
        if focus.session_id != focus_session_id {
            return;
        }
        let index = visible.with(|messages| {
            messages
                .iter()
                .position(|message| message == &focus.message_id)
        });
        let Some(index) = index else {
            return;
        };
        if focus_applied.get_untracked() == Some(focus.nonce) {
            return;
        }
        focus_applied.set(Some(focus.nonce));
        detached.set(true);
        clicked_target.set(None);
        let list = list_ref;
        let nonce = focus.nonce;
        spawn(async move {
            next_frame().await;
            if focus_applied.get_untracked() == Some(nonce) && list.node().is_some() {
                list.scroll_to_index(
                    index as u32,
                    percentage(0.35),
                    px(0.0),
                    motion_allowed(),
                );
            }
        });
    });
    effect(move || {
        if !tracking_live.get() || detached.get() {
            return;
        }
        let anim = Rc::clone(&anim_offset);
        let list = list_ref;
        let task = spawn(async move {
            let mut last: Option<Instant> = None;
            loop {
                let frame = next_frame().await;
                let dt = last.map_or(1.0 / 60.0, |last| {
                    frame
                        .saturating_duration_since(last)
                        .as_secs_f32()
                        .clamp(0.001, 0.1)
                });
                last = Some(frame);
                if !tracking_live.get_untracked() || detached.get_untracked() {
                    break;
                }
                if hold_padding.get_untracked() > 0.0 {
                    if !reply_live.get_untracked() {
                        tracking_live.set(false);
                        break;
                    }
                    continue;
                }
                let (lead, row_height) = answer_metrics.get_untracked();
                let content = content_height.get_untracked();
                let viewport = area_size.get_untracked().1;
                let padding = footer_height.get_untracked().0 + 24.0;
                if content <= 0.0 || viewport <= 0.0 {
                    continue;
                }
                let max_offset = (content - viewport).max(0.0);
                let target = if row_height > 0.0 {
                    (content - row_height - padding + lead).clamp(0.0, max_offset)
                } else {
                    max_offset
                };
                let current = anim.get();
                let diff = target - current;
                if diff.abs() < 0.25 {
                    if !reply_live.get_untracked() {
                        anim.set(target);
                        if list.node().is_some() {
                            list.scroll_to_offset(px(target), false);
                        }
                        tracking_live.set(false);
                        break;
                    }
                    continue;
                }
                let alpha = if motion_allowed() {
                    1.0 - (-dt / FOLLOW_EASE_SECS).exp()
                } else {
                    1.0
                };
                let next = current + diff * alpha;
                let next = if (target - next).abs() < 0.25 {
                    target
                } else {
                    next
                };
                anim.set(next);
                if list.node().is_some() {
                    list.scroll_to_offset(px(next), false);
                }
            }
        });
        cleanup(move || task.cancel());
    });
    view()
        .relative()
        .flex_1()
        .w_full()
        .on_layout(move |bounds: &Bounds<Points>| {
            let size = (bounds.size.width.0, bounds.size.height.0);
            if area_size.get_untracked() != size {
                area_size.set(size);
            }
        })
        .child(
            list(
                move || visible.with(Vec::len),
                move |at| {
                    message_cell(
                        store,
                        session_id.clone(),
                        at,
                        visible,
                        window_width,
                        ScrollFollow {
                            answer_metrics,
                            content_height,
                            hold_padding,
                            hold_total,
                        },
                    )
                },
            )
            .key_at(move |index| {
                visible.with(|messages| {
                    messages
                        .get(index)
                        .cloned()
                        .unwrap_or_default()
                })
            })
            .element_ref(&list_ref)
            // A fresh list state per session: without the key, the replaced
            // list inherits the previous session's scroll state and opens
            // at the top instead of the end.
            .key(SharedString::from(list_key))
            .test_id("message-list")
            .on_wheel(move |_: &WheelEvent| {
                detached.set(true);
                clicked_target.set(None);
            })
            .on_scroll_drag_start(move |_: &Point<Points>| {
                detached.set(true);
                clicked_target.set(None);
            })
            .keyboard_dismiss_mode(if mobile {
                KeyboardDismissMode::OnDrag
            } else {
                KeyboardDismissMode::None
            })
            .on_viewable_items_change(move |rows: &nsh_core::element::ViewableItems| {
                viewable_rows.set(rows.viewable);
            })
            .on_content_size_change(move |size: &Size<Points>| {
                let height = size.height.0;
                content_height.set(height);
                let hold = hold_padding.get_untracked();
                if hold > 0.0 {
                    // Let the answer grow into the held height.
                    let excess = height - hold_total.get_untracked();
                    if excess > 0.0 {
                        hold_padding.set((hold - excess).max(0.0));
                    }
                }
            })
            .estimated_item_size(px(140.0))
            .alignment(ListAlignment::Top)
            .initial_scroll_at_end()
            // The footer's height settles after the first layout, growing
            // the content below: stay at the end while it does.
            .follow_end(px(1.0))
            // The scrollbar's gutter, reserved on both edges so the
            // centered column keeps its center whether the bar shows.
            .content_padding_x(if mobile { px(0.0) } else { px(SCROLLBAR_GUTTER) })
            .content_padding_bottom(move || {
                footer_height.get() + px(24.0) + px(hold_padding.get())
            })
            .flex_1()
            .w_full(),
        )
        .child(when(
            move || {
                !mobile
                    && store.settings.with(|settings| settings.nav_style == NavStyle::ScrollRail)
            },
            move || scroll_nav(
                store.locale(),
                nav_items,
                nav_active_id,
                area_size,
                footer_height,
                on_nav_select,
            ),
        ))
        .child(when(
            move || {
                !mobile && store.settings.with(|settings| settings.nav_style == NavStyle::Tree)
            },
            move || {
                tree_nav(
                    store.locale(),
                    tree_nav_model,
                    nav_active_id,
                    area_size,
                    footer_height,
                    on_tree_select,
                )
            },
        ))
        .child(when(
            move || away_from_bottom.get(),
            move || {
                view()
                    .absolute()
                    // Right-aligned with the composer column, which the
                    // footer centers in the width left by its 12+16+4
                    // horizontal reserve, so the button clears the text.
                    .right(move || {
                        let area_w = area_size.get().0;
                        let column_w =
                            crate::features::chat::composer_column_width(window_width.get())
                                .min((area_w - 32.0).max(0.0));
                        Length::from(px(((area_w - column_w) / 2.0).max(0.0)))
                    })
                    .bottom(move || Length::from(footer_height.get() + px(12.0)))
                    .w(px(34.0))
                    .z_index(6)
                    .test_id("scroll-to-bottom-button")
                    .child(
                        ui::icon_btn()
                            .icon(IconName::ChevronDownOutline20)
                            .icon_size(20.0)
                            .label(nsh_core::t!("scroll.to.bottom", locale = locale.as_str()))
                            .tooltip(false)
                            .variant(ui::ButtonVariant::Floating)
                            .size(ui::ButtonSize::Md)
                            .on_press(move || {
                                detached.set(false);
                                clicked_target.set(None);
                                list_ref.scroll_to_end(motion_allowed());
                            }),
                    )
            },
        ))
}

#[derive(Clone, Copy)]
pub(super) struct ScrollFollow {
    pub(super) answer_metrics: Signal<(f32, f32)>,
    pub(super) content_height: Signal<f32>,
    pub(super) hold_padding: Signal<f32>,
    pub(super) hold_total: Signal<f32>,
}

fn message_cell(
    store: AppStore,
    session_id: String,
    at: Position,
    visible: Memo<Vec<String>>,
    window_width: Signal<f32>,
    follow: ScrollFollow,
) -> impl IntoElement {
    let sid_cell = session_id.clone();
    let cell_id = computed(move || {
        visible.with(|ids| ids.get(at.index()).cloned().unwrap_or_default())
    });
    let message = computed(move || {
        let id = cell_id.get();
        if id.is_empty() {
            None
        } else {
            store.message_by_id(&sid_cell, &id)
        }
    });
    let is_user = computed(move || matches!(message.get(), Some(Message::User(_))));
    let mobile = is_mobile();
    let sid_user = session_id.clone();
    let sid_highlight = session_id.clone();
    let highlighted = computed(move || {
        let message_id = message.with(|message| {
            message
                .as_ref()
                .map(|message| message.id().to_owned())
                .unwrap_or_default()
        });
        store.message_focus.with(|focus| {
            focus.as_ref().is_some_and(|focus| {
                focus.session_id == sid_highlight && focus.message_id == message_id
            })
        })
    });
    view().w_full().items_center().child(
        view()
            .w_full()
            .max_w(move || {
                if window_width.get() <= 1023.0 {
                    px(712.0)
                } else {
                    px(840.0)
                }
            })
            .px(move || {
                if mobile {
                    px(16.0)
                } else if window_width.get() <= 1023.0 {
                    px(36.0)
                } else {
                    px(44.0)
                }
            })
            .pt(move || {
                if at.index() == 0 && is_user.get() {
                    if mobile { px(8.0) } else { px(34.0) }
                } else {
                    px(0.0)
                }
            })
            .relative()
            .rounded(px(16.0))
            .bg(move || {
                if highlighted.get() {
                    ghost_active_fill()
                } else {
                    AdaptiveColor::TRANSPARENT
                }
            })
            .transition_colors()
            .duration(MOTION_INSTANT_MS)
            .ease_bezier(0.4, 0.0, 0.2, 1.0)
            .child(when(move || highlighted.get(), || {
                view()
                    .test_id("search-target-highlight")
                    .absolute()
                    .inset(px(0.0))
                    .rounded(px(16.0))
                    .inset_ring(px(1.0))
                    .inset_ring_color(move || primary().opacity(0.35))
                    .pointer_events(PointerEvents::None)
            }))
            .child(
                when(move || is_user.get(), move || {
                    user_row(store, sid_user.clone(), message, visible)
                })
                .otherwise(move || {
                    assistant_row(store, session_id.clone(), message, visible, follow)
                }),
            ),
    )
}

pub(super) fn message_id_of(message: Memo<Option<Message>>) -> impl Fn() -> String + Copy + 'static {
    move || {
        message.with(|message| {
            message
                .as_ref()
                .map(|message| message.id().to_owned())
                .unwrap_or_default()
        })
    }
}

pub(super) fn copy_button(
    store: AppStore,
    text: impl Fn() -> String + Copy + 'static,
) -> impl IntoElement {
    let copied = signal(false);
    let locale = store.locale();
    dynamic(move || {
        let is_copied = copied.get();
        ui::icon_btn()
            .icon(if is_copied {
                IconName::CheckOutline16
            } else {
                IconName::CopyOutline16
            })
            .label(nsh_core::t!("copy", locale = locale.as_str()))
            .tooltip_placement(Placement::Bottom)
            .variant(ui::ButtonVariant::Ghost)
            .size(action_button_size())
            .on_press(move || {
                if copied.get_untracked() {
                    return;
                }
                let value = text();
                if value.is_empty() {
                    return;
                }
                spawn(async move {
                    match set_clipboard_text(value).await {
                        ClipboardWrite::Written | ClipboardWrite::Requested => {
                            copied.set(true);
                            timer(Duration::from_millis(1000)).await;
                            copied.set(false);
                        }
                        ClipboardWrite::Failed => {
                            let locale = store.locale();
                            store.show_toast(nsh_core::t!("copy.failed", locale = locale.as_str()), ToastKind::Error);
                        }
                    }
                });
            })
            .into_element()
    })
}

pub(super) fn branch_bar(
    store: AppStore,
    session_id: String,
    versions: Memo<(Vec<String>, usize)>,
    busy: Memo<bool>,
) -> impl IntoElement {
    let has_versions = computed(move || versions.with(|(ids, _)| ids.len() > 1));
    let locale = store.locale();
    when(move || has_versions.get(), move || {
        let sid_prev = session_id.clone();
        let sid_next = session_id.clone();
        view()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .h(px(28.0))
            .role(AccessibilityRole::Group)
            .label(nsh_core::t!("message.versions", locale = locale.as_str()))
            .child(
                ui::icon_btn()
                    .icon(IconName::ChevronRightOutline14)
                    .icon_size(14.0)
                    .rotation(180.0)
                    .label(nsh_core::t!("previous.version", locale = locale.as_str()))
                    .variant(ui::ButtonVariant::Ghost)
                    .size(ui::ButtonSize::Xs)
                    .disabled(move || {
                        busy.get() || versions.with(|(_, index)| *index == 0)
                    })
                    .on_press(move || {
                        let target = versions.with(|(ids, index)| {
                            index.checked_sub(1).and_then(|i| ids.get(i).cloned())
                        });
                        if let Some(target) = target {
                            store.close_search_panel();
                            store.select_message_version(&sid_prev, &target);
                        }
                    }),
            )
            .child(
                text(move || {
                    let (ids, index) = versions.get();
                    if ids.is_empty() {
                        String::new()
                    } else {
                        format!("{} / {}", index + 1, ids.len())
                    }
                })
                .text_size(px(15.0))
                .line_height(px(18.0))
                .font_weight(FontWeight::MEDIUM)
                .tabular_nums()
                .text_color(move || if busy.get() { caption() } else { tertiary() }),
            )
            .child(
                ui::icon_btn()
                    .icon(IconName::ChevronRightOutline14)
                    .icon_size(14.0)
                    .label(nsh_core::t!("next.version", locale = locale.as_str()))
                    .variant(ui::ButtonVariant::Ghost)
                    .size(ui::ButtonSize::Xs)
                    .disabled(move || {
                        busy.get() || versions.with(|(ids, index)| *index + 1 >= ids.len())
                    })
                    .on_press(move || {
                        let target = versions.with(|(ids, index)| ids.get(index + 1).cloned());
                        if let Some(target) = target {
                            store.close_search_panel();
                            store.select_message_version(&sid_next, &target);
                        }
                    }),
            )
    })
}

// ---------------------------------------------------------------------------
// User messages
// ---------------------------------------------------------------------------


#[cfg(test)]
mod tests {
    use super::assistant::{limit_code_highlighting, step_key};
    use super::blocks::code_language_label;
    use crate::domain::view::{Step, ToolStatus};
    use crate::domain::view::{
        FindStep, OpenStep, PreambleStep, SearchStep, ThinkingStep,
    };

    #[test]
    fn limits_code_highlighting_for_large_markdown() {
        assert!(!limit_code_highlighting("plain text"));
        assert!(!limit_code_highlighting(&"a".repeat(24 * 1024)));
        assert!(limit_code_highlighting(&"a".repeat(24 * 1024 + 1)));
        let fences = "```rust\nx\n```\n".repeat(12);
        assert!(!limit_code_highlighting(&fences));
        let too_many_fences = "```rust\nx\n```\n".repeat(13);
        assert!(limit_code_highlighting(&too_many_fences));
    }

    #[test]
    fn labels_code_blocks_and_step_keys() {
        assert_eq!(code_language_label(Some("rust")), "rust");
        assert_eq!(code_language_label(Some("  rust \n")), "rust");
        assert_eq!(code_language_label(Some("")), "text");
        assert_eq!(code_language_label(Some("   ")), "text");
        assert_eq!(code_language_label(None), "text");

        assert_eq!(
            step_key(&Step::Search(SearchStep {
                key: "search-1".into(),
                kind: crate::domain::types::ServerToolKind::Search,
                queries: Vec::new(),
                results: Vec::new(),
                status: ToolStatus::Done,
            })),
            "search:search-1"
        );
        assert_eq!(
            step_key(&Step::Open(OpenStep { pages: Vec::new() })),
            "open"
        );
        assert_eq!(
            step_key(&Step::Find(FindStep {
                patterns: Vec::new()
            })),
            "find"
        );
        assert_eq!(
            step_key(&Step::ReadLink(crate::domain::view::ReadLinkStep {
                links: Vec::new()
            })),
            "read"
        );
        assert_eq!(
            step_key(&Step::Thinking(ThinkingStep {
                key: "thinking-2".into(),
                blocks: Vec::new(),
            })),
            "thinking:thinking-2"
        );
        assert_eq!(
            step_key(&Step::Text(PreambleStep {
                key: "text-3".into(),
                markdown: "hi".into(),
            })),
            "text:text-3"
        );
    }
}


