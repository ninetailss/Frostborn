# Task Plan — Frostborn: UX-улучшения по тесту «Глазами новичка» (2026-12-21)

## Цель
Реализовать план UX-улучшений из `C:\Users\nikit\Documents\SecondBrain\Projects\Frostborn\UX-Novice-Test.md` (Подход A «Быстрый старт» + Подход C «Умные дефолты и спойлеры»): 4 приоритетных блока. План: `docs/superpowers/plans/2026-12-21-ux-novice-improvements.md`.

## Шаги
1. [x] Backend: Java 25 (`java/mod.rs`, `java/adoptium.rs`, `core/instances.rs`) + тесты.
2. [x] Backend: общий кэш `shared/minecraft` (paths, version, files, loaders, launch, args) + миграция + тесты.
3. [x] Backend: прогресс (сброс счётчиков в `set_totals`, min items/bytes), этапы запуска, детект стартового краша, `ready`/`gameReady`, playtime без стартовых падений, `CrashAnalysis.required_java_major` + тесты.
4. [x] Frontend: карточка краша над консолью + кнопки действий, статусы «Запуск игры…/Игра закрылась с ошибкой».
5. [x] Frontend: «Быстрый старт» на пустом экране, плашка «Введите ник для игры», описания загрузчиков, удаление дубля тоста.
6. [x] Frontend: «Настройки запуска» — верхние понятные опции + спойлер «Для продвинутых»; человеческая память.
7. [x] Frontend: «Общие настройки» — «Для разработчиков», привычки (disabled, человеческие названия, польза), аккаунты без жаргона.
8. [x] Frontend/backend: тосты в правый нижний угол + дедупликация; каталог (скелетоны, бейджи, спойлер описания, оффлайн-ошибка); установленные моды (человеческие названия); P2P (приглашение, синий баннер, дружелюбные ошибки, перенос слов).
9. [x] Проверки: `cargo check --all-targets` OK (без предупреждений), `cargo test` 137 passed, `npm run build` OK, Playwright-скриншоты `ux-screens-after/` (19 экранов, 0 ошибок консоли).
10. [x] Документация: Obsidian `UX-Novice-Test.md`, `Frostborn.md`, DevLog, `PROJECT_PLAN.md`, `ROADMAP.md`, `AGENTS.md`, этот `task_plan.md`.
11. [x] Релиз 0.2.1 (2026-12-21): версия поднята до 0.2.1; `npm run tauri build -- --bundles nsis` → `src-tauri/target/release/bundle/nsis/Frostborn_0.2.1_x64-setup.exe` (3.60 MiB); тихая установка `/S` в `%LOCALAPPDATA%\Frostborn` (exe FileVersion 0.2.1); smoke-запуск успешен (`version="0.2.1"` в `logs/frostborn.log`); коммит всех изменений + тег `v0.2.1`.
12. [x] Фикс NeoForge/Forge 0.2.2 (2026-12-21): `loaders/mod.rs` — `fetch_installer_checksum` (`.sha1` → `.sha256` → HEAD `x-checksum-sha1/sha256`, таймаут 12 с, 2 попытки для `.sha1`, 1 для `.sha256`), разделение `LOADER_SERVER_UNREACHABLE` и `LOADER_CHECKSUM_MISSING`, понятное сообщение с хостом и «Повторить», обёртка ошибки скачивания инсталлятора; `ProjectModal.tsx` — технические подробности под спойлером, кнопка «Повторить» / «Повторить установку», без дубля тоста; `LaunchSettingsTab.tsx` — без сырых details. Тесты +4 (141 passed), `cargo check --all-targets` OK, `npm run build` OK. Собран/установлен `Frostborn_0.2.2_x64-setup.exe` (exe 0.2.2, smoke `version="0.2.2"`); коммит + тег `v0.2.2`.
- Сетевая часть (zapret): в `ImagePath` службы `zapret` и `general (FAKE TLS AUTO ALT2).bat` добавлено правило `--filter-tcp=443 --hostlist-domains=maven.neoforged.net --dpi-desync=split2 --dpi-desync-split-pos=1 --dpi-desync-fooling=badseq`; проверено: sha1/jar — HTTP 200.

## Текущий шаг
- Все шаги выполнены (2026-12-21), релиз 0.2.2 собран и установлен.

## Следующий шаг
- При необходимости: ручной smoke реального запуска MC 26.4.1 с Java 25 и P2P вторым лаунчером.
