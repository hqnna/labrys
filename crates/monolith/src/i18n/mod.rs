//! Localization with Project Fluent through `i18n-embed`.
//!
//! Translations live in the top-level `locales/<code>/monolith.ftl` files, embedded at build time.
//! `locales/en-US/monolith.ftl` holds every message (English is never written in Rust), and the
//! [`fl!`] macro checks message IDs and arguments against it at compile time:
//! `fl!("app-library-title")`, `fl!("app-library-search-instances-placeholder", count = n)`.
//! Message IDs are the original's (`app.library.title` → `app-library-title`); messages only
//! Monolith has start with `monolith-`. A locale folder needs no Rust changes: the Language page
//! lists every folder found, and missing messages fall back to en-US.
//!
//! The active locale is process-global (read while rendering, without a context); [`set_locale`]
//! swaps it and redraws every window.

/// Looks up a message: `fl!("id")` or `fl!("id", name = value, ...)`. Returns a `String`.
macro_rules! fl {
    ($id:literal $(,)?) => {{
        i18n_embed_fl::fl!($crate::i18n::LANGUAGE_LOADER, $id)
    }};
    ($id:literal, $($args:expr),+ $(,)?) => {{
        i18n_embed_fl::fl!($crate::i18n::LANGUAGE_LOADER, $id, $($args),+)
    }};
}

mod common;
mod format;
mod rich;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use fluent_bundle::{FluentArgs, FluentValue, types::FluentNumber};
use gpui::App;
use i18n_embed::fluent::{FluentLanguageLoader, fluent_language_loader};
use i18n_embed::{LanguageLoader as _, unic_langid::LanguageIdentifier};
use parking_lot::RwLock;

pub use common::{project_type_sentence, project_type_title};
pub use format::{
    DateStyle, DurationUnit, format_bytes, format_compact, format_compact_system, format_date, format_duration_narrow, format_list,
    format_number, format_number_fixed, format_percent, relative_time,
};
pub use rich::{rich, rich_text};

#[derive(rust_embed::RustEmbed)]
#[folder = "../../locales/"]
#[include = "*.ftl"]
struct Localizations;

pub const FALLBACK: &str = "en-US";

pub static LANGUAGE_LOADER: LazyLock<FluentLanguageLoader> = LazyLock::new(|| {
    let loader = fluent_language_loader!();
    load(&loader, FALLBACK);
    loader
});

static ACTIVE: LazyLock<RwLock<Arc<str>>> = LazyLock::new(|| RwLock::new(FALLBACK.into()));

fn load(loader: &FluentLanguageLoader, code: &str) {
    let lang: LanguageIdentifier = code.parse().unwrap_or_else(|_| FALLBACK.parse().expect("en-US parses"));
    if let Err(err) = loader.load_languages(&Localizations, &[lang]) {
        tracing::warn!("Could not load the {code} translation: {err}");
    }
    configure(loader);
}

/// Bundle setup the messages rely on: no bidi isolation marks around placeables, locale-aware
/// numbers, `NUMBER(..)` (for `type: "ordinal"`) and `OFFSET($n, by: k)` (ICU's plural `offset:`).
fn configure(loader: &FluentLanguageLoader) {
    loader.set_use_isolating(false);
    loader.with_bundles_mut(|bundle| {
        bundle.set_formatter(Some(|value, _| match value {
            FluentValue::Number(n) => Some(format::format_fluent_number(n)),
            _ => None,
        }));
        let _ = bundle.add_builtins();
        let _ = bundle.add_function("OFFSET", offset);
    });
}

#[allow(clippy::unnecessary_wraps)]
fn offset<'a>(positional: &[FluentValue<'a>], named: &FluentArgs) -> FluentValue<'a> {
    let Some(FluentValue::Number(n)) = positional.first() else {
        return FluentValue::Error;
    };
    let by = match named.get("by") {
        Some(FluentValue::Number(by)) => by.value,
        _ => 0.,
    };
    FluentValue::Number(FluentNumber::new(n.value - by, n.options.clone()))
}

/// The active locale's code, e.g. `de-DE`.
pub fn current_code() -> Arc<str> {
    ACTIVE.read().clone()
}

/// Switches the active locale (codes without a folder fall back to en-US) and redraws every window.
pub fn set_locale(code: &str, cx: &mut App) {
    let code = if available().iter().any(|c| c == code) { code } else { FALLBACK };
    if &*current_code() == code {
        return;
    }
    load(&LANGUAGE_LOADER, code);
    *ACTIVE.write() = code.into();
    format::reset();
    cx.refresh_windows();
}

/// The locale folders present in `locales/`, sorted.
pub fn available() -> &'static [String] {
    static CODES: LazyLock<Vec<String>> = LazyLock::new(|| {
        let mut codes: Vec<String> = Localizations::iter()
            .filter_map(|path| path.split_once('/').map(|(code, _)| code.to_string()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        codes.sort();
        codes
    });
    &CODES
}

/// What the Language page needs from each locale's file: its message IDs and `language-name`.
struct LocaleInfo {
    ids: HashSet<String>,
    name: Option<String>,
}

fn info(code: &str) -> Option<&'static LocaleInfo> {
    static INFO: LazyLock<HashMap<String, LocaleInfo>> = LazyLock::new(|| {
        available()
            .iter()
            .filter_map(|code| {
                let file = Localizations::get(&format!("{code}/monolith.ftl"))?;
                let text = String::from_utf8_lossy(&file.data).into_owned();
                let resource = match fluent_syntax::parser::parse(text.as_str()) {
                    Ok(resource) => resource,
                    Err((resource, _)) => resource,
                };
                let mut ids = HashSet::new();
                let mut name = None;
                for entry in &resource.body {
                    let fluent_syntax::ast::Entry::Message(message) = entry else { continue };
                    let Some(value) = &message.value else { continue };
                    if message.id.name == "language-name" {
                        name = Some(
                            value
                                .elements
                                .iter()
                                .filter_map(|element| match element {
                                    fluent_syntax::ast::PatternElement::TextElement { value } => Some(*value),
                                    _ => None,
                                })
                                .collect::<String>()
                                .trim()
                                .to_string(),
                        );
                    } else {
                        ids.insert(message.id.name.to_string());
                    }
                }
                Some((code.clone(), LocaleInfo { ids, name }))
            })
            .collect()
    });
    INFO.get(code)
}

/// A locale's own name, its `language-name` message (e.g. "Deutsch (Deutschland)").
pub fn native_name(code: &str) -> String {
    info(code).and_then(|info| info.name.clone()).unwrap_or_else(|| code.to_string())
}

/// A locale's name in the active language (the original's `locale.<code>` messages), when there
/// is one.
pub fn translated_name(code: &str) -> Option<String> {
    let id = format!("locale-{code}");
    LANGUAGE_LOADER.has(&id).then(|| LANGUAGE_LOADER.get(&id))
}

/// How much of the English messages a locale translates, in percent.
pub fn coverage(code: &str) -> u8 {
    let (Some(english), Some(locale)) = (info(FALLBACK), info(code)) else { return 0 };
    let covered = english.ids.iter().filter(|id| locale.ids.contains(*id)).count();
    ((covered * 100) / english.ids.len().max(1)) as u8
}

/// A Fuse.js-style fuzzy score (0 = exact, lower is better) of `pattern` against `text`, with
/// the language search's `threshold: 0.4, distance: 100`; `None` when it doesn't match.
pub fn fuzzy_score(pattern: &str, text: &str) -> Option<f64> {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let m = pattern.len();
    if m == 0 {
        return None;
    }
    // Approximate substring matching (Sellers): `row[j]` = fewest edits for the pattern so far
    // to match a substring of `text` ending at `j`, with `start[j]` where that substring begins.
    let mut row = vec![0usize; text.len() + 1];
    let mut start: Vec<usize> = (0..=text.len()).collect();
    for (i, pc) in pattern.iter().enumerate() {
        let mut next = vec![i + 1; text.len() + 1];
        let mut next_start = vec![0usize; text.len() + 1];
        for j in 1..=text.len() {
            let sub = row[j - 1] + usize::from(text[j - 1] != *pc);
            let del = row[j] + 1;
            let ins = next[j - 1] + 1;
            let (best, from) = if sub <= del && sub <= ins {
                (sub, start[j - 1])
            } else if del <= ins {
                (del, start[j])
            } else {
                (ins, next_start[j - 1])
            };
            next[j] = best;
            next_start[j] = from;
        }
        row = next;
        start = next_start;
    }
    (0..=text.len())
        .map(|j| row[j] as f64 / m as f64 + start[j] as f64 / 100.)
        .filter(|score| *score <= 0.4)
        .min_by(|a, b| a.total_cmp(b))
}

#[cfg(test)]
mod tests;
