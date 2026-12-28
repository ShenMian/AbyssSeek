use nsh_base::{button, dialog};
use nsh_core::platform::Locale;
use nsh_core::prelude::*;

mod data;
mod fonts;
mod general;

use data::{data_settings, delete_all_confirm_body, import_confirm_body};
use fonts::fonts_settings;
use general::general_settings;
use crate::app::layout::is_mobile;
use crate::app::store::{AppStore, SettingsSection};
use crate::ui::{self, IconName, theme::*};

const SETTINGS_TABS: [(SettingsSection, IconName, &str); 3] = [
    (
        SettingsSection::General,
        IconName::SettingsOutline16,
        "setting.dialog.aside.general.option.label",
    ),
    (
        SettingsSection::Fonts,
        IconName::FontSizeOutline16,
        "setting.dialog.aside.fonts.option.label",
    ),
    (
        SettingsSection::Data,
        IconName::DataOutline16,
        "setting.dialog.aside.data.option.label",
    ),
];

fn settings_tab_items(store: AppStore, locale: Locale) -> [AnyElement; 3] {
    SETTINGS_TABS.map(|(section, icon_name, label_key)| {
        settings_nav_item(
            store,
            section,
            icon_name,
            nsh_core::t!(label_key, locale = locale.as_str()),
        )
        .into_element()
    })
}

fn settings_panels(store: AppStore) -> View {
    let general_selected = computed(move || {
        store
            .settings_section
            .with(|section| *section == SettingsSection::General)
    });
    let fonts_selected = computed(move || {
        store
            .settings_section
            .with(|section| *section == SettingsSection::Fonts)
    });
    let data_selected = computed(move || {
        store
            .settings_section
            .with(|section| *section == SettingsSection::Data)
    });
    view()
        .child(when(
            move || general_selected.get(),
            move || general_settings(store),
        ))
        .child(when(
            move || fonts_selected.get(),
            move || fonts_settings(store),
        ))
        .child(when(
            move || data_selected.get(),
            move || data_settings(store),
        ))
}

pub fn settings_overlay(store: AppStore) -> impl IntoElement {
    let locale = computed(move || store.locale());
    view()
        .child(dynamic(move || {
            let _ = locale.get();
            if is_mobile() || !store.settings_open.get() {
                return view().into_element();
            }
            untracked(settings_dialog_body).into_element()
        }))
        .child(dynamic(move || {
            let _ = locale.get();
            if store.import_confirm_path.with(Option::is_none) {
                return view().into_element();
            }
            untracked(import_confirm_body).into_element()
        }))
        .child(dynamic(move || {
            let _ = locale.get();
            if !store.history_delete_open.get() {
                return view().into_element();
            }
            untracked(delete_all_confirm_body).into_element()
        }))
}

#[component]
fn SettingsDialogBody() -> impl IntoElement {
    let store = use_context::<AppStore>().expect("AppStore is provided at the root");
    let locale = store.locale();
    let close = move || {
        if !store.history_deleting.with(|busy| *busy) {
            store.close_settings();
        }
    };
    let mut tabs = view()
        .w(px(if is_terminal() { 112.0 } else { 172.0 }))
        .h_full()
        .flex_shrink_0()
        .flex_col()
        .gap(px(4.0))
        .ml(px(-12.0))
        .mr(px(12.0))
        .mt(px(6.0))
        .pt(px(4.0))
        .role(AccessibilityRole::Tablist);
    for item in settings_tab_items(store, locale) {
        tabs = tabs.child(item);
    }
    dialog()
        .animation(ModalAnimation::Fade)
        .label(nsh_core::t!("settings", locale = locale.as_str()))
        .flex_1()
        .items_center()
        .justify_center()
        .p(px(16.0))
        .bg(backdrop)
        .backdrop_blur(px(2.0))
        .on_cancel(close)
        .child(
            view()
                .w_full()
                .max_w(px(760.0))
                .h(px(500.0))
                .max_h(relative(1.0))
                .flex_col()
                .rounded(px(24.0))
                .bg(layer_2)
                .shadow(modal_shadows())
                .inset_ring(px(1.0))
                .inset_ring_color(border_inverted)
                .overflow_hidden()
                .px(px(24.0))
                .pt(px(19.0))
                .pb(px(22.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .h(px(28.0))
                        .mb(px(if is_terminal() { 16.0 } else { 7.0 }))
                        .flex_shrink_0()
                        .child(
                            text(nsh_core::t!("settings", locale = locale.as_str()))
                                .text_base()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(fg)
                                .flex_1(),
                        )
                        .child(
                            ui::icon_btn()
                                .icon(IconName::CloseOutline16)
                                .label(nsh_core::t!("close", locale = locale.as_str()))
                                .variant(ui::ButtonVariant::Ghost)
                                .size(ui::ButtonSize::Sm)
                                .icon_size(14.0)
                                .tone(ui::IconTone::Primary)
                                .tooltip(false)
                                .disabled(move || store.history_deleting.get())
                                .on_press(move || store.close_settings())
                                .mr(px(-10.0)),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_1()
                        .min_h(px(0.0))
                        .child(tabs)
                        .child(
                            scroll()
                                .flex_1()
                                .min_w(px(0.0))
                                .h_full()
                                .mr(px(-24.0))
                                .role(AccessibilityRole::TabPanel)
                                .child(
                                    view()
                                        .px(px(24.0))
                                        .child(settings_panels(store)),
                                ),
                        ),
                ),
        )
}

fn settings_nav_item(
    store: AppStore,
    section: SettingsSection,
    icon_name: IconName,
    label: String,
) -> impl IntoElement {
    let selected = move || store.settings_section.with(|current| *current == section);
    button()
        .on_press(move || store.set_settings_section(section))
        .role(AccessibilityRole::Tab)
        .selected(selected)
        .selected_style(|s| s.bg(move || control_fill(ghost_active_fill())))
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(40.0))
        .mx(px(4.0))
        .px(px(10.0))
        .pl(px(8.0))
        .rounded(px(12.0))
        .hover(|s| {
            s.bg(move || {
                if selected() {
                    ghost_active_fill()
                } else {
                    ghost_hover()
                }
            })
        })
        .focus_visible(focus_ring_inset)
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .child(
            ui::icon(icon_name)
                .size(px(16.0))
                .text_color(move || if selected() { sidebar_active_fg() } else { fg() }),
        )
        .child(
            text(label)
                .text_size(px(14.0))
                .line_height(px(22.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if selected() && !is_terminal() { sidebar_active_fg() } else { fg() }),
        )
}

pub(super) fn setting_cell(
    label: impl IntoReactive<SharedString>,
    description: Option<SharedString>,
    status: impl IntoElement,
    action: impl IntoElement,
) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .min_h(px(60.0))
        .py(px(12.0))
        .child(
            view()
                .flex_col()
                .gap(px(4.0))
                .flex_1()
                .min_w(px(0.0))
                .pr(px(48.0))
                .child(
                    text(label)
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(fg),
                )
                .child(description.map(|description| {
                    text(description)
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(tertiary)
                }))
                .child(status),
        )
        .child(action)
}

pub(super) fn row_separator() -> View {
    view().h(px(1.0)).w_full().bg(border_thin)
}

pub(super) fn settings_card() -> View {
    view()
        .flex_col()
        .rounded(px(18.0))
        .bg(card)
        .border_1()
        .border_color(border_subtle)
        .px(px(14.0))
        .py(px(2.0))
        .overflow_hidden()
}

pub(super) fn status_line(status: Signal<Option<(String, bool)>>) -> impl IntoElement {
    dynamic(move || {
        let value = status.with(|value| value.clone());
        match value {
            Some((message, error)) => text(message)
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(move || if error { destructive() } else { tertiary() })
                .into_element(),
            None => view().into_element(),
        }
    })
}


pub(super) fn settings_pill_input(
    value: Signal<String>,
    placeholder: String,
    masked: bool,
    on_change: impl Fn(&str) + 'static,
    on_submit: impl Fn() + 'static,
    on_blur: impl Fn() + 'static,
) -> Input {
    let focused = signal(false);
    nsh_core::element::input()
        .value(move || value.get())
        .on_change(move |text: &str| {
            value.try_set(text.to_owned());
            on_change(text);
        })
        .on_focus(move || {
            focused.try_set(true);
        })
        .on_blur(move || {
            focused.try_set(false);
            on_blur();
        })
        .on_submit(move |_: &str| on_submit())
        .placeholder(placeholder)
        .masked(masked)
        .auto_correct(false)
        .auto_capitalize(AutoCapitalize::None)
        .w_full()
        .h(px(44.0))
        .pl(px(16.0))
        .pr(px(14.0))
        .rounded(px(22.0))
        .border_1()
        .border_color(move || if focused.get() { primary() } else { border() })
        .bg(AdaptiveColor::TRANSPARENT)
        .text_size(px(14.0))
        .line_height(px(22.0))
        .text_color(fg)
        .placeholder_color(move || color(caption()))
        .caret_color(move || color(link()))
        .selection_color(move || color(primary().opacity(0.24)))
}


pub fn mobile_settings_screen(store: AppStore) -> impl IntoElement {
    let locale = store.locale();
    let mut tabs = view()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_shrink_0()
        .px(px(16.0))
        .pb(px(8.0))
        .role(AccessibilityRole::Tablist);
    for item in settings_tab_items(store, locale) {
        tabs = tabs.child(item);
    }
    view()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .relative()
        .bg(settings_bg)
        .text_color(fg)
        .pt(move || px(safe_area().top.0))
        .pb(move || {
            let safe = safe_area().bottom;
            let keyboard = keyboard_height();
            if keyboard.0 > safe.0 { keyboard } else { safe }
        })
        .test_id("settings-page")
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(56.0))
                .px(px(8.0))
                .flex_shrink_0()
                .child(
                    ui::icon_btn()
                        .icon(IconName::ChevronLeftOutline20)
                        .label(nsh_core::t!("close", locale = locale.as_str()))
                        .variant(ui::ButtonVariant::Soft)
                        .size(ui::ButtonSize::Lg)
                        .icon_size(20.0)
                        .tooltip(false)
                        .disabled(move || store.history_deleting.get())
                        .on_press(move || store.close_settings()),
                )
                .child(
                    text(nsh_core::t!("settings", locale = locale.as_str()))
                        .flex_1()
                        .text_center()
                        .text_size(px(16.0))
                        .line_height(px(24.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(fg),
                )
                .child(view().size(px(44.0)).flex_shrink_0()),
        )
        .child(tabs)
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .role(AccessibilityRole::TabPanel)
                .child(
                    view()
                        .px(px(16.0))
                        .pt(px(4.0))
                        .pb(px(24.0))
                        .child(settings_panels(store)),
                ),
        )
}
