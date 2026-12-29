# Каталог и плеер

[[Index|К началу]]

## От поиска к очереди

`client-dotnet/MusicX/ViewModels/SectionViewModel.cs` запрашивает поиск и разделы через `client-dotnet/MusicX.Core/Services/VkService.cs`. Для следующей страницы `GetSectionAsync` получает идентификатор раздела и курсор `Next`. Персональные миксы и подборки исполнителей доступны через `client-dotnet/MusicX.Core/Services/BoomService.cs`.

| Контракт | Роль |
|---|---|
| `client-dotnet/MusicX/Services/Player/Playlists/IPlaylist.cs` | `LoadAsync` асинхронно выдаёт треки. Доступ по диапазонам и перемешивание с заданным начальным значением выделены в отдельные интерфейсы. |
| `client-dotnet/MusicX/Services/Player/PlayerService.cs` | `PlayAsync` принимает плейлист, начальный индекс и позицию. `CurrentTrack` зависит от индекса в очереди и может отсутствовать. |
| `client-dotnet/MusicX.Shared/Player/PlaylistTrack.cs` | Общие сведения о треке дополнены данными конкретного источника, `VkTrackData` или `BoomTrackData`. |
| `client-dotnet/MusicX/Services/Player/ITrackMediaSource.cs` | `OpenWithMediaPlayerAsync` открывает трек в Windows MediaPlayer с поддержкой отмены и возвращает признак успеха. |

В `client-dotnet/MusicX/Services/Player/Sources/VkMediaSource.cs` используется `MediaFile.Open`. При сбое открытия проверь также путь к FFmpeg в `client-dotnet/MusicX/Services/DownloaderService.cs` и загрузчик `client-dotnet/FFMediaToolkit/FFmpegLoader.cs`.

## Восстановление

`client-dotnet/MusicX/Services/Player/PlayerState.cs` сохраняет плейлист, индекс и позицию. Без плейлиста или текущего трека `CreateOrNull` возвращает пустой результат. `RestoreFromStateAsync` восстанавливает воспроизведение.

Добавляя вид плейлиста, согласуй чтение и запись в `PlaylistJsonConverter`. Чтение ожидает сначала значение `$type`, затем `Data`. Неизвестный тип вызывает исключение. Проверь восстановление ранее сохранённого состояния и события [[Desktop/Integrations|интеграций]].
