use super::*;

fn editing(draft: &str, original: &str) -> EditPost {
    EditPost {
        post_id: "post".to_owned(),
        channel_id: "channel".to_owned(),
        original: original.to_owned(),
        draft: draft.to_owned(),
        request_id: 1,
        pending: false,
        error: None,
        focus: false,
    }
}

#[test]
fn saving_requires_a_changed_non_empty_message() {
    assert!(!editing("Hello", "Hello").can_save());
    assert!(!editing("", "Hello").can_save());
    assert!(!editing("   ", "Hello").can_save());
    assert!(editing("Hello again", "Hello").can_save());
}

#[test]
fn saving_is_blocked_while_the_request_is_pending() {
    let mut edit = editing("Hello again", "Hello");
    edit.pending = true;
    assert!(!edit.can_save());
}
