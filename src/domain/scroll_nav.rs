use std::collections::HashMap;

use super::branches::get_visible_message_ids;
use super::types::{Message, Session};

/// One user turn in the scroll navigation rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollNavItem {
    /// The user message this item jumps to.
    pub message_id: String,
    /// Index of the user message within the visible messages.
    pub message_index: usize,
    /// Single-line question text (first attachment name when there is no text).
    pub title: String,
    /// 1-based position of this version among the user message's versions.
    pub branch_at: usize,
    /// How many versions the user message has.
    pub branches: usize,
}

/// Builds the rail items for `session` from its currently selected branch.
pub fn scroll_nav_items(session: &Session) -> Vec<ScrollNavItem> {
    let visible_ids = get_visible_message_ids(session);
    let by_id: HashMap<&str, &Message> = session
        .messages
        .iter()
        .map(|message| (message.id(), message))
        .collect();
    let mut sibling_counts: HashMap<Option<&str>, usize> = HashMap::new();
    let mut sibling_index: HashMap<&str, usize> = HashMap::new();
    for message in &session.messages {
        let parent = message.parent_id();
        let count = sibling_counts.entry(parent).or_insert(0);
        sibling_index.insert(message.id(), *count);
        *count += 1;
    }
    let mut items = Vec::new();
    for (index, id) in visible_ids.iter().enumerate() {
        let Some(message) = by_id.get(id.as_str()) else {
            continue;
        };
        let Message::User(user) = *message else {
            continue;
        };
        let title = nav_title(user);
        let parent = user.parent_id.as_deref();
        let branches = sibling_counts.get(&parent).copied().unwrap_or(1).max(1);
        let branch_at = sibling_index.get(id.as_str()).copied().unwrap_or(0) + 1;
        items.push(ScrollNavItem {
            message_id: user.id.clone(),
            message_index: index,
            title,
            branch_at,
            branches,
        });
    }
    items
}

pub(crate) fn nav_title(user: &super::types::UserMessage) -> String {
    let collapsed = user
        .content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if !collapsed.is_empty() {
        return collapsed;
    }
    user.files
        .first()
        .map(|file| file.name.trim().to_owned())
        .unwrap_or_default()
}

/// Maps the main list's visible range and scroll progress to a rail item.
///
/// Eligible progress is 0..=1 (1 when the content does not scroll); outside
/// the middle range the first/last item wins. In between, the active item is
/// the last user turn at or above the first visible message, so reading a
/// reply keeps its question highlighted.
pub fn active_nav_index(
    items: &[ScrollNavItem],
    viewable: Option<(usize, usize)>,
    progress: f32,
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    if items.len() == 1 {
        return Some(0);
    }
    let progress = if progress.is_nan() {
        1.0
    } else {
        progress.clamp(0.0, 1.0)
    };
    if progress >= 0.85 {
        return Some(items.len() - 1);
    }
    if progress <= 0.15 {
        return Some(0);
    }
    if let Some((first, _)) = viewable {
        if let Some(index) = items
            .iter()
            .rposition(|item| item.message_index <= first)
        {
            return Some(index);
        }
        return Some(0);
    }
    let index = (progress * (items.len() - 1) as f32).round() as usize;
    Some(index.min(items.len() - 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::branches::{append_branch, normalize_session};
    use crate::domain::types::{AssistantMessage, FileAttachment, UserMessage};

    fn user(id: &str, content: impl Into<String>) -> Message {
        Message::User(UserMessage {
            id: id.into(),
            created_at: 0,
            content: content.into(),
            files: Vec::new(),
            parent_id: None,
            selected_child_id: None,
        })
    }

    fn assistant(id: &str) -> Message {
        Message::Assistant(AssistantMessage {
            id: id.into(),
            ..AssistantMessage::default()
        })
    }

    fn session(messages: Vec<Message>) -> Session {
        let mut session = Session::new("s", 0);
        session.messages = messages;
        normalize_session(session)
    }

    #[test]
    fn items_follow_visible_user_messages_with_indices() {
        let session = session(vec![
            user("u1", "  First\n question  "),
            assistant("a1"),
            user("u2", "Second"),
            assistant("a2"),
        ]);

        let items = scroll_nav_items(&session);

        assert_eq!(items.len(), 2);
        assert_eq!(items[0].message_id, "u1");
        assert_eq!(items[0].message_index, 0);
        assert_eq!(items[0].title, "First question");
        assert_eq!(items[0].branch_at, 1);
        assert_eq!(items[0].branches, 1);
        assert_eq!(items[1].message_id, "u2");
        assert_eq!(items[1].message_index, 2);
    }

    #[test]
    fn title_falls_back_to_the_first_attachment_name() {
        let mut session = session(vec![user("u1", "   "), assistant("a1")]);
        if let Message::User(user) = &mut session.messages[0] {
            user.files.push(FileAttachment {
                id: "f1".into(),
                server_id: None,
                image_size_checked: false,
                name: "notes.pdf".into(),
                size: 12,
                is_image: false,
                mime_type: "application/pdf".into(),
            });
        }

        let items = scroll_nav_items(&session);

        assert_eq!(items[0].title, "notes.pdf");
    }

    #[test]
    fn branch_counts_are_keyed_by_the_user_message() {
        let mut session = session(vec![
            user("u1", "One"),
            assistant("a1"),
            user("u2", "Two"),
            assistant("a2"),
        ]);
        // Editing the second question appends its sibling version (and the
        // fresh answer below it) on the same branch path.
        session = append_branch(
            session,
            Some("a1"),
            vec![user("u3", "Two edited"), assistant("a3")],
        );

        let items = scroll_nav_items(&session);

        assert_eq!(items.len(), 2);
        assert_eq!(items[1].message_id, "u3");
        assert_eq!(items[1].title, "Two edited");
        assert_eq!(items[1].branch_at, 2);
        assert_eq!(items[1].branches, 2);
        assert_eq!(items[0].branches, 1);
    }

    fn nav_items() -> Vec<ScrollNavItem> {
        (0..3)
            .map(|turn| {
                let message_index = turn * 2;
                ScrollNavItem {
                    message_id: format!("u{turn}"),
                    message_index,
                    title: format!("Question {turn}"),
                    branch_at: 1,
                    branches: 1,
                }
            })
            .collect()
    }

    #[test]
    fn active_index_uses_progress_at_the_edges() {
        let items = nav_items();

        assert_eq!(active_nav_index(&[], None, 0.5), None);
        assert_eq!(active_nav_index(&items, Some((4, 5)), 0.1), Some(0));
        assert_eq!(active_nav_index(&items, Some((0, 1)), 0.9), Some(2));
        assert_eq!(active_nav_index(&items, None, 1.0), Some(2));
    }

    #[test]
    fn active_index_maps_visible_rows_to_their_user_turn() {
        let items = nav_items();

        // First visible row is the answer to the first question.
        assert_eq!(active_nav_index(&items, Some((1, 3)), 0.4), Some(0));
        // First visible row is the answer to the second question.
        assert_eq!(active_nav_index(&items, Some((3, 5)), 0.5), Some(1));
        // First visible row is the third question itself.
        assert_eq!(active_nav_index(&items, Some((4, 5)), 0.6), Some(2));
    }
}
