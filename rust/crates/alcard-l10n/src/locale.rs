//! Language selection shared by console and graphical frontends.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Locale {
    #[default]
    En,
    Ru,
    Es,
}

impl Locale {
    pub const ALL: [Locale; 3] = [Locale::En, Locale::Ru, Locale::Es];

    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ru => "ru",
            Self::Es => "es",
        }
    }

    pub const fn name_key(self) -> &'static str {
        match self {
            Self::En => "language.en",
            Self::Ru => "language.ru",
            Self::Es => "language.es",
        }
    }

    /// Exact codes accepted by the system-language setting.
    pub fn from_code(value: &str) -> Option<Self> {
        match value {
            "en" => Some(Self::En),
            "ru" => Some(Self::Ru),
            "es" => Some(Self::Es),
            _ => None,
        }
    }

    /// Resolve a POSIX locale or language tag to an available UI translation.
    pub fn from_tag(value: &str) -> Self {
        let language = value.split(['_', '-', '.', '@']).next().unwrap_or_default();
        if language.eq_ignore_ascii_case("ru") {
            Self::Ru
        } else if language.eq_ignore_ascii_case("es") {
            Self::Es
        } else {
            Self::En
        }
    }

    /// Automatic UI language; explicit CLI and system settings are resolved first.
    pub fn detect() -> Self {
        let values = ["LC_ALL", "LC_MESSAGES", "LANG"].map(|key| std::env::var(key).ok());
        environment_locale(values.each_ref().map(|value| value.as_deref()))
    }

    /// Select an existing feature-specific label without copying or allocating it.
    pub const fn text<'a>(self, en: &'a str, ru: &'a str, es: &'a str) -> &'a str {
        match self {
            Self::En => en,
            Self::Ru => ru,
            Self::Es => es,
        }
    }
}

fn environment_locale(values: [Option<&str>; 3]) -> Locale {
    let value = values
        .into_iter()
        .flatten()
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    Locale::from_tag(value)
}

#[cfg(test)]
#[path = "unit_tests/locale.rs"]
mod tests;
