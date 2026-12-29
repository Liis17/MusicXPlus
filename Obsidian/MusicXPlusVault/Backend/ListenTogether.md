# Совместное прослушивание

[[Index|К началу]]

## От приглашения до воспроизведения

1. `client-dotnet/MusicX.Core/Services/BackendConnectionService.cs` задаёт адрес сервера и получает токен. Клиент в `client-dotnet/MusicX.Core/Services/ListenTogetherService.cs` подключается к `/hubs/listen` с этим токеном.
2. `StartPlaySession` в `server-dotnet/MusicX.Server/Hubs/ListenTogetherHub.cs` возвращает идентификатор созданной сессии либо пустой результат. Клиент формирует ссылку на [[Backend/Server|страницу приглашения]].
3. Слушатель передаёт `SessionId` в `JoinPlaySession`. Состав участников хранит `SessionService` из `server-dotnet/MusicX.Server/Services/SessionManager.cs` в словаре в памяти процесса. Перезапуск сервера сбрасывает сессии.
4. [[Desktop/Integrations|Обработчик владельца]] отправляет трек и изменения позиции или паузы. Серверный `server-dotnet/MusicX.Server/Services/ListenTogetherService.cs` уведомляет участников через SignalR. Клиент поднимает события `TrackChanged` и `PlayStateChanged`.
5. Выход слушателя и остановка сессии владельцем — разные операции. При обрыве соединения хаб также вызывает обработчик отключения.

## Совместимость

Названия вызовов на клиенте определены в `client-dotnet/MusicX.Core/Models/ListenTogetherMethods.cs`, обратные вызовы — в `client-dotnet/MusicX.Shared/ListenTogether/Callbacks.cs`. Сверяй их с методами хаба и отправкой событий на сервере.

`client-dotnet/MusicX.Shared/Extensions/HubBuilderExtensions.cs` регистрирует числовые идентификаторы типов для обеих сторон. Сохраняй назначение существующих номеров. `client-dotnet/MusicX.Shared/ListenTogether/PlayState.cs` передаёт позицию и флаг паузы. `client-dotnet/SignalR.Protobuf/ProtobufProtocol.cs` использует бинарный формат и принимает только свою версию протокола (3).
