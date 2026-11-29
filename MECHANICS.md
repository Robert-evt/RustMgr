# RustMgr Mechanics Sheet

Reverse-engineered from `C:\Windows\System32\Taskmgr.exe` (x86_64 PE, SHA-256 `26f020dc1369c432249efc5c09f728b59222d8553a768b9919afc3672491c04b`) via static decompilation.

## 1. Refresh Intervals & Timer Controls
- **Source**: `TmWindowProc` (`0x1400020c0`), `WdcMonitor::SetRefreshRate` (`0x140078118`), `sub_140078DFC` (`0x140078dfc`).
- **High refresh interval**: `500 ms` (menu ID `30472`)
- **Normal refresh interval (default)**: `1000 ms` (menu ID `30473`)
- **Low refresh interval**: `4000 ms` (menu ID `30474`)
- **Paused sentinel**: `501` (menu ID `30475`; in `0x140078dfc`, `a2 == 501` kills the timer without re-arming `SetTimer`)
- **Initial delayed timer**: `2000 ms` (`0x7D0`, timer ID `0x7534` on `WM_CREATE` in `0x1400020c0`)
- **Manual refresh debounce**: `100 ms` (`GetTickCount64() < last + 100` in `0x1400020c0` case `0x98BC`)

## 2. Navigation Tabs & CLI Startup
- **Source**: `WinMain` (`0x14002a010`), `TmWindowProc` (`0x1400020c0`).
- **Single-instance mutex**: `Local\TM.750ce7b0-e5fd-454f-9fad-2f66513dfa1b` (`0x14002a010`).
- **Startup CLI flag**: `/Startup` (`0x14002a010`) opens directly to the Startup tab (index `3`).
- **Core tabs (7 tabs mapped to menu IDs `44011..=44017` in `0x1400020c0`)**:
  - `0` (`44011`): Processes
  - `1` (`44012`): Performance
  - `2` (`44013`): App History
  - `3` (`44014`): Startup
  - `4` (`44015`): Users
  - `5` (`44016`): Details
  - `6` (`44017`): Services
  - Plus TaskmgrCraft adds a dedicated **Replace Taskmgr / Settings** section for IFEO replacement and UI preferences.

## 3. Process CPU Calculation, Tree Termination & Priority Classes
- **Per-process CPU formula** (`sub_1400A9884` at `0x1400a9884`, called by `WdcProcessMonitor::UpdateProcess` at `0x1400ad798`):
  ```
  delta_proc_time = (kernel_time + user_time) - prev_proc_time
  cpu_percent = (delta_proc_time / elapsed_time / logical_cpu_count) * 100.0
  ```
- **Per-process display cap**: `99.0%` (`fmin(99.0, cpu_percent)` in `0x1400ad798`).
- **Process tree termination** (`WdcListView::KillProcessTree` at `0x1400877e8`):
  - Recursively matches children only when `child.CreateTime > parent.CreateTime` (prevents killing unrelated recycled PIDs).
  - Never hard-terminates its own PID (posts `WM_CLOSE = 0x10` instead).
- **Parent-child process grouping & count badge** (`AtmViewItem::UpdateChildCount` at `0x140031248`, `WdcApplicationsMonitor::_AddProcessTreeToAggregator` at `0x1400092d0`):
  - When a group has `count <= 1`, displays the plain process name; when `count > 1`, formats `"<Name> (<count>)"` (string resource `0x909F`) with an expand/collapse chevron arrow and aggregated resource totals on the parent row.
- **Priority classes** (`WdcListView::SetProcessPriority` at `0x140089f7c`):
  - Realtime: `256` (`0x100`) — alerts user if OS downgrades to High (`128`) due to missing privilege
  - High: `128` (`0x80`)
  - Above Normal: `32768` (`0x8000`)
  - Normal: `32` (`0x20`)
  - Below Normal: `16384` (`0x4000`)
  - Low / Idle: `64` (`0x40`)

## 4. Performance Charts & Actions
- **Chart history sample count** (`WdcChart::UpdateChartData` at `0x14009616c`): `60` samples (ring buffer of 60 `f64` points rendered oldest-left to newest-right via index `59 - i`).
- **Ctrl + Run New Task shortcut** (`InvokeNewTask` at `0x14007ae34`): checks `GetKeyState(VK_CONTROL = 17) < 0` and immediately launches `%systemroot%\system32\cmd.exe` when Ctrl is held; otherwise opens the New Task dialog.
- **Always on Top** (`ToggleAlwaysOnTop` at `0x14007ca0c`): toggles persistent always-on-top state (implemented live via `SetWindowPos(HWND_TOPMOST / HWND_NOTOPMOST)` without requiring restart).
- **Service management** (`WdcStartService` at `0x14007cc88`): manages Windows services via Service Control Manager (`OpenSCManagerW` / `StartServiceW` / `ControlService`).

## 5. Heatmap Styling & Taskmgr Replacement
- **Heatmap entries** (`WdcMonitor::LoadHeatmapColorsFromTheme` at `0x14001f578`): reads `9` entries from UxTheme class `"TASKMANAGER"`. Exact runtime RGB values could not be captured because launching `Taskmgr.exe` requires UAC elevation (os error 740); TaskmgrCraft uses a modern 4-tier Fluent heatmap palette (marked `estimated` in `mechanics.json`).
- **Taskmgr replacement (IFEO)**: writes `Debugger = "<path-to-TaskmgrCraft.exe>"` under `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe` (with automatic UAC elevation helper `--install-ifeo` / `--uninstall-ifeo`), and strips the `taskmgr.exe` argument forwarded by Windows when invoked via IFEO.

## 6. GPU Monitoring & Memory Aggregation
- **Adapter enumeration & engine naming** (`WdcGpuMonitor::GetAdapterList` at `0x1400b2774`):
  - Filters adapters via `IsAdapterFiltered`, copies adapter metadata, and reads dedicated VRAM capacity via `GpuPerfCounters::GpuAdapter::GetDedicatedVideoMemoryCap`.
  - Copies each engine display name up to `64` characters and deduplicates repeated engine names by appending `" <index>"`.
- **Per-PID & adapter GPU utilization / memory** (`WdcGpuMonitor::GetInfoForPid` at `0x1400b2ebc`):
  - Aggregates dedicated and shared GPU memory usage per adapter in kilobytes (`bytes >> 10`).
  - Computes utilization by taking the maximum `GpuPerfCounters::ProcessAdapterInfo::GetAggregatedEngineUtilization` across engines/adapters (matching PDH `\GPU Engine(*)\Utilization Percentage` max across `engtype_*` groups and `\GPU Adapter Memory(*)\Dedicated Usage` / `Shared Usage`).

## 7. Process Friendly Names & Application Icons
- **VersionInfo string lookup** (`TmGetStringFromVersionInfo` at `0x14000af60`):
  - Queries `\VarFileInfo\Translation` -> `\StringFileInfo\%04X%04X\FileDescription`.
  - Fallback codepages in order: `040904B0`, `040904E4`, `04090000`.
  - Trims leading/trailing spaces and tabs (`" \t"`) and caps output at `260` characters (`0x104`).
- **Friendly name fallback** (`WdcApplicationsMonitor::_GetFriendlyNameFromVersionInfo` at `0x140007e80`, `TmGetDescriptionFromVersionInfoEx` at `0x14000a8d0`):
  - Uses `FileDescription` from VersionInfo when non-empty; otherwise falls back to the executable name.
- **Process icons** (`WdcApplicationsMonitor::ResolveImageIcon` at `0x14000f83c`, `TmImageUtils::GetDefaultIcon` at `0x14000a5c8`):
  - Resolves per-executable small `HICON` handles (`SHGetFileInfoW` with `SHGFI_ICON | SHGFI_SMALLICON`), falls back to the default executable icon, and frees handles via `DestroyIcon`.

## 8. DPI Scaling & Persistent Preferences
- **DPI scaling baseline** (`PersistentSettings::SetDefaultSizes` at `0x140005a10`):
  - Uses `96` DPI as the `1.0x` baseline (`MulDiv(size, dpi, 96)`). Original expanded default window dimensions are `680 x 600` at 96 DPI (compact `379 x 372`); TaskmgrCraft scales its modern `1240 x 780` layout and ClearType fonts proportionally via `(dpi / 96.0).max(1.0) * 1.15`.
- **Persistent user preferences**:
  - TaskmgrCraft persists `DefaultLanguage` (`"ru"` / `"en"`) in `HKCU\SOFTWARE\TaskmgrCraft` so the chosen default language is restored on every launch.
