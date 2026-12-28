use nsh_base::button;
use nsh_core::prelude::*;

use super::{action_button_size, branch_bar, copy_button, message_id_of};
use crate::app::layout::is_mobile;
use crate::app::store::{AppStore, FlightRect, format_bytes};
use crate::domain::types::{FileAttachment, Message};
use crate::ui::{self, IconName, theme::*};

pub(super) fn user_row(
    store: AppStore,
    session_id: String,
    message: Memo<Option<Message>>,
    visible: Memo<Vec<String>>,
) -> impl IntoElement {
    let message_id = message_id_of(message);
    let sid_versions = session_id.clone();
    let versions = computed(move || {
        let _ = store.branch_revision.get();
        let id = untracked(message_id);
        store.message_versions(&sid_versions, &id)
    });
    let sid_busy = session_id.clone();
    let busy = computed(move || store.is_streaming(&sid_busy));
    let sid_edit = session_id.clone();
    let editing = computed(move || {
        let id = message_id();
        store.editing.with(|state| {
            state.as_ref().is_some_and(|state| {
                state.session_id == sid_edit && state.message_id == id
            })
        })
    });
    let files = computed(move || {
        message.with(|message| {
            message
                .as_ref()
                .and_then(|message| message.as_user().map(|user| user.files.clone()))
                .unwrap_or_default()
        })
    });
    let has_files = computed(move || files.with(|files| !files.is_empty()));
    let mixed_documents = computed(move || files.with(|files| files.iter().any(|file| !file.is_image)));
    let content = computed(move || {
        message.with(|message| {
            message
                .as_ref()
                .and_then(|message| message.as_user().map(|user| user.content.clone()))
                .unwrap_or_default()
        })
    });
    let has_content = computed(move || !content.get().is_empty());
    let is_recent = computed(move || {
        let id = message_id();
        visible.with(|messages| {
            let len = messages.len();
            messages
                .iter()
                .position(|message| message == &id)
                .is_some_and(|index| index + 2 >= len)
        })
    });
    let hovered = signal(false);
    let mobile = is_mobile();
    let sid_edit_box = session_id.clone();
    let sid_edit_button = session_id.clone();
    let sid_branch = session_id.clone();
    let locale = store.locale();
    let bubble_ref = element_ref();
    let sid_flight = session_id.clone();
    let hidden_by_flight = computed(move || {
        let id = message_id();
        store.send_flight.with(|flight| {
            flight.as_ref().is_some_and(|flight| {
                flight.session_id == sid_flight && flight.message_id == id
            })
        })
    });
    let sid_track = session_id;
    effect(move || {
        let id = message_id();
        let token = store.send_flight.with(|flight| {
            flight
                .as_ref()
                .filter(|flight| flight.session_id == sid_track && flight.message_id == id)
                .map(|flight| flight.token)
        });
        let Some(token) = token else {
            return;
        };
        let sid = sid_track.clone();
        let id = id.clone();
        let task = spawn(async move {
            loop {
                let active = store.send_flight.with_untracked(|flight| {
                    flight.as_ref().is_some_and(|flight| {
                        flight.token == token && flight.session_id == sid && flight.message_id == id
                    })
                });
                if !active {
                    break;
                }
                if let Some(measurement) = bubble_ref.measure().await {
                    store.set_send_flight_target(
                        token,
                        FlightRect {
                            x: measurement.page.x.0,
                            y: measurement.page.y.0,
                            width: measurement.frame.size.width.0,
                            height: measurement.frame.size.height.0,
                        },
                    );
                }
                next_frame().await;
            }
        });
        cleanup(move || task.cancel());
    });

    view()
        .w_full()
        .items_end()
        .pb(px(16.0))
        .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
        .child(when(
            move || has_files.get(),
            move || {
                view()
                    .w_full()
                    .flex_row()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(10.0))
                    .mb_2()
                    .child(each(files, |file| file.id.clone(), move |file, _| {
                        user_file_card(store, file, mixed_documents)
                    }))
            },
        ))
        .child(
            when(
                move || editing.get(),
                move || edit_box(store, message, sid_edit_box.clone()),
            )
            .otherwise(move || {
                when(move || has_content.get(), move || {
                    view()
                        .w_full()
                        .flex_row()
                        .justify_end()
                        .pl(px(if mobile { 56.0 } else { 88.0 }))
                        .child(
                            view()
                                .element_ref(&bubble_ref)
                                .opacity(move || if hidden_by_flight.get() { 0.0_f32 } else { 1.0_f32 })
                                .selectable(true)
                                .max_w(relative(1.0))
                                .px(px(16.0))
                                .py(px(10.0))
                                .rounded(px(20.0))
                                .bg(bubble)
                                .child(
                                    text(move || content.get())
                                        .selectable(true)
                                        .text_base()
                                        .line_height(px(24.0))
                                        .text_color(fg),
                                ),
                        )
                })
            }),
        )
        .child(when(move || !editing.get(), move || {
            let sid_edit_local = sid_edit_button.clone();
            let sid_branch_local = sid_branch.clone();
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .h(px(if mobile { 40.0 } else { 28.0 }))
                .mt(px(6.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(if mobile { 4.0 } else { 10.0 }))
                        .opacity(move || {
                            if hovered.get() || is_recent.get() || mobile {
                                1.0_f32
                            } else {
                                0.0_f32
                            }
                        })
                        .transition_opacity()
                        .duration(MOTION_INSTANT_MS)
                        .ease_bezier(0.4, 0.0, 0.2, 1.0)
                        .child(when(move || has_content.get(), move || {
                            copy_button(store, move || content.get())
                        }))
                        .child(
                            ui::icon_btn()
                                .icon(IconName::EditOutline16)
                                .label(nsh_core::t!("edit.message", locale = locale.as_str()))
                                .tooltip_placement(Placement::Bottom)
                                .variant(ui::ButtonVariant::Ghost)
                                .size(action_button_size())
                                .disabled(move || busy.get())
                                .on_press(move || {
                                    let id = message_id();
                                    let text = content.get_untracked();
                                    store.begin_edit(sid_edit_local.clone(), id, text);
                                }),
                        ),
                )
                .child(branch_bar(store, sid_branch_local, versions, busy))
        }))
}

fn edit_box(
    store: AppStore,
    message: Memo<Option<Message>>,
    session_id: String,
) -> impl IntoElement {
    let locale = store.locale();
    let busy = computed(move || store.is_streaming(&session_id));
    let can_send = computed(move || {
        if busy.get() {
            return false;
        }
        let has_text = store
            .editing
            .with(|state| state.as_ref().is_some_and(|s| !s.text.trim().is_empty()));
        let has_files = message.with(|message| {
            message
                .as_ref()
                .and_then(|message| message.as_user().map(|u| !u.files.is_empty()))
                .unwrap_or(false)
        });
        has_text || has_files
    });
    view()
        .w_full()
        .flex_col()
        .rounded(px(20.0))
        .border_1()
        .border_color(primary)
        .bg(bg)
        .overflow_hidden()
        .child(
            nsh_base::input()
                .multiline(true)
                .value(move || {
                    store.editing.with(|state| {
                        state.as_ref().map(|s| s.text.clone()).unwrap_or_default()
                    })
                })
                .on_change(move |text: &str| store.set_edit_text(text.to_owned()))
                .on_submit(move |_: &str| store.confirm_edit())
                .on_key_press(move |key: &str| {
                    if key == "Escape" {
                        store.cancel_edit();
                    }
                })
                .auto_focus(true)
                .select_text_on_focus(true)
                .disabled(move || busy.get())
                .test_id("edit-input")
                .submit_behavior(SubmitBehavior::Submit)
                .w_full()
                .min_h(px(44.0))
                .max_h(px(202.0))
                .px(px(16.0))
                .pt(px(10.0))
                .pb(px(0.0))
                .text_size(px(16.0))
                .line_height(px(24.0))
                .text_color(fg)
                .caret_color(move || color(primary()))
                .bg(AdaptiveColor::TRANSPARENT),
        )
        .child(
            view()
                .flex_row()
                .justify_end()
                .gap_2()
                .mt(px(6.0))
                .mr(px(10.0))
                .mb(px(10.0))
                .child(
                    ui::btn()
                        .size(ui::ButtonSize::Sm)
                        .variant(ui::ButtonVariant::Outline)
                        .disabled(move || busy.get())
                        .child(text(nsh_core::t!("cancel", locale = locale.as_str())).text_size(px(14.0)).line_height(px(22.0)))
                        .on_press(move || store.cancel_edit()),
                )
                .child(
                    ui::btn()
                        .test_id("edit-send")
                        .size(ui::ButtonSize::Sm)
                        .variant(ui::ButtonVariant::Primary)
                        .disabled(move || !can_send.get())
                        .child(text(nsh_core::t!("send", locale = locale.as_str())).text_size(px(14.0)).line_height(px(22.0)))
                        .on_press(move || store.confirm_edit()),
                ),
        )
}

fn user_file_card(
    store: AppStore,
    file: ReadSignal<FileAttachment>,
    mixed_documents: Memo<bool>,
) -> impl IntoElement {
    let id = file.with(|f| f.id.clone());
    let name = file.with(|f| f.name.clone());
    let size = file.with(|f| f.size);
    let is_image = file.with(|f| f.is_image);
    let id_for_preview = id.clone();
    let preview =
        computed(move || store.previews.with(|previews| previews.get(&id_for_preview).cloned()));
    let id_for_failed = id.clone();
    let preview_failed = computed(move || {
        store
            .preview_failed
            .with(|failed| failed.contains(&id_for_failed))
    });
    let show_image =
        computed(move || is_image && (preview.get().is_some() || !preview_failed.get()));
    let file_icon = ui::file_icon(&name);
    let image_size = move || {
        if mixed_documents.get() {
            64.0_f32
        } else {
            120.0_f32
        }
    };
    let image_id = id.clone();
    let image_name = name.clone();
    when(move || show_image.get(), move || {
        let name_for_image = image_name.clone();
        let click_id = image_id.clone();
        let click_name = image_name.clone();
        button()
            .on_press(move || store.open_message_file(&click_id, &click_name))
            .accessibility_label(name_for_image.clone())
            .cursor(Cursor::Pointer)
            .w(move || px(image_size()))
            .h(move || px(image_size()))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(px(16.0))
            .border_1()
            .border_color(border)
            .bg(markdown_placeholder)
            .focus_visible(focus_ring)
            .child(when(
                move || preview.with(Option::is_some),
                move || {
                    image(move || preview.with(|value| value.clone().unwrap_or_default()))
                        .w_full()
                        .h_full()
                        .object_fit(ResizeMode::Cover)
                        .label(name_for_image.clone())
                },
            ))
    })
    .otherwise(move || {
        let name_for_doc = name.clone();
        let click_id = id.clone();
        let click_name = name.clone();
        let ext = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_uppercase())
            .unwrap_or_else(|| "FILE".to_owned());
        button()
            .on_press(move || store.open_message_file(&click_id, &click_name))
            .cursor(Cursor::Pointer)
            .flex_row()
            .items_center()
            .w(px(240.0))
            .h(px(64.0))
            .flex_shrink_0()
            .pl(px(14.0))
            .pr(px(12.0))
            .rounded(px(16.0))
            .border_1()
            .border_color(border)
            .bg(input_major)
            .hover(|s| s.bg(ghost_hover))
            .transition_colors()
            .duration(MOTION_INSTANT_MS)
            .ease_bezier(0.4, 0.0, 0.2, 1.0)
            .focus_visible(focus_ring)
            .child(
                view()
                    .size(px(28.0))
                    .mr(px(10.0))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .text_color(tertiary)
                    .child(ui::icon(file_icon).size(px(28.0))),
            )
            .child(
                view()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        text(name_for_doc.clone())
                            .text_size(px(14.0))
                            .line_height(px(22.0))
                            .text_color(fg)
                            .number_of_lines(1),
                    )
                    .child(
                        text(format!("{ext} {}", format_bytes(size)))
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(tertiary)
                            .number_of_lines(1),
                    ),
            )
    })
}

// ---------------------------------------------------------------------------
// Assistant messages
// ---------------------------------------------------------------------------

