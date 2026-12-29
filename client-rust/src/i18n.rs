use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Russian,
    English,
}

pub struct Strings {
    pub title: &'static str,
    pub qr_hint: &'static str,
    pub qr_loading: &'static str,
    pub qr_waiting: &'static str,
    pub qr_expired: &'static str,
    pub qr_cancelled: &'static str,
    pub cancel: &'static str,
    pub qr_refresh: &'static str,
    pub qr_error: &'static str,
    pub qr_not_configured: &'static str,
    pub code_title: &'static str,
    pub code_hint: &'static str,
    pub code_submit: &'static str,
    pub code_error: &'static str,
    pub preparing: &'static str,
    pub media: &'static str,
    pub tracks: &'static str,
    pub empty: &'static str,
    pub unsupported: &'static str,
    pub restricted: &'static str,
    pub unavailable: &'static str,
    pub bad_request: &'static str,
    pub bad_response: &'static str,
    pub logout: &'static str,
    pub refresh: &'static str,
    pub retry: &'static str,
    pub qr_login: &'static str,
    pub timeout: &'static str,
    pub invalid: &'static str,
    pub network: &'static str,
    pub denied: &'static str,
    pub signup: &'static str,
    pub help: &'static str,
    pub switch_to: &'static str,
    pub notice: &'static str,
}

const RU: Strings = Strings {
    title: "Вход в MusicX+",
    qr_hint: "Отсканируйте QR-код в приложении VK и подтвердите вход на телефоне.",
    qr_loading: "Получаем QR-код…",
    qr_waiting: "Ожидаем сканирование…",
    qr_expired: "Срок действия QR-кода истёк.",
    qr_cancelled: "Вход отменён.",
    cancel: "Отмена",
    qr_refresh: "Обновить QR-код",
    qr_not_configured: "Вход по QR-коду не настроен. Укажите параметры приложения VK и перезапустите MusicX+.",
    qr_error: "Не удалось получить QR-код. Попробуйте ещё раз.",
    code_title: "Введите код подтверждения",
    code_hint: "Введите код из приложения VK на телефоне.",
    code_submit: "Подтвердить",
    code_error: "Неверный код. Попробуйте ещё раз.",
    preparing: "Подготовка",
    media: "Загружаем профиль, фотографию и треки…",
    tracks: "Мои треки",
    empty: "В вашей музыке пока нет треков.",
    unsupported: "Метод загрузки треков недоступен для этого токена.",
    restricted: "VK не предоставил доступ к вашей музыке.",
    unavailable: "Не удалось загрузить треки из VK.",
    bad_request: "VK отклонил запрос как некорректный.",
    bad_response: "Не удалось прочитать ответ VK.",
    logout: "Выйти из MusicX+",
    refresh: "Обновить",
    retry: "Повторить",
    qr_login: "Войти по QR-коду",
    timeout: "VK не ответил вовремя. Повторите запрос.",
    invalid: "VK отклонил сессию. Войдите снова.",
    network: "Не удалось загрузить профиль VK. Попробуйте ещё раз.",
    denied: "VK не разрешил получить профиль с этим токеном.",
    signup: "Создать аккаунт",
    help: "Помощь",
    switch_to: "English",
    notice: "Music X и MusicX+ не связаны с компанией VK и не одобрены ею.",
};

const EN: Strings = Strings {
    title: "Sign in to MusicX+",
    qr_hint: "Scan the QR code in the VK app and confirm the sign-in on your phone.",
    qr_loading: "Getting a QR code…",
    qr_waiting: "Waiting for the scan…",
    qr_expired: "The QR code has expired.",
    qr_cancelled: "Sign-in cancelled.",
    cancel: "Cancel",
    qr_refresh: "Refresh QR code",
    qr_not_configured: "QR sign-in is not configured. Set your VK app credentials and restart MusicX+.",
    qr_error: "Couldn’t get a QR code. Try again.",
    code_title: "Enter the confirmation code",
    code_hint: "Enter the code from the VK app on your phone.",
    code_submit: "Confirm",
    code_error: "Wrong code. Try again.",
    preparing: "Getting ready",
    media: "Loading your profile, photo and tracks…",
    tracks: "My tracks",
    empty: "Your music library is empty.",
    unsupported: "The tracks method is unavailable for this token.",
    restricted: "VK denied access to your music.",
    unavailable: "Couldn’t load your tracks from VK.",
    bad_request: "VK rejected the request as invalid.",
    bad_response: "Couldn’t read the response from VK.",
    logout: "Sign out of MusicX+",
    refresh: "Refresh",
    retry: "Retry",
    qr_login: "Sign in with a QR code",
    timeout: "VK didn’t respond in time. Try again.",
    invalid: "VK rejected the session. Sign in again.",
    network: "Couldn’t load your VK profile. Try again.",
    denied: "VK denied profile access for this token.",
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

    pub fn code(self) -> &'static str {
        match self {
            Self::Russian => "ru",
            Self::English => "en",
        }
    }

    pub fn save(self) -> std::io::Result<()> {
        if let Some(path) = Self::path() {
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, self.code())?;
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
