use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use fluent_syntax::ast;
use i18n_embed::fluent::fluent_language_loader;

use super::rich::Segment;
use super::{FALLBACK, Localizations, available, coverage, load, native_name, rich};

/// A bundle set up like [`super::configure`] (minus the locale-aware number formatter, which
/// reads the process-wide locale), with `ftl` as its only resource.
fn bundle(locale: &str, ftl: &str) -> FluentBundle<FluentResource> {
    let mut bundle = FluentBundle::new(vec![locale.parse().expect("locale parses")]);
    bundle.set_use_isolating(false);
    bundle.add_builtins().expect("builtins");
    bundle.add_function("OFFSET", super::offset).expect("OFFSET");
    bundle.add_resource(FluentResource::try_new(ftl.to_string()).expect("test FTL parses")).expect("adds");
    bundle
}

fn format(bundle: &FluentBundle<FluentResource>, id: &str, args: &[(&str, FluentValue)]) -> String {
    let mut fluent_args = FluentArgs::new();
    for (name, value) in args {
        fluent_args.set(*name, value.clone());
    }
    let pattern = bundle.get_message(id).and_then(|m| m.value()).expect("message exists");
    let mut errors = Vec::new();
    let out = bundle.format_pattern(pattern, Some(&fluent_args), &mut errors).into_owned();
    assert!(errors.is_empty(), "{id}: {errors:?}");
    out
}

fn count(bundle: &FluentBundle<FluentResource>, id: &str, n: f64) -> String {
    format(bundle, id, &[("count", n.into()), ("name", "Ann".into())])
}

// What the converter makes of `{count, plural, =0 {..} one {# ..} other {# ..}}` and of
// `{count, plural, offset:1 =0 {..} =1 {..} one {..} other {..}}`.
const EN: &str = r#"
mods =
    { $count ->
         [0] No mods
         [one] { $count } mod
        *[other] { $count } mods
    }
people =
    { $count ->
         [0] Nobody
         [1] { $name }
        *[other] { OFFSET($count, by: 1) ->
             [one] { $name } and { OFFSET($count, by: 1) } other
            *[other] { $name } and { OFFSET($count, by: 1) } others
        }
    }
place =
    { NUMBER($count, type: "ordinal") ->
         [one] { $count }st
         [two] { $count }nd
         [few] { $count }rd
        *[other] { $count }th
    }
"#;

#[test]
fn english_plurals_exact_matches_and_offset() {
    let b = bundle("en-US", EN);
    assert_eq!(count(&b, "mods", 0.), "No mods");
    assert_eq!(count(&b, "mods", 1.), "1 mod");
    assert_eq!(count(&b, "mods", 2.), "2 mods");
    assert_eq!(count(&b, "mods", 1.5), "1.5 mods");
    assert_eq!(count(&b, "people", 0.), "Nobody");
    assert_eq!(count(&b, "people", 1.), "Ann");
    assert_eq!(count(&b, "people", 2.), "Ann and 1 other");
    assert_eq!(count(&b, "people", 5.), "Ann and 4 others");
    for (n, out) in [(1., "1st"), (2., "2nd"), (3., "3rd"), (4., "4th"), (11., "11th"), (12., "12th"), (21., "21st"), (113., "113th")] {
        assert_eq!(count(&b, "place", n), out);
    }
}

#[test]
fn german_plurals() {
    let b = bundle(
        "de-DE",
        "mods =\n    { $count ->\n         [0] Keine Mods\n         [one] { $count } Mod\n        *[other] { $count } Mods\n    }\n",
    );
    assert_eq!(count(&b, "mods", 0.), "Keine Mods");
    assert_eq!(count(&b, "mods", 1.), "1 Mod");
    assert_eq!(count(&b, "mods", 21.), "21 Mods");
}

#[test]
fn russian_plurals_and_offset() {
    let b = bundle(
        "ru-RU",
        r#"
mods =
    { $count ->
         [0] Нет модов
         [one] { $count } мод
         [few] { $count } мода
         [many] { $count } модов
        *[other] { $count } мода
    }
people =
    { $count ->
         [1] { $name }
        *[other] { OFFSET($count, by: 1) ->
             [one] { $name } и ещё { OFFSET($count, by: 1) } человек
             [few] { $name } и ещё { OFFSET($count, by: 1) } человека
            *[many] { $name } и ещё { OFFSET($count, by: 1) } человек
        }
    }
"#,
    );
    assert_eq!(count(&b, "mods", 0.), "Нет модов");
    assert_eq!(count(&b, "mods", 1.), "1 мод");
    assert_eq!(count(&b, "mods", 3.), "3 мода");
    assert_eq!(count(&b, "mods", 5.), "5 модов");
    assert_eq!(count(&b, "mods", 11.), "11 модов");
    assert_eq!(count(&b, "mods", 21.), "21 мод");
    assert_eq!(count(&b, "mods", 22.), "22 мода");
    assert_eq!(count(&b, "mods", 1.5), "1.5 мода");
    assert_eq!(count(&b, "people", 1.), "Ann");
    assert_eq!(count(&b, "people", 2.), "Ann и ещё 1 человек");
    assert_eq!(count(&b, "people", 3.), "Ann и ещё 2 человека");
    assert_eq!(count(&b, "people", 6.), "Ann и ещё 5 человек");
}

#[test]
fn japanese_has_only_other() {
    let b = bundle(
        "ja-JP",
        "mods =\n    { $count ->\n         [0] MODなし\n         [one] { $count } 個 (one)\n        *[other] { $count } 個\n    }\n",
    );
    assert_eq!(count(&b, "mods", 0.), "MODなし");
    assert_eq!(count(&b, "mods", 1.), "1 個");
    assert_eq!(count(&b, "mods", 7.), "7 個");
}

fn files() -> Vec<(String, String)> {
    available()
        .iter()
        .map(|code| {
            let file = Localizations::get(&format!("{code}/monolith.ftl")).unwrap_or_else(|| panic!("{code} has monolith.ftl"));
            (code.clone(), String::from_utf8(file.data.into_owned()).expect("UTF-8"))
        })
        .collect()
}

#[test]
fn every_locale_file_parses_and_loads() {
    assert!(available().len() > 1);
    for (code, text) in files() {
        if let Err((_, errors)) = fluent_syntax::parser::parse(text.as_str()) {
            panic!("{code}/monolith.ftl: {errors:?}");
        }
        let mut b = FluentBundle::<FluentResource>::new(vec![code.parse().expect("folder name is a locale")]);
        let resource = FluentResource::try_new(text).expect("parses");
        if let Err(errors) = b.add_resource(resource) {
            panic!("{code}/monolith.ftl has duplicate messages: {errors:?}");
        }
        assert_ne!(native_name(&code), code, "{code} has a language-name");
    }
}

fn collect_vars<'s>(pattern: &ast::Pattern<&'s str>, out: &mut BTreeSet<&'s str>) {
    fn expression<'s>(e: &ast::Expression<&'s str>, out: &mut BTreeSet<&'s str>) {
        match e {
            ast::Expression::Select { selector, variants } => {
                inline(selector, out);
                for variant in variants {
                    collect_vars(&variant.value, out);
                }
            }
            ast::Expression::Inline(i) => inline(i, out),
        }
    }
    fn inline<'s>(i: &ast::InlineExpression<&'s str>, out: &mut BTreeSet<&'s str>) {
        match i {
            ast::InlineExpression::VariableReference { id } => {
                out.insert(id.name);
            }
            ast::InlineExpression::FunctionReference { arguments, .. } => {
                for arg in &arguments.positional {
                    inline(arg, out);
                }
            }
            ast::InlineExpression::Placeable { expression: e } => expression(e, out),
            _ => {}
        }
    }
    for element in &pattern.elements {
        if let ast::PatternElement::Placeable { expression: e } = element {
            expression(e, out);
        }
    }
}

fn messages(text: &str) -> HashMap<&str, BTreeSet<&str>> {
    let resource = fluent_syntax::parser::parse(text).expect("parses");
    resource
        .body
        .iter()
        .filter_map(|entry| match entry {
            ast::Entry::Message(ast::Message { id, value: Some(value), .. }) => {
                let mut vars = BTreeSet::new();
                collect_vars(value, &mut vars);
                Some((id.name, vars))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn translations_only_use_english_ids_and_arguments() {
    let files = files();
    let english_text = &files.iter().find(|(code, _)| code == FALLBACK).expect("en-US exists").1;
    let english = messages(english_text);
    for (code, text) in &files {
        for (id, vars) in messages(text) {
            let Some(english_vars) = english.get(id) else { panic!("{code}: {id} is not in en-US") };
            assert!(vars.is_subset(english_vars), "{code}: {id} uses {vars:?}, en-US has {english_vars:?}");
        }
    }
}

fn source_ids(dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).expect("reads src") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            source_ids(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).expect("reads");
            for (pos, _) in text.match_indices("fl!(") {
                let rest = text[pos + 4..].trim_start();
                let Some(rest) = rest.strip_prefix('"') else { continue };
                let id: String = rest.chars().take_while(|c| *c != '"').collect();
                if id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    out.insert(id);
                }
            }
        }
    }
}

#[test]
fn every_used_id_exists_in_english() {
    let files = files();
    let english = messages(&files.iter().find(|(code, _)| code == FALLBACK).expect("en-US exists").1);
    let mut ids = BTreeSet::new();
    source_ids(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut ids);
    // The macro's own definition and the doc examples in this module.
    ids.retain(|id| !id.is_empty() && id != "id");
    assert!(ids.len() > 1000, "found {} IDs", ids.len());
    let missing: Vec<_> = ids.iter().filter(|id| !english.contains_key(id.as_str())).collect();
    assert!(missing.is_empty(), "not in en-US: {missing:?}");
}

#[test]
fn locales_switch_and_fall_back_to_english() {
    let loader = fluent_language_loader!();
    load(&loader, "de-DE");
    assert_eq!(loader.get("app-library-title"), "Bibliothek");
    // Monolith-only messages have no German translation yet, so English shows.
    assert_eq!(
        loader.get("monolith-accounts-minecrafts-sign-in-service-is-unavailable"),
        "Minecraft's sign-in service is unavailable. Try again later."
    );
    load(&loader, "ja-JP");
    assert_eq!(loader.get("app-library-title"), "ライブラリ");
    load(&loader, FALLBACK);
    assert_eq!(loader.get("app-library-title"), "Library");
}

#[test]
fn coverage_and_names() {
    assert_eq!(coverage(FALLBACK), 100);
    assert!((1..100).contains(&coverage("de-DE")));
    assert_eq!(native_name("de-DE"), "Deutsch (Deutschland)");
    assert_eq!(native_name("ja-JP"), "日本語");
}

fn seg(text: &str, tag: Option<&str>) -> Segment {
    Segment { text: text.to_string(), tag: tag.map(str::to_string) }
}

#[test]
fn rich_segments() {
    assert_eq!(rich("plain"), vec![seg("plain", None)]);
    assert_eq!(
        rich("Read <link>the docs</link> or <bold>Ann</bold>."),
        vec![seg("Read ", None), seg("the docs", Some("link")), seg(" or ", None), seg("Ann", Some("bold")), seg(".", None)]
    );
    assert_eq!(rich("a<br/>b"), vec![seg("a", None), seg("", Some("br")), seg("b", None)]);
    assert_eq!(rich("<b></b>"), vec![seg("", Some("b"))]);
    assert_eq!(rich("<a>x <b>y</b> z</a>"), vec![seg("x ", Some("a")), seg("y", Some("b")), seg(" z", Some("a"))]);
    // Not tags: comparisons, stray closers, `<` before a non-letter.
    assert_eq!(rich("1 < 2 and 3 > 2"), vec![seg("1 < 2 and 3 > 2", None)]);
    assert_eq!(rich("x </y> z"), vec![seg("x </y> z", None)]);
    assert_eq!(rich("<3 <-"), vec![seg("<3 <-", None)]);
}

#[test]
fn numbers_follow_the_locale() {
    use super::{DurationUnit, format_duration_narrow, format_number, format_number_fixed, format_percent};
    // The only test that changes the process-wide locale.
    let check = |code: &str, number: &str, fixed: &str, percent: &str, minutes: &str| {
        *super::ACTIVE.write() = code.into();
        assert_eq!(format_number(1234567.5), number, "{code}");
        assert_eq!(format_number_fixed(1.5, 2), fixed, "{code}");
        assert_eq!(format_percent(0.42), percent, "{code}");
        assert_eq!(format_duration_narrow(5, DurationUnit::Minute), minutes, "{code}");
    };
    check("en-US", "1,234,567.5", "1.50", "42%", "5m");
    check("de-DE", "1.234.567,5", "1,50", "42\u{a0}%", "5 Min.");
    check("ja-JP", "1,234,567.5", "1.50", "42%", "5m");
    *super::ACTIVE.write() = FALLBACK.into();
}
