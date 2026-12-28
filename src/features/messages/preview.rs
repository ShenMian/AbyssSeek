use nsh_base::{
    dialog,
    text_view::{Block, CodeBlock, CustomNode, Document, text_view},
};
use nsh_core::prelude::*;

use super::blocks::{
    card_outline, code_language_label, copy_markdown_text, markdown_icon_button, table_layout,
    table_rows,
};
use crate::app::layout::is_mobile;
use crate::app::store::{AppStore, MarkdownPreview};
use crate::domain::view::Source;
use crate::markdown::{md_table_to_csv, md_table_to_markdown};
use crate::ui::{IconName, theme::*};

fn preview_dialog_frame(
    store: AppStore,
    label: String,
    code_style: bool,
    content: AnyElement,
) -> AnyElement {
    let mobile = is_mobile();
    dialog()
        .animation(ModalAnimation::Fade)
        .label(label)
        .flex_1()
        .items_center()
        .justify_center()
        .p(px(if mobile { 12.0 } else { 24.0 }))
        .bg(backdrop)
        .backdrop_blur(px(2.0))
        .on_cancel(move || store.close_preview())
        .child(
            view()
                .test_id("markdown-preview")
                .relative()
                .w_full()
                .max_w(px(960.0))
                .h(px(680.0))
                .max_h(relative(1.0))
                .flex_col()
                .rounded(px(16.0))
                .overflow_hidden()
                .bg(move || if code_style { code_bg() } else { bg() })
                .shadow(modal_shadows())
                .child(content)
                .child(card_outline(16.0, move || {
                    if code_style {
                        code_divider()
                    } else {
                        table_border()
                    }
                })),
        )
        .into_element()
}

fn preview_code_dialog(store: AppStore, language: Option<String>, code: String) -> AnyElement {
    let locale = store.locale();
    let copied = signal(false);
    let display = code_language_label(language.as_deref()).to_owned();
    let copy_code = code.clone();
    let line_count = code.lines().count().max(1);
    let numbers_text = (1..=line_count)
        .map(|number| number.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    let line_numbers = view()
        .test_id("code-preview-lines")
        .flex_col()
        .flex_none()
        .w(px(56.0))
        .py(px(16.0))
        .pl(px(16.0))
        .pr(px(12.0))
        .items_end()
        .child(
            text(numbers_text)
                .font_family(move || store.code_font_family())
                .text_size(px(13.0))
                .line_height(px(22.0))
                .text_right()
                .text_color(caption),
        );
    let mut block = CodeBlock::new(language, code);
    block.wrap = false;
    let code_view = view()
        .flex_1()
        .min_w(px(0.0))
        .child(
            text_view()
                .document(Some(Document::new(vec![Block::CodeBlock(block)])))
                .selectable(true)
                .w_full(),
        );
    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(46.0))
        .flex_shrink_0()
        .pl(px(15.0))
        .pr(px(15.0))
        .child(
            text(display.clone())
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
                    nsh_core::t!("copy", locale = locale.as_str()),
                    move || copy_markdown_text(store, copy_code.clone(), copied),
                ))
                .child(markdown_icon_button(
                    || IconName::CloseOutline16,
                    nsh_core::t!("close", locale = locale.as_str()),
                    move || store.close_preview(),
                )),
        );
    let content = view()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .child(header)
        .child(
            view()
                .w_full()
                .flex_shrink_0()
                .px(px(8.0))
                .child(view().w_full().h(px(1.0)).bg(code_divider)),
        )
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .child(
                    view()
                        .flex_row()
                        .items_start()
                        .w_full()
                        .child(line_numbers)
                        .child(code_view),
                ),
        )
        .into_element();
    preview_dialog_frame(store, display, true, content)
}

fn preview_table_body(
    node: CustomNode,
    sources_vec: Vec<Source>,
    store: AppStore,
) -> AnyElement {
    let available = signal(0.0_f32);
    let sources_stored = stored(sources_vec);
    let sources = computed(move || sources_stored.with(|sources| sources.clone()));
    view()
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .on_layout(move |bounds: &Bounds<Points>| {
            let width = bounds.size.width.0;
            if (available.get_untracked() - width).abs() > 0.5 {
                available.set(width);
            }
        })
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .child(dynamic(move || {
                    let width = available.get();
                    let Some(layout) = table_layout(&node, width) else {
                        return view().into_element();
                    };
                    let total: f32 = layout.widths.iter().sum();
                    let grid = view()
                        .flex_col()
                        .w(px(total))
                        .child(table_rows(&node, &layout, sources, store));
                    if width > 0.0 && total > width + 0.5 {
                        scroll()
                            .horizontal()
                            .w_full()
                            .child(grid)
                            .into_element()
                    } else {
                        view().w_full().child(grid).into_element()
                    }
                })),
        )
        .into_element()
}

fn preview_table_dialog(store: AppStore, node: CustomNode, sources: Vec<Source>) -> AnyElement {
    let locale = store.locale();
    let copied = signal(false);
    let copy_source = md_table_to_markdown(&node);
    let download_csv = md_table_to_csv(&node);
    let header = view()
        .w_full()
        .flex_row()
        .items_center()
        .justify_between()
        .min_h(px(46.0))
        .flex_shrink_0()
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
                    nsh_core::t!("copy", locale = locale.as_str()),
                    move || copy_markdown_text(store, copy_source.clone(), copied),
                ))
                .child(markdown_icon_button(
                    || IconName::DownloadOutline16,
                    nsh_core::t!("download", locale = locale.as_str()),
                    move || store.export_table_csv(download_csv.clone()),
                ))
                .child(markdown_icon_button(
                    || IconName::CloseOutline16,
                    nsh_core::t!("close", locale = locale.as_str()),
                    move || store.close_preview(),
                )),
        );
    let content = view()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .child(header)
        .child(
            view()
                .w_full()
                .flex_shrink_0()
                .h(px(1.0))
                .bg(table_border),
        )
        .child(preview_table_body(node, sources, store))
        .into_element();
    preview_dialog_frame(
        store,
        crate::translate(locale, "table.title"),
        false,
        content,
    )
}

pub fn preview_overlay(store: AppStore) -> impl IntoElement {
    dynamic(move || {
        let Some(preview) = store.preview.get() else {
            return view().into_element();
        };
        match preview {
            MarkdownPreview::Code { language, code } => {
                preview_code_dialog(store, language, code)
            }
            MarkdownPreview::Table { node, sources } => {
                preview_table_dialog(store, node, sources)
            }
        }
    })
}

