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

fn init() { if TABLE.with(|t| t.borrow().is_none()) { set_language(&crate::config::s("language")); } }

pub fn language() -> String {
    init();
    TABLE.with(|t| t.borrow().as_ref().map(|x| x.0.clone()).unwrap_or_else(|| "en".into()))
}

/// Translate an English UI string; unknown strings come back unchanged.
pub fn tr(text: &str) -> String {
    if text.is_empty() { return String::new(); }
    init();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// All string literals passed to the translation functions in the sources.
    fn ui_strings() -> Vec<String> {
        let re = regex::Regex::new(r#"(?:\btr|trf!)\(\s*"((?:[^"\\]|\\.)*)""#).unwrap();
        let btn = regex::Regex::new(r#"\bbuttons\(ui, &\[([^\]]*)\]"#).unwrap();
        let lit = regex::Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap();
        let mut out = Vec::new();
        for e in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap().flatten() {
            let src = std::fs::read_to_string(e.path()).unwrap();
            for c in re.captures_iter(&src) {
                let s: String = serde_json::from_str(&format!("\"{}\"", &c[1])).unwrap();
                if s != "English text" { out.push(s); }
            }
            // button rows: buttons(ui, &["OK", "Cancel"]) translate each label
            for arr in btn.captures_iter(&src) {
                for c in lit.captures_iter(&arr[1]) { out.push(serde_json::from_str(&format!("\"{}\"", &c[1])).unwrap()); }
            }
        }
        out.sort(); out.dedup(); out
    }

    fn placeholders(s: &str) -> Vec<char> { let mut v = Vec::new(); let mut it = s.chars().peekable(); while let Some(c) = it.next() { if c == '%' { if let Some(&n) = it.peek() { if n == 's' || n == 'd' { v.push(n); } if n == '%' || n == 's' || n == 'd' { it.next(); } } } } v }

    #[test]
    fn every_language_is_complete() {
        let keys = ui_strings();
        for (code, _, _) in LANGUAGES.iter().filter(|l| l.0 != "en") {
            let t = load(code);
            assert!(!t.is_empty(), "{code}.json does not parse");
            let missing: Vec<_> = keys.iter().filter(|k| !t.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{code}.json is missing {} strings: {missing:?}", missing.len());
        }
    }

    #[test]
    fn placeholders_match() {
        for (code, _, _) in LANGUAGES.iter().filter(|l| l.0 != "en") {
            for (k, v) in load(code) { assert_eq!(placeholders(&k), placeholders(&v), "{code}.json: {k:?} → {v:?}"); }
        }
    }

    #[test]
    fn fmt_substitutes() { assert_eq!(fmt("%d of %s, 100%%", &[&3, &"x"]), "3 of x, 100%"); }
}
