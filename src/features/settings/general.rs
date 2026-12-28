use nsh_base::{SelectItem, button};
use nsh_core::platform::Locale;
use nsh_core::prelude::*;

use super::{row_separator, setting_cell, settings_card};
use crate::app::layout::is_mobile;
use crate::app::store::AppStore;
use crate::domain::location::{all_region_codes, province_cities, provinces, region_display_name};
use crate::domain::settings::{NavStyle, ThemePreference, TtsVoice, UserLocation};
use crate::ui::{self, IconName, theme::*};

pub(super) fn general_settings(store: AppStore) -> impl IntoElement {
    let locale = store.locale();
    let chinese_system = nsh_core::element::locale().language() == "zh";
    view()
        .flex_col()
        .child(
            view()
                .flex_col()
                .pt(px(12.0))
                .pb(px(12.0))
                .child(
                    text(nsh_core::t!("avatar.menu.settings.dialog.theme.item.label", locale = locale.as_str()))
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tertiary),
                )
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(12.0))
                        .mt(px(8.0))
                        .role(AccessibilityRole::Radiogroup)
                        .label(nsh_core::t!("avatar.menu.settings.dialog.theme.item.label", locale = locale.as_str()))
                        .child(theme_option(
                            store,
                            ThemePreference::Light,
                            IconName::LightOutline16,
                            nsh_core::t!("avatar.menu.settings.dialog.theme.select.light.option", locale = locale.as_str()),
                        ))
                        .child(theme_option(
                            store,
                            ThemePreference::Dark,
                            IconName::DarkOutline16,
                            nsh_core::t!("avatar.menu.settings.dialog.theme.select.dark.option", locale = locale.as_str()),
                        ))
                        .child(theme_option(
                            store,
                            ThemePreference::System,
                            IconName::FollowsystemOutline16,
                            nsh_core::t!("avatar.menu.settings.dialog.theme.select.system.option", locale = locale.as_str()),
                        )),
                ),
        )
        .child(
            settings_card()
                .child(setting_cell(
                    nsh_core::t!("settings.nav.style", locale = locale.as_str()),
                    Some(SharedString::from(nsh_core::t!(
                        "settings.nav.style.description",
                        locale = locale.as_str()
                    ))),
                    view(),
                    ui::select_field()
                        .value(move || {
                            Some(SharedString::from(
                                store.settings.with(|settings| settings.nav_style).as_str(),
                            ))
                        })
                        .items(
                            NavStyle::ALL
                                .iter()
                                .map(|style| {
                                    SelectItem::new(
                                        style.as_str(),
                                        nsh_core::t!(style.label_key(), locale = locale.as_str()),
                                    )
                                })
                                .collect::<Vec<_>>(),
                        )
                        .placeholder(nsh_core::t!("settings.nav.style", locale = locale.as_str()))
                        .accessibility_label(nsh_core::t!("settings.nav.style", locale = locale.as_str()))
                        .on_change(move |next: &Option<SharedString>| {
                            if let Some(style) = next.as_deref().and_then(NavStyle::parse) {
                                store.set_nav_style(style);
                            }
                        }),
                ))
                .child(row_separator())
                .child(setting_cell(
                    nsh_core::t!("settings.locale.preference", locale = locale.as_str()),
                    None,
                    view(),
                    ui::select_field()
                        .value(move || {
                            Some(store.settings.with(|s| SharedString::from(s.locale.as_str().to_owned())))
                        })
                        .items(vec![
                            SelectItem::new("zh-CN", nsh_core::t!("settings.locale.zh.cn", locale = "zh-CN")),
                            SelectItem::new("en-US", nsh_core::t!("settings.locale.en.us", locale = "en-US")),
                        ])
                        .placeholder(nsh_core::t!("settings.locale.preference", locale = locale.as_str()))
                        .accessibility_label(nsh_core::t!("settings.locale.preference", locale = locale.as_str()))
                        .on_change(move |next: &Option<SharedString>| {
                            if let Some(locale) = next.as_deref().and_then(Locale::parse) {
                                store.set_locale(locale);
                            }
                        }),
                ))
                .child(row_separator())
                .child(setting_cell(
                    nsh_core::t!("settings.tts.voice", locale = locale.as_str()),
                    None,
                    view(),
                    ui::select_field()
                        .value(move || {
                            Some(SharedString::from(
                                store.settings.with(|s| s.tts_voice.as_str()),
                            ))
                        })
                        .items(vec![
                            SelectItem::new("stella", nsh_core::t!("settings.tts.voice.stella", locale = locale.as_str())),
                            SelectItem::new("tide", nsh_core::t!("settings.tts.voice.tide", locale = locale.as_str())),
                        ])
                        .placeholder(nsh_core::t!("settings.tts.voice", locale = locale.as_str()))
                        .accessibility_label(nsh_core::t!("settings.tts.voice", locale = locale.as_str()))
                        .on_change(move |next: &Option<SharedString>| {
                            if let Some(voice) = next.as_deref().and_then(TtsVoice::parse) {
                                store.set_tts_voice(voice);
                            }
                        }),
                ))
                .child(row_separator())
                .child(location_setting(store, locale, chinese_system)),
        )
}

fn theme_option(
    store: AppStore,
    preference: ThemePreference,
    icon_name: IconName,
    label: String,
) -> impl IntoElement {
    let selected = move || {
        store
            .settings
            .with(|settings| settings.theme_preference == preference)
    };
    button()
        .on_press(move || store.set_theme_preference(preference))
        .role(AccessibilityRole::Radio)
        .selected(selected)
        .selected_style(|s| {
            s.bg(move || control_fill(ghost_active_fill()))
                .border_color(ghost_active_border)
        })
        .flex_col()
        .items_center()
        .justify_between()
        .flex_1()
        .min_w(px(if is_terminal() { 0.0 } else if is_mobile() { 104.0 } else { 128.0 }))
        .h(px(82.0))
        .py(px(21.0))
        .px(px(if is_mobile() { 12.0 } else { 32.0 }))
        .rounded(px(16.0))
        .border_1()
        .border_color(border)
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(|s| {
            s.bg(move || {
                if selected() {
                    ghost_active_hover()
                } else {
                    custom("selector")
                }
            })
        })
        .focus_visible(focus_ring)
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .child(
            ui::icon(icon_name)
                .size(px(16.0))
                .text_color(move || if selected() { sidebar_active_fg() } else { fg() }),
        )
        .child(
            text(ui::choice_label(label.into(), selected))
                .text_size(px(14.0))
                .line_height(px(22.0))
                .text_color(move || if selected() { sidebar_active_fg() } else { fg() })
                .whitespace_nowrap(),
        )
}

fn location_setting(store: AppStore, locale: Locale, chinese_system: bool) -> impl IntoElement {
    if chinese_system {
        let province_list = provinces(locale);
        let province_options: Vec<SelectItem> = province_list
            .iter()
            .map(|(code, name, _)| SelectItem::new(*code, name.clone()))
            .collect();
        view()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(px(8.0))
            .min_h(px(60.0))
            .py(px(12.0))
            .child(
                text(nsh_core::t!("settings.location", locale = locale.as_str()))
                    .flex_1()
                    .min_w(px(120.0))
                    .pr(px(8.0))
                    .text_size(px(14.0))
                    .line_height(px(22.0))
                    .text_color(fg),
            )
            .child(
                view()
                    .flex_row()
                    .items_start()
                    .justify_end()
                    .gap(px(16.0))
                    .max_w(relative(1.0))
                    .child(
                        ui::select_field()
                            .w(px(159.0))
                            .value(move || {
                                store.settings.with(|s| {
                                    s.location
                                        .as_ref()
                                        .filter(|l| l.region == "CN")
                                        .and_then(|l| l.province.clone())
                                        .map(SharedString::from)
                                })
                            })
                            .items(province_options)
                            .placeholder(nsh_core::t!("settings.location.province", locale = locale.as_str()))
                            .accessibility_label(nsh_core::t!("settings.location.province", locale = locale.as_str()))
                            .on_change(move |next: &Option<SharedString>| {
                                if let Some(code) = next.as_deref() {
                                    store.set_location(Some(UserLocation {
                                        region: "CN".into(),
                                        province: Some(code.to_owned()),
                                        city: None,
                                    }));
                                }
                            }),
                    )
                    .child(
                        ui::select_field()
                            .w(px(120.0))
                            .min_w(px(120.0))
                            .disabled(move || {
                                let province = store.settings.with(|s| {
                                    s.location
                                        .as_ref()
                                        .filter(|l| l.region == "CN")
                                        .and_then(|l| l.province.clone())
                                });
                                province
                                    .as_deref()
                                    .is_none_or(|code| province_cities(code, locale).is_empty())
                            })
                            .value(move || {
                                let has_cities = store.settings.with(|s| {
                                    s.location
                                        .as_ref()
                                        .filter(|l| l.region == "CN")
                                        .and_then(|l| l.province.as_deref())
                                        .is_some_and(|code| !province_cities(code, locale).is_empty())
                                });
                                if !has_cities {
                                    return None;
                                }
                                store.settings.with(|s| {
                                    s.location
                                        .as_ref()
                                        .and_then(|l| l.city.clone())
                                        .map(SharedString::from)
                                })
                            })
                            .items(move || {
                                let province = store.settings.with(|s| {
                                    s.location
                                        .as_ref()
                                        .filter(|l| l.region == "CN")
                                        .and_then(|l| l.province.clone())
                                });
                                let mut items = province
                                    .as_deref()
                                    .map(|province| {
                                        province_cities(province, locale)
                                            .into_iter()
                                            .map(|(code, name)| SelectItem::new(code, name))
                                            .collect::<Vec<_>>()
                                    })
                                    .unwrap_or_default();
                                items.sort_by(|a, b| a.title.cmp(&b.title));
                                items
                            })
                            .placeholder(nsh_core::t!("settings.location.city", locale = locale.as_str()))
                            .accessibility_label(nsh_core::t!("settings.location.city", locale = locale.as_str()))
                            .on_change(move |next: &Option<SharedString>| {
                                let province = store.settings.with(|s| {
                                    s.location
                                        .as_ref()
                                        .filter(|l| l.region == "CN")
                                        .and_then(|l| l.province.clone())
                                });
                                if let (Some(province), Some(city)) = (province, next.as_deref()) {
                                    store.set_location(Some(UserLocation {
                                        region: "CN".into(),
                                        province: Some(province),
                                        city: Some(city.to_owned()),
                                    }));
                                }
                            }),
                    ),
            )
    } else {
        let mut region_list: Vec<(&'static str, String)> = all_region_codes()
            .iter()
            .map(|code| (*code, region_display_name(code, locale)))
            .collect();
        region_list.sort_by(|a, b| a.1.cmp(&b.1));
        let region_options: Vec<SelectItem> = region_list
            .into_iter()
            .map(|(code, label)| SelectItem::new(code, label))
            .collect();
        view()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(px(8.0))
            .min_h(px(60.0))
            .py(px(12.0))
            .child(
                text(nsh_core::t!("settings.location", locale = locale.as_str()))
                    .flex_1()
                    .min_w(px(120.0))
                    .pr(px(8.0))
                    .text_size(px(14.0))
                    .line_height(px(22.0))
                    .text_color(fg),
            )
            .child(
                ui::select_field()
                    .min_w(px(if is_terminal() { 232.0 } else { 0.0 }))
                    .max_w(px(285.0))
                    .value(move || {
                        store.settings.with(|s| {
                            s.location
                                .as_ref()
                                .map(|l| SharedString::from(l.region.clone()))
                        })
                    })
                    .items(region_options)
                    .placeholder(nsh_core::t!("settings.location.region", locale = locale.as_str()))
                    .accessibility_label(nsh_core::t!("settings.location.region", locale = locale.as_str()))
                    .on_change(move |next: &Option<SharedString>| {
                        if let Some(region) = next.as_deref() {
                            store.set_location(Some(UserLocation {
                                region: region.to_owned(),
                                province: None,
                                city: None,
                            }));
                        }
                    }),
            )
    }
}

