# Каталог и плеер

[[Index|К началу]]

## От поиска к очереди

`MusicX/ViewModels/SectionViewModel.cs` запрашивает поиск и разделы через `MusicX.Core/Services/VkService.cs`. Для следующей страницы `GetSectionAsync` получает идентификатор раздела и курсор `Next`. Персональные миксы и подборки исполнителей доступны через `MusicX.Core/Services/BoomService.cs`.

| Контракт | Роль |
|---|---|
| `MusicX/Services/Player/Playlists/IPlaylist.cs` | `LoadAsync` асинхронно выдаёт треки. Доступ по диапазонам и перемешивание с заданным начальным значением выделены в отдельные интерфейсы. |
| `MusicX/Services/Player/PlayerService.cs` | `PlayAsync` принимает плейлист, начальный индекс и позицию. `CurrentTrack` зависит от индекса в очереди и может отсутствовать. |
| `MusicX.Shared/Player/PlaylistTrack.cs` | Общие сведения о треке дополнены данными конкретного источника, `VkTrackData` или `BoomTrackData`. |
| `MusicX/Services/Player/ITrackMediaSource.cs` | `OpenWithMediaPlayerAsync` открывает трек в Windows MediaPlayer с поддержкой отмены и возвращает признак успеха. |

В `MusicX/Services/Player/Sources/VkMediaSource.cs` используется `MediaFile.Open`. При сбое открытия проверь также путь к FFmpeg в `MusicX/Services/DownloaderService.cs` и загрузчик `FFMediaToolkit/FFmpegLoader.cs`.

## Восстановление

`MusicX/Services/Player/PlayerState.cs` сохраняет плейлист, индекс и позицию. Без плейлиста или текущего трека `CreateOrNull` возвращает пустой результат. `RestoreFromStateAsync` восстанавливает воспроизведение.

Добавляя вид плейлиста, согласуй чтение и запись в `PlaylistJsonConverter`. Чтение ожидает сначала значение `$type`, затем `Data`. Неизвестный тип вызывает исключение. Проверь восстановление ранее сохранённого состояния и события [[Desktop/Integrations|интеграций]].
