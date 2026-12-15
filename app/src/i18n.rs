//! The interface's language: French (the language the texts are written in) or English.
//!
//! The Slint texts are marked with `@tr()` and translated by Slint from
//! `app/translations/<lang>/LC_MESSAGES/lightdeck.po`, bundled into the program.

/// The languages offered, as kept in the settings, in the order of the choice on the
/// Settings screen.
pub const AUTO: &str = "auto";
pub const FRENCH: &str = "fr";
pub const ENGLISH: &str = "en";
pub const CHOICES: [&str; 3] = [AUTO, FRENCH, ENGLISH];

/// Turns a setting ("auto", "fr", "en") into the language to use: "auto" follows the
/// system's language, French for a French system and English otherwise.
pub fn resolve(setting: &str) -> &'static str {
    match setting {
        FRENCH => FRENCH,
        ENGLISH => ENGLISH,
        _ => from_system(&system_language()),
    }
}

fn from_system(code: &str) -> &'static str {
    if code.starts_with("fr") {
        FRENCH
    } else {
        ENGLISH
    }
}

/// The system's interface language, as a lowercase code ("fr-fr", "en-us", ...).
pub fn system_language() -> String {
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::GetUserDefaultUILanguage;
        // SAFETY: no arguments; returns a LANGID.
        let id = unsafe { GetUserDefaultUILanguage() };
        // The primary language is the low 10 bits: 0x0C is French, 0x09 English.
        match id & 0x3ff {
            0x0c => "fr".to_owned(),
            0x09 => "en".to_owned(),
            _ => "other".to_owned(),
        }
    }
    #[cfg(not(windows))]
    {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
            .unwrap_or_default()
            .to_lowercase()
    }
}

/// Uses a language ("fr" or "en") from now on, for the Slint texts.
pub fn select(lang: &str) {
    // French is the language of the texts themselves: no translation to select.
    let _ = slint::select_bundled_translation(if lang == ENGLISH { "en" } else { "" });
}

/// Index of a language setting on the Settings screen.
pub fn index(setting: &str) -> i32 {
    CHOICES.iter().position(|c| *c == setting).unwrap_or(0) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_choices_win_over_the_system() {
        assert_eq!(resolve("fr"), FRENCH);
        assert_eq!(resolve("en"), ENGLISH);
    }

    #[test]
    fn the_system_language_picks_french_or_english() {
        assert_eq!(from_system("fr_fr.utf-8"), FRENCH);
        assert_eq!(from_system("fr-ca"), FRENCH);
        assert_eq!(from_system("en_us.utf-8"), ENGLISH);
        assert_eq!(from_system("de_de"), ENGLISH);
        assert_eq!(from_system(""), ENGLISH);
    }

    #[test]
    fn indexes_follow_the_choices() {
        assert_eq!(index("auto"), 0);
        assert_eq!(index("en"), 2);
        assert_eq!(index("xx"), 0);
    }

    /// Every entry of the English file has its translation (an empty msgstr would show
    /// the French text).
    #[test]
    fn every_entry_has_its_english() {
        let po = include_str!("../translations/en/LC_MESSAGES/lightdeck.po");
        let mut missing = Vec::new();
        let mut last_id = String::new();
        let mut lines = po.lines().peekable();
        while let Some(l) = lines.next() {
            if let Some(rest) = l.strip_prefix("msgid ") {
                last_id = rest.to_owned();
            }
            if l == "msgstr \"\""
                && last_id != "\"\""
                && lines.peek().is_none_or(|n| !n.starts_with('"'))
            {
                missing.push(last_id.clone());
            }
        }
        assert!(missing.is_empty(), "untranslated: {missing:?}");
    }

    /// The msgids of a .po file (single-line entries, as written by the extractor).
    fn msgids(po: &str) -> Vec<String> {
        po.lines()
            .filter_map(|l| l.strip_prefix("msgid \""))
            .filter_map(|l| l.strip_suffix('"'))
            .map(|l| l.replace("\\\"", "\""))
            .collect()
    }

    /// The texts marked `@tr("...")` in the window's files.
    fn slint_texts() -> Vec<String> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        let mut found = Vec::new();
        for f in std::fs::read_dir(dir).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_none_or(|e| e != "slint") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (at, _) in text.match_indices("@tr(\"") {
                let rest = &text[at + 5..];
                let mut literal = String::new();
                let mut chars = rest.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => literal.extend(chars.next()),
                        '"' => break,
                        c => literal.push(c),
                    }
                }
                found.push(literal);
            }
        }
        found
    }

    #[test]
    fn every_text_of_the_window_is_in_the_po_file() {
        let ids = msgids(include_str!("../translations/en/LC_MESSAGES/lightdeck.po"));
        let texts = slint_texts();
        assert!(!texts.is_empty());
        let missing: Vec<&String> = texts.iter().filter(|t| !ids.contains(t)).collect();
        assert!(missing.is_empty(), "not in the .po file: {missing:?}");
    }
}
