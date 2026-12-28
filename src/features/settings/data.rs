use nsh_base::{button, dialog};
use nsh_core::platform::Locale;
use nsh_core::prelude::*;

use super::{row_separator, setting_cell, settings_card, settings_pill_input, status_line};
use crate::app::store::AppStore;
use crate::ui::{self, IconName, theme::*};

pub(super) fn data_settings(store: AppStore) -> impl IntoElement {
    view()
        .flex_col()
        .pt(px(4.0))
        .child(
            settings_card()
                .child(dynamic(move || {
                    let locale = store.locale();
                    api_origin_setting(store, locale).into_element()
                }))
                .child(row_separator())
                .child(dynamic(move || {
                    let locale = store.locale();
                    api_key_setting(store, locale).into_element()
                }))
                .child(row_separator())
                .child(dynamic(move || {
                    let locale = store.locale();
                    data_location_row(store, locale).into_element()
                }))
                .child(row_separator())
                .child(dynamic(move || {
                    let locale = store.locale();
                    import_setting(store, locale).into_element()
                }))
                .child(row_separator())
                .child(dynamic(move || {
                    let locale = store.locale();
                    export_setting(store, locale).into_element()
                }))
                .child(row_separator())
                .child(dynamic(move || {
                    let locale = store.locale();
                    delete_all_setting(store, locale).into_element()
                })),
        )
}

fn data_location_row(store: AppStore, locale: Locale) -> impl IntoElement {
    let path = store.data_dir().display().to_string();
    setting_cell(
        nsh_core::t!("settings.data.location", locale = locale.as_str()),
        Some(SharedString::from(nsh_core::t!("settings.data.location.description", locale = locale.as_str()))),
        text(path)
            .selectable(true)
            .text_size(px(12.0))
            .line_height(px(18.0))
            .font_family(move || store.code_font_family())
            .text_color(tertiary)
            .number_of_lines(2),
        view(),
    )
}

fn api_origin_setting(store: AppStore, locale: Locale) -> impl IntoElement {
    let initial = store.settings.with(|s| s.api_origin.clone());
    let origin = signal(initial);
    let error = signal(None::<String>);
    let save = move || {
        let Some(value) = origin.try_get() else {
            return;
        };
        match store.set_api_origin(&value) {
            Ok(normalized) => {
                origin.try_set(normalized);
                error.try_set(None);
            }
            Err(_) => {
                error.try_set(Some(
                    nsh_core::t!("api.origin.invalid", locale = locale.as_str()).to_owned(),
                ));
            }
        }
    };
    let save_submit = save;
    let save_blur = save;
    view()
        .flex_col()
        .gap(px(8.0))
        .py(px(12.0))
        .child(
            view()
                .flex_col()
                .gap(px(4.0))
                .child(
                    text(nsh_core::t!("api.origin", locale = locale.as_str()))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(fg),
                )
                .child(
                    text(nsh_core::t!("settings.api.origin.description", locale = locale.as_str()))
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(tertiary),
                ),
        )
        .child(
            settings_pill_input(
                origin,
                nsh_core::t!("api.origin.placeholder", locale = locale.as_str()).to_owned(),
                false,
                move |_| {
                    error.try_set(None);
                },
                save_submit,
                save_blur,
            )
            .test_id("api-origin-input"),
        )
        .child(when(move || error.with(Option::is_some), move || {
            text(move || error.with(|value| value.clone().unwrap_or_default()))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(destructive)
        }))
}

fn submit_api_key(store: AppStore) {
    let key = store.api_key_draft.with(|value| value.trim().to_owned());
    if key.is_empty() || store.api_key_verifying.get_untracked() {
        return;
    }
    store.api_key_verifying.set(true);
    store.api_key_failure.set(None);
    spawn(async move {
        match store.verify_and_save_api_key(key).await {
            Ok(()) => {
                store.api_key_draft.set(String::new());
                store.api_key_editing.set(false);
                store.api_key_failure.set(None);
            }
            Err(message) => store.api_key_failure.set(Some(message)),
        }
        store.api_key_verifying.set(false);
    });
}

fn api_key_setting(store: AppStore, locale: Locale) -> impl IntoElement {
    let focused = signal(false);
    let show_input = computed(move || {
        !store.settings.with(|s| s.has_api_key()) || store.api_key_editing.get()
    });
    let masked = computed(move || {
        let length = store
            .settings
            .with(|s| s.api_key.as_deref().unwrap_or("").chars().count());
        "*".repeat(length)
    });
    view()
        .flex_col()
        .gap(px(8.0))
        .py(px(12.0))
        .min_h(px(60.0))
        .child(
            text(nsh_core::t!("settings.api.key", locale = locale.as_str()))
                .text_size(px(14.0))
                .line_height(px(22.0))
                .text_color(fg),
        )
        .child(when(move || !show_input.get(), move || {
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(44.0))
                .pl(px(16.0))
                .pr(px(10.0))
                .rounded(px(28.0))
                .bg(login_input)
                .child(
                    text(move || masked.get())
                        .text_size(px(14.0))
                        .line_height(px(24.0))
                        .text_color(caption)
                        .number_of_lines(1)
                        .selectable(false),
                )
                .child(
                    ui::icon_btn()
                        .icon(IconName::EditOutline16)
                        .label(nsh_core::t!("api.key.edit", locale = locale.as_str()))
                        .variant(ui::ButtonVariant::Ghost)
                        .size(ui::ButtonSize::Xs)
                        .tone(ui::IconTone::Primary)
                        .on_press(move || {
                            store.api_key_failure.set(None);
                            store.api_key_editing.set(true);
                        }),
                )
        }))
        .child(when(show_input, move || {
            view()
                .flex_col()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .h(px(44.0))
                        .px(px(14.0))
                        .rounded(px(22.0))
                        .border_1()
                        .border_color(move || if focused.get() { primary() } else { border() })
                        .transition_colors()
                        .duration(MOTION_INSTANT_MS)
                        .ease_bezier(0.4, 0.0, 0.2, 1.0)
                        .child(
                            nsh_core::element::input()
                                .value(move || store.api_key_draft.get())
                                .on_change(move |text: &str| store.api_key_draft.set(text.to_owned()))
                                .on_focus(move || {
                                    focused.try_set(true);
                                })
                                .on_blur(move || {
                                    focused.try_set(false);
                                    if store.settings.with(|s| s.has_api_key())
                                        && store.api_key_draft.with(|v| v.trim().is_empty())
                                    {
                                        store.api_key_editing.set(false);
                                    }
                                })
                                .on_submit(move |_: &str| submit_api_key(store))
                                .test_id("api-key-input")
                                .placeholder(nsh_core::t!("api.key.placeholder", locale = locale.as_str()))
                                .masked(true)
                                .auto_focus(true)
                                .auto_correct(false)
                                .auto_capitalize(AutoCapitalize::None)
                                .flex_1()
                                .min_w(px(0.0))
                                .h_full()
                                .px(px(0.0))
                                .border(px(0.0))
                                .bg(AdaptiveColor::TRANSPARENT)
                                .text_size(px(14.0))
                                .line_height(px(24.0))
                                .text_color(fg)
                                .placeholder_color(move || color(caption()))
                                .caret_color(move || color(link())),
                        )
                        .child(when(
                            move || !store.api_key_draft.with(|value| value.trim().is_empty()),
                            move || {
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .child(
                                        view()
                                            .w(px(1.0))
                                            .h(px(20.0))
                                            .flex_shrink_0()
                                            .bg(border),
                                    )
                                    .child(
                                        button()
                                            .on_press(move || submit_api_key(store))
                                            .disabled(move || store.api_key_verifying.get())
                                            .px(px(0.0))
                                            .py(px(0.0))
                                            .text_size(px(14.0))
                                            .line_height(px(22.0))
                                            .text_color(move || {
                                                if store.api_key_verifying.get() {
                                                    caption()
                                                } else {
                                                    link()
                                                }
                                            })
                                            .focus_visible(focus_ring)
                                            .child(text(move || {
                                                if store.api_key_verifying.get() {
                                                    nsh_core::t!("api.key.verifying", locale = locale.as_str())
                                                } else {
                                                    nsh_core::t!("confirm", locale = locale.as_str())
                                                }
                                            })
                                            .text_size(px(14.0))
                                            .line_height(px(22.0))),
                                    )
                            },
                        )),
                )
        }))
        .child(when(
            move || show_input.get() && store.api_key_failure.with(Option::is_some),
            move || {
                text(move || store.api_key_failure.with(|value| value.clone().unwrap_or_default()))
                    .text_size(px(12.0))
                    .line_height(px(18.0))
                    .text_color(destructive)
            },
        ))
}

fn import_setting(store: AppStore, locale: Locale) -> impl IntoElement {
    let pick_import = move || {
        if store.history_busy() {
            return;
        }
        let picked = file_dialog()
            .title(nsh_core::t!("history.import", locale = locale.as_str()))
            .filter(nsh_core::file_dialog::FileFilter::new(
                "ZIP archive",
                ["zip"],
            ))
            .open_file();
        spawn(async move {
            let Ok(Some(path)) = picked.await else {
                return;
            };
            store.open_import_confirm(path);
        });
    };
    let core_busy = move || store.importing_history.get() || store.history_deleting.get();
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .py(px(12.0))
        .min_h(px(60.0))
        .child(
            view()
                .flex_col()
                .gap(px(4.0))
                .flex_1()
                .min_w(px(200.0))
                .pr(px(48.0))
                .child(
                    text(nsh_core::t!("history.import", locale = locale.as_str()))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(fg),
                )
                .child(
                    text(nsh_core::t!("history.import.description", locale = locale.as_str()))
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(tertiary),
                )
                .child(status_line(store.import_status)),
        )
        .child(
            ui::btn()
                .variant(ui::ButtonVariant::Outline)
                .size(ui::ButtonSize::Md)
                .px(px(13.0))
                .disabled(core_busy)
                .on_press(pick_import)
                .child(dynamic(move || {
                    if store.importing_history.get() {
                        ui::spin(
                            ui::icon(IconName::LoadingOutline16)
                                .size(px(16.0))
                                .text_color(fg),
                        )
                        .into_element()
                    } else {
                        view()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(ui::icon(IconName::UploadOutline14).size(px(14.0)))
                            .child(text(nsh_core::t!("import", locale = locale.as_str())).text_size(px(14.0)).line_height(px(22.0)))
                            .into_element()
                    }
                })),
        )
        .child(when(
            move || {
                store
                    .import_progress
                    .with(|progress| progress.is_some_and(|(_, total)| total != 0))
            },
            move || {
                dynamic(move || {
                    let Some((processed, total)) =
                        store.import_progress.with(|progress| *progress)
                    else {
                        return view().into_element();
                    };
                    if total == 0 {
                        return view().into_element();
                    }
                    let ratio = (processed as f32 / total as f32).clamp(0.0, 1.0);
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .text_size(px(11.0))
                        .line_height(px(14.0))
                        .tabular_nums()
                        .text_color(tertiary)
                        .child(
                            view()
                                .w_full()
                                .flex_1()
                                .mr(px(12.0))
                                .h(px(4.0))
                                .rounded(px(2.0))
                                .bg(move || custom("history-track"))
                                .role(AccessibilityRole::Progressbar)
                                .label(nsh_core::t!("history.import", locale = locale.as_str()))
                                .accessibility_value(Some(nsh_core::AccessibilityValue {
                                    min: Some(0.0),
                                    max: Some(total as f32),
                                    now: Some(processed as f32),
                                    ..Default::default()
                                }))
                                .child(
                                    view()
                                        .h_full()
                                        .w(relative(ratio))
                                        .rounded(px(2.0))
                                        .bg(primary),
                                ),
                        )
                        .child(text(format!("{processed} / {total}")))
                        .into_element()
                })
            },
        ))
}

fn export_setting(store: AppStore, locale: Locale) -> impl IntoElement {
    let core_busy = move || store.importing_history.get() || store.history_deleting.get();
    setting_cell(
        nsh_core::t!("export.all.label", locale = locale.as_str()),
        Some(SharedString::from(nsh_core::t!("history.export.description", locale = locale.as_str()))),
        status_line(store.export_status),
        ui::btn()
            .variant(ui::ButtonVariant::Outline)
            .size(ui::ButtonSize::Md)
            .disabled(move || {
                core_busy()
                    || store.exporting_history.get()
                    || store.sessions.with(Vec::is_empty)
            })
            .child(ui::icon(IconName::DownloadOutline16).size(px(14.0)))
            .child(text(nsh_core::t!("export", locale = locale.as_str())).text_size(px(14.0)).line_height(px(22.0)))
            .on_press(move || store.export_history()),
    )
}

fn delete_all_setting(store: AppStore, locale: Locale) -> impl IntoElement {
    let core_busy = move || store.importing_history.get() || store.history_deleting.get();
    setting_cell(
        nsh_core::t!("delete.all.sessions", locale = locale.as_str()),
        None,
        view(),
        ui::btn()
            .variant(ui::ButtonVariant::DangerOutline)
            .size(ui::ButtonSize::Md)
            .disabled(core_busy)
            .child(text(nsh_core::t!("delete", locale = locale.as_str())).text_size(px(14.0)).line_height(px(22.0)))
            .on_press(move || store.open_delete_all()),
    )
}

struct ConfirmDialogCopy {
    title: String,
    description: String,
    cancel_label: String,
    confirm_label: String,
    confirm_variant: ui::ButtonVariant,
}

fn confirm_dialog_shell(
    copy: ConfirmDialogCopy,
    cancel_disabled: impl Fn() -> bool + Copy + 'static,
    confirm_disabled: impl Fn() -> bool + Copy + 'static,
    on_cancel: impl Fn() + Copy + 'static,
    on_confirm: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let ConfirmDialogCopy {
        title,
        description,
        cancel_label,
        confirm_label,
        confirm_variant,
    } = copy;
    let cancel_ref = nsh_core::element::element_ref();
    effect(move || cancel_ref.focus());
    dialog()
        .animation(ModalAnimation::Fade)
        .label(title.clone())
        .flex_1()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .bg(backdrop)
        .backdrop_blur(px(2.0))
        .on_cancel(move || {
            if !cancel_disabled() {
                on_cancel();
            }
        })
        .child(
            view()
                .w_full()
                .max_w(px(380.0))
                .flex_col()
                .px(px(24.0))
                .py(px(22.0))
                .rounded(px(24.0))
                .bg(layer_2)
                .shadow(modal_shadows())
                .inset_ring(px(1.0))
                .inset_ring_color(border_inverted)
                .child(
                    text(title)
                        .text_size(px(16.0))
                        .line_height(px(24.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .mb(px(12.0)),
                )
                .child(
                    text(description)
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(muted_fg),
                )
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .mt(px(20.0))
                        .child(
                            ui::btn()
                                .element_ref(&cancel_ref)
                                .variant(ui::ButtonVariant::Outline)
                                .size(ui::ButtonSize::Md)
                                .disabled(cancel_disabled)
                                .child(
                                    text(cancel_label)
                                        .text_size(px(14.0))
                                        .line_height(px(22.0)),
                                )
                                .on_press(on_cancel),
                        )
                        .child(
                            ui::btn()
                                .variant(confirm_variant)
                                .size(ui::ButtonSize::Md)
                                .disabled(confirm_disabled)
                                .child(
                                    text(confirm_label)
                                        .text_size(px(14.0))
                                        .line_height(px(22.0))
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .on_press(on_confirm),
                        ),
                ),
        )
}

#[component]
pub(super) fn ImportConfirmBody() -> impl IntoElement {
    let store = use_context::<AppStore>().expect("AppStore is provided at the root");
    let locale = store.locale();
    confirm_dialog_shell(
        ConfirmDialogCopy {
            title: nsh_core::t!("history.import.confirm.title", locale = locale.as_str()).to_owned(),
            description: nsh_core::t!("history.import.confirm.description", locale = locale.as_str())
                .to_owned(),
            cancel_label: nsh_core::t!("cancel", locale = locale.as_str()),
            confirm_label: nsh_core::t!("history.import.confirm", locale = locale.as_str())
                .to_owned(),
            confirm_variant: ui::ButtonVariant::DangerOutline,
        },
        || false,
        || false,
        move || store.cancel_import_confirm(),
        move || store.confirm_import(),
    )
}

#[component]
pub(super) fn DeleteAllConfirmBody() -> impl IntoElement {
    let store = use_context::<AppStore>().expect("AppStore is provided at the root");
    let locale = store.locale();
    let deleting = computed(move || store.history_deleting.get());
    let cancel_ref = nsh_core::element::element_ref();
    effect(move || cancel_ref.focus());
    dialog()
        .animation(ModalAnimation::Fade)
        .label(nsh_core::t!("delete.all.sessions.modal.title", locale = locale.as_str()))
        .flex_1()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .bg(backdrop)
        .backdrop_blur(px(2.0))
        .on_cancel(move || {
            if !store.history_deleting.get() {
                store.cancel_delete_all();
            }
        })
        .child(
            view()
                .w_full()
                .max_w(px(380.0))
                .flex_col()
                .px(px(24.0))
                .py(px(22.0))
                .rounded(px(24.0))
                .bg(layer_2)
                .shadow(modal_shadows())
                .inset_ring(px(1.0))
                .inset_ring_color(border_inverted)
                .child(
                    text(nsh_core::t!("delete.all.sessions.modal.title", locale = locale.as_str()))
                        .text_size(px(16.0))
                        .line_height(px(24.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .mb(px(12.0)),
                )
                .child(
                    text(nsh_core::t!("delete.all.sessions.modal.description", locale = locale.as_str()))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(muted_fg),
                )
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .mt(px(20.0))
                        .child(
                            ui::btn()
                                .element_ref(&cancel_ref)
                                .variant(ui::ButtonVariant::Outline)
                                .size(ui::ButtonSize::Md)
                                .disabled(move || deleting.get())
                                .child(
                                    text(nsh_core::t!("cancel", locale = locale.as_str()))
                                        .text_size(px(14.0))
                                        .line_height(px(22.0)),
                                )
                                .on_press(move || store.cancel_delete_all()),
                        )
                        .child(
                            ui::btn()
                                .variant(ui::ButtonVariant::Danger)
                                .size(ui::ButtonSize::Md)
                                .disabled(move || deleting.get())
                                .child(
                                    text(move || {
                                        if deleting.get() {
                                            nsh_core::t!("history.deleting", locale = locale.as_str()).to_owned()
                                        } else {
                                            nsh_core::t!("delete.all.sessions", locale = locale.as_str()).to_owned()
                                        }
                                    })
                                    .text_size(px(14.0))
                                    .line_height(px(22.0))
                                    .font_weight(FontWeight::MEDIUM),
                                )
                                .on_press(move || store.delete_all_sessions()),
                        ),
                ),
        )
}
