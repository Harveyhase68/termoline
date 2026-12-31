//! Bilingual localization (German default, English switchable live).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    De,
    En,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::De, Language::En];

    pub fn label(self) -> &'static str {
        match self {
            Language::De => "Deutsch",
            Language::En => "English",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Language::De => "DE",
            Language::En => "EN",
        }
    }
}

/// Returns the German or English string for the active language.
#[inline]
pub const fn tr(lang: Language, de: &'static str, en: &'static str) -> &'static str {
    match lang {
        Language::De => de,
        Language::En => en,
    }
}
