use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};

use libloading::Library;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::xkb;
use x11rb::protocol::xproto::{self, AtomEnum, ConnectionExt as _};
use x11rb::rust_connection::RustConnection;

use super::locale_languages;

pub(super) enum CheckFailure {
    MissingDictionary,
    Other(String),
}

pub(super) struct Platform {
    enchant: Enchant,
    language: LanguageSource,
}

impl Platform {
    pub(super) fn new() -> Result<Self, String> {
        let enchant = Enchant::new()?;
        let language = LanguageSource::new();
        Ok(Self { enchant, language })
    }

    pub(super) fn available_languages(&self) -> &[String] {
        &self.enchant.available
    }

    pub(super) fn current_languages(&mut self) -> Vec<String> {
        self.language.current_languages()
    }

    pub(super) fn check(
        &mut self,
        language: &str,
        words: &[&str],
    ) -> Result<Vec<bool>, CheckFailure> {
        self.enchant.check(language, words)
    }
}

struct Enchant {
    _library: Library,
    broker: *mut c_void,
    available: Vec<String>,
    dictionaries: HashMap<String, *mut c_void>,
    request_dict: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    free_dict: unsafe extern "C" fn(*mut c_void, *mut c_void),
    free_broker: unsafe extern "C" fn(*mut c_void),
    dict_check: unsafe extern "C" fn(*mut c_void, *const c_char, isize) -> c_int,
}

type BrokerInit = unsafe extern "C" fn() -> *mut c_void;
type RequestDict = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
type FreeDict = unsafe extern "C" fn(*mut c_void, *mut c_void);
type FreeBroker = unsafe extern "C" fn(*mut c_void);
type DictCheck = unsafe extern "C" fn(*mut c_void, *const c_char, isize) -> c_int;
type ListDictsCallback =
    unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char, *mut c_void);
type ListDicts = unsafe extern "C" fn(*mut c_void, ListDictsCallback, *mut c_void);

impl Enchant {
    fn new() -> Result<Self, String> {
        let mut last_error = String::new();
        let mut library = None;
        for name in ["libenchant-2.so.2", "libenchant-2.so"] {
            // SAFETY: loading a system Enchant shared library by name; symbols are validated below.
            match unsafe { Library::new(name) } {
                Ok(loaded) => {
                    library = Some(loaded);
                    break;
                }
                Err(error) => last_error = error.to_string(),
            }
        }
        let library =
            library.ok_or_else(|| format!("failed to load libenchant-2: {last_error}"))?;

        let broker_init: BrokerInit = load_symbol(&library, b"enchant_broker_init\0")?;
        let broker_free: FreeBroker = load_symbol(&library, b"enchant_broker_free\0")?;
        let request_dict: RequestDict = load_symbol(&library, b"enchant_broker_request_dict\0")?;
        let free_dict: FreeDict = load_symbol(&library, b"enchant_broker_free_dict\0")?;
        let list_dicts: ListDicts = load_symbol(&library, b"enchant_broker_list_dicts\0")?;
        let dict_check: DictCheck = load_symbol(&library, b"enchant_dict_check\0")?;

        // SAFETY: broker_init is a valid Enchant function pointer; it has no preconditions.
        let broker = unsafe { broker_init() };
        if broker.is_null() {
            return Err("Enchant failed to create a broker".to_owned());
        }

        let mut available = Vec::new();
        // SAFETY: broker is valid; callback writes only to the valid Vec pointer passed as user_data.
        unsafe {
            list_dicts(
                broker,
                collect_dict,
                &mut available as *mut Vec<String> as *mut c_void,
            );
        }
        available.sort();
        available.dedup();

        Ok(Self {
            _library: library,
            broker,
            available,
            dictionaries: HashMap::new(),
            request_dict,
            free_dict,
            free_broker: broker_free,
            dict_check,
        })
    }

    fn check(&mut self, language: &str, words: &[&str]) -> Result<Vec<bool>, CheckFailure> {
        let dictionary = self.dictionary(language)?;
        let mut misspelled = Vec::with_capacity(words.len());
        for word in words {
            let Ok(c_word) = CString::new(*word) else {
                misspelled.push(false);
                continue;
            };
            // SAFETY: dictionary is a valid Enchant dictionary; c_word is NUL-terminated and its
            // byte length is passed as required.
            let code = unsafe {
                (self.dict_check)(
                    dictionary,
                    c_word.as_ptr(),
                    c_word.as_bytes().len() as isize,
                )
            };
            misspelled.push(code > 0);
        }
        Ok(misspelled)
    }

    fn dictionary(&mut self, language: &str) -> Result<*mut c_void, CheckFailure> {
        if let Some(dictionary) = self.dictionaries.get(language) {
            return Ok(*dictionary);
        }
        let c_language = CString::new(language)
            .map_err(|_| CheckFailure::Other("invalid language tag".to_owned()))?;
        let request_dict = self.request_dict;
        // SAFETY: broker is valid and c_language is NUL-terminated.
        let dictionary = unsafe { request_dict(self.broker, c_language.as_ptr()) };
        if dictionary.is_null() {
            return Err(CheckFailure::MissingDictionary);
        }
        if self.dictionaries.len() >= 4
            && let Some(oldest) = self.dictionaries.keys().next().cloned()
            && let Some(old) = self.dictionaries.remove(&oldest)
        {
            // SAFETY: old was returned by request_dict and is removed from the cache.
            unsafe { (self.free_dict)(self.broker, old) };
        }
        self.dictionaries.insert(language.to_owned(), dictionary);
        Ok(dictionary)
    }
}

impl Drop for Enchant {
    fn drop(&mut self) {
        for (_, dictionary) in self.dictionaries.drain() {
            // SAFETY: dictionary was returned by request_dict and is freed exactly once.
            unsafe { (self.free_dict)(self.broker, dictionary) };
        }
        // SAFETY: broker was returned by broker_init and is freed exactly once.
        unsafe { (self.free_broker)(self.broker) };
    }
}

fn load_symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, String> {
    // SAFETY: the requested symbol type matches the Enchant 2 C API declared in enchant.h.
    let symbol = unsafe { library.get::<T>(name) }
        .map_err(|error| format!("failed to load {}: {error}", String::from_utf8_lossy(name)))?;
    Ok(*symbol)
}

unsafe extern "C" fn collect_dict(
    language: *const c_char,
    _provider_name: *const c_char,
    _provider_description: *const c_char,
    _provider_file: *const c_char,
    user_data: *mut c_void,
) {
    if language.is_null() || user_data.is_null() {
        return;
    }
    // SAFETY: libenchant passes a NUL-terminated C string; user_data points to a live Vec.
    let language = unsafe { CStr::from_ptr(language) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: user_data was created from a valid &mut Vec<String> in Enchant::new.
    let list = unsafe { &mut *(user_data as *mut Vec<String>) };
    list.push(language);
}

struct LanguageSource {
    x11: Option<X11>,
    fallback: Vec<String>,
}

impl LanguageSource {
    fn new() -> Self {
        let mut fallback = locale_languages();
        if fallback.is_empty() {
            fallback.push("en-US".to_owned());
        }
        let x11 = if wayland_session() {
            None
        } else {
            X11::connect()
        };
        Self { x11, fallback }
    }

    fn current_languages(&mut self) -> Vec<String> {
        if let Some(x11) = self.x11.as_mut()
            && let Some(languages) = x11.current_languages()
            && !languages.is_empty()
        {
            return languages;
        }
        self.fallback.clone()
    }
}

fn wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
        || std::env::var("XDG_SESSION_TYPE")
            .is_ok_and(|value| value.eq_ignore_ascii_case("wayland"))
}

struct X11 {
    connection: RustConnection,
    layouts: Vec<(String, String)>,
}

impl X11 {
    fn connect() -> Option<Self> {
        if std::env::var_os("DISPLAY").is_none_or(|value| value.is_empty()) {
            return None;
        }
        let (connection, screen) = x11rb::connect(None).ok()?;
        connection
            .extension_information(xkb::X11_EXTENSION_NAME)
            .ok()
            .flatten()?;
        let root = connection.setup().roots.get(screen)?.root;
        let atom = connection
            .intern_atom(false, b"_XKB_RULES_NAMES")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let reply = connection
            .get_property(
                false,
                root,
                atom,
                xproto::Atom::from(AtomEnum::STRING),
                0,
                1024,
            )
            .ok()?
            .reply()
            .ok()?;
        let layouts = parse_rules_names(&reply.value)?;
        Some(Self {
            connection,
            layouts,
        })
    }

    fn current_languages(&mut self) -> Option<Vec<String>> {
        let state = xkb::get_state(&self.connection, u16::from(xkb::ID::USE_CORE_KBD))
            .ok()?
            .reply()
            .ok()?;
        let group = usize::from(u8::from(state.group));
        let (layout, _) = self.layouts.get(group)?;
        let language = layout_to_language(layout)?;
        Some(vec![language.to_owned()])
    }
}

fn parse_rules_names(value: &[u8]) -> Option<Vec<(String, String)>> {
    let fields: Vec<&[u8]> = value.split(|byte| *byte == 0).collect();
    if fields.len() < 3 {
        return None;
    }
    let layouts: Vec<String> = String::from_utf8_lossy(fields[2])
        .split(',')
        .map(|item| item.trim().to_owned())
        .collect();
    if layouts.is_empty() {
        return None;
    }
    let variants: Vec<String> = fields
        .get(3)
        .map(|field| {
            String::from_utf8_lossy(field)
                .split(',')
                .map(|item| item.trim().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let pairs = layouts
        .into_iter()
        .enumerate()
        .map(|(index, layout)| {
            let variant = variants.get(index).cloned().unwrap_or_default();
            (layout, variant)
        })
        .collect();
    Some(pairs)
}

fn layout_to_language(layout: &str) -> Option<&'static str> {
    let layout = layout.trim().to_ascii_lowercase();
    match layout.as_str() {
        "us" => Some("en-US"),
        "gb" => Some("en-GB"),
        "ru" => Some("ru-RU"),
        "de" => Some("de-DE"),
        "fr" => Some("fr-FR"),
        "es" => Some("es-ES"),
        "it" => Some("it-IT"),
        "pt" => Some("pt-PT"),
        "br" => Some("pt-BR"),
        "pl" => Some("pl-PL"),
        "cz" | "cs" => Some("cs-CZ"),
        "sk" => Some("sk-SK"),
        "ua" | "uk" => Some("uk-UA"),
        "by" | "be" => Some("be-BY"),
        "bg" => Some("bg-BG"),
        "rs" | "sr" => Some("sr-RS"),
        "hr" => Some("hr-HR"),
        "si" | "sl" => Some("sl-SI"),
        "ro" => Some("ro-RO"),
        "hu" => Some("hu-HU"),
        "gr" | "el" => Some("el-GR"),
        "tr" => Some("tr-TR"),
        "se" | "sv" => Some("sv-SE"),
        "no" | "nb" => Some("nb-NO"),
        "nn" => Some("nn-NO"),
        "dk" | "da" => Some("da-DK"),
        "fi" => Some("fi-FI"),
        "is" => Some("is-IS"),
        "nl" => Some("nl-NL"),
        "ee" | "et" => Some("et-EE"),
        "lv" => Some("lv-LV"),
        "lt" => Some("lt-LT"),
        "ge" | "ka" => Some("ka-GE"),
        "am" | "hy" => Some("hy-AM"),
        "az" => Some("az-AZ"),
        "kz" | "kk" => Some("kk-KZ"),
        "uz" => Some("uz-UZ"),
        "kg" | "ky" => Some("ky-KG"),
        "tj" | "tg" => Some("tg-TJ"),
        "mn" => Some("mn-MN"),
        "il" | "he" => Some("he-IL"),
        "ara" | "ar" => Some("ar-SA"),
        "ir" | "fa" => Some("fa-IR"),
        "in" | "hi" => Some("hi-IN"),
        "bd" | "bn" => Some("bn-BD"),
        "ta" => Some("ta-IN"),
        "te" => Some("te-IN"),
        "th" => Some("th-TH"),
        "vn" | "vi" => Some("vi-VN"),
        "id" => Some("id-ID"),
        "my" | "ms" => Some("ms-MY"),
        "jp" | "ja" => Some("ja-JP"),
        "kr" | "ko" => Some("ko-KR"),
        "cn" | "zh" => Some("zh-CN"),
        "tw" => Some("zh-TW"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xkb_rules_names() {
        let value = b"evdev\0pc105\0us,ru\0,\0\0";
        let parsed = parse_rules_names(value).unwrap();
        assert_eq!(
            parsed,
            vec![
                ("us".to_owned(), String::new()),
                ("ru".to_owned(), String::new())
            ]
        );
        assert_eq!(layout_to_language("us"), Some("en-US"));
        assert_eq!(layout_to_language("ru"), Some("ru-RU"));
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
}
