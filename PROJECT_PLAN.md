# PROJECT_PLAN.md — Frostborn

> Архитектурный план и техническое задание десктопного Minecraft-лаунчера **Frostborn** на Rust + Tauri v2. Документ обязателен к исполнению вместе с `AGENTS.md` и `ROADMAP.md`.

**Статус:** Этап 0 завершён (зафиксированы архитектура и дизайн-система). Этап 1 завершён 2026-12-20 (Tauri v2 + Frostborn UI, конфиг, сборки, оффлайн-аккаунты). Этапы 2–7 не начаты.

---

## 1. Продукт

**Frostborn** — быстрый, надёжный и визуально цельный десктопный лаунчер Minecraft для Windows, Linux и macOS.

### 1.1. Цели

- Управление изолированными сборками (профилями) в `instances/<id>/`: Vanilla, Fabric, Quilt, Forge, NeoForge.
- Автоматическая подготовка Java (Eclipse Temurin 8/17/21), файлов Minecraft, библиотек, нативов и ассетов с проверкой целостности.
- Удобная авторизация: Microsoft (Device Code Flow), Ely.by (`authlib-injector`), оффлайн.
- Импорт готовых сборок из Prism Launcher, MultiMC, Modrinth и CurseForge; перенос «Моих привычек» и резервные копии миров.
- Единый каталог контента (Modrinth + CurseForge): моды, модпаки, ресурспаки, шейдеры, авто-зависимости, обновления, локальный менеджер файлов.
- P2P-раздача сборки напрямую с ПК хоста (UPnP или Cloudflare Quick Tunnel) и синхронизация у друзей по коду/ссылке.
- Живая консоль и локальный анализатор крашей.

### 1.2. Принципы

1. **Вся сложная работа — в Rust.** Сеть, файлы, хеши, архивы, OAuth, процессы, HTTP-сервер, туннель, разбор логов и крашей. Frontend — только представление и вызовы `invoke`/`listen`.
2. **Никаких заглушек.** Каждая реализованная функция работает по-настоящему. Элементы будущих этапов явно заблокированы с подписью этапа и не имитируют работу.
3. **Безопасность по умолчанию.** Минимальные capabilities, строгий CSP, валидация путей и архивов, секреты не покидают Rust.
4. **Надёжность.** Атомарные записи, проверка хешей, staging-каталоги, бэкапы перед рискованными операциями, гарантированная очистка процессов.
5. **Предсказуемость.** Единые контракты команд/событий, понятные коды ошибок, воспроизводимая структура данных.
6. **Frostborn-дизайн.** Строгий тёмный морозный минимализм без визуального шума.

### 1.3. Вне объёма

- Хостинг игровых серверов, прокси и панель администратора сервера.
- Чат, друзья, социальная сеть (P2P — только передача сборки по коду/ссылке).
- Обход лицензионной авторизации Microsoft/Ely.by и любые «взломанные» протоколы.
- Собственный транспортный relay-сервер: при CGNAT используется Cloudflare Quick Tunnel как транспорт до ПК хоста.
- Кастомный titlebar и мобильные платформы.

---

## 2. Дизайн-система Frostborn

### 2.1. Атмосфера

Строгий, чистый, скандинавско-ледяной тёмный минимализм. Глубокий арктический фон, холодный сланец поверхностей, матовое стекло, тонкие ледяные границы, один холодный акцент `#38bdf8`. Никакого визуального шума: без звёздных фонов, шумовых текстур, кислотных градиентов, крупных анимаций и декоративных элементов, не несущих функции.

### 2.2. Токены

| Токен | Значение | Назначение |
|---|---|---|
| `--frost-bg` | `#0b0f17` | фон окна и рабочей области |
| `--frost-sidebar` | `#111827` | боковая панель (в связке с `backdrop-blur-xl`) |
| `--frost-card` | `#161f30` | карточки, панели, секции |
| `--frost-border` | `slate-800/80` (`rgb(30 41 59 / 0.8)`) | тонкие ледяные границы |
| `--frost-accent` | `#38bdf8` | главный акцент: «Играть», активные вкладки, прогресс |
| `--frost-accent-hover` | `#7dd3fc` | hover акцента |
| `--frost-accent-soft` | `rgba(56,189,248,0.12)` | мягкие подложки акцента |
| `--frost-accent-glow` | `shadow-sky-500/20` | свечение акцентной кнопки |
| `--frost-text` | `#f8fafc` | заголовки и важный текст |
| `--frost-text-muted` | `#94a3b8` | вторичный текст, метаданные |
| `--frost-success` | `#34d399` | статус успеха |
| `--frost-warning` | `#fbbf24` | предупреждения |
| `--frost-danger` | `#f87171` | ошибки, удаление |

Токены задаются CSS-переменными в `src/styles/index.css` и дублируются в теме Tailwind (`frost-bg`, `frost-sidebar`, `frost-card`, `frost-border`, `accent`, …). Использование цветов вне токенов запрещено.

### 2.3. Поверхности и компоненты

| Элемент | Спецификация |
|---|---|
| Окно | Нативная рамка, `1280×800` по умолчанию, минимум `1024×680`, тёмная тема, фон `#0b0f17` без светлой вспышки при старте |
| Сайдбар | `232px`, `bg-[#111827]/85 backdrop-blur-xl border-r border-slate-800/80`; логотип сверху, основная навигация, внизу «Общие настройки» и версия |
| Рабочая область | `bg-[#0b0f17]`, отступы `24–32px`, контент `max-w-[1440px] mx-auto`; допустим один мягкий радиальный блик `rgba(56,189,248,0.07)` вверху справа |
| Карточка | `rounded-2xl border border-slate-800/80 bg-[#161f30]/80 backdrop-blur-xl`; hover — `border-sky-400/30` и подъём до `1px` |
| Кнопка «Играть» / primary | `h-10 px-4 rounded-xl bg-sky-400 text-slate-950 font-semibold shadow-lg shadow-sky-500/20 hover:bg-sky-300 active:bg-sky-500 disabled:opacity-50`, focus ring `sky-300` |
| Secondary / ghost / danger | Secondary: поверхность карточки + граница `slate-800/80`; ghost: прозрачный, hover `bg-white/[0.04]`; danger: текст/граница `#f87171`, красная заливка только в подтверждении |
| Поля ввода | `bg-[#0b0f17]/60 border border-slate-800/80 rounded-xl h-10 px-3`, focus `border-sky-400/70 ring-2 ring-sky-400/20`; ошибка — `#f87171` |
| Вкладки | Горизонтальная полоса под шапкой; активная — `text-sky-300` + линия `bg-sky-400`; неактивная — `text-slate-400 hover:text-slate-100` |
| Прогресс-бар | Высота `6px`, трек `bg-slate-800/80 rounded-full`, заполнение `bg-sky-400` + мягкое свечение; для неизвестного объёма — сдержанный индетерминированный режим |
| Таблица | В карточке; шапка `bg-[#111827]/60 text-xs uppercase tracking-wider text-slate-400`, строки `44–48px`, разделители `border-slate-800/60`, hover `bg-sky-400/[0.04]`; без «зебры» |
| Бейдж | `rounded-full px-2.5 py-0.5 text-xs font-medium border`; нейтральный — slate, акцентный — `bg-sky-400/10 text-sky-300 border-sky-400/20`, статусные — success/warning/danger |
| Модальное окно | Оверлей `bg-[#0b0f17]/75 backdrop-blur-sm`; панель `rounded-2xl border border-slate-800/80 bg-[#111827]/95 backdrop-blur-2xl shadow-2xl shadow-black/40`; анимация `160ms`; focus trap, `Escape`, возврат фокуса |
| Тост | Справа сверху, `bg-[#111827]/95 border border-slate-800/80`, авто-скрытие `4–6 с`, у ошибок — ручное закрытие |
| Пустое состояние | Тонкая иконка `lucide-react` в круглой подложке `bg-[#161f30]/80`, короткий заголовок, пояснение, одно основное действие |
| Консоль | Моноширинный шрифт `12.5–13px`, фон `#0b0f17/80`, строки с цветовыми уровнями: INFO — `#94a3b8`/`#f8fafc`, WARN — `#fbbf24`, ERROR — `#f87171`; без ярких «терминальных» цветов |
| Скелетон | Прямоугольники `bg-slate-800/60 animate-pulse rounded-lg`, без мерцающих градиентов |

### 2.4. Типографика и иконки

- Шрифт: **Inter Variable** локально (`@fontsource-variable/inter`), fallback `"Segoe UI", system-ui, sans-serif`.
- Заголовок страницы: `24px / 700 / -0.02em`; заголовок карточки: `16px / 600`; тело: `14px / 400`; вторичный текст: `13px / 400`; микроподписи: `11–12px / 500`, `uppercase tracking-wider`.
- Моноширинный: **JetBrains Mono Variable** локально, fallback `"Cascadia Mono", Consolas, monospace` — консоль, SHA-1, технические детали.
- Иконки: `lucide-react`, штрих `1.75–2`, размеры `16/18/20px`, цвет наследуется от текста. Логотип — собственный минималистичный SVG кристалла/снежинки.

### 2.5. Карта экранов

Маршрутизация — `HashRouter` (надёжно работает в Tauri WebView):

| Маршрут | Экран | Основное содержимое |
|---|---|---|
| `/instances` | **Сборки** (главный) | заголовок, поиск, «Создать сборку», «Импорт», сетка карточек сборок |
| `/instances/:id` | **Экран сборки** | шапка профиля, кнопка «Играть», вкладки `Обзор / Моды / Миры и бэкапы / Настройки запуска / Консоль` |
| `/catalog` | **Каталог контента** | вкладки `Моды / Модпаки / Ресурспаки / Шейдеры`, поиск, фильтры, карточки, импорт модпака |
| `/p2p` | **P2P-раздача** | две зоны: «Раздать сборку» (хост) и «Подключиться по коду» (клиент) |
| `/accounts` | **Аккаунты** | активный аккаунт, список аккаунтов, добавление Microsoft / Ely.by / Оффлайн |
| `/settings` | **Общие настройки** | Microsoft client ID, CurseForge API key, значения по умолчанию, привычки, бэкапы, «О программе» |

Левое меню: `Сборки`, `Каталог`, `P2P-раздача`, `Аккаунты`; внизу — `Общие настройки` и версия приложения. Активный пункт подсвечивается мягкой ледяной подложкой и акцентной иконкой.

### 2.6. Детализация экранов

#### Сборки (`/instances`)

- Шапка: «Сборки» + короткое описание; действия «Импорт» (secondary, иконка папки) и «Создать сборку» (primary).
- Сетка карточек `grid-cols-[repeat(auto-fill,minmax(320px,1fr))] gap-5`. Карточка: монограмма/иконка профиля, название, бейджи версии MC и загрузчика, дата последнего запуска или «Ещё не запускалась», кнопка «Играть» (primary, иконка Play) и меню `⋯` (настройки, открыть папку, удалить).
- Создание профиля — модальное окно/визард: название, версия Minecraft (на Этапе 1 — валидируемый ручной ввод; с Этапа 3 — выбор из манифеста с поиском), загрузчик (Vanilla; Fabric/Quilt/Forge/NeoForge подключаются на Этапе 4 и до этого явно заблокированы с подписью «Этап 4»). После создания — переход на экран сборки.
- Удаление — подтверждение с вводом имени или явной кнопкой «Удалить навсегда»; backend отказывает, если игра запущена.

#### Экран сборки (`/instances/:id`)

Шапка: хлебные крошки «Сборки / <имя>», иконка, имя, бейджи `MC <версия>`, загрузчик и его версия, индикатор активного аккаунта; справа — крупная кнопка **«Играть»** (primary, `shadow-sky-500/20`) и меню (открыть папку, удалить). Во время запуска кнопка показывает состояние (`Подготовка…`, `Запуск…`, `Игра запущена` + «Остановить»).

| Вкладка | Содержимое |
|---|---|
| **Обзор** | карточка готовности (аккаунт, Java, файлы игры, загрузчик), статус последнего запуска, время в игре, описание/profile-метаданные, быстрые действия («Проверить и починить файлы», «Открыть папку сборки», «Сохранить в Мои привычки»), при необходимости — карточка последнего краша |
| **Моды** | таблица установленных модов (иконка/имя, файл, источник, версия, переключатель вкл/выкл, удаление), поиск, «Проверить обновления всех модов», «Обновить выбранные», «Добавить моды» (переход в Каталог с выбранной сборкой), «Открыть папку mods»; ниже — секция ресурспаков и шейдеров |
| **Миры и бэкапы** | список миров из `saves/` (имя папки, размер, дата изменения), кнопка «Создать бэкап»; список бэкапов (мир, дата, триггер `manual` / `before_launch` / `before_sync` / `before_restore`, размер), действия «Восстановить» и «Удалить»; переключатели авто-бэкапа перед запуском/синхронизацией и лимит хранения |
| **Настройки запуска** | Java (авто / ручной выбор из найденных и локальных рантаймов, кнопка скачивания Temurin), ОЗУ (авто или слайдер `-Xmx` с подсказкой доступной RAM), пресет JVM (`Стандартные`, `G1GC`, `ZGC (Java 21)`), разрешение окна и полноэкранный режим, Quick Join (сервер + порт), дополнительные JVM-аргументы; все изменения сохраняются в `instance.json` |
| **Консоль** | панель фильтров `Все / INFO / WARN / ERROR`, поиск по строкам, «Копировать», «Очистить», автопрокрутка, статус процесса; поток строк в реальном времени; при ненулевом коде выхода — карточка анализа краша с причиной, подозреваемыми модами и рекомендациями |

#### Аккаунты (`/accounts`)

- Верхняя карточка активного аккаунта: аватар/монограмма, ник, UUID, тип (`Microsoft`, `Ely.by`, `Оффлайн`), кнопка «Обновить профиль» (для сетевых).
- Список аккаунтов: переключение активного, удаление (с подтверждением), дата последнего использования.
- Блоки добавления:
  - **Microsoft** — модальное окно Device Code Flow: код, ссылка `https://www.microsoft.com/link`, таймер, статус ожидания, «Отменить»;
  - **Ely.by** — открытие официальной страницы входа в браузере, ожидание завершения OAuth, «Отменить»;
  - **Оффлайн** — поле ника (3–16 символов `[A-Za-z0-9_]`), предпросмотр UUID, кнопка «Добавить».
- Провайдеры, ещё не подключённые на текущем этапе, отображаются с явной подписью этапа и не вызывают фиктивных команд.

#### Каталог контента (`/catalog`)

- Шапка «Каталог контента», выбор целевой сборки (для модов, ресурспаков, шейдеров), кнопка «Импорт модпака» (`.mrpack`, `.zip`).
- Вкладки `Моды`, `Модпаки`, `Ресурспаки`, `Шейдеры`; поиск, фильтр источника (`Все / Modrinth / CurseForge`), фильтр совместимости с целевой сборкой.
- Мягкая информационная плашка при отсутствии ключа CurseForge: «CurseForge недоступен: добавьте API-ключ в Общих настройках. Поиск работает через Modrinth». Без ошибок и падений.
- Сетка карточек проектов: иконка из кэша backend, название, автор, краткое описание, загрузки, бейдж источника, кнопка «Установить» (после выбора совместимой версии — модальное окно со списком версий, зависимостями и целевой сборкой).
- Прогресс установки — карточка/тост с прогресс-баром, этапами и отменой.

#### P2P-раздача (`/p2p`)

- **Хост («Раздать сборку»):** выбор сборки, кнопка «Начать раздачу»; вертикальный индикатор этапов `Подготовка → Локальный сервер → UPnP → Cloudflare Tunnel → Онлайн`; после запуска — крупный код подключения, ссылка, бейдж канала (`UPnP` / `Cloudflare`), кнопки «Копировать код», «Копировать ссылку», «Остановить раздачу». При ошибке — понятное сообщение и повтор.
- **Клиент («Подключиться по коду»):** поле кода/ссылки, кнопка «Проверить» (превью: имя сборки, MC, загрузчик, количество файлов, объем, целевая сборка), затем «Подключиться и играть»: прогресс `Проверка → Скачивание → Удаление лишних модов → Подготовка Java/файлов → Запуск`. Если нет активного аккаунта — понятный шаг «Выберите аккаунт».

#### Общие настройки (`/settings`)

Секции:
- **Аккаунты и API:** Microsoft client ID (публичный, с пояснением), CurseForge API key (поле-пароль; после сохранения показывается только факт наличия и маска, ключ не возвращается во frontend).
- **Запуск по умолчанию:** ОЗУ (авто/вручную), пресет JVM, разрешение окна.
- **Мои привычки:** статус снимка (`options.txt`, `servers.dat`, ресурспаки, дата, исходная сборка), включение автоприменения к новым сборкам и импортам, кнопка «Применить к выбранной сборке» / сброс снимка.
- **Бэкапы миров:** авто-бэкап перед запуском и синхронизацией, лимит хранения на мир, кнопка «Открыть папку бэкапов».
- **О программе:** версия, данные лаунчера (`<DATA_DIR>`), кнопки «Открыть папку данных», ссылки на документацию/сообщество (через белый список URL).

### 2.7. Адаптивность и доступность

- Точка входа — окно `1280×800`; на `1024px` сайдбар `232px` сохраняется, контент перестраивается в 1–2 колонки; таблицы скроллируются горизонтально внутри карточки.
- Все действия доступны с клавиатуры, `focus-visible` видим на всех интерактивных элементах, иконочные кнопки имеют `aria-label`, модальные окна — `role="dialog" aria-modal="true"`.
- Анимации только функциональные (`150–200ms ease-out`), при `prefers-reduced-motion` отключаются.
- Ошибки формулируются по-русски и содержат действие для исправления; технический код ошибки показывается вторично.

### 2.8. Запреты в UI

- Фиктивные сборки, аккаунты, логи, результаты поиска, «демо»-прогресс.
- Прямые сетевые запросы и загрузка внешних изображений/шрифтов/скриптов.
- Яркие неоновые цвета, градиентные «геймерские» кнопки, шумные фоны, эмодзи-иконки, системные `alert()`/`confirm()`.
- Stage-gated элементы без явной подписи этапа; после Этапа 7 таких элементов быть не должно.

---

## 3. Технологический стек

### 3.1. Frontend

| Пакет | Назначение |
|---|---|
| `react@18`, `react-dom@18` | UI |
| `typescript` (strict), `vite`, `@vitejs/plugin-react` | сборка и типизация |
| `tailwindcss@3.4`, `postcss`, `autoprefixer` | дизайн-токены и стили |
| `lucide-react` | иконки |
| `react-router-dom` | `HashRouter` |
| `@tauri-apps/api@2` | `invoke`, `listen` |
| `@tauri-apps/plugin-dialog@2` | выбор файлов/папок (только получение пути) |
| `@tauri-apps/plugin-shell@2` | открытие валидированных ссылок и папок |
| `@fontsource-variable/inter`, `@fontsource-variable/jetbrains-mono` | локальные шрифты |
| `@tauri-apps/cli@2` (dev) | команды Tauri |

Скрипты `package.json`: `dev` — Vite на порту `1420` (`strictPort: true`), `build` — `tsc --noEmit && vite build`, `tauri` — Tauri CLI. Точные версии фиксируются в `package-lock.json`.

### 3.2. Backend и `Cargo.toml`

Обязательные зависимости (версии — актуальные стабильные, фиксируются в `Cargo.lock`):

| Крейт | Features / примечание | Назначение |
|---|---|---|
| `tauri` | v2 | окно, IPC, события, состояние |
| `tauri-plugin-dialog` | v2 | системные диалоги выбора файлов/папок |
| `tauri-plugin-shell` | v2 | открытие ссылок/папок ОС |
| `tokio` | `features = ["full"]` | async runtime, процессы, fs, sync, net |
| `reqwest` | `default-features = false`, `features = ["rustls-tls", "json", "stream"]` | HTTP-клиент без OpenSSL |
| `serde` | `features = ["derive"]` | сериализация |
| `serde_json` | | JSON |
| `thiserror` | | доменные ошибки |
| `axum` | | локальный HTTP-сервер P2P-хоста |
| `tower-http` | trace/limit/set-header | middleware локального сервера |
| `igd-next` | | UPnP-проброс порта |
| `sha1` | | SHA-1 (Minecraft, Modrinth, P2P) |
| `sha2` | | SHA-256 (Temurin), SHA-512 при необходимости |
| `zip` | | `.mrpack`, `.zip`, бэкапы, чтение JAR-метаданных |
| `flate2`, `tar` | | `.tar.gz` рантаймов и `cloudflared` на Unix |
| `uuid` | `features = ["v4", "serde"]` | ID |
| `directories` | | `<DATA_DIR>` |
| `tauri-build` | build-dependency | сборка Tauri |

Вспомогательные крейты (минимально необходимый набор): `futures-util` (потоки), `tokio-util` (`CancellationToken`, `ReaderStream`), `url`, `md-5` (совместимый с Java offline UUID), `base64` (код подключения P2P), `sysinfo` (объём RAM), `regex` (разбор логов, URL туннеля), `quick-xml` (Maven metadata Forge/NeoForge), `tracing` + `tracing-subscriber` (журнал лаунчера без секретов). Заменять обязательные крейты или добавлять тяжёлые альтернативы (OpenSSL, `native-tls`, ORM, второй HTTP-клиент) запрещено.

### 3.3. Конфигурация Tauri, плагины и capabilities

`src-tauri/tauri.conf.json`:

- `productName`: `Frostborn`; `identifier`: `com.frostborn.launcher`; `version`: `0.1.0`.
- Окно `main`: `title: "Frostborn"`, `width: 1280`, `height: 800`, `minWidth: 1024`, `minHeight: 680`, `resizable: true`, `center: true`, тёмная тема; нативная рамка.
- `build`: `beforeDevCommand: "npm run dev"`, `devUrl: "http://localhost:1420"`, `beforeBuildCommand: "npm run build"`, `frontendDist: "../dist"`.
- Плагины регистрируются в `lib.rs`: `.plugin(tauri_plugin_dialog::init())`, `.plugin(tauri_plugin_shell::init())`.

`src-tauri/capabilities/default.json` (окно `main`, минимальные права):

```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "description": "Frostborn main window capability",
  "windows": ["main"],
  "permissions": [
    "core:default",
    "dialog:allow-open",
    "shell:allow-open"
  ]
}
```

Правила использования:

- `dialog:allow-open` — выбор папки/файла пользователем; выбранный путь передаётся в Rust-команду, которая сама читает/импортирует данные.
- `shell:allow-open` — открытие внешних `https://` ссылок из белого списка и папок, пути к которым вернул backend (`data_dir`, папка сборки, `mods`, `saves`, бэкапы).
- Права `shell:allow-execute`, `shell:allow-spawn`, `shell:allow-kill`, `shell:allow-stdin-write` отсутствуют: все процессы запускает Rust.
- **Scope для `shell.open`:** стандартный scope `tauri-plugin-shell` допускает только `http(s)://`, `mailto:` и `tel:` и не открывает локальные папки. Поэтому в `tauri.conf.json → plugins.shell.open` задан единый regex-валидатор (плагин автоматически оборачивает его в `^…$`): `https://` только для доменов белого списка (`login.microsoftonline.com`, `microsoft.com`, `ely.by`, `modrinth.com`, `curseforge.com`, `github.com`, `adoptium.net`, `cloudflare.com` и их `www.`-варианты, с необязательным путём без пробелов/кавычек/угловых скобок) **или** абсолютный путь ОС (том Windows `X:\…`/`X:/…` либо Unix `/…`) без управляющих символов. Внешняя группа вокруг альтернатив обязательна, иначе якоря плагина применяются только к первой/последней ветке. Фронтенд дополнительно проверяет домен (`isAllowedExternalUrl`) и абсолютность пути (`isAbsolutePath` в `links.ts`); папки передаются только из путей, возвращённых backend.
- CSP продакшена (в `tauri.conf.json → app.security.csp`):
  `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self' data:; img-src 'self' data: blob:; connect-src ipc: http://ipc.localhost; object-src 'none'; base-uri 'self'; frame-ancestors 'none'`.
  Внешние `connect-src`/`img-src` запрещены; иконки каталога и аватары кэшируются в Rust и отдаются как `data:` URL.
- В `links.ts` — белый список внешних URL; перед `shell.open` проверяется схема `https:` и домен.

### 3.4. Обязательные проверки сборки

```powershell
cd src-tauri
cargo check
cd ..
npm run build
```

Плюс `cargo test` в `src-tauri` (для имеющихся тестов). Ошибки компиляции/типов обязаны быть исправлены до завершения этапа.

---

## 4. Архитектура

### 4.1. Поток данных

```text
┌──────────────────────────── React 18 + TypeScript ────────────────────────────┐
│ Страницы/вкладки → hooks → src/lib/ipc.ts (invoke) / src/lib/events.ts (listen)│
│ plugin-dialog.open (только путь)   plugin-shell.open (белый список URL/папки) │
└───────────────────────────────────┬────────────────────────────────────────────┘
                                    │ Tauri IPC (camelCase DTO, AppError)
┌───────────────────────────────────▼────────────────────────────────────────────┐
│ Rust backend (src-tauri/src)                                                   │
│ commands.rs → доменные сервисы (core, auth, java, minecraft, catalog, p2p,     │
│ diagnostics) → AppState, EventSink, paths, error                               │
│   ├─ файлы: instances/, shared/, backups/, runtimes/, tools/, cache/           │
│   ├─ сеть: reqwest (rustls) → Mojang, Adoptium, Modrinth, CurseForge, GitHub,   │
│   │        Ely.by, Microsoft, Cloudflared                                      │
│   └─ процессы: tokio::process (java, installer, cloudflared), axum (P2P host)  │
└─────────────────────────────────────────────────────────────────────────────────┘
```

### 4.2. Frontend: структура

```text
src/
├─ main.tsx, App.tsx                     # HashRouter, провайдеры, AppShell
├─ styles/index.css                      # токены Frostborn, шрифты, базовые стили
├─ lib/
│  ├─ ipc.ts                             # типизированные обёртки invoke, единый разбор AppError
│  ├─ events.ts                          # типизированные listen + отписка
│  ├─ types.ts                           # DTO, зеркало Rust IPC-типов
│  ├─ links.ts                           # белый список внешних URL
│  └─ format.ts                          # даты, байты, длительность, проценты
├─ hooks/                                # useTaskProgress, useDataChanged, useAsync
├─ components/ui/                        # Button, Card, Modal, Tabs, Table, ProgressBar,
│                                        # Input, Select, Slider, Switch, Badge, Toast,
│                                        # EmptyState, ConfirmDialog, Skeleton, StatusPill
├─ components/layout/                    # AppShell, Sidebar, Logo, PageHeader
└─ features/
   ├─ instances/                         # InstancesPage, InstancePage, CreateInstanceModal,
   │                                     # tabs/{OverviewTab,ModsTab,WorldsBackupsTab,LaunchSettingsTab,ConsoleTab}
   ├─ accounts/                          # AccountsPage, AddOfflineModal, MicrosoftDeviceFlowModal, ElyByLoginModal
   ├─ catalog/                           # CatalogPage, ProjectModal, InstallProgress
   ├─ p2p/                               # P2pPage, HostPanel, JoinPanel, ConnectCodeCard
   ├─ console/                           # ConsoleView, CrashAnalysisCard
   └─ settings/                          # SettingsPage
```

Правила: компоненты не вызывают `invoke` напрямую — только через функции `lib/ipc.ts`; подписки на события оформляются в `useEffect` с `unlisten`; после `data-changed` затронутые экраны перезапрашивают данные. Глобальное состояние — React Context + hooks (`TaskProgressProvider` хранит активные задачи по `taskId`).

### 4.3. Rust backend: структура

```text
src-tauri/src/
├─ main.rs                  # вызов frostborn_lib::run()
├─ lib.rs                   # Builder, плагины, setup, AppState, generate_handler!
├─ error.rs                 # AppError (thiserror) + Serialize, коды ошибок
├─ paths.rs                 # AppPaths: <DATA_DIR>, instances, runtimes, tools, cache, backups, habits
├─ state.rs                 # AppState, реестр задач/отмены, сессии игры, P2P-состояние, блокировки сборок
├─ events.rs                # EventSink (trait) + TauriEventSink; DTO событий
├─ core/
│  ├─ mod.rs
│  ├─ config.rs             # config.json: значения по умолчанию, миграции, маскирование секретов
│  ├─ instances.rs          # instances/<id>/instance.json, CRUD, каталоги, блокировки
│  ├─ import.rs             # адаптеры Prism, MultiMC, Modrinth, CurseForge
│  ├─ habits.rs             # «Мои привычки»: снимок и применение
│  ├─ backups.rs            # ZIP-бэкапы миров, восстановление, retention
│  └─ commands.rs
├─ auth/
│  ├─ mod.rs
│  ├─ accounts.rs           # accounts.json, активный аккаунт, AccountSummary без секретов
│  ├─ microsoft.rs          # Device Code Flow, Xbox Live → XSTS → Minecraft, refresh
│  ├─ elyby.rs              # OAuth 2.0 (PKCE, loopback), профиль/токен для Ely.by
│  ├─ offline.rs            # ник, offline UUID v3
│  ├─ authlib.rs            # загрузка/обновление authlib-injector.jar
│  └─ commands.rs
├─ java/
│  ├─ mod.rs                # выбор требуемой Java, приоритеты рантаймов
│  ├─ detect.rs             # поиск JDK/JRE в системе и runtimes/
│  ├─ adoptium.rs           # Adoptium API v3, скачивание, SHA-256, распаковка
│  └─ commands.rs
├─ minecraft/
│  ├─ mod.rs
│  ├─ manifest.rs           # version_manifest_v2.json, кэш, версии
│  ├─ version.rs            # VersionJson, наследование inheritsFrom, слияние профилей
│  ├─ rules.rs              # rules (ОС/архитектура/features), выбор нативов
│  ├─ download.rs           # потоковые загрузки, Semaphore(16), SHA-1, прогресс
│  ├─ integrity.rs          # проверка и починка файлов
│  ├─ natives.rs            # распаковка .dll/.so/.dylib в natives/
│  ├─ args.rs               # JVM/Game аргументы modern + legacy, плейсхолдеры, пресеты
│  ├─ launch.rs             # оркестрация запуска, процесс, консоль, остановка
│  ├─ loaders/              # mod.rs, fabric.rs, quilt.rs, forge.rs, neoforge.rs
│  └─ commands.rs
├─ catalog/
│  ├─ mod.rs                # источник-агностик типы, статус источников
│  ├─ modrinth.rs           # Modrinth API v2
│  ├─ curseforge.rs         # CurseForge API (x-api-key)
│  ├─ modpack.rs            # .mrpack и CurseForge .zip
│  ├─ installed.rs          # локальный менеджер файлов, content-index
│  ├─ updates.rs            # проверка обновлений по SHA-1 / метаданным
│  └─ commands.rs
├─ p2p/
│  ├─ mod.rs
│  ├─ host.rs               # axum-сервер, манифест, выдача файлов
│  ├─ upnp.rs               # igd-next, проброс, проверка доступности, снятие маппинга
│  ├─ tunnel.rs             # cloudflared: загрузка, запуск, парсинг URL, kill
│  ├─ code.rs               # код подключения fb1_… ↔ URL
│  ├─ client.rs             # загрузка манифеста, diff, staging, синхронизация
│  └─ commands.rs
└─ diagnostics/
   ├─ mod.rs
   ├─ console.rs            # кольцевой буфер логов, уровни, батчи событий
   ├─ crash.rs              # анализатор crash-reports/ и latest.log
   └─ commands.rs
```

### 4.4. Состояние, конкурентность, задачи

- `AppState` (Tauri managed state) содержит `AppPaths`, `RwLock` конфига и `accounts.json`, мьютексы-сериализаторы изменений (`config_lock`, `accounts_lock`, `instances_lock`), реестр активных задач (`taskId → CancellationToken`) и `EventSink`. По мере подключения модулей сюда добавляются общий `reqwest::Client`, карта игровых сессий (`instance_id → GameSession`), per-instance блокировки операций, состояние P2P-хоста и кэш иконок.
- **Блокировка сборки:** операции установки загрузчика, подготовки/починки файлов, установки модпака, P2P-синхронизации, бэкапа/восстановления и запуска берут эксклюзивный guard на `instance_id`. Параллельные изменения одной сборки запрещены; игра во время синхронизации/починки/восстановления невозможна.
- **Долгие задачи:** каждая получает `taskId` (UUID). Команды, поддерживающие отмену (`install_java_runtime`, `ensure_instance_files`, `catalog_install`, `catalog_import_modpack`, `catalog_apply_mod_updates`, `p2p_join`), принимают `taskId` от frontend и регистрируют `CancellationToken`; `cancel_task(taskId)` отменяет загрузку и удаляет временные файлы. Отмена не оставляет частично применённых изменений.
- **Потоки:** CPU-ёмкие операции (распаковка ZIP/TAR, обход и хеширование `mods/`, чтение JAR-метаданных) выполняются в `tokio::task::spawn_blocking`. Сетевые загрузки — `reqwest` streaming + `tokio::fs`.
- **GameSession:** хранит `sessionId`, `Child` (tokio process), `instance_id`, `started_at`, `cancel/stop`-флаг, буфер логов, `JoinHandle` задач чтения stdout/stderr. После завершения процесса сессия остаётся доступной для консоли/анализа до следующего запуска или перезапуска приложения.

### 4.5. IPC-контракты

#### Ошибки

```json
{ "code": "JAVA_NOT_FOUND", "message": "Не найдена Java 17 для этой сборки.", "details": "Установите Temurin 17 или включите автоскачивание." }
```

`details` опционален. HTTP-тела и токены в `message/details` не попадают. Примеры кодов: `INVALID_INPUT`, `CONFIG_IO`, `INSTANCE_NOT_FOUND`, `INSTANCE_BUSY`, `INSTANCE_HAS_RUNNING_GAME`, `ACCOUNT_NOT_FOUND`, `AUTH_PENDING`, `AUTH_DECLINED`, `AUTH_EXPIRED`, `AUTH_NO_MINECRAFT`, `AUTH_XBOX_REQUIRED`, `NETWORK_ERROR`, `DOWNLOAD_FAILED`, `HASH_MISMATCH`, `ARCHIVE_UNSAFE`, `JAVA_NOT_FOUND`, `JAVA_UNSUPPORTED`, `JAVA_DOWNLOAD_FAILED`, `VERSION_NOT_FOUND`, `LOADER_NOT_FOUND`, `LOADER_INSTALL_FAILED`, `GAME_LAUNCH_FAILED`, `TASK_CANCELLED`, `CATALOG_SOURCE_DISABLED`, `CURSEFORGE_KEY_MISSING`, `MODPACK_INVALID`, `MOD_DEPENDENCY_FAILED`, `IMPORT_UNSUPPORTED`, `HABIT_EMPTY`, `BACKUP_INVALID`, `P2P_INVALID_CODE`, `P2P_UNREACHABLE`, `P2P_TUNNEL_FAILED`, `P2P_SYNC_FAILED`, `INTERNAL`.

#### Команды (канонический состав)

**core**
| Команда | Назначение | Этап |
|---|---|---|
| `get_app_info` | версия, ОС/архитектура, `<DATA_DIR>`, путь к данным | 1 |
| `get_config` | конфиг без секретов (`curseforge_api_key_set`, маска) | 1 |
| `update_config` | частичное обновление конфига, валидация, событие `data-changed` | 1 |
| `list_instances` / `get_instance` | список/детали сборки, статус запуска | 1 |
| `create_instance` | создать `instances/<id>/` + `instance.json` + каталоги `.minecraft` | 1 |
| `update_instance` | изменить имя, настройки запуска, память, JVM, окно, Quick Join, Java | 1 |
| `delete_instance` | удалить сборку (запрещено при запущенной игре), с подтверждением в UI | 1 |
| `cancel_task` | отменить зарегистрированную задачу по `taskId` | 1 |
| `preview_import` / `import_instance` | определить источник и импортировать сборку | 5 |
| `get_habits` / `capture_habits` / `apply_habits` / `clear_habits` | снимок «Моих привычек», применение и сброс | 5 |
| `list_worlds` | миры в `saves/` | 5 |
| `create_world_backup` | ручной ZIP-бэкап мира (или всех миров) | 5 |
| `list_world_backups` | список бэкапов и метаданных | 5 |
| `restore_world_backup` / `delete_world_backup` | восстановление/удаление бэкапа | 5 |

**auth**
| Команда | Назначение | Этап |
|---|---|---|
| `list_accounts` | активный аккаунт + `AccountSummary[]` без токенов | 1 |
| `preview_offline_uuid` | предпросмотр ника: канонический UUID и 32-hex UUID (расчёт только в Rust) | 1 |
| `add_offline_account` | создать оффлайн-аккаунт (ник → UUID v3) | 1 |
| `set_active_account` / `remove_account` | выбрать активный / удалить аккаунт | 1 |
| `begin_microsoft_login` | запросить Device Code, вернуть `flowId`, `userCode`, `verificationUri`, `expiresIn`, `interval` | 5 |
| `poll_microsoft_login` | опросить состояние входа (`pending` / `complete` / ошибка) | 5 |
| `cancel_microsoft_login` | прекратить ожидание и удалить состояние потока | 5 |
| `begin_elyby_login` | создать OAuth-поток, вернуть `flowId` и `authUrl` | 5 |
| `complete_elyby_login` | дождаться callback/токена и вернуть аккаунт | 5 |
| `cancel_elyby_login` | остановить loopback-listener и поток | 5 |
| `refresh_account` | обновить профиль/токен (Microsoft refresh, Ely.by refresh) | 5 |

**java**
| Команда | Назначение | Этап |
|---|---|---|
| `detect_java_runtimes` | найти Java в системе и `runtimes/`, вернуть версии/архитектуру/пути | 2 |
| `install_java_runtime` | скачать и распаковать Temurin указанной major-версии (с `taskId`) | 2 |
| `ensure_java` | подобрать Java для сборки или скачать Temurin автоматически | 2 |

**minecraft**
| Команда | Назначение | Этап |
|---|---|---|
| `list_minecraft_versions` | список версий из `version_manifest_v2.json` (кэш + сеть) | 3 |
| `ensure_instance_files` | скачать/подготовить client.jar, libraries, natives, assets | 3 |
| `verify_instance_files` | проверить SHA-1 и починить отсутствующие/повреждённые файлы | 3 |
| `launch_instance` | полный цикл запуска; возвращает `sessionId` | 3 |
| `stop_instance` | остановить игру (с подтверждением в UI) | 3 |
| `list_loader_versions` | доступные версии Fabric/Quilt/Forge/NeoForge для MC-версии | 4 |
| `install_loader` | установить/слить загрузчик в сборку (с `taskId`) | 4 |

**catalog**
| Команда | Назначение | Этап |
|---|---|---|
| `catalog_sources_status` | статус Modrinth/CurseForge (включён, причина) | 6 |
| `catalog_search` | поиск по вкладкам с учётом целевой сборки и источника | 6 |
| `catalog_get_project` | описание проекта | 6 |
| `catalog_get_icon` | иконка из кэша backend как `data:` URL | 6 |
| `catalog_list_versions` | совместимые версии/файлы проекта | 6 |
| `catalog_install` | установка в 1 клик с обязательными зависимостями | 6 |
| `catalog_import_modpack` | импорт `.mrpack` или CurseForge `.zip` в новую сборку | 6 |
| `catalog_list_installed` | установленные моды/ресурспаки/шейдеры (с учётом `.disabled`) | 6 |
| `catalog_set_file_enabled` | переключить `.jar` ↔ `.jar.disabled` | 6 |
| `catalog_delete_file` | удалить установленный файл | 6 |
| `catalog_check_mod_updates` | проверить обновления модов (SHA-1 Modrinth + метаданные CF) | 6 |
| `catalog_apply_mod_updates` | обновить выбранные моды с проверкой хешей | 6 |

**p2p**
| Команда | Назначение | Этап |
|---|---|---|
| `p2p_start_host` | запустить раздачу сборки; события `p2p-status` | 7 |
| `p2p_stop_host` | остановить сервер/туннель, снять UPnP-маппинг | 7 |
| `p2p_get_status` | текущее состояние хоста/клиента | 7 |
| `p2p_preview_join` | декодировать код, получить манифест, показать diff | 7 |
| `p2p_join` | синхронизировать сборку (с `taskId`) и вернуть результат | 7 |

**diagnostics**
| Команда | Назначение | Этап |
|---|---|---|
| `get_console_history` | буфер логов текущей/последней сессии сборки | 3 |
| `analyze_last_crash` | повторный анализ последнего краша (если есть) | 3 |

Точные сигнатуры аргументов фиксируются в `commands.rs` и `src/lib/types.ts`; имена и назначения команд не меняются без обновления этого документа.

#### События

| Событие | Payload | Этап |
|---|---|---|
| `task-progress` | `TaskProgress`: `{ taskId, kind, stage, label, current, total, bytesDone, bytesTotal, percent, message? }`; `kind`: `java / minecraft / loader / modpack / mod / backup / p2p / tunnel` | 2 |
| `data-changed` | `{ entity: "config" \| "instances" \| "instance" \| "accounts" \| "habits" \| "backups" \| "mods", instanceId? }` | 1 |
| `game-log` | `{ instanceId, sessionId, lines: LogLine[] }`; `LogLine = { seq, stream: "stdout" \| "stderr", level: "INFO" \| "WARN" \| "ERROR" \| "OTHER", line, timestamp }`; батчи до 50 мс / 100 строк | 3 |
| `game-state` | `{ instanceId, sessionId, state: "starting" \| "running" \| "exited" \| "failed", exitCode?, stoppedByUser?, crashAnalysis?, error? }` | 3 |
| `p2p-status` | `{ role: "host" \| "client", state, channel?: "upnp" \| "cloudflared", url?, code?, localPort?, error?, message? }` | 7 |

Прогресс по `task-progress` троттлится (~10 событий/сек на задачу), финальное состояние отправляется всегда. Секреты в payload не включаются.

### 4.6. Данные и файловая система

`<DATA_DIR>` = `directories::ProjectDirs::from("com", "Frostborn", "Frostborn").data_dir()` (в `directories` 6 на Windows — `%APPDATA%\Frostborn\Frostborn\data`; точный путь зависит от ОС и выводится в «Общих настройках → О программе»).

```text
<DATA_DIR>/
├─ config.json
├─ accounts.json
├─ instances/
│  └─ <instance-id>/
│     ├─ instance.json
│     └─ .minecraft/                 # game_directory
│        ├─ mods/                    # *.jar, *.jar.disabled
│        ├─ config/
│        ├─ resourcepacks/
│        ├─ shaderpacks/
│        ├─ saves/<world>/
│        ├─ versions/<version-id>/<version-id>.json
│        ├─ versions/<mc-version>/<mc-version>.jar
│        ├─ libraries/
│        ├─ assets/{indexes,objects,virtual?}/
│        ├─ natives/                 # .dll / .so / .dylib
│        ├─ logs/, crash-reports/
│        ├─ options.txt, servers.dat
│        ├─ launcher_profiles.json   # фиктивный профиль для Forge/NeoForge installer
│        └─ .frostborn/content-index.json
├─ shared/habits/
│  ├─ habit.json
│  ├─ options.txt
│  ├─ servers.dat
│  └─ resourcepacks/
├─ backups/<instance-id>/
│  ├─ <backup-id>.zip
│  └─ <backup-id>.json
├─ runtimes/
│  └─ temurin-<major>-<os>-<arch>/{runtime.json,bin/java[.exe],...}
├─ tools/
│  ├─ authlib-injector.jar
│  ├─ authlib-injector.json
│  └─ cloudflared[.exe]
├─ cache/
│  ├─ manifests/version_manifest_v2.json
│  └─ icons/
└─ logs/launcher.log                 # журнал лаунчера, без секретов
```

**`config.json`** (snake_case, `schema_version: 1`):

```json
{
  "schema_version": 1,
  "language": "ru",
  "microsoft_client_id": "<встроенный DEFAULT_MICROSOFT_CLIENT_ID>",
  "elyby_client_id": "",
  "elyby_client_secret": "",
  "curseforge_api_key": "",
  "default_memory": { "mode": "auto", "min_mb": 512, "max_mb": 4096 },
  "default_jvm_preset": "g1gc",
  "default_window": { "width": 854, "height": 480, "fullscreen": false },
  "habits": {
    "enabled": false,
    "apply_on_create": true,
    "apply_on_import": true,
    "apply_options": true,
    "apply_servers": true,
    "apply_resourcepacks": true
  },
  "backups": { "before_launch": true, "before_sync": true, "keep_per_world": 5 },
  "p2p": { "prefer_upnp": true },
  "java": { "prefer_local_runtime": true }
}
```

При первом запуске `config.json` создаётся со значениями по умолчанию; `microsoft_client_id` инициализируется значением константы `DEFAULT_MICROSOFT_CLIENT_ID` и может быть изменён в UI/файле. Публичный идентификатор приложения Azure для Device Code Flow задаётся пользователем в «Общих настройках» (в поставке константа остаётся пустой, т.к. конкретное приложение Azure не закреплено). Для Ely.by официальный OAuth2 требует зарегистрированное приложение (`elyby_client_id` / `elyby_client_secret`, секрет маскируется в IPC аналогично CurseForge API key); Redirect URI указывается как `http://127.0.0.1`. Отсутствующие поля новых версий дозаполняются миграцией.

**`instance.json`** (`schema_version: 1`):

```json
{
  "schema_version": 1,
  "id": "uuid-v4",
  "name": "Frostborn 1.21.1",
  "created_at": "2026-12-20T12:00:00Z",
  "updated_at": "2026-12-20T12:00:00Z",
  "source": { "kind": "created", "details": null },
  "minecraft_version": "1.21.1",
  "loader": { "kind": "vanilla", "version": null, "resolved_version_id": null },
  "java": { "mode": "auto", "major": null, "executable": null },
  "memory": { "mode": "auto", "min_mb": 512, "max_mb": 4096 },
  "jvm": { "preset": "g1gc", "extra_args": [] },
  "window": { "width": 854, "height": 480, "fullscreen": false },
  "quick_join": { "server": null, "port": 25565 },
  "last_account_id": null,
  "playtime_seconds": 0,
  "last_played_at": null,
  "last_session": null
}
```

`source.kind`: `created`, `imported`, `modpack`, `p2p`. `loader.kind`: `vanilla`, `fabric`, `quilt`, `forge`, `neoforge`; `resolved_version_id` — ID слитого version JSON, размещённого в `versions/`. `java.mode`: `auto` (по требуемой major-версии) или `manual` (путь `executable`). `last_session`: `{ exit_code, finished_at, stopped_by_user, crash_category? }`.

Все записи JSON — атомарные (временный файл + rename). Списки файлов в манифестах/индексах используют POSIX-разделители `/` и относительные пути.

---

## 5. Модули и технические требования

### 5.1. `core/`

#### 5.1.1. Конфиг и профили

- `config.rs`: загрузка/создание `config.json`, миграции по `schema_version`, валидация (память, порт 1–65535, режимы, лимиты), маскирование `curseforge_api_key` в IPC (`curseforge_api_key_set`, маска последних 4 символов).
- `instances.rs`: CRUD `instances/<id>/instance.json`, создание каталогов `.minecraft` (`mods`, `config`, `resourcepacks`, `shaderpacks`, `saves`, `versions`, `libraries`, `assets`, `natives`, `logs`, `crash-reports`), проверка имени (1–48 символов, без управления/запрещённых символов ОС, обрезка пробелов), уникальность имени не требуется (идентификатор — UUID), валидация всех патчей настроек. Удаление сборки запрещено при активной игровой сессии или операции; каталог удаляется только внутри `instances/`.
- `get_instance` дополняет `instance.json` вычисляемыми полями: `paths` (instanceDir, gameDir, modsDir, savesDir, backupsDir) и `running`. На Этапе 1 `running` всегда `false` (игровые сессии ещё не запускаются); по мере подключения модулей добавляются `javaStatus`, `filesPrepared` и `activeAccount`, а `running` становится динамическим на Этапе 3.

#### 5.1.2. Импорт сборок (Этап 5)

Двухфазный процесс: `preview_import(path)` → `ImportPreview { source, name, minecraftVersion, loaderKind, loaderVersion, contentSummary (кол-во файлов/байт по категориям), warnings[], supported }`; `import_instance(path, nameOverride?)` → создаёт новую сборку Frostborn. Исходная папка **никогда не изменяется**. При ошибке создания новый каталог сборки удаляется (rollback).

Адаптеры (trait `InstanceImporter::{detect, preview, import}`):

| Источник | Признаки | Что извлекается |
|---|---|---|
| **Prism Launcher** | `instance.cfg` + `mmc-pack.json`; игровой каталог `.minecraft/` или `minecraft/` | имя из `instance.cfg`; компоненты `mmc-pack.json`: `net.minecraft` → MC, `net.fabricmc.fabric-loader` → Fabric, `org.quiltmc.quilt-loader` → Quilt, `net.minecraftforge` → Forge, `net.neoforged*` → NeoForge; `OverrideMemory`/`MaxMemAlloc` → память, `JvmArgs` → доп. JVM-аргументы (если заданы) |
| **MultiMC** | `instance.cfg` + `mmc-pack.json` (тот же формат компонентов), каталог `minecraft/`/`.minecraft/` | то же, что Prism; поддерживаются оба варианта игрового каталога |
| **Modrinth** | `profile.json` (профиль лаунчера) + игровой каталог рядом или в `minecraft/` | `name`, `game_version` → MC, `loader` (`fabric`/`quilt`/`forge`/`neoforge`) + `loader_version` |
| **CurseForge** | `minecraftinstance.json` (современный клиент) или `manifest.json` экспортированной сборки | `name`, `gameVersion`, `baseModLoader` → загрузчик и версия |

Правила копирования: переносятся только пользовательские данные — `mods/`, `config/`, `resourcepacks/`, `shaderpacks/`, `saves/`, дополнительные пользовательские каталоги вроде `kubejs/`, `scripts/`, `defaultconfigs/` (если есть), файлы `options.txt`, `servers.dat`. Не копируются `versions/`, `libraries/`, `assets/`, `natives/`, `logs/`, `crash-reports/`, `launcher_profiles.json`, `launcher_accounts.json`, `usercache.json`, токены и временные файлы. Symlink-и, ведущие за пределы источника, пропускаются с предупреждением. Загрузчик для импортированной сборки устанавливается заново конвейером Этапа 4; файлы игры — конвейером Этапа 3. После размещения контента применяются «Мои привычки» (если включено `apply_on_import`). Неподдерживаемая структура → `IMPORT_UNSUPPORTED` с понятным описанием.

#### 5.1.3. «Мои привычки» (Этап 5)

Назначение: сохранить эталонные `options.txt`, `servers.dat` и ресурспаки и автоматически применять их к новым сборкам.

- Хранилище: `<DATA_DIR>/shared/habits/` (`habit.json` + сами файлы). `habit.json`: `{ schema_version, items: { options_txt, servers_dat, resourcepacks }, captured_at, source_instance_id, source_instance_name, counts }`.
- **Сохранение (`capture_habits`)**: явное действие пользователя; копирует выбранные элементы из `.minecraft` исходной сборки в staging-каталог, затем атомарно заменяет снимок. `resourcepacks/` копируется целиком (файлы `.zip` и папки). Если выбранные элементы отсутствуют/пусты → `HABIT_EMPTY`. Сохранение снимка не меняет `config.habits.enabled`; после первого сохранения UI предлагает включить автоприменение (по умолчанию включено `apply_on_create` и `apply_on_import`).
- **Применение (`apply_habits` / авто):** при создании новой сборки, импорте, установке модпака и создании новой P2P-сборки, если `habits.enabled` и соответствующий флаг (`apply_on_create` / `apply_on_import`) включён:
  - `options.txt` заменяется снимком (если `apply_options`);
  - `servers.dat` заменяется снимком (если `apply_servers`);
  - `resourcepacks/` дополняется файлами снимка (если `apply_resourcepacks`): одноимённые файлы перезаписываются, остальные ресурспаки сборки сохраняются. Выбранные в `options.txt` паки продолжат работать, так как `options.txt` уже содержит нужные ссылки.
- Порядок: обычное создание/импорт/модпак — сначала контент, затем привычки; P2P-синхронизация новой сборки — сначала синхронизация манифеста, затем привычки (чтобы привычки не были удалены как «лишние» файлы). Для уже существующих сборок автоматически привычки не применяются — только вручную.
- `apply_habits(instance_id)` доступно вручную для выбранной сборки (с подтверждением перезаписи `options.txt`/`servers.dat`); при запущенной игре запрещено.

#### 5.1.4. Бэкапы миров (Этап 5)

- Хранилище: `<DATA_DIR>/backups/<instance-id>/<backup-id>.zip` + `<backup-id>.json`. Бэкап создаётся **на каждый мир** (`saves/<world>/` → один ZIP, содержимое мира в корне архива, без `session.lock`). Метаданные: `{ id, world_name, created_at, trigger: "manual" | "before_launch" | "before_sync" | "before_restore", file_count, total_bytes, instance_id, minecraft_version }`.
- **Триггеры:** ручной (`create_world_backup`), автоматический перед запуском игры (`before_launch`, если `backups.before_launch` и в `saves/` есть миры), перед P2P-синхронизацией (`before_sync`, если `backups.before_sync`), перед восстановлением (`before_restore` — текущее состояние восстанавливаемого мира). Ошибка автоматического бэкапа отменяет запуск/синхронизацию/восстановление с кодом `BACKUP_INVALID`/IO-ошибкой: тихая потеря данных недопустима; пользователь может отключить авто-бэкап в настройках.
- **Восстановление:** только при отсутствии запущенной игры; ZIP валидируется (все пути относительные, без `..`, абсолютных путей, symlink-записей; лимит распаковки), распаковывается в staging `saves/.restore-<uuid>/`, затем текущий мир заменяется. После успеха staging удаляется. Ошибка → staging очищается, исходный мир не тронут.
- **Retention:** хранится до `backups.keep_per_world` автоматических бэкапов на мир (самые старые автоматические `before_launch`/`before_sync`/`before_restore` удаляются первыми); ручные бэкапы автоматически не удаляются. `delete_world_backup` удаляет и ZIP, и JSON.
- Бэкапы создаются в `spawn_blocking` с `zip` (Deflate), с проверкой свободного места по возможности; имена миров санитизируются в имени файла (сам `world_name` хранится в JSON). При запуске с включённым авто-бэкапом прогресс отображается в `task-progress` (`kind: "backup"`).

### 5.2. `auth/`

#### 5.2.1. `accounts.json`

```json
{
  "schema_version": 1,
  "active_account_id": "uuid | null",
  "accounts": [
    {
      "id": "uuid",
      "type": "microsoft | elyby | offline",
      "username": "Steve",
      "uuid": "canonical-uuid-with-dashes",
      "created_at": "RFC3339",
      "last_used_at": "RFC3339 | null",
      "skin_url": null,
      "microsoft": { "refresh_token": "...", "minecraft_access_token": "...", "minecraft_token_expires_at": "RFC3339", "xuid": "..." },
      "elyby": { "refresh_token": "...", "minecraft_access_token": "...", "client_token": "...", "expires_at": "RFC3339" }
    }
  ]
}
```

Секретные поля (`refresh_token`, `minecraft_access_token`, `client_token`) хранятся только в `accounts.json` в `<DATA_DIR>` и никогда не возвращаются во frontend: `AccountSummary` = `{ id, type, username, uuid, createdAt, lastUsedAt, active, needsReauth }`. Файл не логируется; при записи используется атомарная замена; на Unix по возможности выставляются права `0600`. Токены не попадают в командную строку в логах (аргументы JVM логируются только в замаскированном виде).

#### 5.2.2. Microsoft — OAuth 2.0 Device Code Flow (Этап 5)

1. **Device Code:** `POST https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode` с `client_id` (из `config.microsoft_client_id`, по умолчанию `DEFAULT_MICROSOFT_CLIENT_ID`) и `scope=XboxLive.signin offline_access`. UI показывает `user_code`, `verification_uri` (`https://www.microsoft.com/link`), таймер и статус.
2. **Polling:** `POST https://login.microsoftonline.com/consumers/oauth2/v2.0/token` с `grant_type=urn:ietf:params:oauth:grant-type:device_code`, `client_id`, `device_code`; корректно обрабатывать `authorization_pending` (ждать `interval`), `slow_down` (увеличить интервал), `expired_token`, `authorization_declined`, `bad_verification_code`. Отмена прекращает polling.
3. **Xbox Live:** `POST https://user.auth.xboxlive.com/user/authenticate` с `Properties: { AuthMethod: "RPS", SiteName: "user.auth.xboxlive.com", RpsTicket: "d=<ms_access_token>" }`, `RelyingParty: "http://auth.xboxlive.com"`, `TokenType: "JWT"`.
4. **XSTS:** `POST https://xsts.auth.xboxlive.com/xsts/authorize` с `Properties: { SandboxId: "RETAIL", UserTokens: [<xbl_token>] }`, `RelyingParty: "rp://api.minecraftservices.com/"`, `TokenType: "JWT"`. Ошибки XSTS (`XErr`): `2148916233` — нет Xbox-аккаунта; `2148916238` — детский аккаунт (нужно согласие семьи); `2148916235` — Xbox Live недоступен в регионе; понятные сообщения в UI.
5. **Minecraft:** `POST https://api.minecraftservices.com/authentication/login_with_xbox` с `{ "identityToken": "XBL3.0 x=<uhs>;<xsts_token>" }` → `access_token` (Bearer), `expires_in`. Затем `GET https://api.minecraftservices.com/minecraft/profile` → `{ id, name, skins? }`. `404` означает отсутствие профиля Java Edition → `AUTH_NO_MINECRAFT`. `id` (32 hex) хранится как UUID; `skin_url` (если есть) кэшируется.
6. **Refresh:** при истечении `minecraft_access_token` или ответе `401` выполняется `POST .../oauth2/v2.0/token` с `grant_type=refresh_token`, `client_id`, `refresh_token`, `scope=XboxLive.signin offline_access`; сохраняется новый `refresh_token` (ротация), затем цепочка Xbox Live → XSTS → Minecraft повторяется. Ошибка refresh (`invalid_grant`) помечает аккаунт как требующий повторного входа; UI показывает «Войти заново».
7. `DEFAULT_MICROSOFT_CLIENT_ID` — публичный (не секретный) идентификатор приложения Azure, зарегистрированного для Device Code Flow; хранится константой в `auth/microsoft.rs` (реальное значение закрепляется на Этапе 5; на Этапе 1 константа пустая, а поле в `config.json` / Общих настройках уже доступно для ручного ввода). Пользователь может переопределить его в `config.json` / Общих настройках.

#### 5.2.3. Ely.by (Этап 5)

- Авторизация через официальный `https://ely.by` по OAuth 2.0 Authorization Code + PKCE: backend формирует `code_verifier`/`code_challenge`/`state`, поднимает временный loopback HTTP-listener на `127.0.0.1:<случайный порт>` для redirect, frontend открывает официальную страницу авторизации Ely.by в системном браузере (`shell.open`). Пароль Ely.by вводится только на сайте Ely.by и никогда не запрашивается лаунчером.
- Backend валидирует `state`, принимает `code`, обменивает его на токены, получает профиль и сессионный токен для Ely.by auth-сервера, сохраняет `refresh_token`/`minecraft_access_token`/`client_token`/`expires_at` в `accounts.json`. Конкретные пути endpoint’ов и параметры изолированы в `auth/elyby.rs` и сверяются с актуальной официальной документацией Ely.by на Этапе 5. При `refresh_token` токен обновляется автоматически перед запуском/по 401.
- **authlib-injector:** файл хранится в `<DATA_DIR>/tools/authlib-injector.jar` (+ `authlib-injector.json` с версией/URL/датой). `authlib.rs` при первом запуске Ely.by-сборки (и при обновлении) получает актуальный релиз из официального источника authlib-injector (artifact metadata / GitHub Releases `yushijinhun/authlib-injector`), скачивает JAR во временный файл, проверяет, что это валидный JAR (ZIP с `META-INF/MANIFEST.MF`), и атомарно заменяет файл. При отсутствии сети используется уже скачанный JAR; если его нет — `AUTH_NETWORK`/`DOWNLOAD_FAILED` с понятным сообщением.
- При запуске игры с Ely.by-аккаунтом в JVM-аргументы **перед** `-cp`/main class автоматически добавляется ровно `-javaagent:<DATA_DIR>/tools/authlib-injector.jar=ely.by` (путь абсолютный, разделители ОС). Для Microsoft/оффлайн аккаунтов этот аргумент не добавляется.

#### 5.2.4. Оффлайн (базовая реализация — Этап 1; проверка и полировка — Этап 5)

- Ник: 3–16 символов `[A-Za-z0-9_]`; ввод обрезается по краям, ошибки понятны пользователю.
- UUID: Java-совместимый `UUID.nameUUIDFromBytes(("OfflinePlayer:" + nick).getBytes(UTF_8))` — MD5 от UTF-8 байтов строки `OfflinePlayer:<nick>`, установка version = 3 и RFC 4122 variant. **Нельзя** использовать `Uuid::new_v3` с произвольным namespace: он хеширует иначе. Применяется `md-5` + `uuid::Builder` (или эквивалент); в тестах — эталонные векторы, совпадающие с Java.
- Сессия запуска: `auth_access_token = "0"`, `user_type = "legacy"`, `user_properties = "{}"`; `auth_uuid` — 32 hex без дефисов. В `accounts.json` UUID хранится в каноническом виде с дефисами.

### 5.3. `java/` (Этап 2)

#### 5.3.1. Требуемая версия Java

| Версия Minecraft | Требуемая Java (major) |
|---|---|
| `<= 1.16.5` | **8** |
| `1.17 – 1.20.4` | **17** |
| `>= 1.20.5` | **21** |

- Сравнение версий — семантическое по числовым компонентам (`1.9 < 1.10`, `1.20.4 < 1.20.5`), а не лексикографическое. Pre-release (`1.20.5-pre1`) и снапшоты обрабатываются по правилам сравнения/дате релиза; для снапшотов допускается fallback на `javaVersion.majorVersion` из version JSON с округлением вверх до поддерживаемой LTS {8, 17, 21}. Ручной выбор Java (`java.mode = "manual"`) всегда имеет приоритет, но при несовпадении major-версии запуск возвращает `JAVA_UNSUPPORTED` с пояснением.
- Порог `1.17 → 17` и `1.20.5 → 21` фиксирован этим ТЗ (даже если version JSON указывает иную major-версию).

#### 5.3.2. Поиск установленных JDK/JRE

`detect.rs` сканирует:

1. `JAVA_HOME` (исполняемый файл `bin/java[.exe]`);
2. `PATH` (`java`, `javaw` не считается отдельным рантаймом);
3. типовые каталоги вендоров/ОС (Program Files\Eclipse Adoptium, Java, Microsoft, Zulu, Amazon Corretto и т.п. — по доступности; на Unix `/usr/lib/jvm`, `/Library/Java/JavaVirtualMachines`, `~/Library/Java/JavaVirtualMachines`; macOS `java_home -V` при наличии);
4. `<DATA_DIR>/runtimes/` (портативные Temurin; помечены `runtime.json`).

Для каждого кандидата определяются: абсолютный путь, major-версия, полная версия, архитектура, вендор/source (`system` / `local`), валидность. Источники сведений: `release`-файл рядом с JDK/JRE (`JAVA_VERSION`, `OS_ARCH`), при необходимости — запуск `<java> -version` (Rust-процесс, таймаут, разбор первых строк). Дубликаты схлопываются по каноническому пути. Результат кэшируется в памяти; `detect_java_runtimes` может запросить принудительное обновление.

**Выбор (`ensure_java`):** manual-путь сборки (если задан и валиден) → локальный рантайм из `runtimes/` с нужной major (предпочтение Temurin LTS) → системный рантайм с нужной major (предпочтение 64-бит и более новой patch-версии) → автоматическое скачивание Temurin нужной major. Неподходящая major-версия никогда не выбирается молча.

#### 5.3.3. Загрузка Temurin через Adoptium API v3

- Запрос: `GET https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture={arch}&image_type=jre&os={os}&vendor=eclipse` (маппинг ОС: `windows` / `linux` / `mac`; архитектура: `x64`, `aarch64`, при поддержке `x86`). Из ответа берутся `binary.package.link`, `checksum` (SHA-256), `size`, `name`, версия релиза. Если сборка для ОС/архитектуры недоступна — `JAVA_DOWNLOAD_FAILED` с понятным текстом.
- Скачивание потоково в `<DATA_DIR>/runtimes/.staging-<uuid>/` с `task-progress` (`kind: "java"`, этапы `resolving → downloading → verifying → extracting → done`), байтами и процентами; проверка SHA-256; при несовпадении — удаление и ошибка `HASH_MISMATCH`.
- Распаковка: Windows `.zip` (`zip`), Linux/macOS `.tar.gz` (`flate2` + `tar`). Защита от path traversal и symlink-выходов; после распаковки ищется корневой каталог с `bin/java.exe` / `bin/java`; на Unix выставляется `+x` на `bin/*`. Итоговый каталог: `runtimes/temurin-<major>-<os>-<arch>/`, маркер `runtime.json` (`major`, `version`, `os`, `arch`, `executable`, `installed_at`, `source_url`). Установка атомарна: staging → rename; уже валидный рантайм переиспользуется.
- Прогресс отображается в UI (Общие настройки / вкладка «Настройки запуска» / автоматическая подготовка при запуске); поддерживается отмена через `cancel_task`, staging очищается. Свободное место проверяется до распаковки (оценка по размеру архива и содержимому).

### 5.4. `minecraft/`

#### 5.4.1. Манифест, версии и загрузка файлов (Этап 3)

- `manifest.rs`: `GET https://piston-meta.mojang.com/mc/game/version_manifest_v2.json`; кэш в `<DATA_DIR>/cache/manifests/version_manifest_v2.json`; при недоступности сети используется кэш (UI помечает «офлайн-список»). `list_minecraft_versions` возвращает `id`, `type`, `releaseTime`, `url`. Версия `latest.release`/`latest.snapshot` учитывается.
- `version.rs`: загрузка и парсинг version JSON (`id`, `type`, `mainClass`, `inheritsFrom`, `assets`, `assetIndex`, `downloads.client`, `javaVersion`, `libraries`, `arguments` / `minecraftArguments`, `complianceLevel` и др.); кэш JSON; поддержка цепочки `inheritsFrom` и слияния (см. 5.4.5). Для Vanilla `resolved_version_id = <mc-version>`; для загрузчиков — своя слитая версия.
- **Скачивание (`download.rs`):** общий `reqwest::Client`; потоковая запись во временный `.part`; проверка SHA-1 из манифеста (если указан) и размера; затем атомарный rename. Уже существующий файл с совпадающим SHA-1 пропускается. Параллелизм — `tokio::sync::Semaphore::new(16)` на пакет файлов; повторы с backoff для временных сетевых ошибок (5xx, таймаут, обрыв), без бесконечных циклов; HTTP 4xx — ошибка без повторов. Прогресс — `task-progress` (`kind: "minecraft"`), отмена — `cancel_task` с очисткой `.part`.
- **Состав Vanilla:**
  - `client.jar` → `.minecraft/versions/<mc-version>/<mc-version>.jar` (SHA-1 из `downloads.client`), version JSON → `.minecraft/versions/<resolved-id>/<resolved-id>.json`;
  - библиотеки: для каждой разрешённой `rules` библиотеки — `downloads.artifact` (URL, path, sha1, size) → `.minecraft/libraries/<path>`; при отсутствии `artifact`, но наличии Maven-координат — сборка пути/URL с `https://libraries.minecraft.net/`; нативные артефакты — см. 5.4.2;
  - ассеты: `assetIndex` (SHA-1, URL) → `.minecraft/assets/indexes/<id>.json`; каждый объект `{ hash, size }` → `.minecraft/assets/objects/<hash[0..2]>/<hash>`, URL `https://resources.download.minecraft.net/<hash[0..2]>/<hash>`; проверка SHA-1; если индекс помечен `virtual: true` — зеркало в `assets/virtual/<index-id>/`, если `map_to_resources: true` — в `resources/` (для старых версий);
  - нативы — см. 5.4.2.
- **Проверка и починка (`integrity.rs`, `verify_instance_files`):** проверяет version JSON, `client.jar`, все разрешённые библиотеки/нативы (SHA-1/размер), индекс и объекты ассетов, наличие распакованных нативов; возвращает `IntegrityReport { checked, ok, missing, corrupt, repaired, unrepaired? }`. При `repair = true` перекачивает отсутствующие/повреждённые файлы (Semaphore 16, прогресс), перераспаковывает нативы, удаляет временные `.part`. Кнопка UI — «Проверить и починить файлы». Ошибки отдельных файлов отражаются в отчёте; если после починки что-то не восстановлено — команда завершается ошибкой `DOWNLOAD_FAILED`/`HASH_MISMATCH` с перечнем.
- При запуске `launch.rs` автоматически вызывает ensure/проверку необходимых файлов (быстрая проверка размеров/наличия, полная проверка доступна кнопкой), чтобы отсутствие файлов не приводило к падению JVM.

#### 5.4.2. Rules и нативные библиотеки

- `rules.rs`: библиотека/аргумент/классификатор разрешён, если для его `rules` итог вычисления `true`. Правила с пустым списком — разрешено. Для каждого правила: если все условия совпали → итог = `action` (`allow`/`disallow`), иначе правило не влияет; последнее совпавшее правило задаёт итог. Условия:
  - `os.name`: `windows` ↔ Windows, `osx` ↔ macOS, `linux` ↔ Linux;
  - `os.arch`: сопоставление архитектуры процесса/ОС (`x86`, `x86_64`/`amd64`→`x64`, `aarch64`→`arm64` и т.п. по правилам Mojang);
  - `os.version` (если встречается): сравнение с версией ОС; при отсутствии надёжного источника условие считается несовпавшим (консервативно);
  - `features`: поддерживаемые лаунчером признаки — `has_custom_resolution` (истина, если задано разрешение окна), `is_quick_play_multiplayer` (истина, если включён Quick Join), `is_demo_user: false`, `is_quick_play_singleplayer/realms: false`.
- **Нативы:** поддержать оба поколения форматов:
  - legacy: `library.natives[<os>]` (например, `natives-windows-${arch}`) + `downloads.classifiers[<classifier>]`; `${arch}` = `32` для x86, `64` для x64/arm64 (по правилам манифеста);
  - современные классификаторы: `natives-windows`, `natives-windows-arm64`, `natives-macos`, `natives-macos-arm64`, `natives-linux`, `natives-linux-arm64` и т.п. (выбирается классификатор, соответствующий ОС и архитектуре; при наличии `rules` учитываются они).
  - Скачанный JAR нативов кладётся в `libraries/` как обычная библиотека; перед запуском каталог `.minecraft/natives/` очищается и в него распаковываются только `.dll` / `.so` / `.dylib` (без `META-INF/`, с учётом `extract.exclude`). В JVM-аргументы попадает `-Djava.library.path=<natives_directory>` (из version JSON или legacy-шаблона). Нативные JAR не добавляются в classpath как обычные библиотеки.

#### 5.4.3. Аргументы запуска и плейсхолдеры

- **Современный формат (MC 1.13+):** `arguments.jvm` и `arguments.game` — массивы строк и объектов `{ rules?, value: string | string[] }`. Каждый элемент проверяется по `rules`/`features`, значения разворачиваются и подставляются. `mainClass` берётся из слитого version JSON. JVM-аргументы: `[память/пресет/доп. аргументы/опциональный -javaagent Ely.by] + arguments.jvm (после подстановки) + mainClass + arguments.game`.
- **Legacy (MC <= 1.12.2):** `minecraftArguments` — строка; токенизируется с поддержкой кавычек (пробелы разделяют аргументы), подставляются плейсхолдеры. JVM-часть строится по стандартному legacy-шаблону:
  `-Djava.library.path=${natives_directory} -Dminecraft.launcher.brand=${launcher_name} -Dminecraft.launcher.version=${launcher_version} -cp ${classpath}`, затем `mainClass`, затем `minecraftArguments`. Если у версии одновременно есть `arguments`, используется modern-путь (с учётом `inheritsFrom`).
- **Classpath:** все разрешённые библиотеки с `downloads.artifact` (не нативные классификаторы) + client JAR (для загрузчиков — JAR Vanilla-версии, указанный в resolved-профиле); разделитель `;` на Windows, `:` на Linux/macOS. Пути абсолютные.
- **Плейсхолдеры (обязательные):**

| Плейсхолдер | Значение |
|---|---|
| `${natives_directory}` | абсолютный путь `.minecraft/natives` |
| `${launcher_name}` | `Frostborn` |
| `${launcher_version}` | версия приложения (`0.1.0` и т.д.) |
| `${classpath}` | строка classpath |
| `${auth_player_name}` | ник аккаунта |
| `${version_name}` | ID разрешённой/запускаемой версии (resolved version id) |
| `${game_directory}` | абсолютный путь `.minecraft` сборки |
| `${assets_root}` | абсолютный путь `.minecraft/assets` |
| `${assets_index_name}` | ID индекса ассетов (`assetIndex.id` / поле `assets`) |
| `${auth_uuid}` | UUID аккаунта, 32 hex без дефисов |
| `${auth_access_token}` | токен сессии (для оффлайна `0`) |
| `${user_type}` | `msa` (Microsoft), `mojang` (Ely.by), `legacy` (оффлайн) |
| `${version_type}` | тип версии из JSON (`release`, `snapshot`, тип профиля загрузчика) |
| `${user_properties}` | строка JSON, по умолчанию `{}` |

- Дополнительно поддерживаются плейсхолдеры, встречающиеся в манифестах: `${resolution_width}`, `${resolution_height}`, `${quickPlayMultiplayer}`, `${library_directory}`, `${classpath_separator}`. Неизвестный плейсхолдер заменяется пустой строкой с предупреждением в журнале (не в консоль игры). Подстановка выполняется по словарю за один проход, без рекурсивной замены значений.
- **Quick Join:** для MC `>= 1.20` — `--quickPlayMultiplayer <host>:<port>` (при наличии соответствующего правила в `arguments.game` включается feature `is_quick_play_multiplayer` и подставляется `${quickPlayMultiplayer}`; если после сборки аргумента нет — он добавляется явно). Для MC `< 1.20` — `--server <host> --port <port>`. Адрес проверяется (непустой, без пробелов/управляющих символов), порт `1–65535`, по умолчанию `25565`. При выключенном Quick Join аргументы не добавляются.
- **Разрешение окна:** при `has_custom_resolution` подставляются `${resolution_width}`/`${resolution_height}` (из `instance.window`); если version JSON не содержит пары `--width/--height`, они добавляются явно; `--fullscreen` — при включённом полноэкранном режиме (если поддерживается версией; для старых версий допустимо не добавлять). Значения ограничиваются разумным диапазоном (`320–7680`).

#### 5.4.4. ОЗУ, пресеты JVM, окно

- **ОЗУ:** `sysinfo` определяет общий объём RAM. Режим `auto`: `xmx = clamp(round_down_256(total_ram / 2), 1024, 8192)` МиБ; верхняя граница слайдера/ручного значения = `max(512, total_ram - 1024)` МиБ (ОС всегда оставляет минимум ~1 ГиБ), но не меньше 512; если доступный максимум меньше 1024, auto = этот максимум. Минимум — `512` МиБ, значения округляются до `256` МиБ. `-Xmx<...>M`; `-Xms<min(min_mb, xmx)>M`. Для 32-битной Java `xmx` ограничивается `1024` МиБ с предупреждением. UI-слайдер показывает доступный диапазон и подсказку.
- **Пресеты (`jvm.preset`):**

| Пресет | Флаги |
|---|---|
| `standard` («Стандартные») | без дополнительных флагов (только `-Xms`/`-Xmx`) |
| `g1gc` («G1GC оптимизированные») | `-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=200 -XX:+UnlockExperimentalVMOptions -XX:+DisableExplicitGC -XX:+AlwaysPreTouch -XX:G1NewSizePercent=30 -XX:G1MaxNewSizePercent=40 -XX:G1HeapRegionSize=8M -XX:G1ReservePercent=20 -XX:G1HeapWastePercent=5 -XX:G1MixedGCCountTarget=4 -XX:InitiatingHeapOccupancyPercent=15 -XX:G1MixedGCLiveThresholdPercent=90 -XX:G1RSetUpdatingPauseTimePercent=5 -XX:SurvivorRatio=32 -XX:+PerfDisableSharedMem -XX:MaxTenuringThreshold=1` |
| `zgc` («ZGC, Java 21») | `-XX:+UseZGC -XX:+ZGenerational -XX:+AlwaysPreTouch -XX:+DisableExplicitGC`; допустим только с Java 21+; при Java 8/17 запуск блокируется `JAVA_UNSUPPORTED` с подсказкой сменить пресет или Java, UI показывает предупреждение |

- Пользовательские `jvm.extra_args` добавляются после пресета (простая токенизация с кавычками, без shell-исполнения).
- **Окно:** `window.width` (320–7680), `window.height` (240–4320), `fullscreen`; аргументы см. 5.4.3.

#### 5.4.5. Загрузчики (Этап 4)

Все загрузчики приводятся к единому **resolved launch profile**: слитый version JSON в `.minecraft/versions/<resolved-id>/<resolved-id>.json`, список библиотек/аргументов, `mainClass`, ссылка на client JAR Vanilla-версии. Слияние `inheritsFrom`: загружается цепочка родителей; `mainClass` ребёнка переопределяет родителя; `libraries` = родительские + дочерние (с сохранением порядка); `arguments.jvm`/`arguments.game` конкатенируются (родитель → ребёнок); `assets`/`assetIndex`/`downloads` наследуются, если не заданы; `javaVersion` — по правилам 5.3.1. Ошибки установки загрузчика → `LOADER_INSTALL_FAILED` с хвостом лога инсталлятора (без секретов).

| Загрузчик | Получение версий | Установка |
|---|---|---|
| **Fabric** | Fabric Meta v2 (`https://meta.fabricmc.net/v2/versions/loader/<mc>`; профиль `.../loader/<mc>/<loader>/profile/json`) | скачать profile JSON, слить с Vanilla-версией, сохранить resolved version JSON, скачать библиотеки профиля (SHA-1 из манифеста, если есть) |
| **Quilt** | Quilt Meta v3 (`https://meta.quiltmc.org/v3/versions/loader/<mc>`; профиль `.../loader/<mc>/<loader>/profile/json`) | аналогично Fabric; слить libraries/arguments/mainClass, скачать библиотеки |
| **Forge** | официальный список версий/промо для пары MC + Forge (Maven `maven.minecraftforge.net`, promotions) | скачать `forge-<mc>-<forge>-installer.jar`; **создать в `.minecraft` фиктивный `launcher_profiles.json`** (`{"profiles":{},"selectedProfile":"","clientToken":"","authentication":{},"version":3}`), иначе инсталлятор падает; запустить `java -jar <installer.jar> --installClient <абсолютный путь .minecraft>` (Java требуемой major, cwd = `.minecraft`), дождаться кода 0; найти установленный version JSON, слить библиотеки/аргументы/mainClass с Vanilla, сохранить resolved-профиль |
| **NeoForge** | официальный Maven NeoForge для целевой MC (учитывать legacy-координаты для 1.20.1) | скачать `neoforge-<version>-installer.jar`; тот же фиктивный `launcher_profiles.json` и запуск `java -jar <installer.jar> --installClient <...>`; слить установленный version JSON, сохранить resolved-профиль |

Инсталлятор Forge/NeoForge запускается только Rust-процессом под блокировкой сборки; stdout/stderr читаются полностью (без переполнения pipe) и сохраняются в журнал лаунчера (последние строки — в текст ошибки). `installer.jar` хранится во временном каталоге сборки и удаляется после установки. При повторной установке/смене загрузчика старые loader-файлы не ломают Vanilla-базу. Fabric/Quilt libraries скачиваются с проверкой доступных хешей; при их отсутствии файл всё равно проверяется на непустоту/валидность ZIP и перекачивается при повреждении.

#### 5.4.6. Оркестрация запуска и управление процессом

`launch_instance(instance_id)`:

1. Взять эксклюзивную блокировку сборки; если сессия уже запущена → `INSTANCE_HAS_RUNNING_GAME`.
2. Проверить/разрешить активный аккаунт (`last_account_id` сборки или глобальный активный; если у сборки сохранён `last_account_id` и он существует — использовать его, иначе активный глобальный; обновить токен при необходимости). Нет аккаунта → `ACCOUNT_NOT_FOUND`.
3. Для загрузчика: если resolved-профиль отсутствует — установить загрузчик (прогресс `loader`). Для Vanilla собрать базовый профиль.
4. Подобрать Java (`ensure_java`) и проверить совместимость с пресетом (`zgc` → Java 21+).
5. Убедиться в наличии файлов игры/библиотек/нативов/ассетов (при необходимости скачать; прогресс `minecraft`); перераспаковать нативы; проверить наличие authlib-injector.jar для Ely.by.
6. Авто-бэкап миров (`before_launch`, Этап 5+): при ошибке — отменить запуск с понятной ошибкой.
7. Собрать JVM/game аргументы (5.4.3), очистить/подготовить `natives/`, замаскировать секреты в журнале, запустить `tokio::process::Command::new(java).args(...).current_dir(game_directory).stdout(Stdio::piped()).stderr(Stdio::piped())`; на Windows скрыть консольное окно процесса Java (`CREATE_NO_WINDOW`), если это не мешает отладке.
8. Создать `sessionId`, зарегистрировать `GameSession`, эмитить `game-state: starting/running`, читать stdout/stderr построчно (lossy UTF-8), классифицировать уровень, писать в кольцевой буфер (10 000 строк) и батчами отправлять `game-log`.
9. Ожидать завершения процесса. При выходе: `exit_code`, `stopped_by_user`; если код ≠ 0 и остановка не пользователем — запустить анализатор крашей (`analyze_last_crash`), приложить `crashAnalysis` к `game-state: exited/failed`. Обновить `playtime_seconds`, `last_played_at`, `last_session` в `instance.json`, освободить блокировку, эмитить `data-changed`.
10. `stop_instance`: только для запущенной сессии; пометить `stopped_by_user`, завершить процесс (`kill().await`, wait с таймаутом), при необходимости повторить; освободить ресурсы. При выходе из приложения все игровые процессы также завершаются.

Запуск JVM с ошибкой до старта игры (например, `Could not reserve enough space`, `UnsupportedClassVersionError`) не имеет `latest.log`: анализатор использует перехваченный stderr из буфера сессии.

### 5.5. `catalog/` (Этап 6)

#### 5.5.1. Источники и поиск

- Единые типы: `ContentType = mod | modpack | resourcepack | shader`; `CatalogSource = modrinth | curseforge`; `CatalogProjectSummary`, `CatalogProjectDetails`, `CatalogVersion`, `CatalogDependency`.
- **Modrinth API v2** (`https://api.modrinth.com/v2`, без ключей, `User-Agent: Frostborn/<version>`): `/search` с facets по `project_type` (`mod`, `modpack`, `resourcepack`, `shader`), версии игры и загрузчику (для модов/модпаков); `/project/{id}`; `/project/{id}/version` с фильтрацией по `game_versions` и `loaders`; поля файла: `url`, `filename`, `hashes.sha1/sha512`, `size`, `dependencies[]` (`project_id`, `version_id`, `dependency_type` = `required`/`optional`/`incompatible`/`embedded`), `version_number`, `version_type`, `date_published`.
- **CurseForge API** (`https://api.curseforge.com/v1`, заголовок `x-api-key` из `config.curseforge_api_key`, `User-Agent: Frostborn/<version>`): поиск `/mods/search` (игра Minecraft, класс контента, версия, загрузчик, строка), проект `/mods/{id}`, файлы `/mods/{id}/files`, скачивание файла по `downloadUrl` (если `null` — резервный URL `https://edge.forgecdn.net/files/<id/1000>/<id%1000>/<fileName>`), зависимости файла по `relationType` (обязательная = 3; optional/embedded/incompatible не устанавливаются автоматически). Числовые `classId`/`modLoaderType` — константы в `curseforge.rs`, проверяются по актуальной документации CF API.
- **Статус источников (`catalog_sources_status`):** Modrinth всегда `enabled: true`; CurseForge: ключ пуст → `enabled: false, reason: "CURSEFORGE_KEY_MISSING"` (UI показывает мягкую плашку, поиск/установка работают только через Modrinth, без ошибок и падений); ключ есть, но 401/403 → `enabled: false, reason: "CURSEFORGE_KEY_INVALID"` + мягкое уведомление. Сетевые ошибки одного источника не ломают выдачу другого.
- `catalog_search` принимает `contentType`, `query`, `instanceId?`, `sourceFilter`, `page`/`offset`; при выборе сборки учитываются её `minecraft_version` и загрузчик; возвращает объединённый список с бейджами источника и статусы источников. Иконки не загружаются WebView напрямую: backend кэширует их в `<DATA_DIR>/cache/icons/` и отдаёт `catalog_get_icon` как `data:` URL (ограничение размера, fallback-монограмма при ошибке).

#### 5.5.2. Установка в 1 клик и зависимости

- `catalog_install(instanceId, source, projectId, versionId?, taskId)`:
  1. Определить тип контента и выбрать совместимую версию (если `versionId` не задан): подходящие `game_versions`, загрузчик (для модов/модпаков), канал релиза (предпочесть `release`, затем `beta`/`alpha` при отсутствии).
  2. **Рекурсивно разрешить обязательные зависимости** (`required` у Modrinth, `relationType = 3` у CurseForge) с ограничением глубины и обнаружением циклов; для каждой зависимости выбрать совместимую версию (указанный `version_id`/`fileId` либо последнюю подходящую). Если зависимость уже установлена (совпадает SHA-1/отслеживаемый проект) — не скачивать повторно. Несовместимые/необязательные зависимости не ставятся автоматически. Если обязательная зависимость недоступна для сборки → `MOD_DEPENDENCY_FAILED` до изменения файлов.
  3. Скачать все файлы (мод → `.minecraft/mods/`, ресурспак → `resourcepacks/`, шейдер → `shaderpacks/`, имя файла — `filename` после санитизации и проверки на выход из каталога) в staging `.minecraft/.frostborn/staging/<taskId>/`; проверять SHA-1 (и SHA-512 при наличии), размер; прогресс `task-progress` (`kind: "mod"`/`"modpack"`).
  4. После успешной проверки всех файлов перенести их в целевые каталоги (атомарный rename; при конфликте имени с другим содержимым — заменить только если это обновление отслеживаемого файла, иначе ошибка конфликта имени), обновить `.frostborn/content-index.json` и эмитить `data-changed: mods`. При любой ошибке staging удаляется, целевые каталоги не меняются.
- **`content-index.json`** (внутри `.minecraft/.frostborn/`): массив записей `{ fileName, relativeDir, source, projectId, versionId, versionNumber, sha1, installedAt }`. Используется для отображения названий/версий, обновлений CurseForge (по сохранённым `projectId`/`versionId`) и корректной замены файлов. Файлы без записи (установленные вручную/импортированные) всё равно отображаются менеджером; для них доступна проверка обновлений через Modrinth по SHA-1.

#### 5.5.3. Модпаки `.mrpack` и `.zip`

- **`.mrpack` (Modrinth):** ZIP с `modrinth.index.json` (`formatVersion: 1`, `game: "minecraft"`, `name`, `versionId`, `files[]`, `dependencies`). Проверки: все `path` относительные, без `..`, абсолютных путей, запрещённых служебных каталогов (`versions/`, `libraries/`, `assets/`, `natives/`, `logs/`, `crash-reports/`); `env.client == "unsupported"` — файл пропускается; иначе скачивается из `downloads` с проверкой `hashes.sha1`/`sha512` и размера. `dependencies` определяют `minecraft` и загрузчик (`fabric-loader`, `quilt-loader`, `forge`, `neoforge`) → создаётся новая сборка с метаданными, устанавливается загрузчик (Этап 4), скачиваются файлы, затем распаковываются `overrides/` и `client-overrides/` (побеждают последние; `server-overrides/` игнорируются). Защита от Zip Slip и symlink-записей; лимит на размер/число файлов; при ошибке созданная сборка удаляется (rollback). Применяются «Мои привычки» (`apply_on_create`), если включено.
- **CurseForge `.zip`:** ZIP с `manifest.json` (`manifestType: "minecraftModpack"`, `minecraft.version`, `minecraft.modLoaders[]` с `primary: true`, `files[]` с `projectID`, `fileID`, `required`, `overrides`). Определяется загрузчик и его версия, создаётся сборка, устанавливается загрузчик, обязательные файлы скачиваются через CurseForge API (проверка хешей, если API их вернул), распаковывается `overrides/`. Если ключ CurseForge пуст/невалиден — импорт не начинается (или выполняется rollback) и возвращает `CURSEFORGE_KEY_MISSING` с мягким уведомлением UI; Modrinth-модпаки продолжают работать. ZIP без распознаваемого манифеста → `MODPACK_INVALID`.
- Прогресс импорта — `task-progress` (`kind: "modpack"`, этапы `resolving → loader → downloading → verifying → extracting → done`), отмена через `cancel_task` с rollback. Импорт доступен из Каталога и через `dialog.open` (выбор файла).

#### 5.5.4. Проверка обновлений и локальный менеджер

- **`catalog_check_mod_updates(instance_id)`:** для всех файлов `mods/*.jar` и `mods/*.jar.disabled` считается SHA-1. Вызов Modrinth Version Hashes API: `POST https://api.modrinth.com/v2/version_files` (`{ hashes, algorithm: "sha1" }`) для идентификации текущих версий и `POST .../version_files/update` (`{ hashes, algorithm: "sha1", loaders: [<загрузчик сборки>], game_versions: [<mc>] }`) для поиска совместимых обновлений. Для файлов из `content-index` с источником CurseForge дополнительно проверяются доступные файлы через CF API (совместимые с MC/загрузчиком, более новые по дате/ID; обновление только если файл найден). Результат: `ModUpdate { fileName, projectTitle, currentVersion, latestVersion, source, downloadUrl?, fileNameNew, sha1, sha512?, versionId, enabled }`; файлы, для которых обновлений нет или источник неизвестен, не попадают в список (unknown учитываются в счётчике). Для `.jar.disabled` обновление сохраняет отключённое состояние (`*.jar.disabled`).
- **`catalog_apply_mod_updates(instance_id, fileNames[])`:** скачивает новые версии в staging, проверяет хеши, при необходимости доустанавливает обязательные зависимости (та же логика, что в 5.5.2), заменяет старые файлы (имя может измениться — старый файл удаляется), обновляет `content-index.json` и `data-changed`. Ошибка на любом файле откатывает его замену; уже успешно обновлённые файлы остаются согласованными (отчёт по каждому).
- **Локальный менеджер (`catalog_list_installed`, `catalog_set_file_enabled`, `catalog_delete_file`):** отображает `mods/` (файлы `.jar`/`.jar.disabled`, имена, размер, источник/версия из индекса, состояние), `resourcepacks/`, `shaderpacks/`; поиск на стороне UI/через параметр; переключение доступно только для `mods/*.jar` ↔ `*.jar.disabled` (если целевое имя уже занято — `INVALID_INPUT`), удаление — с подтверждением в UI и только внутри соответствующего каталога сборки. Открытие папки — через `shell.open` по пути, полученному от backend. При запущенной игре переключение/удаление запрещено (`INSTANCE_BUSY`/`INSTANCE_HAS_RUNNING_GAME`).

### 5.6. `p2p/` (Этап 7)

#### 5.6.1. Манифест и локальный сервер хоста

- `p2p_start_host(instance_id)` под блокировкой сборки: проверить, что игра не запущена, собрать снимок файлов из `.minecraft` в управляемых каталогах `mods/`, `config/`, `resourcepacks/`, `shaderpacks/` (только обычные файлы; symlink-и пропускаются; для `mods/` включаются только активные `*.jar`, отключённые `*.jar.disabled` не раздаются). Для каждого файла считаются SHA-1 и размер; пути нормализуются в относительные POSIX-пути и проверяются на выход из `.minecraft`.
- Манифест (`GET /s/<token>/manifest.json`):
  `{ schema_version: 1, created_at, profile: { name, minecraft_version, loader: { kind, version }, suggested_java_major }, directories: ["mods","config","resourcepacks","shaderpacks"], files: [{ path, size, sha1 }] }`. Сборка `mods/` без активных jar допустима (Vanilla-сборка с конфигами).
- HTTP-сервер на `axum`: binds `0.0.0.0:0` (ОС выбирает свободный порт; порт возвращается в UI/события). Эндпоинты:
  - `GET /health` → `{ "ok": true, "app": "Frostborn", "version": "<app version>" }` (используется для проверки доступности, без чувствительных данных);
  - `GET /s/{token}/manifest.json` → манифест;
  - `GET /s/{token}/files/{*path}` → файл потоко́во (`Body::from_stream`/`ReaderStream`) с `Content-Length`, `Content-Type: application/octet-stream`, `X-Content-SHA1`; путь ищется **только** в заранее построенной карте `manifest path → PathBuf` (никаких прямых обращений к ФС по пользовательскому пути, directory listing и выхода за пределы сборки).
- `token` — случайные 128+ бит (base64url/hex), генерируются на сессию раздачи; неверный/отсутствующий токен → `404`. CORS не требуется (клиент — Rust `reqwest`). `tower-http` добавляет лимиты/таймауты/заголовки. Хост не должен менять файлы во время раздачи; если файл на диске изменился (размер/невозможность прочитать), сервер возвращает `409/410`, клиент сообщает о несоответствии и предлагает перезапустить раздачу. Graceful shutdown сервера — через `CancellationToken`/oneshot при `p2p_stop_host` или выходе из приложения.
- Если в сборке нет ни одного файла в управляемых каталогах, раздача всё равно возможна (манифест с пустым `files`), но UI предупреждает, что друзьям будут созданы только метаданные сборки без контента.

#### 5.6.2. Автовыбор канала: UPnP → Cloudflare Quick Tunnel

1. **UPnP (`upnp.rs`, `igd-next`):** если `config.p2p.prefer_upnp`:
   - найти шлюз (`search_gateway`), получить внешний IP, добавить TCP-маппинг внешнего порта (сначала совпадающий с локальным; при занятости — подобрать свободный внешний порт) на локальный IP машины и локальный порт сервера, lease ~3600 с (продлевать периодически, пока хост онлайн);
   - **проверить доступность:** `GET http://<external_ip>:<external_port>/health` с таймаутом (2–3 попытки); если внешний IP приватный/недоступен (CGNAT, двойной NAT) или проверка не прошла — снять маппинг (best-effort) и перейти к шагу 2. Ложное срабатывание проверки из-за hairpin NAT безопасно: просто используется туннель.
   - При успехе: канал `upnp`, ссылка `http://<external_ip>:<external_port>/s/<token>/`; при остановке — `remove_port` (best-effort с коротким таймаутом) и остановка сервера.
2. **Cloudflare Quick Tunnel (`tunnel.rs`):**
   - Бинарник ищется в `<DATA_DIR>/tools/cloudflared.exe` (Windows) / `<DATA_DIR>/tools/cloudflared` (Unix). Если файла нет или он не запускается (`--version`), скачать официальный релиз Cloudflare для текущей ОС/архитектуры (Windows amd64 — `cloudflared-windows-amd64.exe`; Linux amd64/arm64 — `cloudflared-linux-amd64`/`-arm64`; macOS — `cloudflared-darwin-amd64.tgz`/`-arm64.tgz` с распаковкой через `flate2`+`tar`; при неподдерживаемой архитектуре — понятная ошибка) во временный файл, проверить базовую валидность (непустой исполняемый файл; на Unix `chmod 0755`), атомарно переместить в `tools/`. Прогресс скачивания — `task-progress` (`kind: "tunnel"`). Скачивание не требует прав администратора.
   - Запуск: `cloudflared tunnel --url http://localhost:<local_port> --no-autoupdate` (без shell, напрямую `tokio::process::Command`; `stdout`/`stderr` = piped; `kill_on_drop(true)`). Фоновые задачи continuously читают stdout/stderr (чтобы не переполнить pipe), `stderr` разбирается регулярным выражением на `https://[a-z0-9-]+\.trycloudflare\.com` (таймаут ~45 с). После получения URL полезно проверить `GET <url>/health`; только затем состояние `online`.
   - **Гарантированное завершение:** `Child` хранится в `AppState`; при `p2p_stop_host`, ошибке запуска, закрытии окна/выходе приложения (`RunEvent::ExitRequested`/`Exit`), а также при drop guard выполняется `kill().await` + ожидание завершения с таймаутом (на Windows при необходимости — принудительное завершение дерева процессов `taskkill /PID <pid> /T /F`; на Unix — kill process group при наличии). Осиротевший `cloudflared` после остановки раздачи недопустим. Сервер axum останавливается, порт освобождается. При ошибке туннеля состояние `error`, процесс убит, пользователь видит сообщение и может повторить.

#### 5.6.3. Код подключения и клиент

- **Код (`code.rs`):** `fb1_` + URL-safe base64 без padding от полной share-ссылки `http(s)://.../s/<token>/`. Клиент принимает и код `fb1_…`, и «сырую» ссылку `http(s)://...`. Нормализация: только схемы `http`/`https`, наличие пути `/s/<token>/` (допускается без завершающего `/`), запрет логина/пароля в URL; невалидный ввод → `P2P_INVALID_CODE`.
- **`p2p_preview_join(code, target_instance_id?)`:** декодировать код → `GET <base>/manifest.json` (таймаут ~15 с, лимит размера ~5 МБ) → валидировать `schema_version`, профиль, уникальность и безопасность путей, формат SHA-1 (40 hex). Вернуть сводку и diff с целевой сборкой (если выбрана): отсутствующие/изменённые/лишние файлы, объём загрузки. Если целевая сборка не выбрана — UI предлагает создать новую по метаданным профиля (MC, загрузчик).
- **`p2p_join(code, target_instance_id?, taskId)`:** синхронизация:
  1. Получить и провалидировать манифест. Если целевая сборка не указана — создать новую (`source.kind = "p2p"`) с метаданными профиля; установить нужный загрузчик (Этап 4) и убедиться в наличии Java (Этап 2) и базовых файлов (Этап 3) — или сделать это после синхронизации контента; порядок фиксирован: метаданные/загрузчик/Java → backup → sync → habits → запуск.
  2. Взять блокировку сборки; запретить при запущенной игре. Для существующей сборки проверить совместимость (та же MC-версия и вид загрузчика; версия загрузчика обновляется до требуемой манифестом); несовместимая цель → `INVALID_INPUT` с предложением создать новую. При синхронизации существующей P2P-сборки обновляются метаданные загрузчика.
  3. Авто-бэкап существующих миров (`before_sync`, если `backups.before_sync`); ошибка бэкапа отменяет синхронизацию.
  4. **Diff по управляемым каталогам** (`mods/`, `config/`, `resourcepacks/`, `shaderpacks/`): локальный SHA-1 каждого обычного файла сравнивается с манифестом; `missing`/`changed` → скачать; `extra` = локальные файлы в этих каталогах, которых нет в манифесте (включая `*.jar.disabled`), → удалить. Symlink-и в управляемых каталогах не обходятся; лишние symlink-и удаляются как ссылки без перехода по ним.
  5. Скачать `missing`/`changed` в staging `.minecraft/.frostborn/p2p-staging-<taskId>/` (путь сохраняется), с проверкой размера и SHA-1; прогресс `task-progress` (`kind: "p2p"`), отмена через `cancel_task`. Пока идёт загрузка, целевые каталоги не меняются. Ошибка любой загрузки/хеша → staging удаляется, сборка остаётся в исходном состоянии.
  6. Применить изменения: перенести проверенные файлы в целевые пути (родительские каталоги создаются), удалить `extra`-файлы и опустевшие подкаталоги внутри управляемых каталогов (сами корневые каталоги не удаляются), обновить `content-index.json` (записи без соответствия в манифесте удаляются; для новых файлов можно сохранить `source: "p2p"` и sha1), эмитить `data-changed`.
  7. Для новой сборки применить «Мои привычки» (`apply_on_create`), если включено.
  8. Вернуть `JoinResult { instanceId, downloaded, removed, skipped, bytesDownloaded }`. UI после успеха автоматически инициирует обычный запуск (`launch_instance`): Java скачивается при необходимости, при отсутствии активного аккаунта показывается шаг входа.
- Безопасность клиента: не выполнять код из манифеста, не распаковывать архивы, не доверять путям (только безопасные относительные пути, нормализация, запрет `..`, абсолютных и зарезервированных имён), ограничивать суммарный размер/число файлов разумными лимитами (защита от переполнения диска — проверять свободное место и вернуть понятную ошибку).
- События `p2p-status` отражают этапы хоста и клиента; `p2p_get_status` возвращает актуальное состояние после перезахода на экран.

### 5.7. `diagnostics/`

#### 5.7.1. Живая консоль (Этап 3)

- `console.rs`: кольцевой буфер на сессию (10 000 строк или ~5 МиБ, что наступит раньше); каждая строка `LogLine { seq, stream, level, line, timestamp }`. Уровень определяется парсером: шаблоны log4j/logback (`[<thread>/LEVEL]`, `[LEVEL]`, `LEVEL:`), `FATAL` маппится в `ERROR`; строки без уровня — `OTHER` (видны во вкладке «Все»). Для stderr без явного уровня допускается эвристика по ключевым словам (`Exception`, `Error` → `ERROR`, `WARN` → `WARN`, иначе `OTHER`).
- stdout/stderr читаются асинхронно (`BufReader::lines`) двумя задачами; батчи до 50 мс / 100 строк отправляются событием `game-log`. `get_console_history` возвращает буфер для текущей/последней сессии (после перехода между вкладками/перезахода).
- UI: фильтры `Все / INFO / WARN / ERROR`, поиск по подстроке (без учёта регистра), копирование видимых/отфильтрованных строк в буфер обмена, очистка отображения, автопрокрутка (отключается при ручном скролле вверх), индикатор статуса (`Запуск…`, `Работает`, `Завершено с кодом N`, `Остановлено`). Консоль не отображает JVM-команду с токенами.

#### 5.7.2. Анализатор крашей (Этап 3)

- Запускается автоматически при завершении процесса с ненулевым кодом (и не по кнопке «Остановить»), а также по `analyze_last_crash(instance_id)`. Источники: самый новый `crash-reports/crash-*.txt` (изменённый после старта сессии; если такого нет — последний существующий) и `logs/latest.log`, при раннем падении JVM — буфер stderr сессии. Файлы читаются lossy UTF-8 с ограничением размера (crash ~2 МБ, log ~4 МБ).
- `CrashAnalysis { category, title, summary, culpritMods: [{ name, fileName?, reason }], recommendations: [string], evidence: [string], reportPath?, logPath?, exitCode, analyzedAt }`.
- Категории и эвристики:
  - **`OUT_OF_MEMORY`:** `java.lang.OutOfMemoryError`, `Java heap space`, `GC overhead limit exceeded`, `Metaspace`, `Could not reserve enough space for object heap`, `There is insufficient memory for the Java Runtime Environment`. Рекомендации: увеличить `-Xmx` (в пределах доступной RAM), закрыть лишние приложения, проверить разрядность Java.
  - **`JAVA_INCOMPATIBLE`:** `UnsupportedClassVersionError`, `compiled by a more recent version of the Java Runtime`, `class file version N` (52→Java 8, 53→9, …, 61→17, 65→21), сообщения загрузчиков/модов о требуемой Java (`requires Java 21`, `Unsupported Java`). Рекомендации: переключить сборку на авто-режим Java или нужную major-версию (5.3.1).
  - **`MOD_CONFLICT`:** `crash-reports` секции `Suspected Mods`, `Mixin apply failed`, `Mod ... requires ...`, `Duplicate mods`, `Incompatible mods found`, `Missing or unsupported mandatory dependencies`, стектрейсы с пакетами/идентификаторами модов, имена mixin-конфигов. Дополнительно анализатор строит карту `mod id → jar` из `mods/*.jar` (читает `fabric.mod.json`, `quilt.mod.json`, `META-INF/mods.toml`, `META-INF/neoforge.mods.toml` внутри JAR через `zip`) и сопоставляет упоминания, чтобы вернуть конкретные `culpritMods` с файлами и причиной. При явной нехватке обязательной зависимости категория `MOD_DEPENDENCY` (тот же набор полей, рекомендации — установить/включить зависимость).
  - **`UNKNOWN`:** если ни одна эвристика не сработала — сводка по коду выхода и последним строкам ERROR/исключения; без выдумывания причины.
- Приоритет при смешанных признаках: OOM и несовместимая Java определяются по явным сигнатурам; затем конфликт модов; иначе UNKNOWN. В `evidence` включаются 3–8 релевантных строк/цитат; пути к отчёту/логу возвращаются для кнопки «Открыть отчёт». Результат сохраняется в `last_session` (`crash_category`) и прикладывается к событию `game-state`. Анализатор не заменяет консоль и не скрывает вывод игры.

---

## 6. Безопасность и надёжность (сводно)

- **Границы:** только Rust работает с сетью/ФС/процессами; минимальные capabilities; CSP без внешних источников; белый список URL; никаких секретов во frontend/событиях/логах/командной строке (маскирование).
- **Пути и архивы:** все внешние пути (импорт, `.mrpack`/`.zip`, P2P-манифест, записи ZIP) проверяются на относительность, отсутствие `..`, абсолютных путей, symlink-выходов; распаковка в staging; лимиты на размер/число файлов; запись только в разрешённые каталоги сборки/рантайма.
- **Целостность:** SHA-1 для файлов Minecraft/Modrinth/P2P, SHA-256 для Temurin; проверка перед публикацией файла; staging + атомарная замена; бэкапы миров перед запуском/синхронизацией/восстановлением.
- **Сеть:** TLS только через `rustls`; `User-Agent: Frostborn/<version>`; таймауты подключения/чтения; ограниченные повторы с backoff; ограничение размера манифестов/ответов; отсутствие ключа/невалидный ключ CurseForge не приводит к падению.
- **Процессы:** Java/installer/cloudflared запускаются без shell; stdout/stderr непрерывно читаются; при остановке/выходе из приложения процессы убиваются и ожидаются; `cloudflared` — `kill_on_drop` + явный kill + fallback; UPnP-маппинг снимается best-effort.
- **Данные:** атомарные JSON-записи; валидация `schema_version`; повреждённый файл не приводит к panic (ошибка с предложением исправить/пересоздать); `accounts.json` и `config.json` не логируются; `content-index.json` — вспомогательный, его повреждение восстанавливается сканированием каталогов.

---

## 7. Этапы реализации

> Детальные чекбоксы, зависимости и критерии приёмки — в `ROADMAP.md`. Ниже — технический объём этапов. Каждый этап заканчивается проверками `cargo check` (в `src-tauri`) и `npm run build`, ручным smoke-сценарием и обновлением статуса. Этапы идут строго по одному.

### Этап 1 — Инициализация Tauri v2 + Frostborn UI

- Инициализация проекта: React 18 + TypeScript + Vite + Tailwind 3.4 + `lucide-react`; Tauri v2 в `src-tauri/` с `tauri.conf.json`, плагинами `dialog`/`shell`, `capabilities/default.json` (`core:default`, `dialog:allow-open`, `shell:allow-open`), CSP.
- Структура модулей Rust (`core`, `auth`, `java`, `minecraft`, `catalog`, `p2p`, `diagnostics`), `AppState`, `AppPaths`, `AppError`, `EventSink`, реестр задач, `data-changed`.
- Реальный backend Этапа 1: `config.json` (чтение/запись/валидация/маскирование CurseForge-ключа), CRUD сборок (`instances/<id>/instance.json`, создание каталогов `.minecraft`, сохранение настроек запуска), оффлайн-аккаунты (`accounts.json`, `add_offline_account`, UUID v3, активный аккаунт, удаление), `get_app_info`.
- Полный UI Frostborn: дизайн-токены, сайдбар с логотипом, все маршруты и экраны (Сборки, экран сборки с 5 вкладками, Аккаунты, Каталог, P2P, Общие настройки), модальные окна, таблицы, прогресс-бары, пустые состояния, тосты, скелетоны.
- Этапное гейтирование: элементы, зависящие от Этапов 2–7 (Java-рантаймы, запуск/консоль, загрузчики, Microsoft/Ely.by, импорт, привычки, бэкапы, Каталог, P2P), отображаются с явной подписью этапа и не вызывают фиктивных команд. Модули будущих этапов не содержат заглушек-команд.
- Результат: приложение запускается, конфиг/сборки/оффлайн-аккаунты сохраняются между перезапусками, весь UI и навигация работают.

### Этап 2 — Менеджер Java

- `java/`: поиск JDK/JRE в системе и `runtimes/`, определение версии/архитектуры; маппинг требуемой Java (8 / 17 / 21) по версии MC; автоскачивание и распаковка портативного Eclipse Temurin JRE через Adoptium API v3 с SHA-256, `runtime.json`, staging и отменой; выбор рантайма (`ensure_java`).
- UI: активация секции Java в «Настройках запуска» и «Общих настройках»: список найденных рантаймов, авто/ручной режим, кнопка скачивания Temurin с прогресс-баром и отменой; реальные ошибки сети/места/архитектуры.
- Результат: на чистой машине можно скачать Temurin 8/17/21 с прогрессом; рантайм появляется в `runtimes/` и находится детектором; для любой сборки определяется корректная требуемая Java.

### Этап 3 — Ядро Vanilla Minecraft, запуск, консоль, анализатор крашей

- `minecraft/`: загрузка/кэш `version_manifest_v2.json` и version JSON; скачивание `client.jar`, библиотек, нативов и ассетов (`Semaphore(16)`, SHA-1, `.part`, повторы, отмена, прогресс); проверка и починка файлов; `rules` (ОС/архитектура/features); классификаторы/нативы и распаковка `.dll/.so/.dylib` в `natives/`; modern `arguments` и legacy `minecraftArguments` со всеми плейсхолдерами; ОЗУ auto/слайдер, пресеты JVM (standard/G1GC/ZGC только Java 21), разрешение окна, Quick Join (`--quickPlayMultiplayer` для 1.20+, `--server`/`--port` для старых); запуск процесса, стриминг логов, остановка.
- `diagnostics/`: живая консоль (события, буфер, фильтры, поиск, копирование), анализатор крашей (`crash-reports/` и `latest.log`, OOM / несовместимая Java / конфликт модов / зависимости / UNKNOWN).
- UI: активация кнопки «Играть» (с оффлайн-аккаунтом из Этапа 1), подготовки/проверки/починки файлов, вкладки «Консоль», карточки анализа краша, выбора версии MC из манифеста при создании сборки, полей ОЗУ/JVM/окна/Quick Join.
- Результат: Vanilla-сборка (современная и legacy) скачивается, проверяется, чинится и запускается; консоль работает в реальном времени; ненулевой выход даёт корректный разбор.

### Этап 4 — Загрузчики Fabric, Quilt, Forge, NeoForge

- `minecraft/loaders/`: получение версий (Fabric Meta v2, Quilt Meta v3, Forge/NeoForge Maven/promotions), слияние `inheritsFrom`/libraries/arguments/mainClass; установка Forge/NeoForge через `installer.jar` с обязательным фиктивным `launcher_profiles.json` и `java -jar installer.jar --installClient <dir>`, разбор результата; автоматическая установка/переустановка загрузчика при запуске; прогресс/ошибки.
- UI: активация выбора загрузчика и его версии в создании профиля, отображение бейджей/версии, установка загрузчика с прогрессом, обработка ошибок инсталлятора.
- Результат: создание, установка и запуск сборок на всех четырёх загрузчиках; Forge/NeoForge инсталлятор успешно работает благодаря фиктивному `launcher_profiles.json`.

### Этап 5 — Авторизация, импорт, «Мои привычки», бэкапы миров

- `auth/`: Microsoft OAuth 2.0 Device Code Flow (Xbox Live → XSTS → Minecraft → профиль/UUID, refresh_token и автообновление, ошибки XErr), Ely.by (OAuth PKCE через `https://ely.by` + системный браузер, refresh, автоскачивание `authlib-injector.jar`, автоматический `-javaagent:<path>/authlib-injector.jar=ely.by`), полировка и проверка оффлайн-провайдера (базовая реализация — Этап 1).
- `core/import.rs`: адаптеры Prism Launcher, MultiMC, Modrinth, CurseForge; предпросмотр и импорт через `dialog.open`; перенос только пользовательского контента; установка загрузчика/файлов заново.
- `core/habits.rs`: снимок и автоприменение `options.txt`, `servers.dat`, `resourcepacks/` к новым сборкам/импортам/модпакам/P2P-сборкам; ручное применение; настройки в UI.
- `core/backups.rs`: ZIP-бэкапы миров, список, восстановление, удаление, retention, авто-бэкап `before_launch`/`before_sync`/`before_restore`; интеграция в `launch_instance`.
- UI: активация входа Microsoft (модалка с кодом) и Ely.by, кнопок импорта, вкладки «Миры и бэкапы», секций «Мои привычки» в настройках и «Обзор».
- Результат: все три типа аккаунтов работают; Ely.by-запуск содержит корректный `-javaagent`; импорт из каждого источника; привычки автоматически применяются к новым сборкам; бэкапы создаются/восстанавливаются, авто-бэкап срабатывает перед запуском.

### Этап 6 — Каталог контента и менеджер модов

- `catalog/`: Modrinth API v2 и CurseForge API (ключ из настроек; отсутствие/невалидность ключа — мягкий статус без падений); поиск по вкладкам `Моды/Модпаки/Ресурспаки/Шейдеры`; установка в 1 клик с рекурсивными обязательными зависимостями; `.mrpack` и CurseForge `.zip`; проверка обновлений модов по SHA-1 через Modrinth Version Hashes API (+ CF по индексу); применение обновлений; локальный менеджер (`mods` `.jar`↔`.jar.disabled`, удаление, поиск, открытие папки); кэш иконок.
- UI: активация экрана «Каталог контента», модальных окон установки, импорта модпака через `dialog.open`, вкладки «Моды» (установленные, переключатели, обновления, поиск, открыть папку), мягкой плашки CurseForge.
- Результат: Modrinth работает сразу без ключей; CurseForge без ключа не ломает UI; зависимости и обновления работают; модпаки устанавливаются в рабочие сборки.

### Этап 7 — P2P-раздача и синхронизация сборок

- `p2p/`: axum-сервер на свободном порту, манифест с SHA-1, защищённые токеном эндпоинты; UPnP (`igd-next`) с проверкой доступности и снятием маппинга; автоматическая загрузка и запуск `cloudflared`, парсинг `*.trycloudflare.com` из stderr, гарантированное убийство процесса; код `fb1_…` и ссылка; клиент: декодирование кода, манифест, preview, staging-загрузка с проверкой SHA-1, удаление лишних файлов в управляемых каталогах, бэкап `before_sync`, привычки для новой сборки, интеграция с установкой загрузчика/Java/запуском; события `p2p-status`.
- UI: активация экрана «P2P-раздача» (хост и клиент), индикатор канала, копирование кода/ссылки, прогресс синхронизации, автозапуск после подключения.
- Результат: хост поднимает раздачу через UPnP или Cloudflare, остановка гарантированно убивает туннель; клиент по коду/ссылке синхронизирует сборку с точным соответствием файлов и запускает её. Stage-gated элементов в приложении не остаётся.

---

## 8. Проверка качества и Definition of Done

- **Обязательные автоматические проверки после каждого этапа:** `cargo check` в `src-tauri`, `npm run build` в корне; `cargo test` в `src-tauri` (когда есть тесты). Все ошибки исправляются до завершения этапа.
- **Юнит-тесты (минимум):** offline UUID против эталонных векторов Java; compare версий MC и маппинг Java; выбор классификатора нативов и вычисление rules; сборка аргументов modern/legacy и подстановка всех плейсхолдеров, Quick Join для 1.20+ и <1.20, пресеты JVM; слияние `inheritsFrom`; парсинг `mmc-pack.json`/`profile.json`/`minecraftinstance.json` и манифестов `.mrpack`/CF zip; diff и пути P2P; парсинг уровней логов; категории анализатора крашей на фикстурах; валидация путей и защита от Zip Slip.
- **Интеграционные проверки:** локальный HTTP-сервер (P2P) для сценариев host/client, фикстуры ответов API, тесты процесса/таймаутов/отмены; сетевые API — ручной smoke на реальных запросах.
- **Ручной smoke каждого этапа** — по сценарию из `ROADMAP.md`; результат фиксируется в отчёте.
- **DoD:** все критерии этапа выполнены; сборки проходят; нет `todo!()`, `unimplemented!()`, mock-данных и фиктивных команд; stage-gated элементы только для будущих этапов; границы Rust/UI и capabilities соблюдены; `ROADMAP.md` и статус обновлены.

---

## 9. Риски и меры

| Риск | Мера |
|---|---|
| CGNAT/закрытый UPnP не позволяет прямую раздачу | Автопроверка доступности и автоматический fallback на Cloudflare Quick Tunnel; статус канала в UI |
| Осиротевший `cloudflared` после остановки/закрытия приложения | `kill_on_drop`, явный kill + wait, fallback `taskkill /T /F` на Windows, обработка `ExitRequested`/`Exit`, очистка при ошибках старта |
| Изменение файлов сборки во время раздачи | Снимок манифеста; сервер отдаёт только файлы из карты манифеста; при изменении — 409/410 и понятная ошибка клиенту |
| Forge/NeoForge installer падает без `launcher_profiles.json` | Всегда создавать валидный фиктивный `launcher_profiles.json` в целевом `.minecraft` перед запуском installer |
| Несовпадение требуемой Java и реальности (снапшоты, старые версии) | Явные пороги из ТЗ; fallback по version JSON; ручной выбор Java; понятные ошибки `JAVA_UNSUPPORTED` |
| Отсутствие ключа/лимиты CurseForge | Мягкий статус источника, работа только через Modrinth, отсутствие падений; ключ не возвращается во frontend |
| Некорректные/враждебные архивы и P2P-манифесты | Строгая валидация путей, staging, запрет symlink-выходов, лимиты размера/числа файлов, проверка хешей |
| Потеря миров при синхронизации/восстановлении/запуске | Авто-бэкапы `before_launch`/`before_sync`/`before_restore`, staging-восстановление, запрет операций при запущенной игре |
| Долгая загрузка/сеть и зависший UI | Потоковые загрузки, `Semaphore(16)`, прогресс-события, отмена задач, таймауты и повторы с backoff |
| Утечка токенов через логи/события/аргументы | Маскирование, `AccountSummary` без секретов, ключ CF только в Rust, проверка журналов и текстов ошибок |
| Большие логи модов | Кольцевой буфер с лимитом, батчи `game-log` (50 мс/100 строк), фильтрация и поиск на UI, анализ файлов с ограничением размера |
| Недоступность сети при старте | Кэш `version_manifest_v2.json`, кэш authlib-injector.jar и уже скачанных файлов; понятные ошибки с повтором |
| Плавающие версии API/зависимостей | Фиксация в `Cargo.lock`/`package-lock.json`; изоляция endpoint’ов в модулях; проверка актуальной документации Ely.by/CurseForge на соответствующих этапах |

---

## 10. Сводка зафиксированных решений

1. **Данные:** единый `<DATA_DIR>`; сборки в `instances/<id>/` с `instance.json` и изолированным игровым каталогом `.minecraft/`.
2. **Границы:** все сеть/файлы/хеши/архивы/процессы — в Rust; frontend — `invoke`/`listen` + узкие `dialog.open` и `shell.open`; capabilities только `core:default`, `dialog:allow-open`, `shell:allow-open`.
3. **Оффлайн-аккаунт** реализуется уже на Этапе 1 (нужен для рабочего менеджера аккаунтов и сквозного запуска Vanilla на Этапе 3); на Этапе 5 он проверяется и полируется вместе с Microsoft и Ely.by.
4. **Этапное гейтирование UI:** элементы будущих этапов видны, но заблокированы с подписью этапа; фиктивные данные и заглушки запрещены; после Этапа 7 гейтов нет.
5. **«Мои привычки»:** снимок `options.txt`, `servers.dat`, `resourcepacks/`; автоприменение к новым сборкам/импортам/модпакам/P2P-сборкам; ресурспаки дополняются, `options.txt`/`servers.dat` заменяются; для P2P привычки применяются после синхронизации.
6. **Бэкапы:** ZIP на каждый мир + JSON-метаданные; триггеры `manual`/`before_launch`/`before_sync`/`before_restore`; ошибка авто-бэкапа отменяет операцию.
7. **P2P:** локальный `axum` на свободном порту; манифест с SHA-1; UPnP с проверкой `/health`, иначе `cloudflared` Quick Tunnel; код `fb1_…` (base64url ссылки) или прямая ссылка; staging-синхронизация и удаление лишних файлов в `mods/`, `config/`, `resourcepacks/`, `shaderpacks/`.
8. **Иконки каталога** не загружаются WebView напрямую — кэш в Rust и выдача через `data:` URL.
9. **Проверки:** `cargo check` в `src-tauri` + `npm run build` после каждого этапа обязательны.
