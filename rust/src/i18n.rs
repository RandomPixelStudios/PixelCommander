//! Translations: `tr("English text")` returns the text in the chosen language (lang/<code>.json, keyed by English).
use std::{cell::RefCell, collections::HashMap};

/// (code, native name, verified by a human)
pub const LANGUAGES: &[(&str, &str, bool)] = &[("en", "English", true), ("de", "Deutsch", true), ("es", "Español", false), ("pt", "Português", false)];

thread_local! { static TABLE: RefCell<Option<(String, HashMap<String, String>)>> = const { RefCell::new(None) }; }

fn load(code: &str) -> HashMap<String, String> {
    let src = match code { "de" => include_str!("../lang/de.json"), "es" => include_str!("../lang/es.json"), "pt" => include_str!("../lang/pt.json"), _ => return HashMap::new() };
    serde_json::from_str(src).unwrap_or_default()
}

pub fn set_language(code: &str) {
    let code = if LANGUAGES.iter().any(|l| l.0 == code) { code } else { "en" };
    TABLE.with(|t| *t.borrow_mut() = Some((code.to_string(), load(code))));
}

pub fn language() -> String {
    TABLE.with(|t| {
        if t.borrow().is_none() { drop(t); set_language(&crate::config::s("language")); }
    });
    TABLE.with(|t| t.borrow().as_ref().map(|x| x.0.clone()).unwrap_or_else(|| "en".into()))
}

/// Translate an English UI string; unknown strings come back unchanged.
pub fn tr(text: &str) -> String {
    if text.is_empty() { return String::new(); }
    language();
    TABLE.with(|t| t.borrow().as_ref().and_then(|x| x.1.get(text).cloned()).unwrap_or_else(|| text.to_string()))
}

/// Python-style "%s" / "%d" substitution, in order.
pub fn fmt(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::new();
    let mut it = args.iter();
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            match chars.peek() {
                Some('s') | Some('d') => { chars.next(); if let Some(a) = it.next() { out += &a.to_string(); } }
                Some('%') => { chars.next(); out.push('%'); }
                _ => out.push(c),
            }
        } else { out.push(c); }
    }
    out
}

/// tr + fmt in one call.
#[macro_export]
macro_rules! trf {
    ($t:expr $(, $a:expr)* $(,)?) => { $crate::i18n::fmt(&$crate::i18n::tr($t), &[$(&$a as &dyn std::fmt::Display),*]) };
}
