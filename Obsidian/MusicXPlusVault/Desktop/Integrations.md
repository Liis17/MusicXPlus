# События воспроизведения

[[Index|К началу]]

В `client-dotnet/MusicX/Services/Player/TrackStats/ITrackStatsListener.cs` разделены смена трека и изменение состояния текущего трека. При изменении [[Desktop/Playback|очереди]] проверяй оба события. Предыдущий трек при первом запуске может отсутствовать.

| Получатель | Что проверять |
|---|---|
| Last.fm | `client-dotnet/MusicX/Services/Player/TrackStats/LastFmStats.cs` учитывает наличие сессии Last.fm и разрешение на скробблинг. Сведения о предыдущем прослушивании и статус текущего трека отправляются отдельно. API находится в `client-dotnet/IF.Lastfm.Core/Api/LastfmClient.cs`, регистрации `IScrobbler` и `ITrackApi` — в `client-dotnet/MusicX/Views/StartingWindow.xaml.cs`. |
| Discord | `client-dotnet/MusicX/Services/Player/TrackStats/DiscordTrackStats.cs` обновляет статус через `client-dotnet/MusicX.Core/Services/DiscordService.cs`. Связь с Discord реализует `client-dotnet/DiscordRPC/DiscordRpcClient.cs`. |
| Участники сессии | `client-dotnet/MusicX/Services/Player/TrackStats/ListenTogetherStats.cs` отправляет трек, позицию и паузу только в режиме владельца. См. [[Backend/ListenTogether]]. |
