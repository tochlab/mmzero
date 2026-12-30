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
    let _ = url.set_username("");
    let _ = url.set_password(None);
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
#[path = "../tests/mattermost/permalink.rs"]
mod tests;
