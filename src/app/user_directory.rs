use std::time::{Duration, Instant};

use crate::mattermost::{ApiError, MentionUser};

pub(super) const DIRECTORY_PAGE_SIZE: usize = 100;
pub(super) const SEARCH_LIMIT: usize = 100;

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);

pub(super) struct PendingSearch {
    term: String,
    due: Instant,
}

pub(super) struct UserDirectorySearch {
    pub(super) filter: String,
    pub(super) users: Vec<MentionUser>,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
    pub(super) generation: u64,
    pub(super) pending_search: Option<PendingSearch>,
    pub(super) truncated: bool,
    pub(super) focus_filter: bool,
}

impl UserDirectorySearch {
    pub(super) fn new() -> Self {
        Self {
            filter: String::new(),
            users: Vec::new(),
            loading: true,
            error: None,
            generation: 0,
            pending_search: None,
            truncated: false,
            focus_filter: true,
        }
    }

    pub(super) fn begin_search(&mut self, ctx: &egui::Context) {
        self.generation = 0;
        self.pending_search = Some(PendingSearch {
            term: self.filter.clone(),
            due: Instant::now() + SEARCH_DEBOUNCE,
        });
        self.loading = true;
        self.error = None;
        self.truncated = false;
        ctx.request_repaint_after(SEARCH_DEBOUNCE);
    }
}

pub(super) fn poll_directory_search(
    ctx: &egui::Context,
    search: &mut UserDirectorySearch,
    selected_team: Option<String>,
) -> Option<(String, String)> {
    let pending = search.pending_search.as_ref()?;
    let now = Instant::now();
    if now < pending.due {
        ctx.request_repaint_after(pending.due - now);
        return None;
    }
    let term = pending.term.clone();
    search.pending_search = None;
    search.loading = true;
    search.error = None;
    let Some(team_id) = selected_team else {
        search.loading = false;
        search.error = Some("Select a team first".to_owned());
        return None;
    };
    Some((team_id, term))
}

pub(super) fn apply_directory_result(
    search: &mut UserDirectorySearch,
    term: &str,
    result: Result<Vec<MentionUser>, ApiError>,
    current_user_id: Option<&str>,
) -> bool {
    match result {
        Ok(users) => {
            let (users, truncated) = directory_results(users, term, current_user_id);
            search.truncated = truncated;
            search.users = users;
            search.error = None;
            false
        }
        Err(error) => {
            search.users.clear();
            search.truncated = false;
            if error.is_unauthorized() {
                true
            } else {
                search.error = Some(format!("Could not load people: {error}"));
                false
            }
        }
    }
}

pub(super) fn directory_results(
    users: Vec<MentionUser>,
    term: &str,
    current_user_id: Option<&str>,
) -> (Vec<MentionUser>, bool) {
    let limit = if term.trim().is_empty() {
        DIRECTORY_PAGE_SIZE
    } else {
        SEARCH_LIMIT
    };
    let truncated = users.len() > limit;
    let mut users = prepare_directory_users(users, current_user_id);
    if !term.trim().is_empty() {
        users.retain(|user| user_matches(user, term));
    }
    users.truncate(limit);
    (users, truncated)
}

pub(super) fn prepare_directory_users(
    mut users: Vec<MentionUser>,
    current_user_id: Option<&str>,
) -> Vec<MentionUser> {
    users.retain(|user| {
        !user.username.trim().is_empty() && current_user_id != Some(user.id.as_str())
    });
    users.sort_by(|first, second| first.id.cmp(&second.id));
    users.dedup_by(|first, second| first.id == second.id);
    users.sort_by_cached_key(|user| {
        (
            user.full_name().to_lowercase(),
            user.username.to_lowercase(),
        )
    });
    users
}

pub(super) fn user_matches(user: &MentionUser, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return true;
    }
    let haystack =
        format!("{} {} {}", user.full_name(), user.username, user.nickname).to_lowercase();
    query.split_whitespace().all(|token| {
        let token = token.trim_start_matches('@');
        token.is_empty() || haystack.contains(token)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: &str, username: &str, first: &str, last: &str, nickname: &str) -> MentionUser {
        MentionUser {
            id: id.to_owned(),
            username: username.to_owned(),
            display_name: nickname.to_owned(),
            first_name: first.to_owned(),
            last_name: last.to_owned(),
            nickname: nickname.to_owned(),
        }
    }

    #[test]
    fn directory_users_exclude_the_current_user_and_sort_by_full_name() {
        let users = vec![
            user("me", "me", "Current", "User", ""),
            user("b", "zulu", "Anna", "Zulu", ""),
            user("a", "alpha", "Bob", "Alpha", ""),
            user("a", "alpha", "Bob", "Alpha", "Bob"),
        ];
        let users = prepare_directory_users(users, Some("me"));
        assert_eq!(users.len(), 2);
        assert_eq!(users[0].id, "b");
        assert_eq!(users[1].id, "a");
        assert_eq!(users[0].full_name(), "Anna Zulu");
        assert_eq!(users[1].full_name(), "Bob Alpha");
    }

    #[test]
    fn directory_results_flag_truncation_from_the_raw_page() {
        let build = |count: usize| {
            (0..count)
                .map(|index| {
                    user(
                        &format!("u{index}"),
                        &format!("user{index}"),
                        "User",
                        &index.to_string(),
                        "",
                    )
                })
                .collect::<Vec<_>>()
        };
        let (prepared, truncated) = directory_results(build(DIRECTORY_PAGE_SIZE + 1), "", None);
        assert!(truncated);
        assert_eq!(prepared.len(), DIRECTORY_PAGE_SIZE);

        let (prepared, truncated) = directory_results(build(DIRECTORY_PAGE_SIZE), "", None);
        assert!(!truncated);
        assert_eq!(prepared.len(), DIRECTORY_PAGE_SIZE);
    }

    #[test]
    fn user_matching_uses_full_name_username_and_nickname() {
        let user = user("u1", "alice", "Alice", "Example", "Ali");
        assert!(user_matches(&user, "alice example"));
        assert!(user_matches(&user, "example alice"));
        assert!(user_matches(&user, "ali"));
        assert!(user_matches(&user, "@alice"));
        assert!(!user_matches(&user, "bob"));
        assert!(user_matches(&user, ""));
    }
}
