use std::time::Duration;

use nsh_base::{
    button,
    link as link_element,
    text_view::{Block, CodeBlock, CustomNode, Document, Inline, TextViewLinkPressEvent, text_view},
};
use nsh_core::prelude::*;

use crate::app::store::{AppStore, ToastKind};
use crate::domain::view::{Source, is_web_url};
use crate::features::search;
use crate::markdown::{
    CODE_BLOCK_MAX_HEIGHT, MD_TABLE_NODE, TABLE_CELL_LINE_HEIGHT, TABLE_CELL_PAD_X,
    TABLE_CELL_PAD_Y, TABLE_CELL_TEXT_SIZE, md_table_alignments, md_table_geometry,
    md_table_to_csv, md_table_to_markdown, mermaid_diagram, table_code_styles,
};
use crate::ui::{self, IconName, theme::*};

pub(super) fn code_language_label(language: Option<&str>) -> &str {
    language
        .map(str::trim)
        .filter(|language| !language.is_empty())
        .unwrap_or("text")
}

pub(super) fn markdown_icon_button(
    icon: impl Fn() -> IconName + Copy + 'static,
    label: impl Into<SharedString>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    button()
        .on_press(on_press)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size(px(30.0))
        .rounded(px(8.0))
        .bg(AdaptiveColor::TRANSPARENT)
        .text_color(tertiary)
        .hover(|s| s.bg(ghost_hover))
        .active(|s| s.bg(ghost_hover))
        .transition_colors()
        .duration(MOTION_INSTANT_MS)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .focus_visible(focus_ring)
        .accessibility_label(label)
        .child(dynamic(move || {
            ui::icon(icon()).size(px(16.0)).into_element()
        }))
}

pub(super) fn copy_markdown_text(store: AppStore, value: String, copied: Signal<bool>) {
    if copied.get_untracked() {
        return;
    }
    spawn(async move {
        match set_clipboard_text(value).await {
            ClipboardWrite::Written | ClipboardWrite::Requested => {
                copied.set(true);
                timer(Duration::from_millis(1500)).await;
                copied.set(false);
            }
            ClipboardWrite::Failed => {
                let locale = store.locale();
                store.show_toast(
                    nsh_core::t!("copy.failed", locale = locale.as_str()),
                    ToastKind::Error,
                );
            }
        }
    });
}

pub(super) fn code_block_view(code: CodeBlock, store: AppStore, locale: nsh_core::platform::Locale) -> AnyElement {
    let copied = signal(false);
    let code_text = code.code.clone();
    let language = code.language.clone();
    let language_label = code_language_label(language.as_deref()).to_owned();
    let copy_text = code_text.clone();
    let preview_code = code_text.clone();
    let mut nested = code;
    nested.wrap = true;
    view()
        .w_full()
        .flex_col()
        .my(px(4.0))
        .rounded(px(12.0))
        .bg(code_bg)
        .overflow_hidden()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(46.0))
                .pl(px(15.0))
                .pr(px(15.0))
                .child(
                    text(language_label)
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tertiary)
                        .number_of_lines(1),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(markdown_icon_button(
                            move || {
                                if copied.get() {
                                    IconName::CheckOutline16
                                } else {
                                    IconName::CopyOutline16
                                }
                            },
                            nsh_core::t!("copy", locale = locale.as_str()),
                            move || copy_markdown_text(store, copy_text.clone(), copied),
                        ))
                        .child(markdown_icon_button(
                            || IconName::FullscreenOutline16,
                            nsh_core::t!("fullscreen", locale = locale.as_str()),
                            move || {
                                store.open_code_preview(
                                    language.clone(),
                                    preview_code.clone(),
                                );
                            },
                        )),
                ),
        )
        .child(
            view()
                .w_full()
                .px(px(8.0))
                .child(view().w_full().h(px(1.0)).bg(code_divider)),
        )
        .child(
            scroll()
                .w_full()
                .max_h(px(CODE_BLOCK_MAX_HEIGHT))
                .child(
                    text_view()
                        .document(Some(Document::new(vec![Block::CodeBlock(nested)])))
                        .selectable(true)
                        .w_full(),
                ),
        )
        .into_element()
}

pub(super) fn render_custom_node(node: &CustomNode, sources: Memo<Vec<Source>>, store: AppStore) -> AnyElement {
    if node.name == "mermaid" {
        return mermaid_diagram()
            .source(node.text.clone())
            .zh(store.locale().language() == "zh")
            .into_element();
    }
    if node.name == "md-image" {
        let url = node.text.clone();
        if is_web_url(&url) {
            return link_element()
                .href(url.clone())
                .child(
                    text(url)
                        .text_color(link)
                        .no_underline(),
                )
                .into_element();
        }
        return text(node.text.clone()).into_element();
    }
    if node.name == MD_TABLE_NODE {
        return md_table(node, sources, store);
    }
    if node.name == "citation" {
        let index = node
            .attributes
            .get("1")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        if index == 0 {
            return view().into_element();
        }
        let source = sources.with(|sources| sources.get(index.saturating_sub(1)).cloned());
        if let Some(source) = source {
            return search::citation_link(index, source, store);
        }
    }
    view().into_element()
}

#[derive(Clone, Copy)]
enum TableAlignment {
    Left,
    Center,
    Right,
    Default,
}

pub(super) struct TableLayout {
    cols: usize,
    has_head: bool,
    rows: usize,
    pub(super) widths: Vec<f32>,
    alignments: Vec<TableAlignment>,
}

pub(super) fn table_layout(node: &CustomNode, available: f32) -> Option<TableLayout> {
    let (cols, has_head, widths) = md_table_geometry(node, available)?;
    let rows = node.children.len().div_ceil(cols);
    let alignments = md_table_alignments(node)
        .into_iter()
        .map(|alignment| match alignment {
            "left" => TableAlignment::Left,
            "center" => TableAlignment::Center,
            "right" => TableAlignment::Right,
            _ => TableAlignment::Default,
        })
        .collect();
    Some(TableLayout {
        cols,
        has_head,
        rows,
        widths,
        alignments,
    })
}

fn plain_table_cell(block: &Block) -> Option<String> {
    let Block::Paragraph { content, .. } = block else {
        return None;
    };
    let mut text = String::new();
    for inline in content {
        match inline {
            Inline::Text { text: part } => text.push_str(part),
            _ => return None,
        }
    }
    Some(text)
}

fn table_cell_text(
    block: Block,
    is_head: bool,
    alignment: TableAlignment,
    sources: Memo<Vec<Source>>,
    store: AppStore,
) -> AnyElement {
    let mut cell = text_view()
        .document(Some(Document::new(vec![block])))
        .selectable(true)
        .styles(table_code_styles())
        .render_custom(move |n: &CustomNode| render_custom_node(n, sources, store))
        .on_link_press(|event: &TextViewLinkPressEvent| {
            let url = event.url.to_string();
            if is_web_url(&url) {
                drop(open_url(url));
            }
        })
        .font_weight(if is_head {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_size(px(TABLE_CELL_TEXT_SIZE))
        .line_height(px(TABLE_CELL_LINE_HEIGHT))
        .text_color(fg)
        .w_full();
    cell = match alignment {
        TableAlignment::Left => cell.text_left(),
        TableAlignment::Center => cell.text_center(),
        TableAlignment::Right => cell.text_right(),
        TableAlignment::Default => cell,
    };
    cell.into_element()
}

pub(super) fn card_outline(
    radius: f32,
    color: impl Fn() -> AdaptiveColor + Copy + 'static,
) -> View {
    view()
        .absolute()
        .inset(px(0.0))
        .rounded(px(radius))
        .border_1()
        .border_color(color)
        .pointer_events(PointerEvents::None)
}

pub(super) fn table_rows(
    node: &CustomNode,
    layout: &TableLayout,
    sources: Memo<Vec<Source>>,
    store: AppStore,
) -> View {
    let mut grid = view().flex_col().w_full();
    for r in 0..layout.rows {
        let is_head = layout.has_head && r == 0;
        let mut row = view().flex_row().w_full();
        if is_head {
            row = row.bg(table_header);
        }
        if r + 1 < layout.rows {
            row = row.border_b_1().border_color(table_border);
        }
        for c in 0..layout.cols {
            let Some(block) = node.children.get(r * layout.cols + c).cloned() else {
                continue;
            };
            let alignment = layout
                .alignments
                .get(c)
                .copied()
                .unwrap_or(TableAlignment::Default);
            if let Some(plain) = plain_table_cell(&block) {
                let weight = if is_head {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                };
                let mut cell = text(plain)
                    .flex_none()
                    .w(px(layout.widths[c]))
                    .py(px(TABLE_CELL_PAD_Y))
                    .px(px(TABLE_CELL_PAD_X))
                    .font_weight(weight)
                    .text_size(px(TABLE_CELL_TEXT_SIZE))
                    .line_height(px(TABLE_CELL_LINE_HEIGHT))
                    .text_color(fg);
                if c + 1 < layout.cols {
                    cell = cell
                        .border_r(px(1.0))
                        .border_color(table_border);
                }
                cell = match alignment {
                    TableAlignment::Left => cell.text_left(),
                    TableAlignment::Center => cell.text_center(),
                    TableAlignment::Right => cell.text_right(),
                    TableAlignment::Default => cell,
                };
                row = row.child(cell);
                continue;
            }
            let mut cell = view()
                .flex_none()
                .w(px(layout.widths[c]))
                .py(px(TABLE_CELL_PAD_Y))
                .px(px(TABLE_CELL_PAD_X));
            if c + 1 < layout.cols {
                cell = cell
                    .border_r(px(1.0))
                    .border_color(table_border);
            }
            row = row.child(
                cell.child(table_cell_text(block, is_head, alignment, sources, store)),
            );
        }
        grid = grid.child(row);
    }
    grid
}

fn table_toolbar(
    node: &CustomNode,
    sources: Memo<Vec<Source>>,
    store: AppStore,
    copied: Signal<bool>,
) -> View {
    let locale = store.locale();
    let copy_node = node.clone();
    let csv_node = node.clone();
    let preview_node = node.clone();
    view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .min_h(px(46.0))
        .pl(px(16.0))
        .pr(px(12.0))
        .py(px(8.0))
        .bg(table_header)
        .child(
            text(move || crate::translate(store.locale(), "table.title"))
                .text_size(px(13.0))
                .line_height(px(18.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tertiary)
                .number_of_lines(1),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(markdown_icon_button(
                    move || {
                        if copied.get() {
                            IconName::CheckOutline16
                        } else {
                            IconName::CopyOutline16
                        }
                    },
                    crate::translate(locale, "copy"),
                    move || copy_markdown_text(store, md_table_to_markdown(&copy_node), copied),
                ))
                .child(markdown_icon_button(
                    || IconName::DownloadOutline16,
                    crate::translate(locale, "download"),
                    move || store.export_table_csv(md_table_to_csv(&csv_node)),
                ))
                .child(markdown_icon_button(
                    || IconName::FullscreenOutline16,
                    crate::translate(locale, "fullscreen"),
                    move || {
                        store.open_table_preview(
                            preview_node.clone(),
                            sources.with_untracked(Clone::clone),
                        )
                    },
                )),
        )
}

fn table_data_grid(
    node: &CustomNode,
    sources: Memo<Vec<Source>>,
    store: AppStore,
    available: f32,
) -> AnyElement {
    let Some(layout) = table_layout(node, available) else {
        return view().into_element();
    };
    let total: f32 = layout.widths.iter().sum();
    let overflow = available > 0.0 && total > available + 0.5;
    let rows = view()
        .w(px(total))
        .flex_col()
        .child(table_rows(node, &layout, sources, store));
    if overflow {
        scroll().horizontal().w_full().child(rows).into_element()
    } else {
        rows.into_element()
    }
}

/// A GFM table (taken over by `TablePlugin`) drawn to the mobile
/// geometry: a rounded card with a toolbar, tinted header row,
/// 1px grid, 15/24 cells with 16/10 padding, columns capped at
/// `max(40% of the available width, 240px)` and stretched to fill the
/// message width when they fit, scrolling horizontally otherwise.
fn md_table(node: &CustomNode, sources: Memo<Vec<Source>>, store: AppStore) -> AnyElement {
    let Some(initial_layout) = table_layout(node, 0.0) else {
        return view().into_element();
    };
    let initial_total: f32 = initial_layout.widths.iter().sum();
    let node_for_grid = node.clone();
    let available = signal(0.0_f32);
    let copied = signal(false);
    view()
        .w_full()
        .my(px(4.0))
        .on_layout(move |bounds: &Bounds<Points>| {
            let width = bounds.size.width.0;
            if (available.get_untracked() - width).abs() > 0.5 {
                available.set(width);
            }
        })
        .child(
            view()
                .relative()
                .flex_col()
                .w(move || {
                    let width = available.get();
                    px(if width > 0.0 { width } else { initial_total })
                })
                .rounded(px(12.0))
                .overflow_hidden()
                .child(table_toolbar(node, sources, store, copied))
                .child(view().w_full().h(px(1.0)).bg(table_border))
                .child(dynamic(move || {
                    table_data_grid(&node_for_grid, sources, store, available.get())
                }))
                .child(card_outline(12.0, table_border)),
        )
        .into_element()
}

