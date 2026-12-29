use super::*;

const POST: &str = "abcdefghijklmnopqrstuvwxyz";

#[test]
fn internal_permalinks_are_removed_and_other_links_are_kept() {
    let base = url::Url::parse("https://chat.example.org/mattermost/").unwrap();
    let open = |url: &str| egui::OutputCommand::OpenUrl(egui::OpenUrl::new_tab(url));
    let mut commands = vec![
        open(&format!(
            "https://chat.example.org/mattermost/team/pl/{POST}"
        )),
        open("https://chat.example.org/mattermost/docs"),
        open(&format!("https://other.example.org/team/pl/{POST}")),
    ];

    let targets = take_message_permalinks(&mut commands, &base);
    assert_eq!(
        targets,
        vec![MessagePermalink {
            team_name: Some("team".to_owned()),
            post_id: POST.to_owned(),
        }]
    );
    assert_eq!(commands.len(), 2);
}

fn pending_thread(pages_remaining: usize) -> PendingThreadFocus {
    PendingThreadFocus {
        root_id: "root".to_owned(),
        post_id: "reply".to_owned(),
        pages_remaining,
    }
}

#[test]
fn thread_focus_loads_older_pages_until_the_reply_is_found() {
    let mut pending = pending_thread(3);
    assert_eq!(
        pending.step(true, false, false, true),
        ThreadFocusStep::Wait
    );
    assert_eq!(
        pending.step(false, false, true, true),
        ThreadFocusStep::LoadOlder
    );
    assert_eq!(pending.pages_remaining, 2);
    assert_eq!(
        pending.step(false, true, true, false),
        ThreadFocusStep::Focus
    );
}

#[test]
fn thread_focus_stops_when_the_thread_has_no_older_pages() {
    let mut pending = pending_thread(3);
    assert_eq!(
        pending.step(false, false, true, false),
        ThreadFocusStep::GiveUp
    );
    assert_eq!(
        pending.step(false, false, false, true),
        ThreadFocusStep::Wait
    );

    let mut exhausted = pending_thread(0);
    assert_eq!(
        exhausted.step(false, false, true, true),
        ThreadFocusStep::GiveUp
    );
}
