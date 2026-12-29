use super::*;

#[test]
fn hidden_window_is_inactive_even_with_stale_focus() {
    assert!(!window_active(true, (Some(true), Some(false))));
    assert!(!window_active(true, (Some(false), Some(false))));
}

#[test]
fn active_window_requires_visible_focus_and_not_minimized() {
    assert!(window_active(false, (Some(true), Some(false))));
    assert!(!window_active(false, (Some(false), Some(false))));
    assert!(!window_active(false, (Some(true), Some(true))));
    assert!(!window_active(false, (None, Some(false))));
}
