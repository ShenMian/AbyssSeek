use std::time::Duration;

use nsh_core::prelude::*;

use super::{AppStore, HistorySearchState, HistorySearchStatus, MessageFocus};
use crate::domain::branches::show_message_path_in_place;
use crate::domain::search::{
    HISTORY_SEARCH_PAGE_SIZE, HistorySearchPage, SearchCloseReason, SearchResult,
};

const HISTORY_SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);
const HISTORY_SEARCH_SLOW_HINT: Duration = Duration::from_secs(10);

fn next_generation(generation: &mut u64) -> u64 {
    *generation = generation.wrapping_add(1);
    *generation
}

fn is_current_generation(request: u64, current: u64) -> bool {
    request == current
}

impl HistorySearchState {
    fn apply_page(&mut self, page: HistorySearchPage, append: bool) {
        let HistorySearchPage {
            items,
            queried_seq_id,
            has_more,
            close_reason,
        } = page;
        self.slow = false;
        match close_reason {
            SearchCloseReason::InvalidQuery => {
                self.results.clear();
                self.seen_keys.clear();
                self.cursor = None;
                self.status = HistorySearchStatus::InvalidQuery;
            }
            SearchCloseReason::Error => {
                self.status = HistorySearchStatus::Failed;
            }
            SearchCloseReason::Timeout => {
                self.status = HistorySearchStatus::Timeout;
            }
            SearchCloseReason::RateLimited => {
                self.status = HistorySearchStatus::RateLimited;
            }
            SearchCloseReason::Success => {
                if !append {
                    self.results.clear();
                    self.seen_keys.clear();
                }
                for item in items {
                    if self.seen_keys.insert(item.key.clone()) {
                        self.results.push(item);
                    }
                }
                self.cursor = has_more.then_some(queried_seq_id);
                self.status = if has_more {
                    HistorySearchStatus::SuccessMore
                } else {
                    HistorySearchStatus::SuccessEnd
                };
            }
        }
    }

    fn mark_failed(&mut self) {
        self.status = HistorySearchStatus::Failed;
        self.slow = false;
    }
}

impl AppStore {
    fn bump_history_search_generation(self) -> u64 {
        self.history_search_generation
            .with(next_generation)
    }

    fn history_search_request_is_current(self, generation: u64) -> bool {
        let current = self.history_search_generation.with(|current| *current);
        is_current_generation(generation, current)
    }

    fn reset_history_search(self) {
        self.history_search.update(|state| {
            if *state != HistorySearchState::default() {
                *state = HistorySearchState::default();
            }
        });
    }

    fn spawn_history_search(
        self,
        query: String,
        before: Option<String>,
        generation: u64,
        delay: Duration,
        append: bool,
    ) {
        let store = self;
        self.spawn_task(async move {
            if !delay.is_zero() {
                timer(delay).await;
            }
            if !store.history_search_request_is_current(generation) {
                return;
            }
            let storage = store.storage.get();
            let before_for_task = before;
            let result = match blocking(move || {
                storage.search_history(
                    &query,
                    before_for_task.as_deref(),
                    HISTORY_SEARCH_PAGE_SIZE,
                )
            })
            .await
            {
                Ok(result) => result,
                Err(error) => Err(error.to_string()),
            };
            if !store.history_search_request_is_current(generation) {
                return;
            }
            store.apply_history_search_page(result, append);
        });
        self.spawn_history_search_slow_hint(generation);
    }

    fn spawn_history_search_slow_hint(self, generation: u64) {
        let store = self;
        self.spawn_task(async move {
            timer(HISTORY_SEARCH_SLOW_HINT).await;
            if !store.history_search_request_is_current(generation) {
                return;
            }
            store.history_search.update(|state| {
                if state.status.is_loading() {
                    state.slow = true;
                }
            });
        });
    }

    fn apply_history_search_page(self, result: Result<HistorySearchPage, String>, append: bool) {
        match result {
            Ok(page) => self
                .history_search
                .update(|state| state.apply_page(page, append)),
            Err(error) => {
                log::warn!("history search failed: {error}");
                self.history_search.update(HistorySearchState::mark_failed);
            }
        }
    }

    pub fn set_history_search_input(self, text: String) {
        self.history_search_input.set(text);
        self.start_history_search_after(HISTORY_SEARCH_DEBOUNCE);
    }

    pub fn clear_history_search(self) {
        self.bump_history_search_generation();
        self.history_search_input.set(String::new());
        self.reset_history_search();
    }

    fn start_history_search(self) {
        self.start_history_search_after(Duration::ZERO);
    }

    fn start_history_search_after(self, delay: Duration) {
        let generation = self.bump_history_search_generation();
        let query = self.history_search_input.with(|input| input.trim().to_owned());
        if query.is_empty() {
            self.reset_history_search();
            return;
        }
        self.history_search.set(HistorySearchState {
            query: query.clone(),
            status: HistorySearchStatus::Searching,
            ..HistorySearchState::default()
        });
        self.spawn_history_search(query, None, generation, delay, false);
    }

    pub fn load_more_history_search(self) {
        let (query, status, cursor, has_results) = self.history_search.with(|state| {
            (
                state.query.clone(),
                state.status,
                state.cursor.clone(),
                !state.results.is_empty(),
            )
        });
        if query.is_empty() {
            return;
        }
        if !matches!(
            status,
            HistorySearchStatus::SuccessMore
                | HistorySearchStatus::Failed
                | HistorySearchStatus::RateLimited
                | HistorySearchStatus::Timeout
        ) {
            return;
        }
        let Some(before) = cursor else {
            if !has_results {
                self.start_history_search();
            }
            return;
        };
        let generation = self.bump_history_search_generation();
        self.history_search.update(|state| {
            state.status = if has_results {
                HistorySearchStatus::LoadingMore
            } else {
                HistorySearchStatus::Searching
            };
            state.slow = false;
        });
        self.spawn_history_search(query, Some(before), generation, Duration::ZERO, true);
    }

    pub fn open_history_search_result(self, result: SearchResult) {
        self.clear_history_search();
        self.close_drawer();
        let exists = self
            .sessions
            .with(|sessions| sessions.iter().any(|session| session.id == result.session_id));
        if !exists {
            self.pending_focus.set(None);
            self.message_focus.set(None);
            self.toast_key("history.search.navigate.fail");
            return;
        }
        if result.is_title {
            self.pending_focus.set(None);
            self.select_session_internal(result.session_id, false);
            return;
        }
        let Some(message_id) = result.message_id.clone() else {
            self.pending_focus.set(None);
            self.message_focus.set(None);
            self.toast_key("history.search.navigate.fail");
            return;
        };
        let nonce = self.focus_counter.with(|counter| {
            *counter = counter.wrapping_add(1);
            *counter
        });
        self.message_focus.set(None);
        self.pending_focus.set(Some(MessageFocus {
            session_id: result.session_id.clone(),
            message_id,
            nonce,
        }));
        self.select_session_internal(result.session_id, true);
    }

    pub fn resolve_pending_focus(self) {
        let Some(target) = self.pending_focus.get() else {
            return;
        };
        if self.active_id.with(|active| active.as_deref() != Some(target.session_id.as_str())) {
            return;
        }
        let exists = self.cache.with(|cache| {
            cache.get(&target.session_id).map(|session| {
                session
                    .messages
                    .iter()
                    .any(|message| message.id() == target.message_id)
            })
        });
        let Some(exists) = exists else {
            return;
        };
        if !exists {
            self.pending_focus.set(None);
            self.message_focus.set(None);
            self.toast_key("history.search.navigate.fail");
            return;
        }
        let mut changed = false;
        self.cache.update(|cache| {
            if let Some(existing) = cache.get_mut(&target.session_id) {
                changed = show_message_path_in_place(existing, &target.message_id);
            }
        });
        if changed {
            self.bump_branch_revision();
            self.persist_session_by_id(&target.session_id);
        }
        if let Some(session) = self.session_by_id_untracked(&target.session_id) {
            self.load_session_previews(&session);
        }
        self.message_focus.set(Some(target));
        self.pending_focus.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(key: &str) -> SearchResult {
        SearchResult {
            key: key.to_owned(),
            ..SearchResult::default()
        }
    }

    fn page(
        keys: &[&str],
        has_more: bool,
        queried_seq_id: &str,
        close_reason: SearchCloseReason,
    ) -> HistorySearchPage {
        HistorySearchPage {
            items: keys.iter().map(|key| result(key)).collect(),
            queried_seq_id: queried_seq_id.to_owned(),
            has_more,
            close_reason,
        }
    }

    fn success(keys: &[&str], has_more: bool, queried_seq_id: &str) -> HistorySearchPage {
        page(keys, has_more, queried_seq_id, SearchCloseReason::Success)
    }

    fn searching_state(query: &str) -> HistorySearchState {
        HistorySearchState {
            query: query.to_owned(),
            status: HistorySearchStatus::Searching,
            ..HistorySearchState::default()
        }
    }

    fn keys(state: &HistorySearchState) -> Vec<&str> {
        state.results.iter().map(|item| item.key.as_str()).collect()
    }

    #[test]
    fn appends_pages_without_duplicate_results() {
        let mut state = searching_state("rust");
        state.apply_page(success(&["a", "b"], true, "p1"), false);
        assert_eq!(state.status, HistorySearchStatus::SuccessMore);
        assert_eq!(keys(&state), ["a", "b"]);
        assert_eq!(state.cursor.as_deref(), Some("p1"));

        state.apply_page(success(&["b", "c"], false, "p2"), true);
        assert_eq!(state.status, HistorySearchStatus::SuccessEnd);
        assert_eq!(keys(&state), ["a", "b", "c"]);
        assert_eq!(state.seen_keys.len(), 3);
        assert_eq!(state.cursor, None);
    }

    #[test]
    fn failed_next_page_keeps_results_for_retry() {
        let mut state = searching_state("rust");
        state.apply_page(success(&["a", "b"], true, "p1"), false);

        for (reason, expected) in [
            (SearchCloseReason::Error, HistorySearchStatus::Failed),
            (SearchCloseReason::Timeout, HistorySearchStatus::Timeout),
            (SearchCloseReason::RateLimited, HistorySearchStatus::RateLimited),
        ] {
            state.slow = true;
            state.apply_page(page(&[], false, "", reason), true);
            assert_eq!(state.status, expected);
            assert!(!state.slow);
            assert_eq!(keys(&state), ["a", "b"]);
            assert_eq!(state.cursor.as_deref(), Some("p1"));
            assert!(state.seen_keys.contains("a"));
        }

        state.apply_page(success(&["c"], false, "p2"), true);
        assert_eq!(state.status, HistorySearchStatus::SuccessEnd);
        assert_eq!(keys(&state), ["a", "b", "c"]);
    }

    #[test]
    fn invalid_query_clears_results_seen_keys_and_cursor() {
        let mut state = searching_state("rust");
        state.apply_page(success(&["a", "b"], true, "p1"), false);
        state.slow = true;

        state.apply_page(
            page(&[], false, "", SearchCloseReason::InvalidQuery),
            false,
        );
        assert_eq!(state.query, "rust");
        assert_eq!(state.status, HistorySearchStatus::InvalidQuery);
        assert!(state.results.is_empty());
        assert!(state.seen_keys.is_empty());
        assert_eq!(state.cursor, None);
        assert!(!state.slow);
    }

    #[test]
    fn stale_page_is_ignored_after_query_changes_or_clears() {
        let mut generation = 0;
        let mut state = searching_state("rust");
        let stale_request = next_generation(&mut generation);
        let stale_page = success(&["stale"], false, "p1");

        next_generation(&mut generation);
        if is_current_generation(stale_request, generation) {
            state.apply_page(stale_page.clone(), false);
        }
        assert_eq!(state.status, HistorySearchStatus::Searching);
        assert!(state.results.is_empty());

        let stale_request = next_generation(&mut generation);
        next_generation(&mut generation);
        if is_current_generation(stale_request, generation) {
            state.apply_page(stale_page, false);
        }
        assert_eq!(state, searching_state("rust"));
    }
}
