# Запуск и вход

[[Index|К началу]]

## VK ID в Rust

Для MusicX+ задан публичный ID `55005249`. В [кабинете VK ID](https://id.vk.ru/business/go) для локальной проверки нужны платформа Web, базовый домен `localhost` и доверенный адрес `http://localhost/musicx/callback`. Запуск из `client-rust/` через `cargo run --locked`. Для другой регистрации задай в PowerShell `$env:MUSICX_VK_CLIENT_ID` с её числовым ID. Секретный ключ не требуется.

В `client-rust/src/auth.rs` вход использует [код авторизации VK ID с PKCE](https://id.vk.ru/about/business/go/docs/ru/vkid/latest/vk-id/connection/start-integration/auth-without-sdk/auth-without-sdk-web). Способ подтверждения, включая доступность QR, определяет страница VK в браузере. Пока окно ждёт ответ, порт 80 должен быть свободен на обоих адресах петли обратной связи, `127.0.0.1` и `::1`. Отмена и тайм-аут в пять минут закрывают обработчик. Приложение сверяет `state` при возврате и обмене кода, затем проверяет идентификатор профиля через `user_info`.

`client-rust/src/credentials.rs` хранит refresh-токен, ID устройства и пользователя в диспетчере учётных данных Windows под именем `MusicX+/VKID/<ID приложения>`. При запуске и перед истечением сессии клиент запрашивает новую пару токенов. Выход удаляет локальную запись и оставляет браузерный вход в VK без изменений. Для музыкальных методов понадобится отдельный доступ от VK.

Для проверки без аккаунта выполни `cargo test --locked -- --include-ignored`. Два дополнительных теста занимают локальный порт 80 на время проверки и создают отдельную временную запись с тестовыми данными в хранилище Windows.

## Выбор окна в WPF

В `client-dotnet/MusicX/App.xaml.cs` метод `App.OnStartup` вне Debug запускает Velopack и проверяет наличие другого экземпляра. При повторном запуске клиент передаёт аргументы работающему экземпляру, активирует его окно и завершает новый процесс. Для обычного запуска после проверки версии Windows открывается `StartingWindow`.

В `client-dotnet/MusicX/Views/StartingWindow.xaml.cs` собирается контейнер. `PlayerService`, `VkService` и клиентский `ListenTogetherService` живут как singleton, `LoginViewModel` создаётся при запросе. Здесь проверяй регистрацию новых зависимостей.

## Состояние аккаунта

- `client-dotnet/MusicX/Services/ConfigService.cs` читает и сохраняет конфигурацию в пользовательской папке приложения. Не переноси токены или содержимое личной конфигурации в заметки.
- При сохранённом входе стартовое окно передаёт токен в `VkService.SetTokenAsync`. После открытия `RootWindow` аргумент приглашения может запустить [[Backend/ListenTogether|совместное прослушивание]].
- Выбор аккаунта проходит через `AccountsWindow`. В `client-dotnet/MusicX/ViewModels/Login/LoginViewModel.cs` команда входа обращается к `IVkApiAuthAsync`. Запросы подтверждения направляются в соответствующий интерфейс пароля, passkey или одноразового кода. Результат сообщает `LoggedIn`.
- Капчу обрабатывает `client-dotnet/MusicX/Services/CaptchaSolverService.cs`. Браузерный вариант использует `client-dotnet/MusicX/Views/Modals/BrowserCaptchaModal.xaml`.

При изменениях входа проверь сохранённый аккаунт, повторный запрос подтверждения и закрытие окна при ошибке.
