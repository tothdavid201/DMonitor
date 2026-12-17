//! UI language: the system's at the first start (Hungarian or English), then the one picked in
//! Settings → Language.
//!
//! * `t("Settings")` translates a fixed English text (the English text is the key).
//! * `td(&name)` does the same for text that is not a literal (unknown text comes back unchanged).
//! * `tr!("Logging to {}", path)` translates the template, then fills its placeholders:
//!   `{}` in order, or `{0}`, `{1}`… by position (handy when Hungarian word order differs).
//!   Placeholders carry no format specs: pre-format numbers, e.g. `format!("{:.1}", v)`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::LazyLock;

mod hu_crash;
mod hu_ui;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "hu")]
    Hu,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Hu];
    /// The language's own name, as shown in the picker.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Hu => "Magyar",
        }
    }
}

impl Lang {
    /// The language a locale tag names ("hu", "hu-HU", "hu_HU.UTF-8"): Hungarian for `hu`,
    /// English for anything else. (Windows reads a language id instead.)
    #[cfg_attr(windows, allow(dead_code))]
    pub fn from_tag(tag: &str) -> Lang {
        let primary = tag.trim().trim_matches('"').split(['-', '_', '.', '@']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("hu") { Lang::Hu } else { Lang::En }
    }
}

/// The language the system's user interface is in: the default at the first start, before
/// the user picks one in Settings → Language.
pub fn system_language() -> Lang {
    #[cfg(windows)]
    {
        // LANGID: the primary language is the low 10 bits; LANG_HUNGARIAN is 0x0E.
        let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
        if id & 0x3ff == 0x0e { Lang::Hu } else { Lang::En }
    }
    #[cfg(target_os = "macos")]
    {
        // The first of the user's preferred languages (System Settings → General → Language).
        let out = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", "AppleLanguages"]).output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        let first = text.split(|c: char| c == '(' || c == ',' || c == ')' || c.is_whitespace()).find(|s| !s.trim_matches('"').is_empty());
        first.map(Lang::from_tag).unwrap_or_default()
    }
    #[cfg(target_os = "linux")]
    {
        let var = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
        var.map(|v| Lang::from_tag(&v)).unwrap_or_default()
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set(l: Lang) {
    LANG.store(l as u8, Ordering::Relaxed);
}

pub fn get() -> Lang {
    if LANG.load(Ordering::Relaxed) == Lang::Hu as u8 { Lang::Hu } else { Lang::En }
}

static HU: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| hu_ui::PAIRS.iter().chain(hu_crash::PAIRS.iter()).copied().collect());

/// Translate a fixed English UI text.
pub fn t(en: &'static str) -> &'static str {
    match get() {
        Lang::En => en,
        Lang::Hu => HU.get(en).copied().unwrap_or(en),
    }
}

/// Translate a text that is not a literal; unknown text is returned unchanged.
pub fn td(en: &str) -> &str {
    match get() {
        Lang::En => en,
        Lang::Hu => HU.get(en).copied().unwrap_or(en),
    }
}

/// Fill `{}` (in order) and `{N}` (by position) placeholders.
pub fn subst(tpl: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(tpl.len() + 16);
    let mut next = 0usize;
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) if after[..j].chars().all(|c| c.is_ascii_digit()) => {
                let idx = if j == 0 {
                    next += 1;
                    next - 1
                } else {
                    after[..j].parse().unwrap_or(usize::MAX)
                };
                if let Some(a) = args.get(idx) {
                    out.push_str(&a.to_string());
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `tr!("Template \"{}\" saved", name)`: translated template with placeholders filled.
macro_rules! tr {
    ($s:literal $(, $a:expr)* $(,)?) => {
        $crate::i18n::subst($crate::i18n::t($s), &[$(&$a as &dyn std::fmt::Display),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_tags_name_the_language() {
        for (tag, lang) in [("hu", Lang::Hu), ("hu-HU", Lang::Hu), ("hu_HU.UTF-8", Lang::Hu), ("\"hu-HU\"", Lang::Hu), ("HU", Lang::Hu), ("en-US", Lang::En), ("de_DE", Lang::En), ("", Lang::En), ("hun", Lang::En)] {
            assert_eq!(Lang::from_tag(tag), lang, "{tag:?}");
        }
    }

    fn placeholders(s: &str) -> usize {
        let mut n = 0;
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            let after = &rest[i + 1..];
            match after.find('}') {
                Some(j) if after[..j].chars().all(|c| c.is_ascii_digit()) => {
                    n += 1;
                    rest = &after[j + 1..];
                }
                _ => rest = after,
            }
        }
        n
    }

    #[test]
    fn translations_keep_placeholders() {
        for (en, hu) in hu_ui::PAIRS.iter().chain(hu_crash::PAIRS.iter()) {
            assert_eq!(placeholders(en), placeholders(hu), "placeholder count differs: {:?} => {:?}", en, hu);
            assert!(!hu.trim().is_empty(), "empty translation for {:?}", en);
        }
    }

    #[test]
    fn subst_fills() {
        assert_eq!(subst("a {} b {}", &[&1, &"x"]), "a 1 b x");
        assert_eq!(subst("{1} előtt {0}", &[&"A", &"B"]), "B előtt A");
        assert_eq!(subst("keep {braces", &[]), "keep {braces");
    }
}
