use std::time::Duration;

use nsh_base::{MenuEvent, button, menu};
use nsh_core::{Color, LayoutAnimation, LayoutCurve, LayoutTransition, prelude::*};


use crate::app::layout::{drawer_swipe_activation, is_mobile, sidebar_width};
use crate::app::store::{AppStore, SettingsSection};
use crate::domain::session_groups::{PINNED_GROUP_KEY, group_sessions};
use nsh_core::platform::Locale;
use crate::domain::types::{SessionSummary, now_ms};
use crate::features::history_search;
use crate::ui::{self, IconName, theme::*};

const DRAWER_OPEN_FRACTION: f32 = 0.35;
const DRAWER_CLOSE_FRACTION: f32 = 0.25;
const DRAWER_FLICK_VELOCITY: f32 = 500.0;
const DRAWER_SETTLE_MS: f32 = 200.0;

/// Native translation shared by the mobile frame's opening pan and the
/// drawer's closing pan, so the drawer and scrim follow the finger.
#[derive(Clone, Copy)]
pub struct DrawerMotion {
    x: AnimatedValue,
    width: f32,
    generation: Stored<u64>,
    dragging: Stored<bool>,
}

impl DrawerMotion {
    pub fn new() -> Self {
        let width = sidebar_width();
        Self {
            x: animated_value(-width),
            width,
            generation: stored(0),
            dragging: stored(false),
        }
    }

    pub fn pan_value(&self) -> AnimatedValue {
        self.x
    }

    pub fn translation(&self) -> AnimatedNode {
        let width = self.width;
        self.x.interpolate(&[-width, 0.0], &[-width, 0.0])
    }

    pub fn scrim_opacity(&self) -> AnimatedNode {
        let width = self.width;
        self.x.interpolate(&[-width, 0.0], &[0.0, 1.0])
    }

    fn next_generation(&self) -> u64 {
        self.generation.with(|generation| {
            *generation = generation.wrapping_add(1);
            *generation
        })
    }

    pub fn open(&self) {
        if self.dragging.get() {
            return;
        }
        self.next_generation();
        if reduce_motion() {
            self.x.set(0.0);
        } else {
            self.x.timing(0.0, DRAWER_SETTLE_MS, Easing::EaseInOut);
        }
    }

    pub fn reset_closed(&self) {
        self.dragging.replace(false);
        self.next_generation();
        self.x.set(-self.width);
    }

    pub fn start_open_drag(&self, store: AppStore) {
        if store.drawer_open.with(|open| *open) {
            return;
        }
        self.next_generation();
        self.x.set(-self.width);
        self.dragging.replace(true);
        store.open_drawer();
    }

    pub fn end_open_drag(&self, event: &PanEvent, store: AppStore) {
        if !self.dragging.replace(false) {
            return;
        }
        let width = self.width;
        let x = event.value_x.unwrap_or(-width + event.translation.x.0);
        let progress = ((x + width) / width).clamp(0.0, 1.0);
        let open = !event.cancelled
            && (progress >= DRAWER_OPEN_FRACTION
                || (event.translation.x.0 > 0.0 && event.velocity_x >= DRAWER_FLICK_VELOCITY));
        if open {
            self.animate_to(0.0, Easing::EaseInOut, None);
        } else {
            self.animate_to(-width, Easing::EaseInOut, Some(store));
        }
    }

    pub fn close(&self, store: AppStore) {
        if self.dragging.get() {
            return;
        }
        self.animate_to(-self.width, Easing::EaseInOut, Some(store));
    }

    pub fn start_close_drag(&self) {
        self.next_generation();
        self.dragging.replace(true);
    }

    pub fn end_close_drag(&self, event: &PanEvent, store: AppStore) {
        if !self.dragging.replace(false) {
            return;
        }
        let width = self.width;
        let x = event.value_x.unwrap_or(event.translation.x.0);
        let progress = ((x + width) / width).clamp(0.0, 1.0);
        let closed = !event.cancelled
            && (progress <= 1.0 - DRAWER_CLOSE_FRACTION
                || (event.translation.x.0 < 0.0 && event.velocity_x <= -DRAWER_FLICK_VELOCITY));
        if closed {
            self.animate_to(-width, Easing::EaseInOut, Some(store));
        } else {
            self.animate_to(0.0, Easing::EaseInOut, None);
        }
    }

    fn animate_to(&self, target: f32, easing: Easing, close: Option<AppStore>) {
        let generation = self.next_generation();
        if reduce_motion() {
            self.x.set(target);
            if let Some(store) = close {
                store.close_drawer();
            }
            return;
        }
        let end = self.x.timing(target, DRAWER_SETTLE_MS, easing);
        let motion = *self;
        spawn(async move {
            end.await;
            if motion.generation.with(|current| *current) == generation {
                motion.x.set(target);
                if let Some(store) = close {
                    store.close_drawer();
                }
            }
        });
    }
}

#[derive(Clone, PartialEq)]
enum SidebarRow {
    Header { key: String, label: String },
    Divider { key: String },
    Session { summary: SessionSummary },
}

fn sidebar_rows(store: AppStore, now: i64, locale: Locale) -> Vec<SidebarRow> {
    let mut rows = Vec::new();
    let mut groups = store
        .sessions
        .with(|sessions| group_sessions(sessions, now, locale))
        .into_iter()
        .peekable();
    while let Some(group) = groups.next() {
        let pinned = group.key == PINNED_GROUP_KEY;
        rows.push(SidebarRow::Header {
            key: format!("header:{}:{}", group.key, group.label),
            label: group.label,
        });
        for session in group.sessions {
            rows.push(SidebarRow::Session { summary: session });
        }
        if pinned && groups.peek().is_some() {
            rows.push(SidebarRow::Divider {
                key: "divider:pinned".to_owned(),
            });
        }
    }
    rows
}

fn animate_sidebar_toggle() {
    if !motion_allowed() {
        return;
    }
    animate_layout(LayoutAnimation {
        create: Some(LayoutTransition::new(LayoutCurve::EaseOut, 160.0)),
        update: Some(LayoutTransition::new(LayoutCurve::EaseInEaseOut, 200.0)),
        delete: Some(LayoutTransition::new(LayoutCurve::EaseOut, 160.0)),
    });
}


/// The gutter the scrollbar rides in, 2px inside the sidebar's right
/// border, and the room rows keep from it.
const SIDEBAR_SCROLLBAR_GUTTER: f32 = 10.0;
const SIDEBAR_ROW_RESERVE: f32 = 14.0;

pub fn sidebar(store: AppStore) -> impl IntoElement {
    let now = signal(now_ms());
    set_interval(Duration::from_secs(60), move || now.set(now_ms()));
    let rows = computed(move || {
        let locale = store.locale();
        let now = now.get();
        store
            .sessions
            .with(|_| sidebar_rows(store, now, locale))
    });
    let search_active = computed(move || history_search::is_active(store));
    let locale = store.locale();
    let width = sidebar_width();
    view()
        .w(px(width))
        .h_full()
        .flex_shrink_0()
        .flex_col()
        .px(px(12.0))
        .pt(move || px(if is_mobile() { safe_area().top.0 + 6.0 } else { 6.0 }))
        .pb(move || px(if is_mobile() { safe_area().bottom.0 } else { 0.0 }))
        .bg(sidebar_bg)
        .border_r_1()
        .border_color(sidebar_border)
        .child(
            view()
                .h(px(48.0))
                .flex_row()
                .items_center()
                .gap_2()
                .pl(px(4.0))
                .pr(px(0.0))
                .mb(px(16.0))
                .window_drag(true)
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex_row()
                        .items_center()
                        .pl(px(4.0))
                        .child(ui::logo(nsh_core::t!("app.name", locale = locale.as_str()))),
                )
                .child(
                    ui::icon_btn()
                        .icon(IconName::PanelLeftOutline16)
                        .label(nsh_core::t!("collapse.siderbar.button", locale = locale.as_str()))
                        .tooltip_placement(Placement::Bottom)
                        .variant(ui::ButtonVariant::Ghost)
                        .size(ui::ButtonSize::Md)
                        .on_press(move || {
                            animate_sidebar_toggle();
                            store.set_sider_collapsed(true);
                        }),
                ),
        )
        .child(
            view()
                .w_full()
                .flex_shrink_0()
                .mb(px(if is_terminal() { 16.0 } else { 12.0 }))
                .child(history_search::search_bar(store)),
        )
        .child(
            button()
                .on_press(move || store.new_chat())
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .h(px(40.0))
                .w_full()
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(AdaptiveColor::TRANSPARENT)
                .bg(move || control_fill(custom("elevated")))
                .text_color(move || if is_terminal() { link() } else { fg() })
                .shadow(new_chat_shadows())
                .hover(|s| {
                    s.shadow(new_chat_hover_shadows())
                        .dark(|s| s.shadow(new_chat_dark_shadows()))
                })
                .dark(|s| s.border_none().shadow(new_chat_dark_shadows()))
                .focus_visible(focus_ring)
                .transition_shadow()
                .duration(300.0)
                .ease_bezier(0.25, 0.1, 0.25, 1.0)
                .child(ui::icon(IconName::NewChatIcon).size(px(16.0)))
                .child(
                    text(nsh_core::t!("new.chat", locale = locale.as_str()))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .font_weight(if is_terminal() { FontWeight::BOLD } else { FontWeight::MEDIUM }),
                ),
        )
        .child(
            view().relative().flex_1().min_h(px(0.0)).mt(px(24.0)).mr(px(-SIDEBAR_SCROLLBAR_GUTTER)).test_id("sidebar-list").child(
                dynamic(move || {
                    if search_active.get() {
                        return history_search::results_content(store).into_element();
                    }
                    let header_indices = rows.with(|rows| {
                        rows.iter()
                            .enumerate()
                            .filter_map(|(index, row)| {
                                matches!(row, SidebarRow::Header { .. }).then_some(index)
                            })
                            .collect::<Vec<_>>()
                    });
                    list(
                        move || rows.with(Vec::len),
                        move |at| sidebar_row(store, at, rows),
                    )
                    .keys(move || {
                        rows.with(|rows| {
                            rows.iter()
                                .map(|row| match row {
                                    SidebarRow::Header { key, .. } => key.clone(),
                                    SidebarRow::Divider { key } => key.clone(),
                                    SidebarRow::Session { summary } => format!("session:{}", summary.id),
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .sticky_header_indices(header_indices)
                    .sticky_header_offset(px(0.0))
                    .content_padding_top(px(4.0))
                    .estimated_item_size(px(40.0))
                    .flex_1()
                    .into_element()
                }),
            ),
        )
        .child(
            view().h(px(64.0)).flex_shrink_0().justify_end().pb(px(12.0)).child(
                button()
                    .on_press(move || store.open_settings(SettingsSection::General))
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .h(px(44.0))
                    .pl(px(6.0))
                    .pr(px(2.0))
                    .w_full()
                    .rounded(px(12.0))
                    .hover(|s| s.bg(sidebar_hover))
                    .focus_visible(focus_ring_inset)
                    .transition_colors()
                    .duration(MOTION_INSTANT_MS)
                    .ease_bezier(0.4, 0.0, 0.2, 1.0)
                    .child(
                        view()
                            .size(px(32.0))
                            .items_center()
                            .justify_center()
                            .child(
                                ui::icon(IconName::SettingsOutline16)
                                    .size(px(16.0))
                                    .text_color(sidebar_fg),
                            ),
                    )
                    .child(
                        text(nsh_core::t!("settings", locale = locale.as_str()))
                            .text_size(px(14.0))
                            .line_height(px(22.0))
                            .text_color(sidebar_fg),
                    ),
            ),
        )
}

fn sidebar_row(store: AppStore, at: Position, rows: Memo<Vec<SidebarRow>>) -> impl IntoElement {
    let row = computed(move || rows.with(|rows| rows.get(at.index()).cloned()));
    let is_header = computed(move || matches!(row.get(), Some(SidebarRow::Header { .. })));
    let is_divider = computed(move || matches!(row.get(), Some(SidebarRow::Divider { .. })));
    view().w_full().pr(px(SIDEBAR_ROW_RESERVE)).child(
        when(
            move || is_divider.get(),
            move || {
                view()
                    .w_full()
                    .h(px(21.0))
                    .justify_center()
                    .px(px(10.0))
                    .child(
                        view()
                            .w_full()
                            .h(px(1.0))
                            .bg(border_subtle),
                    )
            },
        )
        .otherwise(move || {
            when(
                move || is_header.get(),
                move || {
                    let label = computed(move || match row.get() {
                        Some(SidebarRow::Header { label, .. }) => SharedString::from(label),
                        _ => SharedString::from(""),
                    });
                    view()
                        .flex_col()
                        .w_full()
                        .h(px(22.0))
                        .bg(sidebar_bg)
                        .child(
                            text(move || label.get())
                                .h(px(22.0))
                                .px(px(10.0))
                                .py(px(2.0))
                                .w_full()
                                .text_size(px(12.0))
                                .line_height(px(18.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(tertiary)
                                .selectable(false),
                        )
                },
            )
            .otherwise(move || session_row(store, at, rows))
        }),
    )
}

const STREAMING_DOT_STEP_MS: u64 = 170;
const STREAMING_DOT_OPACITIES: [f32; 4] = [1.0, 0.58, 0.28, 0.14];

fn streaming_indicator(store: AppStore) -> impl IntoElement {
    let label = nsh_core::t!(
        "session.streaming.indicator",
        locale = store.locale().as_str()
    );
    let step = signal(0usize);
    if motion_allowed() {
        set_interval(Duration::from_millis(STREAMING_DOT_STEP_MS), move || {
            step.update(|current| *current = (*current + 1) % 4);
        });
    }
    if is_terminal() {
        const FRAMES: [&str; 4] = ["▘", "▝", "▗", "▖"];
        return view()
            .test_id("session-streaming-indicator")
            .size(px(28.0))
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .label(label)
            .child(
                text(move || FRAMES[step.get() % 4])
                    .text_size(px(14.0))
                    .line_height(px(16.0))
                    .text_color(fg),
            )
            .into_element();
    }
    let dot = |phase: usize| {
        let mut el = view()
            .size(px(4.5))
            .rounded_full()
            .bg(fg)
            .opacity(move || {
                let age = (step.get() + 4 - phase) % 4;
                STREAMING_DOT_OPACITIES[age]
            });
        if motion_allowed() {
            el = el
                .transition_opacity()
                .duration(STREAMING_DOT_STEP_MS as f32)
                .ease_bezier(0.4, 0.0, 0.2, 1.0);
        }
        el
    };
    view()
        .test_id("session-streaming-indicator")
        .size(px(28.0))
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .label(label)
        .child(
            view()
                .flex_col()
                .gap(px(2.0))
                .child(
                    view()
                        .flex_row()
                        .gap(px(2.0))
                        .child(dot(0))
                        .child(dot(1)),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(px(2.0))
                        .child(dot(3))
                        .child(dot(2)),
                ),
        )
        .into_element()
}

fn session_row(store: AppStore, at: Position, rows: Memo<Vec<SidebarRow>>) -> impl IntoElement {
    let row = computed(move || rows.with(|rows| rows.get(at.index()).cloned()));
    let gap_after = computed(move || {
        rows.with(|rows| {
            matches!(
                rows.get(at.index() + 1),
                Some(SidebarRow::Header { .. })
            )
        })
    });
    let divider_after = computed(move || {
        rows.with(|rows| {
            matches!(
                rows.get(at.index() + 1),
                Some(SidebarRow::Divider { .. })
            )
        })
    });
    let summary = computed(move || match row.get() {
        Some(SidebarRow::Session { summary }) => Some(summary),
        _ => None,
    });
    let id = computed(move || summary.with(|s| s.as_ref().map(|s| s.id.clone()).unwrap_or_default()));
    let locale = store.locale();
    let active = computed(move || {
        let id = id.get();
        store.active_id.with(|active| active.as_deref() == Some(id.as_str()))
    });
    let hovered = signal(false);
    let menu_open = signal(false);
    let show_action = computed(move || active.get() || hovered.get() || menu_open.get() || is_mobile());
    let renaming = computed(move || {
        let id = id.get();
        store.rename_target.with(|target| {
            target
                .as_ref()
                .is_some_and(|(target_id, _)| *target_id == id)
        })
    });
    let auto_renaming = computed(move || {
        let id = id.get();
        store.is_auto_renaming(&id)
    });
    let streaming = computed(move || {
        let id = id.get();
        store.is_streaming(&id)
    });
    let show_streaming = computed(move || {
        streaming.get() && !auto_renaming.get() && (is_mobile() || (!hovered.get() && !menu_open.get()))
    });
    let show_menu = computed(move || {
        !auto_renaming.get()
            && (hovered.get()
                || menu_open.get()
                || is_mobile()
                || (show_action.get() && !streaming.get()))
    });
    view()
        .flex_col()
        .w_full()
        .pb(move || px(if is_terminal() {
            0.0
        } else if divider_after.get() {
            14.0
        } else if gap_after.get() {
            20.0
        } else {
            0.0
        }))
        .child(
            when(move || renaming.get(), move || rename_session_input(store)).otherwise(move || {
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .h(px(40.0))
                    .pl(px(8.0))
                    .pr(px(6.0))
                    .rounded(px(12.0))
                    .bg(move || {
                        if active.get() {
                            sidebar_active()
                        } else {
                            AdaptiveColor::TRANSPARENT
                        }
                    })
                    .hover(|s| {
                        s.bg(move || {
                            if active.get() {
                                sidebar_active()
                            } else {
                                sidebar_hover()
                            }
                        })
                    })
                    .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
                    .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
                    .child(
                        button()
                            .on_press(move || {
                                let session_id = id.get_untracked();
                                if !session_id.is_empty() {
                                    store.select_session(session_id);
                                }
                            })
                            .accessibility_label(move || {
                                Some(SharedString::from(match summary.get() {
                                    Some(summary) if !summary.title.is_empty() => summary.title,
                                    _ => nsh_core::t!("untitled.chat", locale = store.locale().as_str()).to_owned(),
                                }))
                            })
                            .selected(move || active.get())
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .h_full()
                            .pl(px(4.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .rounded(px(12.0))
                            .bg(AdaptiveColor::TRANSPARENT)
                            .focus_visible(focus_ring_inset)
                            .child(
                                text(move || match summary.get() {
                                    Some(summary) if !summary.title.is_empty() => summary.title,
                                    _ => nsh_core::t!("untitled.chat", locale = store.locale().as_str()).to_owned(),
                                })
                                .flex_1()
                                .text_size(px(14.0))
                                .line_height(px(18.0))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(move || {
                                    if active.get() {
                                        sidebar_active_fg()
                                    } else {
                                        sidebar_fg()
                                    }
                                })
                                .number_of_lines(1),
                            ),
                    )
                    .child(when(move || auto_renaming.get(), move || {
                        view()
                            .size(px(28.0))
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .label(nsh_core::t!(
                                "session.auto_rename.loading",
                                locale = store.locale().as_str()
                            ))
                            .child(ui::spinner_small())
                    }))
                    .child(when(move || show_streaming.get(), move || {
                        streaming_indicator(store)
                    }))
                    .child(when(move || show_menu.get(), move || {
                        menu()
                            .open(move || Some(menu_open.get()))
                            .on_open_change(move |e: &MenuEvent| {
                                if let MenuEvent::OpenChange(next, _) = e {
                                    menu_open.set(*next);
                                }
                            })
                            .offset(px(4.0))
                            .popup_style(ui::popup_style)
                            .trigger(
                                ui::icon_btn()
                                    .icon(IconName::EllipsisOutline16)
                                    .label(nsh_core::t!("more", locale = locale.as_str()))
                                    .tooltip(false)
                                    .variant(ui::ButtonVariant::Ghost)
                                    .size(ui::ButtonSize::Xs),
                            )
                            .child({
                                let summary = summary;
                                ui::menu_action_dynamic(
                                    move || {
                                        let pinned = summary.with(|s| s.as_ref().is_some_and(|s| s.pinned));
                                        if pinned {
                                            IconName::UnpinOutline16
                                        } else {
                                            IconName::PinOutline16
                                        }
                                    },
                                    move || {
                                        let pinned = summary.with(|s| s.as_ref().is_some_and(|s| s.pinned));
                                        let key = if pinned {
                                            "session.item.menu.unpin.option"
                                        } else {
                                            "session.item.menu.pin.option"
                                        };
                                        SharedString::from(
                                            crate::translate(store.locale(), key).to_owned(),
                                        )
                                    },
                                    false,
                                    move || {
                                        menu_open.set(false);
                                        let session_id = id.get_untracked();
                                        if !session_id.is_empty() {
                                            store.toggle_session_pin(&session_id);
                                        }
                                    },
                                )
                            })
                            .child({
                                let id = id;
                                let summary = summary;
                                ui::menu_action(IconName::EditOutline16, nsh_core::t!("session.item.menu.rename.option", locale = store.locale().as_str()), false, move || {
                                    menu_open.set(false);
                                    let session_id = id.get_untracked();
                                    let title = summary.with(|s| match s.as_ref() {
                                        Some(summary) if !summary.title.is_empty() => summary.title.clone(),
                                        _ => nsh_core::t!("untitled.chat", locale = store.locale().as_str()).to_owned(),
                                    });
                                    store.open_rename(session_id, title);
                                })
                            })
                            .child({
                                let id = id;
                                ui::menu_action(IconName::SparklesOutline16, nsh_core::t!("session.item.menu.auto_rename.option", locale = store.locale().as_str()), false, move || {
                                    menu_open.set(false);
                                    let session_id = id.get_untracked();
                                    if !session_id.is_empty() {
                                        store.auto_rename_session(session_id);
                                    }
                                })
                            })
                            .child({
                                let id = id;
                                ui::menu_action(IconName::CopyOutline16, nsh_core::t!("session.item.menu.clone.option", locale = store.locale().as_str()), false, move || {
                                    menu_open.set(false);
                                    let session_id = id.get_untracked();
                                    if !session_id.is_empty() {
                                        store.clone_session(session_id);
                                    }
                                })
                            })
                            .child({
                                ui::menu_action(IconName::TrashOutline16, nsh_core::t!("delete", locale = store.locale().as_str()), true, move || {
                                    menu_open.set(false);
                                    if let Some(summary) = summary.get_untracked() {
                                        store.open_delete_confirm(summary.id);
                                    }
                                })
                            })
                    }))
            }),
        )
}

fn rename_session_input(store: AppStore) -> impl IntoElement {
    nsh_core::element::input()
        .test_id("rename-input")
        .value(move || {
            store.rename_target.with(|target| {
                target
                    .as_ref()
                    .map(|(_, title)| title.clone())
                    .unwrap_or_default()
            })
        })
        .on_change(move |text: &str| store.update_rename_text(text.to_owned()))
        .on_submit(move |_: &str| store.confirm_rename())
        .on_key_press(move |key: &str| {
            if key == "Escape" {
                store.close_rename();
            }
        })
        .on_blur(move || store.confirm_rename())
        .auto_focus(true)
        .select_text_on_focus(true)
        .auto_correct(false)
        .auto_capitalize(AutoCapitalize::None)
        .w_full()
        .h(px(40.0))
        .px(px(10.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(primary)
        .bg(input_major)
        .text_size(px(14.0))
        .line_height(px(22.0))
        .text_color(fg)
}

/// Floating button group shown when the sidebar is collapsed.
pub fn collapsed_controls(store: AppStore) -> impl IntoElement {
    let locale = store.locale();
    view()
        .absolute()
        .top(px(12.0))
        .left(px(16.0))
        .z_index(20)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .h(px(40.0))
                .px(px(2.0))
                .rounded(px(4096.0))
                .border_1()
                .border_color(border)
                .bg(menu_bg)
                .shadow([BoxShadow {
                    offset_x: px(0.0),
                    offset_y: px(4.0),
                    blur: px(12.0),
                    spread: px(0.0),
                    color: Color::rgba(0, 0, 0, 10),
                    inset: false,
                }])
                .child(
                    ui::icon_btn()
                        .icon(IconName::PanelLeftOutline16)
                        .label(nsh_core::t!("expand.siderbar.button", locale = locale.as_str()))
                        .variant(ui::ButtonVariant::Ghost)
                        .size(ui::ButtonSize::Md)
                        .tone(ui::IconTone::Primary)
                        .on_press(move || {
                            animate_sidebar_toggle();
                            store.set_sider_collapsed(false);
                        }),
                )
                .child(
                    ui::icon_btn()
                        .icon(IconName::NewChatIcon)
                        .label(nsh_core::t!("new.chat", locale = locale.as_str()))
                        .variant(ui::ButtonVariant::Ghost)
                        .size(ui::ButtonSize::Md)
                        .tone(ui::IconTone::Primary)
                        .on_press(move || store.new_chat()),
                ),
        )
}

/// Mobile drawer reuses the desktop sidebar as its panel over a backdrop.
pub fn drawer(store: AppStore, _frame_width: Signal<f32>, motion: DrawerMotion) -> impl IntoElement {
    let pan_value = motion.pan_value();
    view()
        .absolute()
        .inset(px(0.0))
        .z_index(40)
        .flex_row()
        .test_id("mobile-drawer-overlay")
        .pan_activation(drawer_swipe_activation(PanDirection::Left))
        .pan_values(Some(&pan_value), None)
        .on_pan_start(move |_: &PanEvent| motion.start_close_drag())
        .on_pan_end(move |event: &PanEvent| motion.end_close_drag(event, store))
        .child(
            button()
                .on_press(move || motion.close(store))
                .accessibility_label(nsh_core::t!("close", locale = store.locale().as_str()))
                .test_id("drawer-scrim")
                .absolute()
                .inset(px(0.0))
                .bg(backdrop)
                .bind_opacity(&motion.scrim_opacity())
                .border_none()
                .rounded(px(0.0)),
        )
        .child(
            view()
                .relative()
                .z_index(1)
                .h_full()
                .shadow(modal_shadows().to_vec())
                .test_id("mobile-drawer")
                .bind_translate_x(&motion.translation())
                .child(sidebar(store)),
        )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use nsh_core::platform::{Idiom, Os};
    use nsh_engine::{EngineConfig, Size};
    use nsh_testing::{Headless, LayoutNode};

    use super::*;
    use crate::domain::types::Session;
    use crate::storage::db::StorageHandle;

    fn near(value: f32, expected: f32) -> bool {
        (value - expected).abs() <= 2.0
    }

    fn bar_in_gutter(nodes: &[LayoutNode]) -> bool {
        // The bar rides 2px inside the sidebar's right border (261px
        // wide): its right edge sits at 259, the 8px thumb at 251,
        // with the rows ending a few points left.
        nodes.iter().any(|node| {
            near(node.bounds.size.width.0, crate::ui::SCROLLBAR_TRACK + 2.0)
                && near(node.bounds.origin.x.0 + node.bounds.size.width.0, 259.0)
                && nodes.iter().any(|thumb| {
                    near(thumb.bounds.size.width.0, crate::ui::SCROLLBAR_TRACK)
                        && near(thumb.bounds.origin.x.0, 251.0)
                        && thumb.bounds.size.height.0 >= crate::ui::SCROLLBAR_MIN_THUMB
                })
        })
    }

    #[test]
    fn sidebar_scrollbar_sits_in_the_reserved_gutter_and_scrolls_the_list() -> Result<(), String>
    {
        let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
        // SAFETY: no other test in this binary builds an `AppStore` (only
        // the root component does, below), so moving the data dir for
        // this test cannot redirect another test's storage.
        unsafe {
            std::env::set_var("ABYSSSEEK_DATA_DIR", dir.path());
        }
        let storage = StorageHandle::open(dir.path().to_path_buf())?;
        let now = now_ms();
        for index in 0..30 {
            let stamp = now - index * 60_000;
            let mut session = Session::new(format!("seed-{index}"), stamp);
            session.title = format!("Session {:02}", index + 1);
            storage.save_session(session)?;
        }
        drop(storage);

        let mut config = EngineConfig::new(crate::app_root());
        config.viewport = Size::new(px(1200.0), px(800.0));
        config.environment.os = Os::Windows;
        config.environment.idiom = Idiom::Desktop;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("text:Session 01")?;
        // No API key in the seeded data: the settings dialog opens over
        // the sidebar at startup and would take the hover instead.
        app.press("label:Close")?;
        app.wait_for_gone("text:API key", Duration::from_secs(5))?;
        app.wait_until("scrollbar in the reserved gutter", Duration::from_secs(5), |screen| {
            bar_in_gutter(&screen.layout_nodes())
        })?;

        // Scrolling the list far down takes the oldest session into view.
        app.scroll("id:sidebar-list", px(5000.0))?;
        app.wait_for("text:Session 30")?;
        Ok(())
    }
}
