use nsh_base::button;
use nsh_core::prelude::*;

use crate::app::store::{AppStore, FlightRect, UploadTask, VoiceInputStatus};
use crate::domain::settings::ThinkingEffort;
use crate::ui::{self, IconName, theme::*};

#[derive(Clone, PartialEq, Props)]
pub struct ComposerProps {
    pub session_key: Prop<SharedString>,
    #[prop(default)]
    pub home: Prop<bool>,
}

#[component]
pub fn Composer(props: ComposerProps) -> impl IntoElement {
    let store = use_context::<AppStore>().expect("AppStore is provided at the root");
    let key = props.session_key.get_untracked().to_string();
    let home = props.home.get_untracked();
    let locale = store.locale();
    let height = signal(px(0.0));
    let input_ref = nsh_core::element::element_ref();
    let key_for_draft = key.clone();
    let draft = computed(move || store.draft_for(&key_for_draft));
    let attachments = computed(move || draft.with(|draft| draft.attachments.clone()));
    let key_for_send = key.clone();
    let can_send = computed(move || {
        !store.importing_history.get()
            && store.voice_status.with(|status| *status == VoiceInputStatus::Idle)
            && store.draft_ready(&key_for_send)
    });
    let key_for_stream = key.clone();
    let is_streaming = computed(move || !key_for_stream.is_empty() && store.is_streaming(&key_for_stream));
    let key_for_selection = key.clone();
    let key_for_voice = key.clone();
    let key_for_input = key.clone();
    let key_for_change = key.clone();
    let key_for_paste = key.clone();
    let key_for_submit = key.clone();
    let key_for_picker = key.clone();
    let key_for_stop = key.clone();
    let key_for_button = key.clone();
    let key_for_queue_btn = key.clone();
    let pick_files = move || {
        if store.history_busy() || !store.ensure_api_key() {
            return;
        }
        let picked = file_dialog()
            .title(nsh_core::t!("upload.file", locale = locale.as_str()))
            .filter(nsh_core::file_dialog::FileFilter::new(
                "Supported files",
                crate::app::store::accepted_extensions(),
            ))
            .open_files();
        let accept_key = key_for_picker.clone();
        spawn(async move {
            if let Ok(paths) = picked.await {
                store.accept_paths(&accept_key, paths);
            }
        });
    };
    let has_attachments = computed(move || !attachments.with(Vec::is_empty));
    let effort_options = ThinkingEffort::ALL
        .iter()
        .map(|effort| ui::ThinkingEffortOption {
            value: SharedString::from(effort.as_str()),
            label: SharedString::from(crate::translate(locale, effort.label_key())),
            description: SharedString::from(crate::translate(locale, effort.description_key())),
        })
        .collect::<Vec<_>>();

    let mut panel = view();
    if !is_terminal() {
        panel = panel.on_press(move || input_ref.focus());
    }
    panel
        .relative()
        .w_full()
        .flex_col()
        .rounded(px(24.0))
        .border_1()
        .border_color(move || if is_terminal() { border() } else { border_thin() })
        .bg(move || control_fill(composer_bg()))
        .shadow(if home {
            home_shadows().to_vec()
        } else {
            soft_shadows().to_vec()
        })
        .overflow_hidden()
        .cursor(Cursor::Text)
        .child(
            when(
                move || has_attachments.get(),
                {
                    let key = key.clone();
                    move || attachments_row(store, key.clone(), attachments)
                },
            ),
        )
        .child(
            nsh_base::input()
                .element_ref(&input_ref)
                .scrollbar(false)
                .value(move || store.draft_for(&key_for_input).text)
                .on_change(move |text: &str| store.set_draft_text(&key_for_change, text.to_owned()))
                .on_selection_change(move |selection: &Selection| {
                    store.set_composer_selection(
                        &key_for_selection,
                        selection.start,
                        selection.end,
                    );
                })
                .on_paste(move |event: &PasteEvent| store.handle_paste(&key_for_paste, event))
                .paste_behavior(PasteBehavior::Report)
                .on_submit(move |_: &str| {
                    if is_streaming.get_untracked() {
                        store.enqueue_message(&key_for_submit);
                    } else {
                        submit_message(store, key_for_submit.clone(), input_ref);
                    }
                })
                .on_content_size_change(move |event: &Size<Points>| {
                    height.set(event.height.min(px(312.0)));
                })
                .test_id("composer-input")
                .multiline(true)
                .submit_behavior(SubmitBehavior::Submit)
                .return_key_type(ReturnKeyType::Send)
                .placeholder(nsh_core::t!("chat.input.placeholder.chat", locale = locale.as_str()))
                .placeholder_color(move || color(caption()))
                .caret_color(move || color(link()))
                .disabled(move || store.importing_history.get())
                .w_full()
                .h(move || (height.get() + px(24.0)).max(px(60.0)))
                .max_h(px(336.0))
                .pt(px(12.0))
                .pb(px(0.0))
                .pl(px(16.0))
                .pr(px(12.0))
                .text_base()
                .line_height(px(24.0))
                .text_color(fg)
                .bg(AdaptiveColor::TRANSPARENT),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .px(px(12.0))
                .pt(px(16.0))
                .pb(px(if is_terminal() { 0.0 } else { 12.0 }))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .flex_1()
                        .min_w(px(0.0))
                        .child(ui::thinking_chip(
                            ui::ThinkingChipConfig {
                                icon_name: IconName::ThinkOutline14,
                                label: SharedString::from(nsh_core::t!(
                                    "thinking.switch",
                                    locale = locale.as_str()
                                )),
                                tooltip_label: SharedString::from(nsh_core::t!(
                                    "deactivated.think.tooltip",
                                    locale = locale.as_str()
                                )),
                                menu_title: SharedString::from(nsh_core::t!(
                                    "thinking.effort.title",
                                    locale = locale.as_str()
                                )),
                                efforts: effort_options,
                            },
                            move || store.settings.with(|settings| settings.thinking),
                            move |next| store.set_thinking(next),
                            move || {
                                let effort = store.settings.with(|settings| settings.thinking_effort);
                                SharedString::from(crate::translate(locale, effort.label_key()))
                            },
                            move || {
                                let effort = store.settings.with(|settings| settings.thinking_effort);
                                let label = crate::translate(locale, effort.label_key());
                                SharedString::from(crate::translate_args(
                                    locale,
                                    "thinking.effort.trigger",
                                    &[("effort", label.as_str())],
                                ))
                            },
                            move || {
                                let effort = store.settings.with(|settings| settings.thinking_effort);
                                SharedString::from(effort.as_str())
                            },
                            move |value: SharedString| {
                                if let Some(effort) = ThinkingEffort::parse(value.as_str()) {
                                    store.set_thinking_effort(effort);
                                }
                            },
                        ))
                        .child(ui::toggle_chip(
                            IconName::GlobeLanguageOutline14,
                            nsh_core::t!("search", locale = locale.as_str()),
                            nsh_core::t!("deactivated.search.tooltip", locale = locale.as_str()),
                            move || store.settings.with(|settings| settings.search),
                            move |next| store.set_search(next),
                        )),
                )
                .child(
                    ui::icon_btn()
                        .icon(IconName::PaperclipOutline16)
                        .label(if is_terminal() {
                            nsh_core::t!("attach.short", locale = locale.as_str())
                        } else {
                            nsh_core::t!("add.attachment", locale = locale.as_str())
                        })
                        .tooltip_label(Some(SharedString::from(nsh_core::t!(
                            "add.attachment",
                            locale = locale.as_str()
                        ))))
                        .variant(ui::ButtonVariant::Ghost)
                        .size(ui::ButtonSize::Md)
                        .tone(ui::IconTone::Primary)
                        .disabled(move || store.importing_history.get())
                        .on_press(pick_files),
                )
                .child(voice_control(store, key_for_voice))
                .child(
                    when(
                        move || is_streaming.get(),
                        {
                            let key_stop = key_for_stop;
                            let key_queue = key_for_queue_btn;
                            move || {
                                let key_stop = key_stop.clone();
                                let key_queue = key_queue.clone();
                                let queue_label = nsh_core::t!(
                                    "queue.action.queue",
                                    locale = locale.as_str()
                                );
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        button()
                                            .test_id("composer-queue-button")
                                            .disabled(move || !can_send.get())
                                            .disabled_style(|s| s.opacity(0.4))
                                            .on_press(move || {
                                                store.enqueue_message(&key_queue);
                                            })
                                            .accessibility_label(queue_label.clone())
                                            .tooltip(ui::tooltip_bubble(
                                                nsh_core::t!(
                                                    "queue.action.queue.tooltip",
                                                    locale = locale.as_str()
                                                ),
                                                Placement::Top,
                                            ))
                                            .cursor(move || {
                                                if can_send.get() {
                                                    Cursor::Pointer
                                                } else {
                                                    Cursor::NotAllowed
                                                }
                                            })
                                            .h(px(34.0))
                                            .px(px(12.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(move || {
                                                if can_send.get() {
                                                    AdaptiveColor::TRANSPARENT
                                                } else {
                                                    border()
                                                }
                                            })
                                            .bg(move || {
                                                if can_send.get() {
                                                    control_fill(primary())
                                                } else {
                                                    AdaptiveColor::TRANSPARENT
                                                }
                                            })
                                            .items_center()
                                            .justify_center()
                                            .hover(move |s| {
                                                if can_send.get() {
                                                    s.bg(primary_hover)
                                                } else {
                                                    s.bg(ghost_hover)
                                                }
                                            })
                                            .focus_visible(focus_ring)
                                            .transition_colors()
                                            .duration(MOTION_INSTANT_MS)
                                            .ease_bezier(0.4, 0.0, 0.2, 1.0)
                                            .child(
                                                text(queue_label)
                                                    .text_size(px(13.0))
                                                    .line_height(px(18.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(move || {
                                                        if can_send.get() {
                                                            primary_fg()
                                                        } else {
                                                            fg()
                                                        }
                                                    }),
                                            ),
                                    )
                                    .child(dynamic(move || {
                                        let key_stop = key_stop.clone();
                                        let variant = if can_send.get() {
                                            ui::ButtonVariant::Soft
                                        } else {
                                            ui::ButtonVariant::Primary
                                        };
                                        ui::icon_btn()
                                            .icon(IconName::StopFill16)
                                            .label(nsh_core::t!(
                                                "chat.input.stop.button.tooltip",
                                                locale = locale.as_str()
                                            ))
                                            .tooltip(false)
                                            .variant(variant)
                                            .size(ui::ButtonSize::Md)
                                            .on_press(move || store.stop_reply(&key_stop))
                                            .into_element()
                                    }))
                            }
                        },
                    )
                    .otherwise(move || {
                        let key = key_for_button.clone();
                        ui::icon_btn()
                            .icon(IconName::SendOutline16)
                            .label(nsh_core::t!("send", locale = locale.as_str()))
                            .tooltip(false)
                            .variant(ui::ButtonVariant::Primary)
                            .size(ui::ButtonSize::Md)
                            .disabled(move || !can_send.get())
                            .on_press(move || {
                                submit_message(store, key.clone(), input_ref);
                            })
                    }),
                ),
        )
}

async fn measure_flight(input_ref: nsh_core::element::ElementRef) -> Option<FlightRect> {
    if motion_allowed() && !is_terminal() {
        input_ref.measure().await.map(|measurement| FlightRect {
            x: measurement.page.x.0,
            y: measurement.page.y.0,
            width: measurement.frame.size.width.0,
            height: measurement.frame.size.height.0,
        })
    } else {
        None
    }
}

fn submit_message(store: AppStore, key: String, input_ref: nsh_core::element::ElementRef) {
    spawn(async move {
        let source = measure_flight(input_ref).await;
        store.send_message(&key, source);
    });
}

fn voice_control(store: AppStore, key: String) -> impl IntoElement {
    let locale = store.locale();
    let recording = computed(move || store.voice_status.with(|status| *status == VoiceInputStatus::Recording));
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(when(move || recording.get(), move || {
            let seconds = computed(move || store.voice_seconds.get());
            text(move || {
                nsh_core::t!("voice.input.timer", locale = locale.as_str(), seconds = seconds.get())
            })
            .text_size(px(12.0))
            .line_height(px(17.0))
            .tabular_nums()
            .text_color(caption)
        }))
        .child(dynamic(move || {
            let status = store.voice_status.get();
            let full_label = match status {
                VoiceInputStatus::Idle => nsh_core::t!("voice.input", locale = locale.as_str()),
                VoiceInputStatus::Recording => nsh_core::t!("voice.input.stop", locale = locale.as_str()),
                VoiceInputStatus::Transcribing => nsh_core::t!("voice.input.cancel", locale = locale.as_str()),
            };
            let label = if is_terminal() && status == VoiceInputStatus::Idle {
                nsh_core::t!("voice.short", locale = locale.as_str())
            } else {
                full_label.clone()
            };
            let key = key.clone();
            match status {
                VoiceInputStatus::Idle => ui::icon_btn()
                    .icon(IconName::MicOutline16)
                    .label(label)
                    .tooltip_label(Some(SharedString::from(full_label)))
                    .variant(ui::ButtonVariant::Ghost)
                    .size(ui::ButtonSize::Md)
                    .tone(ui::IconTone::Primary)
                    .disabled(move || store.importing_history.get())
                    .on_press(move || store.toggle_voice_input(&key))
                    .into_element(),
                VoiceInputStatus::Recording => {
                    let label_for_button = label.to_owned();
                    let label_for_tip = label.to_owned();
                    let mut halo = view()
                        .absolute()
                        .inset(px(0.0))
                        .rounded_full()
                        .bg(move || primary().opacity(0.2));
                    if motion_allowed() {
                        halo = halo.animation(
                            KeyframeAnimation::new(Keyframes::Pulse)
                                .duration(1800.0)
                                .easing([0.42, 0.0, 0.58, 1.0]),
                        );
                    }
                    button()
                        .on_press(move || store.toggle_voice_input(&key))
                        .accessibility_label(label_for_button)
                        .tooltip(ui::tooltip_bubble(label_for_tip, Placement::Top))
                        .cursor(Cursor::Pointer)
                        .size(px(34.0))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .bg(AdaptiveColor::TRANSPARENT)
                        .focus_visible(focus_ring)
                        .child(
                            view()
                                .relative()
                                .size(px(26.0))
                                .items_center()
                                .justify_center()
                                .child(halo)
                                .child(
                                    view()
                                        .absolute()
                                        .inset(px(2.0))
                                        .rounded_full()
                                        .bg(move || primary().opacity(0.75)),
                                )
                                .child(
                                    ui::icon(IconName::MicFill16)
                                        .size(px(16.0))
                                        .text_color(move || AdaptiveColor::new(white(), white())),
                                ),
                        )
                        .into_element()
                }
                VoiceInputStatus::Transcribing => {
                    let label_for_button = label.to_owned();
                    let label_for_tip = label.to_owned();
                    button()
                        .on_press(move || store.toggle_voice_input(&key))
                        .accessibility_label(label_for_button)
                        .tooltip(ui::tooltip_bubble(label_for_tip, Placement::Top))
                        .cursor(Cursor::Pointer)
                        .size(px(34.0))
                        .rounded_full()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(ghost_hover))
                        .focus_visible(focus_ring)
                        .child(ui::spinner_small())
                        .into_element()
                }
            }
        }))
}

fn attachments_row(
    store: AppStore,
    key: String,
    attachments: Memo<Vec<crate::storage::db::DraftAttachment>>,
) -> impl IntoElement {
    scroll()
        .horizontal()
        .scrollbar(false)
        .cursor(Cursor::Default)
        .w_full()
        .child(
            view()
                .flex_row()
                .items_end()
                .gap(px(10.0))
                .px(px(12.0))
                .pt(px(12.0))
                .child(each(
                    attachments,
                    |attachment| attachment.id.clone(),
                    move |attachment, _| attachment_card(store, key.clone(), attachment),
                )),
        )
}

fn overlay_color(alpha: f32) -> AdaptiveColor {
    AdaptiveColor::new(black().opacity(alpha), black().opacity(alpha))
}

fn attachment_remove_button(
    store: AppStore,
    key: String,
    id: String,
    label: String,
    invalid: bool,
    hovered: Signal<bool>,
) -> impl IntoElement {
    button()
        .on_press(move || store.remove_draft_attachment(&key, &id))
        .accessibility_label(label)
        .cursor(Cursor::Pointer)
        .absolute()
        .top(px(4.0))
        .right(px(4.0))
        .z_index(1)
        .size(px(18.0))
        .rounded_full()
        .items_center()
        .justify_center()
        .bg(move || if invalid { destructive() } else { contrast_fill() })
        .text_color(move || if invalid { primary_fg() } else { primary_inverted() })
        .opacity(move || {
            if invalid || hovered.get() || crate::app::layout::is_mobile() {
                1.0_f32
            } else {
                0.0_f32
            }
        })
        .transition_opacity()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .child(ui::icon(IconName::CloseFill14).size(px(14.0)))
}

fn attachment_card(
    store: AppStore,
    key: String,
    attachment: ReadSignal<crate::storage::db::DraftAttachment>,
) -> impl IntoElement {
    let id = attachment.with(|a| a.id.clone());
    let name = attachment.with(|a| a.name.clone());
    let size = attachment.with(|a| a.size);
    let is_image = attachment.with(|a| a.is_image);
    let id_task = id.clone();
    let task = computed(move || store.upload_task(&id_task));
    let id_preview = id.clone();
    let preview = computed(move || store.previews.with(|previews| previews.get(&id_preview).cloned()));
    let locale = store.locale();
    let hovered = signal(false);
    let retry_id = id.clone();
    let remove_id = id.clone();
    let remove_key = key.clone();
    if is_image {
        let retry_key = key.clone();
        let remove_label = nsh_core::t!("remove.attachment", locale = locale.as_str()).to_owned();
        let name_for_image = name.clone();
        let click_id = id.clone();
        let click_name = name.clone();
        view()
            .relative()
            .size(px(64.0))
            .flex_shrink_0()
            .rounded(px(16.0))
            .border_1()
            .border_color(move || {
                if matches!(task.get(), Some(UploadTask::Failed { .. })) {
                    destructive()
                } else {
                    border()
                }
            })
            .bg(skeleton)
            .overflow_hidden()
            .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
            .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
            .on_press(move || {
                if matches!(task.get_untracked(), Some(UploadTask::Ready(_))) {
                    store.open_message_file(&click_id, &click_name);
                }
            })
            .cursor(move || {
                if matches!(task.get(), Some(UploadTask::Ready(_))) {
                    Cursor::Pointer
                } else {
                    Cursor::Default
                }
            })
            .child(
                when(
                    move || preview.with(Option::is_some),
                    move || {
                        image(move || preview.with(|value| value.clone().unwrap_or_default()))
                            .size(px(64.0))
                            .object_fit(ResizeMode::Cover)
                            .label(name_for_image.clone())
                    },
                )
                .otherwise(move || {
                    view()
                        .size(px(64.0))
                        .items_center()
                        .justify_center()
                        .child(
                            ui::icon(IconName::ImageIcon)
                                .size(px(28.0))
                                .text_color(tertiary),
                        )
                }),
            )
            .child(when(
                move || matches!(task.get(), Some(UploadTask::Uploading)),
                || {
                    view()
                        .absolute()
                        .inset(px(0.0))
                        .items_center()
                        .justify_center()
                        .bg(overlay_color(0.3))
                        .child(
                            ui::spin(
                                ui::icon(IconName::LoadingOutline16)
                                    .size(px(16.0))
                                    .text_color(move || AdaptiveColor::new(white(), white())),
                            ),
                        )
                },
            ))
            .child(dynamic(move || {
                let Some(UploadTask::Failed {
                    key: error_key,
                    param,
                    retryable,
                }) = task.get()
                else {
                    return view().into_element();
                };
                let error_text = crate::app::store::draft_error_text(store, &error_key, param.as_deref());
                let show_reason = error_key != "upload.file.status.failed";
                if retryable {
                    let retry_label = nsh_core::t!("upload.retry", locale = locale.as_str(), message = error_text);
                    let retry_key = retry_key.clone();
                    let retry_id = retry_id.clone();
                    button()
                        .on_press(move || store.retry_draft_attachment(&retry_key, &retry_id))
                        .accessibility_label(retry_label)
                        .cursor(Cursor::Pointer)
                        .absolute()
                        .inset(px(0.0))
                        .items_center()
                        .justify_center()
                        .gap(px(1.0))
                        .p(px(3.0))
                        .bg(overlay_color(0.48))
                        .child(
                            ui::icon(IconName::RefreshOutline16)
                                .size(px(18.0))
                                .text_color(move || AdaptiveColor::new(white(), white())),
                        )
                        .child(
                            text(if show_reason { error_text } else { String::new() })
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_center()
                                .text_color(move || AdaptiveColor::new(white(), white()))
                                .number_of_lines(2),
                        )
                        .into_element()
                } else {
                    view()
                        .absolute()
                        .inset(px(0.0))
                        .justify_end()
                        .items_center()
                        .pb(px(7.0))
                        .px(px(3.0))
                        .bg(overlay_color(0.24))
                        .child(
                            text(if show_reason { error_text } else { String::new() })
                                .text_size(px(11.0))
                                .line_height(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_center()
                                .text_color(move || AdaptiveColor::new(white(), white()))
                                .number_of_lines(2),
                        )
                        .into_element()
                }
            }))
            .child(dynamic(move || {
                let invalid = matches!(
                    task.get(),
                    Some(UploadTask::Failed {
                        retryable: false,
                        ..
                    })
                );
                attachment_remove_button(
                    store,
                    remove_key.clone(),
                    remove_id.clone(),
                    remove_label.clone(),
                    invalid,
                    hovered,
                )
                .into_element()
            }))
            .into_element()
    } else {
        let file_icon = ui::file_icon(&name);
        let name_for_doc = name.clone();
        let retry_key = key.clone();
        let retry_id = id.clone();
        let remove_label = nsh_core::t!("remove.attachment", locale = locale.as_str()).to_owned();
        let ext = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_uppercase())
            .unwrap_or_else(|| "FILE".to_owned());
        view()
            .relative()
            .flex_row()
            .items_center()
            .w(px(240.0))
            .h(px(64.0))
            .flex_shrink_0()
            .pl(px(14.0))
            .pr(px(24.0))
            .rounded(px(16.0))
            .border_1()
            .border_color(move || {
                if matches!(task.get(), Some(UploadTask::Failed { .. })) {
                    destructive()
                } else {
                    border()
                }
            })
            .bg(input_major)
            .overflow_hidden()
            .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
            .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
            .on_press(move || {
                if matches!(
                    task.get_untracked(),
                    Some(UploadTask::Failed {
                        retryable: true,
                        ..
                    })
                ) {
                    store.retry_draft_attachment(&retry_key, &retry_id);
                }
            })
            .cursor(move || {
                if matches!(
                    task.get(),
                    Some(UploadTask::Failed {
                        retryable: true,
                        ..
                    })
                ) {
                    Cursor::Pointer
                } else {
                    Cursor::Default
                }
            })
            .child(
                view()
                    .size(px(28.0))
                    .mr(px(10.0))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .text_color(tertiary)
                    .child(dynamic(move || match task.get() {
                        Some(UploadTask::Uploading) => ui::spin(
                            ui::icon(IconName::LoadingOutline16)
                                .size(px(16.0))
                                .text_color(tertiary),
                        )
                        .into_element(),
                        Some(UploadTask::Failed { retryable: true, .. }) => ui::icon(
                            IconName::RefreshOutline16,
                        )
                        .size(px(18.0))
                        .text_color(muted_fg)
                        .into_element(),
                        _ => ui::icon(file_icon).size(px(28.0)).into_element(),
                    })),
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
                    .child(dynamic(move || {
                        let failed = matches!(task.get(), Some(UploadTask::Failed { .. }));
                        let description = match task.get() {
                            Some(UploadTask::Uploading) => {
                                nsh_core::t!("upload.file.status.uploading", locale = locale.as_str()).to_owned()
                            }
                            Some(UploadTask::Failed { key, param, .. }) => {
                                crate::app::store::draft_error_text(store, &key, param.as_deref())
                            }
                            _ => format!("{ext} {}", crate::app::store::format_bytes(size)),
                        };
                        text(description)
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(move || if failed { destructive() } else { tertiary() })
                            .number_of_lines(1)
                            .into_element()
                    })),
            )
            .child(dynamic(move || {
                let invalid = matches!(
                    task.get(),
                    Some(UploadTask::Failed {
                        retryable: false,
                        ..
                    })
                );
                attachment_remove_button(
                    store,
                    remove_key.clone(),
                    remove_id.clone(),
                    remove_label.clone(),
                    invalid,
                    hovered,
                )
                .into_element()
            }))
            .into_element()
    }
}
