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
