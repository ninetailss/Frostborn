# Frostborn UX-улучшения после теста «Глазами новичка» — план реализации

> **Для агентов:** выполнять задачи по порядку; после каждой задачи — проверка компиляции/тестов.

**Цель:** реализовать связку Подход A «Быстрый старт» + Подход C «Умные дефолты и спойлеры» по отчёту `C:\Users\nikit\Documents\SecondBrain\Projects\Frostborn\UX-Novice-Test.md`.

**Архитектура:** backend (Rust/Tauri) чинит Java 25, общий кэш ассетов/библиотек/версий в `shared/minecraft`, прогресс и детект стартового краша; frontend (React/TS/Tailwind) получает быстрый старт, спойлеры «Для продвинутых/разработчиков», человеческие тексты, бейджи каталога, P2P-приглашение и тосты в правом нижнем углу.

**Стек:** Tauri v2, Rust (tokio/reqwest/serde), React 18, TypeScript strict, Tailwind 3.4, lucide-react.

**Спецификация:** `C:\Users\nikit\Documents\SecondBrain\Projects\Frostborn\UX-Novice-Test.md`, `AGENTS.md`, `PROJECT_PLAN.md`.

## Глобальные ограничения
- Дизайн-система Frostborn: токены `src/styles/index.css`, `bg-frost-*`, `text-frost-*`, один акцент `sky-400`; без эмодзи-иконок, без `any`, без сети/файлов из frontend.
- Все IPC-команды возвращают `Result<T, AppError>`; DTO в camelCase, файлы на диске в snake_case; секреты не отдаются наружу.
- Не ослаблять тесты; `cargo check`, `cargo test`, `npm run build` обязательны до отчёта.
- Язык UI и документации — русский; идентификаторы кода — английские.

## Review Focus
- `javaVersion.majorVersion = 25` в version JSON и версия MC `26.x` без `javaVersion` → требуется Java 25, автоскачивание Temurin 25.
- Первый запуск после скачивания ассетов: процент не достигает 100% раньше времени; этап меняется на «Распаковка нативов…» → «Запуск Java…».
- Две сборки одной версии MC: второй запуск не качает ассеты/библиотеки/client.jar заново (общие пути в `shared/minecraft`).
- Стартовый краш (Vanilla `UnsupportedClassVersionError`, Fabric `MixinInitialisationError` с висящим окном) → статус «Запуск игры…» → «Игра закрылась с ошибкой», playtime не растёт, карточка разбора над консолью с кнопкой действия.
- P2P-ошибка с длинным текстом не ломает вёрстку (перенос слов), тосты не перекрывают шапку и не дублируются.

---

### Task 1: Java 25 (backend + UI)

**Files:** `src-tauri/src/java/mod.rs`, `src-tauri/src/java/adoptium.rs`, `src-tauri/src/core/instances.rs`, `src/features/java/JavaSettingsCard.tsx`, `src/features/instances/tabs/LaunchSettingsTab.tsx`, `src/features/instances/tabs/OverviewTab.tsx`.

- [ ] `required_java_major`: `year >= 26` → 25; `<= 1.16.5` → 8; `< 1.20.5` → 17; иначе 21.
- [ ] `normalize_supported_major`: `<=8→8`, `<=17→17`, `<=21→21`, иначе `25`.
- [ ] `ensure_runtime_for_major`, `adoptium::install_temurin`, `validate_java` допускают `8 | 17 | 21 | 25`.
- [ ] Тесты: `required_java_major("26.4.1") == 25`, `normalize_supported_major(25) == 25`, `validate_java(major: 25)` ok, `install_temurin(26)` → `JAVA_UNSUPPORTED`.
- [ ] UI: `MAJORS = [8, 17, 21, 25]`, подсказка в `LaunchSettingsTab` про Java 25 для 26.x.

### Task 2: Общий кэш Minecraft (`shared/minecraft`)

**Files:** `src-tauri/src/paths.rs`, `src-tauri/src/minecraft/version.rs`, `src-tauri/src/minecraft/files.rs`, `src-tauri/src/minecraft/loaders/mod.rs`, `src-tauri/src/minecraft/launch.rs`, `src-tauri/src/minecraft/args.rs`.

- [ ] `AppPaths::shared_minecraft_dir()` = `<DATA_DIR>/shared/minecraft`; `ensure_dirs` создаёт каталог; `GAME_SUBDIRS` без `versions/libraries/assets`.
- [ ] `migrate_legacy_instance_caches()` в `resolve()`: переносит `instances/*/.minecraft/{assets,libraries,versions}` в `shared/minecraft` (merge-move, без перезаписи существующего).
- [ ] `plan_files(version, game_dir, shared_dir, ctx)`: client.jar, libraries, asset index/objects — в `shared_dir`; нативы и legacy-зеркала — в `game_dir` инстанса.
- [ ] `classpath_for_plan(plan, shared_dir)`; `resolve_for_instance`/`ensure_vanilla_json_in` и загрузчики читают/пишут `versions/` в `shared_dir`.
- [ ] `LaunchArgContext.libraries_dir`; `assets_root` = `shared/assets`; `library_directory` = `shared/libraries`; `natives_dir` = инстанс.
- [ ] Тесты: два инстанса одной версии → одинаковые destination у client.jar/библиотек/ассетов; миграция legacy-кэша; `plan_files` тесты обновлены.

### Task 3: Прогресс запуска и детект стартового краша

**Files:** `src-tauri/src/core/progress.rs`, `src-tauri/src/minecraft/files.rs`, `src-tauri/src/minecraft/launch.rs`, `src-tauri/src/core/instances.rs`, `src-tauri/src/diagnostics/crash.rs`, `src/components/ui/TaskProgressView.tsx`.

- [ ] `snapshot`: процент = min(по файлам, по байтам) при `total > 1`; иначе байты/файлы. Тест: 9/10 файлов и 1000/1000 байт → 90%.
- [ ] `TaskProgressView`: активный прогресс показывает `min(99, floor(percent))`.
- [ ] Явные этапы: «Загрузка ассетов…» → «Распаковка нативов…» → «Подготовка аргументов запуска…» → «Запуск Java…», `tracing::info!` на переходах.
- [ ] `GameSession.ready`, `SessionSummaryDto.ready`, `InstanceDetailDto.gameReady`; при спавне событие `game-state: starting`, при маркере окна (или 20 с без краша) — `running`.
- [ ] Лог-монитор: фатальные стартовые сигнатуры до окна → через 2.5 с процесс завершается, `failed` + `CrashAnalysis`; playtime не начисляется, если окно не стартовало или краш < 60 с.
- [ ] `CrashAnalysis.required_java_major`; парсинг `JAVA_25`; человечные рекомендации; тесты на 26.4.1 и Fabric JAVA_25.

### Task 4: Карточка краша над консолью и кнопки действий

**Files:** `src/lib/types.ts`, `src/features/instances/tabs/ConsoleTab.tsx`, `src/features/instances/InstancePage.tsx`, `src/features/instances/InstancesPage.tsx`, `src/features/instances/tabs/OverviewTab.tsx`.

- [ ] `CrashAnalysisCard` рендерится до карточки консоли; стек — в `<details>` «Подробнее для поддержки».
- [ ] Кнопка действия: `JAVA_INCOMPATIBLE` → «Скачать Java {N} и перезапустить» (install → java auto → launch); `OUT_OF_MEMORY` → «Увеличить память и перезапустить»; иначе «Перезапустить игру» (+ «Открыть моды» для модовых категорий).
- [ ] Статусы: «Запуск игры…» (starting) / «Игра запущена» / «Игра закрылась с ошибкой»; в шапке и карточке — «Завершился с ошибкой» без прироста «В игре».

### Task 5: «Быстрый старт», подсказка ника, загрузчики

**Files:** `src/features/instances/InstancesPage.tsx`, новый `src/features/instances/QuickStart.tsx`, `src/features/instances/CreateInstanceModal.tsx`, `src/features/instances/ImportModal.tsx` (нет), `src/features/accounts/AddOfflineModal.tsx` (реиспользование).

- [ ] Пустой экран: 3 карточки — «Просто играть» (Vanilla последней стабильной + запуск), «Играть с модами» (Fabric + «Рекомендуется для большинства модов и оптимизации» + опция «Оптимизация в 1 клик»: Sodium/Iris/Lithium), «Готовый модпак» (→ `/catalog?tab=modpacks`); ниже — «Создать сборку вручную».
- [ ] Если аккаунтов 0 — мягкая плашка «Введите ник для игры» с кнопкой, открывающей `AddOfflineModal`.
- [ ] `CreateInstanceModal`: видимые однострочные описания Fabric/Forge/NeoForge/Quilt; убрать дубль тоста «Сборка создана» (оставить тост родителя).

### Task 6: «Настройки запуска» — спойлер «Для продвинутых»

**Files:** `src/features/instances/tabs/LaunchSettingsTab.tsx`, `src/components/ui/SettingsControls.tsx`, `src/features/settings/SettingsPage.tsx`.

- [ ] Наверху: Память («Авто (4 ГБ — рекомендуется)», ручной режим — пресеты 4/6/8 ГБ без `-Xmx/-Xms`), Java-сводка («Java: Авто (подходит)») с кнопкой «Проверить и исправить», Окно игры.
- [ ] В `<details>` «Для продвинутых»: загрузчик, JVM-пресеты/аргументы, ручная Java/поиск/Temurin, Quick Join.
- [ ] В `MemoryField` человеческие подписи и предупреждение при < 2 ГБ.

### Task 7: «Общие настройки», привычки, аккаунты

**Files:** `src/features/settings/SettingsPage.tsx`, `src/features/instances/CaptureHabitsModal.tsx`, `src/features/instances/tabs/OverviewTab.tsx`, `src/features/accounts/AccountsPage.tsx`.

- [ ] «Аккаунты и API» → `<details>` «Для разработчиков» (открывается при `?dev=1`); JVM-пресет в «Запуск по умолчанию» — под «Для продвинутых».
- [ ] «Мои привычки»: подзаголовок-польза, вложенные переключатели `disabled` при выключенном автоприменении, человеческие названия («Настройки игры», «Список серверов»), меньше слова «снимок».
- [ ] «Аккаунты»: Microsoft/Ely.by — «Пока недоступно» без client ID/secret, кнопка «Как включить» → `/settings?dev=1`; оффлайн — основной рекомендуемый.

### Task 8: Тосты, каталог/моды, P2P

**Files:** `src/components/ui/Toast.tsx`, `src/features/catalog/CatalogPage.tsx`, `src/features/catalog/ProjectModal.tsx`, `src/features/instances/tabs/ModsTab.tsx`, `src/features/p2p/P2pPage.tsx`, `src-tauri/src/catalog/commands.rs`, `src-tauri/src/catalog/installed.rs`, `src-tauri/src/p2p/code.rs`, `src-tauri/src/p2p/client.rs`, `src/lib/types.ts`.

- [ ] Тосты: `fixed bottom-5 right-5`, дедупликация по tone+title+description, ошибки авто-скрываются (10 с).
- [ ] Каталог: «Загружаем моды…» на скелетонах, бейджи «Совместимо»/«Установлено», описание под `<details>` «Полное описание» (очищенный markdown), при сетевой ошибке — «Нет подключения к интернету» + «Повторить» (backend возвращает `NETWORK_ERROR`, если все источники недоступны).
- [ ] Установленные моды: `displayName` из метаданных JAR (fabric/quilt/forge/neoforge) + имя файла мелким mono ниже.
- [ ] P2P: главная кнопка «Скопировать приглашение» (готовый текст), детали под «Подробнее», нейтрально-синий баннер «Раздача идёт через интернет — настраивать роутер не нужно», дружелюбные ошибки без `manifest.json`/URL, `break-words`, без дублирующих тостов, одна строка статуса вместо 5 плиток.

### Task 9: Проверка и документация

- [ ] `cargo check`, `cargo test`, `npm run build` — без ошибок.
- [ ] Playwright (mock `__TAURI_INTERNALS__` на vite dev): пустой экран «Сборок», модалка «Новая сборка», «Настройки запуска» (свёрнутый/раскрытый спойлер), «Общие настройки» (привычки/разработчики), «Аккаунты», каталог (скелетоны/ошибка сети/бейджи), P2P (онлайн/ошибка), консоль с карточкой краша; скриншоты в `ux-screens-after/`.
- [ ] Obsidian: `UX-Novice-Test.md` (статус + чекбоксы), `Frostborn.md`, `task_plan.md`; при необходимости DevLog.
