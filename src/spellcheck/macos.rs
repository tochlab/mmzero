use std::ffi::{CStr, c_char, c_void};

use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::NSSpellChecker;
use objc2_foundation::{NSNotFound, NSString};

use super::{language_from_locale, locale_languages};

#[allow(dead_code)]
pub(super) enum CheckFailure {
    MissingDictionary,
    Other(String),
}

pub(super) struct Platform {
    checker: Retained<NSSpellChecker>,
    available: Vec<String>,
}

impl Platform {
    pub(super) fn new() -> Result<Self, String> {
        autoreleasepool(|_| {
            if !NSSpellChecker::sharedSpellCheckerExists() {
                return Err("macOS spell checker is unavailable".to_owned());
            }
            let checker = NSSpellChecker::sharedSpellChecker();
            let available = checker
                .availableLanguages()
                .iter()
                .map(|language| language.to_string())
                .collect();
            Ok(Self { checker, available })
        })
    }

    pub(super) fn available_languages(&self) -> &[String] {
        &self.available
    }

    pub(super) fn current_languages(&mut self) -> Vec<String> {
        let mut languages = input_source_languages();
        if languages.is_empty() {
            languages = self
                .checker
                .userPreferredLanguages()
                .iter()
                .filter_map(|language| language_from_locale(&language.to_string()))
                .collect();
        }
        if languages.is_empty() {
            languages = locale_languages();
        }
        languages
    }

    pub(super) fn check(
        &mut self,
        language: &str,
        words: &[&str],
    ) -> Result<Vec<bool>, CheckFailure> {
        autoreleasepool(|_| {
            let language = (!language.is_empty()).then(|| NSString::from_str(language));
            let mut misspelled = Vec::with_capacity(words.len());
            for word in words {
                let text = NSString::from_str(word);
                let mut word_count = 0;
                // SAFETY: text and language are valid NSString objects; word_count is a valid
                // pointer. NSSpellChecker uses UTF-16 ranges and checks the whole word.
                let range = unsafe {
                    self.checker
                        .checkSpellingOfString_startingAt_language_wrap_inSpellDocumentWithTag_wordCount(
                            &text,
                            0,
                            language.as_deref(),
                            false,
                            0,
                            &mut word_count,
                        )
                };
                misspelled.push(range.location != NSNotFound as usize && range.length > 0);
            }
            Ok(misspelled)
        })
    }
}

type CFTypeRef = *const c_void;

const UTF8_ENCODING: u32 = 0x0800_0100;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCopyCurrentKeyboardInputSource() -> CFTypeRef;
    fn TISGetInputSourceProperty(source: CFTypeRef, property_key: CFTypeRef) -> CFTypeRef;
    static kTISPropertyInputSourceLanguages: CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
    fn CFStringGetLength(string: CFTypeRef) -> isize;
    fn CFStringGetCString(
        string: CFTypeRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
    fn CFRelease(value: CFTypeRef);
}

fn input_source_languages() -> Vec<String> {
    // SAFETY: TISCopyCurrentKeyboardInputSource returns a retained CFTypeRef or NULL.
    let source = unsafe { TISCopyCurrentKeyboardInputSource() };
    if source.is_null() {
        return Vec::new();
    }
    // SAFETY: kTISPropertyInputSourceLanguages is a Carbon property key and source is valid.
    let property = unsafe { TISGetInputSourceProperty(source, kTISPropertyInputSourceLanguages) };
    let mut languages = Vec::new();
    if !property.is_null() {
        // SAFETY: property is a CFArray of CFString language identifiers.
        let count = unsafe { CFArrayGetCount(property) };
        for index in 0..count.max(0) {
            // SAFETY: index is within the array returned by the property query.
            let value = unsafe { CFArrayGetValueAtIndex(property, index) };
            if value.is_null() {
                continue;
            }
            // SAFETY: value is a CFString contained in the valid property array.
            let length = unsafe { CFStringGetLength(value) };
            let capacity = (length.max(0) as usize)
                .saturating_mul(4)
                .saturating_add(16);
            let mut buffer = vec![0u8; capacity];
            // SAFETY: buffer is writable with capacity bytes; UTF8_ENCODING is valid.
            let ok = unsafe {
                CFStringGetCString(
                    value,
                    buffer.as_mut_ptr().cast(),
                    capacity as isize,
                    UTF8_ENCODING,
                )
            };
            if ok == 0 {
                continue;
            }
            // SAFETY: CFStringGetCString succeeded and NUL-terminated buffer.
            let text = unsafe { CStr::from_ptr(buffer.as_ptr().cast()) }.to_string_lossy();
            if let Some(language) = language_from_locale(&text) {
                languages.push(language);
            }
        }
    }
    // SAFETY: source was retained by TISCopyCurrentKeyboardInputSource and is released once.
    unsafe { CFRelease(source) };
    languages
}
