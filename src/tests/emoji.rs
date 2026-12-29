use super::*;

#[test]
fn the_bundled_set_loads_and_has_images() {
    let set = set().expect("bundled emoji index parses");
    assert!(set.entries().len() > 1000);
    for entry in set.entries() {
        assert!(!entry.names.is_empty());
        let png = png(entry).expect("image is within the blob");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}

fn find(name: &str) -> Option<&'static EmojiEntry> {
    set().expect("bundled emoji index parses").find(name)
}

#[test]
fn names_and_aliases_resolve() {
    assert_eq!(find("+1").map(EmojiEntry::primary_name), Some("+1"));
    assert_eq!(find("thumbsup").map(EmojiEntry::primary_name), Some("+1"));
    assert_eq!(
        find_display(":smile:").map(EmojiEntry::primary_name),
        Some("smile")
    );
    assert!(find("definitely_not_an_emoji").is_none());
}

#[test]
fn skin_tone_names_fall_back_to_the_base_emoji() {
    let base = find("thumbsup").unwrap();
    assert_eq!(find_display("thumbsup_dark_skin_tone").unwrap().id, base.id);
    assert_eq!(find_display("thumbsup::skin-tone-4").unwrap().id, base.id);
    assert!(find_display("unknown_skin_tone").is_none());
    assert!(find_exact("thumbsup_dark_skin_tone").is_none());
}

#[test]
fn unicode_sequences_match_the_bundled_images() {
    let (length, entry) = match_prefix("\u{1F44D} rest").unwrap();
    assert_eq!(length, 4);
    assert_eq!(entry.primary_name(), "+1");

    let (length, entry) = match_prefix("\u{1F44D}\u{1F3FD} rest").unwrap();
    assert_eq!(length, 8);
    assert_eq!(entry.primary_name(), "+1");

    let (length, entry) = match_prefix("\u{2764}\u{FE0F} rest").unwrap();
    assert_eq!(length, 6);
    assert_eq!(entry.primary_name(), "heart");

    assert!(match_prefix("\u{1F1FA}\u{1F1F8}").is_none());
    assert!(entry_by_id(0).is_some());
}

#[test]
fn zwj_clusters_are_left_for_the_system_font() {
    assert!(zwj_cluster_len("\u{1F468}\u{200D}\u{1F469}").is_some());
    assert!(zwj_cluster_len("\u{1F600}\u{1F600}").is_none());
    assert!(match_prefix("\u{1F468}\u{200D}\u{1F469} rest").is_none());
}

#[test]
fn search_matches_names_and_prefers_prefixes() {
    let results = search("thumbs");
    assert!(results.iter().any(|entry| entry.primary_name() == "+1"));
    assert_eq!(
        search("+1").first().map(|entry| entry.primary_name()),
        Some("+1")
    );
    assert!(search("").len() > 1000);
    assert!(search("zzzzz").is_empty());
}
