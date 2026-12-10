//! Interface languages and their texts. `assets/locales/languages.json` lists the languages; every
//! other language has `assets/locales/<code>.json`, which maps a Russian source text to its translation.
use serde::Deserialize;
use std::{collections::HashMap, sync::LazyLock};

/// One interface language as the registry lists it.
#[derive(Debug, Deserialize)]
pub struct Language {
    pub code: String,
    pub name: String,
    /// README in this language; a language without one opens the English README.
    pub readme: Option<String>,
}

#[derive(Deserialize)]
struct Registry {
    source: String,
    languages: Vec<Language>,
}

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../assets/locales/languages.json")).expect("shipped language registry")
});

/// The translated catalogs; a test keeps this list equal to the registry.
const CATALOG_FILES: [(&str, &str); 3] = [
    ("en", include_str!("../../../../assets/locales/en.json")),
    ("es", include_str!("../../../../assets/locales/es.json")),
    ("zh", include_str!("../../../../assets/locales/zh.json")),
];

static CATALOGS: LazyLock<HashMap<&'static str, HashMap<String, String>>> = LazyLock::new(|| {
    CATALOG_FILES
        .iter()
        .map(|(code, text)| (*code, serde_json::from_str(text).expect("shipped translation catalog")))
        .collect()
});

/// Every interface language, the source language first.
pub fn languages() -> &'static [Language] {
    &REGISTRY.languages
}

/// The language the texts are written in; it has no catalog of its own.
pub fn source_language() -> &'static str {
    &REGISTRY.source
}

/// Codes of the languages that have a catalog file compiled in.
pub fn catalog_languages() -> impl Iterator<Item = &'static str> {
    CATALOG_FILES.iter().map(|(code, _)| *code)
}

pub fn is_language(code: &str) -> bool {
    languages().iter().any(|language| language.code == code)
}

/// The registry entry for `code`, if the app is translated into it.
pub fn language(code: &str) -> Option<&'static Language> {
    languages().iter().find(|language| language.code == code)
}

/// `text` in `language`; the source text when the language or the text has no translation.
pub fn tr(text: &str, language: &str) -> String {
    CATALOGS
        .get(language)
        .and_then(|catalog| catalog.get(text))
        .map_or(text, String::as_str)
        .to_owned()
}
