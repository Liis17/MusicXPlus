# Запуск и вход

[[Index|К началу]]

## Выбор окна

В `client-dotnet/MusicX/App.xaml.cs` метод `App.OnStartup` вне Debug запускает Velopack и проверяет наличие другого экземпляра. При повторном запуске клиент передаёт аргументы работающему экземпляру, активирует его окно и завершает новый процесс. Для обычного запуска после проверки версии Windows открывается `StartingWindow`.

В `client-dotnet/MusicX/Views/StartingWindow.xaml.cs` собирается контейнер. `PlayerService`, `VkService` и клиентский `ListenTogetherService` живут как singleton, `LoginViewModel` создаётся при запросе. Здесь проверяй регистрацию новых зависимостей.

## Состояние аккаунта

- `client-dotnet/MusicX/Services/ConfigService.cs` читает и сохраняет конфигурацию в пользовательской папке приложения. Не переноси токены или содержимое личной конфигурации в заметки.
- При сохранённом входе стартовое окно передаёт токен в `VkService.SetTokenAsync`. После открытия `RootWindow` аргумент приглашения может запустить [[Backend/ListenTogether|совместное прослушивание]].
- Выбор аккаунта проходит через `AccountsWindow`. В `client-dotnet/MusicX/ViewModels/Login/LoginViewModel.cs` команда входа обращается к `IVkApiAuthAsync`. Запросы подтверждения направляются в соответствующий интерфейс пароля, passkey или одноразового кода. Результат сообщает `LoggedIn`.
- Капчу обрабатывает `client-dotnet/MusicX/Services/CaptchaSolverService.cs`. Браузерный вариант использует `client-dotnet/MusicX/Views/Modals/BrowserCaptchaModal.xaml`.

При изменениях входа проверь сохранённый аккаунт, повторный запрос подтверждения и закрытие окна при ошибке.
