use nsh_base::button;
use nsh_core::prelude::*;

use crate::app::store::{AppStore, HistorySearchStatus};
use crate::domain::search::{
    SearchFile, SearchResult, SearchRole, SearchSegment, format_search_time,
};
use crate::domain::types::now_ms;
use crate::ui::{self, IconName, theme::*};

pub fn is_active(store: AppStore) -> bool {
    !store
        .history_search_input
        .with(|input| input.trim().is_empty())
        || store
            .history_search
            .with(|state| state.status != HistorySearchStatus::Idle)
}

pub fn search_bar(store: AppStore) -> impl IntoElement {
    let locale = store.locale();
    let focused = signal(false);
    let input_ref = nsh_core::element::element_ref();
    let has_query = computed(move || !store.history_search_input.get().is_empty());
    view()
        .test_id("history-search-bar")
        .relative()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full()
        .h(px(38.0))
        .pl(px(10.0))
        .pr(px(4.0))
        .rounded(px(19.0))
        .border_1()
        .border_color(move || if focused.get() { primary() } else { border() })
        .bg(move || control_fill(input_major()))
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .on_press(move || input_ref.focus())
        .child(
            ui::icon(IconName::SearchOutline16)
                .size(px(16.0))
                .text_color(tertiary),
        )
        .child(
            nsh_core::element::input()
                .element_ref(&input_ref)
                .test_id("history-search-input")
                .value(move || store.history_search_input.get())
                .on_change(move |text: &str| store.set_history_search_input(text.to_owned()))
                .on_focus(move || {
                    focused.try_set(true);
                })
                .on_blur(move || {
                    focused.try_set(false);
                })
                .on_key_press(move |key: &str| {
                    if key == "Escape" {
                        store.clear_history_search();
                    }
                })
                .placeholder(nsh_core::t!("history.search.hint", locale = locale.as_str()))
                .auto_correct(false)
                .auto_capitalize(AutoCapitalize::None)
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .px(px(0.0))
                .py(px(0.0))
                .border(px(0.0))
                .bg(AdaptiveColor::TRANSPARENT)
                .text_size(px(13.0))
                .line_height(px(20.0))
                .text_color(fg)
                .placeholder_color(move || color(tertiary()))
                .caret_color(move || color(primary())),
        )
        .child(when(move || has_query.get(), move || {
            ui::icon_btn()
                .icon(IconName::CloseOutline16)
                .icon_size(14.0)
                .label(nsh_core::t!("history.search.clear", locale = locale.as_str()))
                .tooltip(false)
                .variant(ui::ButtonVariant::Ghost)
                .size(ui::ButtonSize::Xs)
                .on_press(move || store.clear_history_search())
        }))
}

pub fn results_content(store: AppStore) -> impl IntoElement {
    let locale = store.locale();
    let results = computed(move || store.history_search.with(|state| state.results.clone()));
    let has_results = computed(move || store.history_search.with(|state| !state.results.is_empty()));
    let show_skeleton = computed(move || {
        store
            .history_search
            .with(|state| state.results.is_empty() && state.status.is_loading())
    });
    let show_empty = computed(move || {
        store.history_search.with(|state| {
            state.results.is_empty()
                && !state.status.is_loading()
                && state.status != HistorySearchStatus::Idle
        })
    });
    view()
        .test_id("history-search-content")
        .relative()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .child(
            scroll()
                .test_id("history-search-scroll")
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .child(
                    view()
                        .flex_col()
                        .w_full()
                        .pl(px(2.0))
                        .pr(px(14.0))
                        .pt(px(4.0))
                        .pb(px(16.0))
                        .child(when(move || show_skeleton.get(), move || loading_skeleton(store, locale)))
                        .child(when(move || show_empty.get(), move || {
                            dynamic(move || empty_state(store, locale))
                        }))
                        .child(when(move || has_results.get(), move || {
                            view()
                                .test_id("history-search-results")
                                .flex_col()
                                .w_full()
                                .child(each(
                                    results,
                                    |result| result.key.clone(),
                                    move |result, _| {
                                        view().w_full().child(dynamic(move || {
                                            result_row(store, result.with(|result| result.clone()))
                                        }))
                                    },
                                ))
                        }))
                        .child(dynamic(move || footer(store, locale))),
                ),
        )
}

fn loading_skeleton(store: AppStore, locale: nsh_core::platform::Locale) -> AnyElement {
    let mut rows = view()
        .test_id("history-search-skeleton")
        .flex_col()
        .w_full()
        .gap(px(2.0));
    for _ in 0..4 {
        rows = rows.child(
            view()
                .flex_row()
                .items_start()
                .gap(px(8.0))
                .w_full()
                .px(px(6.0))
                .py(px(8.0))
                .child(
                    view()
                        .size(px(28.0))
                        .rounded_full()
                        .flex_shrink_0()
                        .bg(skeleton),
                )
                .child(
                    view()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(6.0))
                        .pt(px(1.0))
                        .child(
                            view()
                                .h(px(12.0))
                                .w(relative(0.62))
                                .rounded(px(5.0))
                                .bg(skeleton),
                        )
                        .child(
                            view()
                                .h(px(10.0))
                                .w_full()
                                .rounded(px(5.0))
                                .bg(skeleton),
                        )
                        .child(
                            view()
                                .h(px(10.0))
                                .w(relative(0.78))
                                .rounded(px(5.0))
                                .bg(skeleton),
                        ),
                ),
        );
    }
    let slow = computed(move || store.history_search.with(|state| state.slow));
    rows = rows.child(when(move || slow.get(), move || {
        text(nsh_core::t!("history.search.long.time", locale = locale.as_str()))
            .w_full()
            .px(px(6.0))
            .py(px(8.0))
            .text_size(px(12.0))
            .line_height(px(18.0))
            .text_color(tertiary)
            .text_center()
    }));
    rows.into_element()
}

fn empty_state(store: AppStore, locale: nsh_core::platform::Locale) -> AnyElement {
    let status = store.history_search.with(|state| state.status);
    if status == HistorySearchStatus::Idle {
        return view().into_element();
    }
    let (message, can_retry, test_id) = match status {
        HistorySearchStatus::Failed => (
            nsh_core::t!("history.search.fail", locale = locale.as_str()).to_owned(),
            true,
            "history-search-error",
        ),
        HistorySearchStatus::RateLimited => (
            nsh_core::t!("history.search.limit", locale = locale.as_str()).to_owned(),
            true,
            "history-search-limit",
        ),
        HistorySearchStatus::Timeout => (
            nsh_core::t!("history.search.timeout", locale = locale.as_str()).to_owned(),
            true,
            "history-search-timeout",
        ),
        HistorySearchStatus::SuccessMore => {
            let load_more =
                nsh_core::t!("history.search.load.more", locale = locale.as_str()).to_owned();
            let message = crate::translate_args(
                locale,
                "history.search.no.result",
                &[("action", &load_more)],
            );
            (message, true, "history-search-empty")
        }
        HistorySearchStatus::InvalidQuery | HistorySearchStatus::SuccessEnd => (
            nsh_core::t!("history.search.empty", locale = locale.as_str()).to_owned(),
            false,
            "history-search-empty",
        ),
        _ => return view().into_element(),
    };
    let is_warning = matches!(
        status,
        HistorySearchStatus::InvalidQuery | HistorySearchStatus::SuccessEnd
    );
    let mut col = view()
        .test_id(test_id)
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .w_full()
        .px(px(12.0))
        .py(px(28.0))
        .child(
            ui::icon(if is_warning {
                IconName::WarningOutline16
            } else {
                IconName::SearchWarningOutline16
            })
            .size(px(22.0))
            .text_color(tertiary),
        )
        .child(
            text(message)
                .text_size(px(13.0))
                .line_height(px(20.0))
                .text_color(tertiary)
                .text_center(),
        );
    if can_retry {
        col = col.child(
            ui::btn()
                .test_id("history-search-retry")
                .variant(ui::ButtonVariant::Outline)
                .size(ui::ButtonSize::Sm)
                .on_press(move || store.load_more_history_search())
                .child(
                    text(nsh_core::t!("history.search.retry", locale = locale.as_str()))
                        .text_size(px(13.0))
                        .line_height(px(20.0)),
                ),
        );
    }
    col.into_element()
}

fn footer(store: AppStore, locale: nsh_core::platform::Locale) -> AnyElement {
    let (empty, status, slow) = store
        .history_search
        .with(|state| (state.results.is_empty(), state.status, state.slow));
    if empty {
        return view().into_element();
    }
    match status {
        HistorySearchStatus::Searching
        | HistorySearchStatus::LoadingMore => {
            let mut row = view()
                .test_id("history-search-footer-loading")
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .w_full()
                .px(px(8.0))
                .py(px(10.0))
                .child(ui::spinner_small());
            if slow {
                row = row.child(
                    text(nsh_core::t!("history.search.long.time", locale = locale.as_str()))
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(tertiary),
                );
            }
            row.into_element()
        }
        HistorySearchStatus::SuccessMore => button()
            .test_id("history-search-load-more")
            .on_press(move || store.load_more_history_search())
            .flex_row()
            .items_center()
            .justify_center()
            .w_full()
            .h(px(36.0))
            .rounded(px(10.0))
            .bg(AdaptiveColor::TRANSPARENT)
            .text_color(link)
            .hover(|s| s.bg(ghost_hover))
            .transition_colors()
            .duration(MOTION_INSTANT_MS)
            .focus_visible(focus_ring_inset)
            .child(
                text(nsh_core::t!("history.search.load.more", locale = locale.as_str()))
                    .text_size(px(13.0))
                    .line_height(px(20.0))
                    .font_weight(FontWeight::MEDIUM),
            )
            .into_element(),
        HistorySearchStatus::Failed
        | HistorySearchStatus::RateLimited
        | HistorySearchStatus::Timeout => {
            let message = match status {
                HistorySearchStatus::Failed => {
                    nsh_core::t!("history.search.more.fail", locale = locale.as_str()).to_owned()
                }
                HistorySearchStatus::RateLimited => {
                    nsh_core::t!("history.search.limit", locale = locale.as_str()).to_owned()
                }
                _ => nsh_core::t!("history.search.timeout", locale = locale.as_str()).to_owned(),
            };
            view()
                .test_id("history-search-footer-error")
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .w_full()
                .px(px(8.0))
                .py(px(8.0))
                .child(
                    text(message)
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(tertiary)
                        .text_center(),
                )
                .child(
                    button()
                        .on_press(move || store.load_more_history_search())
                        .h(px(28.0))
                        .px(px(10.0))
                        .rounded(px(8.0))
                        .bg(AdaptiveColor::TRANSPARENT)
                        .text_color(link)
                        .hover(|s| s.bg(ghost_hover))
                        .focus_visible(focus_ring_inset)
                        .child(
                            text(nsh_core::t!("history.search.retry", locale = locale.as_str()))
                                .text_size(px(12.0))
                                .line_height(px(18.0)),
                        ),
                )
                .into_element()
        }
        _ => view().into_element(),
    }
}

fn highlighted_text(
    segments: Vec<SearchSegment>,
    size: f32,
    line_height: f32,
    weight: FontWeight,
    base: AdaptiveColor,
    max_lines: Option<u32>,
) -> AnyElement {
    let mut element = text("")
        .w_full()
        .text_size(px(size))
        .line_height(px(line_height))
        .font_weight(weight)
        .text_color(move || base)
        .selectable(false);
    for segment in segments {
        let mut span = text(segment.text)
            .text_size(px(size))
            .line_height(px(line_height))
            .font_weight(weight);
        if segment.highlighted {
            span = span
                .bg(ghost_active_fill)
                .text_color(link)
                .rounded(px(4.0));
        } else {
            span = span.text_color(move || base);
        }
        element = element.child(span);
    }
    if let Some(lines) = max_lines {
        element = element.number_of_lines(lines);
    }
    element.into_element()
}

fn tag(label: String, icon_name: Option<IconName>) -> AnyElement {
    let mut tag = view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .h(px(18.0))
        .px(px(5.0))
        .rounded(px(5.0))
        .bg(markdown_tag)
        .flex_shrink_0();
    if let Some(icon_name) = icon_name {
        tag = tag.child(
            ui::icon(icon_name)
                .size(px(12.0))
                .text_color(tertiary),
        );
    }
    tag.child(
        text(label)
            .text_size(px(11.0))
            .line_height(px(16.0))
            .text_color(tertiary),
    )
    .into_element()
}

fn file_chip(file: SearchFile) -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .h(px(18.0))
        .max_w(px(112.0))
        .px(px(5.0))
        .rounded(px(5.0))
        .bg(markdown_tag)
        .flex_shrink_0()
        .child(
            ui::icon(ui::file_icon(&file.name))
                .size(px(12.0))
                .text_color(tertiary),
        )
        .child(
            text(file.name)
                .min_w(px(0.0))
                .number_of_lines(1)
                .text_size(px(11.0))
                .line_height(px(16.0))
                .text_color(tertiary),
        )
        .into_element()
}

fn avatar(result: &SearchResult) -> AnyElement {
    let (bg_color, glyph) = match (result.is_title, result.role) {
        (_, Some(SearchRole::User)) => (
            bubble(),
            ui::icon(IconName::UserOutline16)
                .size(px(14.0))
                .text_color(link)
                .into_element(),
        ),
        (_, Some(SearchRole::Assistant)) => (
            ghost_active_fill(),
            ui::icon(IconName::WhaleLogo)
                .size(px(21.0))
                .text_color(primary)
                .into_element(),
        ),
        _ => (
            ghost_active_fill(),
            ui::icon(IconName::NewChatOutline20)
                .size(px(14.0))
                .text_color(link)
                .into_element(),
        ),
    };
    view()
        .size(px(28.0))
        .rounded_full()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .bg(move || bg_color)
        .child(glyph)
        .into_element()
}

fn result_row(store: AppStore, result: SearchResult) -> AnyElement {
    let locale = store.locale();
    let title_plain = result.title_plain();
    let title_label = if title_plain.trim().is_empty() {
        nsh_core::t!("untitled.chat", locale = locale.as_str()).to_owned()
    } else {
        title_plain
    };
    let title_segments = if result.title_plain().trim().is_empty() {
        vec![SearchSegment {
            text: title_label.clone(),
            highlighted: false,
        }]
    } else {
        result.title.clone()
    };
    let content_plain = result.content_plain();
    let accessibility = if result.is_title {
        title_label
    } else {
        format!("{title_label} {content_plain}")
    };
    let remember = result.clone();
    let mut content = view()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(3.0))
        .child(
            view()
                .flex_row()
                .items_start()
                .gap(px(6.0))
                .w_full()
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(highlighted_text(
                            title_segments,
                            14.0,
                            20.0,
                            FontWeight::MEDIUM,
                            fg(),
                            Some(1),
                        )),
                )
                .child(
                    text(format_search_time(result.timestamp, now_ms(), locale))
                        .flex_shrink_0()
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(tertiary)
                        .tabular_nums(),
                ),
        );
    if let Some(segments) = result.content.clone() {
        content = content.child(highlighted_text(
            segments,
            13.0,
            19.0,
            FontWeight::NORMAL,
            muted_fg(),
            Some(3),
        ));
    }
    let mut meta = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(4.0))
        .w_full();
    let mut has_meta = false;
    if !result.is_title && result.total_branches > 1 {
        meta = meta.child(tag(
            format!("{}/{}", result.branch_index, result.total_branches),
            None,
        ));
        has_meta = true;
    }
    let file_count = result.files.len();
    for file in result.files.iter().take(2).cloned() {
        meta = meta.child(file_chip(file));
        has_meta = true;
    }
    if file_count > 2 {
        meta = meta.child(tag(format!("+{}", file_count - 2), None));
        has_meta = true;
    }
    if has_meta {
        content = content.child(meta);
    }
    button()
        .test_id("history-search-result")
        .accessibility_label(accessibility)
        .on_press(move || store.open_history_search_result(remember.clone()))
        .flex_row()
        .items_start()
        .justify_start()
        .gap(px(8.0))
        .w_full()
        .px(px(6.0))
        .py(px(8.0))
        .rounded(px(10.0))
        .cursor(Cursor::Pointer)
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(|s| s.bg(sidebar_hover))
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .focus_visible(focus_ring_inset)
        .child(avatar(&result))
        .child(content)
        .into_element()
}
