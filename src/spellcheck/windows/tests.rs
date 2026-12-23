use super::*;

#[test]
fn locale_names_become_language_tags() {
    assert_eq!(language_from_locale("en-US").as_deref(), Some("en-US"));
    assert_eq!(language_from_locale("ru-RU").as_deref(), Some("ru-RU"));
}
