use crate::domain::latest_reminder::{local_calendar_day_diff, month_key};
use nsh_core::platform::Locale;
use crate::domain::types::SessionSummary;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionGroup {
    pub key: String,
    pub label: String,
    pub sessions: Vec<SessionSummary>,
}

pub const PINNED_GROUP_KEY: &str = "pinned";

/// Groups sorted session summaries as Pinned, Today, Yesterday, 7 days, 30 days, then by month.
pub fn group_sessions(sessions: &[SessionSummary], now: i64, locale: Locale) -> Vec<SessionGroup> {
    let pinned: Vec<SessionSummary> = sessions
        .iter()
        .filter(|session| session.pinned)
        .cloned()
        .collect();
    let mut groups: Vec<SessionGroup> = Vec::new();
    if !pinned.is_empty() {
        groups.push(SessionGroup {
            key: PINNED_GROUP_KEY.to_owned(),
            label: crate::translate(locale, "session.group.pinned").to_owned(),
            sessions: pinned,
        });
    }
    for session in sessions.iter().filter(|session| !session.pinned) {
        let diff = local_calendar_day_diff(now, session.updated_at);
        let label_key = if diff <= 0 {
            Some("session.history.timeline.label.today")
        } else if diff <= 1 {
            Some("session.history.timeline.label.yesterday")
        } else if diff < 7 {
            Some("session.history.timeline.label.7.days")
        } else if diff < 30 {
            Some("session.history.timeline.label.30.days")
        } else {
            None
        };
        let key = label_key
            .map(str::to_owned)
            .unwrap_or_else(|| month_key(session.updated_at));
        let label = label_key
            .map(|key| crate::translate(locale, key).to_owned())
            .unwrap_or_else(|| key.clone());
        if let Some(last) = groups.last_mut()
            && last.key == key {
                last.sessions.push(session.clone());
                continue;
            }
        groups.push(SessionGroup {
            key,
            label,
            sessions: vec![session.clone()],
        });
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::types::{Session, now_ms};

    const DAY_MS: i64 = 86_400_000;

    #[test]
    fn pinned_sessions_form_the_first_group_and_leave_timeline_groups() {
        let now = now_ms();
        let mut older = Session::new("older", now - 40 * DAY_MS);
        older.title = "Older".into();
        let mut pinned = Session::new("pinned", now - 40 * DAY_MS);
        pinned.title = "Pinned".into();
        pinned.pinned = true;
        let mut today = Session::new("today", now);
        today.title = "Today".into();
        let summaries = vec![
            pinned.summary(),
            today.summary(),
            older.summary(),
        ];
        let groups = group_sessions(&summaries, now, Locale::EN_US);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].key, PINNED_GROUP_KEY);
        assert_eq!(groups[0].label, "Pinned");
        assert_eq!(groups[0].sessions.len(), 1);
        assert_eq!(groups[0].sessions[0].id, "pinned");
        assert!(
            groups[1..]
                .iter()
                .all(|group| group.sessions.iter().all(|session| session.id != "pinned"))
        );
    }

    #[test]
    fn no_pinned_group_when_no_session_is_pinned() {
        let now = now_ms();
        let session = Session::new("today", now);
        let groups = group_sessions(&[session.summary()], now, Locale::EN_US);
        assert_eq!(groups.len(), 1);
        assert_ne!(groups[0].key, PINNED_GROUP_KEY);
    }
}
