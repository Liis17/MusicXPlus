# Архитектура MusicXPlus

[[Index|К началу]]

Клиент получает каталог и источники звука у музыкальных сервисов. Собственный сервер координирует слушателей и принимает метрики. Сайт отдельно раздаёт страницу загрузки.

## Проекты

В `client-dotnet/MusicX.sln` входят восемь проектов из `client-dotnet/` и сервер из `server-dotnet/`. Сервер ссылается на `client-dotnet/MusicX.Shared`, а через него использует `client-dotnet/SignalR.Protobuf`. Для [[Delivery/Build|сборки сервера]] нужны оба каталога. Сайт в `MusicX.Site/` собирается отдельно.

| Проект | Стек и назначение | Зависимости внутри репозитория |
|---|---|---|
| `client-dotnet/MusicX/MusicX.csproj` | WPF, .NET 10 для Windows. Окна, команды и плеер | MusicX.Core, FFMediaToolkit, IF.Lastfm.Core, PsCompiler при сборке |
| `client-dotnet/MusicX.Core/MusicX.Core.csproj` | .NET 10. Клиенты VK, Boom, сервера и Discord | MusicX.Shared, DiscordRPC |
| `server-dotnet/MusicX.Server/MusicX.Server.csproj` | ASP.NET Core 10. HTTP, Razor и SignalR | MusicX.Shared |
| `client-dotnet/MusicX.Shared/MusicX.Shared.csproj` | .NET 10. Модели треков и сессий, регистрация типов | SignalR.Protobuf |
| `client-dotnet/SignalR.Protobuf/SignalR.Protobuf.csproj` | .NET 10. Бинарный протокол SignalR | Используется через MusicX.Shared |
| `client-dotnet/DiscordRPC/DiscordRPC.csproj` | .NET Standard 2.0. Связь с клиентом Discord | Вызывается из MusicX.Core |
| `client-dotnet/FFMediaToolkit/FFMediaToolkit.csproj` | .NET Standard 2.0 и 2.1. Работа с FFmpeg | Используется источниками звука MusicX |
| `client-dotnet/IF.Lastfm.Core/IF.Lastfm.Core.csproj` | .NET 10. API Last.fm и скробблинг | Сервисы регистрирует MusicX |
| `client-dotnet/PsCompiler/PsCompiler.csproj` | Консольная утилита .NET 10 для шейдеров | Зависимость сборки MusicX |
| `MusicX.Site/musicx-site/package.json` | React 18, UIkit, react-scripts | Отдельный [[Delivery/Site|сайт]] |

## Клиент на Rust

В `client-rust/` находится отдельное приложение на Rust и GPUI. Для запуска из этого каталога выполни `cargo run --locked`. В Windows `client-rust/.cargo/run.ps1` копирует результат сборки Cargo в `MusicX+.exe` и запускает его. Сборка не зависит от решения .NET.

`client-rust/src/main.rs` открывает окно размером 1280×720 по центру рабочей области основного экрана. Клиент восстанавливает сессию или показывает вход по QR-коду. В Windows 11 окно и заголовок используют общий фон Mica. Системное имя окна — `MusicX+`. В заголовке видны только кнопки управления. За них и за перетаскивание отвечает `WindowControlArea`.

При смене темы Windows новая палитра проходит по окну слева направо за 550 мс. Цветная полоса за содержимым окна наиболее насыщена в центре волны и плавно исчезает по краям. `UISettings` задаёт оттенок системного акцента для ссылок.

По умолчанию крестик скрывает окно в системном трее. Щелчок по значку возвращает окно. Для полного выхода нажми Shift при щелчке по крестику или Ctrl+Q в активном окне. За работу с треем отвечает `client-rust/src/tray.rs`. Значок приложения и трея встроен из `client-rust/musicx.ico`, копии `client-dotnet/MusicX/StoreLogo.scale-400.ico`.

После входа `client-rust/src/desktop.rs` показывает «Мою музыку». Вкладки треков, исполнителей и альбомов используют загруженные метаданные. Ctrl+F включает поиск по названию, исполнителю и альбому. Нажатие на исполнителя или альбом открывает его треки. Сердце сохраняет пару идентификаторов владельца и трека в `%LOCALAPPDATA%\MusicXPlus\favorites-<id>.json` для текущего аккаунта. Избранное локальное, без изменений в VK.

Нажатие на профиль открывает его параметры, обновление данных и выход. В «Настройках» можно изменить язык, плотность списка, анимации и поведение крестика. Приложение хранит настройки, включая скрытие имени и фотографии в боковой панели, в `%LOCALAPPDATA%\MusicXPlus\settings.json`. Язык хранится отдельно.

Строки интерфейса собраны в `client-rust/src/i18n.rs`. Для каждого поля `Strings` заполняй оба словаря, `RU` и `EN`. По умолчанию используется русский язык. Переключатель рядом с «Помощью» сохраняет код `ru` или `en` в `%LOCALAPPDATA%\MusicXPlus\language.txt`.

При смене языка `client-rust/src/scramble.rs` на 400 мс подменяет буквы перевода случайными пиксельными знаками. Каждая буква проявляется в своё время. Повторный выбор запускает переход заново для последнего выбранного языка.

При [[Desktop/Startup#Вход по QR в Rust|входе по QR-коду]] модуль `client-rust/src/auth.rs` получает сессию VK ID, а `client-rust/src/library.rs` запрашивает профиль и список треков напрямую у VK. Сессия хранится в диспетчере учётных данных Windows.

## Как проходит действие пользователя в WPF

1. [[Desktop/Startup|Клиент]] собирает контейнер зависимостей и открывает выбор аккаунта либо главное окно.
2. [[Desktop/Playback|Плеер]] получает плейлист, формирует очередь и открывает источник трека. На смену трека реагируют [[Desktop/Integrations|интеграции]].
3. Владелец [[Backend/ListenTogether|сессии]] передаёт сведения о треке и состояние воспроизведения через [[Backend/Server|сервер]]. Слушатели воспроизводят трек у себя.

## Границы изменений

При изменении модели трека проверь сериализацию состояния клиента и сетевые контракты. При изменении поставки сверь [[Delivery/Build|настройки сборки]] и адрес назначения релиза. Владелец форка ограничил работу репозиторием `Liis17/MusicXPlus`.
