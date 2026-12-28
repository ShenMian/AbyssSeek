use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

use nsh_base::{
    button,
    text_view::{
        Block, CodeBlock, CustomNode, Document, Inline, MarkdownExtension, MarkdownPlugin,
        MarkdownPlugins, ParseContext, PartStyle, TextViewPart, TextViewParts, TextViewStyles,
        mdast, text_view,
    },
};
use nsh_core::{
    element::{ImageSrc, StyleRefinement},
    prelude::*,
};
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::app::store::AppStore;
use nsh_core::platform::Locale;
use crate::ui::{self, IconName, theme::*};

#[derive(Clone, Debug, PartialEq)]
enum MermaidState {
    Loading,
    Rendered(String, f32),
    Failed(String),
}

fn mermaid_cache() -> &'static Mutex<HashMap<(String, bool), MermaidState>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, bool), MermaidState>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

const MERMAID_CACHE_MAX_BYTES: usize = 8 * 1024 * 1024;

fn mermaid_cache_bytes(key: &(String, bool), state: &MermaidState) -> usize {
    key.0.len()
        + match state {
            MermaidState::Rendered(svg, _) => svg.len(),
            MermaidState::Failed(message) => message.len(),
            MermaidState::Loading => 0,
        }
}

fn svg_aspect_ratio(svg: &str) -> f32 {
    static RE: OnceLock<Regex> = OnceLock::new();
    let regex = RE.get_or_init(|| {
        Regex::new(r#"viewBox="\s*[-0-9.]+\s+[-0-9.]+\s+([0-9.]+)\s+([0-9.]+)\s*""#).expect("regex")
    });
    if let Some(captures) = regex.captures(svg) {
        let width = captures[1].parse::<f32>().unwrap_or(0.0);
        let height = captures[2].parse::<f32>().unwrap_or(0.0);
        if width > 0.0 && height > 0.0 {
            return (width / height).clamp(0.2, 8.0);
        }
    }
    16.0 / 9.0
}

fn render_mermaid(source: &str, is_dark: bool) -> MermaidState {
    let key = (source.to_owned(), is_dark);
    if let Some(cached) = mermaid_cache().lock().ok().and_then(|cache| cache.get(&key).cloned()) {
        return cached;
    }
    let state = if source.trim().is_empty() {
        MermaidState::Failed("empty".to_owned())
    } else {
        let theme_name = if is_dark { "dark" } else { "default" };
        let theme = mermaid_rs_renderer::Theme::from_name(theme_name).unwrap_or_else(|| {
            if is_dark {
                mermaid_rs_renderer::Theme::dark()
            } else {
                mermaid_rs_renderer::Theme::modern()
            }
        });
        let options = mermaid_rs_renderer::RenderOptions {
            theme,
            ..Default::default()
        };
        match mermaid_rs_renderer::render_with_options(source, options) {
            Ok(svg) => {
                let ratio = svg_aspect_ratio(&svg);
                MermaidState::Rendered(svg, ratio)
            }
            Err(error) => MermaidState::Failed(error.to_string()),
        }
    };
    if let Ok(mut cache) = mermaid_cache().lock() {
        let incoming = mermaid_cache_bytes(&key, &state);
        let total: usize = cache
            .iter()
            .filter(|(existing, _)| *existing != &key)
            .map(|(key, state)| mermaid_cache_bytes(key, state))
            .sum();
        if cache.len() > 256 || total.saturating_add(incoming) > MERMAID_CACHE_MAX_BYTES {
            cache.clear();
        }
        cache.insert(key, state.clone());
    }
    state
}

#[derive(Clone, PartialEq, Props)]
pub struct MermaidDiagramProps {
    pub source: Prop<SharedString>,
    #[prop(default)]
    pub zh: Prop<bool>,
}

#[component]
pub fn MermaidDiagram(props: MermaidDiagramProps) -> impl IntoElement {
    let source = stored(props.source.get_untracked().to_string());
    let locale = if props.zh.get_untracked() {
        crate::domain::settings::zh_cn()
    } else {
        Locale::EN_US
    };
    let state = signal(MermaidState::Loading);
    let show_code = signal(false);
    let copied = signal(false);
    let generation = stored(0u64);
    effect(move || {
        let is_dark = dark();
        let key = (source.with(|value| value.clone()), is_dark);
        if let Some(cached) = mermaid_cache()
            .lock()
            .ok()
            .and_then(|cache| cache.get(&key).cloned())
        {
            state.set(cached);
            return;
        }
        state.set(MermaidState::Loading);
        generation.with(|value| *value = value.wrapping_add(1));
        let current = generation.with(|value| *value);
        spawn(async move {
            let source = source.with(|value| value.clone());
            let result = blocking(move || render_mermaid(&source, is_dark)).await;
            if generation.with(|value| *value) != current {
                return;
            }
            if let Ok(result) = result {
                state.set(result);
            }
        });
    });
    let switch_button = move |label: String, code_tab: bool| {
        button()
            .on_press(move || show_code.set(code_tab))
            .h(px(28.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .bg(move || {
                if show_code.get() == code_tab {
                    code_bg()
                } else {
                    AdaptiveColor::TRANSPARENT
                }
            })
            .text_size(px(13.0))
            .line_height(px(20.0))
            .text_color(move || {
                if show_code.get() == code_tab {
                    fg()
                } else {
                    muted_fg()
                }
            })
            .hover(|s| s.bg(ghost_hover))
            .focus_visible(focus_ring)
            .child(text(label).text_size(px(13.0)).line_height(px(20.0)))
    };
    view()
        .w_full()
        .my(px(4.0))
        .rounded(px(12.0))
        .bg(code_bg)
        .overflow_hidden()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .p(px(6.0))
                .bg(code_banner)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .flex_1()
                        .role(AccessibilityRole::Group)
                        .label(crate::translate(locale, "mermaid.switch.label"))
                        .child(switch_button(crate::translate(locale, "mermaid.diagram"), false))
                        .child(switch_button(crate::translate(locale, "mermaid.code"), true)),
                )
                .child(
                    button()
                        .on_press(move || {
                            if copied.get_untracked() {
                                return;
                            }
                            let value = source.with(|value| value.clone());
                            spawn(async move {
                                match set_clipboard_text(value).await {
                                    ClipboardWrite::Written | ClipboardWrite::Requested => {
                                        copied.set(true);
                                        timer(std::time::Duration::from_millis(1500)).await;
                                        copied.set(false);
                                    }
                                    ClipboardWrite::Failed => {
                                        let _ = locale;
                                    }
                                }
                            });
                        })
                        .flex_row()
                        .items_center()
                        .gap(px(3.0))
                        .h(px(28.0))
                        .px(px(10.0))
                        .rounded(px(8.0))
                        .bg(AdaptiveColor::TRANSPARENT)
                        .text_color(muted_fg)
                        .hover(|s| s.bg(ghost_hover))
                        .focus_visible(focus_ring)
                        .child(dynamic(move || {
                            ui::icon(if copied.get() {
                                IconName::CheckOutline16
                            } else {
                                IconName::CopyOutline16
                            })
                            .size(px(14.0))
                            .into_element()
                        }))
                        .child(
                            text(move || {
                                if copied.get() {
                                    crate::translate(locale, "copied")
                                } else {
                                    crate::translate(locale, "copy")
                                }
                            })
                            .text_size(px(13.0))
                            .line_height(px(20.0)),
                        ),
                ),
        )
        .child(dynamic(move || {
            if show_code.get() {
                return mermaid_code_panel(source.with(|value| value.clone())).into_element();
            }
            match state.get() {
                MermaidState::Loading => view()
                    .items_center()
                    .justify_center()
                    .min_h(px(160.0))
                    .p(px(16.0))
                    .child(
                        text(crate::translate(locale, "mermaid.loading"))
                            .text_size(px(14.0))
                            .line_height(px(22.0))
                            .text_color(muted_fg),
                    )
                    .into_element(),
                MermaidState::Rendered(svg, ratio) => view()
                    .w_full()
                    .p(px(16.0))
                    .items_center()
                    .justify_center()
                    .child(
                        image(ImageSrc::svg_markup(&svg))
                            .max_w(relative(1.0))
                            .aspect_ratio(ratio)
                            .object_fit(ResizeMode::Contain),
                    )
                    .into_element(),
                MermaidState::Failed(_) => {
                    let empty = source.with(|value| value.trim().is_empty());
                    view()
                        .items_center()
                        .justify_center()
                        .min_h(px(160.0))
                        .p(px(16.0))
                        .child(
                            text(if empty {
                                crate::translate(locale, "mermaid.empty")
                            } else {
                                crate::translate(locale, "mermaid.render.fail")
                            })
                            .text_size(px(14.0))
                            .line_height(px(22.0))
                            .text_color(muted_fg),
                        )
                        .into_element()
                }
            }
        }))
}

fn mermaid_code_panel(source: String) -> AnyElement {
    let mut block = CodeBlock::new(Some("mermaid".to_owned()), source);
    block.wrap = true;
    view()
        .w_full()
        .bg(code_bg)
        .child(
            text_view()
                .document(Some(Document::new(vec![Block::CodeBlock(block)])))
                .selectable(true)
                .w_full(),
        )
        .into_element()
}

pub struct ImageLinkPlugin;

impl MarkdownPlugin for ImageLinkPlugin {
    fn name(&self) -> &str {
        "image-as-link"
    }

    fn inline(&self, node: &mdast::Node, _cx: &mut ParseContext<'_>) -> Option<Inline> {
        if let mdast::Node::Image(image) = node {
            return Some(Inline::Custom(
                CustomNode::new("md-image").with_text(image.url.clone()),
            ));
        }
        None
    }
}

/// Table geometry: 72px minimum column, columns
/// capped at `max(40% of available width, 240px)` when the table is wider
/// than the message, and stretched in proportion to fit when it is narrower;
/// 16px horizontal and 10px vertical cell padding.
pub const TABLE_MIN_COL_WIDTH: f32 = 72.0;
pub const TABLE_MAX_COL_WIDTH: f32 = 240.0;
pub const TABLE_CELL_PAD_X: f32 = 16.0;
pub const TABLE_CELL_PAD_Y: f32 = 10.0;
pub const TABLE_CELL_TEXT_SIZE: f32 = 15.0;
pub const TABLE_CELL_LINE_HEIGHT: f32 = 25.0;
pub const CODE_BLOCK_MAX_HEIGHT: f32 = 400.0;

pub const MD_TABLE_NODE: &str = "md-table";

pub struct TablePlugin;

impl MarkdownPlugin for TablePlugin {
    fn name(&self) -> &str {
        "md-table"
    }

    fn block(&self, node: &mdast::Node, cx: &mut ParseContext<'_>) -> Option<Block> {
        let mdast::Node::Table(table) = node else {
            return None;
        };
        let mut rows = Vec::new();
        for child in &table.children {
            if let mdast::Node::TableRow(row) = child {
                rows.push(row);
            }
        }
        if rows.is_empty() {
            return None;
        }
        let cols = rows.iter().map(|row| row.children.len()).max()?;
        if cols == 0 {
            return None;
        }
        let mut children = Vec::with_capacity(rows.len() * cols);
        for row in &rows {
            for c in 0..cols {
                let inlines = match row.children.get(c) {
                    Some(mdast::Node::TableCell(cell)) => cx.inlines(&cell.children),
                    _ => Vec::new(),
                };
                children.push(Block::paragraph(inlines));
            }
        }
        let align = (0..cols)
            .map(|c| match table.align.get(c) {
                Some(mdast::AlignKind::Left) => "left",
                Some(mdast::AlignKind::Right) => "right",
                Some(mdast::AlignKind::Center) => "center",
                _ => "none",
            })
            .collect::<Vec<_>>()
            .join(",");
        Some(Block::Custom(
            CustomNode::new(MD_TABLE_NODE)
                .with_children(children)
                .with_attribute("cols", cols.to_string())
                .with_attribute("head", "1")
                .with_attribute("align", align),
        ))
    }
}

/// Estimated width of `line` in ems, as NSH's column estimate: wide
/// characters an em, spaces a third, the rest a little over half.
fn text_width_em(line: &str) -> f32 {
    line.chars()
        .map(|c| match c {
            ' ' => 0.3,
            '\u{1100}'..='\u{115f}'
            | '\u{2e80}'..='\u{a4cf}'
            | '\u{ac00}'..='\u{d7a3}'
            | '\u{f900}'..='\u{faff}'
            | '\u{fe30}'..='\u{fe4f}'
            | '\u{ff00}'..='\u{ff60}'
            | '\u{ffe0}'..='\u{ffe6}'
            | '\u{1f300}'..='\u{1faff}'
            | '\u{20000}'..='\u{3fffd}' => 1.0,
            _ => 0.6,
        })
        .sum()
}

/// Column widths of an [`MD_TABLE_NODE`] custom node at `available`
/// width: every column is at least
/// 72px (including the 32px horizontal cell padding) and sized to its
/// widest line; when the total is wider than `available`, columns are
/// capped at `max(40% of available, 240px)`; when the total is narrower
/// they stretch proportionally to fill the available width.
pub fn md_table_geometry(node: &CustomNode, available: f32) -> Option<(usize, bool, Vec<f32>)> {
    let cols: usize = node.attributes.get("cols")?.parse().ok()?;
    if cols == 0 || node.children.is_empty() {
        return None;
    }
    let head = node.attributes.get("head").map(String::as_str) == Some("1");
    let rows = node.children.len().div_ceil(cols);
    let mut widths = Vec::with_capacity(cols);
    for c in 0..cols {
        let mut widest = 0.0f32;
        for r in 0..rows {
            if let Some(block) = node.children.get(r * cols + c) {
                for line in block.plain_text().lines() {
                    widest = widest.max(text_width_em(line) * TABLE_CELL_TEXT_SIZE);
                }
            }
        }
        widths.push((widest + TABLE_CELL_PAD_X * 2.0).max(TABLE_MIN_COL_WIDTH));
    }
    let available = available.max(0.0);
    let total: f32 = widths.iter().sum();
    if available > 0.0 && total > available {
        let cap = (available * 0.4).max(TABLE_MAX_COL_WIDTH);
        for width in &mut widths {
            *width = width.min(cap);
        }
    }
    let total: f32 = widths.iter().sum();
    if available > 0.0 && total > 0.0 && total < available {
        let extra = available - total;
        for width in &mut widths {
            *width += extra * *width / total;
        }
        let sum: f32 = widths.iter().sum();
        if let Some(last) = widths.last_mut() {
            *last += available - sum;
        }
    }
    Some((cols, head, widths))
}

/// Column alignments of an [`MD_TABLE_NODE`] custom node.
pub fn md_table_alignments(node: &CustomNode) -> Vec<&str> {
    let cols = node
        .attributes
        .get("cols")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let raw = node.attributes.get("align").map(String::as_str).unwrap_or("");
    let parts: Vec<&str> = raw.split(',').collect();
    (0..cols)
        .map(|c| match parts.get(c).copied().unwrap_or("none") {
            "left" | "center" | "right" => parts.get(c).copied().unwrap_or("none"),
            _ => "none",
        })
        .collect()
}

/// Part styles for a table cell's text view: paragraphs take no extra
/// margin (the cell owns the 10px vertical padding) and inline code uses
/// the 13/22 size, inheriting the cell line height.
pub fn table_code_styles() -> TextViewStyles {
    TextViewStyles {
        paragraph: Some(PartStyle(StyleRefinement::default().my(px(0.0)).into())),
        code: Some(PartStyle(
            StyleRefinement::default()
                .text_size(px(13.0))
                .line_height(px(22.0))
                .into(),
        )),
        ..Default::default()
    }
}

fn inline_markdown(inlines: &[nsh_base::text_view::Inline], out: &mut String) {
    use nsh_base::text_view::Inline;

    for inline in inlines {
        match inline {
            Inline::Text { text } | Inline::Keyboard { text } => out.push_str(text),
            Inline::Strong { content } => {
                out.push_str("**");
                inline_markdown(content, out);
                out.push_str("**");
            }
            Inline::Emphasis { content } => {
                out.push('*');
                inline_markdown(content, out);
                out.push('*');
            }
            Inline::Strikethrough { content } => {
                out.push_str("~~");
                inline_markdown(content, out);
                out.push_str("~~");
            }
            Inline::Code { code } => {
                out.push('`');
                out.push_str(code);
                out.push('`');
            }
            Inline::Link { url, content, .. } => {
                out.push('[');
                inline_markdown(content, out);
                out.push_str("](");
                out.push_str(url);
                out.push(')');
            }
            Inline::Image(image) => {
                out.push_str("![");
                out.push_str(&image.alt);
                out.push_str("](");
                out.push_str(&image.src);
                out.push(')');
            }
            Inline::Math { tex } => {
                out.push('$');
                out.push_str(tex);
                out.push('$');
            }
            Inline::Break => out.push('\n'),
            _ => out.push_str(&inline.plain_text()),
        }
    }
}

fn md_table_rows_plain(node: &CustomNode) -> (usize, bool, Vec<Vec<String>>) {
    let cols: usize = node
        .attributes
        .get("cols")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let head = node.attributes.get("head").map(String::as_str) == Some("1");
    if cols == 0 || node.children.is_empty() {
        return (cols, head, Vec::new());
    }
    let rows = node.children.len().div_ceil(cols);
    let mut out = Vec::with_capacity(rows);
    for r in 0..rows {
        let mut row = Vec::with_capacity(cols);
        for c in 0..cols {
            row.push(
                node.children
                    .get(r * cols + c)
                    .map(Block::plain_text)
                    .unwrap_or_default(),
            );
        }
        out.push(row);
    }
    (cols, head, out)
}

fn md_table_cells_markdown(node: &CustomNode) -> (usize, bool, Vec<Vec<String>>) {
    let cols: usize = node
        .attributes
        .get("cols")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let head = node.attributes.get("head").map(String::as_str) == Some("1");
    if cols == 0 || node.children.is_empty() {
        return (cols, head, Vec::new());
    }
    let rows = node.children.len().div_ceil(cols);
    let mut out = Vec::with_capacity(rows);
    for r in 0..rows {
        let mut row = Vec::with_capacity(cols);
        for c in 0..cols {
            let mut text = String::new();
            if let Some(Block::Paragraph { content, .. }) = node.children.get(r * cols + c) {
                inline_markdown(content, &mut text);
            }
            let text = text
                .replace('|', "\\|")
                .replace("\r\n", "<br>")
                .replace('\n', "<br>");
            row.push(text);
        }
        out.push(row);
    }
    (cols, head, out)
}

fn csv_field(field: &str) -> String {
    let needs_quotes = field
        .chars()
        .any(|c| matches!(c, ',' | '"' | '\n' | '\r'));
    if needs_quotes {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_owned()
    }
}

/// The markdown source of an [`MD_TABLE_NODE`]: header, alignment row, and
/// body rows, with inline formatting kept.
pub fn md_table_to_markdown(node: &CustomNode) -> String {
    let (cols, head, rows) = md_table_cells_markdown(node);
    if cols == 0 || rows.is_empty() {
        return String::new();
    }
    let alignments = md_table_alignments(node);
    let mut out = String::new();
    let header = rows.first().cloned().unwrap_or_default();
    out.push('|');
    for cell in &header {
        out.push(' ');
        out.push_str(cell);
        out.push_str(" |");
    }
    out.push('\n');
    out.push('|');
    for alignment in &alignments {
        out.push(' ');
        out.push_str(match *alignment {
            "left" => ":---",
            "center" => ":---:",
            "right" => "---:",
            _ => "---",
        });
        out.push_str(" |");
    }
    out.push('\n');
    let body_start = usize::from(head);
    for row in rows.iter().skip(body_start) {
        out.push('|');
        for cell in row {
            out.push(' ');
            out.push_str(cell);
            out.push_str(" |");
        }
        out.push('\n');
    }
    out
}

/// The CSV export of an [`MD_TABLE_NODE`], every row including the header.
pub fn md_table_to_csv(node: &CustomNode) -> String {
    let (_, _, rows) = md_table_rows_plain(node);
    let mut out = String::new();
    for row in rows {
        let line: Vec<String> = row.iter().map(|cell| csv_field(cell)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

pub fn markdown_extensions() -> Vec<MarkdownExtension> {
    vec![
        MarkdownExtension::language("mermaid", "mermaid"),
        MarkdownExtension::pattern("citation", r"\[citation:(\d+)\]"),
    ]
}

pub fn markdown_plugins() -> MarkdownPlugins {
    MarkdownPlugins::new()
        .with(ImageLinkPlugin)
        .with(TablePlugin)
}

pub fn markdown_parts(store: AppStore) -> TextViewParts {
    let inline_store = store;
    let block_store = store;
    TextViewParts::new()
        .part(TextViewPart::Root, |s| s.text_color(fg))
        .part(TextViewPart::Paragraph, |s| s.my(px(2.0)))
        .part(TextViewPart::Heading, |s| s.text_color(fg))
        .part(TextViewPart::Heading1, |s| {
            s.text_size(px(24.0))
                .line_height(px(34.0))
                .font_weight(FontWeight::BOLD)
                .letter_spacing(px(0.0))
                .mt(px(20.0))
        })
        .part(TextViewPart::Heading2, |s| {
            s.text_size(px(22.0))
                .line_height(px(32.0))
                .font_weight(FontWeight::BOLD)
                .letter_spacing(px(0.0))
                .mt(px(20.0))
        })
        .part(TextViewPart::Heading3, |s| {
            s.text_size(px(20.0))
                .line_height(px(30.0))
                .font_weight(FontWeight::BOLD)
                .letter_spacing(px(0.0))
                .mt(px(20.0))
        })
        .part(TextViewPart::Heading4, |s| {
            s.text_size(px(16.0))
                .line_height(px(28.0))
                .font_weight(FontWeight::SEMIBOLD)
                .letter_spacing(px(0.0))
                .mt(px(4.0))
        })
        .part(TextViewPart::Heading5, |s| {
            s.text_size(px(16.0))
                .line_height(px(28.0))
                .font_weight(FontWeight::SEMIBOLD)
                .letter_spacing(px(0.0))
                .mt(px(4.0))
        })
        .part(TextViewPart::Heading6, |s| {
            s.text_size(px(16.0))
                .line_height(px(28.0))
                .font_weight(FontWeight::SEMIBOLD)
                .letter_spacing(px(0.0))
                .mt(px(4.0))
        })
        .part(TextViewPart::Strong, |s| s.font_weight(FontWeight::SEMIBOLD))
        .part(TextViewPart::Emphasis, |s| s.italic())
        .part(TextViewPart::Strikethrough, |s| s.line_through())
        .part(TextViewPart::Link, |s| {
            s.text_color(link).no_underline()
        })
        .part(TextViewPart::Code, move |s| {
            s.font_family(move || inline_store.code_font_family())
                .text_size(px(14.0))
                .line_height(px(22.0))
                .font_weight(FontWeight::NORMAL)
                .text_color(tertiary)
                .bg(move || AdaptiveColor::TRANSPARENT)
                .rounded(move || px(0.0))
                .px(move || px(0.0))
        })
        .part(TextViewPart::CodeBlock, |s| {
            s.bg(move || AdaptiveColor::TRANSPARENT)
                .rounded(move || px(0.0))
                .border(move || px(0.0))
                .border_color(move || AdaptiveColor::TRANSPARENT)
        })
        .part(TextViewPart::CodeBlockCode, move |s| {
            s.font_family(move || block_store.code_font_family())
                .text_size(px(13.0))
                .line_height(px(22.0))
                .text_color(code_text)
                .px(px(16.0))
                .py(px(16.0))
        })
        .part(TextViewPart::Blockquote, |s| {
            s.border_l(px(2.0))
                .border_color(caption)
                .ps(px(14.0))
                .my(px(4.0))
                .text_color(fg)
        })
        .part(TextViewPart::Table, |s| {
            s.text_size(px(TABLE_CELL_TEXT_SIZE))
                .line_height(px(TABLE_CELL_LINE_HEIGHT))
                .text_color(fg)
        })
        .part(TextViewPart::TableGrid, |s| s.border(px(0.0)))
        .part(TextViewPart::TableHead, |s| s.bg(AdaptiveColor::TRANSPARENT))
        .part(TextViewPart::TableCell, |s| {
            s.py(px(TABLE_CELL_PAD_Y))
                .px(px(TABLE_CELL_PAD_X))
                .border_r(px(0.0))
                .border_b_1()
                .border_color(table_border)
                .text_size(px(TABLE_CELL_TEXT_SIZE))
                .line_height(px(TABLE_CELL_LINE_HEIGHT))
                .text_color(fg)
        })
        .part(TextViewPart::TableHeaderCell, |s| {
            s.bg(AdaptiveColor::TRANSPARENT)
                .border_color(table_border)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(TABLE_CELL_TEXT_SIZE))
                .line_height(px(TABLE_CELL_LINE_HEIGHT))
                .text_color(fg)
        })
        .part(TextViewPart::Rule, |s| {
            s.my(px(20.0))
                .border_t_1()
                .border_color(border)
        })
        .part(TextViewPart::MathBlock, |s| {
            s.text_color(fg).my(px(4.0))
        })
}

/// Small helper for normalized comparison of diagram code keys.
#[allow(dead_code)]
pub fn normalize_source(source: &str) -> String {
    source.nfc().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md_table(source: &str) -> CustomNode {
        use nsh_base::text_view::Parser;

        let document = Parser::new().plugin(TablePlugin).markdown(source);
        let Block::Custom(node) = &document.blocks[0] else {
            panic!(
                "expected a custom table block, got {:?}",
                document.blocks[0]
            );
        };
        assert_eq!(node.name, MD_TABLE_NODE);
        node.clone()
    }

    #[test]
    fn table_plugin_flattens_cells_row_major() {
        let node = md_table(
            "| 姓名 | 年龄 |\n| --- | --- |\n| 张三 | 28 |\n| 李四 | 34 |\n\n后面的段落。",
        );
        assert_eq!(node.attributes.get("cols").map(String::as_str), Some("2"));
        assert_eq!(node.attributes.get("head").map(String::as_str), Some("1"));
        let texts: Vec<String> = node.children.iter().map(Block::plain_text).collect();
        assert_eq!(texts, ["姓名", "年龄", "张三", "28", "李四", "34"]);
    }

    #[test]
    fn table_plugin_keeps_rich_inline_content() {
        let node =
            md_table("| a | b |\n| --- | --- |\n| **bold** `code` | [link](https://example.com) |");
        let bold_cell = &node.children[2];
        assert_eq!(bold_cell.plain_text(), "bold code");
        let Block::Paragraph { content, .. } = bold_cell else {
            panic!("cell is not a paragraph");
        };
        assert!(matches!(content.first(), Some(Inline::Strong { .. })));
        assert!(matches!(content.get(2), Some(Inline::Code { .. })));
        let link_cell = &node.children[3];
        assert_eq!(link_cell.plain_text(), "link");
    }

    #[test]
    fn table_plugin_also_applies_inside_blockquotes() {
        use nsh_base::text_view::Parser;

        let document = Parser::new()
            .plugin(TablePlugin)
            .markdown("> | a | b |\n> | --- | --- |\n> | 1 | 2 |");
        let Block::Blockquote { children, .. } = &document.blocks[0] else {
            panic!("expected a blockquote, got {:?}", document.blocks[0]);
        };
        assert!(
            matches!(&children[0], Block::Custom(node) if node.name == MD_TABLE_NODE),
            "blockquote child is {:?}",
            children[0]
        );
    }

    #[test]
    fn table_geometry_stretches_narrow_columns_to_the_message_width() {
        let node = md_table(
            "| a | b | c | d |\n\
             | --- | --- | --- | --- |\n\
             | 1 | 2 | 3 | 4 |\n\
             | 5 | 6 | 7 | 8 |",
        );
        let (cols, head, widths) = md_table_geometry(&node, 0.0).unwrap();
        assert_eq!((cols, head), (4, true));
        assert_eq!(widths, [72.0, 72.0, 72.0, 72.0]);

        let (_, _, widths) = md_table_geometry(&node, 379.0).unwrap();
        let total: f32 = widths.iter().sum();
        assert!((total - 379.0).abs() < 0.01, "{widths:?}");
        for width in widths {
            assert!((width - 379.0 / 4.0).abs() < 0.01);
        }
    }

    #[test]
    fn table_geometry_caps_long_columns_at_240() {
        let long = "字".repeat(30);
        let node = md_table(&format!("| h | h |\n| --- | --- |\n| {long} | {long} |"));
        let (_, _, widths) = md_table_geometry(&node, 360.0).unwrap();
        assert_eq!(widths, [240.0, 240.0]);
    }

    #[test]
    fn table_geometry_maps_column_alignments() {
        let node = md_table("| a | b | c | d |\n| :--- | :---: | ---: | --- |\n| 1 | 2 | 3 | 4 |");
        assert_eq!(
            md_table_alignments(&node),
            ["left", "center", "right", "none"]
        );
    }

    #[test]
    fn table_exports_markdown_and_csv() {
        let node = md_table(
            "| Name | Note |\n\
             | :--- | ---: |\n\
             | **A** | `x,y` |\n\
             | B | \"q\" |",
        );
        assert_eq!(
            md_table_to_markdown(&node),
            "| Name | Note |\n\
             | :--- | ---: |\n\
             | **A** | `x,y` |\n\
             | B | \"q\" |\n"
        );
        assert_eq!(
            md_table_to_csv(&node),
            "Name,Note\nA,\"x,y\"\nB,\"\"\"q\"\"\"\n"
        );
    }

    #[test]
    fn renders_representative_mermaid_diagrams() {
        let flow = render_mermaid("flowchart LR\n  A[开始] --> B{判断}\n  B -->|是| C[完成]", false);
        assert!(matches!(flow, MermaidState::Rendered(_, _)), "{flow:?}");
        let sequence = render_mermaid("sequenceDiagram\n  A->>B: 你好", true);
        assert!(matches!(sequence, MermaidState::Rendered(_, _)), "{sequence:?}");
        let bad = render_mermaid("this is not a diagram", false);
        assert!(matches!(bad, MermaidState::Failed(_)));
        let empty = render_mermaid("   ", false);
        assert!(matches!(empty, MermaidState::Failed(_)));
    }

    #[test]
    fn estimates_text_width_for_wide_and_narrow_characters() {
        assert_eq!(text_width_em(""), 0.0);
        assert!((text_width_em("ab") - 1.2).abs() < 0.001);
        assert!((text_width_em("  ") - 0.6).abs() < 0.001);
        assert!((text_width_em("中文") - 2.0).abs() < 0.001);
        assert!((text_width_em("Ａ") - 1.0).abs() < 0.001);
        assert!((text_width_em("가") - 1.0).abs() < 0.001);
        assert!((text_width_em("😀") - 1.0).abs() < 0.001);
    }

    #[test]
    fn quotes_csv_fields_and_parses_svg_aspect_ratio() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("a\"b"), "\"a\"\"b\"");
        assert_eq!(csv_field("a\nb"), "\"a\nb\"");
        assert_eq!(csv_field("a\rb"), "\"a\rb\"");

        assert!((svg_aspect_ratio(r#"<svg viewBox="0 0 200 100"></svg>"#) - 2.0).abs() < 0.001);
        assert!((svg_aspect_ratio(r#"<svg viewBox="0 0 10 100"></svg>"#) - 0.2).abs() < 0.001);
        assert!((svg_aspect_ratio(r#"<svg viewBox="0 0 100 1"></svg>"#) - 8.0).abs() < 0.001);
        assert!((svg_aspect_ratio("<svg></svg>") - 16.0 / 9.0).abs() < 0.001);
        assert_eq!(normalize_source("e\u{301}"), "\u{e9}");
    }

    #[test]
    fn mermaid_cache_bytes_counts_key_and_state() {
        let key = ("abc".to_owned(), false);
        assert_eq!(mermaid_cache_bytes(&key, &MermaidState::Loading), 3);
        assert_eq!(mermaid_cache_bytes(&key, &MermaidState::Failed("err".into())), 6);
        assert_eq!(mermaid_cache_bytes(&key, &MermaidState::Rendered("svg".into(), 1.0)), 6);
    }

    #[test]
    fn formats_inline_markdown_for_table_exports() {
        let node = md_table(
            "| a |\n| --- |\n| **bold** *em* ~~del~~ `code` [link](https://x) |",
        );
        let Block::Paragraph { content, .. } = &node.children[1] else {
            panic!("cell is not a paragraph");
        };
        let mut out = String::new();
        inline_markdown(content, &mut out);
        assert_eq!(out, "**bold** *em* ~~del~~ `code` [link](https://x)");
    }

    #[test]
    fn table_geometry_and_exports_handle_invalid_nodes() {
        let mut node = md_table("| a | b |\n| --- | --- |\n| 1 | 2 |");
        node.children.clear();
        assert!(md_table_geometry(&node, 200.0).is_none());
        assert_eq!(md_table_to_markdown(&node), "");
        assert_eq!(md_table_to_csv(&node), "");

        let mut node = md_table("| a |\n| --- |\n| 1 |");
        node.attributes.insert("cols".into(), "0".into());
        assert!(md_table_geometry(&node, 200.0).is_none());
        assert_eq!(md_table_to_markdown(&node), "");
        assert_eq!(md_table_to_csv(&node), "");
        assert!(md_table_alignments(&node).is_empty());

        node.attributes.insert("cols".into(), "bad".into());
        assert_eq!(md_table_to_markdown(&node), "");
        assert!(md_table_alignments(&node).is_empty());
    }

    #[test]
    fn table_markdown_escapes_pipes_and_breaks() {
        let node = md_table("| a | b |\n| --- | --- |\n| x\\|y | z |");
        assert!(md_table_to_markdown(&node).contains("x\\|y"));
        assert!(!markdown_extensions().is_empty());
    }
}
