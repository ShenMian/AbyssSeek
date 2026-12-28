use std::collections::{HashMap, HashSet};

use super::reply::settle_reply;
use super::types::{AssistantMessage, Message, ReplyStatus, Session, create_id};

/// Gives a linear message list explicit parent and selected-child links in place.
pub fn normalize_session_in_place(session: &mut Session) {
    if session.root_message_id.is_some() || session.messages.is_empty() {
        return;
    }
    session.root_message_id = Some(session.messages[0].id().to_owned());
    for index in 0..session.messages.len() {
        let parent = index
            .checked_sub(1)
            .map(|i| session.messages[i].id().to_owned());
        let child = session.messages.get(index + 1).map(|m| m.id().to_owned());
        session.messages[index].set_parent_id(parent);
        session.messages[index].set_selected_child_id(child);
    }
}

/// Gives a linear message list explicit parent and selected-child links.
pub fn normalize_session(mut session: Session) -> Session {
    normalize_session_in_place(&mut session);
    session
}

/// Creates an independent copy of `source` with fresh message IDs.
pub fn clone_session(source: &Session, id: String, now: i64) -> Session {
    let mut cloned = normalize_session(source.clone());
    let ids: HashMap<String, String> = cloned
        .messages
        .iter()
        .map(|message| (message.id().to_owned(), create_id()))
        .collect();
    cloned.id = id;
    cloned.created_at = now;
    cloned.updated_at = now;
    cloned.pinned = false;
    cloned.root_message_id = cloned
        .root_message_id
        .as_ref()
        .and_then(|root| ids.get(root).cloned());
    for message in &mut cloned.messages {
        let new_id = ids
            .get(message.id())
            .cloned()
            .unwrap_or_else(|| message.id().to_owned());
        let parent_id = message
            .parent_id()
            .and_then(|parent| ids.get(parent).cloned());
        let selected_child_id = message
            .selected_child_id()
            .and_then(|child| ids.get(child).cloned());
        match message {
            Message::User(user) => {
                user.id = new_id;
                user.parent_id = parent_id;
                user.selected_child_id = selected_child_id;
            }
            Message::Assistant(assistant) => {
                if matches!(
                    assistant.status,
                    ReplyStatus::Pending | ReplyStatus::Streaming
                ) {
                    *assistant = settle_reply(assistant, ReplyStatus::Stopped, now, None);
                }
                assistant.id = new_id;
                assistant.parent_id = parent_id;
                assistant.selected_child_id = selected_child_id;
            }
        }
    }
    cloned
}

/// Borrowed references to the messages on the currently selected branch, root to leaf.
pub fn visible_message_refs(session: &Session) -> Vec<&Message> {
    let Some(root) = session.root_message_id.as_deref() else {
        return session.messages.iter().collect();
    };
    let by_id: HashMap<&str, &Message> = session
        .messages
        .iter()
        .map(|message| (message.id(), message))
        .collect();
    let mut path = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut current = Some(root);
    while let Some(id) = current {
        if !seen.insert(id) {
            break;
        }
        let Some(&message) = by_id.get(id) else {
            break;
        };
        path.push(message);
        current = message.selected_child_id();
    }
    path
}

/// The IDs of the messages on the currently selected branch, root to leaf.
pub fn get_visible_message_ids(session: &Session) -> Vec<String> {
    visible_message_refs(session)
        .into_iter()
        .map(|message| message.id().to_owned())
        .collect()
}

/// The messages on the currently selected branch, root to leaf.
pub fn get_visible_messages(session: &Session) -> Vec<Message> {
    visible_message_refs(session)
        .into_iter()
        .cloned()
        .collect()
}

/// The sibling message IDs for `message_id` and this message's index among them.
pub fn message_versions(session: &Session, message_id: &str) -> (Vec<String>, usize) {
    let Some(message) = session.messages.iter().find(|m| m.id() == message_id) else {
        return (Vec::new(), 0);
    };
    let parent = message.parent_id();
    let ids: Vec<String> = session
        .messages
        .iter()
        .filter(|m| m.parent_id() == parent)
        .map(|m| m.id().to_owned())
        .collect();
    let index = ids.iter().position(|id| id == message_id).unwrap_or(0);
    (ids, index)
}

/// Appends `messages` under `parent_id` and selects the new branch.
#[cfg(test)]
pub fn append_branch(mut session: Session, parent_id: Option<&str>, messages: Vec<Message>) -> Session {
    append_branch_in_place(&mut session, parent_id, messages);
    session
}

/// Appends `messages` under `parent_id` in place, selecting the new branch.
pub fn append_branch_in_place(
    session: &mut Session,
    parent_id: Option<&str>,
    messages: Vec<Message>,
) {
    normalize_session_in_place(session);
    let Some(first) = messages.first().map(|message| message.id().to_owned()) else {
        return;
    };
    if parent_id.is_none() {
        session.root_message_id = Some(first);
    } else if let Some(parent) = session
        .messages
        .iter_mut()
        .find(|message| Some(message.id()) == parent_id)
    {
        parent.set_selected_child_id(Some(first));
    }
    let mut new_messages: Vec<Message> = Vec::with_capacity(messages.len());
    for (index, mut message) in messages.into_iter().enumerate() {
        let parent = if index == 0 {
            parent_id.map(str::to_owned)
        } else {
            Some(new_messages[index - 1].id().to_owned())
        };
        message.set_parent_id(parent);
        message.set_selected_child_id(None);
        new_messages.push(message);
    }
    for index in 0..new_messages.len() {
        let child = new_messages.get(index + 1).map(|m: &Message| m.id().to_owned());
        new_messages[index].set_selected_child_id(child);
    }
    if session.root_message_id.is_none() {
        session.root_message_id = Some(new_messages[0].id().to_owned());
    }
    session.messages.extend(new_messages);
}

/// Selects the branch path that contains `message_id` in place.
/// Returns `true` if the session's active branch links changed.
pub fn show_message_path_in_place(session: &mut Session, message_id: &str) -> bool {
    if !session.messages.iter().any(|message| message.id() == message_id) {
        return false;
    }
    let was_unnormalized = session.root_message_id.is_none() && !session.messages.is_empty();
    normalize_session_in_place(session);
    let index_by_id: HashMap<&str, usize> = session
        .messages
        .iter()
        .enumerate()
        .map(|(idx, message)| (message.id(), idx))
        .collect();
    let mut path_indices = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut current = Some(message_id);
    while let Some(id) = current {
        if !seen.insert(id) {
            break;
        }
        let Some(&idx) = index_by_id.get(id) else {
            break;
        };
        path_indices.push(idx);
        current = session.messages[idx].parent_id();
    }
    if path_indices.is_empty() {
        return was_unnormalized;
    }
    path_indices.reverse();
    let mut changed = was_unnormalized;
    let root_id = session.messages[path_indices[0]].id().to_owned();
    if session.root_message_id.as_deref() != Some(root_id.as_str()) {
        session.root_message_id = Some(root_id);
        changed = true;
    }
    for pair in path_indices.windows(2) {
        let child_id = session.messages[pair[1]].id().to_owned();
        let parent = &mut session.messages[pair[0]];
        if parent.selected_child_id() != Some(child_id.as_str()) {
            parent.set_selected_child_id(Some(child_id));
            changed = true;
        }
    }
    changed
}

/// Selects the branch path that contains `message_id`, keeping `session`
/// unchanged when the message is not part of the session.
#[cfg(test)]
pub fn show_message_path(mut session: Session, message_id: &str) -> Session {
    show_message_path_in_place(&mut session, message_id);
    session
}

/// Switches to a sibling version of a message on the current branch in place.
/// Returns `true` if the active branch changed.
pub fn select_version_in_place(session: &mut Session, message_id: &str) -> bool {
    normalize_session_in_place(session);
    let Some(target_idx) = session.messages.iter().position(|m| m.id() == message_id) else {
        return false;
    };
    let target_parent = session.messages[target_idx].parent_id().map(str::to_owned);
    let sibling_on_path = visible_message_refs(session)
        .into_iter()
        .any(|m| m.parent_id() == target_parent.as_deref() && m.id() != message_id);
    if !sibling_on_path {
        return false;
    }
    if target_parent.is_none() {
        session.root_message_id = Some(message_id.to_owned());
    } else if let Some(parent) = session
        .messages
        .iter_mut()
        .find(|m| Some(m.id()) == target_parent.as_deref())
    {
        parent.set_selected_child_id(Some(message_id.to_owned()));
    }
    true
}

/// Switches to a sibling version of a message on the current branch.
#[cfg(test)]
pub fn select_version(mut session: Session, message_id: &str) -> Session {
    select_version_in_place(&mut session, message_id);
    session
}

/// Replaces the assistant message with `reply`'s id, preserving its tree links.
pub fn replace_assistant_reply(session: &mut Session, reply: AssistantMessage) -> bool {
    let Some(message) = session
        .messages
        .iter_mut()
        .find(|message| message.id() == reply.id)
    else {
        return false;
    };
    let Message::Assistant(target) = message else {
        return false;
    };
    let parent_id = std::mem::take(&mut target.parent_id);
    let selected_child_id = std::mem::take(&mut target.selected_child_id);
    *target = reply;
    target.parent_id = parent_id;
    target.selected_child_id = selected_child_id;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{ReplyStatus, UserMessage};

    fn msg(id: &str, role: &str) -> Message {
        if role == "user" {
            Message::User(UserMessage {
                id: id.into(),
                created_at: 0,
                content: id.into(),
                files: Vec::new(),
                parent_id: None,
                selected_child_id: None,
            })
        } else {
            Message::Assistant(crate::domain::types::AssistantMessage {
                id: id.into(),
                status: ReplyStatus::Done,
                ..Default::default()
            })
        }
    }

    #[test]
    fn linear_session_is_normalized() {
        let mut session = Session::new("s", 0);
        session.messages = vec![msg("u1", "user"), msg("a1", "assistant")];
        let session = normalize_session(session);
        assert_eq!(session.root_message_id.as_deref(), Some("u1"));
        assert_eq!(get_visible_messages(&session).len(), 2);
    }

    #[test]
    fn branches_keep_old_versions() {
        let mut session = Session::new("s", 0);
        session = append_branch(session, None, vec![msg("u1", "user"), msg("a1", "assistant")]);
        session = append_branch(session, Some("u1"), vec![msg("a2", "assistant")]);
        let visible = get_visible_messages(&session);
        assert_eq!(visible.iter().map(|m| m.id()).collect::<Vec<_>>(), ["u1", "a2"]);
        assert_eq!(message_versions(&session, "a2"), (vec!["a1".into(), "a2".into()], 1));
        let switched = select_version(session, "a1");
        assert_eq!(
            get_visible_messages(&switched).iter().map(|m| m.id()).collect::<Vec<_>>(),
            ["u1", "a1"]
        );
    }

    #[test]
    fn show_message_path_selects_an_arbitrary_branch() {
        let mut session = Session::new("s", 0);
        session = append_branch(session, None, vec![msg("u1", "user"), msg("a1", "assistant")]);
        session = append_branch(session, Some("u1"), vec![msg("a2", "assistant")]);
        let switched = show_message_path(session.clone(), "a1");
        assert_eq!(
            get_visible_messages(&switched)
                .iter()
                .map(|m| m.id())
                .collect::<Vec<_>>(),
            ["u1", "a1"]
        );
        let missing = show_message_path(session.clone(), "missing");
        assert_eq!(missing, session);
    }

    #[test]
    fn replace_assistant_reply_preserves_tree_links() {
        let mut session = Session::new("s", 0);
        session = append_branch(session, None, vec![msg("u1", "user"), msg("a1", "assistant")]);
        session = append_branch(session, Some("u1"), vec![msg("a2", "assistant")]);
        session.messages[2].set_selected_child_id(Some("u2".into()));
        let reply = AssistantMessage {
            id: "a2".into(),
            status: ReplyStatus::Streaming,
            ..Default::default()
        };

        assert!(replace_assistant_reply(&mut session, reply));
        let target = session.messages[2].as_assistant().unwrap();
        assert_eq!(target.status, ReplyStatus::Streaming);
        assert_eq!(target.parent_id.as_deref(), Some("u1"));
        assert_eq!(target.selected_child_id.as_deref(), Some("u2"));
        assert_eq!(session.messages.len(), 3);
    }

    #[test]
    fn clone_session_remaps_ids_and_settles_live_replies() {
        let mut session = Session::new("s", 10);
        session.title = "Original".into();
        session = append_branch(session, None, vec![msg("u1", "user"), msg("a1", "assistant")]);
        session = append_branch(session, Some("u1"), vec![msg("a2", "assistant")]);
        if let Message::Assistant(assistant) = &mut session.messages[2] {
            assistant.status = ReplyStatus::Streaming;
        }
        let cloned = clone_session(&session, "c".into(), 99);
        assert_eq!(cloned.id, "c");
        assert_eq!(cloned.title, "Original");
        assert_eq!((cloned.created_at, cloned.updated_at), (99, 99));
        assert_eq!(cloned.messages.len(), 3);
        let root_id = cloned.messages[0].id().to_owned();
        let selected_id = cloned.messages[2].id().to_owned();
        assert_eq!(cloned.root_message_id.as_deref(), Some(root_id.as_str()));
        for message in &cloned.messages {
            assert!(!session.messages.iter().any(|old| old.id() == message.id()));
        }
        assert_eq!(cloned.messages[0].parent_id(), None);
        assert_eq!(cloned.messages[0].selected_child_id(), Some(selected_id.as_str()));
        assert_eq!(cloned.messages[1].parent_id(), Some(root_id.as_str()));
        assert_eq!(cloned.messages[1].selected_child_id(), None);
        assert_eq!(cloned.messages[2].parent_id(), Some(root_id.as_str()));
        assert_eq!(cloned.messages[2].selected_child_id(), None);
        let visible = get_visible_messages(&cloned);
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[1].parent_id(), Some(root_id.as_str()));
        assert!(
            cloned
                .messages
                .iter()
                .filter_map(Message::as_assistant)
                .all(|assistant| !matches!(
                    assistant.status,
                    ReplyStatus::Pending | ReplyStatus::Streaming
                ))
        );
        assert_eq!(
            visible[1].as_assistant().map(|assistant| assistant.status),
            Some(ReplyStatus::Stopped)
        );
    }

    #[test]
    fn replace_assistant_reply_ignores_missing_or_user_targets() {
        let mut session = Session::new("s", 0);
        session = append_branch(session, None, vec![msg("u1", "user"), msg("a1", "assistant")]);
        let before = session.clone();

        let missing = AssistantMessage {
            id: "missing".into(),
            status: ReplyStatus::Streaming,
            ..Default::default()
        };
        assert!(!replace_assistant_reply(&mut session, missing));
        assert_eq!(session, before);

        let user_target = AssistantMessage {
            id: "u1".into(),
            status: ReplyStatus::Streaming,
            ..Default::default()
        };
        assert!(!replace_assistant_reply(&mut session, user_target));
        assert_eq!(session, before);
    }
}
