//! Winc sends the interface locale once, at process initialization.
//! Keep source text, paths and protocol identifiers out of translations.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Zh,
}
impl Lang {
    pub fn from_tag(tag: &str) -> Self {
        if tag
            .split(['-', '_'])
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("zh"))
        {
            Self::Zh
        } else {
            Self::En
        }
    }
    pub fn text(self, en: &'static str, zh: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::Zh => zh,
        }
    }
}

// Both layouts are format-checked. Captured Rust variables stay unchanged.
macro_rules! localized {
    ($lang:expr, $en:literal, $zh:literal $(, $arg:expr)* $(,)?) => {
        match $lang {
            crate::locale::Lang::En => format!($en $(, $arg)*),
            crate::locale::Lang::Zh => format!($zh $(, $arg)*),
        }
    };
}
