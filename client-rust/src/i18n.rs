use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Russian,
    English,
}

pub struct Strings {
    pub title: &'static str,
    pub scan: &'static str,
    pub show_hint: &'static str,
    pub hide_hint: &'static str,
    pub hint: &'static str,
    pub other: &'static str,
    pub signup: &'static str,
    pub help: &'static str,
    pub switch_to: &'static str,
    pub notice: &'static str,
}

const RU: Strings = Strings {
    title: "Вход ВКонтакте",
    scan: "Наведите камеру телефона на QR-код",
    show_hint: "Как войти по QR-коду",
    hide_hint: "Скрыть подсказку",
    hint: "Это демонстрационный код. Вход в аккаунт пока недоступен.",
    other: "Войти другим способом",
    signup: "Создать аккаунт",
    help: "Помощь",
    switch_to: "English",
    notice: "Music X и MusicX+ не связаны с компанией VK и не одобрены ею.",
};

const EN: Strings = Strings {
    title: "Sign in with VK",
    scan: "Scan the QR code with your phone",
    show_hint: "How to sign in with a QR code",
    hide_hint: "Hide instructions",
    hint: "This is a demo QR code. Sign-in is not yet available.",
    other: "Sign in another way",
    signup: "Create an account",
    help: "Help",
    switch_to: "Русский",
    notice: "Music X and MusicX+ are not affiliated with or endorsed by VK.",
};

impl Language {
    pub fn strings(self) -> &'static Strings {
        match self {
            Self::Russian => &RU,
            Self::English => &EN,
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::Russian => Self::English,
            Self::English => Self::Russian,
        }
    }

    fn path() -> Option<PathBuf> {
        Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("MusicXPlus/language.txt"))
    }

    pub fn load() -> Self {
        let value = Self::path().and_then(|p| fs::read_to_string(p).ok());
        Self::from_code(value.as_deref().unwrap_or_default())
    }

    fn from_code(code: &str) -> Self {
        match code.trim() {
            "en" => Self::English,
            _ => Self::default(),
        }
    }

    pub fn save(self) -> std::io::Result<()> {
        if let Some(path) = Self::path() {
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(
                path,
                match self {
                    Self::Russian => "ru",
                    Self::English => "en",
                },
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn russian_is_the_fallback() {
        for code in ["", "ru", "unknown"] {
            assert_eq!(Language::from_code(code), Language::Russian);
        }
    }

    #[test]
    fn switch_labels_match_target_languages() {
        let english = Language::from_code("en\r\n");
        assert_eq!(english, Language::English);
        assert_eq!(english.strings().switch_to, "Русский");
        assert_eq!(english.other().strings().switch_to, "English");
        assert_eq!(english.other().other(), english);
    }
}
