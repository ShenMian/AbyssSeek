use nsh_core::prelude::*;

use crate::app::layout::is_mobile;
use crate::app::store::{AppStore, QueuedMessage};
use crate::ui::{self, IconName, theme::*};

const ROW_HEIGHT: f32 = 30.0;

#[derive(Clone, Debug, PartialEq)]
struct DragState {
    id: String,
    anchor_y: f32,
    anchor_index: usize,
}

pub fn queue_tray(store: AppStore, session_id: String) -> impl IntoElement {
    let drag: Signal<Option<DragState>> = signal(None);
    let sid_for_items = session_id.clone();
    let items = computed(move || store.queue_for(&sid_for_items));
    let is_empty = computed(move || items.with(Vec::is_empty));
    let sid_for_move = session_id.clone();
    let sid_for_rows = session_id;

    let end_drag = move || {
        if drag.with_untracked(Option::is_some) {
            drag.set(None);
        }
    };

    dynamic(move || {
        if is_empty.get() {
            return view().into_element();
        }
        let sid_for_drag = sid_for_move.clone();
        let sid_for_list = sid_for_rows.clone();
        // Flush, slightly inset card emerging from the top edge of the composer.
        view()
            .test_id("queue-tray")
            .w_full()
            .px(px(20.0))
            .on_mouse_move(move |event: &MouseEvent| {
                if event.pressed_button.is_none() {
                    end_drag();
                    return;
                }
                let Some(state) = drag.get_untracked() else {
                    return;
                };
                let current = store.queue_for(&sid_for_drag);
                let len = current.len();
                if len <= 1 {
                    return;
                }
                let steps = ((event.page_position.y.0 - state.anchor_y) / ROW_HEIGHT).round() as isize;
                if steps == 0 {
                    return;
                }
                let max_index = (len - 1) as isize;
                let target_index =
                    (state.anchor_index as isize + steps).clamp(0, max_index) as usize;
                if target_index == state.anchor_index {
                    return;
                }
                store.move_queued_message(&sid_for_drag, &state.id, target_index);
                let applied = target_index as isize - state.anchor_index as isize;
                drag.set(Some(DragState {
                    id: state.id,
                    anchor_y: state.anchor_y + applied as f32 * ROW_HEIGHT,
                    anchor_index: target_index,
                }));
            })
            .on_mouse_up(move |_: &MouseEvent| end_drag())
            .on_mouse_leave(move |_: &MouseEvent| end_drag())
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .rounded_t(px(14.0))
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(move || if is_terminal() { border() } else { border_thin() })
                    .bg(move || control_fill(layer_2()))
                    .overflow_hidden()
                    .child(
                        scroll()
                            .scrollbar(true)
                            .w_full()
                            .max_h(px(116.0))
                            .child(
                                view()
                                    .flex_col()
                                    .w_full()
                                    .child(each(
                                        items,
                                        |item| item.id.clone(),
                                        move |item, index| {
                                            queue_row(
                                                store,
                                                sid_for_list.clone(),
                                                drag,
                                                item,
                                                index,
                                            )
                                        },
                                    )),
                            ),
                    ),
            )
            .into_element()
    })
}

fn queue_row(
    store: AppStore,
    session_id: String,
    drag: Signal<Option<DragState>>,
    item: ReadSignal<QueuedMessage>,
    index: ReadSignal<usize>,
) -> impl IntoElement {
    let locale = store.locale();
    let id = item.with(|item| item.id.clone());
    let content = item.with(|item| item.text.clone());
    let has_attachment = item.with(|item| !item.files.is_empty());
    let display_text = if !content.is_empty() {
        content
    } else {
        item.with(|item| {
            item.files
                .first()
                .map(|file| file.name.clone())
                .unwrap_or_default()
        })
    };
    let hovered = signal(false);
    let is_first = computed(move || index.get() == 0);
    let id_for_drag_check = id.clone();
    let is_dragging_self = computed(move || {
        drag.with(|state| state.as_ref().is_some_and(|d| d.id == id_for_drag_check))
    });
    let any_dragging = computed(move || drag.with(Option::is_some));
    let actions_visible = move || !any_dragging.get() && (hovered.get() || is_mobile());

    let sid_drag = session_id.clone();
    let id_drag = id.clone();
    let sid_edit = session_id.clone();
    let id_edit = id.clone();
    let sid_remove = session_id;
    let id_remove = id;

    view()
        .test_id("queue-item")
        .flex_col()
        .w_full()
        .child(when(
            move || !is_first.get(),
            || view().w_full().h(px(1.0)).bg(border_subtle),
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .w_full()
                .h(px(ROW_HEIGHT))
                .pl(px(6.0))
                .pr(px(6.0))
                .bg(move || {
                    if is_dragging_self.get() {
                        ghost_active_fill()
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .hover(|s| s.bg(ghost_hover))
                .transition_colors()
                .duration(MOTION_INSTANT_MS)
                .ease_bezier(0.4, 0.0, 0.2, 1.0)
                .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
                .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
                .child(
                    view()
                        .test_id("queue-drag-handle")
                        .w(px(18.0))
                        .h(px(22.0))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .label(nsh_core::t!("queue.drag", locale = locale.as_str()))
                        .cursor(move || {
                            if is_dragging_self.get() {
                                Cursor::Grabbing
                            } else {
                                Cursor::Grab
                            }
                        })
                        .on_press_down(move |event: &PressEvent| {
                            let current_index = store
                                .queue_for(&sid_drag)
                                .iter()
                                .position(|entry| entry.id == id_drag);
                            if let Some(anchor_index) = current_index {
                                drag.set(Some(DragState {
                                    id: id_drag.clone(),
                                    anchor_y: event.page_position.y.0,
                                    anchor_index,
                                }));
                            }
                        })
                        .child(
                            ui::icon(IconName::GripVertical16)
                                .size(px(12.0))
                                .text_color(move || {
                                    if is_dragging_self.get() {
                                        fg()
                                    } else if hovered.get() || is_mobile() {
                                        tertiary()
                                    } else {
                                        dimmed()
                                    }
                                }),
                        ),
                )
                .child(when(
                    move || has_attachment,
                    || {
                        ui::icon(IconName::PaperclipOutline16)
                            .size(px(12.0))
                            .text_color(tertiary)
                    },
                ))
                .child(
                    text(display_text)
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5))
                        .line_height(px(18.0))
                        .text_color(muted_fg)
                        .number_of_lines(1),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .flex_shrink_0()
                        .opacity(move || if actions_visible() { 1.0_f32 } else { 0.0_f32 })
                        .transition_opacity()
                        .duration(MOTION_INSTANT_MS)
                        .ease_bezier(0.4, 0.0, 0.2, 1.0)
                        .child(
                            ui::icon_btn()
                                .icon(IconName::EditOutline16)
                                .icon_size(12.0)
                                .label(nsh_core::t!("queue.edit", locale = locale.as_str()))
                                .variant(ui::ButtonVariant::Ghost)
                                .size(ui::ButtonSize::Xs)
                                .on_press(move || {
                                    store.edit_queued_message(&sid_edit, &id_edit);
                                }),
                        )
                        .child(
                            ui::icon_btn()
                                .icon(IconName::CloseOutline16)
                                .icon_size(12.0)
                                .label(nsh_core::t!("queue.remove", locale = locale.as_str()))
                                .variant(ui::ButtonVariant::Ghost)
                                .size(ui::ButtonSize::Xs)
                                .on_press(move || {
                                    store.remove_queued_message(&sid_remove, &id_remove);
                                }),
                        ),
                ),
        )
}
