# Frostborn

Быстрый и надёжный лаунчер Minecraft для Windows, Linux и macOS. Тёмный минималистичный интерфейс, изолированные сборки, автоматическая подготовка Java и файлов игры, каталог контента и P2P-раздача сборок друзьям.

## Возможности

- **Сборки Minecraft** — Vanilla, Fabric, Quilt, Forge и NeoForge в отдельных папках со своими модами, настройками, мирами и бэкапами.
- **Автоподготовка Java и файлов игры** — поиск установленной Java, загрузка Eclipse Temurin 8/17/21, проверка и восстановление файлов Minecraft.
- **Аккаунты** — Microsoft, Ely.by и оффлайн-профили; токены хранятся только локально.
- **Каталог контента** — моды, модпаки, ресурспаки и шейдеры из Modrinth и CurseForge, установка с зависимостями и проверка обновлений.
- **Импорт сборок** — из Prism Launcher, MultiMC, Modrinth и CurseForge.
- **«Мои привычки»** — перенос настроек, списка серверов и ресурспаков в новые сборки.
- **Бэкапы миров** — ручные и автоматические резервные копии перед запуском и синхронизацией.
- **P2P-раздача** — передача сборки другу по коду или ссылке без собственного сервера.
- **Консоль и анализ крашей** — живой лог игры и разбор ошибок с подозреваемыми модами и рекомендациями.

## Установка

Готовые установщики публикуются в разделе **[Releases](https://github.com/ninetailss/Frostborn/releases/latest)**:

| ОС | Файлы |
|---|---|
| Windows | `Frostborn_*_x64-setup.exe` (NSIS), `Frostborn_*_x64_*.msi` (MSI) |
| Linux | `Frostborn_*_amd64.AppImage`, `Frostborn_*_amd64.deb` |
| macOS | `Frostborn_*_universal.dmg` (Intel и Apple Silicon) |

При первом запуске Frostborn сам предложит скачать нужную версию Java и файлы игры.

## Сборка из исходников

Требования:

- [Node.js](https://nodejs.org/) 20+ и npm;
- [Rust](https://rustup.rs/) (stable);
- системные зависимости Tauri v2 для вашей ОС: [prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
npm install
npm run tauri dev      # запуск в режиме разработки
npm run tauri build    # релизная сборка и установщики
```

После `npm run tauri build` установщики появляются в `src-tauri/target/release/bundle/`:

- Windows — `nsis/Frostborn_<версия>_x64-setup.exe` и `msi/Frostborn_<версия>_x64_*.msi`;
- Linux — `appimage/*.AppImage` и `deb/*.deb`;
- macOS — `dmg/*.dmg`.

### CurseForge API key

Ключ CurseForge не хранится в репозитории и не коммитится. Для локальной сборки создайте в корне файл `.env` (он в `.gitignore`):

```bash
FROSTBORN_CURSEFORGE_API_KEY=ваш_ключ
```

или задайте одноимённую переменную окружения. `src-tauri/build.rs` вшивает ключ в сборку, и лаунчер использует его автоматически, если в настройках не указан свой ключ. Для GitHub Releases тот же ключ передаётся из Actions Secret `CURSEFORGE_API_KEY` (см. `.github/workflows/release.yml`). Без ключа каталог работает через Modrinth.

### Проверки

```bash
cd src-tauri
cargo check
cargo test
cd ..
npm run build
```

## Релизы

Workflow [`.github/workflows/release.yml`](.github/workflows/release.yml) автоматически собирает установщики для Windows, Linux и macOS при пуше тега вида `v*` и прикрепляет их к GitHub Release.

## Технологии

- **Backend:** Rust, Tauri v2, Tokio, reqwest, axum, zip, sha1/sha2.
- **Frontend:** React 18, TypeScript (strict), Vite, Tailwind CSS, lucide-react.
- **Безопасность:** минимальные capabilities Tauri, строгий CSP, валидация путей и архивов; сеть, файлы, процессы и секреты — только в Rust.
