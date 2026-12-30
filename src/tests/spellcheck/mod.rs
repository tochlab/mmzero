use super::*;

fn word_texts(text: &str) -> Vec<&str> {
    extract_words(text)
        .into_iter()
        .map(|word| &text[word.byte_start..word.byte_end])
        .collect()
}

#[test]
fn extracts_plain_words_and_char_offsets() {
    let words = extract_words("Привет wrld");
    assert_eq!(words.len(), 2);
    assert_eq!((words[0].start, words[0].end), (0, 6));
    assert_eq!((words[1].start, words[1].end), (7, 11));
    assert_eq!(
        &"Привет wrld"[words[1].byte_start..words[1].byte_end],
        "wrld"
    );
}

#[test]
fn skips_urls_mentions_shortcodes_and_code() {
    assert_eq!(
        word_texts(
            "See https://example.com/badword and www.example.org/x @alice :smile: `badword`"
        ),
        ["See", "and"]
    );
    assert_eq!(
        word_texts("before\n```\nbadword inside\n```\nafter"),
        ["before", "after"]
    );
    assert_eq!(
        word_texts("check `bad` and ``also bad`` ok"),
        ["check", "and", "ok"]
    );
    assert_eq!(
        word_texts("see https://example.com/foo_(badword) ok"),
        ["see", "ok"]
    );
}

#[test]
fn skips_words_with_digits_or_underscores() {
    assert_eq!(
        word_texts("word123 snake_case foo_bar ok hello-world"),
        ["ok", "hello", "world"]
    );
}

#[test]
fn keeps_apostrophes_between_letters() {
    assert_eq!(
        word_texts("don't is’nt 'quoted'"),
        ["don't", "is’nt", "quoted"]
    );
}

#[test]
fn word_offsets_count_chars_after_emoji() {
    let text = "😀 привет мир";
    let words = extract_words(text);
    assert_eq!(words.len(), 2);
    assert_eq!((words[0].start, words[0].end), (2, 8));
    assert_eq!((words[1].start, words[1].end), (9, 12));
}

#[test]
fn skips_words_longer_than_the_limit() {
    let long = "a".repeat(MAX_WORD_CHARS + 1);
    assert!(word_texts(&long).is_empty());
}

#[test]
fn resolves_language_tags_with_base_fallback() {
    let available = vec!["ru_RU".to_owned(), "en_US".to_owned(), "de_DE".to_owned()];
    assert_eq!(
        resolve_requested_language("ru-RU", &available).as_deref(),
        Some("ru_RU")
    );
    assert_eq!(
        resolve_requested_language("de-AT", &available).as_deref(),
        Some("de_DE")
    );
    assert_eq!(
        resolve_requested_language("en", &available).as_deref(),
        Some("en_US")
    );
    assert_eq!(resolve_requested_language("fr-FR", &available), None);
}

#[test]
fn parses_locale_names_into_language_tags() {
    assert_eq!(
        language_from_locale("en_US.UTF-8").as_deref(),
        Some("en-US")
    );
    assert_eq!(language_from_locale("ru_RU").as_deref(), Some("ru-RU"));
    assert_eq!(language_from_locale("C"), None);
    assert_eq!(language_from_locale("POSIX.UTF-8"), None);
}

#[test]
fn status_warnings_are_empty_when_ready() {
    assert!(SpellcheckStatus::Ready.warning().is_none());
    assert!(SpellcheckStatus::Unknown.warning().is_none());
    assert!(
        SpellcheckStatus::Unavailable
            .warning()
            .unwrap()
            .contains("unavailable")
    );
    assert!(
        SpellcheckStatus::MissingDictionary {
            language: "ru-RU".to_owned()
        }
        .warning()
        .unwrap()
        .contains("ru-RU")
    );
}

#[test]
fn controller_publishes_checks_when_the_platform_is_available() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let sender = Mutex::new(sender);
    let controller = SpellcheckController::new(move || {
        let _ = sender
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .send(());
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    controller.probe();
    let status = loop {
        let status = controller.snapshot().status;
        if status != SpellcheckStatus::Unknown {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for the spellchecker status"
        );
        let _ = receiver.recv_timeout(std::time::Duration::from_millis(50));
    };
    if status != SpellcheckStatus::Ready {
        return;
    }
    assert!(
        !controller.snapshot().available_languages.is_empty(),
        "a ready platform must publish its installed languages"
    );
    controller.request_check(42, "hello heloo".to_owned());
    let result = loop {
        if let Some(result) = controller.snapshot().result
            && result.id == 42
        {
            break result;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for the spellchecker result"
        );
        let _ = receiver.recv_timeout(std::time::Duration::from_millis(50));
    };
    assert!(
        result
            .ranges
            .iter()
            .all(|range| range.start < range.end && range.end <= 11)
    );

    controller.set_language_override(Some("zz-ZZ".to_owned()));
    let status = loop {
        let status = controller.snapshot().status;
        if status != SpellcheckStatus::Ready {
            break status;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for the missing dictionary status"
        );
        let _ = receiver.recv_timeout(std::time::Duration::from_millis(50));
    };
    assert_eq!(
        status,
        SpellcheckStatus::MissingDictionary {
            language: "zz-ZZ".to_owned()
        }
    );
    controller.set_language_override(None);
    loop {
        let status = controller.snapshot().status;
        if status == SpellcheckStatus::Ready {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for the follow-input status"
        );
        let _ = receiver.recv_timeout(std::time::Duration::from_millis(50));
    }
}
