use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Russian,
    English,
}

pub struct Strings {
    pub qr_check: &'static str,
    pub qr_hint: &'static str,
    pub qr_paste: &'static str,
    pub qr_checking: &'static str,
    pub qr_no_image: &'static str,
    pub qr_invalid: &'static str,
    pub qr_missing: &'static str,
    pub qr_found: &'static str,
    pub qr_result: &'static str,
    pub signup: &'static str,
    pub help: &'static str,
    pub switch_to: &'static str,
    pub notice: &'static str,
}

const RU: Strings = Strings {
    qr_check: "Проверить QR-код",
    qr_hint: "Скопируйте снимок с QR-кодом. Проверка проходит на этом компьютере.",
    qr_paste: "Вставить скриншот",
    qr_checking: "Ищем QR-код…",
    qr_no_image: "В буфере обмена нет изображения. Сделайте снимок с помощью Win+Shift+S.",
    qr_invalid: "Не удалось прочитать снимок. Выделите только область с QR-кодом.",
    qr_missing: "QR-код не найден. Скопируйте его целиком вместе с белыми полями.",
    qr_found: "QR-код найден",
    qr_result: "Снимок проверен на этом компьютере. Проверка не выполняет вход в аккаунт.",
    signup: "Создать аккаунт",
    help: "Помощь",
    switch_to: "English",
    notice: "Music X и MusicX+ не связаны с компанией VK и не одобрены ею.",
};

const EN: Strings = Strings {
    qr_check: "Check a QR code",
    qr_hint: "Copy a screenshot containing a QR code. The check runs on this computer.",
    qr_paste: "Paste screenshot",
    qr_checking: "Looking for a QR code…",
    qr_no_image: "No image on the clipboard. Use Win+Shift+S to take a screenshot.",
    qr_invalid: "Couldn’t read the screenshot. Capture just the area around the QR code.",
    qr_missing: "No QR code found. Copy the entire code with its white margins.",
    qr_found: "QR code found",
    qr_result: "The screenshot stayed on this computer. This check does not sign you in.",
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
