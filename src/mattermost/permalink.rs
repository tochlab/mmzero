use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagePermalink {
    pub team_name: Option<String>,
    pub post_id: String,
}

pub fn parse_message_permalink(url: &str, site_base: &Url) -> Option<MessagePermalink> {
    let parsed = Url::parse(url).ok()?;
    if parsed.scheme() != site_base.scheme() {
        return None;
    }
    if parsed.host_str()? != site_base.host_str()? {
        return None;
    }
    if parsed.port_or_known_default() != site_base.port_or_known_default() {
        return None;
    }

    let base_path = site_base.path().trim_end_matches('/');
    let path = parsed.path().trim_end_matches('/');
    let rest = path.strip_prefix(base_path)?.strip_prefix('/')?;
    let mut segments = rest.split('/');
    let first = segments.next()?;
    let second = segments.next()?;
    let third = segments.next()?;
    if segments.next().is_some() || !is_post_id(third) {
        return None;
    }
    match second {
        "pl" => Some(MessagePermalink {
            team_name: (first != "_redirect").then(|| first.to_owned()),
            post_id: third.to_owned(),
        }),
        _ => None,
    }
}

pub fn build_message_permalink(
    site_base: &Url,
    team_name: Option<&str>,
    post_id: &str,
) -> Option<String> {
    let team = team_name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("_redirect");
    let mut url = site_base.clone();
    {
        let mut segments = url.path_segments_mut().ok()?;
        segments.pop_if_empty();
        segments.push(team);
        segments.push("pl");
        segments.push(post_id);
    }
    url.set_query(None);
    url.set_fragment(None);
    Some(url.to_string())
}

fn is_post_id(value: &str) -> bool {
    value.len() == 26
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const POST: &str = "abcdefghijklmnopqrstuvwxyz";

    fn base(path: &str) -> Url {
        Url::parse(&format!("https://chat.example.org{path}")).unwrap()
    }

    fn permalink(path: &str) -> String {
        format!("https://chat.example.org{path}")
    }

    #[test]
    fn builds_team_and_redirect_permalinks() {
        assert_eq!(
            build_message_permalink(&base("/"), Some("team"), POST),
            Some(format!("https://chat.example.org/team/pl/{POST}"))
        );
        assert_eq!(
            build_message_permalink(&base("/mattermost/"), Some("team"), POST),
            Some(format!(
                "https://chat.example.org/mattermost/team/pl/{POST}"
            ))
        );
        assert_eq!(
            build_message_permalink(&base("/mattermost"), None, POST),
            Some(format!(
                "https://chat.example.org/mattermost/_redirect/pl/{POST}"
            ))
        );
        assert_eq!(
            build_message_permalink(&base("/"), Some("  "), POST),
            Some(format!("https://chat.example.org/_redirect/pl/{POST}"))
        );
    }

    #[test]
    fn recognizes_team_and_redirect_permalinks() {
        assert_eq!(
            parse_message_permalink(&permalink(&format!("/team/pl/{POST}")), &base("/")),
            Some(MessagePermalink {
                team_name: Some("team".to_owned()),
                post_id: POST.to_owned(),
            })
        );
        assert_eq!(
            parse_message_permalink(&permalink(&format!("/_redirect/pl/{POST}")), &base("/")),
            Some(MessagePermalink {
                team_name: None,
                post_id: POST.to_owned(),
            })
        );
    }

    #[test]
    fn accepts_trailing_slashes_queries_and_fragments() {
        assert_eq!(
            parse_message_permalink(
                &permalink(&format!("/team/pl/{POST}/?from=chat#post")),
                &base("/")
            )
            .map(|target| target.post_id),
            Some(POST.to_owned())
        );
    }

    #[test]
    fn respects_a_subpath_mounted_server() {
        let site_base = base("/mattermost");
        assert_eq!(
            parse_message_permalink(
                &permalink(&format!("/mattermost/team/pl/{POST}")),
                &site_base
            )
            .map(|target| target.post_id),
            Some(POST.to_owned())
        );
        assert_eq!(
            parse_message_permalink(&permalink(&format!("/team/pl/{POST}")), &site_base),
            None
        );
        assert_eq!(
            parse_message_permalink(
                &permalink(&format!("/mattermost-other/team/pl/{POST}")),
                &site_base
            ),
            None
        );
    }

    #[test]
    fn requires_the_same_origin_and_scheme() {
        let site_base = base("/");
        for url in [
            format!("https://other.example.org/team/pl/{POST}"),
            format!("http://chat.example.org/team/pl/{POST}"),
            format!("https://chat.example.org:8443/team/pl/{POST}"),
            format!("https://chat.example.org.evil.example/team/pl/{POST}"),
        ] {
            assert_eq!(parse_message_permalink(&url, &site_base), None, "{url}");
        }
    }

    #[test]
    fn rejects_paths_that_are_not_complete_permalinks() {
        let site_base = base("/");
        for path in [
            "/team/pl/".to_owned(),
            format!("/team/pl/{POST}/extra"),
            format!("/team/channels/town-square/{POST}"),
            format!("/team/pl/{}", POST.to_uppercase()),
            format!("/team/pl/{}", &POST[..25]),
            "/team/pl/not-a-post-id".to_owned(),
        ] {
            assert_eq!(
                parse_message_permalink(&permalink(&path), &site_base),
                None,
                "{path}"
            );
        }
    }
}
