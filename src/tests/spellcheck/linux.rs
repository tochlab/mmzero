use super::*;

#[test]
fn parses_xkb_rules_names() {
    let value = b"evdev\0pc105\0us,ru\0,\0\0";
    let parsed = parse_rules_names(value).unwrap();
    assert_eq!(parsed, vec!["us".to_owned(), "ru".to_owned()]);
    assert_eq!(layout_to_language("us"), Some("en-US"));
    assert_eq!(layout_to_language("ru"), Some("ru-RU"));
    assert_eq!(layout_to_language("by"), Some("be-BY"));
    assert_eq!(layout_to_language("be"), None);
    assert_eq!(layout_to_language("unknown"), None);
}

#[test]
fn locale_fallback_uses_language_tags() {
    assert_eq!(
        super::super::language_from_locale("ru_RU.UTF-8").as_deref(),
        Some("ru-RU")
    );
}

#[test]
fn enchant_checks_words_when_a_dictionary_is_installed() {
    let Ok(mut platform) = Platform::new() else {
        return;
    };
    let language =
        super::super::resolve_requested_language("en-US", platform.available_languages());
    let Some(language) = language else {
        return;
    };
    let check = platform.check(&language, &["hello", "heloo"]);
    if let Ok(misspelled) = check {
        assert_eq!(misspelled, vec![false, true]);
    }
}
