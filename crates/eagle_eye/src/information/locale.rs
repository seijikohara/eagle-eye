//! The language settings of the user.

use jiff::tz::{TimeZone, reset_system_time_zone_cache};
use objc2_core_foundation::{
    CFArray, CFLocale, CFRetained, CFString, kCFLocaleCountryCode, kCFLocaleIdentifier,
};

/// The language of the app. The names of languages and regions use it.
const APP_LOCALE: &str = "en_US";

/// The language settings of the user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Locale {
    /// The preferred language, such as "English (United States)".
    pub language: Option<String>,
    /// The region, such as "United States".
    pub region: Option<String>,
    /// The time zone, such as "America/Los_Angeles".
    pub time_zone: Option<String>,
}

/// Returns the language settings of the user.
pub fn read() -> Locale {
    let names = CFLocale::new(None, Some(&CFString::from_static_str(APP_LOCALE)));
    let names = names.as_deref();
    // Jiff keeps the time zone for some minutes, but the user can change it
    // while the window is open.
    reset_system_time_zone_cache();
    Locale {
        language: names.and_then(language),
        region: names.and_then(region),
        time_zone: TimeZone::system().iana_name().map(str::to_owned),
    }
}

fn language(names: &CFLocale) -> Option<String> {
    // The current locale combines the language of the app with the region of
    // the user, so it does not contain the preferred language.
    let languages = CFLocale::preferred_languages()?;
    // SAFETY: CoreFoundation documents that the array contains strings.
    let languages: CFRetained<CFArray<CFString>> = unsafe { CFRetained::cast_unchecked(languages) };
    let language = languages.get(0)?;
    // SAFETY: The constant exists in every version of macOS.
    let key = unsafe { kCFLocaleIdentifier };
    let name = names.display_name_for_property_value(key, Some(&language))?;
    Some(name.to_string())
}

fn region(names: &CFLocale) -> Option<String> {
    // SAFETY: The constant exists in every version of macOS.
    let key = unsafe { kCFLocaleCountryCode };
    let code = CFLocale::current()?.value(key)?;
    let code = code.downcast::<CFString>().ok()?;
    let name = names.display_name_for_property_value(key, Some(&code))?;
    Some(name.to_string())
}
