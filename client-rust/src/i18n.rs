use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Russian,
    English,
}

pub struct Strings {
    pub title: &'static str,
    pub intro: &'static str,
    pub paste: &'static str,
    pub login: &'static str,
    pub clear: &'static str,
    pub back: &'static str,
    pub preparing: &'static str,
    pub media: &'static str,
    pub tracks: &'static str,
    pub empty: &'static str,
    pub unsupported: &'static str,
    pub restricted: &'static str,
    pub unavailable: &'static str,
    pub logout: &'static str,
    pub refresh: &'static str,
    pub bad_paste: &'static str,
    pub short_token: &'static str,
    pub timeout: &'static str,
    pub invalid: &'static str,
    pub network: &'static str,
    pub denied: &'static str,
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
    title: "Вход по токену VK",
    intro: "Вставьте свой токен доступа VK. MusicX+ хранит его в памяти до выхода из аккаунта или завершения приложения.",
    paste: "Вставить токен",
    login: "Войти",
    clear: "Очистить",
    back: "Назад",
    preparing: "Подготовка",
    media: "Загружаем профиль, фотографию и треки…",
    tracks: "Мои треки",
    empty: "В вашей музыке пока нет треков.",
    unsupported: "Метод загрузки треков недоступен для этого токена.",
    restricted: "VK не предоставил доступ к вашей музыке.",
    unavailable: "Не удалось загрузить треки из VK.",
    logout: "Выйти из MusicX+",
    refresh: "Обновить",
    bad_paste: "Вставьте только токен доступа, без ссылки и других данных.",
    short_token: "Токен слишком короткий. Скопируйте его целиком и вставьте ещё раз.",
    timeout: "VK не ответил вовремя. Повторите запрос.",
    invalid: "VK отклонил токен. Проверьте, что он действителен и принадлежит пользователю.",
    network: "Не удалось загрузить профиль VK. Попробуйте ещё раз.",
    denied: "VK не разрешил получить профиль с этим токеном.",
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
    title: "Sign in with a VK token",
    intro: "Paste your VK access token. MusicX+ keeps it in memory until you sign out or quit.",
    paste: "Paste token",
    login: "Sign in",
    clear: "Clear",
    back: "Back",
    preparing: "Getting ready",
    media: "Loading your profile, photo and tracks…",
    tracks: "My tracks",
    empty: "Your music library is empty.",
    unsupported: "The tracks method is unavailable for this token.",
    restricted: "VK denied access to your music.",
    unavailable: "Couldn’t load your tracks from VK.",
    logout: "Sign out of MusicX+",
    refresh: "Refresh",
    bad_paste: "Paste only the access token, without a link or other data.",
    short_token: "This token is too short. Copy the entire token and paste it again.",
    timeout: "VK didn’t respond in time. Try again.",
    invalid: "VK rejected the token. Check that it’s a valid user token.",
    network: "Couldn’t load your VK profile. Try again.",
    denied: "VK denied profile access for this token.",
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
