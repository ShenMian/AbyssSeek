use nsh_base::{SliderValue, slider};
use nsh_core::platform::Locale;
use nsh_core::prelude::*;

use super::{row_separator, setting_cell, settings_card, settings_pill_input};
use crate::app::store::AppStore;
use crate::domain::settings::{
    clamp_font_size_index, font_size_index_for_scale, font_size_percent, normalize_font_family,
};
use crate::ui::{self, IconName, theme::*};

pub(super) fn fonts_settings(store: AppStore) -> impl IntoElement {
    let locale = store.locale();
    view()
        .flex_col()
        .pt(px(12.0))
        .pb(px(12.0))
        .gap(px(12.0))
        .child(
            view()
                .flex_col()
                .gap(px(8.0))
                .child(
                    text(nsh_core::t!("settings.font.size", locale = locale.as_str()))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tertiary),
                )
                .child(font_size_preview(locale))
                .child(font_size_card(store, locale)),
        )
        .child(
            settings_card()
                .child(font_setting(store, locale, FontKind::Ui))
                .child(row_separator())
                .child(font_setting(store, locale, FontKind::Code)),
        )
}

fn font_size_preview(locale: Locale) -> impl IntoElement {
    let message_style = |label: String| {
        text(label)
            .text_size(px(16.0))
            .line_height(px(24.0))
            .text_color(fg)
    };
    view()
        .flex_col()
        .gap(px(12.0))
        .rounded(px(18.0))
        .border_1()
        .border_color(border_subtle)
        .bg(card)
        .p(px(16.0))
        .test_id("font-size-preview")
        .child(
            view().w_full().flex_row().justify_end().child(
                view()
                    .max_w(relative(0.86))
                    .px(px(16.0))
                    .py(px(10.0))
                    .rounded(px(20.0))
                    .bg(bubble)
                    .child(message_style(nsh_core::t!(
                        "settings.font.size.preview.user",
                        locale = locale.as_str()
                    ))),
            ),
        )
        .child(message_style(nsh_core::t!(
            "settings.font.size.preview.adjust",
            locale = locale.as_str()
        )))
        .child(message_style(nsh_core::t!(
            "settings.font.size.preview.feedback",
            locale = locale.as_str()
        )))
}

fn font_size_card(store: AppStore, locale: Locale) -> impl IntoElement {
    let follows_system = computed(move || store.settings.with(|settings| settings.font_size.is_none()));
    let effective_index = computed(move || match store.settings.with(|settings| settings.font_size) {
        Some(index) => clamp_font_size_index(usize::from(index)),
        None => font_size_index_for_scale(font_scale()),
    });
    let label = nsh_core::t!("settings.font.size", locale = locale.as_str()).to_owned();
    view()
        .flex_col()
        .rounded(px(18.0))
        .border_1()
        .border_color(border_subtle)
        .bg(card)
        .px(px(14.0))
        .py(px(2.0))
        .child(
            view()
                .flex_col()
                .gap(px(8.0))
                .py(px(14.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            ui::icon(IconName::FontSizeSmall16)
                                .w(px(16.0))
                                .h(px(26.0))
                                .text_color(tertiary),
                        )
                        .child(
                            slider()
                                .test_id("font-size-slider")
                                .accessibility_label(label)
                                .min(0.0)
                                .max(6.0)
                                .step(1.0)
                                .value(move || SliderValue::Single(effective_index.get() as f64))
                                .on_change(move |value: &SliderValue| {
                                    if let SliderValue::Single(value) = *value {
                                        let index = value.round().clamp(0.0, 6.0) as u8;
                                        store.set_font_size(Some(index));
                                    }
                                })
                                .flex_1()
                                .min_w(px(0.0))
                                .track_style(|s| s.w_full().h(px(26.0)).justify_center())
                                .indicator_style(move |s| {
                                    s.h(px(4.0))
                                        .rounded_full()
                                        .bg(move || custom("selector"))
                                })
                                .range_style(move |s| s.rounded_full().bg(primary))
                                .thumb_style(move |s| {
                                    s.size(px(18.0))
                                        .rounded_full()
                                        .bg(primary)
                                        .shadow_sm()
                                }),
                        )
                        .child(
                            ui::icon(IconName::FontSizeLarge16)
                                .w(px(16.0))
                                .h(px(26.0))
                                .text_color(tertiary),
                        ),
                )
                .child(
                    view().flex_row().justify_center().child(
                        text(move || format!("{}%", font_size_percent(effective_index.get())))
                            .test_id("font-size-percent")
                            .text_size(px(14.0))
                            .line_height(px(22.0))
                            .font_weight(FontWeight::MEDIUM)
                            .tabular_nums()
                            .text_color(fg),
                    ),
                ),
        )
        .child(row_separator())
        .child(setting_cell(
            nsh_core::t!("settings.font.follow.system", locale = locale.as_str()),
            None,
            view(),
            ui::switch_field()
                .checked(move || follows_system.get())
                .label("")
                .accessibility_label(Some(SharedString::from(nsh_core::t!(
                    "settings.font.follow.system",
                    locale = locale.as_str()
                ))))
                .on_change(move |next: &bool| {
                    if *next {
                        store.set_font_size(None);
                    } else {
                        store.set_font_size(Some(effective_index.get() as u8));
                    }
                }),
        ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontKind {
    Ui,
    Code,
}

fn font_setting(store: AppStore, locale: Locale, kind: FontKind) -> impl IntoElement {
    let (label_key, description_key, placeholder, test_id) = match kind {
        FontKind::Ui => (
            "settings.ui.font",
            "settings.ui.font.description",
            "Segoe UI, Microsoft YaHei UI, sans-serif",
            "ui-font-input",
        ),
        FontKind::Code => (
            "settings.code.font",
            "settings.code.font.description",
            "Cascadia Mono, Consolas, monospace",
            "code-font-input",
        ),
    };
    let initial = store
        .settings
        .with(|settings| match kind {
            FontKind::Ui => settings.ui_font.clone(),
            FontKind::Code => settings.code_font.clone(),
        })
        .unwrap_or_default();
    let draft = signal(initial);
    let error = signal(None::<String>);
    let save = move || {
        let Some(value) = draft.try_get() else {
            return;
        };
        match normalize_font_family(&value) {
            Ok(normalized) => {
                match kind {
                    FontKind::Ui => store.set_ui_font(normalized.clone()),
                    FontKind::Code => store.set_code_font(normalized.clone()),
                }
                draft.try_set(normalized.unwrap_or_default());
                error.try_set(None);
            }
            Err(_) => {
                error.try_set(Some(
                    nsh_core::t!("settings.font.invalid", locale = locale.as_str()).to_owned(),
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
                    text(nsh_core::t!(label_key, locale = locale.as_str()))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .text_color(fg),
                )
                .child(
                    text(nsh_core::t!(description_key, locale = locale.as_str()))
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(tertiary),
                ),
        )
        .child(
            settings_pill_input(
                draft,
                placeholder.to_owned(),
                false,
                move |_| {
                    error.try_set(None);
                },
                save_submit,
                save_blur,
            )
            .test_id(test_id),
        )
        .child(when(move || error.with(Option::is_some), move || {
            text(move || error.with(|value| value.clone().unwrap_or_default()))
                .text_size(px(12.0))
                .line_height(px(18.0))
                .text_color(destructive)
        }))
}

