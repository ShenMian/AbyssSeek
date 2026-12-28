use std::{cell::Cell, time::Duration};

use nsh_base::{
    button,
    text_view::{CodeBlock, CodeHighlighter, CustomNode, MarkdownOptions, TextViewLinkPressEvent, text_view},
};
use nsh_core::prelude::*;

use super::blocks::{code_block_view, render_custom_node};
use super::{
    ScrollFollow, THINKING_PREVIEW_MAX_HEIGHT, action_button_size, branch_bar, copy_button,
    message_id_of,
};
use crate::app::layout::is_mobile;
use crate::app::store::{AppStore, ReadAloudStatus};
use crate::domain::describe::{Notice, NoticeAction, NoticePresentation, describe_reply};
use crate::domain::reply::can_continue_reply;
use crate::domain::types::{AssistantMessage, Message, ReplyBlock, ReplyStatus, StopReason, now_ms};
use crate::domain::view::{ReplyView, Source, Step, ToolStatus, build_reply_view, get_area_title, is_web_url};
use crate::features::search;
use crate::markdown::{markdown_extensions, markdown_plugins};
use crate::ui::{self, IconName, theme::*};

pub(super) fn limit_code_highlighting(markdown: &str) -> bool {
    markdown.len() > 24 * 1024 || markdown.matches("```").count() > 24
}

fn answer_markdown_text(
    store: AppStore,
    markdown: Memo<Option<String>>,
    streaming: Memo<bool>,
    sources: Memo<Vec<Source>>,
    is_last: Memo<bool>,
    answer_metrics: Signal<(f32, f32)>,
) -> impl IntoElement {
    let store_copy = store;
    let locale_now = store.locale();
    text_view()
        .markdown(move || markdown.get().map(SharedString::from))
        .options(move || MarkdownOptions {
            streaming: streaming.get(),
            preserve_line_breaks: true,
            alerts: false,
            ..MarkdownOptions::default()
        })
        .extensions(markdown_extensions())
        .selectable(true)
        .render_code_block(move |code: &CodeBlock| {
            code_block_view(code.clone(), store_copy, locale_now)
        })
        .on_link_press(move |event: &TextViewLinkPressEvent| {
            let url = event.url.to_string();
            if is_web_url(&url) {
                drop(open_url(url));
            }
        })
        .render_custom(move |node: &CustomNode| render_custom_node(node, sources, store_copy))
        .gap_3()
        .text_size(px(16.0))
        .line_height(px(28.0))
        .text_color(fg)
        .pb(px(6.0))
        .on_layout(move |bounds: &Bounds<Points>| {
            if is_last.get_untracked() {
                let lead = bounds.origin.y.0;
                let current = answer_metrics.get_untracked();
                if (current.0 - lead).abs() > 0.5 {
                    answer_metrics.set((lead, current.1));
                }
            }
        })
        .w_full()
}

#[derive(Clone, Copy)]
struct AssistantThinking {
    area_title: Memo<String>,
    title_visible: Memo<bool>,
    thinking_active: Memo<bool>,
    steps_open: Memo<bool>,
    preview_mode: Memo<bool>,
    preview_ref: ElementRef,
    steps_height: Signal<f32>,
    steps: Memo<Vec<Step>>,
    sources: Memo<Vec<Source>>,
    message_stopped: Memo<bool>,
    streaming: Memo<bool>,
    steps_len: Memo<usize>,
    expanded: Signal<bool>,
}

#[derive(Clone, Copy)]
struct AssistantAnswer {
    waiting: Memo<bool>,
    markdown: Memo<Option<String>>,
    streaming: Memo<bool>,
    sources: Memo<Vec<Source>>,
    error_notice: Memo<Option<Notice>>,
    reply: Memo<Option<AssistantMessage>>,
    is_last: Memo<bool>,
    answer_metrics: Signal<(f32, f32)>,
}

#[derive(Clone, Copy)]
struct AssistantActions {
    versions: Memo<(Vec<String>, usize)>,
    busy: Memo<bool>,
    show_actions: Memo<bool>,
    response_text: Memo<String>,
    read_text: Memo<String>,
    read_active: Memo<bool>,
    read_loading: Memo<bool>,
    refused: Memo<bool>,
    can_continue: Memo<bool>,
}

fn assistant_thinking_area(
    store: AppStore,
    message_id: impl Fn() -> String + Copy + 'static,
    thinking: AssistantThinking,
) -> impl IntoElement {
    let AssistantThinking {
        area_title,
        title_visible,
        thinking_active,
        steps_open,
        preview_mode,
        preview_ref,
        steps_height,
        steps,
        sources,
        message_stopped,
        streaming,
        steps_len,
        expanded,
    } = thinking;
    view()
        .flex_col()
        .mb(px(2.0))
        .child(when(move || title_visible.get(), move || {
            button()
                .on_press(move || {
                    expanded.update(|open| *open = !*open);
                })
                .test_id("thinking-toggle")
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .self_start()
                .h(px(34.0))
                .px(px(0.0))
                .mb(px(2.0))
                .text_color(muted_fg)
                .focus_visible(focus_ring)
                .child(
                    text(move || area_title.get())
                        .text_size(px(17.0))
                        .line_height(px(26.0)),
                )
                .child(dynamic(move || {
                    if thinking_active.get() {
                        ui::icon(if expanded.get() {
                            IconName::ChevronDownOutline20
                        } else {
                            IconName::ChevronExpandVerticalOutline20
                        })
                        .size(px(20.0))
                        .into_element()
                    } else {
                        ui::icon(IconName::ChevronRightOutline20)
                            .size(px(20.0))
                            .rotate(move || {
                                deg(if expanded.get() { 90.0 } else { 0.0 })
                            })
                            .transition_transform()
                            .duration(200.0)
                            .into_element()
                    }
                }))
        }))
        .child(when(
            move || steps_open.get() || !title_visible.get(),
            move || {
                dynamic(move || {
                    let step_ctx = StepRowCtx {
                        store,
                        sources,
                        message_stopped,
                        streaming,
                        steps_len,
                    };
                    let rows = view()
                        .flex_col()
                        .w_full()
                        .child(each(
                            steps,
                            step_key,
                            move |step, index| step_row(step_ctx, message_id, step, index),
                        ));
                    let measured = view()
                        .w_full()
                        .on_layout(move |bounds: &Bounds<Points>| {
                            let height = bounds.size.height.0;
                            if (steps_height.get_untracked() - height).abs() > 0.5 {
                                steps_height.set(height);
                            }
                        });
                    if preview_mode.get() {
                        measured
                            .child(
                                scroll()
                                    .w_full()
                                    .max_h(px(THINKING_PREVIEW_MAX_HEIGHT))
                                    .fading_edge_length(move || nsh_core::FadingEdge {
                                        start: px(0.0),
                                        end: px(12.0),
                                    })
                                    .scrollbar(false)
                                    .element_ref(&preview_ref)
                                    .test_id("thinking-preview")
                                    .child(rows),
                            )
                            .into_element()
                    } else {
                        measured.child(rows).into_element()
                    }
                })
            },
        ))
}

fn assistant_answer_section(
    store: AppStore,
    session_id: String,
    message_id: impl Fn() -> String + Copy + 'static,
    answer: AssistantAnswer,
) -> [AnyElement; 3] {
    let AssistantAnswer {
        waiting,
        markdown,
        streaming,
        sources,
        error_notice,
        reply,
        is_last,
        answer_metrics,
    } = answer;
    [
        when(move || waiting.get(), waiting_dots).into_element(),
        when(
            move || markdown.with(Option::is_some),
            move || {
                let sources = sources;
                when(
                    move || !streaming.get(),
                    move || {
                        provide_context(markdown_plugins());
                        if markdown.with_untracked(|markdown| {
                            markdown
                                .as_deref()
                                .is_some_and(limit_code_highlighting)
                        }) {
                            provide_context(CodeHighlighter::new(|_: &CodeBlock| Vec::new()));
                        }
                        answer_markdown_text(
                            store,
                            markdown,
                            streaming,
                            sources,
                            is_last,
                            answer_metrics,
                        )
                    },
                )
                .otherwise(move || {
                    answer_markdown_text(
                        store,
                        markdown,
                        streaming,
                        sources,
                        is_last,
                        answer_metrics,
                    )
                })
            },
        )
        .into_element(),
        when(
            move || error_notice.with(Option::is_some),
            move || error_notice_row(store, error_notice, reply, session_id.clone(), message_id),
        )
        .into_element(),
    ]
}

fn assistant_action_bar(
    store: AppStore,
    session_id: String,
    message_id: impl Fn() -> String + Copy + 'static,
    actions: AssistantActions,
) -> impl IntoElement {
    let AssistantActions {
        versions,
        busy,
        show_actions,
        response_text,
        read_text,
        read_active,
        read_loading,
        refused,
        can_continue,
    } = actions;
    let locale = store.locale();
    let sid_branch = session_id.clone();
    let sid_regen = session_id.clone();
    let sid_continue = session_id;
    view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .ml(px(-6.0))
        .pt(px(12.0))
        .pb(px(10.0))
        .child(branch_bar(store, sid_branch, versions, busy))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .opacity(move || if show_actions.get() { 1.0_f32 } else { 0.0_f32 })
                .transition_opacity()
                .duration(MOTION_INSTANT_MS)
                .ease_bezier(0.4, 0.0, 0.2, 1.0)
                .child(when(
                    move || !response_text.get().is_empty(),
                    move || copy_button(store, move || response_text.get()),
                ))
                .child(when(
                    move || !read_text.with(String::is_empty) && !refused.get(),
                    move || {
                        dynamic(move || {
                            let active = read_active.get();
                            let loading = read_loading.get();
                            let label = nsh_core::t!(if active { "tts.stop" } else { "tts.play" }, locale = locale.as_str()).to_owned();
                            let label_clone = label.clone();
                            let button = button()
                                .on_press(move || {
                                    let id = message_id();
                                    let text = read_text.get();
                                    store.toggle_read_aloud(&id, text);
                                })
                                .size(px(if is_mobile() { 34.0 } else { 28.0 }))
                                .rounded(px(4096.0))
                                .flex_row()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .text_color(tertiary)
                                .hover(|s| s.bg(ghost_hover))
                                .active(|s| s.bg(ghost_hover))
                                .transition_colors()
                                .duration(MOTION_INSTANT_MS)
                                .ease_bezier(0.4, 0.0, 0.2, 1.0)
                                .focus_visible(focus_ring)
                                .accessibility_label(label.clone())
                                .tooltip(ui::tooltip_bubble(label_clone, Placement::Bottom))
                                .child(if loading || active {
                                    reading_bars(loading).into_element()
                                } else {
                                    ui::icon(IconName::PlayMediaOutline16).size(px(16.0)).into_element()
                                });
                            button.into_element()
                        })
                    },
                ))
                .child(
                    ui::icon_btn()
                        .icon(IconName::RefreshOutline16)
                        .label(nsh_core::t!("regenerate", locale = locale.as_str()))
                        .tooltip_placement(Placement::Bottom)
                        .variant(ui::ButtonVariant::Ghost)
                        .size(action_button_size())
                        .disabled(move || busy.get() || refused.get())
                        .on_press(move || {
                            store.regenerate_reply(&sid_regen, &message_id());
                        }),
                ),
        )
        .child(when(move || can_continue.get(), move || {
            let sid = sid_continue.clone();
            view()
                .flex_1()
                .flex_row()
                .justify_end()
                .child(
                    ui::btn()
                        .variant(ui::ButtonVariant::Outline)
                        .size(ui::ButtonSize::Sm)
                        .disabled(move || busy.get())
                        .child(text(nsh_core::t!("continue.generating", locale = locale.as_str())).text_size(px(14.0)).line_height(px(22.0)))
                        .on_press(move || {
                            store.continue_reply(&sid, &message_id());
                        }),
                )
        }))
}

pub(super) fn assistant_row(
    store: AppStore,
    session_id: String,
    message: Memo<Option<Message>>,
    visible: Memo<Vec<String>>,
    follow: ScrollFollow,
) -> impl IntoElement {
    let ScrollFollow {
        answer_metrics,
        content_height,
        hold_padding,
        hold_total,
    } = follow;
    let message_id = message_id_of(message);
    let sid_versions = session_id.clone();
    let versions = computed(move || {
        let _ = store.branch_revision.get();
        let id = untracked(message_id);
        store.message_versions(&sid_versions, &id)
    });
    let sid_stream = session_id.clone();
    let streaming = computed(move || {
        let id = message_id();
        store.is_streaming(&sid_stream)
            && visible.with(|messages| messages.last().is_some_and(|m| m == &id))
    });
    let reply = computed(move || {
        message.with(|message| {
            message
                .as_ref()
                .and_then(|message| message.as_assistant().cloned())
        })
    });
    let reply_view = computed(move || {
        reply.with(|reply| {
            reply
                .as_ref()
                .map(|reply| build_reply_view(reply, streaming.get()))
        })
    });
    let notice = computed(move || {
        let locale = store.locale();
        reply.with(|reply| {
            reply.as_ref().and_then(|reply| {
                if streaming.get() {
                    None
                } else {
                    describe_reply(reply, locale)
                }
            })
        })
    });
    let refused = computed(move || {
        reply.with(|reply| {
            reply
                .as_ref()
                .is_some_and(|reply| reply.stop_reason == Some(StopReason::Refusal))
        })
    });
    let message_stopped = computed(move || {
        reply.with(|reply| {
            reply
                .as_ref()
                .is_some_and(|reply| reply.status == ReplyStatus::Stopped)
        })
    });
    let markdown = computed(move || {
        let notice_value = notice.get();
        if refused.get() {
            return notice_value
                .filter(|notice| notice.presentation == NoticePresentation::Response)
                .map(|notice| notice.text);
        }
        let mut markdown = reply_view
            .with(|view| view.as_ref().and_then(|view| view.answer_markdown.clone()));
        if let Some(notice) = notice_value
            .filter(|notice| notice.presentation == NoticePresentation::Response)
        {
            match markdown.as_mut() {
                Some(existing) if !existing.is_empty() => {
                    existing.push_str("\n\n");
                    existing.push_str(&notice.text);
                }
                _ => markdown = Some(notice.text),
            }
        }
        markdown
    });
    let error_notice = computed(move || {
        notice.get().and_then(|notice| {
            (notice.presentation == NoticePresentation::Error).then_some(notice)
        })
    });
    let steps = computed(move || {
        reply_view.with(|view| {
            view.as_ref()
                .map(|view| view.steps.clone())
                .unwrap_or_default()
        })
    });
    let steps_len = computed(move || steps.with(Vec::len));
    let thinking_enabled = computed(move || {
        let explicit = reply.with(|reply| reply.as_ref().and_then(|reply| reply.thinking));
        explicit.unwrap_or_else(|| {
            steps.with(|steps| steps.iter().any(|step| matches!(step, Step::Thinking(_))))
        })
    });
    let has_steps = computed(move || !steps.with(Vec::is_empty));
    let area_visible = computed(move || {
        has_steps.get() || (thinking_enabled.get() && streaming.get())
    });
    let title_visible = computed(move || thinking_enabled.get() && area_visible.get());
    let has_response = computed(move || markdown.with(Option::is_some));
    let answer_started = computed(move || {
        has_response.get()
            || steps.with(|steps| {
                steps
                    .iter()
                    .any(|step| matches!(step, Step::Text(_)))
            })
    });
    let thinking_active = computed(move || {
        streaming.get()
            && !message_stopped.get()
            && !answer_started.get()
            && thinking_enabled.get()
    });
    let expanded = signal(false);
    let steps_open = computed(move || expanded.get() || thinking_active.get());
    let preview_mode = computed(move || thinking_active.get() && !expanded.get());
    let preview_ref = element_ref();
    let steps_height = signal(0.0_f32);
    effect(move || {
        let preview = preview_mode.get();
        let _ = steps_len.get();
        let _ = steps.with(|steps| {
            steps
                .iter()
                .filter_map(|step| match step {
                    Step::Thinking(thinking) => Some(
                        thinking
                            .blocks
                            .iter()
                            .map(|block| match block {
                                ReplyBlock::Thinking { thinking, .. } => thinking.len(),
                                _ => 0,
                            })
                            .sum::<usize>(),
                    ),
                    _ => None,
                })
                .sum::<usize>()
        });
        if preview && preview_ref.node().is_some() {
            preview_ref.scroll_to_end(motion_allowed());
        }
    });
    let tick = signal(0u32);
    let title_active = computed(move || streaming.get() && !has_response.get());
    effect(move || {
        if !title_active.get() {
            return;
        }
        let timer = set_interval(Duration::from_secs(1), move || {
            tick.update(|value| *value = value.wrapping_add(1));
        });
        cleanup(move || timer.cancel());
    });
    let area_title = computed(move || {
        let _ = tick.get();
        let streaming = streaming.get();
        let has_response = has_response.get();
        let locale = store.locale();
        reply_view.with(|view| {
            view.as_ref().map_or_else(
                || nsh_core::t!("message.thinking", locale = locale.as_str()).to_owned(),
                |view| get_area_title(locale, view, streaming, now_ms(), has_response),
            )
        })
    });
    let waiting = computed(move || {
        streaming.get()
            && !refused.get()
            && !has_response.get()
            && !thinking_enabled.get()
            && steps.with(Vec::is_empty)
    });
    let sources_for_custom = computed(move || {
        reply_view.with(|view| {
            view.as_ref()
                .map(|view| view.sources.clone())
                .unwrap_or_default()
        })
    });
    let sid_busy = session_id.clone();
    let busy = computed(move || store.is_streaming(&sid_busy));
    let is_last = computed(move || {
        let id = message_id();
        visible.with(|messages| messages.last().is_some_and(|m| m == &id))
    });
    let content_shown = computed(move || steps_open.get() || !title_visible.get());
    let was_shown = Cell::new(false);
    let was_preview = Cell::new(false);
    effect(move || {
        let shown = content_shown.get();
        let preview = preview_mode.get();
        // The preview folding away under a live reply holds its height for
        // the list to release as the answer grows.
        if was_shown.get() && !shown && was_preview.get() && is_last.get() {
            let height = steps_height.get_untracked();
            let total = content_height.get_untracked();
            if height > 0.0 && total > 0.0 {
                hold_total.set(total);
                hold_padding.set(height);
            }
        }
        was_shown.set(shown);
        was_preview.set(preview);
    });
    let can_continue = computed(move || {
        is_last.get()
            && reply.with(|reply| reply.as_ref().is_some_and(can_continue_reply))
    });
    let response_text = computed(move || response_text(&reply_view, &notice, &refused));
    let read_text = computed(move || response_text.get());
    let hovered = signal(false);
    let mobile = is_mobile();
    let show_actions = computed(move || hovered.get() || is_last.get() || mobile);
    let read_active = computed(move || {
        let id = message_id();
        store.read_aloud.with(|state| {
            state.status != ReadAloudStatus::Idle
                && state.message_id.as_deref() == Some(id.as_str())
        })
    });
    let read_loading = computed(move || {
        let id = message_id();
        store.read_aloud.with(|state| {
            state.status == ReadAloudStatus::Loading
                && state.message_id.as_deref() == Some(id.as_str())
        })
    });
    let sid_error = session_id.clone();
    let thinking = AssistantThinking {
        area_title,
        title_visible,
        thinking_active,
        steps_open,
        preview_mode,
        preview_ref,
        steps_height,
        steps,
        sources: sources_for_custom,
        message_stopped,
        streaming,
        steps_len,
        expanded,
    };
    let answer = AssistantAnswer {
        waiting,
        markdown,
        streaming,
        sources: sources_for_custom,
        error_notice,
        reply,
        is_last,
        answer_metrics,
    };
    let actions = AssistantActions {
        versions,
        busy,
        show_actions,
        response_text,
        read_text,
        read_active,
        read_loading,
        refused,
        can_continue,
    };
    let mut body = view()
        .flex_col()
        .gap_2()
        .child(when(
            move || !refused.get() && area_visible.get(),
            move || assistant_thinking_area(store, message_id, thinking),
        ));
    for child in assistant_answer_section(store, sid_error, message_id, answer) {
        body = body.child(child);
    }

    view()
        .w_full()
        .flex_col()
        .gap_1()
        .on_layout(move |bounds: &Bounds<Points>| {
            if is_last.get_untracked() {
                let height = bounds.size.height.0;
                let current = answer_metrics.get_untracked();
                if (current.1 - height).abs() > 0.5 {
                    answer_metrics.set((current.0, height));
                }
            }
        })
        .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
        .child(body)
        .child(when(
            move || {
                !streaming.get()
                    && !refused.get()
                    && reply_view.with(|view| {
                        view.as_ref()
                            .is_some_and(|view| !view.search_results.is_empty())
                    })
            },
            move || search::search_summary_chip(store, message_id, reply_view),
        ))
        .child(when(
            move || !streaming.get(),
            move || assistant_action_bar(store, session_id.clone(), message_id, actions),
        ))
}

fn response_text(
    reply_view: &Memo<Option<ReplyView>>,
    notice: &Memo<Option<Notice>>,
    refused: &Memo<bool>,
) -> String {
    let notice_value = notice.get();
    if refused.get() {
        return notice_value
            .filter(|notice| notice.presentation == NoticePresentation::Response)
            .map(|notice| notice.text)
            .unwrap_or_default();
    }
    let answer = reply_view
        .with(|view| view.as_ref().and_then(|view| view.answer_text.clone()))
        .unwrap_or_default();
    let notice_text = notice_value
        .filter(|notice| notice.presentation == NoticePresentation::Response)
        .map(|notice| notice.text)
        .unwrap_or_default();
    match (answer.is_empty(), notice_text.is_empty()) {
        (true, true) => String::new(),
        (false, true) => answer,
        (true, false) => notice_text,
        (false, false) => format!("{answer}\n\n{notice_text}"),
    }
}

pub(super) fn step_key(step: &Step) -> String {
    match step {
        Step::Search(step) => format!("search:{}", step.key),
        Step::Open(_) => "open".to_owned(),
        Step::Find(_) => "find".to_owned(),
        Step::ReadLink(_) => "read".to_owned(),
        Step::Thinking(step) => format!("thinking:{}", step.key),
        Step::Text(step) => format!("text:{}", step.key),
    }
}

fn content_step_row(
    content: Memo<SharedString>,
    active: bool,
    is_last: Memo<bool>,
    disable_links: bool,
    sources: Memo<Vec<Source>>,
    store: AppStore,
) -> AnyElement {
    let mut dot = view()
        .size(px(5.0))
        .rounded(px(3.0))
        .bg(move || if active { primary() } else { tertiary() });
    if active && motion_allowed() {
        dot = dot.animation(
            KeyframeAnimation::new(Keyframes::Pulse)
                .duration(1500.0)
                .easing([0.0, 0.0, 0.58, 1.0]),
        );
    }
    let marker = view()
        .size(px(16.0))
        .items_center()
        .justify_center()
        .child(dot);
    view()
        .relative()
        .flex_row()
        .items_start()
        .gap(px(6.0))
        .w_full()
        .pt(px(5.0))
        .pb(move || if is_last.get() { px(0.0) } else { px(5.0) })
        .child(
            view()
                .absolute()
                .left(px(7.5))
                .top(px(31.0))
                .bottom(move || if is_last.get() { px(1.0) } else { px(-7.0) })
                .w(px(1.0))
                .bg(dimmed),
        )
        .child(view().flex_shrink_0().mt(px(4.0)).child(marker))
        .child(
            text_view()
                .markdown(move || Some(content.get()))
                .options(MarkdownOptions {
                    streaming: active,
                    preserve_line_breaks: true,
                    alerts: false,
                    ..MarkdownOptions::default()
                })
                .extensions(markdown_extensions())
                .selectable(true)
                .render_code_block(move |code: &CodeBlock| {
                    code_block_view(code.clone(), store, store.locale())
                })
                .on_link_press(move |event: &TextViewLinkPressEvent| {
                    if !disable_links {
                        let url = event.url.to_string();
                        if is_web_url(&url) {
                            drop(open_url(url));
                        }
                    }
                })
                .render_custom(move |node: &CustomNode| render_custom_node(node, sources, store))
                .gap_3()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(14.0))
                .line_height(px(24.0))
                .text_color(muted_fg)
                .w_full(),
        )
        .into_element()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepRowMode {
    ThinkingActive,
    ThinkingSettled,
    Text,
    Tool,
}

#[derive(Clone, Copy)]
struct StepRowCtx {
    store: AppStore,
    sources: Memo<Vec<Source>>,
    message_stopped: Memo<bool>,
    streaming: Memo<bool>,
    steps_len: Memo<usize>,
}

fn step_row(
    ctx: StepRowCtx,
    message_id: impl Fn() -> String + Copy + 'static,
    step: ReadSignal<Step>,
    index: ReadSignal<usize>,
) -> impl IntoElement {
    let StepRowCtx {
        store,
        sources,
        message_stopped,
        streaming,
        steps_len,
    } = ctx;
    let tick = signal(0u32);
    effect(move || {
        let rotating = step.with(|step| {
            matches!(
                step,
                Step::Search(search)
                    if search.status == ToolStatus::Wip && search.queries.len() > 1
            )
        });
        if !rotating {
            return;
        }
        let timer = set_interval(Duration::from_secs(2), move || {
            tick.update(|value| *value = value.wrapping_add(1));
        });
        cleanup(move || timer.cancel());
    });
    let is_last = computed(move || index.get() + 1 >= steps_len.get());
    let mode = computed(move || {
        step.with(|step| match step {
            Step::Thinking(thinking) => {
                let active = streaming.get()
                    && !message_stopped.get()
                    && matches!(
                        thinking.blocks.last(),
                        Some(ReplyBlock::Thinking {
                            started_at: Some(_),
                            ended_at: None,
                            ..
                        })
                    );
                if active {
                    StepRowMode::ThinkingActive
                } else {
                    StepRowMode::ThinkingSettled
                }
            }
            Step::Text(_) => StepRowMode::Text,
            Step::Search(_) | Step::Open(_) | Step::Find(_) | Step::ReadLink(_) => {
                StepRowMode::Tool
            }
        })
    });
    let step_content = computed(move || {
        step.with(|step| match step {
            Step::Thinking(thinking) => SharedString::from(
                thinking
                    .blocks
                    .iter()
                    .filter_map(|block| match block {
                        ReplyBlock::Thinking { thinking, .. } => Some(thinking.as_str()),
                        _ => None,
                    })
                    .collect::<String>(),
            ),
            Step::Text(text) => SharedString::from(text.markdown.clone()),
            _ => SharedString::default(),
        })
    });
    view().w_full().child(dynamic(move || match mode.get() {
        StepRowMode::ThinkingActive => {
            content_step_row(step_content, true, is_last, true, sources, store)
        }
        StepRowMode::ThinkingSettled => {
            provide_context(markdown_plugins());
            content_step_row(step_content, false, is_last, true, sources, store)
        }
        StepRowMode::Text => {
            provide_context(markdown_plugins());
            content_step_row(step_content, false, is_last, false, sources, store)
        }
        StepRowMode::Tool => {
            let last = is_last.get();
            match step.with(Clone::clone) {
                Step::Search(search) => {
                    search::search_step_row(store, message_id, message_stopped, search, tick, last)
                }
                Step::Open(open) => search::open_step_row(store, sources, open, last),
                Step::Find(find) => search::find_step_row(store, find, last),
                Step::ReadLink(link) => search::read_link_row(store, link, last),
                Step::Thinking(_) | Step::Text(_) => view().into_element(),
            }
        }
    }))
}

fn waiting_dots() -> impl IntoElement {
    let mut row = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .h(px(34.0));
    for index in 0..3 {
        let opacity = animated_value(1.0);
        if motion_allowed() {
            // Waiting dots: 1500ms linear loop, 1 -> 0.3 (500ms)
            // -> 0.3 (1000ms) -> 1, staggered 100ms per dot.
            opacity.keyframes(
                [
                    Keyframe::at(0.0, 1.0),
                    Keyframe::at(1.0 / 3.0, 0.3),
                    Keyframe::at(2.0 / 3.0, 0.3),
                    Keyframe::at(1.0, 1.0),
                ],
                KeyframeTiming::new(1500.0)
                    .delay(index as f32 * 100.0)
                    .easing(Easing::Linear)
                    .infinite(),
            );
        } else {
            opacity.set(0.6);
        }
        row = row.child(
            view()
                .size(px(6.0))
                .rounded(px(3.0))
                .bg(dimmed)
                .bind_opacity(&opacity),
        );
    }
    row
}

fn reading_bars(loading: bool) -> impl IntoElement {
    let heights = if loading {
        [4.0; 4]
    } else {
        [7.0, 14.0, 4.0, 10.0]
    };
    let mut row = view()
        .size(px(16.0))
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(2.0));
    for (index, height) in heights.into_iter().enumerate() {
        let mut bar = view()
            .w(px(2.0))
            .h(px(height))
            .rounded(px(1.0))
            .bg(move || if loading { tts_loading_bar() } else { primary() });
        if motion_allowed() {
            bar = bar.animation(
                KeyframeAnimation::new(Keyframes::Pulse)
                    .duration(1600.0)
                    .delay(index as f32 * 100.0)
                    .easing([0.0, 0.0, 1.0, 1.0]),
            );
        }
        row = row.child(bar);
    }
    row
}

fn error_notice_row(
    store: AppStore,
    notice: Memo<Option<Notice>>,
    _reply: Memo<Option<AssistantMessage>>,
    _session_id: String,
    _message_id: impl Fn() -> String + Copy + 'static,
) -> impl IntoElement {
    let locale = store.locale();
    let action = computed(move || notice.get().and_then(|notice| notice.action));
    let action_link = move |label: String, on_press: Box<dyn Fn() + 'static>| {
        button()
            .on_press(on_press)
            .px(px(0.0))
            .py(px(0.0))
            .text_size(px(14.0))
            .line_height(px(22.0))
            .text_color(link)
            .hover(|s| s.underline().text_decoration_color(link))
            .focus_visible(focus_ring)
            .child(text(label).text_size(px(14.0)).line_height(px(22.0)))
    };
    view()
        .flex_row()
        .items_start()
        .flex_wrap()
        .gap(px(6.0))
        .mt(px(8.0))
        .child(
            ui::icon(IconName::WarningOutline16)
                .size(px(16.0))
                .mt(px(3.0))
                .text_color(destructive),
        )
        .child(
            text(move || notice.get().map(|notice| notice.text).unwrap_or_default())
                .min_w(px(180.0))
                .text_size(px(14.0))
                .line_height(px(22.0))
                .text_color(destructive)
                .selectable(true),
        )
        .child(when(
            move || action.get() == Some(NoticeAction::ApiKey),
            move || {
                let store = store;
                action_link(
                    nsh_core::t!("change.api.key", locale = locale.as_str()),
                    Box::new(move || {
                        store.open_settings(crate::app::store::SettingsSection::Data);
                    }),
                )
            },
        ))
        .child(when(
            move || action.get() == Some(NoticeAction::TopUp),
            move || {
                action_link(
                    nsh_core::t!("top.up", locale = locale.as_str()),
                    Box::new(|| {
                        drop(open_url("https://platform.deepseek.com/top_up"));
                    }),
                )
            },
        ))
}

