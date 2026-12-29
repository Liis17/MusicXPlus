# Сборка клиента и публикация

[[Index|К началу]]

## Локальная проверка

`global.json` выбирает SDK .NET 10 с политикой `latestFeature`. Целевая платформа WPF в `MusicX/MusicX.csproj` — `net10.0-windows10.0.22621.0`. Учитывай локальный источник пакетов из `NuGet.config` и файл `MusicX/packages.lock.json`.

Из корня на Windows выполни по порядку

```powershell
dotnet restore MusicX/MusicX.csproj --locked-mode -r win-x64
dotnet publish MusicX/MusicX.csproj --no-restore -o pub --sc
```

`PsCompiler/Program.cs` ищет компилятор fxc и преобразует файлы шейдеров из .fx в .ps. Проект подключён к клиенту с `ReferenceOutputAssembly=false`.

## Ограничение форка

`.github/workflows/dotnet.yml` реагирует на push в `master` и `develop`. Ветка разработки форка называется `dev`, поэтому этот триггер её не охватывает. Шаги Velopack для загрузки и публикации указывают на `Fooxboy/MusicX-WPF`. По требованию владельца работа ограничена `Liis17/MusicXPlus`. Не запускай публикацию с текущим адресом. Локальная команда `dotnet publish` выше формирует файлы на диске.
