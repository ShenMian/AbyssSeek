use std::collections::{HashMap, HashSet};

use super::branches::{get_visible_message_ids, normalize_session};
use super::scroll_nav::nav_title;
use super::types::{Message, Session};

/// A node of the conversation tree shown by the tree navigator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeNavNode {
    pub id: String,
    pub title: String,
    pub children: Vec<TreeNavNode>,
}

/// A vertical connector segment passing through a row, in row-height fractions.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNavLine {
    pub lane: usize,
    pub top: f32,
    pub bottom: f32,
    pub from: String,
    pub to: String,
}

/// A horizontal fork leaving a parent row toward a branch lane.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNavLink {
    pub from_lane: usize,
    pub to_lane: usize,
    pub from: String,
    pub to: String,
}

/// One laid-out row of the tree, including its branch lane and connectors.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNavRow {
    pub id: String,
    pub title: String,
    pub lane: usize,
    pub depth: usize,
    pub lines: Vec<TreeNavLine>,
    pub links: Vec<TreeNavLink>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeNavModel {
    pub roots: Vec<TreeNavNode>,
    pub rows: Vec<TreeNavRow>,
    pub max_lane: usize,
}

/// Lays out a tree top to bottom: side branches split into lanes to the right
/// and appear before the first child's continuation, so forks stay near their
/// parent.
pub fn layout_tree_nav(roots: Vec<TreeNavNode>) -> TreeNavModel {
    let mut rows = Vec::new();
    let mut edges = Vec::new();
    let mut next_lane = 1usize;
    let mut free_lanes = Vec::new();
    for (index, root) in roots.iter().enumerate() {
        let lane = if index == 0 { 0 } else { alloc_lane(&mut next_lane, &mut free_lanes) };
        layout_subtree(
            root,
            lane,
            0,
            &mut next_lane,
            &mut free_lanes,
            &mut rows,
            &mut edges,
        );
    }

    let mut lines_per_row: Vec<Vec<TreeNavLine>> = vec![Vec::new(); rows.len()];
    for (parent, child) in edges {
        let parent_lane = rows[parent].lane;
        let child_lane = rows[child].lane;
        let from = rows[parent].id.clone();
        let to = rows[child].id.clone();
        if parent_lane != child_lane {
            rows[parent].links.push(TreeNavLink {
                from_lane: parent_lane,
                to_lane: child_lane,
                from: from.clone(),
                to: to.clone(),
            });
        }
        let lane = child_lane;
        lines_per_row[parent].push(TreeNavLine {
            lane,
            top: 0.5,
            bottom: 1.0,
            from: from.clone(),
            to: to.clone(),
        });
        for lines in lines_per_row.iter_mut().take(child).skip(parent + 1) {
            lines.push(TreeNavLine {
                lane,
                top: 0.0,
                bottom: 1.0,
                from: from.clone(),
                to: to.clone(),
            });
        }
        lines_per_row[child].push(TreeNavLine {
            lane,
            top: 0.0,
            bottom: 0.5,
            from,
            to,
        });
    }
    for (row, mut lines) in rows.iter_mut().zip(lines_per_row) {
        lines.sort_by(|a, b| a.lane.cmp(&b.lane).then_with(|| a.top.total_cmp(&b.top)));
        row.links
            .sort_by(|a, b| a.to_lane.cmp(&b.to_lane).then_with(|| a.to.cmp(&b.to)));
        row.lines = lines;
    }
    let max_lane = rows.iter().map(|row| row.lane).max().unwrap_or(0);
    TreeNavModel {
        roots,
        rows,
        max_lane,
    }
}

/// Fixed box size and gaps of a user-turn node in the tree graph.
pub const GRAPH_NODE_W: f32 = 120.0;
pub const GRAPH_NODE_H: f32 = 44.0;
pub const GRAPH_GAP_X: f32 = 12.0;
pub const GRAPH_GAP_Y: f32 = 22.0;

/// A user-turn node placed in the graph canvas (box top-left in graph space).
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNavGraphNode {
    pub id: String,
    pub title: String,
    pub depth: usize,
    pub x: f32,
    pub y: f32,
}

/// A parent-to-child connector between graph node boxes.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNavGraphEdge {
    pub from: String,
    pub to: String,
    pub from_x: f32,
    pub from_y: f32,
    pub to_x: f32,
    pub to_y: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeNavGraph {
    pub nodes: Vec<TreeNavGraphNode>,
    pub edges: Vec<TreeNavGraphEdge>,
    pub width: f32,
    pub height: f32,
}

/// Tidy top-to-bottom graph layout for the hover canvas: depth picks the row,
/// leaves take consecutive columns, and every parent centers over its children.
pub fn graph_tree_layout(roots: &[TreeNavNode]) -> TreeNavGraph {
    fn place(
        node: &TreeNavNode,
        depth: usize,
        cursor: &mut f32,
        nodes: &mut Vec<TreeNavGraphNode>,
        pending: &mut Vec<(String, String)>,
    ) -> f32 {
        let index = nodes.len();
        let y = depth as f32 * (GRAPH_NODE_H + GRAPH_GAP_Y);
        nodes.push(TreeNavGraphNode {
            id: node.id.clone(),
            title: node.title.clone(),
            depth,
            x: 0.0,
            y,
        });
        let center = if node.children.is_empty() {
            let center = *cursor + GRAPH_NODE_W / 2.0;
            *cursor += GRAPH_NODE_W + GRAPH_GAP_X;
            center
        } else {
            let mut first = 0.0;
            let mut last = 0.0;
            for (child_index, child) in node.children.iter().enumerate() {
                let child_center = place(child, depth + 1, cursor, nodes, pending);
                if child_index == 0 {
                    first = child_center;
                }
                last = child_center;
                pending.push((node.id.clone(), child.id.clone()));
            }
            (first + last) / 2.0
        };
        nodes[index].x = center - GRAPH_NODE_W / 2.0;
        center
    }

    let mut nodes = Vec::new();
    let mut pending = Vec::new();
    let mut cursor = 0.0;
    for root in roots {
        place(root, 0, &mut cursor, &mut nodes, &mut pending);
    }
    if nodes.is_empty() {
        return TreeNavGraph::default();
    }
    let by_id: HashMap<&str, &TreeNavGraphNode> = nodes
        .iter()
        .map(|node| (node.id.as_str(), node))
        .collect();
    let edges = pending
        .into_iter()
        .filter_map(|(from, to)| {
            let parent = by_id.get(from.as_str())?;
            let child = by_id.get(to.as_str())?;
            Some(TreeNavGraphEdge {
                from,
                to,
                from_x: parent.x + GRAPH_NODE_W / 2.0,
                from_y: parent.y + GRAPH_NODE_H,
                to_x: child.x + GRAPH_NODE_W / 2.0,
                to_y: child.y,
            })
        })
        .collect();
    let depth = nodes.iter().map(|node| node.depth).max().unwrap_or(0);
    TreeNavGraph {
        nodes,
        edges,
        width: (cursor - GRAPH_GAP_X).max(0.0),
        height: depth as f32 * (GRAPH_NODE_H + GRAPH_GAP_Y) + GRAPH_NODE_H,
    }
}

/// Bounds and spacing limits for fitting the tree minimap into a rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapBox {
    pub width: f32,
    pub height: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub max_lane_gap: f32,
    pub max_row_gap: f32,
}

/// Scale and centering for fitting the whole tree into a minimap rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapGeometry {
    pub lane_x0: f32,
    pub lane_gap: f32,
    pub row_y0: f32,
    pub row_gap: f32,
}

impl MinimapGeometry {
    pub fn new(max_lane: usize, row_count: usize, bounds: MinimapBox) -> Self {
        let MinimapBox {
            width,
            height,
            pad_x,
            pad_y,
            max_lane_gap,
            max_row_gap,
        } = bounds;
        let avail_w = (width - pad_x * 2.0).max(0.0);
        let avail_h = (height - pad_y * 2.0).max(0.0);
        let lane_gap = if max_lane > 0 {
            (avail_w / max_lane as f32).min(max_lane_gap)
        } else {
            0.0
        };
        let lane_x0 = pad_x + (avail_w - lane_gap * max_lane as f32) / 2.0;
        let row_gap = if row_count > 1 {
            (avail_h / (row_count - 1) as f32).min(max_row_gap)
        } else {
            0.0
        };
        let row_y0 = pad_y + (avail_h - row_gap * (row_count.saturating_sub(1)) as f32) / 2.0;
        Self {
            lane_x0,
            lane_gap,
            row_y0,
            row_gap,
        }
    }

    pub fn lane_x(&self, lane: usize) -> f32 {
        self.lane_x0 + lane as f32 * self.lane_gap
    }

    pub fn row_y(&self, row: usize) -> f32 {
        self.row_y0 + row as f32 * self.row_gap
    }
}

fn alloc_lane(next_lane: &mut usize, free_lanes: &mut Vec<usize>) -> usize {
    free_lanes.pop().unwrap_or_else(|| {
        let lane = *next_lane;
        *next_lane += 1;
        lane
    })
}

#[allow(clippy::too_many_arguments)]
fn layout_subtree(
    node: &TreeNavNode,
    lane: usize,
    depth: usize,
    next_lane: &mut usize,
    free_lanes: &mut Vec<usize>,
    rows: &mut Vec<TreeNavRow>,
    edges: &mut Vec<(usize, usize)>,
) {
    let row_index = rows.len();
    rows.push(TreeNavRow {
        id: node.id.clone(),
        title: node.title.clone(),
        lane,
        depth,
        lines: Vec::new(),
        links: Vec::new(),
    });
    let branch_lanes: Vec<usize> = node
        .children
        .iter()
        .skip(1)
        .map(|_| alloc_lane(next_lane, free_lanes))
        .collect();
    for (child, child_lane) in node.children.iter().skip(1).zip(branch_lanes.iter().copied()) {
        let child_index = rows.len();
        edges.push((row_index, child_index));
        layout_subtree(
            child,
            child_lane,
            depth + 1,
            next_lane,
            free_lanes,
            rows,
            edges,
        );
    }
    free_lanes.extend(branch_lanes);
    if let Some(first) = node.children.first() {
        let child_index = rows.len();
        edges.push((row_index, child_index));
        layout_subtree(
            first,
            lane,
            depth + 1,
            next_lane,
            free_lanes,
            rows,
            edges,
        );
    }
}

/// Whether the selected path traverses the parent-to-child edge.
pub fn edge_on_path(path: &[String], from: &str, to: &str) -> bool {
    path.windows(2)
        .any(|pair| pair[0] == from && pair[1] == to)
}

/// The ids on the selected path, following `selected` at each fork and the
/// first child otherwise.
pub fn selected_path(
    roots: &[TreeNavNode],
    selected: &HashMap<String, String>,
) -> Vec<String> {
    let mut path = Vec::new();
    let root = selected
        .get("")
        .and_then(|id| roots.iter().find(|root| &root.id == id))
        .or_else(|| roots.first());
    let Some(mut node) = root else {
        return path;
    };
    loop {
        path.push(node.id.clone());
        let next = selected
            .get(&node.id)
            .and_then(|id| node.children.iter().find(|child| &child.id == id))
            .or_else(|| node.children.first());
        match next {
            Some(child) => node = child,
            None => break,
        }
    }
    path
}

/// Builds a turn tree from a session's message tree: each node is a user
/// message under its nearest user ancestor, and the selected branch is
/// ordered first so the default path follows the visible conversation.
pub fn tree_nav_from_session(session: &Session) -> TreeNavModel {
    let session = normalize_session(session.clone());
    let by_id: HashMap<&str, &Message> = session
        .messages
        .iter()
        .map(|message| (message.id(), message))
        .collect();
    let visible_users: Vec<String> = get_visible_message_ids(&session)
        .into_iter()
        .filter(|id| {
            by_id
                .get(id.as_str())
                .is_some_and(|message| message.as_user().is_some())
        })
        .collect();
    let selected_next: HashMap<String, String> = visible_users
        .windows(2)
        .map(|pair| (pair[0].clone(), pair[1].clone()))
        .collect();
    let selected_root = visible_users.first().cloned();

    let mut roots = Vec::new();
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    for message in &session.messages {
        if message.as_user().is_none() {
            continue;
        }
        match nearest_user_ancestor(message.id(), &by_id) {
            Some(parent) => children
                .entry(parent)
                .or_default()
                .push(message.id().to_owned()),
            None => roots.push(message.id().to_owned()),
        }
    }
    if let Some(root) = selected_root.as_ref()
        && let Some(index) = roots.iter().position(|id| id == root)
    {
        let root = roots.remove(index);
        roots.insert(0, root);
    }

    fn nearest_user_ancestor(id: &str, by_id: &HashMap<&str, &Message>) -> Option<String> {
        let mut seen = HashSet::new();
        seen.insert(id);
        let mut current = by_id.get(id).and_then(|message| message.parent_id());
        while let Some(parent_id) = current {
            if !seen.insert(parent_id) {
                return None;
            }
            let parent = by_id.get(parent_id)?;
            if parent.as_user().is_some() {
                return Some(parent_id.to_owned());
            }
            current = parent.parent_id();
        }
        None
    }

    fn build_node(
        id: &str,
        by_id: &HashMap<&str, &Message>,
        children: &HashMap<String, Vec<String>>,
        selected_next: &HashMap<String, String>,
    ) -> TreeNavNode {
        let title = by_id
            .get(id)
            .and_then(|message| message.as_user())
            .map(nav_title)
            .unwrap_or_default();
        let mut kids = children.get(id).cloned().unwrap_or_default();
        if let Some(selected) = selected_next.get(id)
            && let Some(index) = kids.iter().position(|child| child == selected)
        {
            let child = kids.remove(index);
            kids.insert(0, child);
        }
        let children = kids
            .iter()
            .map(|child| build_node(child, by_id, children, selected_next))
            .collect();
        TreeNavNode {
            id: id.to_owned(),
            title,
            children,
        }
    }

    let nodes = roots
        .iter()
        .map(|root| build_node(root, &by_id, &children, &selected_next))
        .collect();
    layout_tree_nav(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch_tree() -> Vec<TreeNavNode> {
        let node = |id: &str, children: Vec<TreeNavNode>| TreeNavNode {
            id: id.into(),
            title: id.into(),
            children,
        };
        vec![node(
            "t1",
            vec![node(
                "t2",
                vec![
                    node("t3a", vec![node("t4a", vec![node("t5", vec![])])]),
                    node("t3b", vec![node("t4b", vec![node("t5b", vec![])])]),
                ],
            )],
        )]
    }

    #[test]
    fn layout_places_side_branches_before_the_continuation() {
        let model = layout_tree_nav(branch_tree());
        let ids: Vec<&str> = model.rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["t1", "t2", "t3b", "t4b", "t5b", "t3a", "t4a", "t5"]);
        assert_eq!(model.max_lane, 1);

        let lanes: Vec<usize> = model.rows.iter().map(|row| row.lane).collect();
        assert_eq!(lanes, [0, 0, 1, 1, 1, 0, 0, 0]);
        let branch = model.rows.iter().find(|row| row.id == "t3b").unwrap();
        assert_eq!(branch.depth, 2);
        let main = model.rows.iter().find(|row| row.id == "t3a").unwrap();
        assert!(main.links.is_empty());
        let root = &model.rows[0];
        assert_eq!(root.lines.len(), 1);
        assert_eq!(root.lines[0].lane, 0);
        assert_eq!((root.lines[0].top, root.lines[0].bottom), (0.5, 1.0));
        assert_eq!(root.lines[0].from, "t1");
        assert_eq!(root.lines[0].to, "t2");
        let second = &model.rows[1];
        let incoming = second
            .lines
            .iter()
            .find(|line| line.lane == 0 && line.top == 0.0)
            .unwrap();
        assert_eq!((incoming.top, incoming.bottom), (0.0, 0.5));
        assert_eq!(incoming.from, "t1");
        assert_eq!(incoming.to, "t2");
        let outgoing = second
            .lines
            .iter()
            .find(|line| line.lane == 0 && line.top == 0.5)
            .unwrap();
        assert_eq!((outgoing.top, outgoing.bottom), (0.5, 1.0));
        assert_eq!(outgoing.from, "t2");
        assert_eq!(outgoing.to, "t3a");
        assert_eq!(second.links.len(), 1);
        let fork = &second.links[0];
        assert_eq!((fork.from_lane, fork.to_lane), (0, 1));
        assert_eq!((fork.from.as_str(), fork.to.as_str()), ("t2", "t3b"));
        // The fork drops down its own lane from the parent row to the child row.
        let fork_drop = second
            .lines
            .iter()
            .find(|line| line.lane == 1)
            .unwrap();
        assert_eq!((fork_drop.top, fork_drop.bottom), (0.5, 1.0));
        assert_eq!((fork_drop.from.as_str(), fork_drop.to.as_str()), ("t2", "t3b"));
        // Side-branch rows carry both the selected trunk edge and the branch lane.
        let side = &model.rows[2];
        let trunk = side
            .lines
            .iter()
            .find(|line| line.lane == 0)
            .unwrap();
        assert_eq!((trunk.top, trunk.bottom), (0.0, 1.0));
        assert_eq!((trunk.from.as_str(), trunk.to.as_str()), ("t2", "t3a"));
        let branch_in = side
            .lines
            .iter()
            .find(|line| line.lane == 1 && line.top == 0.0)
            .unwrap();
        assert_eq!((branch_in.top, branch_in.bottom), (0.0, 0.5));
        assert_eq!((branch_in.from.as_str(), branch_in.to.as_str()), ("t2", "t3b"));
        let branch_out = side
            .lines
            .iter()
            .find(|line| line.lane == 1 && line.top == 0.5)
            .unwrap();
        assert_eq!((branch_out.top, branch_out.bottom), (0.5, 1.0));
        assert_eq!(
            (branch_out.from.as_str(), branch_out.to.as_str()),
            ("t3b", "t4b")
        );
    }

    #[test]
    fn graph_layout_centers_parents_over_children_without_overlap() {
        let graph = graph_tree_layout(&branch_tree());
        assert_eq!(graph.nodes.len(), 8);
        assert_eq!(graph.edges.len(), 7);
        assert_eq!(graph.width, 2.0 * GRAPH_NODE_W + GRAPH_GAP_X);
        assert_eq!(graph.height, 5.0 * GRAPH_NODE_H + 4.0 * GRAPH_GAP_Y);
        let node = |id: &str| graph.nodes.iter().find(|node| node.id == id).unwrap();
        assert_eq!(node("t1").x, node("t2").x);
        let t3a = node("t3a").x;
        let t3b = node("t3b").x;
        assert!(t3a < t3b);
        assert!((node("t2").x - (t3a + t3b) / 2.0).abs() < 1e-3);
        assert_eq!(node("t4a").x, t3a);
        assert_eq!(node("t5").x, t3a);
        assert_eq!(node("t4b").x, t3b);
        assert_eq!(node("t5b").x, t3b);
        assert_eq!(node("t1").depth, 0);
        assert_eq!(node("t5b").depth, 4);
        for edge in &graph.edges {
            let from = node(&edge.from);
            let to = node(&edge.to);
            assert_eq!(edge.from_x, from.x + GRAPH_NODE_W / 2.0);
            assert_eq!(edge.from_y, from.y + GRAPH_NODE_H);
            assert_eq!(edge.to_x, to.x + GRAPH_NODE_W / 2.0);
            assert_eq!(edge.to_y, to.y);
        }
        for left in &graph.nodes {
            for right in &graph.nodes {
                if left.depth == right.depth && left.id < right.id {
                    assert!(
                        left.x + GRAPH_NODE_W <= right.x || right.x + GRAPH_NODE_W <= left.x,
                        "{} overlaps {}",
                        left.id,
                        right.id
                    );
                }
            }
        }
    }

    #[test]
    fn minimap_geometry_keeps_even_large_trees_inside_its_box() {
        let bounds = MinimapBox {
            width: 304.0,
            height: 256.0,
            pad_x: 16.0,
            pad_y: 14.0,
            max_lane_gap: 26.0,
            max_row_gap: 24.0,
        };
        let geo = MinimapGeometry::new(40, 300, bounds);
        assert!(geo.lane_x(0) >= 16.0);
        assert!(geo.lane_x(40) <= 304.0 - 16.0 + 1e-3);
        assert!(geo.row_y(0) >= 14.0);
        assert!(geo.row_y(299) <= 256.0 - 14.0 + 1e-3);
        let single = MinimapGeometry::new(0, 1, bounds);
        assert_eq!(single.lane_gap, 0.0);
        assert_eq!(single.row_gap, 0.0);
        assert_eq!(single.lane_x(0), 152.0);
        assert_eq!(single.row_y(0), 128.0);
        let small = MinimapGeometry::new(1, 8, bounds);
        assert_eq!(small.lane_gap, 26.0);
        assert_eq!(small.row_gap, 24.0);
    }

    fn user(id: &str, content: &str) -> Message {
        Message::User(super::super::types::UserMessage {
            id: id.into(),
            created_at: 0,
            content: content.into(),
            files: Vec::new(),
            parent_id: None,
            selected_child_id: None,
        })
    }

    fn assistant(id: &str) -> Message {
        Message::Assistant(super::super::types::AssistantMessage {
            id: id.into(),
            ..Default::default()
        })
    }

    fn branched_session() -> Session {
        let mut session = Session::new("branched", 0);
        session = super::super::branches::append_branch(
            session,
            None,
            vec![user("u1", "First"), assistant("a1")],
        );
        session = super::super::branches::append_branch(
            session,
            Some("a1"),
            vec![user("u2", "Second"), assistant("a2")],
        );
        super::super::branches::append_branch(
            session,
            Some("a1"),
            vec![user("u3", "Second edited"), assistant("a3")],
        )
    }

    #[test]
    fn builds_the_visible_turn_branch_from_session_data() {
        let session = branched_session();
        let model = tree_nav_from_session(&session);
        let ids: Vec<&str> = model.rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["u1", "u2", "u3"]);
        let lanes: Vec<usize> = model.rows.iter().map(|row| row.lane).collect();
        assert_eq!(lanes, [0, 1, 0]);
        assert_eq!(model.rows[0].title, "First");
        assert_eq!(model.rows[1].title, "Second");
        assert_eq!(model.rows[2].title, "Second edited");
        assert_eq!(
            selected_path(&model.roots, &HashMap::new()),
            ["u1", "u3"]
        );
        assert!(edge_on_path(&["u1".into(), "u3".into()], "u1", "u3"));
    }

    #[test]
    fn session_tree_follows_a_branch_switch() {
        let session = branched_session();
        let selected = super::super::branches::show_message_path(session, "u2");
        let model = tree_nav_from_session(&selected);
        assert_eq!(
            model.rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["u1", "u3", "u2"]
        );
        assert_eq!(
            selected_path(&model.roots, &HashMap::new()),
            ["u1", "u2"]
        );
    }

    #[test]
    fn cyclic_parent_links_do_not_hang_tree_nav() {
        let mut a = user("u1", "A");
        let mut b = user("u2", "B");
        a.set_parent_id(Some("u2".into()));
        b.set_parent_id(Some("u1".into()));
        let session = Session {
            id: "s".into(),
            title: String::new(),
            created_at: 0,
            updated_at: 0,
            messages: vec![a, b],
            root_message_id: Some("u1".into()),
            pinned: false,
        };
        let model = tree_nav_from_session(&session);
        assert!(model.rows.len() <= 2);
    }
}
