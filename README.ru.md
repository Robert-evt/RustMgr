<div align="center">

[English](README.md) | Русский

<br/>

<img src="assets/icon.png" width="120" alt="RustMgr logo" />

# RustMgr

**Современный нативный диспетчер задач Windows на Rust с опциональной заменой `taskmgr.exe`**

прямой Win32 / GDI / DWM · графики CPU, RAM, Disk, Network и GPU · тёмная и светлая темы · RU / EN

![Release](https://img.shields.io/github/v/release/Robert-evt/RustMgr?style=flat&label=Release&color=1f6feb)
![Downloads](https://img.shields.io/github/downloads/Robert-evt/RustMgr/total?style=flat&label=Downloads&color=1f6feb)
![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D6?style=flat)
![Rust](https://img.shields.io/badge/Rust-2021-orange?style=flat)
![License](https://img.shields.io/badge/License-MIT-blue?style=flat)

<br/>

[![Download Latest](https://img.shields.io/badge/СКАЧАТЬ-.EXE-2ea44f?style=for-the-badge&logo=windows)](https://github.com/Robert-evt/RustMgr/releases/latest)
[![CI Build](https://img.shields.io/github/actions/workflow/status/Robert-evt/RustMgr/ci.yml?style=for-the-badge&label=CI%20BUILD)](https://github.com/Robert-evt/RustMgr/actions)

</div>

---

## Скриншоты

<div align="center">
  <img src="docs/screenshots/processes.png" alt="RustMgr — вкладка Процессы (тёмная тема)" width="900" />
</div>

---

## Возможности

- **Процессы**: сгруппированное дерево «родитель → дочерние процессы» с раскрытием/сворачиванием, счётчиком процессов, иконками (`SHGetFileInfoW`), дружелюбными именами (`FileDescription`), мгновенным поиском, фильтрами (Все / Приложения / Фоновые), сортировкой, сменой приоритета и безопасным завершением дерева процессов.
- **Производительность**: графики в реальном времени (кольцевой буфер на 60 точек) для **CPU** (включая режим по ядрам), **Памяти**, **Диска**, **Сети** и **GPU** (загрузка движков + выделенная и общая видеопамять).
- **Журнал приложений**: агрегированный учёт ресурсов по приложениям со сбросом в один клик.
- **Автозагрузка**: просмотр и переключение элементов автозагрузки Windows.
- **Пользователи**: активные пользовательские сессии и потребление ресурсов по каждой сессии.
- **Подробности**: плоский список процессов по PID с потоками, памятью, CPU, приоритетом и действиями с путём.
- **Службы**: управление службами Windows (SCM) с фильтрами (Работает / Остановлена) и кнопками запуска/остановки.
- **Настройки и замена Taskmgr**:
  - **Тёмная / Светлая** тема с системным тёмным заголовком окна (`DWMWA_USE_IMMERSIVE_DARK_MODE`).
  - **Двуязычный интерфейс (RU / EN)** с сохранением выбора в `HKCU\SOFTWARE\RustMgr`.
  - Режим **Поверх всех окон**, настройка частоты обновления (`500 мс`, `1000 мс`, `4000 мс` или Пауза) и диалог **Запустить новую задачу** (`Ctrl` открывает `cmd.exe`).
  - **Замена `taskmgr.exe` в один клик** через IFEO с автоматическим запросом UAC (`--install-ifeo` / `--uninstall-ifeo`).
- **Per-Monitor DPI v2** масштабирование и рендеринг ClearType.

---

## Архитектура

| Модуль | Назначение |
| :--- | :--- |
| [`src/main.rs`](src/main.rs) | Хост-окно Win32, цикл сообщений, DPI awareness, DWM-тема, CLI-флаги |
| [`src/app.rs`](src/app.rs) | Состояние приложения, вкладки, таблицы, графики, модальные окна, меню |
| [`src/canvas.rs`](src/canvas.rs) | 2D-рендеринг на Win32 GDI/ClearType, иконки приложений и векторная графика |
| [`src/system.rs`](src/system.rs) | Сбор метрик процессов, CPU, RAM, дисков, сети, GPU (PDH), автозагрузки и SCM |
| [`src/ifeo.rs`](src/ifeo.rs) | Работа с реестром IFEO (`taskmgr.exe`) и UAC-повышение прав |
| [`src/i18n.rs`](src/i18n.rs) | Локализация RU / EN и сохранение языка в `HKCU\SOFTWARE\RustMgr` |
| [`src/theme.rs`](src/theme.rs) | Цветовые палитры тёмной и светлой тем и уровни тепловой карты |
| [`src/png.rs`](src/png.rs) | Минимальный PNG-энкодер (`flate2` + `crc32fast`) для `--screenshot` |

Спецификация поведения оригинального `Taskmgr.exe`, использованная как ориентир, находится в [`MECHANICS.md`](MECHANICS.md) и [`mechanics.json`](mechanics.json).

---

## Сборка и запуск

### Требования

- Windows 10 / 11 (x86_64)
- [Rust toolchain](https://rustup.rs/) (edition 2021, проверено на `rustc 1.88.0`)

### Команды сборки

```powershell
# Отладочная сборка
cargo build

# Оптимизированная релизная сборка (LTO + 1 codegen-unit)
cargo build --release
```

Готовый бинарник будет находиться в `target\release\RustMgr.exe`.

### Параметры командной строки

| Флаг | Описание |
| :--- | :--- |
| `/Startup`, `--startup` | Открыть сразу вкладку **Автозагрузка** |
| `--performance` | Открыть сразу вкладку **Производительность** |
| `--cpu-cores` | Открыть **Производительность → CPU** в режиме по ядрам |
| `--gpu` | Открыть **Производительность → GPU** |
| `--settings` | Открыть сразу вкладку **Настройки** |
| `--screenshot <path>` | Отрисовать интерфейс и сохранить PNG-скриншот в `<path>` |
| `--install-ifeo` | Зарегистрировать `RustMgr.exe` как IFEO-отладчик `taskmgr.exe` (нужны права администратора) |
| `--uninstall-ifeo` | Удалить IFEO-запись для `taskmgr.exe` (нужны права администратора) |

---

## Замена диспетчера задач Windows (IFEO)

RustMgr может перехватывать запуск `Ctrl+Shift+Esc` / `taskmgr.exe` через Image File Execution Options:

```
HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe
  Debugger = "<путь-к-RustMgr.exe>"
```

Включить или отключить замену можно прямо во вкладке **Настройки** (с запросом UAC) или через CLI (`--install-ifeo` / `--uninstall-ifeo`).

> **Важно:** перед удалением или перемещением `RustMgr.exe` обязательно отключите замену IFEO, иначе Windows не сможет запускать `taskmgr.exe` до удаления записи из реестра.

---

## Лицензия

Проект распространяется под лицензией [MIT](LICENSE).
