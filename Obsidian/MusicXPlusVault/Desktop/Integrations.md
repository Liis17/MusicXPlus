# События воспроизведения

[[Index|К началу]]

В `MusicX/Services/Player/TrackStats/ITrackStatsListener.cs` разделены смена трека и изменение состояния текущего трека. При изменении [[Desktop/Playback|очереди]] проверяй оба события. Предыдущий трек при первом запуске может отсутствовать.

| Получатель | Что проверять |
|---|---|
| Last.fm | `MusicX/Services/Player/TrackStats/LastFmStats.cs` учитывает наличие сессии Last.fm и разрешение на скробблинг. Сведения о предыдущем прослушивании и статус текущего трека отправляются отдельно. API находится в `IF.Lastfm.Core/Api/LastfmClient.cs`, регистрации `IScrobbler` и `ITrackApi` — в `MusicX/Views/StartingWindow.xaml.cs`. |
| Discord | `MusicX/Services/Player/TrackStats/DiscordTrackStats.cs` обновляет статус через `MusicX.Core/Services/DiscordService.cs`. Связь с Discord реализует `DiscordRPC/DiscordRpcClient.cs`. |
| Участники сессии | `MusicX/Services/Player/TrackStats/ListenTogetherStats.cs` отправляет трек, позицию и паузу только в режиме владельца. См. [[Backend/ListenTogether]]. |
