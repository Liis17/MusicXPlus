# Сервер MusicX

[[Index|К началу]]

В `server-dotnet/MusicX.Server/Program.cs` приложение ASP.NET Core слушает порт 2024 на localhost в Debug и на всех интерфейсах в Release. Здесь регистрируются контроллеры, JWT, SignalR, сервисы сессий и клиент InfluxDB.

| Маршрут | Поведение и источник |
|---|---|
| `GET /healthz` | Проверка состояния приложения. |
| `POST /token` | Принимает числовой идентификатор в теле запроса и выдаёт JWT. Обработчик допускает анонимный вызов. Не считай сам факт выдачи подтверждением владения аккаунтом VK. |
| `/hubs/listen` | Требует авторизации. См. [[Backend/ListenTogether]]. |
| `/connect?id=…` | `server-dotnet/MusicX.Server/Controllers/ConnectController.cs` отклоняет пустой идентификатор, а вне Debug проверяет владельца сессии. Страница `server-dotnet/MusicX.Server/Views/Connect/Index.cshtml` открывает приглашение в клиенте. |
| `/radio` | `server-dotnet/MusicX.Server/Controllers/RadioController.cs` обслуживает список станций, создание, удаление и загрузку обложки. Клиент находится в `client-dotnet/MusicX.Core/Services/UserRadioService.cs`. Создание и удаление используют GET, поэтому не вызывай их для проверки доступности. |
| `POST /metrics/…/report` | `server-dotnet/MusicX.Server/Controllers/MetricsController.cs` принимает событие и пишет метрики через InfluxDB. |

## Конфигурация

Проверь секцию `Jwt` и строку подключения `influxdb` в конфигурации `server-dotnet/MusicX.Server/appsettings.json` с учётом окружения. Значения секретов не копируй.

## Сборка и контейнеры

Команды для [[Delivery/Build|локальной сборки]] запускаются из `server-dotnet`. Для Docker контекстом служит корень репозитория, поскольку `server-dotnet/Dockerfile` копирует общие библиотеки из `client-dotnet/`.

`docker-compose.yml` связывает сервер, InfluxDB, [[Delivery/Site|сайт]] и Traefik. Конфигурация InfluxDB подключается из `server-dotnet/influxdb-config.yml`, данные хранятся в томе.
