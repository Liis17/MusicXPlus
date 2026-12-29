# Сайт Music X

[[Index|К началу]]

`MusicX.Site/musicx-site/src/App.js` выводит компонент `Home` из `MusicX.Site/musicx-site/src/home.js`. На странице есть описание возможностей, изображения клиента и ссылки на загрузку и Telegram. Адрес установщика прописан прямо в разметке и ведёт во внешнее хранилище. Сборка форка автоматически эту ссылку не меняет.

Страница приглашения в сессию относится к [[Backend/Server|серверу ASP.NET Core]].

## Проверка

В `MusicX.Site/musicx-site` используй `npm start` для разработки и `npm run build` для статической сборки. Тест `MusicX.Site/musicx-site/src/App.test.js` ищет ссылку Learn React, которой нет в текущей разметке. Учитывай это при разборе результата `npm test`.

`MusicX.Site/Dockerfile` собирает сайт в Node и раздаёт готовые файлы через BusyBox httpd на порту 8080.
