//! Interface languages. The source language is English: the code says `t!("English text")`, and the translations are in
//! `crates/sts-core/lang/`, one file per language (row: English, tab, translation).
//!
//! A new text needs one row in each of those files; if forgotten, the test `every_text_is_translated` fails.
//! A text without a translation shows in English. New language: one file, one row in `Lang`, one row in `TABLES`.

use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Lang {
    #[default]
    En,
    Tr,
    De,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Tr, Lang::De];

    /// Name of the language in that language.
    pub fn label(self) -> &'static str {
        match self {
            Lang::Tr => "Türkçe",
            Lang::En => "English",
            Lang::De => "Deutsch",
        }
    }

    /// From a language code ("tr-TR", "de_AT", "C"); English if we do not have it.
    pub fn from_locale(l: &str) -> Self {
        l.get(..2).and_then(Self::from_code).unwrap_or(Lang::En)
    }

    /// Language of the operating system.
    pub fn system() -> Self {
        sys_locale::get_locale().map_or(Lang::En, |l| Self::from_locale(&l))
    }

    pub fn from_code(c: &str) -> Option<Self> {
        match c.to_ascii_lowercase().as_str() {
            "tr" => Some(Lang::Tr),
            "en" => Some(Lang::En),
            "de" => Some(Lang::De),
            _ => None,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);
/// In the order of `Lang::ALL`, without English.
const TABLES: [&str; Lang::ALL.len() - 1] = [include_str!("../../lang/tr.tsv"), include_str!("../../lang/de.tsv")];

/// Language of the whole app.
pub fn set(l: Lang) {
    CURRENT.store(l as u8, Ordering::Relaxed);
}

type Table = HashMap<&'static str, &'static str>;

fn tables() -> &'static [Table; TABLES.len()] {
    static T: OnceLock<[Table; TABLES.len()]> = OnceLock::new();
    T.get_or_init(|| TABLES.map(|t| t.lines().filter_map(|l| l.split_once('\t')).collect()))
}

/// The text in the selected language.
pub fn t(en: &'static str) -> &'static str {
    match CURRENT.load(Ordering::Relaxed) {
        0 => en,
        n => tables()[usize::from(n) - 1].get(en).copied().unwrap_or(en),
    }
}

/// Takes the translation and fills in `{}` and `{:.1}` in order; if the word order differs the translation says `{0}`, `{1:.1}`.
pub fn fill(en: &'static str, args: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut rest = t(en);
    let mut next = 0;
    while let Some((before, after)) = rest.split_once('{') {
        let (spec, tail) = after.split_once('}').unwrap_or((after, ""));
        out.push_str(before);
        let (index, digits) = spec.split_once(":.").unwrap_or((spec, ""));
        let i = index.parse().unwrap_or(next);
        next += 1;
        let _ = match (args.get(i), digits.parse::<usize>().ok()) {
            (Some(a), Some(n)) => write!(out, "{a:.n$}"),
            (Some(a), None) => write!(out, "{a}"),
            (None, _) => Ok(()),
        };
        rest = tail;
    }
    out + rest
}

/// `t!("Text")` → `&'static str`; `t!("{} files", n)` → `String`.
#[macro_export]
macro_rules! t {
    ($s:literal) => { $crate::lang::t($s) };
    ($s:literal, $($a:expr),+ $(,)?) => { $crate::lang::fill($s, &[$(&$a as &dyn ::std::fmt::Display),+]) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The `t!("…")` texts in a source file (test code excluded).
    fn used(src: &str, out: &mut BTreeSet<String>) {
        let src = src.split("#[cfg(test)]\nmod").next().unwrap();
        for (i, _) in src.match_indices("t!(") {
            if src[..i].ends_with(|c: char| c.is_ascii_alphabetic()) {
                continue; // such as format!(
            }
            // The text may be on the next line
            let Some(s) = src[i + 3..].trim_start().strip_prefix('"') else { continue };
            let end = s.char_indices().scan(false, |esc, (i, c)| {
                let hit = c == '"' && !*esc;
                *esc = c == '\\' && !*esc;
                Some((i, hit))
            });
            let end = end.into_iter().find(|(_, hit)| *hit).unwrap().0;
            out.insert(s[..end].replace("\\\"", "\"").replace("\\\\", "\\"));
        }
    }

    fn slots(s: &str) -> Vec<String> {
        let mut v: Vec<_> = s.split('{').skip(1).map(|p| p.split('}').next().unwrap().split_once(":.").map_or("", |x| x.1).to_string()).collect();
        v.sort();
        v
    }

    /// Texts of all `.rs` files in a folder and below it.
    fn scan(dir: &std::path::Path, out: &mut BTreeSet<String>) {
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let p = f.path();
            if p.is_dir() {
                scan(&p, out);
            } else if p.extension().is_some_and(|e| e == "rs") && f.file_name() != "lang.rs" {
                used(&std::fs::read_to_string(p).unwrap(), out);
            }
        }
    }

    #[test]
    fn every_text_is_translated() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut all = BTreeSet::new();
        for name in ["sts-core", "sts-ui", "sts-cli", "sts-sim"] {
            scan(&crates.join(name).join("src"), &mut all);
        }
        assert!(all.len() > 500);
        for (lang, table) in Lang::ALL[1..].iter().zip(tables()) {
            let missing: Vec<_> = all.iter().filter(|k| !table.contains_key(k.as_str())).collect();
            assert!(missing.is_empty(), "missing from the {lang:?} file: {missing:#?}");
            let unused: Vec<_> = table.keys().filter(|k| !all.contains(**k)).collect();
            assert!(unused.is_empty(), "in the {lang:?} file but no longer used: {unused:#?}");
            for (k, v) in table {
                assert!(!v.is_empty() && slots(k) == slots(v), "the placeholders differ: {k} / {v}");
            }
        }
    }

    #[test]
    fn fills_in_order_or_by_number() {
        assert_eq!(fill("a {} b {:.1} c", &[&"x", &2.345]), "a x b 2.3 c");
        assert_eq!(fill("{1:.2} {0}", &[&"x", &1.0]), "1.00 x");
    }
}
