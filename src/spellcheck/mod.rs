use std::ops::Range;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;

pub(crate) const MAX_CHECK_BYTES: usize = 64 * 1024;
const MAX_WORDS: usize = 4096;
const MAX_WORD_CHARS: usize = 64;

pub(crate) fn text_for_check(text: &str) -> String {
    truncate_to_char_boundary(text, MAX_CHECK_BYTES).to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpellcheckStatus {
    Unknown,
    Ready,
    Unavailable,
    MissingDictionary { language: String },
}

impl SpellcheckStatus {
    pub fn warning(&self) -> Option<String> {
        match self {
            Self::Unknown | Self::Ready => None,
            Self::Unavailable => {
                Some("Spell checking is unavailable: no system spell checker was found".to_owned())
            }
            Self::MissingDictionary { language } => Some(format!(
                "No spelling dictionary for {}",
                if language.is_empty() {
                    "the current language"
                } else {
                    language.as_str()
                }
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    pub id: u64,
    pub ranges: Vec<Range<usize>>,
}

pub struct SpellcheckSnapshot {
    pub status: SpellcheckStatus,
    pub result: Option<Arc<CheckResult>>,
    pub available_languages: Arc<Vec<String>>,
}

#[derive(Default)]
struct Queue {
    check: Option<(u64, String)>,
    clear: bool,
    probe: bool,
    shutdown: bool,
    language_override: Option<String>,
}

struct Shared {
    status: SpellcheckStatus,
    result: Option<Arc<CheckResult>>,
    available_languages: Arc<Vec<String>>,
}

pub struct SpellcheckController {
    shared: Arc<Mutex<Shared>>,
    queue: Arc<(Mutex<Queue>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl SpellcheckController {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Mutex::new(Shared {
            status: SpellcheckStatus::Unknown,
            result: None,
            available_languages: Arc::new(Vec::new()),
        }));
        let queue = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let thread = {
            let shared = shared.clone();
            let queue = queue.clone();
            std::thread::Builder::new()
                .name("mmzero-spellcheck".to_owned())
                .spawn(move || run_worker(shared, queue, wake))
                .map_err(|error| {
                    eprintln!("mmzero spellcheck warning: failed to start the worker: {error}");
                })
                .ok()
        };
        if thread.is_none() {
            shared
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .status = SpellcheckStatus::Unavailable;
        }
        Self {
            shared,
            queue,
            thread,
        }
    }

    pub fn request_check(&self, id: u64, text: String) {
        let (lock, condvar) = &*self.queue;
        let mut queue = lock.lock().unwrap_or_else(|error| error.into_inner());
        queue.check = Some((id, text));
        condvar.notify_one();
    }

    pub fn clear_active(&self) {
        let (lock, condvar) = &*self.queue;
        let mut queue = lock.lock().unwrap_or_else(|error| error.into_inner());
        queue.check = None;
        queue.clear = true;
        condvar.notify_one();
    }

    pub fn probe(&self) {
        let (lock, condvar) = &*self.queue;
        let mut queue = lock.lock().unwrap_or_else(|error| error.into_inner());
        queue.probe = true;
        condvar.notify_one();
    }

    pub fn set_language_override(&self, language: Option<String>) {
        let (lock, condvar) = &*self.queue;
        let mut queue = lock.lock().unwrap_or_else(|error| error.into_inner());
        queue.language_override = language;
        queue.probe = true;
        condvar.notify_one();
    }

    pub fn snapshot(&self) -> SpellcheckSnapshot {
        let shared = self
            .shared
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        SpellcheckSnapshot {
            status: shared.status.clone(),
            result: shared.result.clone(),
            available_languages: shared.available_languages.clone(),
        }
    }
}

impl Drop for SpellcheckController {
    fn drop(&mut self) {
        let (lock, condvar) = &*self.queue;
        {
            let mut queue = lock.lock().unwrap_or_else(|error| error.into_inner());
            queue.shutdown = true;
            condvar.notify_one();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Active {
    id: u64,
    text: String,
}

fn run_worker(
    shared: Arc<Mutex<Shared>>,
    queue: Arc<(Mutex<Queue>, Condvar)>,
    wake: Arc<dyn Fn() + Send + Sync>,
) {
    let mut platform: Option<platform::Platform> = None;
    let mut platform_failed = false;
    let mut last_active: Option<Active> = None;
    let mut last_languages: Option<Vec<String>> = None;
    let mut last_warning: Option<String> = None;
    loop {
        let (check, clear, probe, shutdown, language_override) = {
            let (lock, condvar) = &*queue;
            let mut queue = lock.lock().unwrap_or_else(|error| error.into_inner());
            while queue.check.is_none() && !queue.clear && !queue.probe && !queue.shutdown {
                queue = condvar
                    .wait(queue)
                    .unwrap_or_else(|error| error.into_inner());
            }
            (
                queue.check.take(),
                std::mem::take(&mut queue.clear),
                std::mem::take(&mut queue.probe),
                queue.shutdown,
                queue.language_override.clone(),
            )
        };
        if shutdown {
            break;
        }
        if clear {
            last_active = None;
            last_languages = None;
            if update_result(&shared, None) {
                wake();
            }
        }
        let need_platform =
            check.is_some() || probe || (last_languages.is_none() && last_active.is_some());
        if !need_platform {
            continue;
        }
        if platform.is_none() && !platform_failed {
            match platform::Platform::new() {
                Ok(initialized) => platform = Some(initialized),
                Err(error) => {
                    eprintln!("mmzero spellcheck warning: {error}");
                    platform_failed = true;
                    if update_status(&shared, SpellcheckStatus::Unavailable) {
                        wake();
                    }
                }
            }
        }
        let Some(platform) = platform.as_mut() else {
            if let Some((id, _)) = check {
                last_active = Some(Active {
                    id,
                    text: String::new(),
                });
            }
            continue;
        };
        let mut available = platform.available_languages().to_vec();
        available.sort_by_key(|language| normalize_language(language));
        available.dedup();
        if update_available_languages(&shared, available) {
            wake();
        }
        let mut languages = match language_override.as_deref() {
            Some(language) if !language.trim().is_empty() => vec![language.trim().to_owned()],
            _ => platform.current_languages(),
        };
        if languages.is_empty() {
            languages.push("en-US".to_owned());
        }
        let languages_changed = last_languages.as_ref() != Some(&languages);
        let resolution = resolve_languages(&languages, platform.available_languages());
        let status = match &resolution {
            Some((_, resolved)) => {
                let _ = resolved;
                SpellcheckStatus::Ready
            }
            None => SpellcheckStatus::MissingDictionary {
                language: languages.first().cloned().unwrap_or_default(),
            },
        };
        if update_status(&shared, status) {
            wake();
        }
        last_languages = Some(languages);
        if let Some((id, text)) = check {
            last_active = Some(Active { id, text });
            if let Some(active) = last_active.as_ref() {
                check_and_publish(
                    platform,
                    active,
                    resolution.as_ref(),
                    &shared,
                    &wake,
                    &mut last_warning,
                );
            }
        } else if probe
            && languages_changed
            && let Some(active) = last_active.as_ref()
        {
            check_and_publish(
                platform,
                active,
                resolution.as_ref(),
                &shared,
                &wake,
                &mut last_warning,
            );
        }
    }
}

fn check_and_publish(
    platform: &mut platform::Platform,
    active: &Active,
    resolution: Option<&(String, String)>,
    shared: &Arc<Mutex<Shared>>,
    wake: &Arc<dyn Fn() + Send + Sync>,
    last_warning: &mut Option<String>,
) {
    let Some((requested, resolved)) = resolution else {
        if update_result(
            shared,
            Some(Arc::new(CheckResult {
                id: active.id,
                ranges: Vec::new(),
            })),
        ) {
            wake();
        }
        return;
    };
    let words = extract_words(&active.text);
    if words.is_empty() {
        if update_result(
            shared,
            Some(Arc::new(CheckResult {
                id: active.id,
                ranges: Vec::new(),
            })),
        ) {
            wake();
        }
        return;
    }
    let texts: Vec<&str> = words.iter().map(|word| word.text(&active.text)).collect();
    match platform.check(resolved, &texts) {
        Ok(misspelled) => {
            let ranges = words
                .iter()
                .zip(misspelled)
                .filter(|(_, bad)| *bad)
                .map(|(word, _)| word.start..word.end)
                .collect();
            if update_result(
                shared,
                Some(Arc::new(CheckResult {
                    id: active.id,
                    ranges,
                })),
            ) {
                wake();
            }
        }
        Err(platform::CheckFailure::MissingDictionary) => {
            if update_status(
                shared,
                SpellcheckStatus::MissingDictionary {
                    language: requested.clone(),
                },
            ) {
                wake();
            }
            if update_result(
                shared,
                Some(Arc::new(CheckResult {
                    id: active.id,
                    ranges: Vec::new(),
                })),
            ) {
                wake();
            }
        }
        Err(platform::CheckFailure::Other(error)) => {
            if last_warning.as_deref() != Some(error.as_str()) {
                eprintln!("mmzero spellcheck warning: {error}");
                *last_warning = Some(error);
            }
            if update_result(
                shared,
                Some(Arc::new(CheckResult {
                    id: active.id,
                    ranges: Vec::new(),
                })),
            ) {
                wake();
            }
        }
    }
}

fn update_status(shared: &Arc<Mutex<Shared>>, status: SpellcheckStatus) -> bool {
    let mut shared = shared.lock().unwrap_or_else(|error| error.into_inner());
    if shared.status == status {
        return false;
    }
    shared.status = status;
    true
}

fn update_available_languages(shared: &Arc<Mutex<Shared>>, languages: Vec<String>) -> bool {
    let mut shared = shared.lock().unwrap_or_else(|error| error.into_inner());
    if shared.available_languages.as_slice() == languages.as_slice() {
        return false;
    }
    shared.available_languages = Arc::new(languages);
    true
}

fn update_result(shared: &Arc<Mutex<Shared>>, result: Option<Arc<CheckResult>>) -> bool {
    let mut shared = shared.lock().unwrap_or_else(|error| error.into_inner());
    let unchanged = match (shared.result.as_ref(), result.as_ref()) {
        (None, None) => true,
        (Some(old), Some(new)) => old.id == new.id && old.ranges == new.ranges,
        _ => false,
    };
    if unchanged {
        return false;
    }
    shared.result = result;
    true
}

fn resolve_languages(candidates: &[String], available: &[String]) -> Option<(String, String)> {
    for requested in candidates {
        if let Some(resolved) = resolve_requested_language(requested, available) {
            return Some((requested.clone(), resolved));
        }
    }
    None
}

fn resolve_requested_language(requested: &str, available: &[String]) -> Option<String> {
    let normalized = normalize_language(requested);
    if normalized.is_empty() {
        return None;
    }
    if let Some(found) = available
        .iter()
        .find(|tag| normalize_language(tag) == normalized)
    {
        return Some(found.clone());
    }
    let base = normalized.split('-').next().unwrap_or_default();
    if base.is_empty() {
        return None;
    }
    if base == "en"
        && let Some(found) = available
            .iter()
            .find(|tag| normalize_language(tag) == "en-us")
    {
        return Some(found.clone());
    }
    available
        .iter()
        .find(|tag| normalize_language(tag).split('-').next() == Some(base))
        .cloned()
}

fn normalize_language(tag: &str) -> String {
    tag.trim().replace('_', "-").to_ascii_lowercase()
}

pub(super) fn language_from_locale(locale: &str) -> Option<String> {
    let trimmed = locale.trim();
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed.split('.').next().unwrap_or(trimmed);
    let base = base.split('@').next().unwrap_or(base);
    if base.is_empty() || base.eq_ignore_ascii_case("C") || base.eq_ignore_ascii_case("POSIX") {
        return None;
    }
    let normalized = base.replace('_', "-").to_ascii_lowercase();
    if !normalized
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '-')
    {
        return None;
    }
    let mut parts = normalized.split('-');
    let language = parts.next().unwrap_or_default();
    let mut result = language.to_owned();
    for part in parts {
        result.push('-');
        if part.len() == 2 {
            result.push_str(&part.to_ascii_uppercase());
        } else {
            result.push_str(part);
        }
    }
    Some(result)
}

pub(super) fn locale_languages() -> Vec<String> {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(value) = std::env::var_os(key)
            && let Some(value) = value.to_str()
            && let Some(language) = language_from_locale(value)
        {
            return vec![language];
        }
    }
    Vec::new()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub start: usize,
    pub end: usize,
    pub byte_start: usize,
    pub byte_end: usize,
}

impl Word {
    fn text<'a>(&self, text: &'a str) -> &'a str {
        &text[self.byte_start..self.byte_end]
    }
}

pub fn extract_words(text: &str) -> Vec<Word> {
    let text = truncate_to_char_boundary(text, MAX_CHECK_BYTES);
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let len = chars.len();
    let mut words = Vec::new();
    let mut index = 0;
    let mut fence: Option<(char, usize)> = None;
    while index < len && words.len() < MAX_WORDS {
        let line_start = index == 0 || chars[index - 1].1 == '\n';
        if line_start {
            let line_end = line_end(&chars, index);
            let mut cursor = index;
            while cursor < line_end && matches!(chars[cursor].1, ' ' | '\t' | '\r') {
                cursor += 1;
            }
            if cursor < line_end && matches!(chars[cursor].1, '`' | '~') {
                let mark = chars[cursor].1;
                let run_start = cursor;
                while cursor < line_end && chars[cursor].1 == mark {
                    cursor += 1;
                }
                let run_len = cursor - run_start;
                if run_len >= 3 {
                    let rest_is_blank = chars[cursor..line_end]
                        .iter()
                        .all(|(_, character)| character.is_whitespace() || *character == '\r');
                    match fence {
                        Some((open_mark, open_len)) => {
                            if open_mark == mark && run_len >= open_len && rest_is_blank {
                                fence = None;
                            }
                            index = next_line_start(len, line_end);
                            continue;
                        }
                        None => {
                            fence = Some((mark, run_len));
                            index = next_line_start(len, line_end);
                            continue;
                        }
                    }
                }
            }
        }
        if fence.is_some() {
            let end = line_end(&chars, index);
            index = next_line_start(len, end);
            continue;
        }
        let character = chars[index].1;
        if character == '`' {
            let run_start = index;
            let mut cursor = index;
            while cursor < len && chars[cursor].1 == '`' {
                cursor += 1;
            }
            let run_len = cursor - run_start;
            if let Some(close) = find_backtick_run(&chars, cursor, run_len) {
                index = close + run_len;
            } else {
                index = cursor;
            }
            continue;
        }
        if is_url_start(&chars, index) {
            index = skip_url(&chars, index);
            continue;
        }
        if character == '@' && is_mention_boundary(&chars, index) {
            let mut cursor = index + 1;
            while cursor < len && is_mention_char(chars[cursor].1) {
                cursor += 1;
            }
            index = if cursor > index + 1 {
                cursor
            } else {
                index + 1
            };
            continue;
        }
        if character == ':'
            && let Some(end) = shortcode_end(&chars, index)
        {
            index = end;
            continue;
        }
        if character.is_alphabetic() {
            let start = index;
            let mut cursor = index;
            while cursor < len {
                let current = chars[cursor].1;
                let next_is_letter = chars
                    .get(cursor + 1)
                    .is_some_and(|(_, next)| next.is_alphanumeric());
                if current.is_alphanumeric()
                    || current == '_'
                    || ((current == '\'' || current == '’') && next_is_letter)
                {
                    cursor += 1;
                } else {
                    break;
                }
            }
            let has_digit_or_underscore = chars[start..cursor]
                .iter()
                .any(|(_, current)| current.is_numeric() || *current == '_');
            let char_len = cursor - start;
            if !has_digit_or_underscore && char_len <= MAX_WORD_CHARS {
                let byte_start = chars[start].0;
                let byte_end = chars.get(cursor).map_or(text.len(), |(byte, _)| *byte);
                words.push(Word {
                    start,
                    end: cursor,
                    byte_start,
                    byte_end,
                });
            }
            index = cursor;
            continue;
        }
        index += 1;
    }
    words
}

fn truncate_to_char_boundary(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn line_end(chars: &[(usize, char)], from: usize) -> usize {
    chars[from..]
        .iter()
        .position(|(_, character)| *character == '\n')
        .map_or(chars.len(), |offset| from + offset)
}

fn next_line_start(len: usize, end: usize) -> usize {
    if end < len { end + 1 } else { end }
}

fn find_backtick_run(chars: &[(usize, char)], from: usize, run_len: usize) -> Option<usize> {
    let mut index = from;
    while index < chars.len() {
        if chars[index].1 == '\n' {
            return None;
        }
        if chars[index].1 == '`' {
            let start = index;
            while index < chars.len() && chars[index].1 == '`' {
                index += 1;
            }
            if index - start == run_len {
                return Some(start);
            }
        } else {
            index += 1;
        }
    }
    None
}

fn starts_with_ignore_ascii_case(chars: &[(usize, char)], from: usize, needle: &str) -> bool {
    for (index, expected) in (from..).zip(needle.chars()) {
        let Some((_, current)) = chars.get(index) else {
            return false;
        };
        if !current.eq_ignore_ascii_case(&expected) {
            return false;
        }
    }
    true
}

fn is_url_start(chars: &[(usize, char)], index: usize) -> bool {
    if index > 0 {
        let previous = chars[index - 1].1;
        if previous.is_alphanumeric() || matches!(previous, '_' | '@') {
            return false;
        }
    }
    starts_with_ignore_ascii_case(chars, index, "http://")
        || starts_with_ignore_ascii_case(chars, index, "https://")
        || starts_with_ignore_ascii_case(chars, index, "www.")
}

fn skip_url(chars: &[(usize, char)], from: usize) -> usize {
    let mut index = from;
    while index < chars.len() {
        let character = chars[index].1;
        if character.is_whitespace()
            || matches!(
                character,
                '<' | '>' | '"' | '\'' | ',' | ';' | ')' | ']' | '}'
            )
        {
            break;
        }
        index += 1;
    }
    index
}

fn is_mention_boundary(chars: &[(usize, char)], index: usize) -> bool {
    index == 0
        || !(chars[index - 1].1.is_alphanumeric()
            || matches!(chars[index - 1].1, '_' | '@' | '.' | '-'))
}

fn is_mention_char(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '-' | '.')
}

fn shortcode_end(chars: &[(usize, char)], index: usize) -> Option<usize> {
    let mut cursor = index + 1;
    if cursor >= chars.len() || !chars[cursor].1.is_ascii_alphanumeric() {
        return None;
    }
    while cursor < chars.len()
        && (chars[cursor].1.is_ascii_alphanumeric() || matches!(chars[cursor].1, '_' | '+' | '-'))
    {
        cursor += 1;
    }
    (cursor < chars.len() && chars[cursor].1 == ':').then_some(cursor + 1)
}

#[cfg(test)]
mod tests {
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
}
