use std::collections::{HashMap, HashSet};

use nsh_base::button;
use nsh_core::platform::Locale;
use nsh_core::prelude::*;

use crate::domain::tree_nav::{
    GRAPH_NODE_H, GRAPH_NODE_W, MinimapBox, MinimapGeometry, TreeNavGraph, TreeNavGraphEdge,
    TreeNavGraphNode, TreeNavModel, TreeNavRow, edge_on_path, graph_tree_layout, selected_path,
};
use crate::ui::theme::*;

const RAIL_W: f32 = 34.0;
const HOVER_GAP: f32 = 8.0;
const CARD_W: f32 = 520.0;
const CARD_H: f32 = 460.0;
const CARD_MIN_H: f32 = 96.0;
const GRAPH_PAD: f32 = 14.0;
const LINE_W: f32 = 1.5;
const WHEEL_LINE_H: f32 = 36.0;
const ZOOM_MIN: f32 = 0.5;
const ZOOM_MAX: f32 = 2.0;
const MINI_W: f32 = 34.0;
const MINI_PAD: f32 = 12.0;
const MINI_PAD_X: f32 = 6.0;
const MINI_MAX_LANE_GAP: f32 = 9.0;
const MINI_MAX_ROW_GAP: f32 = 10.0;

fn path_line_color() -> AdaptiveColor {
    primary().opacity(0.45)
}

fn branch_line_color() -> AdaptiveColor {
    border()
}

fn dot_scale(geo: &MinimapGeometry, max_lane: usize) -> f32 {
    let lane_gap = if max_lane > 0 {
        geo.lane_gap
    } else {
        geo.row_gap.max(10.0)
    };
    (geo.row_gap / 10.0)
        .min(lane_gap / 12.0)
        .clamp(0.4, 1.0)
}

/// Tree-diagram conversation navigator.
///
/// The tree is derived live from the open session's user turns, and the
/// selected branch follows the session's visible path. The collapsed rail is
/// a full-tree minimap; hovering expands a pannable node-link graph at a
/// readable fixed node size, centered on the active turn. Pressing a node
/// asks the chat to reveal that message's branch and scroll to it.
pub fn tree_nav(
    locale: Locale,
    model: Memo<TreeNavModel>,
    active_id: Memo<Option<String>>,
    area_size: Signal<(f32, f32)>,
    footer_height: Signal<Points>,
    on_select: impl Fn(String) + Copy + 'static,
) -> impl IntoElement {
    let nav_rows = computed(move || model.with(|model| model.rows.clone()));
    let max_lane = computed(move || model.with(|model| model.max_lane));
    let graph = computed(move || model.with(|model| graph_tree_layout(&model.roots)));
    let active_path = computed(move || {
        model.with(|model| selected_path(&model.roots, &HashMap::new()))
    });

    let count = computed(move || model.with(|model| model.rows.len()));
    let available_h = computed(move || {
        (area_size.with(|size| size.1) - footer_height.with(|height| height.0)).max(0.0)
    });
    let visible = computed(move || {
        count.get() >= 2
            && area_size.with(|size| size.0) >= 768.0
            && available_h.get() >= 150.0
            && !is_terminal()
    });

    let expanded = signal(false);
    let zoom = signal(1.0_f32);
    let pan_x = signal(0.0_f32);
    let pan_y = signal(0.0_f32);
    let drag_last = signal(None::<(f32, f32)>);
    let mini_h = computed(move || {
        let rows = nav_rows.with(|rows| rows.len()) as f32;
        let desired = (rows * 8.0 + MINI_PAD * 2.0).clamp(64.0, 252.0);
        desired.min((available_h.get() - 8.0).max(64.0))
    });
    let mini_top = computed(move || ((available_h.get() - mini_h.get()) / 2.0).max(0.0));
    let card_w = computed(move || {
        let available = area_size.with(|size| size.0) - 16.0 - RAIL_W - HOVER_GAP - 8.0;
        available.clamp(280.0, CARD_W)
    });
    let hover_w = computed(move || RAIL_W + HOVER_GAP + card_w.get());
    let content_size = computed(move || {
        graph.with(|graph| {
            if graph.nodes.is_empty() {
                (GRAPH_PAD * 2.0, GRAPH_NODE_H + GRAPH_PAD * 2.0)
            } else {
                (
                    graph.width + GRAPH_PAD * 2.0,
                    graph.height + GRAPH_PAD * 2.0,
                )
            }
        })
    });
    let card_h = computed(move || {
        let content_h = content_size.get().1;
        content_h
            .clamp(CARD_MIN_H, CARD_H)
            .min((available_h.get() - 16.0).max(CARD_MIN_H))
    });
    let card_top = computed(move || ((available_h.get() - card_h.get()) / 2.0).max(0.0));
    let max_pan = computed(move || {
        let (content_w, content_h) = content_size.get();
        let zoom = zoom.get();
        (
            (content_w * zoom - card_w.get()).max(0.0),
            (content_h * zoom - card_h.get()).max(0.0),
        )
    });
    let origin = computed(move || {
        let (content_w, content_h) = content_size.get();
        let zoom = zoom.get();
        (
            ((card_w.get() - content_w * zoom) / 2.0).max(0.0),
            ((card_h.get() - content_h * zoom) / 2.0).max(0.0),
        )
    });
    let initial_pan = computed(move || {
        let (content_w, content_h) = content_size.get();
        let card_w = card_w.get();
        let card_h = card_h.get();
        let max_x = (content_w - card_w).max(0.0);
        let max_y = (content_h - card_h).max(0.0);
        if max_x <= 0.0 && max_y <= 0.0 {
            return (0.0, 0.0);
        }
        let active = active_id.get();
        let Some(node) = active.and_then(|id| {
            graph.with(|graph| {
                graph
                    .nodes
                    .iter()
                    .find(|node| node.id == id)
                    .map(|node| (node.x, node.y))
            })
        }) else {
            return (0.0, 0.0);
        };
        let center_x = GRAPH_PAD + node.0 + GRAPH_NODE_W / 2.0;
        let center_y = GRAPH_PAD + node.1 + GRAPH_NODE_H / 2.0;
        (
            (center_x - card_w / 2.0).clamp(0.0, max_x),
            (center_y - card_h / 2.0).clamp(0.0, max_y),
        )
    });
    let recenter = move || {
        zoom.set(1.0);
        let (x, y) = initial_pan.get();
        pan_x.set(x);
        pan_y.set(y);
    };

    when(move || visible.get(), move || {
        let mini_tree = dynamic(move || {
            let rows = nav_rows.get();
            let path = active_path.get();
            let active = active_id.get();
            let height = mini_h.get();
            build_minimap(
                &rows,
                max_lane.get(),
                &path,
                active.as_deref(),
                MinimapBox {
                    width: MINI_W,
                    height,
                    pad_x: MINI_PAD_X,
                    pad_y: MINI_PAD,
                    max_lane_gap: MINI_MAX_LANE_GAP,
                    max_row_gap: MINI_MAX_ROW_GAP,
                },
            )
            .test_id("tree-nav-mini")
            .into_element()
        });
        let panel = when(move || expanded.get(), move || {
            let canvas = dynamic(move || {
                let path = active_path.get();
                let active = active_id.get();
                let (content_w, content_h) = content_size.get();
                let zoom = zoom.get();
                let graph = graph.get();
                graph_canvas(
                    &graph,
                    content_w,
                    content_h,
                    zoom,
                    &path,
                    active.as_deref(),
                    on_select,
                )
                .absolute()
                .left(move || px(origin.get().0 - pan_x.get()))
                .top(move || px(origin.get().1 - pan_y.get()))
                .into_element()
            });
            let viewport = view()
                .test_id("tree-nav-graph")
                .relative()
                .w_full()
                .h_full()
                .overflow_hidden()
                .cursor(Cursor::Grab)
                .on_wheel(move |event: &WheelEvent| {
                    let (content_w, content_h) = content_size.get();
                    let view_w = card_w.get();
                    let view_h = card_h.get();
                    let old_zoom = zoom.get();
                    let delta = event.delta.points(px(WHEEL_LINE_H));
                    let factor = (-delta.y.0 / 600.0).exp();
                    if (factor - 1.0).abs() < f32::EPSILON {
                        return;
                    }
                    let new_zoom = (old_zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
                    if (new_zoom - old_zoom).abs() < 1e-4 {
                        return;
                    }
                    let pointer_x = event.position.x.0;
                    let pointer_y = event.position.y.0;
                    let old_origin_x = ((view_w - content_w * old_zoom) / 2.0).max(0.0);
                    let old_origin_y = ((view_h - content_h * old_zoom) / 2.0).max(0.0);
                    let content_x = (pointer_x - (old_origin_x - pan_x.get())) / old_zoom;
                    let content_y = (pointer_y - (old_origin_y - pan_y.get())) / old_zoom;
                    let new_origin_x = ((view_w - content_w * new_zoom) / 2.0).max(0.0);
                    let new_origin_y = ((view_h - content_h * new_zoom) / 2.0).max(0.0);
                    let max_x = (content_w * new_zoom - view_w).max(0.0);
                    let max_y = (content_h * new_zoom - view_h).max(0.0);
                    pan_x.set(
                        (new_origin_x - pointer_x + content_x * new_zoom).clamp(0.0, max_x),
                    );
                    pan_y.set(
                        (new_origin_y - pointer_y + content_y * new_zoom).clamp(0.0, max_y),
                    );
                    zoom.set(new_zoom);
                })
                .on_press_down(move |event: &PressEvent| {
                    drag_last.set(Some((
                        event.page_position.x.0,
                        event.page_position.y.0,
                    )));
                })
                .on_mouse_move(move |event: &MouseEvent| {
                    if event.pressed_button.is_none() {
                        drag_last.set(None);
                        return;
                    }
                    let now = (event.page_position.x.0, event.page_position.y.0);
                    if let Some((last_x, last_y)) = drag_last.get() {
                        let (max_x, max_y) = max_pan.get();
                        let dx = now.0 - last_x;
                        let dy = now.1 - last_y;
                        if dx != 0.0 {
                            pan_x.update(|value| *value = (*value - dx).clamp(0.0, max_x));
                        }
                        if dy != 0.0 {
                            pan_y.update(|value| *value = (*value - dy).clamp(0.0, max_y));
                        }
                    }
                    drag_last.set(Some(now));
                })
                .on_mouse_up(move |_: &MouseEvent| drag_last.set(None))
                .on_mouse_leave(move |_: &MouseEvent| drag_last.set(None))
                .child(canvas);
            view()
                .test_id("tree-nav-card")
                .absolute()
                .right(px(RAIL_W + HOVER_GAP))
                .top(move || px(card_top.get()))
                .w(move || px(card_w.get()))
                .h(move || px(card_h.get()))
                .rounded(px(16.0))
                .shadow(soft_shadows())
                .border_1()
                .border_color(border)
                .bg(scroll_nav_card_bg)
                .overflow_hidden()
                .flex_col()
                .child(viewport)
        });
        view()
            .absolute()
            .top_0()
            .bottom(move || Length::from(footer_height.get()))
            .right(px(16.0))
            .w(move || px(if expanded.get() { hover_w.get() } else { RAIL_W }))
            .z_index(6)
            .role(AccessibilityRole::Group)
            .label(nsh_core::t!("tree.nav", locale = locale.as_str()))
            .on_mouse_enter(move |_: &MouseEvent| {
                if !expanded.get() {
                    recenter();
                    expanded.set(true);
                }
            })
            .on_mouse_leave(move |_: &MouseEvent| {
                drag_last.set(None);
                expanded.set(false);
            })
            .child(
                view()
                    .absolute()
                    .right_0()
                    .top(move || px(mini_top.get()))
                    .w(px(RAIL_W))
                    .h(move || px(mini_h.get()))
                    .rounded(px(17.0))
                    .bg(scroll_nav_bg())
                    .backdrop_blur(px(5.0)),
            )
            .child(
                button()
                    .test_id("tree-nav-toggle")
                    .accessibility_label(nsh_core::t!("tree.nav", locale = locale.as_str()))
                    .expanded(move || Some(expanded.get()))
                    .on_press(move || {
                        let open = !expanded.get();
                        if open {
                            recenter();
                        }
                        expanded.set(open);
                    })
                    .absolute()
                    .right_0()
                    .top(move || px(mini_top.get()))
                    .w(px(RAIL_W))
                    .h(move || px(mini_h.get()))
                    .px(px(0.0))
                    .py(px(0.0))
                    .rounded(px(17.0))
                    .bg(AdaptiveColor::TRANSPARENT)
                    .hover(|s| s.bg(AdaptiveColor::TRANSPARENT))
                    .focus_visible(focus_ring)
                    .cursor(Cursor::Pointer)
                    .child(mini_tree),
            )
            .child(panel)
    })
    .into_element()
}

#[allow(clippy::too_many_arguments)]
fn graph_canvas(
    graph: &TreeNavGraph,
    width: f32,
    height: f32,
    zoom: f32,
    active_path: &[String],
    active_turn: Option<&str>,
    on_select: impl Fn(String) + Copy + 'static,
) -> View {
    let active_edges: HashSet<(&str, &str)> = active_path
        .windows(2)
        .map(|pair| (pair[0].as_str(), pair[1].as_str()))
        .collect();
    let active_nodes: HashSet<&str> = active_path.iter().map(String::as_str).collect();
    let mut canvas = view()
        .relative()
        .w(px(width * zoom))
        .h(px(height * zoom))
        .flex_shrink_0();
    for edge in graph
        .edges
        .iter()
        .filter(|edge| !active_edges.contains(&(edge.from.as_str(), edge.to.as_str())))
    {
        for line in graph_edge_segments(edge, zoom, false) {
            canvas = canvas.child(line);
        }
    }
    for edge in graph
        .edges
        .iter()
        .filter(|edge| active_edges.contains(&(edge.from.as_str(), edge.to.as_str())))
    {
        for line in graph_edge_segments(edge, zoom, true) {
            canvas = canvas.child(line);
        }
    }
    for node in &graph.nodes {
        let on_path = active_nodes.contains(node.id.as_str());
        canvas = canvas.child(graph_node(
            node,
            zoom,
            on_path,
            active_turn,
            on_select,
        ));
    }
    canvas
}

fn graph_edge_segments(edge: &TreeNavGraphEdge, zoom: f32, on_path: bool) -> Vec<View> {
    let color = if on_path {
        path_line_color()
    } else {
        branch_line_color()
    };
    let line_w = (LINE_W * zoom).max(1.0);
    let x1 = (GRAPH_PAD + edge.from_x) * zoom;
    let y1 = (GRAPH_PAD + edge.from_y) * zoom;
    let x2 = (GRAPH_PAD + edge.to_x) * zoom;
    let y2 = (GRAPH_PAD + edge.to_y) * zoom;
    if (edge.to_x - edge.from_x).abs() < 0.5 {
        return vec![
            view()
                .absolute()
                .left(px(x1 - line_w / 2.0))
                .top(px(y1))
                .w(px(line_w))
                .h(px((y2 - y1).max(0.0)))
                .bg(color),
        ];
    }
    let mid = (y1 + y2) / 2.0;
    vec![
        view()
            .absolute()
            .left(px(x1 - line_w / 2.0))
            .top(px(y1))
            .w(px(line_w))
            .h(px((mid + line_w / 2.0 - y1).max(0.0)))
            .bg(color),
        view()
            .absolute()
            .left(px(x1.min(x2) - line_w / 2.0))
            .top(px(mid - line_w / 2.0))
            .w(px((x2 - x1).abs() + line_w))
            .h(px(line_w))
            .bg(color),
        view()
            .absolute()
            .left(px(x2 - line_w / 2.0))
            .top(px(mid))
            .w(px(line_w))
            .h(px((y2 - mid).max(0.0)))
            .bg(color),
    ]
}

fn graph_node(
    node: &TreeNavGraphNode,
    zoom: f32,
    on_path: bool,
    active_turn: Option<&str>,
    on_select: impl Fn(String) + Copy + 'static,
) -> impl IntoElement {
    let id = node.id.clone();
    let title = node.title.clone();
    let label = title.clone();
    let current = active_turn == Some(node.id.as_str());
    let x = (GRAPH_PAD + node.x) * zoom;
    let y = (GRAPH_PAD + node.y) * zoom;
    let width = GRAPH_NODE_W * zoom;
    let height = GRAPH_NODE_H * zoom;
    let pad_x = 8.0 * zoom;
    let font = 12.0 * zoom;
    let line_h = 16.0 * zoom;
    let motion_ms = if motion_allowed() { MOTION_INSTANT_MS } else { 0.0 };
    button()
        .on_press(move || on_select(id.clone()))
        .role(AccessibilityRole::TreeItem)
        .accessibility_label(move || Some(SharedString::from(label.clone())))
        .selected(move || current)
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(width))
        .h(px(height))
        .px(px(pad_x))
        .py(px(0.0))
        .flex_row()
        .items_center()
        .rounded(px((10.0 * zoom).max(4.0)))
        .border_1()
        .border_color(if current {
            primary()
        } else if on_path {
            ghost_active_border()
        } else {
            border()
        })
        .bg(if on_path {
            ghost_active_fill()
        } else {
            card()
        })
        .hover(move |s| {
            s.bg(move || {
                if on_path {
                    ghost_active_hover()
                } else {
                    ghost_hover()
                }
            })
        })
        .focus_visible(focus_ring)
        .transition_colors()
        .duration(motion_ms)
        .ease_bezier(0.4, 0.0, 0.2, 1.0)
        .cursor(Cursor::Pointer)
        .child(
            text(title)
                .w_full()
                .min_w(px(0.0))
                .text_size(px(font))
                .line_height(px(line_h))
                .font_weight(if current {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if current {
                    link()
                } else if on_path {
                    fg()
                } else {
                    muted_fg()
                })
                .number_of_lines(2),
        )
}

fn build_minimap(
    rows: &[TreeNavRow],
    max_lane: usize,
    active_path: &[String],
    active_turn: Option<&str>,
    bounds: MinimapBox,
) -> View {
    let geo = MinimapGeometry::new(max_lane, rows.len(), bounds);
    let width = bounds.width;
    let height = bounds.height;
    let density = dot_scale(&geo, max_lane);
    let line_w = 1.0;
    let base_dot = 2.6;
    let current_dot = 4.2;
    let side_dot = 2.0;
    let mut map = view()
        .relative()
        .w(px(width))
        .h(px(height))
        .overflow_hidden();
    for (row_index, row) in rows.iter().enumerate() {
        let row_y = geo.row_y(row_index);
        for line in &row.lines {
            let active = edge_on_path(active_path, &line.from, &line.to);
            let x = geo.lane_x(line.lane) - line_w / 2.0;
            let top = if geo.row_gap > 0.0 {
                row_y - geo.row_gap / 2.0 + line.top * geo.row_gap
            } else {
                row_y
            };
            let line_height = if geo.row_gap > 0.0 {
                ((line.bottom - line.top) * geo.row_gap).max(0.8)
            } else {
                0.0
            };
            if line_height > 0.0 {
                map = map.child(
                    view()
                        .absolute()
                        .left(px(x))
                        .top(px(top))
                        .w(px(line_w))
                        .h(px(line_height))
                        .bg(if active {
                            path_line_color()
                        } else {
                            branch_line_color()
                        }),
                );
            }
        }
        for link in &row.links {
            let active = edge_on_path(active_path, &link.from, &link.to);
            let x1 = geo.lane_x(link.from_lane);
            let x2 = geo.lane_x(link.to_lane);
            map = map.child(
                view()
                    .absolute()
                    .left(px(x1.min(x2)))
                    .top(px(row_y - line_w / 2.0))
                    .w(px((x2 - x1).abs()))
                    .h(px(line_w))
                    .bg(if active {
                        path_line_color()
                    } else {
                        branch_line_color()
                    }),
            );
        }
    }
    for (row_index, row) in rows.iter().enumerate() {
        let x = geo.lane_x(row.lane);
        let y = geo.row_y(row_index);
        let on_path = active_path.contains(&row.id);
        let is_current = active_turn == Some(row.id.as_str());
        let dot = if on_path {
            if is_current {
                (current_dot * density).max(2.6)
            } else {
                (base_dot * density).max(1.6)
            }
        } else {
            (side_dot * density).max(1.1)
        };
        if is_current {
            map = map.child(
                view()
                    .absolute()
                    .left(px(x - dot / 2.0 - 2.5))
                    .top(px(y - dot / 2.0 - 2.5))
                    .w(px(dot + 5.0))
                    .h(px(dot + 5.0))
                    .rounded_full()
                    .bg(primary().opacity(0.16)),
            );
        }
        map = map.child(
            view()
                .absolute()
                .left(px(x - dot / 2.0))
                .top(px(y - dot / 2.0))
                .w(px(dot))
                .h(px(dot))
                .rounded_full()
                .bg(if on_path { primary() } else { caption() }),
        );
    }
    map
}
