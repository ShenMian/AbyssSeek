use nsh_base::dialog;
use nsh_core::{element::desktop::title_bar, prelude::*};

use crate::app::layout::{drawer_swipe_activation, is_mobile};
use crate::app::store::{AppStore, ToastKind};
use crate::features::chat::{session_view, welcome};
use crate::features::messages::preview_overlay;
use crate::features::search;
use crate::features::send_flight::send_flight_overlay;
use crate::features::settings::{mobile_settings_screen, settings_overlay};
use crate::features::sidebar::{DrawerMotion, collapsed_controls, drawer, sidebar};
use crate::ui::{self, IconName, theme::*};

pub fn shell(store: AppStore) -> impl IntoElement {
    let locale = computed(move || store.locale());
    let mobile = is_mobile();
    let frame_width = signal(if mobile { 390.0_f32 } else { 1200.0_f32 });
    let active_id = store.active_id;
    let dragging = signal(false);
    let drag_depth = signal(0u32);
    let drawer_motion = DrawerMotion::new();
    if mobile {
        on_back_press(move || handle_back(store, drawer_motion));
        let was_drawer_open = stored(false);
        effect(move || {
            let open = store.drawer_open.get();
            if was_drawer_open.replace(open) == open {
                return;
            }
            untracked(|| {
                if open {
                    drawer_motion.open();
                } else {
                    drawer_motion.reset_closed();
                }
            });
        });
    }
    effect(move || {
        let _ = active_id.get();
        store.close_search_panel();
    });
    effect(move || {
        let active = store.active_id.get();
        let flight_session = store
            .send_flight
            .with(|flight| flight.as_ref().map(|flight| flight.session_id.clone()));
        if flight_session.is_some() && flight_session != active {
            store.cancel_send_flight();
        }
    });
    effect(move || {
        let pending = store.pending_focus.get();
        let active = store.active_id.get();
        if pending.is_some()
            && active.is_some()
            && pending.as_ref().is_some_and(|focus| {
                active.as_deref() == Some(focus.session_id.as_str())
            })
        {
            store.cache.with(|_| ());
            store.resolve_pending_focus();
        }
    });
    view()
        .flex_col()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .relative()
        .font_family(move || store.ui_font_family())
        .bg(bg)
        .text_color(fg)
        .on_layout(move |bounds: &Bounds<Points>| {
            frame_width.set(bounds.size.width.0);
        })
        .on_file_drag_enter(move |_: &FileDragEvent| {
            drag_depth.update(|depth| *depth += 1);
            dragging.set(true);
        })
        .on_file_drag_leave(move || {
            drag_depth.update(|depth| *depth = depth.saturating_sub(1));
            if drag_depth.get_untracked() == 0 {
                dragging.set(false);
            }
        })
        .on_file_drop(move |event: &FileDropEvent| {
            drag_depth.set(0);
            dragging.set(false);
            let key = store.active_id.with(|id| id.clone()).unwrap_or_default();
            store.handle_drop(&key, event);
        })
        .child(dynamic(move || {
            let _ = locale.get();
            if mobile {
                let settings_open = store.settings_open.get();
                untracked(|| {
                    if settings_open {
                        mobile_settings_screen(store).into_element()
                    } else {
                        mobile_frame(store, frame_width, drawer_motion).into_element()
                    }
                })
            } else {
                untracked(|| frame(store, frame_width).into_element())
            }
        }))
        .child(settings_overlay(store))
        .child(delete_overlay(store))
        .child(preview_overlay(store))
        .child(dynamic(move || {
            if !mobile || store.settings_open.get() || !store.drawer_open.get() {
                return view().into_element();
            }
            untracked(|| drawer(store, frame_width, drawer_motion)).into_element()
        }))
        .child(dynamic(move || {
            if !mobile || store.settings_open.get() || store.drawer_open.get() {
                return view().into_element();
            }
            if store.search_panel.with(|state| state.entry.is_none()) {
                return view().into_element();
            }
            untracked(|| search::mobile_search_panel(store)).into_element()
        }))
        .child(send_flight_overlay(store))
        .child(toast_overlay(store))
        .child(when(
            move || dragging.get(),
            move || {
                let locale = store.locale();
                view()
                    .absolute()
                    .inset(px(0.0))
                    .z_index(1000)
                    .items_center()
                    .justify_center()
                    .pointer_events(PointerEvents::None)
                    .bg(drag_mask)
                    .backdrop_blur(px(10.0))
                    .child(
                        view()
                            .w_full()
                            .flex_col()
                            .items_center()
                            .px(px(40.0))
                            .pb(px(24.0))
                            .child(ui::icon(IconName::UploadIcon).w(px(115.0)).h(px(84.0)))
                            .child(
                                text(nsh_core::t!(
                                    "drag.file.to.upload",
                                    locale = locale.as_str()
                                ))
                                .mt(px(16.0))
                                .text_size(px(20.0))
                                .line_height(px(28.0))
                                .text_color(fg)
                                .text_center(),
                            )
                            .child(
                                text(nsh_core::t!(
                                    "drag.file.desc",
                                    locale = locale.as_str(),
                                    count = 50,
                                    size = 64
                                ))
                                .mt(px(16.0))
                                .text_size(px(14.0))
                                .line_height(px(22.0))
                                .text_color(tertiary)
                                .text_center(),
                            ),
                    )
            },
        ))
}

fn handle_back(store: AppStore, drawer_motion: DrawerMotion) -> bool {
    if store.preview.with(Option::is_some) {
        store.close_preview();
        return true;
    }
    if store.delete_target.with(Option::is_some) {
        store.close_delete_confirm();
        return true;
    }
    if store.history_delete_open.with(|open| *open) {
        store.cancel_delete_all();
        return true;
    }
    if store.import_confirm_path.with(Option::is_some) {
        store.cancel_import_confirm();
        return true;
    }
    if store.drawer_open.with(|open| *open) {
        drawer_motion.close(store);
        return true;
    }
    if store.settings_open.with(|open| *open) {
        if store.history_deleting.with(|busy| *busy) {
            return true;
        }
        store.close_settings();
        return true;
    }
    if store.rename_target.with(|target| target.is_some()) {
        store.close_rename();
        return true;
    }
    if store.search_panel.with(|state| state.entry.is_some()) {
        store.close_search_panel();
        return true;
    }
    false
}

fn mobile_frame(
    store: AppStore,
    frame_width: Signal<f32>,
    drawer_motion: DrawerMotion,
) -> impl IntoElement {
    let pan_value = drawer_motion.pan_value();
    view()
        .test_id("mobile-frame")
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .relative()
        .bg(bg)
        .text_color(fg)
        .pb(move || {
            let safe = safe_area().bottom;
            let keyboard = keyboard_height();
            if keyboard.0 > safe.0 { keyboard } else { safe }
        })
        .pan_activation(drawer_swipe_activation(PanDirection::Right))
        .pan_values(Some(&pan_value), None)
        .on_pan_start(move |_: &PanEvent| drawer_motion.start_open_drag(store))
        .on_pan_end(move |event: &PanEvent| drawer_motion.end_open_drag(event, store))
        .child(mobile_top_bar(store, frame_width))
        .child(chat_route(store, frame_width))
}

fn frame(store: AppStore, frame_width: Signal<f32>) -> View {
    let collapsed = computed(move || store.settings.with(|settings| settings.sider_collapsed));
    view()
        .flex_row()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .child(when(move || !collapsed.get(), move || sidebar(store)))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .relative()
                .flex_col()
                .bg(bg)
                .child(when(
                    move || collapsed.get(),
                    move || collapsed_controls(store),
                ))
                .child(when(
                    move || store.save_error.get(),
                    move || {
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .px(px(16.0))
                            .py(px(12.0))
                            .role(AccessibilityRole::Alert)
                            .child(
                                text(nsh_core::t!(
                                    "session.save.failed",
                                    locale = store.locale().as_str()
                                ))
                                .text_size(px(14.0))
                                .line_height(px(22.0))
                                .text_color(fg),
                            )
                            .child(
                                ui::btn()
                                    .variant(ui::ButtonVariant::Outline)
                                    .size(ui::ButtonSize::Sm)
                                    .disabled(move || store.importing_history.get())
                                    .child(
                                        text(nsh_core::t!(
                                            "retry",
                                            locale = store.locale().as_str()
                                        ))
                                        .text_size(px(14.0))
                                        .line_height(px(22.0)),
                                    )
                                    .on_press(move || store.retry_save_sessions()),
                            )
                    },
                ))
                .child(when(
                    move || store.active_id.get().is_some(),
                    move || top_bar(store),
                ))
                .child(chat_route(store, frame_width)),
        )
        .child(when(
            move || store.search_panel.with(|state| state.entry.is_some()),
            move || search::search_panel(store, frame_width),
        ))
}

fn title_text(store: AppStore) -> Memo<SharedString> {
    computed(move || {
        let Some(active) = store.active_id.get() else {
            return SharedString::from("");
        };
        let title = store.sessions.with(|sessions| {
            sessions
                .iter()
                .find(|session| session.id == active)
                .map(|session| {
                    if session.title.is_empty() {
                        nsh_core::t!("untitled.chat", locale = store.locale().as_str()).to_owned()
                    } else {
                        session.title.clone()
                    }
                })
                .unwrap_or_default()
        });
        SharedString::from(title)
    })
}

fn chat_route(store: AppStore, frame_width: Signal<f32>) -> View {
    let active_loaded = computed(move || {
        store
            .active_id
            .get()
            .is_some_and(|id| store.cache.with(|cache| cache.contains_key(&id)))
    });
    // The last session that finished loading. While the active one is
    // still loading it stays on screen instead of a blank surface.
    let shown_id = signal(None::<String>);
    effect(move || {
        match store.active_id.get() {
            Some(active) if active_loaded.get() => shown_id.set(Some(active)),
            None => shown_id.set(None),
            Some(_) => {
                if let Some(shown) = shown_id.get_untracked()
                    && !store.cache.with(|cache| cache.contains_key(&shown))
                {
                    shown_id.set(None);
                }
            }
        }
    });
    view()
        .flex_1()
        .min_h(px(0.0))
        .relative()
        .child(dynamic(move || {
            if !store.ready.get() {
                return if store.init_error.get() {
                    error_view(
                        nsh_core::t!("session.list.load.failed", locale = store.locale().as_str())
                            .to_owned(),
                        nsh_core::t!("retry", locale = store.locale().as_str()).to_owned(),
                        move || store.retry_initialize(),
                    )
                    .into_element()
                } else {
                    view().flex_1().bg(bg).into_element()
                };
            }
            if store.session_error.get() && store.active_id.get().is_some() && !active_loaded.get()
            {
                return error_view(
                    nsh_core::t!("session.load.failed", locale = store.locale().as_str())
                        .to_owned(),
                    nsh_core::t!("retry", locale = store.locale().as_str()).to_owned(),
                    move || {
                        if let Some(id) = store.active_id.get() {
                            store.select_session(id);
                        }
                    },
                )
                .into_element();
            }
            if let Some(active) = store.active_id.get() {
                if active_loaded.get() {
                    return session_view(store, active, frame_width).into_element();
                }
                if let Some(shown) = shown_id.get() {
                    return session_view(store, shown, frame_width).into_element();
                }
                return view().flex_1().bg(bg).into_element();
            }
            welcome(store, frame_width).into_element()
        }))
}

fn top_bar(store: AppStore) -> impl IntoElement {
    let title = title_text(store);
    view()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(TITLE_BAR_HEIGHT))
        .flex_shrink_0()
        .window_drag(true)
        .pl(px(18.0))
        .pr(move || title_bar().right + px(12.0))
        .pt(px(12.0))
        .bg(bg)
        .child(
            text(move || title.get().to_string())
                .relative()
                // 3px is the original pill's offset; 3 more centers it on the
                // sidebar header's 48px row (6px top padding + 24).
                .top(px(-6.0))
                .ml(move || {
                    let shift = if store.settings.with(|settings| settings.sider_collapsed) {
                        113.0
                    } else {
                        0.0
                    };
                    px(shift - 11.0)
                })
                .max_w(px(480.0))
                .min_w(px(0.0))
                .px(px(12.0))
                .py(px(8.0))
                .text_size(px(14.0))
                .line_height(px(22.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg)
                .number_of_lines(1),
        )
}

fn mobile_top_bar(store: AppStore, _frame_width: Signal<f32>) -> impl IntoElement {
    let locale = store.locale();
    let title = title_text(store);
    view()
        .flex_col()
        .flex_shrink_0()
        .w_full()
        .bg(bg)
        .pt(move || px(safe_area().top.0))
        .child(
            view()
                .test_id("mobile-top-bar")
                .flex_row()
                .items_center()
                .gap_2()
                .w_full()
                .h(px(56.0))
                .pl(move || px(safe_area().left.0 + 6.0))
                .pr(move || px(safe_area().right.0 + 12.0))
                .child(
                    ui::icon_btn()
                        .icon(IconName::MenuOutline20)
                        .icon_size(20.0)
                        .label(nsh_core::t!("mobile.open.drawer", locale = locale.as_str()))
                        .variant(ui::ButtonVariant::Ghost)
                        .size(ui::ButtonSize::Lg)
                        .on_press(move || store.open_drawer()),
                )
                .child(view().flex_1().min_w(px(0.0)).child(dynamic(move || {
                    if store.active_id.get().is_none() {
                        return view().into_element();
                    }
                    text(move || title.get().to_string())
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .number_of_lines(1)
                        .into_element()
                })))
                .child(
                    view().test_id("mobile-new-chat").flex_shrink_0().child(
                        ui::icon_btn()
                            .icon(IconName::NewChatOutline20)
                            .icon_size(20.0)
                            .label(nsh_core::t!("new.chat", locale = locale.as_str()))
                            .variant(ui::ButtonVariant::Ghost)
                            .size(ui::ButtonSize::Lg)
                            .on_press(move || store.new_chat()),
                    ),
                ),
        )
}

pub(crate) fn error_view(
    message: String,
    retry_label: String,
    retry: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .gap_4()
        .role(AccessibilityRole::Summary)
        .child(
            text(message)
                .text_size(px(14.0))
                .line_height(px(22.0))
                .text_color(muted_fg)
                .text_center(),
        )
        .child(
            ui::btn()
                .variant(ui::ButtonVariant::Outline)
                .size(ui::ButtonSize::Md)
                .child(text(retry_label).text_size(px(14.0)).line_height(px(22.0)))
                .on_press(retry),
        )
}

pub(crate) fn delete_overlay(store: AppStore) -> impl IntoElement {
    let locale = computed(move || store.locale());
    dynamic(move || {
        let _ = locale.get();
        if store.delete_target.with(Option::is_none) {
            return view().into_element();
        }
        untracked(delete_dialog_body).into_element()
    })
}

#[component]
fn DeleteDialogBody() -> impl IntoElement {
    let store = use_context::<AppStore>().expect("AppStore is provided at the root");
    let locale = store.locale();
    dialog()
        .animation(ModalAnimation::Fade)
        .label(nsh_core::t!(
            "delete.session.modal.content.title",
            locale = locale.as_str()
        ))
        .flex_1()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .bg(backdrop)
        .backdrop_blur(px(2.0))
        .on_cancel(move || store.close_delete_confirm())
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
                    text(nsh_core::t!(
                        "delete.session.modal.content.title",
                        locale = locale.as_str()
                    ))
                    .text_size(px(16.0))
                    .line_height(px(24.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(fg)
                    .mb(px(12.0)),
                )
                .child(
                    text(nsh_core::t!(
                        "delete.session.with.files.description",
                        locale = locale.as_str()
                    ))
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
                                .variant(ui::ButtonVariant::Outline)
                                .size(ui::ButtonSize::Lg)
                                .disabled(move || store.delete_session_busy.get())
                                .on_press(move || store.close_delete_confirm())
                                .child(
                                    text(nsh_core::t!("cancel", locale = locale.as_str()))
                                        .text_size(px(14.0))
                                        .line_height(px(22.0)),
                                ),
                        )
                        .child(
                            ui::btn()
                                .variant(ui::ButtonVariant::Danger)
                                .size(ui::ButtonSize::Lg)
                                .disabled(move || {
                                    store.delete_session_busy.get() || store.importing_history.get()
                                })
                                .on_press(move || store.confirm_delete())
                                .child(
                                    text(nsh_core::t!("delete", locale = locale.as_str()))
                                        .text_size(px(14.0))
                                        .line_height(px(22.0))
                                        .font_weight(FontWeight::MEDIUM),
                                ),
                        ),
                ),
        )
}

pub(crate) fn toast_overlay(store: AppStore) -> impl IntoElement {
    let is_error = computed(move || {
        matches!(
            store.toast.with(|toast| toast.as_ref().map(|t| t.kind)),
            Some(ToastKind::Error)
        )
    });
    when(
        move || store.toast.with(Option::is_some),
        move || {
            view()
                .absolute()
                .top(move || {
                    if !crate::app::layout::is_mobile() {
                        px(40.0)
                    } else {
                        px(safe_area().top.0 + 16.0)
                    }
                })
                .left(px(0.0))
                .right(px(0.0))
                .items_center()
                .z_index(100)
                .pointer_events(PointerEvents::None)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .max_w(px(480.0))
                        .px(px(18.0))
                        .py(px(12.0))
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(border_inverted)
                        .bg(toast_bg)
                        .shadow(toast_shadows())
                        .role(AccessibilityRole::Summary)
                        .child(when(
                            move || is_error.get(),
                            || {
                                view()
                                    .text_color(destructive)
                                    .child(ui::icon(IconName::ToastError16))
                            },
                        ))
                        .child(
                            text(move || {
                                store.toast.with(|toast| {
                                    toast.as_ref().map(|t| t.text.clone()).unwrap_or_default()
                                })
                            })
                            .text_size(px(14.0))
                            .line_height(px(22.0))
                            .text_color(toast_fg),
                        ),
                )
        },
    )
}
