use std::{fs, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    Russian,
    English,
}

#[cfg_attr(
    target_os = "macos",
    allow(dead_code, reason = "Some settings exist only on Windows")
)]
pub struct Strings {
    pub title: &'static str,
    pub qr_hint: &'static str,
    pub qr_session_expired: &'static str,
    pub qr_session_rejected: &'static str,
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
    pub code_confirming: &'static str,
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
    pub logout_account: &'static str,
    pub logout_question: &'static str,
    pub logout_details: &'static str,
    pub close_app: &'static str,
    pub quit_question: &'static str,
    pub quit_details: &'static str,
    pub refresh: &'static str,
    pub retry: &'static str,
    pub qr_login: &'static str,
    pub timeout: &'static str,
    pub invalid: &'static str,
    pub session_expired: &'static str,
    pub music_denied: &'static str,
    pub network: &'static str,
    pub denied: &'static str,
    pub switch_to: &'static str,
    pub music: &'static str,
    pub queue: &'static str,
    pub now_playing: &'static str,
    pub up_next: &'static str,
    pub empty_queue: &'static str,
    pub select_track: &'static str,
    pub loading_track: &'static str,
    pub no_source: &'static str,
    pub track_restricted: &'static str,
    pub track_unavailable: &'static str,
    pub dismiss: &'static str,
    pub track_load_error: &'static str,
    #[cfg(windows)]
    pub track_format_error: &'static str,
    pub track_timeout: &'static str,
    #[cfg(target_os = "macos")]
    pub no_engine: &'static str,
    pub device_error: &'static str,
    pub profile: &'static str,
    pub settings: &'static str,
    pub all_tracks: &'static str,
    pub playlists: &'static str,
    pub for_you: &'static str,
    pub similar_to: &'static str,
    pub no_playlists: &'static str,
    pub no_tracks: &'static str,
    pub loading_list: &'static str,
    pub list_error: &'static str,
    pub like_error: &'static str,
    pub equalizer: &'static str,
    pub equalizer_reset: &'static str,
    pub equalizer_stream: &'static str,
    pub album_fallback: &'static str,
    pub artists: &'static str,
    pub albums: &'static str,
    pub search: &'static str,
    pub search_similar: &'static str,
    pub search_settings: &'static str,
    pub search_profile: &'static str,
    pub search_vk: &'static str,
    pub search_page: &'static str,
    pub results_for: &'static str,
    pub no_results: &'static str,
    pub no_albums: &'static str,
    pub account: &'static str,
    pub signed_in_as: &'static str,
    pub renewal: &'static str,
    pub local: &'static str,
    pub app: &'static str,
    pub appearance: &'static str,
    pub language: &'static str,
    pub compact: &'static str,
    pub compact_hint: &'static str,
    pub animations: &'static str,
    pub animations_hint: &'static str,
    pub playback: &'static str,
    pub application: &'static str,
    pub tray_icon: &'static str,
    pub tray_icon_hint: &'static str,
    pub icon_color: &'static str,
    pub icon_white: &'static str,
    pub icon_black: &'static str,
    pub autostart: &'static str,
    pub autostart_hint: &'static str,
    pub start_off: &'static str,
    pub start_window: &'static str,
    pub start_tray: &'static str,
    pub normalize: &'static str,
    pub normalize_hint: &'static str,
    #[cfg(target_os = "macos")]
    pub hide_app: &'static str,
    #[cfg(target_os = "macos")]
    pub quit_app: &'static str,
    #[cfg(target_os = "macos")]
    pub window_menu: &'static str,
    #[cfg(target_os = "macos")]
    pub minimize: &'static str,
    pub hide_on_close: &'static str,
    pub hide_on_close_hint: &'static str,
    pub show_window: &'static str,
    pub close_window: &'static str,
    #[cfg(windows)]
    pub previous_track: &'static str,
    #[cfg(windows)]
    pub play: &'static str,
    #[cfg(windows)]
    pub pause: &'static str,
    #[cfg(windows)]
    pub next_track: &'static str,
    pub on: &'static str,
    pub off: &'static str,
    pub session_save_error: &'static str,
    pub session_read_error: &'static str,
    pub session_clear_error: &'static str,
    pub storage_error: &'static str,
    pub update: &'static str,
    pub update_row: &'static str,
    pub update_available: &'static str,
    pub update_latest: &'static str,
    pub update_checking: &'static str,
    pub update_ready: &'static str,
    pub update_loading: &'static str,
    pub update_network: &'static str,
    pub update_folder: &'static str,
    pub update_damaged: &'static str,
    pub update_restart: &'static str,
    pub update_install: &'static str,
    pub update_check: &'static str,
    pub update_page: &'static str,
    pub page_error: &'static str,
    pub notice: &'static str,
}

const fn platform_text(windows: &'static str, macos: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        macos
    } else {
        windows
    }
}

const RU: Strings = Strings {
    title: "Вход в MusicX+",
    qr_session_expired: "Сессия истекла. Отсканируйте QR-код в приложении VK, чтобы войти снова.",
    qr_session_rejected: "VK отклонил сохранённый вход. Отсканируйте QR-код в приложении VK.",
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
    code_confirming: "Подтверждаем вход…",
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
    logout: "Выйти",
    logout_account: "Выйти из аккаунта",
    logout_question: "Выйти из аккаунта?",
    logout_details: "Музыка остановится. Чтобы вернуться, нужно будет снова войти по QR-коду.",
    close_app: "Закрыть приложение",
    quit_question: "Закрыть приложение?",
    quit_details: "Музыка остановится, и MusicX+ полностью закроется.",
    refresh: "Обновить",
    retry: "Повторить",
    qr_login: "Войти по QR-коду",
    timeout: "VK не ответил вовремя. Повторите запрос.",
    invalid: "VK отклонил сессию. Войдите снова.",
    session_expired: "Срок действия сессии истёк. Войдите снова.",
    music_denied: "Профиль открыт, но VK отклонил запрос музыки.",
    network: "Не удалось загрузить профиль VK. Попробуйте ещё раз.",
    denied: "VK не разрешил получить профиль с этим токеном.",
    switch_to: "English",
    music: "Моя музыка",
    queue: "Очередь",
    now_playing: "Сейчас играет",
    up_next: "Далее",
    empty_queue: "Выберите трек в «Моей музыке»",
    select_track: "Выберите трек",
    loading_track: "Загрузка трека…",
    no_source: "Нет ссылки на трек",
    track_restricted: "VK ограничил доступ к этому треку.",
    track_unavailable: "Трек недоступен",
    dismiss: "Понятно",
    track_load_error: "Ошибка загрузки трека",
    #[cfg(windows)]
    track_format_error: "Формат не поддерживается",
    track_timeout: "Время загрузки истекло",
    #[cfg(target_os = "macos")]
    no_engine: "Звук пока недоступен",
    device_error: "Ошибка воспроизведения",
    profile: "Профиль",
    settings: "Настройки",
    all_tracks: "Треки",
    playlists: "Плейлисты",
    for_you: "Для вас",
    similar_to: "Похожие на",
    no_playlists: "У вас пока нет плейлистов.",
    no_tracks: "В этой подборке пока нет треков.",
    loading_list: "Загружаем из VK…",
    list_error: "Не удалось загрузить список из VK.",
    like_error: "Лайк не изменён",
    equalizer: "Эквалайзер",
    equalizer_reset: "Сбросить",
    equalizer_stream: "На этот поток не действует",
    album_fallback: "Показаны треки из вашей музыки.",
    artists: "Исполнители",
    albums: "Альбомы",
    search: "Поиск в моей музыке",
    search_similar: "Поиск в подборке",
    search_settings: "Поиск в настройках",
    search_profile: "Поиск в профиле",
    search_vk: "Поиск в VK",
    search_page: "Поиск",
    results_for: "Результаты по запросу",
    no_results: "Ничего не найдено",
    no_albums: "В загруженных треках нет альбомов.",
    account: "Аккаунт VK",
    signed_in_as: "Вход выполнен как",
    renewal: "Автопродление входа",
    local: "Только на этом устройстве",
    app: "Настройки приложения",
    appearance: "Оформление",
    language: "Язык приложения",
    compact: "Компактный список",
    compact_hint: "Показывать больше треков в окне",
    animations: "Анимации",
    animations_hint: "Переходы, боковая панель, прокрутка, смена темы и языка",
    playback: "Воспроизведение",
    application: "Приложение",
    tray_icon: "Значок в трее",
    tray_icon_hint: "Белый или чёрный подойдёт к вашей панели задач",
    icon_color: "Цветной",
    icon_white: "Белый",
    icon_black: "Чёрный",
    autostart: "Запускать вместе с компьютером",
    autostart_hint: "Открывать MusicX+ при входе в систему: с окном или в трее",
    start_off: "Выкл.",
    start_window: "С окном",
    start_tray: "В трее",
    normalize: "Нормализация громкости",
    normalize_hint: "Выравнивает громкость треков. Если выключено, каждый трек звучит так, как задумано при мастеринге.",
    #[cfg(target_os = "macos")]
    hide_app: "Скрыть MusicX+",
    #[cfg(target_os = "macos")]
    quit_app: "Завершить MusicX+",
    #[cfg(target_os = "macos")]
    window_menu: "Окно",
    #[cfg(target_os = "macos")]
    minimize: "Свернуть",
    hide_on_close: platform_text(
        "Продолжать воспроизведение после закрытия окна",
        "Скрывать при закрытии окна",
    ),
    hide_on_close_hint: platform_text(
        "MusicX+ сворачивается в системный трей. Выйти можно через меню трея или по Ctrl+Q.",
        "⌘Q завершает MusicX+",
    ),
    show_window: platform_text("Развернуть", "Показать MusicX+"),
    close_window: "Закрыть",
    #[cfg(windows)]
    previous_track: "Назад",
    #[cfg(windows)]
    play: "Воспроизвести",
    #[cfg(windows)]
    pause: "Пауза",
    #[cfg(windows)]
    next_track: "Далее",
    on: "Вкл.",
    off: "Откл.",
    session_save_error: platform_text(
        "Windows не сохранила сессию. При следующем запуске может понадобиться повторный вход.",
        "Не удалось сохранить сессию в Связке ключей. При следующем запуске может понадобиться повторный вход.",
    ),
    session_read_error: platform_text(
        "Не удалось прочитать сессию из хранилища Windows. Повторите попытку или войдите заново.",
        "Не удалось прочитать сессию из Связки ключей. Повторите попытку или войдите заново.",
    ),
    session_clear_error: platform_text(
        "Windows не удалось удалить сохранённую сессию. Повторите выход.",
        "Не удалось удалить сессию из Связки ключей. Повторите выход.",
    ),
    storage_error: "Не удалось сохранить изменения на диске.",
    update: "Обновление",
    update_row: "Версия MusicX+",
    update_available: "Доступна",
    update_latest: "Установлена последняя версия",
    update_checking: "Проверяем наличие новой версии…",
    update_ready: "Приложение скачает новую версию и перезапустится",
    update_loading: "Скачиваем. После загрузки приложение перезапустится",
    update_network: "Не удалось связаться с GitHub. Проверьте подключение к сети",
    update_folder: if cfg!(target_os = "macos") {
        "Перенесите MusicX+ в папку «Программы», откройте и попробуйте ещё раз"
    } else {
        "Приложение не может заменить свой файл. Скачайте новую версию вручную"
    },
    update_damaged: "Файл скачался с ошибкой. Попробуйте ещё раз",
    update_restart: "Новая версия установлена. Закройте приложение и откройте снова",
    update_install: "Обновить",
    update_check: "Проверить",
    update_page: "Открыть страницу",
    page_error: "Не удалось загрузить следующую страницу.",
    notice: "Music X и MusicX+ не связаны с компанией VK и не одобрены ею.",
};

const EN: Strings = Strings {
    title: "Sign in to MusicX+",
    qr_session_expired: "Your session expired. Scan the QR code in the VK app to sign in again.",
    qr_session_rejected: "VK rejected the saved session. Scan the QR code in the VK app to sign in again.",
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
    code_confirming: "Confirming the sign-in…",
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
    logout: "Sign out",
    logout_account: "Sign out",
    logout_question: "Sign out?",
    logout_details: "The music will stop. To come back, you will need to sign in with a QR code again.",
    close_app: "Quit the app",
    quit_question: "Quit the app?",
    quit_details: "The music will stop and MusicX+ will close completely.",
    refresh: "Refresh",
    retry: "Retry",
    qr_login: "Sign in with a QR code",
    timeout: "VK didn’t respond in time. Try again.",
    invalid: "VK rejected the session. Sign in again.",
    session_expired: "Your session expired. Sign in again.",
    music_denied: "VK rejected the music request. Your profile is still signed in.",
    network: "Couldn’t load your VK profile. Try again.",
    denied: "VK denied profile access for this token.",
    switch_to: "Русский",
    music: "My music",
    queue: "Queue",
    now_playing: "Now playing",
    up_next: "Up next",
    empty_queue: "Select a track in My music",
    select_track: "Select a track",
    loading_track: "Loading track…",
    no_source: "No playback link",
    track_restricted: "VK has restricted access to this track.",
    track_unavailable: "Track unavailable",
    dismiss: "Got it",
    track_load_error: "Couldn’t load track",
    #[cfg(windows)]
    track_format_error: "Unsupported format",
    track_timeout: "Playback timed out",
    #[cfg(target_os = "macos")]
    no_engine: "Audio unavailable",
    device_error: "Playback error",
    profile: "Profile",
    settings: "Settings",
    all_tracks: "Tracks",
    playlists: "Playlists",
    for_you: "For you",
    similar_to: "Similar to",
    no_playlists: "You have no playlists yet.",
    no_tracks: "No tracks in this collection yet.",
    loading_list: "Loading from VK…",
    list_error: "Couldn’t load this list from VK.",
    like_error: "Like not changed",
    equalizer: "Equalizer",
    equalizer_reset: "Reset",
    equalizer_stream: "Has no effect on this stream",
    album_fallback: "Showing tracks from your library.",
    artists: "Artists",
    albums: "Albums",
    search: "Search my music",
    search_similar: "Search this mix",
    search_settings: "Search settings",
    search_profile: "Search profile",
    search_vk: "Search VK",
    search_page: "Search",
    results_for: "Results for",
    no_results: "No results",
    no_albums: "No albums in the loaded tracks.",
    account: "VK account",
    signed_in_as: "Signed in as",
    renewal: "Automatic sign-in renewal",
    local: "On this device only",
    app: "App settings",
    appearance: "Appearance",
    language: "App language",
    compact: "Compact list",
    compact_hint: "Fit more tracks in the window",
    animations: "Animations",
    animations_hint: "Transitions, sidebar, scrolling, theme and language changes",
    playback: "Playback",
    application: "Application",
    tray_icon: "Tray icon",
    tray_icon_hint: "White or black can suit your taskbar better",
    icon_color: "Color",
    icon_white: "White",
    icon_black: "Black",
    autostart: "Start with the computer",
    autostart_hint: "Open MusicX+ when you sign in to Windows: with a window or in the tray",
    start_off: "Off",
    start_window: "With a window",
    start_tray: "In the tray",
    normalize: "Volume normalization",
    normalize_hint: "Evens out the volume of tracks. When off, each track sounds as it was mastered.",
    #[cfg(target_os = "macos")]
    hide_app: "Hide MusicX+",
    #[cfg(target_os = "macos")]
    quit_app: "Quit MusicX+",
    #[cfg(target_os = "macos")]
    window_menu: "Window",
    #[cfg(target_os = "macos")]
    minimize: "Minimize",
    hide_on_close: platform_text(
        "Keep playing after the window is closed",
        "Hide when closing the window",
    ),
    hide_on_close_hint: platform_text(
        "MusicX+ goes to the system tray. Quit from the tray menu or with Ctrl+Q.",
        "⌘Q quits MusicX+",
    ),
    show_window: platform_text("Restore", "Show MusicX+"),
    close_window: "Close",
    #[cfg(windows)]
    previous_track: "Previous",
    #[cfg(windows)]
    play: "Play",
    #[cfg(windows)]
    pause: "Pause",
    #[cfg(windows)]
    next_track: "Next",
    on: "On",
    off: "Off",
    session_save_error: platform_text(
        "Windows could not save the session. You may need to sign in again on restart.",
        "Could not save the session to Keychain. You may need to sign in again on restart.",
    ),
    session_read_error: platform_text(
        "Could not read the session from Windows. Try again or sign in again.",
        "Could not read the session from Keychain. Try again or sign in again.",
    ),
    session_clear_error: platform_text(
        "Could not remove the saved session from Windows. Try signing out again.",
        "Could not remove the session from Keychain. Try signing out again.",
    ),
    storage_error: "Could not save changes to disk.",
    update: "Update",
    update_row: "MusicX+ version",
    update_available: "Update to",
    update_latest: "The latest version is installed",
    update_checking: "Checking for a new version…",
    update_ready: "The app will download the new version and restart",
    update_loading: "Downloading. The app will restart afterwards",
    update_network: "Could not reach GitHub. Check your network connection",
    update_folder: if cfg!(target_os = "macos") {
        "Move MusicX+ to the Applications folder, open it and try again"
    } else {
        "The app cannot replace its own file. Download the new version manually"
    },
    update_damaged: "The file was damaged while downloading. Try again",
    update_restart: "The new version is installed. Quit the app and open it again",
    update_install: "Update",
    update_check: "Check",
    update_page: "Open the page",
    page_error: "Could not load the next page.",
    notice: "Music X and MusicX+ are not affiliated with or endorsed by VK.",
};

impl Language {
    pub fn track_count(self, count: usize) -> String {
        let noun = match self {
            Self::English if count == 1 => "track",
            Self::English => "tracks",
            Self::Russian if (11..=14).contains(&(count % 100)) => "треков",
            Self::Russian => match count % 10 {
                1 => "трек",
                2..=4 => "трека",
                _ => "треков",
            },
        };
        format!("{count} {noun}")
    }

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
        Some(crate::paths::data()?.join("language.txt"))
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
    fn track_counts_follow_the_selected_language() {
        assert_eq!(Language::Russian.track_count(21), "21 трек");
        assert_eq!(Language::Russian.track_count(103), "103 трека");
        assert_eq!(Language::Russian.track_count(111), "111 треков");
        assert_eq!(Language::English.track_count(1), "1 track");
        assert_eq!(Language::English.track_count(2), "2 tracks");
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
