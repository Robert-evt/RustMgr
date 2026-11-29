<div align="center">

English | [Русский](README.ru.md)

<br/>

<img src="assets/icon.png" width="120" alt="RustMgr logo" />

# RustMgr

**Modern native Windows Task Manager written in Rust with optional `taskmgr.exe` replacement**

direct Win32 / GDI / DWM APIs · real-time CPU, Memory, Disk, Network & GPU charts · Dark & Light themes · bilingual RU / EN

![Release](https://img.shields.io/github/v/release/Robert-evt/RustMgr?style=flat&label=Release&color=1f6feb)
![Downloads](https://img.shields.io/github/downloads/Robert-evt/RustMgr/total?style=flat&label=Downloads&color=1f6feb)
![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D6?style=flat)
![Rust](https://img.shields.io/badge/Rust-2021-orange?style=flat)
![License](https://img.shields.io/badge/License-MIT-blue?style=flat)

<br/>

[![Download Latest](https://img.shields.io/badge/DOWNLOAD_LATEST-.EXE-2ea44f?style=for-the-badge&logo=windows)](https://github.com/Robert-evt/RustMgr/releases/latest)
[![CI Build](https://img.shields.io/github/actions/workflow/status/Robert-evt/RustMgr/ci.yml?style=for-the-badge&label=CI%20BUILD)](https://github.com/Robert-evt/RustMgr/actions)

</div>

---

## Screenshots

<div align="center">
  <img src="docs/screenshots/processes.png" alt="RustMgr — Processes view (Dark theme)" width="900" />
</div>

---

## Features

- **Processes**: Grouped parent-child process tree with expand/collapse, child count badges, per-process icons (`SHGetFileInfoW`), friendly `FileDescription` names, live search, category filtering (All / Apps / Background), column sorting, process priority control, and safe recursive tree termination.
- **Performance**: Real-time 60-sample ring-buffer charts for **CPU** (with per-core view), **Memory**, **Disk**, **Network**, and **GPU** (adapter & engine utilization + dedicated/shared VRAM).
- **App History**: Aggregated per-application resource usage tracking with one-click reset.
- **Startup**: Inspect and toggle Windows startup entries across registry/user scopes.
- **Users**: Active Windows user sessions and per-session resource breakdown.
- **Details**: Flat PID-level process list with threads, memory, CPU, priority, and path actions.
- **Services**: Windows Service Control Manager (SCM) browser with Running/Stopped filters and Start/Stop controls.
- **Settings & Taskmgr Replacement**:
  - **Dark / Light** Fluent-inspired theme with DWM immersive dark titlebar (`DWMWA_USE_IMMERSIVE_DARK_MODE`).
  - **Bilingual UI (RU / EN)** persisted in `HKCU\SOFTWARE\RustMgr`.
  - **Always on Top** toggle, configurable refresh rates (`500 ms`, `1000 ms`, `4000 ms`, or Paused), and **Run New Task** modal (`Ctrl` shortcut opens `cmd.exe`).
  - **One-click `taskmgr.exe` replacement** via IFEO with automatic UAC elevation (`--install-ifeo` / `--uninstall-ifeo`).
- **Per-Monitor DPI v2** scaling and ClearType rendering.

---

## Architecture

| Module | Purpose |
| :--- | :--- |
| [`src/main.rs`](src/main.rs) | Win32 window host, message loop, DPI awareness, DWM theme attribute, CLI flags |
| [`src/app.rs`](src/app.rs) | Application state, tabs, hit-testing, tables, charts, modals, context menus |
| [`src/canvas.rs`](src/canvas.rs) | Custom Win32 GDI/ClearType 2D rendering primitives, icons, vector nav icons |
| [`src/system.rs`](src/system.rs) | Process, CPU, memory, disk, network, GPU (PDH), startup, user, and SCM queries |
| [`src/ifeo.rs`](src/ifeo.rs) | IFEO registry management (`taskmgr.exe` debugger hook) and UAC elevation helpers |
| [`src/i18n.rs`](src/i18n.rs) | Russian / English localization strings and `HKCU\SOFTWARE\RustMgr` persistence |
| [`src/theme.rs`](src/theme.rs) | Dark & Light color palettes and heatmap tiers |
| [`src/png.rs`](src/png.rs) | Minimal PNG encoder (`flate2` + `crc32fast`) for `--screenshot` captures |

For reverse-engineered `Taskmgr.exe` behavioral specifications used as design reference, see [`MECHANICS.md`](MECHANICS.md) and [`mechanics.json`](mechanics.json).

---

## Building & Running

### Prerequisites

- Windows 10 / 11 (x86_64)
- [Rust toolchain](https://rustup.rs/) (edition 2021, tested with `rustc 1.88.0`)

### Build

```powershell
# Debug build
cargo build

# Optimized release build (LTO + single codegen unit)
cargo build --release
```

The release binary is output to `target\release\RustMgr.exe`.

### CLI Options

| Flag | Description |
| :--- | :--- |
| `/Startup`, `--startup` | Open directly on the **Startup** tab |
| `--performance` | Open directly on the **Performance** tab |
| `--cpu-cores` | Open **Performance → CPU** with per-core graphs enabled |
| `--gpu` | Open **Performance → GPU** |
| `--settings` | Open directly on the **Settings** tab |
| `--screenshot <path>` | Render UI and save a PNG screenshot to `<path>` |
| `--install-ifeo` | Register `RustMgr.exe` as the `taskmgr.exe` IFEO debugger (requires admin) |
| `--uninstall-ifeo` | Remove the `taskmgr.exe` IFEO debugger entry (requires admin) |

---

## Replacing Windows Task Manager (IFEO)

RustMgr can replace the default `Ctrl+Shift+Esc` / `taskmgr.exe` launch using Windows Image File Execution Options:

```
HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe
  Debugger = "<path-to-RustMgr.exe>"
```

You can enable or revert this directly from the **Settings** tab inside RustMgr (which triggers a UAC prompt), or via CLI with `--install-ifeo` / `--uninstall-ifeo`.

> **Note:** Always uninstall the IFEO entry before deleting or moving `RustMgr.exe`, otherwise Windows will fail to launch `taskmgr.exe` until the registry value is removed.

---

## Contributing

Contributions are welcome! Please see [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request.

## License

This project is licensed under the [MIT License](LICENSE).
