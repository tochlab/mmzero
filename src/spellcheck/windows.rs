use windows::Win32::Globalization::{
    GetUserDefaultLocaleName, ISpellChecker, ISpellCheckerFactory, LCIDToLocaleName,
    SpellCheckerFactory,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{HSTRING, PWSTR};

use super::{language_from_locale, locale_languages};

pub(super) enum CheckFailure {
    MissingDictionary,
    Other(String),
}

pub(super) struct Platform {
    factory: Option<ISpellCheckerFactory>,
    available: Vec<String>,
    checkers: Vec<(String, ISpellChecker)>,
    _com: ComGuard,
}

struct ComGuard;

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: CoUninitialize matches the successful CoInitializeEx in Platform::new and runs
        // after the COM interface fields, which are declared before this guard.
        unsafe { CoUninitialize() };
    }
}

impl Platform {
    pub(super) fn new() -> Result<Self, String> {
        // SAFETY: this worker thread initializes COM once for its lifetime.
        let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if initialized.is_err() {
            return Err(format!(
                "failed to initialize COM for spell checking: {}",
                initialized.message()
            ));
        }
        let com = ComGuard;
        // SAFETY: SpellCheckerFactory is a registered in-process COM class.
        let factory: ISpellCheckerFactory =
            unsafe { CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }
                .map_err(|error| format!("Windows spell checker is unavailable: {error}"))?;
        let available = supported_languages(&factory)?;
        Ok(Self {
            factory: Some(factory),
            available,
            checkers: Vec::new(),
            _com: com,
        })
    }

    pub(super) fn available_languages(&self) -> &[String] {
        &self.available
    }

    pub(super) fn current_languages(&mut self) -> Vec<String> {
        current_input_languages()
    }

    pub(super) fn check(
        &mut self,
        language: &str,
        words: &[&str],
    ) -> Result<Vec<bool>, CheckFailure> {
        if !self.checkers.iter().any(|(tag, _)| tag == language) {
            let Some(factory) = self.factory.as_ref() else {
                return Err(CheckFailure::Other(
                    "spell checker factory is missing".to_owned(),
                ));
            };
            let tag = HSTRING::from(language);
            // SAFETY: factory is a valid COM interface; tag is a valid language identifier.
            let checker = unsafe { factory.CreateSpellChecker(&tag) }
                .map_err(|_| CheckFailure::MissingDictionary)?;
            if self.checkers.len() >= 4 {
                self.checkers.remove(0);
            }
            self.checkers.push((language.to_owned(), checker));
        }
        let checker = &self
            .checkers
            .iter()
            .find(|(tag, _)| tag == language)
            .expect("checker was inserted above")
            .1;
        let mut misspelled = Vec::with_capacity(words.len());
        for word in words {
            let text = HSTRING::from(*word);
            // SAFETY: checker is a valid spell checker; text is a valid string.
            let errors = unsafe { checker.Check(&text) }
                .map_err(|error| CheckFailure::Other(format!("spell check failed: {error}")))?;
            let mut spelling_error = None;
            // SAFETY: errors is a valid enumeration; spelling_error is a valid out pointer.
            let status = unsafe { errors.Next(&mut spelling_error) };
            if status.0 < 0 {
                return Err(CheckFailure::Other(format!(
                    "spell check enumeration failed: 0x{:08x}",
                    status.0
                )));
            }
            misspelled.push(status.0 == 0);
        }
        Ok(misspelled)
    }
}

fn supported_languages(factory: &ISpellCheckerFactory) -> Result<Vec<String>, String> {
    // SAFETY: factory is a valid COM interface.
    let enumerator = unsafe { factory.SupportedLanguages() }
        .map_err(|error| format!("failed to list Windows spell checking languages: {error}"))?;
    let mut languages = Vec::new();
    loop {
        let mut item = [PWSTR::null()];
        let mut fetched = 0u32;
        // SAFETY: item and fetched are valid out parameters for IEnumString::Next.
        let status = unsafe { enumerator.Next(&mut item, Some(&mut fetched)) };
        if status.0 < 0 || fetched == 0 {
            break;
        }
        let value = &item[0];
        if !value.is_null() {
            // SAFETY: IEnumString::Next returned a CoTaskMem-allocated NUL-terminated string.
            let text = unsafe { value.to_string() }.unwrap_or_default();
            // SAFETY: value was allocated by the COM enumerator and is freed once.
            unsafe { CoTaskMemFree(Some(value.0.cast())) };
            if !text.is_empty() {
                languages.push(text);
            }
        }
    }
    languages.sort();
    languages.dedup();
    Ok(languages)
}

fn current_input_languages() -> Vec<String> {
    // SAFETY: the window/thread query functions have no invalid-pointer requirements here.
    let thread_id = unsafe {
        let window = GetForegroundWindow();
        if window.0.is_null() {
            0
        } else {
            GetWindowThreadProcessId(window, None)
        }
    };
    // SAFETY: GetKeyboardLayout accepts any thread id or zero for the calling thread.
    let layout = unsafe { GetKeyboardLayout(thread_id) };
    let language_id = (layout.0 as usize & 0xFFFF) as u32;
    let mut buffer = [0u16; 85];
    // SAFETY: buffer is a valid writable UTF-16 buffer with its size passed by windows-rs.
    let length = unsafe { LCIDToLocaleName(language_id, Some(&mut buffer), 0) };
    if length > 1 {
        let tag = String::from_utf16_lossy(&buffer[..length as usize - 1]);
        if let Some(language) = language_from_locale(&tag) {
            return vec![language];
        }
    }
    // SAFETY: buffer is a valid writable UTF-16 buffer.
    let length = unsafe { GetUserDefaultLocaleName(&mut buffer) };
    if length > 1 {
        let tag = String::from_utf16_lossy(&buffer[..length as usize - 1]);
        if let Some(language) = language_from_locale(&tag) {
            return vec![language];
        }
    }
    let fallback = locale_languages();
    if fallback.is_empty() {
        vec!["en-US".to_owned()]
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_names_become_language_tags() {
        assert_eq!(language_from_locale("en-US").as_deref(), Some("en-US"));
        assert_eq!(language_from_locale("ru-RU").as_deref(), Some("ru-RU"));
    }
}
