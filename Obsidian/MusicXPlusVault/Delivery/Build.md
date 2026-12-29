# Сборка .NET и публикация клиента

[[Index|К началу]]

## Клиент

`client-dotnet/global.json` выбирает SDK .NET 10 с политикой `latestFeature`. Целевая платформа WPF в `client-dotnet/MusicX/MusicX.csproj` — `net10.0-windows10.0.22621.0`. Учитывай локальный источник пакетов из `client-dotnet/NuGet.config` и файл `client-dotnet/MusicX/packages.lock.json`.

Из каталога `client-dotnet` на Windows выполни по порядку

```powershell
dotnet restore MusicX/MusicX.csproj --locked-mode -r win-x64
dotnet publish MusicX/MusicX.csproj --no-restore -o pub --sc
```

Результат публикации находится в `client-dotnet/pub/`. Утилита `client-dotnet/PsCompiler/Program.cs` ищет компилятор fxc и преобразует файлы шейдеров из .fx в .ps. Проект подключён к клиенту с `ReferenceOutputAssembly=false`.

## Сервер и общее решение

Для отдельной сборки [[Backend/Server|сервера]] из `server-dotnet` выполни `dotnet build MusicX.Server/MusicX.Server.csproj`. Версию SDK задаёт `server-dotnet/global.json`. Общие библиотеки берутся из соседнего каталога `client-dotnet/`.

Для проверки всех девяти проектов на Windows выполни `dotnet build MusicX.sln -p:Platform=x64` из `client-dotnet`.

## Ограничение форка

`.github/workflows/dotnet.yml` реагирует на push в `master` и `develop`. Ветка разработки форка называется `dev`, поэтому этот триггер её не охватывает. Шаги Velopack для загрузки и публикации указывают на `Fooxboy/MusicX-WPF`. По требованию владельца работа ограничена `Liis17/MusicXPlus`. Не запускай публикацию с текущим адресом. Локальная команда `dotnet publish` выше формирует файлы на диске.
