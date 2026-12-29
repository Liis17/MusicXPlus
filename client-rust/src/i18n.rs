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
    pub login: &'static str,
    pub qr_check: &'static str,
    pub qr_hint: &'static str,
    pub qr_paste: &'static str,
    pub qr_checking: &'static str,
    pub qr_no_image: &'static str,
    pub qr_invalid: &'static str,
    pub qr_missing: &'static str,
    pub qr_found: &'static str,
    pub qr_separate: &'static str,
    pub back: &'static str,
    pub waiting: &'static str,
    pub reply: &'static str,
    pub cancel: &'static str,
    pub preparing: &'static str,
    pub profile: &'static str,
    pub media: &'static str,
    pub tracks: &'static str,
    pub empty: &'static str,
    pub unsupported: &'static str,
    pub restricted: &'static str,
    pub unavailable: &'static str,
    pub logout: &'static str,
    pub retry: &'static str,
    pub port: &'static str,
    pub timeout: &'static str,
    pub denied: &'static str,
    pub network: &'static str,
    pub invalid: &'static str,
    pub storage: &'static str,
    pub signup: &'static str,
    pub help: &'static str,
    pub switch_to: &'static str,
    pub notice: &'static str,
}

const RU: Strings = Strings {
    title: "Вход через VK ID",
    intro: "Подтвердите вход на странице VK в браузере. Если доступен QR-код, отсканируйте его телефоном.",
    login: "Войти через VK ID",
    qr_check: "Проверить QR-код",
    qr_hint: "Скопируйте снимок с QR-кодом. Проверка проходит на этом компьютере.",
    qr_paste: "Вставить скриншот",
    qr_checking: "Ищем QR-код…",
    qr_no_image: "В буфере обмена нет изображения. Сделайте снимок с помощью Win+Shift+S.",
    qr_invalid: "Не удалось прочитать снимок. Выделите только область с QR-кодом.",
    qr_missing: "QR-код не найден. Скопируйте его целиком вместе с белыми полями.",
    qr_found: "QR-код найден",
    qr_separate: "Снимок остался на компьютере. Вход через VK ID откроется отдельно в браузере без передачи кода.",
    back: "Назад",
    waiting: "Завершите вход в браузере и вернитесь в MusicX+.",
    reply: "Вернитесь в MusicX+. Эту вкладку можно закрыть.",
    cancel: "Отменить",
    preparing: "Подготовка",
    profile: "Загружаем профиль…",
    media: "Загружаем фото и треки…",
    tracks: "Мои треки",
    empty: "В вашей музыке пока нет треков.",
    unsupported: "Загрузка треков через VK ID пока недоступна в MusicX+.",
    restricted: "VK не предоставил приложению доступ к вашей музыке.",
    unavailable: "Не удалось загрузить треки из VK.",
    logout: "Выйти из MusicX+",
    retry: "Повторить",
    port: "Не удалось открыть localhost на порту 80. Проверьте, свободен ли порт.",
    timeout: "Время ожидания истекло. Начните вход заново.",
    denied: "Вход отменён или сессия истекла. Войдите снова.",
    network: "Не удалось подключиться к VK ID. Проверьте соединение.",
    invalid: "VK ID не подтвердил вход. Проверьте ID приложения и адрес возврата.",
    storage: "Ошибка диспетчера учётных данных Windows. Проверьте доступ к хранилищу.",
    signup: "Создать аккаунт",
    help: "Помощь",
    switch_to: "English",
    notice: "Music X и MusicX+ не связаны с компанией VK и не одобрены ею.",
};

const EN: Strings = Strings {
    title: "Sign in with VK ID",
    intro: "Confirm sign-in on the VK page in your browser. If a QR code appears, scan it with your phone.",
    login: "Sign in with VK ID",
    qr_check: "Check a QR code",
    qr_hint: "Copy a screenshot containing a QR code. The check runs on this computer.",
    qr_paste: "Paste screenshot",
    qr_checking: "Looking for a QR code…",
    qr_no_image: "No image on the clipboard. Use Win+Shift+S to take a screenshot.",
    qr_invalid: "Couldn’t read the screenshot. Capture just the area around the QR code.",
    qr_missing: "No QR code found. Copy the entire code with its white margins.",
    qr_found: "QR code found",
    qr_separate: "The screenshot stayed on this computer. VK ID sign-in opens separately in your browser without sending the code.",
    back: "Back",
    waiting: "Finish signing in in your browser, then return to MusicX+.",
    reply: "Return to MusicX+. You can close this tab.",
    cancel: "Cancel",
    preparing: "Getting ready",
    profile: "Loading your profile…",
    media: "Loading your photo and tracks…",
    tracks: "My tracks",
    empty: "Your music library is empty.",
    unsupported: "Loading tracks through VK ID is currently unavailable in MusicX+.",
    restricted: "VK hasn’t granted this app access to your music.",
    unavailable: "Couldn’t load your tracks from VK.",
    logout: "Sign out of MusicX+",
    retry: "Try again",
    port: "Could not listen on localhost. Check that port 80 is available.",
    timeout: "Sign-in timed out. Please start again.",
    denied: "Sign-in was cancelled or the session expired. Sign in again.",
    network: "Could not reach VK ID. Check your connection.",
    invalid: "VK ID could not verify sign-in. Check the app ID and redirect URL.",
    storage: "Windows Credential Manager failed. Check access to your credentials.",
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
