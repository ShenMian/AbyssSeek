use nsh_base::{ButtonElement, button, hover_card, link};
use nsh_core::{element::desktop::title_bar, prelude::*};

use crate::app::store::AppStore;
use crate::domain::view::{
    FindStep, OpenStep, PageItem, ReadLinkStep, ReplyView, SearchStep, Source, ToolStatus,
};
use crate::ui::{self, IconName, theme::*};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceCardVariant {
    Panel,
    Hover,
}

fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn citation_badge(index: usize, store: AppStore) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .test_id("source-card-badge")
        .h(px(18.0))
        .px(px(6.0))
        .rounded(px(11.0))
        .inset_ring(px(0.5))
        .inset_ring_color(border_subtle)
        .bg(markdown_placeholder)
        .child(
            text(format!("{index}"))
                .font_family(move || store.code_font_family())
                .text_size(px(12.0))
                .line_height(px(18.0))
                .font_weight(FontWeight::NORMAL)
                .text_color(fg)
                .tabular_nums(),
        )
}

fn format_published_at(value: Option<&str>) -> String {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return String::new();
    };
    if let Ok(timestamp) = value.parse::<jiff::Timestamp>() {
        let zoned = timestamp.to_zoned_datetime(jiff::tz::TimeZone::system());
        return format!("{:04}/{:02}/{:02}", zoned.year(), zoned.month(), zoned.day());
    }
    if let Ok(date) = value.parse::<jiff::civil::Date>() {
        return format!("{:04}/{:02}/{:02}", date.year(), date.month(), date.day());
    }
    value.to_owned()
}

fn site_logo(url: Option<String>, size: f32, ring: bool, active: bool) -> AnyElement {
    let url = url.filter(|value| !value.trim().is_empty());
    let state = signal(0u8);
    let mut root = view()
        .relative()
        .size(px(size))
        .rounded(px(size))
        .overflow_hidden()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .bg(markdown_citation);
    if ring {
        root = root
            .border_1()
            .border_color(move || if active { ghost_hover() } else { bg() });
        if !active {
            root = root.group_hover(|s| s.border_color(ghost_hover));
        }
    }
    if let Some(url) = url {
        root = root
            .child(
                image(url)
                    .size(px(size))
                    .object_fit(ResizeMode::Cover)
                    .opacity(move || if state.get() == 1 { 1.0_f32 } else { 0.0_f32 })
                    .on_load(move |_: &Size<DevicePixels>| state.set(1))
                    .on_error(move |_: &str| state.set(2)),
            )
            .child(dynamic(move || {
                if state.get() != 2 {
                    return view().into_element();
                }
                view()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .items_center()
                    .justify_center()
                    .child(
                        ui::icon(IconName::LinkOutline14)
                            .size(px(size * 0.7))
                            .text_color(tertiary),
                    )
                    .into_element()
            }));
    } else {
        root = root.child(
            ui::icon(IconName::LinkOutline14)
                .size(px(size * 0.7))
                .text_color(tertiary),
        );
    }
    root.into_element()
}

fn site_thumbnails(sources: &[Source], lead_margin: bool, active: bool) -> View {
    let mut group = view().flex_row().items_center().flex_shrink_0();
    if lead_margin {
        group = group.ml(px(6.0));
    }
    for (index, source) in sources.iter().take(4).enumerate() {
        let mut item = view();
        if index > 0 {
            item = item.ml(px(-4.0));
        }
        item = item.child(site_logo(source.site_icon.clone(), 16.0, true, active));
        group = group.child(item);
    }
    group
}

fn source_card_content(source: &Source, variant: SourceCardVariant, store: AppStore) -> View {
    let in_panel = variant == SourceCardVariant::Panel;
    let date = format_published_at(source.published_at.as_deref());
    let site_name = collapse_whitespace(&source.site_name);
    let title_text = collapse_whitespace(&source.title);
    let has_site = !site_name.is_empty();
    let has_date = !date.is_empty();
    let secondary = move || {
        if in_panel {
            tertiary()
        } else {
            muted_fg()
        }
    };
    let meta_size = if in_panel { 13.0 } else { 12.0 };
    let meta_line = if in_panel { 20.0 } else { 17.0 };
    let meta_weight = if in_panel {
        FontWeight::NORMAL
    } else {
        FontWeight::MEDIUM
    };
    let mut meta = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .test_id("source-card-meta")
        .pt(if in_panel { px(2.0) } else { px(0.0) });
    meta = meta.child(site_logo(source.site_icon.clone(), 18.0, false, false));
    if has_site {
        meta = meta.child(
            text(site_name)
                .text_size(px(meta_size))
                .line_height(px(meta_line))
                .font_weight(meta_weight)
                .text_color(secondary)
                .number_of_lines(1)
                .min_w(px(0.0))
                .flex_shrink(1.0)
                .test_id("source-card-site"),
        );
    }
    if has_site && has_date {
        meta = meta.child(
            view()
                .w(px(1.0))
                .h(px(12.0))
                .mx(px(3.0))
                .bg(border_strong),
        );
    }
    if has_date {
        meta = meta.child(
            text(date)
                .text_size(px(meta_size))
                .line_height(px(meta_line))
                .font_weight(FontWeight::NORMAL)
                .text_color(secondary)
                .flex_shrink_0(),
        );
    }
    meta = meta
        .child(view().flex_1())
        .child(citation_badge(source.index, store));
    let title_size = if in_panel { 14.0 } else { 16.0 };
    let title_line = if in_panel { 22.0 } else { 25.0 };
    let mut card = view()
        .flex_col()
        .min_w(px(0.0))
        .child(meta);
    if in_panel {
        card = card.w_full();
    } else {
        card = card.max_w(px(323.0));
    }
    let mut title = text(title_text)
        .mt(px(6.0))
        .text_size(px(title_size))
        .line_height(px(title_line))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .number_of_lines(2)
        .test_id("source-card-title");
    if in_panel {
        title = title.w_full();
    }
    card = card.child(title);
    if let Some(snippet) = source
        .snippet
        .as_deref()
        .map(collapse_whitespace)
        .filter(|value| !value.is_empty())
    {
        let mut snippet = text(snippet)
            .mt(px(6.0))
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(secondary)
            .number_of_lines(2)
            .test_id("source-card-snippet");
        if in_panel {
            snippet = snippet.w_full();
        }
        card = card.child(snippet);
    }
    card
}

fn source_card_panel(source: Source, store: AppStore) -> AnyElement {
    let url = source.url.clone();
    button()
        .on_press(move || {
            drop(open_url(url.clone()));
        })
        .flex_col()
        .w_full()
        .p(px(12.0))
        .mb(px(6.0))
        .rounded(px(12.0))
        .cursor(Cursor::Pointer)
        .hover(|s| s.bg(ghost_hover))
        .transition_colors()
        .duration(200.0)
        .ease_in_out()
        .focus_visible(focus_ring)
        .child(source_card_content(&source, SourceCardVariant::Panel, store))
        .into_element()
}

fn source_card_hover(source: Source, store: AppStore) -> AnyElement {
    let url = source.url.clone();
    button()
        .on_press(move || {
            drop(open_url(url.clone()));
        })
        .flex_col()
        .max_w(px(323.0))
        .cursor(Cursor::Pointer)
        .focus_visible(focus_ring)
        .child(source_card_content(&source, SourceCardVariant::Hover, store))
        .into_element()
}

fn tooltip_bubble(label: impl IntoReactive<SharedString>) -> nsh_base::TooltipElement {
    ui::tooltip_bubble(label, Placement::Top)
}

fn search_panel_body(
    store: AppStore,
    locale: nsh_core::platform::Locale,
    sources: Memo<Vec<Source>>,
) -> View {
    view()
        .flex_1()
        .min_h(px(0.0))
        .flex_col()
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .h(px(60.0))
                .pl(px(20.0))
                .pr(px(14.0))
                .border_b_1()
                .border_color(border)
                .child(
                    text(nsh_core::t!("search.result", locale = locale.as_str()))
                        .flex_1()
                        .role(AccessibilityRole::Header)
                        .text_size(px(14.0))
                        .line_height(px(22.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(fg)
                        .number_of_lines(1),
                )
                .child(
                    ui::icon_btn()
                        .icon(IconName::CloseOutline16)
                        .label(nsh_core::t!("close", locale = locale.as_str()))
                        .tooltip(false)
                        .variant(ui::ButtonVariant::Ghost)
                        .size(ui::ButtonSize::Xs)
                        .on_press(move || store.close_search_panel()),
                ),
        )
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .child(
                    view()
                        .flex_col()
                        .w_full()
                        .p(px(8.0))
                        .child(each(sources, |source| source.url.clone(), move |source, _| {
                            view().w_full().child(dynamic(move || {
                                source_card_panel(source.with(Clone::clone), store)
                            }))
                        })),
                ),
        )
}

pub fn search_panel(store: AppStore, frame_width: Signal<f32>) -> impl IntoElement {
    let locale = store.locale();
    let width = computed(move || (frame_width.get() * 0.5 - 64.0).clamp(260.0, 390.0));
    let sources = computed(move || store.search_panel.with(|state| state.sources.clone()));
    view()
        .w(move || px(width.get()))
        .h_full()
        .flex_shrink_0()
        .flex_col()
        .pt(move || px((title_bar().top.0 - 12.0).max(0.0)))
        .border_l_1()
        .border_color(border)
        .bg(bg)
        .text_color(fg)
        .child(search_panel_body(store, locale, sources))
}

pub fn mobile_search_panel(store: AppStore) -> impl IntoElement {
    let locale = store.locale();
    let sources = computed(move || store.search_panel.with(|state| state.sources.clone()));
    view()
        .absolute()
        .inset(px(0.0))
        .z_index(50)
        .flex_col()
        .w_full()
        .h_full()
        .bg(bg)
        .text_color(fg)
        .pt(move || px(safe_area().top.0))
        .pb(move || {
            let safe = safe_area().bottom;
            let keyboard = keyboard_height();
            if keyboard.0 > safe.0 { keyboard } else { safe }
        })
        .test_id("mobile-search-panel")
        .child(search_panel_body(store, locale, sources))
}
pub fn search_summary_chip(
    store: AppStore,
    message_id: impl Fn() -> String + Copy + 'static,
    reply_view: Memo<Option<ReplyView>>,
) -> impl IntoElement {
    dynamic(move || {
        let locale = store.locale();
        let entry = format!("{}-summary", message_id());
        let results = reply_view.with(|view| {
            view.as_ref()
                .map(|view| view.search_results.clone())
                .unwrap_or_default()
        });
        let count = results.len();
        let active = store
            .search_panel
            .with(|state| state.entry.as_deref() == Some(entry.as_str()));
        let label = if count == 1 {
            nsh_core::t!("message.search.summary", locale = locale.as_str()).to_owned()
        } else {
            nsh_core::t!("message.search.summaries", locale = locale.as_str(), count = count)
        };
        let entry_for_press = entry.clone();
        let results_for_press = results.clone();
        button()
            .on_press(move || {
                store.toggle_search_panel(entry_for_press.clone(), results_for_press.clone())
            })
            .group()
            .flex_row()
            .items_center()
            .self_start()
            .mt(px(12.0))
            .py(px(4.0))
            .pl(px(4.0))
            .pr(px(10.0))
            .rounded(px(4096.0))
            .border_1()
            .border_color(border)
            .bg(move || if active { ghost_hover() } else { bg() })
            .hover(|s| s.bg(ghost_hover))
            .text_size(px(14.0))
            .line_height(px(24.0))
            .text_color(fg)
            .transition_colors()
            .duration(300.0)
            .ease_in_out()
            .focus_visible(focus_ring)
            .accessibility_label(label.clone())
            .child(site_thumbnails(&results, false, active))
            .child(text(label).ml(px(6.0)).flex_shrink_0())
            .into_element()
    })
}

pub fn citation_link(index: usize, source: Source, store: AppStore) -> AnyElement {
    let url = source.url.clone();
    let chip = ui::citation_chip(
        index,
        source.title.clone(),
        move || {
            drop(open_url(url.clone()));
        },
        move || store.code_font_family(),
    );
    let hover_source = source;
    view()
        .align_text_top()
        .child(
            hover_card()
                .open_delay(300.0)
                .close_delay(100.0)
                .offset(px(6.0))
                .placement(Placement::Bottom)
                .align(Align::Center)
                .margin(px(8.0))
                .popup_style(|s| {
                    s.max_w(px(355.0))
                        .p(px(16.0))
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(border_inverted)
                        .bg(menu_bg)
                        .shadow(modal_shadows())
                })
                .trigger(chip)
                .child(source_card_hover(hover_source, store)),
        )
        .into_element()
}

fn search_row_shell(
    store: AppStore,
    entry: String,
    results: Vec<Source>,
    clickable: bool,
    active: bool,
    is_last: bool,
) -> ButtonElement {
    let mut row = button()
        .disabled(!clickable)
        .on_press(move || store.toggle_search_panel(entry.clone(), results.clone()))
        .relative()
        .flex_row()
        .items_center()
        .h(px(34.0))
        .max_w(relative(1.0))
        .text_size(px(14.0))
        .line_height(px(24.0))
        .text_color(muted_fg);
    if clickable {
        row = row.self_start().group().focus_visible(focus_ring);
        row = row.child(
            view()
                .absolute()
                .left(px(-10.0))
                .right(px(-10.0))
                .top(px(3.0))
                .bottom(px(3.0))
                .rounded(px(100.0))
                .bg(move || if active { ghost_active() } else { ghost_hover() })
                .opacity(move || if active { 1.0_f32 } else { 0.0_f32 })
                .group_hover(|s| s.opacity(1.0))
                .transition()
                .duration(200.0)
                .ease_in_out()
                .pointer_events(PointerEvents::None),
        );
    }
    if !is_last {
        row = row.child(
            view()
                .absolute()
                .left(px(7.5))
                .top(px(31.0))
                .bottom(px(-7.0))
                .w(px(1.0))
                .bg(dimmed),
        );
    }
    row
}

pub fn search_step_row(
    store: AppStore,
    message_id: impl Fn() -> String + Copy + 'static,
    message_stopped: Memo<bool>,
    step: SearchStep,
    tick: Signal<u32>,
    is_last: bool,
) -> AnyElement {
    let locale = store.locale();
    let entry = format!("{}-search-{}", message_id(), step.key);
    let wip = step.status == ToolStatus::Wip;
    let failed = step.status == ToolStatus::Failed;
    let count = step.results.len();
    let clickable = !wip && count > 0;
    let active = store
        .search_panel
        .with(|state| state.entry.as_deref() == Some(entry.as_str()));
    let icon_name = if failed {
        IconName::SearchWarningOutline16
    } else {
        IconName::SearchOutline16
    };
    let row = search_row_shell(
        store,
        entry,
        step.results.clone(),
        clickable,
        active,
        is_last,
    );
    let mut content = view()
        .relative()
        .z_index(1)
        .flex_row()
        .items_center()
        .min_w(px(0.0))
        .child(
            view()
                .flex_shrink_0()
                .mr(px(6.0))
                .p(px(1.0))
                .child(
                    ui::icon(icon_name)
                        .size(px(14.0))
                        .text_color(muted_fg),
                ),
        );
    if wip {
        if !step.queries.is_empty() {
            let queries = step.queries.clone();
            content = content
                .child(
                    text(nsh_core::t!("tool.search.intro", locale = locale.as_str()))
                        .flex_shrink_0()
                        .tabular_nums(),
                )
                .child(
                    text(move || {
                        let index = (tick.get() as usize) % queries.len().max(1);
                        queries.get(index).cloned().unwrap_or_default()
                    })
                    .ml(px(6.0))
                    .flex_1()
                    .min_w(px(0.0))
                    .number_of_lines(1),
                );
        } else {
            let key = if step.kind.is_image_search() {
                "image.searching"
            } else {
                "message.searching"
            };
            content = content.child(text(nsh_core::t!(key, locale = locale.as_str())));
        }
    } else if failed && message_stopped.get() {
        content = content.child(text(nsh_core::t!("search.stopped", locale = locale.as_str())));
    } else if failed {
        content = content.child(text(nsh_core::t!("tool.search.fail", locale = locale.as_str())));
    } else if count == 0 {
        let key = if step.kind.is_deep_search() {
            "tool.search.no.result"
        } else {
            "message.search.no.result"
        };
        content = content.child(text(nsh_core::t!(key, locale = locale.as_str())));
    } else {
        let key = if step.kind.is_deep_search() {
            if count == 1 {
                "tool.search.1.result"
            } else {
                "tool.search.results"
            }
        } else if count == 1 {
            "message.search.result"
        } else {
            "message.search.results"
        };
        let summary = if count == 1 {
            nsh_core::t!(key, locale = locale.as_str()).to_owned()
        } else {
            nsh_core::t!(key, locale = locale.as_str(), count = count)
        };
        content = content
            .child(text(summary).flex_shrink_0().tabular_nums())
            .child(site_thumbnails(&step.results, true, active));
    }
    row.child(content).into_element()
}

fn tool_row(icon_name: IconName, is_last: bool, body: impl IntoElement) -> AnyElement {
    let mut row = view()
        .relative()
        .flex_row()
        .items_start()
        .max_w(relative(1.0))
        .py(px(5.0))
        .text_size(px(14.0))
        .line_height(px(24.0))
        .text_color(muted_fg);
    if !is_last {
        row = row.child(
            view()
                .absolute()
                .left(px(7.5))
                .top(px(31.0))
                .bottom(px(-7.0))
                .w(px(1.0))
                .bg(dimmed),
        );
    }
    row.child(
        view()
            .flex_shrink_0()
            .mr(px(6.0))
            .mt(px(4.0))
            .p(px(1.0))
            .child(
                ui::icon(icon_name)
                    .size(px(14.0))
                    .text_color(muted_fg),
            ),
    )
    .child(
        view()
            .flex_1()
            .min_w(px(0.0))
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_y(px(6.0))
            .overflow_hidden()
            .child(body),
    )
    .into_element()
}

fn page_link(page: PageItem, failed_tip: Option<String>) -> AnyElement {
    let failed = page.status == ToolStatus::Failed;
    let url = page.url.clone().filter(|value| !value.is_empty());
    if failed || url.is_none() {
        let mut link = view()
            .flex_row()
            .items_center()
            .max_w(relative(1.0))
            .mr(px(6.0))
            .cursor(Cursor::NotAllowed)
            .text_color(caption)
            .child(
                text(page.title)
                    .text_size(px(13.0))
                    .line_height(px(20.0))
                    .underline()
                    .text_decoration_dotted()
                    .text_decoration_color(caption)
                    .underline_offset(px(4.0))
                    .number_of_lines(1),
            )
            .child(
                ui::icon(IconName::RightUpOutline14)
                    .size(px(14.0))
                    .text_color(caption),
            );
        if failed
            && let Some(tip) = failed_tip {
                link = link.tooltip(tooltip_bubble(tip));
            }
        return link.into_element();
    }
    link()
        .href(url.unwrap())
        .group()
        .flex_row()
        .items_center()
        .max_w(relative(1.0))
        .mr(px(6.0))
        .text_color(muted_fg)
        .child(
            text(page.title)
                .text_size(px(13.0))
                .line_height(px(20.0))
                .underline()
                .text_decoration_dotted()
                .text_decoration_color(caption)
                .underline_offset(px(4.0))
                .number_of_lines(1)
                .group_hover(|s| {
                    s.text_color(fg)
                        .text_decoration_color(tertiary)
                }),
        )
        .child(
            ui::icon(IconName::RightUpOutline14)
                .size(px(14.0))
                .text_color(muted_fg),
        )
        .into_element()
}

fn tool_chip(
    failed: bool,
    label: String,
    icon_name: Option<IconName>,
    tip: Option<String>,
) -> AnyElement {
    let mut chip = view()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .h(px(20.0))
        .max_w(px(540.0))
        .mr(px(4.0))
        .px(px(5.0))
        .rounded(px(6.0))
        .bg(markdown_tag)
        .text_size(px(13.0))
        .line_height(px(20.0))
        .text_color(move || if failed { caption() } else { muted_fg() });
    if let Some(icon_name) = icon_name {
        chip = chip.child(
            view()
                .flex_shrink_0()
                .mr(px(2.0))
                .child(
                    ui::icon(icon_name)
                        .size(px(12.0))
                        .text_color(move || if failed { caption() } else { muted_fg() }),
                ),
        );
    }
    chip = chip.child(
        text(label)
            .min_w(px(0.0))
            .number_of_lines(1),
    );
    if let Some(tip) = tip {
        chip = chip.tooltip(tooltip_bubble(tip));
    }
    chip.into_element()
}

pub fn open_step_row(
    store: AppStore,
    sources: Memo<Vec<Source>>,
    step: OpenStep,
    is_last: bool,
) -> AnyElement {
    let locale = store.locale();
    let all_failed = step
        .pages
        .iter()
        .all(|page| page.status == ToolStatus::Failed);
    let icon_name = if all_failed {
        IconName::BrowseWarningOutline16
    } else {
        IconName::BrowseOutline16
    };
    let count = step.pages.len();
    if all_failed {
        return tool_row(icon_name, is_last, text(nsh_core::t!("tool.open.fail", locale = locale.as_str())));
    }
    let intro = if count == 1 {
        nsh_core::t!("tool.open.one.intro", locale = locale.as_str()).to_owned()
    } else {
        nsh_core::t!("tool.opens.intro", locale = locale.as_str(), count = count)
    };
    let mut body = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_y(px(6.0));
    body = body.child(text(intro).mr(px(6.0)).tabular_nums());
    for page in step.pages.iter().take(5).cloned() {
        body = body.child(page_link(
            page,
            Some(nsh_core::t!("tool.open.fail.tooltip", locale = locale.as_str())),
        ));
    }
    if count > 5 {
        let entry = format!("open-{}", step.pages[0].id);
        let pages = step.pages.clone();
        let label = nsh_core::t!("tool.open.view.all", locale = locale.as_str());
        body = body.child(
            button()
                .on_press(move || {
                    let urls: Vec<Option<String>> =
                        pages.iter().map(|page| page.url.clone()).collect();
                    let filtered = sources.with(|all| {
                        all.iter()
                            .filter(|source| urls.iter().any(|url| url.as_deref() == Some(source.url.as_str())))
                            .cloned()
                            .collect()
                    });
                    store.toggle_search_panel(entry.clone(), filtered);
                })
                .flex_row()
                .items_center()
                .h(px(20.0))
                .max_w(px(540.0))
                .mr(px(4.0))
                .px(px(5.0))
                .rounded(px(6.0))
                .bg(markdown_tag)
                .hover(|s| s.bg(ghost_hover))
                .text_size(px(13.0))
                .line_height(px(20.0))
                .text_color(muted_fg)
                .transition_colors()
                .duration(MOTION_INSTANT_MS)
                .focus_visible(focus_ring)
                .child(text(label).min_w(px(0.0)).number_of_lines(1)),
        );
    }
    tool_row(icon_name, is_last, body)
}

pub fn find_step_row(store: AppStore, step: FindStep, is_last: bool) -> AnyElement {
    let locale = store.locale();
    let all_failed = step
        .patterns
        .iter()
        .all(|item| item.status == ToolStatus::Failed);
    let icon_name = if all_failed {
        IconName::BrowseWarningOutline16
    } else {
        IconName::BrowseOutline16
    };
    if all_failed {
        return tool_row(icon_name, is_last, text(nsh_core::t!("tool.find.fail", locale = locale.as_str())));
    }
    let mut body = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_y(px(6.0))
        .child(
            text(nsh_core::t!("tool.find.intro", locale = locale.as_str()))
                .mr(px(6.0))
                .tabular_nums(),
        );
    for item in step.patterns {
        let failed = item.status == ToolStatus::Failed;
        let icon_name = match item.status {
            ToolStatus::Wip => None,
            ToolStatus::Failed => Some(IconName::CloseFill14),
            ToolStatus::Done => Some(IconName::CheckedOutline14),
        };
        let tip = failed.then(|| nsh_core::t!("tool.find.fail.tooltip", locale = locale.as_str()));
        body = body.child(tool_chip(failed, item.pattern, icon_name, tip));
    }
    tool_row(icon_name, is_last, body)
}

pub fn read_link_row(store: AppStore, step: ReadLinkStep, is_last: bool) -> AnyElement {
    let locale = store.locale();
    let mut intro = text(nsh_core::t!("reading.link", locale = locale.as_str()))
        .mr(px(6.0))
        .tabular_nums();
    if motion_allowed() {
        intro = intro.animation(
            KeyframeAnimation::new(Keyframes::Pulse)
                .duration(2000.0)
                .easing([0.0, 0.0, 0.58, 1.0]),
        );
    }
    let mut body = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_y(px(6.0))
        .child(intro);
    for link in step.links {
        body = body.child(page_link(link, None));
    }
    tool_row(IconName::LinkOutline16, is_last, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_whitespace_for_search_labels() {
        assert_eq!(collapse_whitespace("  a \n\t b  "), "a b");
        assert_eq!(collapse_whitespace("single"), "single");
        assert_eq!(collapse_whitespace(" \n\t "), "");
    }

    #[test]
    fn formats_published_dates() {
        assert_eq!(format_published_at(None), "");
        assert_eq!(format_published_at(Some("")), "");
        assert_eq!(format_published_at(Some("2025-01-02")), "2025/01/02");
        let instant = format_published_at(Some("2025-01-02T03:04:05Z"));
        assert_eq!(instant.len(), 10);
        assert_eq!(&instant[4..5], "/");
        assert_eq!(&instant[7..8], "/");
        assert_eq!(format_published_at(Some("not a date")), "not a date");
    }
}
