use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, DestroyIcon, DestroyMenu,
    GetCursorPos, SetForegroundWindow, TrackPopupMenu, HICON, LR_DEFAULTCOLOR, MF_POPUP,
    MF_SEPARATOR, MF_STRING, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_TOPALIGN,
};

use crate::canvas::{Canvas, FontKind, NavIcon, Rect, TextAlign};
use crate::i18n::{load_default_lang, save_default_lang, Lang};
use crate::ifeo::{self, IfeoStatus};
use crate::system::{
    control_windows_service, format_bytes, format_rate, format_uptime, open_file_location,
    run_new_task, set_startup_enabled, ProcessPriority, RefreshSpeed, ServiceState, StartupItem,
    StartupScope, SystemMonitor,
};
use crate::theme::{AppTheme, Color, Palette};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActiveTab {
    Processes,
    Performance,
    AppHistory,
    Startup,
    Users,
    Details,
    Services,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PerfSection {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ProcSortCol {
    Name,
    Pid,
    Threads,
    Cpu,
    Memory,
    Disk,
    User,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ProcFilter {
    All,
    Apps,
    Background,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ServiceFilter {
    All,
    Running,
    Stopped,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TextFocus {
    None,
    Search,
    RunModal,
}

#[derive(Clone)]
enum HitAction {
    SwitchTab(ActiveTab),
    FocusSearch,
    ClearSearch,
    OpenRunModal,
    CloseRunModal,
    FocusRunInput,
    ToggleRunAdmin,
    SubmitRunModal,
    CycleRefreshSpeed,
    SetRefreshSpeed(RefreshSpeed),
    ToggleTheme,
    SetTheme(AppTheme),
    ToggleLang,
    SetLang(Lang),
    ToggleAlwaysOnTop,
    SetProcFilter(ProcFilter),
    SortProc(ProcSortCol),
    SelectPid(u32),
    ToggleExpand(u32),
    KillPid(u32),
    KillTreePid(u32),
    OpenExeLoc(String),
    SelectPerf(PerfSection),
    TogglePerCore,
    ClearAppHistory,
    RefreshStartup,
    ToggleStartup(StartupItem),
    SetServiceFilter(ServiceFilter),
    RefreshServices,
    SelectService(String),
    ControlService(String, bool),
    InstallIfeo,
    RestoreIfeo,
    RefreshIfeo,
    DismissToast,
}

struct HitZone {
    rect: Rect,
    action: HitAction,
    right_click_pid: Option<(u32, String)>,
}

pub struct IconCache {
    icons: HashMap<String, isize>,
    default_exe_icon: Option<isize>,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            icons: HashMap::new(),
            default_exe_icon: None,
        }
    }

    fn get_default_exe_icon(&mut self) -> isize {
        if let Some(h) = self.default_exe_icon {
            return h;
        }
        let path_w: Vec<u16> = ".exe\0".encode_utf16().collect();
        let h = unsafe {
            let mut sfi: SHFILEINFOW = std::mem::zeroed();
            let ok = SHGetFileInfoW(
                path_w.as_ptr(),
                FILE_ATTRIBUTE_NORMAL,
                &mut sfi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
            );
            if ok != 0 {
                sfi.hIcon as isize
            } else {
                0
            }
        };
        self.default_exe_icon = Some(h);
        h
    }

    pub fn get_or_load(&mut self, exe_path: &str) -> isize {
        if exe_path.is_empty() {
            return self.get_default_exe_icon();
        }
        let key = exe_path.to_ascii_lowercase();
        if let Some(&h) = self.icons.get(&key) {
            return if h != 0 { h } else { self.get_default_exe_icon() };
        }
        let path_w: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
        let h = unsafe {
            let mut sfi: SHFILEINFOW = std::mem::zeroed();
            let ok = SHGetFileInfoW(
                path_w.as_ptr(),
                0,
                &mut sfi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_SMALLICON,
            );
            if ok != 0 {
                sfi.hIcon as isize
            } else {
                0
            }
        };
        self.icons.insert(key, h);
        if h != 0 {
            h
        } else {
            self.get_default_exe_icon()
        }
    }
}

impl Drop for IconCache {
    fn drop(&mut self) {
        unsafe {
            for &h in self.icons.values() {
                if h != 0 {
                    DestroyIcon(h as HICON);
                }
            }
            if let Some(h) = self.default_exe_icon {
                if h != 0 {
                    DestroyIcon(h as HICON);
                }
            }
        }
    }
}

pub struct RustMgrApp {
    pub monitor: SystemMonitor,
    pub active_tab: ActiveTab,
    pub perf_section: PerfSection,
    pub cpu_per_core_view: bool,

    pub theme: AppTheme,
    pub lang: Lang,
    pub refresh_speed: RefreshSpeed,
    pub always_on_top: bool,
    pub theme_changed: bool,
    pub top_most_changed: bool,

    search_query: String,
    focus: TextFocus,
    proc_filter: ProcFilter,
    service_filter: ServiceFilter,
    sort_col: ProcSortCol,
    sort_desc: bool,
    selected_pid: Option<u32>,
    expanded_pids: std::collections::HashSet<u32>,
    selected_service: Option<String>,
    scroll_y: i32,
    max_scroll_y: i32,

    pub ifeo_status: IfeoStatus,
    pub is_elevated: bool,
    last_ifeo_poll: Instant,

    show_run_modal: bool,
    run_cmd_input: String,
    run_as_admin: bool,

    toast: Option<(String, bool, Instant)>,

    pub mouse_x: i32,
    pub mouse_y: i32,
    hits: Vec<HitZone>,
    last_data_refresh: Instant,
    icon_cache: IconCache,
    brand_icon: isize,
}

impl Drop for RustMgrApp {
    fn drop(&mut self) {
        if self.brand_icon != 0 {
            unsafe {
                DestroyIcon(self.brand_icon as HICON);
            }
        }
    }
}

const BRAND_ICON_PNG: &[u8] = include_bytes!("../assets/icon-256.png");

impl RustMgrApp {
    pub fn new(initial_tab: ActiveTab) -> Self {
        let mut monitor = SystemMonitor::new();
        std::thread::sleep(Duration::from_millis(120));
        monitor.refresh_metrics();

        let brand_icon = unsafe {
            CreateIconFromResourceEx(
                BRAND_ICON_PNG.as_ptr(),
                BRAND_ICON_PNG.len() as u32,
                1,
                0x0003_0000,
                256,
                256,
                LR_DEFAULTCOLOR,
            ) as isize
        };

        let now = Instant::now();
        Self {
            monitor,
            active_tab: initial_tab,
            perf_section: PerfSection::Cpu,
            cpu_per_core_view: false,
            theme: AppTheme::Dark,
            lang: load_default_lang(),
            refresh_speed: RefreshSpeed::Normal,
            always_on_top: false,
            theme_changed: false,
            top_most_changed: false,
            search_query: String::new(),
            focus: TextFocus::None,
            proc_filter: ProcFilter::All,
            service_filter: ServiceFilter::All,
            sort_col: ProcSortCol::Cpu,
            sort_desc: true,
            selected_pid: None,
            expanded_pids: std::collections::HashSet::new(),
            selected_service: None,
            scroll_y: 0,
            max_scroll_y: 0,
            ifeo_status: ifeo::query_ifeo_status(),
            is_elevated: ifeo::is_elevated(),
            last_ifeo_poll: now,
            show_run_modal: false,
            run_cmd_input: String::new(),
            run_as_admin: false,
            toast: None,
            mouse_x: -100,
            mouse_y: -100,
            hits: Vec::with_capacity(256),
            last_data_refresh: now,
            icon_cache: IconCache::new(),
            brand_icon,
        }
    }

    pub fn tick_refresh(&mut self, force: bool) -> bool {
        let mut dirty = false;
        if let Some((_, _, at)) = &self.toast {
            if at.elapsed() > Duration::from_secs(5) {
                self.toast = None;
                dirty = true;
            }
        }
        if self.active_tab == ActiveTab::Settings
            && self.last_ifeo_poll.elapsed() >= Duration::from_secs(2)
        {
            let st = ifeo::query_ifeo_status();
            if st != self.ifeo_status {
                self.ifeo_status = st;
                dirty = true;
            }
            self.last_ifeo_poll = Instant::now();
        }
        if force {
            self.monitor.refresh_metrics();
            self.last_data_refresh = Instant::now();
            return true;
        }
        if let Some(interval) = self.refresh_speed.interval() {
            if self.last_data_refresh.elapsed() >= interval {
                self.monitor.refresh_metrics();
                self.last_data_refresh = Instant::now();
                dirty = true;
            }
        }
        dirty
    }

    fn set_toast(&mut self, msg: String, is_error: bool) {
        self.toast = Some((msg, is_error, Instant::now()));
    }

    fn add_hit(&mut self, rect: Rect, action: HitAction) {
        self.hits.push(HitZone {
            rect,
            action,
            right_click_pid: None,
        });
    }

    fn add_proc_hit(&mut self, rect: Rect, pid: u32, exe: String) {
        self.hits.push(HitZone {
            rect,
            action: HitAction::SelectPid(pid),
            right_click_pid: Some((pid, exe)),
        });
    }

    pub fn on_scroll(&mut self, delta: i32) {
        if self.show_run_modal {
            return;
        }
        self.scroll_y = (self.scroll_y - delta).clamp(0, self.max_scroll_y);
    }

    pub fn on_char(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        match self.focus {
            TextFocus::Search => {
                self.search_query.push(ch);
                self.scroll_y = 0;
                true
            }
            TextFocus::RunModal => {
                self.run_cmd_input.push(ch);
                true
            }
            TextFocus::None => false,
        }
    }

    pub fn on_keydown(&mut self, vk: u32) -> bool {
        const VK_BACK: u32 = 0x08;
        const VK_RETURN: u32 = 0x0D;
        const VK_ESCAPE: u32 = 0x1B;
        const VK_DELETE: u32 = 0x2E;
        const VK_F5: u32 = 0x74;

        match vk {
            VK_BACK => match self.focus {
                TextFocus::Search => {
                    self.search_query.pop();
                    self.scroll_y = 0;
                    true
                }
                TextFocus::RunModal => {
                    self.run_cmd_input.pop();
                    true
                }
                TextFocus::None => false,
            },
            VK_ESCAPE => {
                if self.show_run_modal {
                    self.show_run_modal = false;
                    self.focus = TextFocus::None;
                    true
                } else if self.focus == TextFocus::Search {
                    self.search_query.clear();
                    self.focus = TextFocus::None;
                    true
                } else {
                    false
                }
            }
            VK_RETURN => {
                if self.show_run_modal {
                    self.execute_action(HitAction::SubmitRunModal);
                    true
                } else {
                    false
                }
            }
            VK_DELETE => {
                if self.focus == TextFocus::None
                    && matches!(self.active_tab, ActiveTab::Processes | ActiveTab::Details)
                {
                    if let Some(pid) = self.selected_pid {
                        self.execute_action(HitAction::KillPid(pid));
                        return true;
                    }
                }
                false
            }
            VK_F5 => {
                self.monitor.refresh_metrics();
                self.last_data_refresh = Instant::now();
                true
            }
            _ => false,
        }
    }

    pub fn on_left_click(&mut self, x: i32, y: i32) -> bool {
        self.mouse_x = x;
        self.mouse_y = y;
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.action.clone());

        if let Some(action) = hit {
            if !matches!(action, HitAction::FocusSearch | HitAction::FocusRunInput) {
                if !self.show_run_modal {
                    self.focus = TextFocus::None;
                }
            }
            self.execute_action(action);
            true
        } else {
            self.focus = TextFocus::None;
            true
        }
    }

    pub fn on_right_click(&mut self, hwnd: HWND, x: i32, y: i32) -> bool {
        if self.show_run_modal {
            return false;
        }
        let target = self
            .hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y) && h.right_click_pid.is_some())
            .and_then(|h| h.right_click_pid.clone());
        let Some((pid, exe)) = target else {
            return false;
        };
        self.selected_pid = Some(pid);
        self.show_process_context_menu(hwnd, pid, &exe);
        true
    }

    fn show_process_context_menu(&mut self, hwnd: HWND, pid: u32, exe: &str) {
        let ru = self.lang == Lang::Ru;
        let to_w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };

        unsafe {
            let menu = CreatePopupMenu();
            let prio_menu = CreatePopupMenu();
            if menu.is_null() || prio_menu.is_null() {
                return;
            }

            AppendMenuW(menu, MF_STRING, 1, to_w(self.lang.pick("Завершить задачу", "End task")).as_ptr());
            AppendMenuW(
                menu,
                MF_STRING,
                2,
                to_w(self.lang.pick("Завершить дерево процессов", "End process tree")).as_ptr(),
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());

            let prios = [
                (10usize, ProcessPriority::Realtime),
                (11, ProcessPriority::High),
                (12, ProcessPriority::AboveNormal),
                (13, ProcessPriority::Normal),
                (14, ProcessPriority::BelowNormal),
                (15, ProcessPriority::Low),
            ];
            for (id, pr) in prios {
                AppendMenuW(prio_menu, MF_STRING, id, to_w(pr.label(ru)).as_ptr());
            }
            AppendMenuW(
                menu,
                MF_POPUP,
                prio_menu as usize,
                to_w(self.lang.pick("Задать приоритет", "Set priority")).as_ptr(),
            );

            if !exe.is_empty() {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                AppendMenuW(
                    menu,
                    MF_STRING,
                    3,
                    to_w(self.lang.pick("Открыть расположение файла", "Open file location")).as_ptr(),
                );
                AppendMenuW(
                    menu,
                    MF_STRING,
                    4,
                    to_w(self.lang.pick("Копировать путь", "Copy path")).as_ptr(),
                );
            }

            let mut pt: POINT = std::mem::zeroed();
            GetCursorPos(&mut pt);
            SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                hwnd,
                std::ptr::null(),
            );
            DestroyMenu(menu);

            match cmd {
                1 => self.execute_action(HitAction::KillPid(pid)),
                2 => self.execute_action(HitAction::KillTreePid(pid)),
                3 => self.execute_action(HitAction::OpenExeLoc(exe.to_string())),
                4 => {
                    copy_to_clipboard(hwnd, exe);
                    self.set_toast(self.lang.pick("Путь скопирован в буфер обмена", "Path copied to clipboard").into(), false);
                }
                10..=15 => {
                    let pr = match cmd {
                        10 => ProcessPriority::Realtime,
                        11 => ProcessPriority::High,
                        12 => ProcessPriority::AboveNormal,
                        13 => ProcessPriority::Normal,
                        14 => ProcessPriority::BelowNormal,
                        _ => ProcessPriority::Low,
                    };
                    match self.monitor.set_priority(pid, pr) {
                        Ok(Some(w)) => self.set_toast(w, false),
                        Ok(None) => self.set_toast(
                            format!("{}: {}", self.lang.pick("Приоритет обновлён", "Priority updated"), pr.label(ru)),
                            false,
                        ),
                        Err(e) => self.set_toast(e, true),
                    }
                }
                _ => {}
            }
        }
    }

    fn execute_action(&mut self, action: HitAction) {
        match action {
            HitAction::SwitchTab(tab) => {
                self.active_tab = tab;
                self.scroll_y = 0;
                if tab == ActiveTab::Services {
                    self.monitor.refresh_services();
                } else if tab == ActiveTab::Startup {
                    self.monitor.refresh_startup();
                } else if tab == ActiveTab::Settings {
                    self.ifeo_status = ifeo::query_ifeo_status();
                }
            }
            HitAction::FocusSearch => self.focus = TextFocus::Search,
            HitAction::ClearSearch => {
                self.search_query.clear();
                self.scroll_y = 0;
            }
            HitAction::OpenRunModal => {
                // Matches `InvokeNewTask` (`0x14007ae34`): holding Ctrl (VK_CONTROL = 17)
                // directly launches cmd.exe without opening the Run dialog.
                let ctrl_down = unsafe {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(17) < 0
                };
                if ctrl_down {
                    match run_new_task("cmd.exe", false) {
                        Ok(()) => self.set_toast(
                            self.lang.pick("Быстрый запуск: cmd.exe (Ctrl+Новая задача)", "Quick launch: cmd.exe (Ctrl+Run)").into(),
                            false,
                        ),
                        Err(e) => self.set_toast(e, true),
                    }
                } else {
                    self.show_run_modal = true;
                    self.focus = TextFocus::RunModal;
                }
            }
            HitAction::CloseRunModal => {
                self.show_run_modal = false;
                self.focus = TextFocus::None;
            }
            HitAction::FocusRunInput => self.focus = TextFocus::RunModal,
            HitAction::ToggleRunAdmin => self.run_as_admin = !self.run_as_admin,
            HitAction::SubmitRunModal => {
                let cmd = self.run_cmd_input.clone();
                match run_new_task(&cmd, self.run_as_admin) {
                    Ok(()) => {
                        self.show_run_modal = false;
                        self.focus = TextFocus::None;
                        self.run_cmd_input.clear();
                        self.set_toast(
                            format!("{}: {cmd}", self.lang.pick("Запущено", "Launched")),
                            false,
                        );
                    }
                    Err(e) => self.set_toast(e, true),
                }
            }
            HitAction::CycleRefreshSpeed => {
                self.refresh_speed = match self.refresh_speed {
                    RefreshSpeed::High => RefreshSpeed::Normal,
                    RefreshSpeed::Normal => RefreshSpeed::Low,
                    RefreshSpeed::Low => RefreshSpeed::Paused,
                    RefreshSpeed::Paused => RefreshSpeed::High,
                };
            }
            HitAction::SetRefreshSpeed(s) => self.refresh_speed = s,
            HitAction::ToggleTheme => {
                self.theme = match self.theme {
                    AppTheme::Dark => AppTheme::Light,
                    AppTheme::Light => AppTheme::Dark,
                };
                self.theme_changed = true;
            }
            HitAction::SetTheme(t) => {
                if self.theme != t {
                    self.theme = t;
                    self.theme_changed = true;
                }
            }
            HitAction::ToggleLang => {
                self.lang = if self.lang == Lang::Ru {
                    Lang::En
                } else {
                    Lang::Ru
                };
                save_default_lang(self.lang);
            }
            HitAction::SetLang(l) => {
                self.lang = l;
                save_default_lang(self.lang);
            }
            HitAction::ToggleAlwaysOnTop => {
                self.always_on_top = !self.always_on_top;
                self.top_most_changed = true;
            }
            HitAction::SetProcFilter(f) => {
                self.proc_filter = f;
                self.scroll_y = 0;
            }
            HitAction::SortProc(col) => {
                if self.sort_col == col {
                    self.sort_desc = !self.sort_desc;
                } else {
                    self.sort_col = col;
                    self.sort_desc = matches!(
                        col,
                        ProcSortCol::Cpu | ProcSortCol::Memory | ProcSortCol::Disk | ProcSortCol::Threads
                    );
                }
            }
            HitAction::SelectPid(pid) => self.selected_pid = Some(pid),
            HitAction::ToggleExpand(pid) => {
                if !self.expanded_pids.remove(&pid) {
                    self.expanded_pids.insert(pid);
                }
            }
            HitAction::KillPid(pid) => match self.monitor.terminate_process(pid) {
                Ok(()) => {
                    self.set_toast(
                        format!("{} (PID {pid})", self.lang.pick("Процесс завершён", "Process terminated")),
                        false,
                    );
                    self.monitor.refresh_metrics();
                }
                Err(e) => self.set_toast(e, true),
            },
            HitAction::KillTreePid(pid) => match self.monitor.terminate_process_tree(pid) {
                Ok(n) => {
                    self.set_toast(
                        format!(
                            "{}: {n}",
                            self.lang.pick("Завершено процессов в дереве", "Terminated process tree")
                        ),
                        false,
                    );
                    self.monitor.refresh_metrics();
                }
                Err(e) => self.set_toast(e, true),
            },
            HitAction::OpenExeLoc(path) => {
                if let Err(e) = open_file_location(&path) {
                    self.set_toast(e, true);
                }
            }
            HitAction::SelectPerf(sec) => {
                self.perf_section = sec;
                self.scroll_y = 0;
            }
            HitAction::TogglePerCore => self.cpu_per_core_view = !self.cpu_per_core_view,
            HitAction::ClearAppHistory => self.monitor.clear_app_history(),
            HitAction::RefreshStartup => self.monitor.refresh_startup(),
            HitAction::ToggleStartup(item) => {
                let next = !item.enabled;
                match set_startup_enabled(&item, next) {
                    Ok(()) => {
                        self.monitor.refresh_startup();
                        self.set_toast(
                            format!(
                                "{}: {}",
                                item.name,
                                if next {
                                    self.lang.pick("включено", "enabled")
                                } else {
                                    self.lang.pick("отключено", "disabled")
                                }
                            ),
                            false,
                        );
                    }
                    Err(e) => self.set_toast(e, true),
                }
            }
            HitAction::SetServiceFilter(f) => {
                self.service_filter = f;
                self.scroll_y = 0;
            }
            HitAction::RefreshServices => self.monitor.refresh_services(),
            HitAction::SelectService(name) => self.selected_service = Some(name),
            HitAction::ControlService(name, start) => match control_windows_service(&name, start) {
                Ok(()) => {
                    self.monitor.refresh_services();
                    self.set_toast(
                        format!(
                            "{} '{name}'",
                            if start {
                                self.lang.pick("Запущена служба", "Started service")
                            } else {
                                self.lang.pick("Остановлена служба", "Stopped service")
                            }
                        ),
                        false,
                    );
                }
                Err(e) => self.set_toast(e, true),
            },
            HitAction::InstallIfeo => match ifeo::apply_ifeo_action(true) {
                Ok(res) => {
                    self.ifeo_status = ifeo::query_ifeo_status();
                    let msg = if res == "uac_launched" {
                        self.lang.pick(
                            "Подтвердите запрос администратора (UAC) для установки RustMgr вместо Taskmgr.",
                            "Confirm the UAC prompt to set RustMgr as your default Task Manager.",
                        )
                    } else {
                        self.lang.pick(
                            "RustMgr успешно установлен вместо стандартного Taskmgr!",
                            "RustMgr is now active as your default Task Manager!",
                        )
                    };
                    self.set_toast(msg.into(), false);
                }
                Err(e) => self.set_toast(e, true),
            },
            HitAction::RestoreIfeo => match ifeo::apply_ifeo_action(false) {
                Ok(res) => {
                    self.ifeo_status = ifeo::query_ifeo_status();
                    let msg = if res == "uac_launched" {
                        self.lang.pick(
                            "Подтвердите запрос администратора (UAC) для восстановления стандартного Taskmgr.",
                            "Confirm the UAC prompt to restore Windows Task Manager.",
                        )
                    } else {
                        self.lang.pick(
                            "Стандартный Диспетчер задач Windows восстановлен.",
                            "Default Windows Task Manager restored.",
                        )
                    };
                    self.set_toast(msg.into(), false);
                }
                Err(e) => self.set_toast(e, true),
            },
            HitAction::RefreshIfeo => {
                self.ifeo_status = ifeo::query_ifeo_status();
                self.set_toast(self.lang.pick("Статус реестра IFEO обновлён", "IFEO registry status refreshed").into(), false);
            }
            HitAction::DismissToast => self.toast = None,
        }
    }

    pub fn render(&mut self, c: &mut Canvas) {
        self.hits.clear();
        self.max_scroll_y = 0;

        let p = self.theme.palette();
        let w = ((c.width as f32) / c.scale).round().max(320.0) as i32;
        let h = ((c.height as f32) / c.scale).round().max(240.0) as i32;
        c.reset_clip();
        c.clear(p.bg_canvas);

        let sidebar_w = 240;
        let topbar_h = 58;

        // Sidebar
        let sidebar_rect = Rect::new(0, 0, sidebar_w, h);
        c.fill_rect(sidebar_rect, p.bg_sidebar);
        c.fill_rect(Rect::new(sidebar_w - 1, 0, 1, h), p.border_subtle);
        self.render_sidebar(c, sidebar_rect, &p);

        // Top Bar
        let topbar_rect = Rect::new(sidebar_w, 0, w - sidebar_w, topbar_h);
        c.fill_rect(topbar_rect, p.bg_canvas);
        c.fill_rect(Rect::new(sidebar_w, topbar_h - 1, w - sidebar_w, 1), p.border_subtle);
        self.render_top_bar(c, topbar_rect, &p);

        // Main Content Area
        let mut content = Rect::new(sidebar_w + 18, topbar_h + 14, (w - sidebar_w - 36).max(200), (h - topbar_h - 28).max(200));

        // Optional toast banner
        if let Some((msg, is_err, _)) = self.toast.clone() {
            let banner = Rect::new(content.x, content.y, content.w, 34);
            let fill = if is_err { p.danger_soft } else { p.success_soft };
            let border = if is_err { p.danger } else { p.success };
            c.card(banner, 8.0, fill, border);
            c.draw_text(
                Rect::new(banner.x + 12, banner.y, banner.w - 42, banner.h),
                &msg,
                FontKind::Regular12,
                p.text_primary,
                TextAlign::Left,
            );
            let close_r = Rect::new(banner.right() - 28, banner.y + 5, 24, 24);
            c.draw_text(close_r, "×", FontKind::Semi14, p.text_secondary, TextAlign::Center);
            self.add_hit(close_r, HitAction::DismissToast);

            content.y += 42;
            content.h = (content.h - 42).max(160);
        }

        match self.active_tab {
            ActiveTab::Processes => self.render_processes_tab(c, content, &p),
            ActiveTab::Performance => self.render_performance_tab(c, content, &p),
            ActiveTab::AppHistory => self.render_app_history_tab(c, content, &p),
            ActiveTab::Startup => self.render_startup_tab(c, content, &p),
            ActiveTab::Users => self.render_users_tab(c, content, &p),
            ActiveTab::Details => self.render_details_tab(c, content, &p),
            ActiveTab::Services => self.render_services_tab(c, content, &p),
            ActiveTab::Settings => self.render_settings_tab(c, content, &p),
        }

        if self.show_run_modal {
            self.render_run_modal(c, Rect::new(0, 0, w, h), &p);
        }
    }

    fn render_sidebar(&mut self, c: &mut Canvas, r: Rect, p: &Palette) {
        let ru = self.lang == Lang::Ru;

        // Brand icon (matches application icon)
        c.draw_hicon(self.brand_icon, r.x + 13, r.y + 13, 36);

        c.draw_text(
            Rect::new(r.x + 56, r.y + 13, r.w - 66, 20),
            "RustMgr",
            FontKind::Bold15,
            p.text_primary,
            TextAlign::Left,
        );
        let role = if self.is_elevated {
            self.lang.pick("Администратор", "Administrator")
        } else {
            self.lang.pick("Rust System Monitor", "Rust System Monitor")
        };
        c.draw_text(
            Rect::new(r.x + 56, r.y + 33, r.w - 66, 15),
            role,
            FontKind::Regular11,
            if self.is_elevated { p.success } else { p.text_muted },
            TextAlign::Left,
        );

        let nav_items: [(ActiveTab, NavIcon, &str, &str); 8] = [
            (ActiveTab::Processes, NavIcon::Processes, "Процессы", "Processes"),
            (ActiveTab::Performance, NavIcon::Performance, "Производительность", "Performance"),
            (ActiveTab::AppHistory, NavIcon::History, "Журнал приложений", "App history"),
            (ActiveTab::Startup, NavIcon::Startup, "Автозагрузка", "Startup apps"),
            (ActiveTab::Users, NavIcon::Users, "Пользователи", "Users"),
            (ActiveTab::Details, NavIcon::Details, "Подробности", "Details"),
            (ActiveTab::Services, NavIcon::Services, "Службы", "Services"),
            (ActiveTab::Settings, NavIcon::Settings, "Замена Taskmgr", "Replace Taskmgr"),
        ];

        let mut ny = r.y + 66;
        for (tab, icon, l_ru, l_en) in nav_items {
            if tab == ActiveTab::Settings {
                ny += 8;
                c.fill_rect(Rect::new(r.x + 14, ny, r.w - 28, 1), p.border_subtle);
                ny += 10;
            }
            let item_r = Rect::new(r.x + 10, ny, r.w - 20, 38);
            let selected = self.active_tab == tab;
            let hovered = !self.show_run_modal && item_r.contains(self.mouse_x, self.mouse_y);

            if selected {
                c.card(item_r, 8.0, p.accent_soft, p.accent.with_alpha(96));
            } else if hovered {
                c.fill_rounded_rect(item_r, 8.0, p.bg_card_hover);
            }

            let icon_col = if selected { p.accent } else { p.text_secondary };
            let txt_col = if selected { p.text_primary } else { p.text_secondary };
            c.draw_nav_icon(item_r.x as f32 + 22.0, item_r.y as f32 + 19.0, icon, icon_col);
            c.draw_text(
                Rect::new(item_r.x + 40, item_r.y, item_r.w - 46, item_r.h),
                if ru { l_ru } else { l_en },
                if selected { FontKind::Semi13 } else { FontKind::Regular13 },
                txt_col,
                TextAlign::Left,
            );
            self.add_hit(item_r, HitAction::SwitchTab(tab));
            ny += 42;
        }

        // Bottom live status card
        let foot = Rect::new(r.x + 12, r.bottom() - 108, r.w - 24, 96);
        c.card(foot, 8.0, p.bg_card, p.border_subtle);

        let (dot_col, ifeo_lbl) = match &self.ifeo_status {
            IfeoStatus::ActiveThisApp(_) => (
                p.success,
                self.lang.pick("Вместо Taskmgr: Вкл", "Default Taskmgr: On"),
            ),
            IfeoStatus::ActiveOther(_) => (p.warning, self.lang.pick("Другая замена", "Other replacement")),
            _ => (p.text_muted, self.lang.pick("Стандартный Taskmgr", "Standard Taskmgr")),
        };
        c.fill_circle(foot.x as f32 + 16.0, foot.y as f32 + 18.0, 4.0, dot_col);
        c.draw_text(
            Rect::new(foot.x + 26, foot.y + 9, foot.w - 34, 18),
            ifeo_lbl,
            FontKind::Regular11,
            p.text_secondary,
            TextAlign::Left,
        );

        draw_mini_bar(
            c,
            Rect::new(foot.x + 12, foot.y + 34, foot.w - 24, 24),
            self.lang.pick("ЦП", "CPU"),
            self.monitor.cpu_total_percent,
            p.cpu_color,
            p,
        );
        draw_mini_bar(
            c,
            Rect::new(foot.x + 12, foot.y + 62, foot.w - 24, 24),
            self.lang.pick("ОЗУ", "RAM"),
            self.monitor.memory_percent,
            p.mem_color,
            p,
        );
    }

    fn render_top_bar(&mut self, c: &mut Canvas, r: Rect, p: &Palette) {
        let title = match self.active_tab {
            ActiveTab::Processes => self.lang.pick("Процессы", "Processes"),
            ActiveTab::Performance => self.lang.pick("Производительность", "Performance"),
            ActiveTab::AppHistory => self.lang.pick("Журнал приложений", "App History"),
            ActiveTab::Startup => self.lang.pick("Автозагрузка", "Startup Apps"),
            ActiveTab::Users => self.lang.pick("Пользователи", "Users"),
            ActiveTab::Details => self.lang.pick("Подробности", "Details"),
            ActiveTab::Services => self.lang.pick("Службы Windows", "Windows Services"),
            ActiveTab::Settings => self.lang.pick("Замена Taskmgr и настройки", "Replace Taskmgr & Settings"),
        };

        let show_search = matches!(
            self.active_tab,
            ActiveTab::Processes
                | ActiveTab::Details
                | ActiveTab::Services
                | ActiveTab::Startup
                | ActiveTab::AppHistory
        );

        c.draw_text(
            Rect::new(r.x + 18, r.y, if show_search { 205 } else { 420 }, r.h),
            title,
            FontKind::Bold18,
            p.text_primary,
            TextAlign::Left,
        );

        // Search input on tabular views
        if show_search {
            let sr = Rect::new(r.x + 225, r.y + 13, 230, 32);
            let focused = self.focus == TextFocus::Search;
            c.card(sr, 8.0, p.input_bg, if focused { p.accent } else { p.border });
            let display = if self.search_query.is_empty() && !focused {
                self.lang.pick("Поиск по имени или PID...", "Search name or PID...")
            } else {
                ""
            };
            if !display.is_empty() {
                c.draw_text(
                    Rect::new(sr.x + 10, sr.y, sr.w - 30, sr.h),
                    display,
                    FontKind::Regular12,
                    p.text_muted,
                    TextAlign::Left,
                );
            } else {
                let txt = if focused {
                    format!("{}|", self.search_query)
                } else {
                    self.search_query.clone()
                };
                c.draw_text(
                    Rect::new(sr.x + 10, sr.y, sr.w - 30, sr.h),
                    &txt,
                    FontKind::Regular12,
                    p.text_primary,
                    TextAlign::Left,
                );
            }
            self.add_hit(sr, HitAction::FocusSearch);

            if !self.search_query.is_empty() {
                let clr = Rect::new(sr.right() - 24, sr.y + 4, 20, 24);
                c.draw_text(clr, "×", FontKind::Semi14, p.text_secondary, TextAlign::Center);
                self.add_hit(clr, HitAction::ClearSearch);
            }
        }

        // Right-aligned toolbar controls
        let mut rx = r.right() - 18;

        // Language pill
        let lang_r = Rect::new(rx - 42, r.y + 13, 42, 32);
        self.draw_button(
            c,
            lang_r,
            if self.lang == Lang::Ru { "RU" } else { "EN" },
            false,
            false,
            p,
            HitAction::ToggleLang,
        );
        rx -= 50;

        // Theme pill
        let theme_r = Rect::new(rx - 76, r.y + 13, 76, 32);
        let theme_lbl = match self.theme {
            AppTheme::Dark => self.lang.pick("Светлая", "Light"),
            AppTheme::Light => self.lang.pick("Тёмная", "Dark"),
        };
        self.draw_button(c, theme_r, theme_lbl, false, false, p, HitAction::ToggleTheme);
        rx -= 84;

        // Refresh speed pill
        let speed_lbl = match self.refresh_speed {
            RefreshSpeed::High => self.lang.pick("0.5 с", "0.5 s"),
            RefreshSpeed::Normal => self.lang.pick("1.0 с", "1.0 s"),
            RefreshSpeed::Low => self.lang.pick("4.0 с", "4.0 s"),
            RefreshSpeed::Paused => self.lang.pick("Пауза", "Paused"),
        };
        let speed_r = Rect::new(rx - 122, r.y + 13, 122, 32);
        let full_speed = format!("{}: {speed_lbl}", self.lang.pick("Частота", "Rate"));
        self.draw_button(c, speed_r, &full_speed, false, false, p, HitAction::CycleRefreshSpeed);
        rx -= 130;

        // Primary "+ Новая задача" button
        let run_r = Rect::new(rx - 154, r.y + 13, 154, 32);
        self.draw_button(
            c,
            run_r,
            self.lang.pick("+ Новая задача", "+ Run new task"),
            true,
            false,
            p,
            HitAction::OpenRunModal,
        );
    }

    fn render_processes_tab(&mut self, c: &mut Canvas, area: Rect, p: &Palette) {
        let ru = self.lang == Lang::Ru;

        // 4 Summary Cards
        let gap = 12;
        let kpi_h = 70;
        let card_w = ((area.w - gap * 3) / 4).max(160);

        let cpu_vals: Vec<f32> = self.monitor.cpu_history.iter().copied().collect();
        draw_kpi_card(
            c,
            Rect::new(area.x, area.y, card_w, kpi_h),
            self.lang.pick("Процессор (ЦП)", "CPU"),
            &format!("{:.1}%", self.monitor.cpu_total_percent),
            &format!(
                "{} {} · {:.2} GHz",
                self.monitor.cpu_logical_cores,
                self.lang.pick("потоков", "threads"),
                self.monitor.cpu_freq_mhz as f32 / 1000.0
            ),
            &cpu_vals,
            100.0,
            p.cpu_color,
            p,
        );
        self.add_hit(
            Rect::new(area.x, area.y, card_w, kpi_h),
            HitAction::SwitchTab(ActiveTab::Performance),
        );

        let mem_vals: Vec<f32> = self.monitor.mem_history.iter().copied().collect();
        let x1 = area.x + card_w + gap;
        draw_kpi_card(
            c,
            Rect::new(x1, area.y, card_w, kpi_h),
            self.lang.pick("Память (ОЗУ)", "Memory"),
            &format!("{:.1}%", self.monitor.memory_percent),
            &format!(
                "{} / {}",
                format_bytes(self.monitor.used_memory, ru),
                format_bytes(self.monitor.total_memory, ru)
            ),
            &mem_vals,
            100.0,
            p.mem_color,
            p,
        );

        let disk_vals: Vec<f32> = self
            .monitor
            .disk_read_history
            .iter()
            .zip(self.monitor.disk_write_history.iter())
            .map(|(r, w)| r + w)
            .collect();
        let disk_max = disk_vals.iter().copied().fold(5.0f32, f32::max);
        let x2 = area.x + (card_w + gap) * 2;
        draw_kpi_card(
            c,
            Rect::new(x2, area.y, card_w, kpi_h),
            self.lang.pick("Диск I/O", "Disk I/O"),
            &format_rate(
                self.monitor
                    .total_disk_read_bps
                    .saturating_add(self.monitor.total_disk_write_bps),
                ru,
            ),
            &format!(
                "R: {} · W: {}",
                format_rate(self.monitor.total_disk_read_bps, ru),
                format_rate(self.monitor.total_disk_write_bps, ru)
            ),
            &disk_vals,
            disk_max,
            p.disk_color,
            p,
        );

        let net_vals: Vec<f32> = self
            .monitor
            .net_rx_history
            .iter()
            .zip(self.monitor.net_tx_history.iter())
            .map(|(r, t)| r + t)
            .collect();
        let net_max = net_vals.iter().copied().fold(64.0f32, f32::max);
        let x3 = area.x + (card_w + gap) * 3;
        draw_kpi_card(
            c,
            Rect::new(x3, area.y, area.right() - x3, kpi_h),
            self.lang.pick("Сеть", "Network"),
            &format_rate(
                self.monitor
                    .total_net_rx_bps
                    .saturating_add(self.monitor.total_net_tx_bps),
                ru,
            ),
            &format!(
                "↓ {} · ↑ {}",
                format_rate(self.monitor.total_net_rx_bps, ru),
                format_rate(self.monitor.total_net_tx_bps, ru)
            ),
            &net_vals,
            net_max,
            p.net_color,
            p,
        );

        // Toolbar row (segmented filter control)
        let tb_y = area.y + kpi_h + 10;
        let tb_h = 30;
        let mut fx = area.x;
        let segs = [
            (ProcFilter::All, self.lang.pick("Все процессы", "All"), 118),
            (ProcFilter::Apps, self.lang.pick("Приложения", "Apps"), 110),
            (ProcFilter::Background, self.lang.pick("Фоновые", "Background"), 98),
        ];
        let seg_total_w: i32 = segs.iter().map(|(_, _, w)| *w).sum::<i32>() + 6;
        c.card(Rect::new(fx, tb_y, seg_total_w, tb_h), 7.0, p.bg_sidebar, p.border_subtle);
        fx += 3;
        for (f, lbl, bw) in segs {
            let fr = Rect::new(fx, tb_y + 3, bw, tb_h - 6);
            self.draw_segment_button(c, fr, lbl, self.proc_filter == f, p, HitAction::SetProcFilter(f));
            fx += bw;
        }
        fx += 6;

        c.draw_text(
            Rect::new(fx + 6, tb_y, 170, tb_h),
            &format!(
                "{}: {}",
                self.lang.pick("Всего процессов", "Total processes"),
                self.monitor.processes.len()
            ),
            FontKind::Regular12,
            p.text_muted,
            TextAlign::Left,
        );

        let selected_proc = self
            .selected_pid
            .and_then(|pid| self.monitor.processes.iter().find(|pr| pr.pid == pid).cloned());

        let mut ax = area.right();
        if let Some(sp) = &selected_proc {
            let end_r = Rect::new(ax - 146, tb_y, 146, tb_h);
            self.draw_button(
                c,
                end_r,
                self.lang.pick("Завершить задачу", "End task"),
                false,
                true,
                p,
                HitAction::KillPid(sp.pid),
            );
            ax -= 154;

            let tree_r = Rect::new(ax - 142, tb_y, 142, tb_h);
            self.draw_button(
                c,
                tree_r,
                self.lang.pick("Завершить дерево", "End tree"),
                false,
                false,
                p,
                HitAction::KillTreePid(sp.pid),
            );
            ax -= 150;

            if !sp.exe_path.is_empty() {
                let loc_r = Rect::new(ax - 128, tb_y, 128, tb_h);
                self.draw_button(
                    c,
                    loc_r,
                    self.lang.pick("Открыть папку", "Open folder"),
                    false,
                    false,
                    p,
                    HitAction::OpenExeLoc(sp.exe_path.clone()),
                );
            }
        } else {
            let hint_r = Rect::new(ax - 350, tb_y, 350, tb_h);
            c.draw_text(
                hint_r,
                self.lang.pick("ПКМ по процессу — приоритет и действия", "Right-click any process for actions"),
                FontKind::Regular11,
                p.text_muted,
                TextAlign::Right,
            );
        }

        // Group processes into parent-child trees (e.g. chrome.exe (40))
        let query = self.search_query.trim().to_ascii_lowercase();
        let procs = &self.monitor.processes;
        let pid_to_idx: std::collections::HashMap<u32, usize> =
            procs.iter().enumerate().map(|(i, pr)| (pr.pid, i)).collect();

        // System shell/launcher processes should not swallow unrelated user apps
        fn is_system_launcher(name: &str) -> bool {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "explorer.exe"
                    | "services.exe"
                    | "svchost.exe"
                    | "wininit.exe"
                    | "winlogon.exe"
                    | "csrss.exe"
                    | "smss.exe"
                    | "lsass.exe"
                    | "sihost.exe"
                    | "taskhostw.exe"
                    | "runtimebroker.exe"
                    | "conhost.exe"
                    | "system"
                    | "idle"
                    | "registry"
                    | "secure system"
            )
        }

        // Determine each process's direct grouping parent (if any)
        let mut direct_parent: Vec<Option<usize>> = vec![None; procs.len()];
        for (i, pr) in procs.iter().enumerate() {
            if pr.parent_pid != 0 && pr.parent_pid != pr.pid {
                if let Some(&p_idx) = pid_to_idx.get(&pr.parent_pid) {
                    let parent = &procs[p_idx];
                    let time_ok = parent.create_time_100ns == 0
                        || pr.create_time_100ns == 0
                        || pr.create_time_100ns >= parent.create_time_100ns;
                    if time_ok && (!is_system_launcher(&parent.name) || parent.name.eq_ignore_ascii_case(&pr.name)) {
                        direct_parent[i] = Some(p_idx);
                    }
                }
            }
        }

        // Walk up to the top-most group root (with cycle guard)
        let mut root_of: Vec<usize> = (0..procs.len()).collect();
        for i in 0..procs.len() {
            let mut cur = i;
            let mut steps = 0;
            while let Some(p_idx) = direct_parent[cur] {
                if p_idx == i || steps > 32 {
                    break;
                }
                cur = p_idx;
                steps += 1;
            }
            root_of[i] = cur;
        }

        let mut children_map: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
        for i in 0..procs.len() {
            let r = root_of[i];
            if r != i {
                children_map.entry(r).or_default().push(i);
            }
        }

        struct ProcGroup {
            root_idx: usize,
            children: Vec<usize>,
            total_threads: u32,
            total_cpu: f32,
            total_mem: u64,
            total_mem_pct: f32,
            total_disk_bps: u64,
        }

        let matches_proc = |pr: &crate::system::ProcessItem| -> bool {
            let ok_type = match self.proc_filter {
                ProcFilter::All => true,
                ProcFilter::Apps => pr.is_app,
                ProcFilter::Background => !pr.is_app,
            };
            ok_type
                && (query.is_empty()
                    || pr.display_name.to_lowercase().contains(&query)
                    || pr.name.to_lowercase().contains(&query)
                    || pr.pid.to_string().contains(&query)
                    || pr.user.to_lowercase().contains(&query))
        };

        let mut groups: Vec<ProcGroup> = Vec::new();
        for i in 0..procs.len() {
            if root_of[i] != i {
                continue;
            }
            let ch = children_map.remove(&i).unwrap_or_default();
            let root_pr = &procs[i];
            let any_match = matches_proc(root_pr) || ch.iter().any(|&ci| matches_proc(&procs[ci]));
            if !any_match {
                continue;
            }

            let mut total_threads = root_pr.threads;
            let mut total_cpu = root_pr.cpu_percent;
            let mut total_mem = root_pr.memory_bytes;
            let mut total_mem_pct = root_pr.memory_percent;
            let mut total_disk_bps = root_pr.disk_read_bps.saturating_add(root_pr.disk_write_bps);

            for &ci in &ch {
                let cpr = &procs[ci];
                total_threads = total_threads.saturating_add(cpr.threads);
                total_cpu += cpr.cpu_percent;
                total_mem = total_mem.saturating_add(cpr.memory_bytes);
                total_mem_pct += cpr.memory_percent;
                total_disk_bps = total_disk_bps.saturating_add(cpr.disk_read_bps.saturating_add(cpr.disk_write_bps));
            }
            total_cpu = total_cpu.clamp(0.0, 99.0);

            groups.push(ProcGroup {
                root_idx: i,
                children: ch,
                total_threads,
                total_cpu,
                total_mem,
                total_mem_pct,
                total_disk_bps,
            });
        }

        let sort_col = self.sort_col;
        let sort_desc = self.sort_desc;
        groups.sort_by(|a, b| {
            let pa = &procs[a.root_idx];
            let pb = &procs[b.root_idx];
            let ord = match sort_col {
                ProcSortCol::Name => pa.display_name.to_lowercase().cmp(&pb.display_name.to_lowercase()),
                ProcSortCol::Pid => pa.pid.cmp(&pb.pid),
                ProcSortCol::Threads => a.total_threads.cmp(&b.total_threads),
                ProcSortCol::Cpu => a.total_cpu.partial_cmp(&b.total_cpu).unwrap_or(std::cmp::Ordering::Equal),
                ProcSortCol::Memory => a.total_mem.cmp(&b.total_mem),
                ProcSortCol::Disk => a.total_disk_bps.cmp(&b.total_disk_bps),
                ProcSortCol::User => pa.user.cmp(&pb.user),
            };
            if sort_desc { ord.reverse() } else { ord }
        });

        struct DisplayRow {
            proc_idx: usize,
            is_child: bool,
            group_count: usize,
            expanded: bool,
            threads: u32,
            cpu: f32,
            mem: u64,
            mem_pct: f32,
            disk_bps: u64,
        }

        let mut display_rows: Vec<DisplayRow> = Vec::with_capacity(groups.len() + 32);
        for mut g in groups {
            let root_pid = procs[g.root_idx].pid;
            let has_children = !g.children.is_empty();
            let auto_expand = !query.is_empty() && has_children;
            let expanded = has_children && (auto_expand || self.expanded_pids.contains(&root_pid));
            display_rows.push(DisplayRow {
                proc_idx: g.root_idx,
                is_child: false,
                group_count: if has_children { 1 + g.children.len() } else { 0 },
                expanded,
                threads: g.total_threads,
                cpu: g.total_cpu,
                mem: g.total_mem,
                mem_pct: g.total_mem_pct,
                disk_bps: g.total_disk_bps,
            });
            if expanded {
                g.children.sort_by(|&a, &b| {
                    let pa = &procs[a];
                    let pb = &procs[b];
                    let ord = match sort_col {
                        ProcSortCol::Name => pa.display_name.to_lowercase().cmp(&pb.display_name.to_lowercase()),
                        ProcSortCol::Pid => pa.pid.cmp(&pb.pid),
                        ProcSortCol::Threads => pa.threads.cmp(&pb.threads),
                        ProcSortCol::Cpu => pa.cpu_percent.partial_cmp(&pb.cpu_percent).unwrap_or(std::cmp::Ordering::Equal),
                        ProcSortCol::Memory => pa.memory_bytes.cmp(&pb.memory_bytes),
                        ProcSortCol::Disk => (pa.disk_read_bps + pa.disk_write_bps).cmp(&(pb.disk_read_bps + pb.disk_write_bps)),
                        ProcSortCol::User => pa.user.cmp(&pb.user),
                    };
                    if sort_desc { ord.reverse() } else { ord }
                });
                for ci in g.children {
                    let cpr = &procs[ci];
                    display_rows.push(DisplayRow {
                        proc_idx: ci,
                        is_child: true,
                        group_count: 0,
                        expanded: false,
                        threads: cpr.threads,
                        cpu: cpr.cpu_percent,
                        mem: cpr.memory_bytes,
                        mem_pct: cpr.memory_percent,
                        disk_bps: cpr.disk_read_bps.saturating_add(cpr.disk_write_bps),
                    });
                }
            }
        }

        // Table Card
        let table_r = Rect::new(area.x, tb_y + tb_h + 10, area.w, (area.bottom() - (tb_y + tb_h + 10)).max(150));
        c.card(table_r, 8.0, p.bg_card, p.border);

        let hdr_h = 32;
        let row_h = 30;
        let sb_w = 8;
        let inner_w = table_r.w - sb_w - 6;

        // Column widths
        let col_pid = 72;
        let col_thr = 74;
        let col_cpu = 84;
        let col_mem = 112;
        let col_disk = 104;
        let col_user = 136;
        let col_name = (inner_w - col_pid - col_thr - col_cpu - col_mem - col_disk - col_user).max(160);
        let cols: [(ProcSortCol, &str, i32, TextAlign); 7] = [
            (ProcSortCol::Name, self.lang.pick("Имя процесса", "Process name"), col_name, TextAlign::Left),
            (ProcSortCol::Pid, "PID", col_pid, TextAlign::Right),
            (ProcSortCol::Threads, self.lang.pick("Потоки", "Threads"), col_thr, TextAlign::Right),
            (ProcSortCol::Cpu, self.lang.pick("ЦП", "CPU"), col_cpu, TextAlign::Right),
            (ProcSortCol::Memory, self.lang.pick("Память", "Memory"), col_mem, TextAlign::Right),
            (ProcSortCol::Disk, self.lang.pick("Диск", "Disk"), col_disk, TextAlign::Right),
            (ProcSortCol::User, self.lang.pick("Пользователь", "User"), col_user, TextAlign::Left),
        ];

        // Header row
        let mut cx = table_r.x + 6;
        for (col, title, cw, align) in cols {
            let hr = Rect::new(cx, table_r.y + 2, cw, hdr_h);
            let arrow = if self.sort_col == col {
                if self.sort_desc { " ▼" } else { " ▲" }
            } else {
                ""
            };
            let pad_r = Rect::new(hr.x + 8, hr.y, (hr.w - 16).max(10), hr.h);
            c.draw_text(
                pad_r,
                &format!("{title}{arrow}"),
                FontKind::Semi12,
                if self.sort_col == col { p.accent } else { p.text_secondary },
                align,
            );
            self.add_hit(hr, HitAction::SortProc(col));
            cx += cw;
        }
        c.fill_rect(Rect::new(table_r.x + 1, table_r.y + hdr_h + 2, table_r.w - 2, 1), p.border_subtle);

        // Scrollable rows
        let body_r = Rect::new(table_r.x + 2, table_r.y + hdr_h + 4, table_r.w - 4, (table_r.h - hdr_h - 10).max(40));
        let total_h = (display_rows.len() as i32) * row_h;
        self.max_scroll_y = (total_h - body_r.h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll_y);

        c.set_clip(body_r);
        let first_idx = (self.scroll_y / row_h).max(0) as usize;
        let vis_count = (body_r.h / row_h + 2) as usize;
        let end_idx = (first_idx + vis_count).min(display_rows.len());

        for vi in first_idx..end_idx {
            let dr = &display_rows[vi];
            let pr = self.monitor.processes[dr.proc_idx].clone();
            let ry = body_r.y + (vi as i32) * row_h - self.scroll_y;
            let row_rect = Rect::new(body_r.x + 4, ry, inner_w, row_h);
            let is_sel = self.selected_pid == Some(pr.pid);
            let is_hov = !self.show_run_modal && body_r.contains(self.mouse_x, self.mouse_y) && row_rect.contains(self.mouse_x, self.mouse_y);

            if is_sel {
                c.fill_rounded_rect(row_rect, 6.0, p.bg_selected);
            } else if is_hov {
                c.fill_rounded_rect(row_rect, 6.0, p.bg_card_hover);
            } else if vi % 2 == 1 {
                c.fill_rect(row_rect, p.bg_row_alt);
            }

            let mut rx = table_r.x + 6;
            let indent = if dr.is_child { 20 } else { 0 };

            // Expand/collapse chevron for parent processes with children
            let arrow_rect = Rect::new(rx + 2, ry, 20, row_h);
            if dr.group_count > 0 {
                let arrow_hov = !self.show_run_modal && arrow_rect.contains(self.mouse_x, self.mouse_y);
                let arrow_col = if arrow_hov { p.accent } else { p.text_secondary };
                c.draw_chevron(
                    rx as f32 + 12.0,
                    ry as f32 + row_h as f32 * 0.5,
                    dr.expanded,
                    arrow_col,
                );
            }

            // Icon + System Name (with "(N)" count for grouped parents)
            let icon_x = rx + 22 + indent;
            let hicon = self.icon_cache.get_or_load(&pr.exe_path);
            if hicon != 0 {
                c.draw_hicon(hicon, icon_x, ry + (row_h - 16) / 2, 16);
            } else {
                let dot_col = if pr.is_app { p.accent } else { p.text_muted };
                c.fill_circle(icon_x as f32 + 8.0, ry as f32 + row_h as f32 * 0.5, 3.0, dot_col);
            }
            let display_name = if dr.group_count > 0 {
                format!("{} ({})", pr.display_name, dr.group_count)
            } else {
                pr.display_name.clone()
            };
            let text_x = icon_x + 22;
            c.draw_text(
                Rect::new(text_x, ry, (rx + col_name - text_x - 6).max(40), row_h),
                &display_name,
                if dr.group_count > 0 { FontKind::Semi13 } else { FontKind::Regular13 },
                if dr.is_child { p.text_secondary } else { p.text_primary },
                TextAlign::Left,
            );
            rx += col_name;

            // PID
            c.draw_text(
                Rect::new(rx + 4, ry, col_pid - 12, row_h),
                &format!("{}", pr.pid),
                FontKind::Mono12,
                p.text_secondary,
                TextAlign::Right,
            );
            rx += col_pid;

            // Threads
            c.draw_text(
                Rect::new(rx + 4, ry, col_thr - 12, row_h),
                &format!("{}", dr.threads),
                FontKind::Mono12,
                p.text_muted,
                TextAlign::Right,
            );
            rx += col_thr;

            // CPU + heatmap cell
            let cpu_cell = Rect::new(rx + 4, ry + 3, col_cpu - 8, row_h - 6);
            if let Some(hc) = self.theme.heatmap_color(dr.cpu) {
                c.fill_rounded_rect(cpu_cell, 5.0, hc);
            }
            c.draw_text(
                Rect::new(rx + 4, ry, col_cpu - 12, row_h),
                &format!("{:.1}%", dr.cpu),
                FontKind::Mono12,
                p.text_primary,
                TextAlign::Right,
            );
            rx += col_cpu;

            // Memory + heatmap cell
            let mem_cell = Rect::new(rx + 4, ry + 3, col_mem - 8, row_h - 6);
            if let Some(hc) = self.theme.heatmap_color(dr.mem_pct * 2.5) {
                c.fill_rounded_rect(mem_cell, 5.0, hc);
            }
            c.draw_text(
                Rect::new(rx + 4, ry, col_mem - 12, row_h),
                &format_bytes(dr.mem, ru),
                FontKind::Mono12,
                p.text_primary,
                TextAlign::Right,
            );
            rx += col_mem;

            // Disk
            c.draw_text(
                Rect::new(rx + 4, ry, col_disk - 12, row_h),
                &format_rate(dr.disk_bps, ru),
                FontKind::Mono12,
                p.text_secondary,
                TextAlign::Right,
            );
            rx += col_disk;

            // User
            c.draw_text(
                Rect::new(rx + 8, ry, col_user - 14, row_h),
                &pr.user,
                FontKind::Regular12,
                p.text_muted,
                TextAlign::Left,
            );

            self.add_proc_hit(row_rect.intersect(body_r), pr.pid, pr.exe_path);
            if dr.group_count > 0 {
                self.add_hit(arrow_rect.intersect(body_r), HitAction::ToggleExpand(pr.pid));
            }
        }

        c.reset_clip();
        draw_scrollbar(c, body_r, self.scroll_y, self.max_scroll_y, total_h, p);
    }

    fn render_performance_tab(&mut self, c: &mut Canvas, area: Rect, p: &Palette) {
        let ru = self.lang == Lang::Ru;
        let left_w = 232;
        let gap = 16;

        let cpu_vals: Vec<f32> = self.monitor.cpu_history.iter().copied().collect();
        let mem_vals: Vec<f32> = self.monitor.mem_history.iter().copied().collect();
        let disk_vals: Vec<f32> = self
            .monitor
            .disk_read_history
            .iter()
            .zip(self.monitor.disk_write_history.iter())
            .map(|(r, w)| r + w)
            .collect();
        let disk_max = disk_vals.iter().copied().fold(5.0f32, f32::max);
        let net_vals: Vec<f32> = self
            .monitor
            .net_rx_history
            .iter()
            .zip(self.monitor.net_tx_history.iter())
            .map(|(r, t)| r + t)
            .collect();
        let net_max = net_vals.iter().copied().fold(64.0f32, f32::max);
        let gpu_vals: Vec<f32> = self.monitor.gpu_history.iter().copied().collect();
        let gpu_sub = format!(
            "{:.1}% · {}",
            self.monitor.gpu_percent,
            self.monitor
                .gpus
                .first()
                .map(|g| g.name.as_str())
                .unwrap_or_else(|| self.lang.pick("Видеоадаптер", "Display adapter"))
        );

        let selectors: [(PerfSection, &str, String, Vec<f32>, f32, Color); 5] = [
            (
                PerfSection::Cpu,
                self.lang.pick("ЦП", "CPU"),
                format!("{:.1}% · {:.2} GHz", self.monitor.cpu_total_percent, self.monitor.cpu_freq_mhz as f32 / 1000.0),
                cpu_vals.clone(),
                100.0,
                p.cpu_color,
            ),
            (
                PerfSection::Memory,
                self.lang.pick("Память", "Memory"),
                format!(
                    "{} / {} ({:.0}%)",
                    format_bytes(self.monitor.used_memory, ru),
                    format_bytes(self.monitor.total_memory, ru),
                    self.monitor.memory_percent
                ),
                mem_vals.clone(),
                100.0,
                p.mem_color,
            ),
            (
                PerfSection::Disk,
                self.lang.pick("Диски", "Disks"),
                format_rate(self.monitor.total_disk_read_bps.saturating_add(self.monitor.total_disk_write_bps), ru),
                disk_vals,
                disk_max,
                p.disk_color,
            ),
            (
                PerfSection::Network,
                self.lang.pick("Сеть", "Network"),
                format_rate(self.monitor.total_net_rx_bps.saturating_add(self.monitor.total_net_tx_bps), ru),
                net_vals,
                net_max,
                p.net_color,
            ),
            (
                PerfSection::Gpu,
                "GPU",
                gpu_sub,
                gpu_vals.clone(),
                100.0,
                p.gpu_color,
            ),
        ];

        let mut sy = area.y;
        for (sec, title, sub, vals, maxv, col) in selectors {
            let sr = Rect::new(area.x, sy, left_w, 68);
            let sel = self.perf_section == sec;
            let hov = !self.show_run_modal && sr.contains(self.mouse_x, self.mouse_y);
            c.card(
                sr,
                10.0,
                if sel { p.accent_soft } else if hov { p.bg_card_hover } else { p.bg_card },
                if sel { p.accent } else { p.border },
            );
            c.draw_area_chart(
                Rect::new(sr.x + 10, sr.y + 13, 62, 42),
                &vals,
                None,
                maxv,
                col,
                p,
                None,
                false,
            );
            c.draw_text(
                Rect::new(sr.x + 82, sr.y + 12, sr.w - 92, 22),
                title,
                FontKind::Semi14,
                p.text_primary,
                TextAlign::Left,
            );
            c.draw_text(
                Rect::new(sr.x + 82, sr.y + 34, sr.w - 92, 18),
                &sub,
                FontKind::Regular11,
                p.text_secondary,
                TextAlign::Left,
            );
            self.add_hit(sr, HitAction::SelectPerf(sec));
            sy += 78;
        }

        // Right detail pane
        let right = Rect::new(area.x + left_w + gap, area.y, (area.w - left_w - gap).max(260), area.h);
        match self.perf_section {
            PerfSection::Cpu => {
                c.draw_text(
                    Rect::new(right.x, right.y, right.w - 170, 26),
                    self.lang.pick("Центральный процессор", "CPU"),
                    FontKind::Bold18,
                    p.text_primary,
                    TextAlign::Left,
                );
                c.draw_text(
                    Rect::new(right.x, right.y + 28, right.w - 170, 18),
                    &self.monitor.cpu_brand,
                    FontKind::Regular12,
                    p.text_secondary,
                    TextAlign::Left,
                );
                let mode_r = Rect::new(right.right() - 160, right.y + 6, 160, 32);
                self.draw_button(
                    c,
                    mode_r,
                    if self.cpu_per_core_view {
                        self.lang.pick("Общий график", "Overall graph")
                    } else {
                        self.lang.pick("Логические ядра", "Logical cores")
                    },
                    false,
                    false,
                    p,
                    HitAction::TogglePerCore,
                );

                let chart_y = right.y + 56;
                let actual_chart_h = if self.cpu_per_core_view {
                    let n = self.monitor.cpu_logical_cores;
                    let cols = if n >= 16 { 4 } else if n >= 6 { 3 } else { 2 };
                    let rows = (n + cols - 1) / cols;
                    let cg = 6;
                    let cw = (right.w - cg * (cols as i32 - 1)) / cols as i32;
                    let avail_for_grid = (right.h - 56 - 160).max(200);
                    let ch = ((avail_for_grid - cg * (rows as i32 - 1)) / rows as i32).clamp(42, 110);
                    let grid_h = rows as i32 * ch + (rows as i32 - 1) * cg;
                    for i in 0..n {
                        let gx = right.x + (i % cols) as i32 * (cw + cg);
                        let gy = chart_y + (i / cols) as i32 * (ch + cg);
                        let vals: Vec<f32> = self.monitor.per_core_history[i].iter().copied().collect();
                        let cur = self.monitor.cpu_core_usage.get(i).copied().unwrap_or(0.0);
                        c.draw_area_chart(
                            Rect::new(gx, gy, cw, ch),
                            &vals,
                            None,
                            100.0,
                            p.cpu_color,
                            p,
                            Some(&format!("CPU {i}: {cur:.0}%")),
                            true,
                        );
                    }
                    grid_h
                } else {
                    let chart_h = 260;
                    c.draw_area_chart(
                        Rect::new(right.x, chart_y, right.w, chart_h),
                        &cpu_vals,
                        None,
                        100.0,
                        p.cpu_color,
                        p,
                        Some("100% · 60s"),
                        true,
                    );
                    chart_h
                };

                let kp = self.monitor.kernel_perf;
                let metrics = [
                    (self.lang.pick("Использование", "Utilization"), format!("{:.1}%", self.monitor.cpu_total_percent)),
                    (self.lang.pick("Базовая частота", "Base speed"), format!("{:.2} GHz", self.monitor.cpu_freq_mhz as f32 / 1000.0)),
                    (self.lang.pick("Логических ядер", "Logical cores"), format!("{}", self.monitor.cpu_logical_cores)),
                    (self.lang.pick("Процессы", "Processes"), format!("{}", if kp.process_count > 0 { kp.process_count as usize } else { self.monitor.processes.len() })),
                    (self.lang.pick("Потоки", "Threads"), format!("{}", kp.thread_count)),
                    (self.lang.pick("Дескрипторы", "Handles"), format!("{}", kp.handle_count)),
                    (self.lang.pick("Время работы", "Up time"), format_uptime(self.monitor.uptime_secs)),
                ];
                draw_metric_cards(c, Rect::new(right.x, chart_y + actual_chart_h + 14, right.w, 150), &metrics, p);
            }
            PerfSection::Memory => {
                c.draw_text(
                    Rect::new(right.x, right.y, right.w, 26),
                    self.lang.pick("Оперативная память", "Memory"),
                    FontKind::Bold18,
                    p.text_primary,
                    TextAlign::Left,
                );
                c.draw_text(
                    Rect::new(right.x, right.y + 28, right.w, 18),
                    &format!(
                        "{} / {} ({:.1}%)",
                        format_bytes(self.monitor.used_memory, ru),
                        format_bytes(self.monitor.total_memory, ru),
                        self.monitor.memory_percent
                    ),
                    FontKind::Regular12,
                    p.text_secondary,
                    TextAlign::Left,
                );
                let chart_y = right.y + 56;
                let chart_h = 220;
                c.draw_area_chart(
                    Rect::new(right.x, chart_y, right.w, chart_h),
                    &mem_vals,
                    None,
                    100.0,
                    p.mem_color,
                    p,
                    Some(&format_bytes(self.monitor.total_memory, ru)),
                    true,
                );

                // Memory Composition bar
                let comp_y = chart_y + chart_h + 14;
                c.draw_text(
                    Rect::new(right.x, comp_y, right.w, 18),
                    self.lang.pick("Структура памяти", "Memory composition"),
                    FontKind::Semi12,
                    p.text_secondary,
                    TextAlign::Left,
                );
                let bar = Rect::new(right.x, comp_y + 22, right.w, 18);
                c.card(bar, 6.0, p.chart_bg, p.border);
                let tot = self.monitor.total_memory.max(1) as f32;
                let used_w = ((self.monitor.used_memory as f32 / tot) * (bar.w - 4) as f32) as i32;
                let cache_w = ((self.monitor.kernel_perf.system_cache_bytes as f32 / tot) * (bar.w - 4) as f32)
                    .min((bar.w - 4 - used_w).max(0) as f32) as i32;
                if used_w > 2 {
                    c.fill_rounded_rect(Rect::new(bar.x + 2, bar.y + 2, used_w, bar.h - 4), 4.0, p.mem_color);
                }
                if cache_w > 2 {
                    c.fill_rect(Rect::new(bar.x + 2 + used_w, bar.y + 2, cache_w, bar.h - 4), p.mem_color.with_alpha(110));
                }

                let kp = self.monitor.kernel_perf;
                let metrics = [
                    (self.lang.pick("Используется", "In use"), format_bytes(self.monitor.used_memory, ru)),
                    (self.lang.pick("Доступно", "Available"), format_bytes(self.monitor.available_memory, ru)),
                    (
                        self.lang.pick("Выделено (Commit)", "Committed"),
                        format!("{} / {}", format_bytes(kp.commit_total_bytes, ru), format_bytes(kp.commit_limit_bytes, ru)),
                    ),
                    (self.lang.pick("Кэш системы", "Cached"), format_bytes(kp.system_cache_bytes, ru)),
                    (self.lang.pick("Выгружаемый пул", "Paged pool"), format_bytes(kp.kernel_paged_bytes, ru)),
                    (self.lang.pick("Невыгружаемый пул", "Non-paged pool"), format_bytes(kp.kernel_nonpaged_bytes, ru)),
                ];
                draw_metric_cards(c, Rect::new(right.x, comp_y + 52, right.w, 160), &metrics, p);
            }
            PerfSection::Disk => {
                c.draw_text(
                    Rect::new(right.x, right.y, right.w, 26),
                    self.lang.pick("Диски и накопители", "Disks & Storage"),
                    FontKind::Bold18,
                    p.text_primary,
                    TextAlign::Left,
                );
                c.draw_text(
                    Rect::new(right.x, right.y + 28, right.w, 18),
                    &format!(
                        "{}: {}  ·  {}: {}",
                        self.lang.pick("Чтение", "Read"),
                        format_rate(self.monitor.total_disk_read_bps, ru),
                        self.lang.pick("Запись", "Write"),
                        format_rate(self.monitor.total_disk_write_bps, ru)
                    ),
                    FontKind::Regular12,
                    p.text_secondary,
                    TextAlign::Left,
                );
                let r_vals: Vec<f32> = self.monitor.disk_read_history.iter().copied().collect();
                let w_vals: Vec<f32> = self.monitor.disk_write_history.iter().copied().collect();
                let max_v = r_vals.iter().chain(w_vals.iter()).copied().fold(5.0f32, f32::max);
                c.draw_area_chart(
                    Rect::new(right.x, right.y + 56, right.w, 200),
                    &r_vals,
                    Some((&w_vals, p.warning)),
                    max_v,
                    p.disk_color,
                    p,
                    Some(&format!("{max_v:.1} MB/s")),
                    true,
                );

                let mut dy = right.y + 272;
                for d in &self.monitor.disk_items {
                    if dy + 64 > right.bottom() {
                        break;
                    }
                    let used = d.total_bytes.saturating_sub(d.available_bytes);
                    let pct = if d.total_bytes > 0 { (used as f64 / d.total_bytes as f64 * 100.0) as f32 } else { 0.0 };
                    let dr = Rect::new(right.x, dy, right.w, 60);
                    c.card(dr, 9.0, p.bg_card, p.border_subtle);
                    let title = if d.label.is_empty() {
                        format!("{}  ({})", d.mount_point, d.file_system)
                    } else {
                        format!("{}  {} ({})", d.mount_point, d.label, d.file_system)
                    };
                    c.draw_text(Rect::new(dr.x + 14, dr.y + 8, dr.w - 200, 20), &title, FontKind::Semi13, p.text_primary, TextAlign::Left);
                    c.draw_text(
                        Rect::new(dr.right() - 220, dr.y + 8, 206, 20),
                        &format!("{} / {} ({:.0}%)", format_bytes(used, ru), format_bytes(d.total_bytes, ru), pct),
                        FontKind::Regular12,
                        p.text_secondary,
                        TextAlign::Right,
                    );
                    draw_progress_strip(c, Rect::new(dr.x + 14, dr.y + 38, dr.w - 28, 8), pct, p.disk_color, p);
                    dy += 68;
                }
            }
            PerfSection::Network => {
                c.draw_text(
                    Rect::new(right.x, right.y, right.w, 26),
                    self.lang.pick("Сетевые адаптеры", "Network"),
                    FontKind::Bold18,
                    p.text_primary,
                    TextAlign::Left,
                );
                c.draw_text(
                    Rect::new(right.x, right.y + 28, right.w, 18),
                    &format!(
                        "{}: {}  ·  {}: {}",
                        self.lang.pick("Приём", "Receive"),
                        format_rate(self.monitor.total_net_rx_bps, ru),
                        self.lang.pick("Отправка", "Send"),
                        format_rate(self.monitor.total_net_tx_bps, ru)
                    ),
                    FontKind::Regular12,
                    p.text_secondary,
                    TextAlign::Left,
                );
                let rx_v: Vec<f32> = self.monitor.net_rx_history.iter().copied().collect();
                let tx_v: Vec<f32> = self.monitor.net_tx_history.iter().copied().collect();
                let max_v = rx_v.iter().chain(tx_v.iter()).copied().fold(64.0f32, f32::max);
                c.draw_area_chart(
                    Rect::new(right.x, right.y + 56, right.w, 200),
                    &rx_v,
                    Some((&tx_v, p.accent)),
                    max_v,
                    p.net_color,
                    p,
                    Some(&format!("{max_v:.0} KB/s")),
                    true,
                );

                let mut ny = right.y + 272;
                for net in &self.monitor.net_items {
                    if ny + 52 > right.bottom() {
                        break;
                    }
                    let nr = Rect::new(right.x, ny, right.w, 48);
                    c.card(nr, 9.0, p.bg_card, p.border_subtle);
                    c.draw_text(Rect::new(nr.x + 14, nr.y, nr.w - 290, nr.h), &net.name, FontKind::Semi13, p.text_primary, TextAlign::Left);
                    c.draw_text(
                        Rect::new(nr.right() - 290, nr.y, 276, nr.h),
                        &format!(
                            "↓ {} ({})  ·  ↑ {} ({})",
                            format_rate(net.rx_bps, ru),
                            format_bytes(net.total_rx, ru),
                            format_rate(net.tx_bps, ru),
                            format_bytes(net.total_tx, ru)
                        ),
                        FontKind::Mono12,
                        p.text_secondary,
                        TextAlign::Right,
                    );
                    ny += 56;
                }
            }
            PerfSection::Gpu => {
                let primary_name = self
                    .monitor
                    .gpus
                    .first()
                    .map(|g| g.name.as_str())
                    .unwrap_or_else(|| self.lang.pick("Видеоадаптер", "Display adapter"));
                c.draw_text(
                    Rect::new(right.x, right.y, right.w, 26),
                    self.lang.pick("Графический процессор (GPU)", "Graphics Processor (GPU)"),
                    FontKind::Bold18,
                    p.text_primary,
                    TextAlign::Left,
                );
                c.draw_text(
                    Rect::new(right.x, right.y + 28, right.w, 18),
                    primary_name,
                    FontKind::Regular12,
                    p.text_secondary,
                    TextAlign::Left,
                );

                let chart_y = right.y + 56;
                let chart_h = 240;
                c.draw_area_chart(
                    Rect::new(right.x, chart_y, right.w, chart_h),
                    &gpu_vals,
                    None,
                    100.0,
                    p.gpu_color,
                    p,
                    Some("100% · 60s"),
                    true,
                );

                let total_vram: u64 = self.monitor.gpus.iter().map(|g| g.vram_bytes).sum();
                let vram_str = if total_vram > 0 {
                    format!(
                        "{} / {}",
                        format_bytes(self.monitor.gpu_dedicated_used, ru),
                        format_bytes(total_vram, ru)
                    )
                } else {
                    format_bytes(self.monitor.gpu_dedicated_used, ru)
                };
                let drv_str = self
                    .monitor
                    .gpus
                    .first()
                    .map(|g| g.driver_version.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("—")
                    .to_string();

                let metrics = [
                    (
                        self.lang.pick("Использование GPU", "GPU utilization"),
                        format!("{:.1}%", self.monitor.gpu_percent),
                    ),
                    (
                        self.lang.pick("Выделенная память", "Dedicated GPU memory"),
                        vram_str,
                    ),
                    (
                        self.lang.pick("Общая память GPU", "Shared GPU memory"),
                        format_bytes(self.monitor.gpu_shared_used, ru),
                    ),
                    (
                        self.lang.pick("Версия драйвера", "Driver version"),
                        drv_str,
                    ),
                ];
                let mut gy = chart_y + chart_h + 16;
                draw_metric_cards(c, Rect::new(right.x, gy, right.w, 80), &metrics, p);
                gy += 84;

                if self.monitor.gpus.len() > 1 {
                    for (i, gpu) in self.monitor.gpus.iter().enumerate() {
                        if gy + 44 > right.bottom() {
                            break;
                        }
                        let gr = Rect::new(right.x, gy, right.w, 38);
                        c.card(gr, 8.0, p.bg_card, p.border_subtle);
                        let vram = if gpu.vram_bytes > 0 {
                            format_bytes(gpu.vram_bytes, ru)
                        } else {
                            self.lang.pick("Общая", "Shared").into()
                        };
                        c.draw_text(
                            Rect::new(gr.x + 12, gr.y, gr.w - 24, gr.h),
                            &format!("GPU {i} — {}  ({vram})", gpu.name),
                            FontKind::Regular12,
                            p.text_secondary,
                            TextAlign::Left,
                        );
                        gy += 44;
                    }
                }
            }
        }
    }

    fn render_app_history_tab(&mut self, c: &mut Canvas, area: Rect, p: &Palette) {
        let ru = self.lang == Lang::Ru;
        c.draw_text(
            Rect::new(area.x, area.y, area.w - 170, 30),
            self.lang.pick(
                "Суммарное потребление ресурсов приложениями с момента запуска RustMgr.",
                "Cumulative resource usage recorded during this RustMgr session.",
            ),
            FontKind::Regular12,
            p.text_secondary,
            TextAlign::Left,
        );
        self.draw_button(
            c,
            Rect::new(area.right() - 160, area.y, 160, 30),
            self.lang.pick("Сбросить журнал", "Clear history"),
            false,
            false,
            p,
            HitAction::ClearAppHistory,
        );

        let query = self.search_query.trim().to_ascii_lowercase();
        let mut items: Vec<_> = self
            .monitor
            .app_history
            .values()
            .filter(|it| query.is_empty() || it.name.to_ascii_lowercase().contains(&query))
            .cloned()
            .collect();
        items.sort_by(|a, b| {
            b.cpu_seconds
                .partial_cmp(&a.cpu_seconds)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.peak_memory_bytes.cmp(&a.peak_memory_bytes))
        });

        let table_r = Rect::new(area.x, area.y + 40, area.w, (area.h - 40).max(150));
        c.card(table_r, 10.0, p.bg_card, p.border);
        let hdr_h = 32;
        let row_h = 28;
        let cw_cpu = 120;
        let cw_mem = 130;
        let cw_dsk = 130;
        let cw_inst = 90;
        let cw_name = (table_r.w - 16 - cw_cpu - cw_mem - cw_dsk - cw_inst).max(160);

        let headers = [
            (self.lang.pick("Приложение", "Application"), cw_name, TextAlign::Left),
            (self.lang.pick("Время ЦП", "CPU time"), cw_cpu, TextAlign::Right),
            (self.lang.pick("Пик памяти", "Peak memory"), cw_mem, TextAlign::Right),
            (self.lang.pick("Диск (всего)", "Total disk"), cw_dsk, TextAlign::Right),
            (self.lang.pick("Активно", "Active"), cw_inst, TextAlign::Right),
        ];
        let mut hx = table_r.x + 8;
        for (lbl, cw, al) in headers {
            c.draw_text(Rect::new(hx + 6, table_r.y + 2, cw - 12, hdr_h), lbl, FontKind::Semi12, p.text_secondary, al);
            hx += cw;
        }
        c.fill_rect(Rect::new(table_r.x + 1, table_r.y + hdr_h + 2, table_r.w - 2, 1), p.border_subtle);

        let body_r = Rect::new(table_r.x + 2, table_r.y + hdr_h + 4, table_r.w - 4, (table_r.h - hdr_h - 8).max(40));
        let total_h = (items.len() as i32) * row_h;
        self.max_scroll_y = (total_h - body_r.h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll_y);

        c.set_clip(body_r);
        let first = (self.scroll_y / row_h).max(0) as usize;
        let end = (first + (body_r.h / row_h + 2) as usize).min(items.len());
        for i in first..end {
            let it = &items[i];
            let ry = body_r.y + i as i32 * row_h - self.scroll_y;
            if i % 2 == 1 {
                c.fill_rect(Rect::new(body_r.x + 4, ry, body_r.w - 14, row_h), p.bg_row_alt);
            }
            let mut rx = table_r.x + 8;
            c.draw_text(Rect::new(rx + 6, ry, cw_name - 12, row_h), &it.name, FontKind::Regular13, p.text_primary, TextAlign::Left);
            rx += cw_name;
            c.draw_text(Rect::new(rx + 6, ry, cw_cpu - 12, row_h), &format!("{:.1} s", it.cpu_seconds), FontKind::Mono12, p.text_primary, TextAlign::Right);
            rx += cw_cpu;
            c.draw_text(Rect::new(rx + 6, ry, cw_mem - 12, row_h), &format_bytes(it.peak_memory_bytes, ru), FontKind::Mono12, p.text_primary, TextAlign::Right);
            rx += cw_mem;
            c.draw_text(Rect::new(rx + 6, ry, cw_dsk - 12, row_h), &format_bytes(it.total_disk_bytes, ru), FontKind::Mono12, p.text_secondary, TextAlign::Right);
            rx += cw_dsk;
            c.draw_text(
                Rect::new(rx + 6, ry, cw_inst - 12, row_h),
                &format!("{}", it.active_instances),
                FontKind::Mono12,
                if it.active_instances > 0 { p.success } else { p.text_muted },
                TextAlign::Right,
            );
        }
        c.reset_clip();
        draw_scrollbar(c, body_r, self.scroll_y, self.max_scroll_y, total_h, p);
    }

    fn render_startup_tab(&mut self, c: &mut Canvas, area: Rect, p: &Palette) {
        c.draw_text(
            Rect::new(area.x, area.y, area.w - 120, 30),
            &format!("{}: {}", self.lang.pick("Элементов автозагрузки", "Startup entries"), self.monitor.startup_items.len()),
            FontKind::Regular12,
            p.text_secondary,
            TextAlign::Left,
        );
        self.draw_button(
            c,
            Rect::new(area.right() - 110, area.y, 110, 30),
            self.lang.pick("Обновить", "Refresh"),
            false,
            false,
            p,
            HitAction::RefreshStartup,
        );

        let query = self.search_query.trim().to_ascii_lowercase();
        let items: Vec<_> = self
            .monitor
            .startup_items
            .iter()
            .filter(|it| query.is_empty() || it.name.to_ascii_lowercase().contains(&query) || it.command.to_ascii_lowercase().contains(&query))
            .cloned()
            .collect();

        let table_r = Rect::new(area.x, area.y + 40, area.w, (area.h - 40).max(150));
        c.card(table_r, 10.0, p.bg_card, p.border);
        let hdr_h = 32;
        let row_h = 34;
        let cw_name = 190;
        let cw_scope = 110;
        let cw_st = 105;
        let cw_act = 110;
        let cw_cmd = (table_r.w - 16 - cw_name - cw_scope - cw_st - cw_act).max(160);

        let mut hx = table_r.x + 8;
        for (lbl, cw) in [
            (self.lang.pick("Имя", "Name"), cw_name),
            (self.lang.pick("Область", "Scope"), cw_scope),
            (self.lang.pick("Состояние", "Status"), cw_st),
            (self.lang.pick("Команда запуска", "Command"), cw_cmd),
            (self.lang.pick("Действие", "Action"), cw_act),
        ] {
            c.draw_text(Rect::new(hx + 6, table_r.y + 2, cw - 12, hdr_h), lbl, FontKind::Semi12, p.text_secondary, TextAlign::Left);
            hx += cw;
        }
        c.fill_rect(Rect::new(table_r.x + 1, table_r.y + hdr_h + 2, table_r.w - 2, 1), p.border_subtle);

        let body_r = Rect::new(table_r.x + 2, table_r.y + hdr_h + 4, table_r.w - 4, (table_r.h - hdr_h - 8).max(40));
        let total_h = (items.len() as i32) * row_h;
        self.max_scroll_y = (total_h - body_r.h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll_y);

        c.set_clip(body_r);
        let first = (self.scroll_y / row_h).max(0) as usize;
        let end = (first + (body_r.h / row_h + 2) as usize).min(items.len());
        for i in first..end {
            let it = items[i].clone();
            let ry = body_r.y + i as i32 * row_h - self.scroll_y;
            if i % 2 == 1 {
                c.fill_rect(Rect::new(body_r.x + 4, ry, body_r.w - 14, row_h), p.bg_row_alt);
            }
            let mut rx = table_r.x + 8;
            c.draw_text(Rect::new(rx + 6, ry, cw_name - 12, row_h), &it.name, FontKind::Semi12, p.text_primary, TextAlign::Left);
            rx += cw_name;
            let sc = match it.scope {
                StartupScope::CurrentUser => self.lang.pick("Пользователь", "User"),
                StartupScope::LocalMachine => self.lang.pick("Система", "System"),
            };
            c.draw_text(Rect::new(rx + 6, ry, cw_scope - 12, row_h), sc, FontKind::Regular12, p.text_secondary, TextAlign::Left);
            rx += cw_scope;
            let (st_txt, st_col) = if it.enabled {
                (self.lang.pick("Включено", "Enabled"), p.success)
            } else {
                (self.lang.pick("Отключено", "Disabled"), p.text_muted)
            };
            c.draw_text(Rect::new(rx + 6, ry, cw_st - 12, row_h), st_txt, FontKind::Semi12, st_col, TextAlign::Left);
            rx += cw_st;
            c.draw_text(Rect::new(rx + 6, ry, cw_cmd - 12, row_h), &it.command, FontKind::Regular11, p.text_muted, TextAlign::Left);
            rx += cw_cmd;

            let btn_r = Rect::new(rx + 6, ry + 4, cw_act - 16, row_h - 8);
            let btn_lbl = if it.enabled {
                self.lang.pick("Отключить", "Disable")
            } else {
                self.lang.pick("Включить", "Enable")
            };
            self.draw_button(c, btn_r, btn_lbl, false, false, p, HitAction::ToggleStartup(it));
        }
        c.reset_clip();
        draw_scrollbar(c, body_r, self.scroll_y, self.max_scroll_y, total_h, p);
    }

    fn render_users_tab(&mut self, c: &mut Canvas, area: Rect, p: &Palette) {
        let ru = self.lang == Lang::Ru;
        let card_h = 84;
        let gap = 10;
        let total_h = (self.monitor.user_summaries.len() as i32) * (card_h + gap);
        self.max_scroll_y = (total_h - area.h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll_y);

        c.set_clip(area);
        for (i, u) in self.monitor.user_summaries.iter().enumerate() {
            let cy = area.y + i as i32 * (card_h + gap) - self.scroll_y;
            if cy + card_h < area.y || cy > area.bottom() {
                continue;
            }
            let ur = Rect::new(area.x, cy, area.w - 12, card_h);
            c.card(ur, 10.0, p.bg_card, p.border);
            c.draw_text(Rect::new(ur.x + 16, ur.y + 12, 260, 24), &u.name, FontKind::Bold15, p.text_primary, TextAlign::Left);
            c.draw_text(
                Rect::new(ur.x + 280, ur.y + 14, 180, 20),
                &format!("{} {}", u.process_count, self.lang.pick("процессов", "processes")),
                FontKind::Regular12,
                p.text_secondary,
                TextAlign::Left,
            );
            c.draw_text(
                Rect::new(ur.right() - 320, ur.y + 12, 304, 24),
                &format!(
                    "{}: {:.1}%   ·   {}: {}",
                    self.lang.pick("ЦП", "CPU"),
                    u.cpu_percent,
                    self.lang.pick("Память", "Memory"),
                    format_bytes(u.memory_bytes, ru)
                ),
                FontKind::Semi13,
                p.accent,
                TextAlign::Right,
            );
            if !u.top_processes.is_empty() {
                c.draw_text(
                    Rect::new(ur.x + 16, ur.y + 46, ur.w - 32, 20),
                    &format!(
                        "{}: {}",
                        self.lang.pick("Основные процессы", "Top processes"),
                        u.top_processes.join(", ")
                    ),
                    FontKind::Regular12,
                    p.text_muted,
                    TextAlign::Left,
                );
            }
        }
        c.reset_clip();
        draw_scrollbar(c, area, self.scroll_y, self.max_scroll_y, total_h, p);
    }

    fn render_details_tab(&mut self, c: &mut Canvas, area: Rect, p: &Palette) {
        let ru = self.lang == Lang::Ru;
        let query = self.search_query.trim().to_ascii_lowercase();
        let mut indices: Vec<usize> = self
            .monitor
            .processes
            .iter()
            .enumerate()
            .filter(|(_, pr)| {
                query.is_empty()
                    || pr.name.to_ascii_lowercase().contains(&query)
                    || pr.pid.to_string().contains(&query)
                    || pr.exe_path.to_ascii_lowercase().contains(&query)
            })
            .map(|(i, _)| i)
            .collect();
        indices.sort_by(|&a, &b| self.monitor.processes[a].pid.cmp(&self.monitor.processes[b].pid));

        c.card(area, 10.0, p.bg_card, p.border);
        let hdr_h = 32;
        let row_h = 28;
        let cw_img = 180;
        let cw_pid = 70;
        let cw_prio = 126;
        let cw_cpu = 74;
        let cw_mem = 104;
        let cw_path = (area.w - 16 - cw_img - cw_pid - cw_prio - cw_cpu - cw_mem).max(160);

        let mut hx = area.x + 8;
        for (lbl, cw, al) in [
            (self.lang.pick("Образ", "Image"), cw_img, TextAlign::Left),
            ("PID", cw_pid, TextAlign::Right),
            (self.lang.pick("Приоритет", "Priority"), cw_prio, TextAlign::Left),
            (self.lang.pick("ЦП", "CPU"), cw_cpu, TextAlign::Right),
            (self.lang.pick("Память", "Working set"), cw_mem, TextAlign::Right),
            (self.lang.pick("Путь к исполняемому файлу", "Executable path"), cw_path, TextAlign::Left),
        ] {
            c.draw_text(Rect::new(hx + 6, area.y + 2, cw - 12, hdr_h), lbl, FontKind::Semi12, p.text_secondary, al);
            hx += cw;
        }
        c.fill_rect(Rect::new(area.x + 1, area.y + hdr_h + 2, area.w - 2, 1), p.border_subtle);

        let body_r = Rect::new(area.x + 2, area.y + hdr_h + 4, area.w - 4, (area.h - hdr_h - 8).max(40));
        let total_h = (indices.len() as i32) * row_h;
        self.max_scroll_y = (total_h - body_r.h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll_y);

        c.set_clip(body_r);
        let first = (self.scroll_y / row_h).max(0) as usize;
        let end = (first + (body_r.h / row_h + 2) as usize).min(indices.len());
        for i in first..end {
            let pr = self.monitor.processes[indices[i]].clone();
            let ry = body_r.y + i as i32 * row_h - self.scroll_y;
            let row_rect = Rect::new(body_r.x + 4, ry, body_r.w - 14, row_h);
            let is_sel = self.selected_pid == Some(pr.pid);
            if is_sel {
                c.fill_rounded_rect(row_rect, 5.0, p.bg_selected);
            } else if i % 2 == 1 {
                c.fill_rect(row_rect, p.bg_row_alt);
            }

            let mut rx = area.x + 8;
            c.draw_text(Rect::new(rx + 6, ry, cw_img - 12, row_h), &pr.name, FontKind::Regular12, p.text_primary, TextAlign::Left);
            rx += cw_img;
            c.draw_text(Rect::new(rx + 6, ry, cw_pid - 12, row_h), &format!("{}", pr.pid), FontKind::Mono12, p.text_secondary, TextAlign::Right);
            rx += cw_pid;
            c.draw_text(Rect::new(rx + 6, ry, cw_prio - 12, row_h), pr.priority.label(ru), FontKind::Regular12, p.text_secondary, TextAlign::Left);
            rx += cw_prio;
            c.draw_text(Rect::new(rx + 6, ry, cw_cpu - 12, row_h), &format!("{:.1}%", pr.cpu_percent), FontKind::Mono12, p.text_primary, TextAlign::Right);
            rx += cw_cpu;
            c.draw_text(Rect::new(rx + 6, ry, cw_mem - 12, row_h), &format_bytes(pr.memory_bytes, ru), FontKind::Mono12, p.text_primary, TextAlign::Right);
            rx += cw_mem;
            c.draw_text(
                Rect::new(rx + 6, ry, cw_path - 12, row_h),
                if pr.exe_path.is_empty() { "—" } else { &pr.exe_path },
                FontKind::Regular11,
                p.text_muted,
                TextAlign::Left,
            );

            self.add_proc_hit(row_rect.intersect(body_r), pr.pid, pr.exe_path);
        }
        c.reset_clip();
        draw_scrollbar(c, body_r, self.scroll_y, self.max_scroll_y, total_h, p);
    }

    fn render_services_tab(&mut self, c: &mut Canvas, area: Rect, p: &Palette) {
        let mut fx = area.x;
        let segs = [
            (ServiceFilter::All, self.lang.pick("Все службы", "All"), 96),
            (ServiceFilter::Running, self.lang.pick("Выполняется", "Running"), 108),
            (ServiceFilter::Stopped, self.lang.pick("Остановлено", "Stopped"), 108),
        ];
        let seg_total_w: i32 = segs.iter().map(|(_, _, w)| *w).sum::<i32>() + 6;
        c.card(Rect::new(fx, area.y, seg_total_w, 30), 7.0, p.bg_sidebar, p.border_subtle);
        fx += 3;
        for (f, lbl, bw) in segs {
            self.draw_segment_button(c, Rect::new(fx, area.y + 3, bw, 24), lbl, self.service_filter == f, p, HitAction::SetServiceFilter(f));
            fx += bw;
        }

        let mut ax = area.right();
        self.draw_button(
            c,
            Rect::new(ax - 110, area.y, 110, 30),
            self.lang.pick("Обновить", "Refresh"),
            false,
            false,
            p,
            HitAction::RefreshServices,
        );
        ax -= 118;

        if let Some(sel) = self.selected_service.clone() {
            let running = self
                .monitor
                .services
                .iter()
                .find(|s| s.name == sel)
                .is_some_and(|s| s.state == ServiceState::Running);
            let lbl = if running {
                self.lang.pick("Остановить", "Stop")
            } else {
                self.lang.pick("Запустить", "Start")
            };
            self.draw_button(
                c,
                Rect::new(ax - 116, area.y, 116, 30),
                lbl,
                !running,
                running,
                p,
                HitAction::ControlService(sel, !running),
            );
        }

        let query = self.search_query.trim().to_ascii_lowercase();
        let rows: Vec<usize> = self
            .monitor
            .services
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                let ok = match self.service_filter {
                    ServiceFilter::All => true,
                    ServiceFilter::Running => s.state == ServiceState::Running,
                    ServiceFilter::Stopped => s.state == ServiceState::Stopped,
                };
                ok && (query.is_empty()
                    || s.name.to_ascii_lowercase().contains(&query)
                    || s.display_name.to_ascii_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect();

        let table_r = Rect::new(area.x, area.y + 40, area.w, (area.h - 40).max(150));
        c.card(table_r, 10.0, p.bg_card, p.border);
        let hdr_h = 32;
        let row_h = 28;
        let cw_name = 195;
        let cw_pid = 72;
        let cw_st = 115;
        let cw_desc = (table_r.w - 16 - cw_name - cw_pid - cw_st).max(180);

        let mut hx = table_r.x + 8;
        for (lbl, cw, al) in [
            (self.lang.pick("Имя службы", "Service name"), cw_name, TextAlign::Left),
            ("PID", cw_pid, TextAlign::Right),
            (self.lang.pick("Состояние", "Status"), cw_st, TextAlign::Left),
            (self.lang.pick("Описание", "Description"), cw_desc, TextAlign::Left),
        ] {
            c.draw_text(Rect::new(hx + 6, table_r.y + 2, cw - 12, hdr_h), lbl, FontKind::Semi12, p.text_secondary, al);
            hx += cw;
        }
        c.fill_rect(Rect::new(table_r.x + 1, table_r.y + hdr_h + 2, table_r.w - 2, 1), p.border_subtle);

        let body_r = Rect::new(table_r.x + 2, table_r.y + hdr_h + 4, table_r.w - 4, (table_r.h - hdr_h - 8).max(40));
        let total_h = (rows.len() as i32) * row_h;
        self.max_scroll_y = (total_h - body_r.h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, self.max_scroll_y);

        c.set_clip(body_r);
        let first = (self.scroll_y / row_h).max(0) as usize;
        let end = (first + (body_r.h / row_h + 2) as usize).min(rows.len());
        for i in first..end {
            let s = self.monitor.services[rows[i]].clone();
            let ry = body_r.y + i as i32 * row_h - self.scroll_y;
            let row_rect = Rect::new(body_r.x + 4, ry, body_r.w - 14, row_h);
            let is_sel = self.selected_service.as_deref() == Some(s.name.as_str());
            if is_sel {
                c.fill_rounded_rect(row_rect, 5.0, p.bg_selected);
            } else if i % 2 == 1 {
                c.fill_rect(row_rect, p.bg_row_alt);
            }

            let mut rx = table_r.x + 8;
            c.draw_text(Rect::new(rx + 6, ry, cw_name - 12, row_h), &s.name, FontKind::Regular12, p.text_primary, TextAlign::Left);
            rx += cw_name;
            let pid_s = if s.pid > 0 { format!("{}", s.pid) } else { "—".into() };
            c.draw_text(Rect::new(rx + 6, ry, cw_pid - 12, row_h), &pid_s, FontKind::Mono12, p.text_secondary, TextAlign::Right);
            rx += cw_pid;
            let (st_txt, st_col) = match s.state {
                ServiceState::Running => (self.lang.pick("Выполняется", "Running"), p.success),
                ServiceState::Stopped => (self.lang.pick("Остановлена", "Stopped"), p.text_muted),
                ServiceState::Paused => (self.lang.pick("Пауза", "Paused"), p.warning),
                ServiceState::Pending => (self.lang.pick("Ожидание", "Pending"), p.accent),
            };
            c.draw_text(Rect::new(rx + 6, ry, cw_st - 12, row_h), st_txt, FontKind::Semi12, st_col, TextAlign::Left);
            rx += cw_st;
            c.draw_text(Rect::new(rx + 6, ry, cw_desc - 12, row_h), &s.display_name, FontKind::Regular12, p.text_secondary, TextAlign::Left);

            self.add_hit(row_rect.intersect(body_r), HitAction::SelectService(s.name));
        }
        c.reset_clip();
        draw_scrollbar(c, body_r, self.scroll_y, self.max_scroll_y, total_h, p);
    }

    fn render_settings_tab(&mut self, c: &mut Canvas, area: Rect, p: &Palette) {
        // Hero Card: Replace Taskmgr via IFEO
        let hero = Rect::new(area.x, area.y, area.w, 250);
        c.card(hero, 12.0, p.bg_card, p.accent);

        c.draw_text(
            Rect::new(hero.x + 20, hero.y + 16, hero.w - 40, 26),
            self.lang.pick(
                "Запуск RustMgr вместо стандартного Диспетчера задач (Taskmgr)",
                "Launch RustMgr Instead of Windows Task Manager",
            ),
            FontKind::Bold18,
            p.text_primary,
            TextAlign::Left,
        );
        c.draw_text_wrap(
            Rect::new(hero.x + 20, hero.y + 48, hero.w - 40, 68),
            self.lang.pick(
                "При включении Windows будет автоматически открывать RustMgr по нажатию Ctrl+Shift+Esc, из меню Win+X и панели задач. Настройка выполняется через стандартный раздел Image File Execution Options (taskmgr.exe) и полностью обратима в один клик.",
                "When enabled, Windows automatically opens RustMgr whenever you press Ctrl+Shift+Esc, use Win+X, or launch Task Manager from the taskbar. Configured cleanly via Image File Execution Options (taskmgr.exe) and 100% reversible.",
            ),
            FontKind::Regular13,
            p.text_secondary,
        );

        let (dot_col, status_txt) = match &self.ifeo_status {
            IfeoStatus::ActiveThisApp(path) => (
                p.success,
                format!(
                    "{}: {path}",
                    self.lang.pick("Активно — RustMgr заменяет taskmgr.exe", "Active — RustMgr replaces taskmgr.exe")
                ),
            ),
            IfeoStatus::ActiveOther(other) => (
                p.warning,
                format!("{}: {other}", self.lang.pick("Установлена другая замена", "Other replacement active")),
            ),
            IfeoStatus::DefaultTaskmgr => (
                p.text_muted,
                self.lang
                    .pick("Сейчас используется стандартный Windows Taskmgr.exe", "Currently using standard Windows Taskmgr.exe")
                    .to_string(),
            ),
            IfeoStatus::Error(e) => (p.danger, e.clone()),
        };

        let status_box = Rect::new(hero.x + 20, hero.y + 124, hero.w - 40, 40);
        c.card(status_box, 8.0, p.chart_bg, dot_col);
        c.fill_circle(status_box.x as f32 + 18.0, status_box.y as f32 + 20.0, 5.0, dot_col);
        c.draw_text(
            Rect::new(status_box.x + 32, status_box.y, status_box.w - 44, status_box.h),
            &status_txt,
            FontKind::Semi13,
            p.text_primary,
            TextAlign::Left,
        );

        let btn_y = hero.y + 184;
        self.draw_button(
            c,
            Rect::new(hero.x + 20, btn_y, 246, 38),
            self.lang.pick("Установить вместо Taskmgr", "Set as Default Task Manager"),
            true,
            false,
            p,
            HitAction::InstallIfeo,
        );
        self.draw_button(
            c,
            Rect::new(hero.x + 278, btn_y, 294, 38),
            self.lang.pick("Восстановить стандартный Taskmgr", "Restore Default Taskmgr"),
            false,
            false,
            p,
            HitAction::RestoreIfeo,
        );
        self.draw_button(
            c,
            Rect::new(hero.x + 584, btn_y, 160, 38),
            self.lang.pick("Проверить статус", "Check status"),
            false,
            false,
            p,
            HitAction::RefreshIfeo,
        );

        // App Preferences Card
        let prefs = Rect::new(area.x, hero.bottom() + 16, area.w, 232);
        c.card(prefs, 12.0, p.bg_card, p.border);
        c.draw_text(
            Rect::new(prefs.x + 20, prefs.y + 16, prefs.w - 40, 24),
            self.lang.pick("Параметры RustMgr", "RustMgr Preferences"),
            FontKind::Bold15,
            p.text_primary,
            TextAlign::Left,
        );

        // Always on top toggle
        let aot_r = Rect::new(prefs.x + 20, prefs.y + 54, 240, 32);
        self.draw_button(
            c,
            aot_r,
            &format!(
                "{}: {}",
                self.lang.pick("Поверх всех окон", "Always on top"),
                if self.always_on_top {
                    self.lang.pick("Вкл", "On")
                } else {
                    self.lang.pick("Выкл", "Off")
                }
            ),
            self.always_on_top,
            false,
            p,
            HitAction::ToggleAlwaysOnTop,
        );

        // Theme row
        c.draw_text(
            Rect::new(prefs.x + 20, prefs.y + 102, 160, 30),
            self.lang.pick("Тема оформления:", "Interface theme:"),
            FontKind::Regular13,
            p.text_secondary,
            TextAlign::Left,
        );
        self.draw_button(
            c,
            Rect::new(prefs.x + 190, prefs.y + 102, 110, 30),
            self.lang.pick("Тёмная", "Dark"),
            self.theme == AppTheme::Dark,
            false,
            p,
            HitAction::SetTheme(AppTheme::Dark),
        );
        self.draw_button(
            c,
            Rect::new(prefs.x + 308, prefs.y + 102, 110, 30),
            self.lang.pick("Светлая", "Light"),
            self.theme == AppTheme::Light,
            false,
            p,
            HitAction::SetTheme(AppTheme::Light),
        );

        // Language row
        c.draw_text(
            Rect::new(prefs.x + 20, prefs.y + 144, 160, 30),
            self.lang.pick("Язык по умолчанию:", "Default language:"),
            FontKind::Regular13,
            p.text_secondary,
            TextAlign::Left,
        );
        self.draw_button(
            c,
            Rect::new(prefs.x + 190, prefs.y + 144, 110, 30),
            "Русский",
            self.lang == Lang::Ru,
            false,
            p,
            HitAction::SetLang(Lang::Ru),
        );
        self.draw_button(
            c,
            Rect::new(prefs.x + 308, prefs.y + 144, 110, 30),
            "English",
            self.lang == Lang::En,
            false,
            p,
            HitAction::SetLang(Lang::En),
        );
        c.draw_text(
            Rect::new(prefs.x + 430, prefs.y + 144, (prefs.w - 446).max(80), 30),
            self.lang.pick("Сохраняется автоматически", "Saved automatically"),
            FontKind::Regular12,
            p.text_muted,
            TextAlign::Left,
        );

        // Refresh speed row
        c.draw_text(
            Rect::new(prefs.x + 20, prefs.y + 186, 160, 30),
            self.lang.pick("Скорость обновления:", "Update speed:"),
            FontKind::Regular13,
            p.text_secondary,
            TextAlign::Left,
        );
        let speeds = [
            (RefreshSpeed::High, self.lang.pick("Высокая (0.5 с)", "High (0.5 s)"), 142),
            (RefreshSpeed::Normal, self.lang.pick("Обычная (1.0 с)", "Normal (1.0 s)"), 138),
            (RefreshSpeed::Low, self.lang.pick("Низкая (4.0 с)", "Low (4.0 s)"), 128),
            (RefreshSpeed::Paused, self.lang.pick("Пауза", "Paused"), 90),
        ];
        let mut sx = prefs.x + 190;
        for (sp, lbl, bw) in speeds {
            self.draw_button(c, Rect::new(sx, prefs.y + 186, bw, 30), lbl, self.refresh_speed == sp, false, p, HitAction::SetRefreshSpeed(sp));
            sx += bw + 8;
        }
    }

    fn render_run_modal(&mut self, c: &mut Canvas, full: Rect, p: &Palette) {
        c.fill_rect(full, Color::rgba(0, 0, 0, 145));
        let mw = 460;
        let mh = 216;
        let mr = Rect::new((full.w - mw) / 2, (full.h - mh) / 2, mw, mh);
        c.card(mr, 12.0, p.bg_card, p.border);

        c.draw_text(
            Rect::new(mr.x + 20, mr.y + 16, mr.w - 40, 24),
            self.lang.pick("Создать новую задачу", "Create new task"),
            FontKind::Bold15,
            p.text_primary,
            TextAlign::Left,
        );
        c.draw_text(
            Rect::new(mr.x + 20, mr.y + 46, mr.w - 40, 20),
            self.lang.pick("Введите имя программы (например: cmd, notepad, powershell):", "Type a program name (e.g. cmd, notepad, powershell):"),
            FontKind::Regular12,
            p.text_secondary,
            TextAlign::Left,
        );

        let inp = Rect::new(mr.x + 20, mr.y + 74, mr.w - 40, 34);
        c.card(inp, 8.0, p.input_bg, p.accent);
        let disp = format!("{}|", self.run_cmd_input);
        c.draw_text(Rect::new(inp.x + 10, inp.y, inp.w - 20, inp.h), &disp, FontKind::Mono13, p.text_primary, TextAlign::Left);
        self.add_hit(inp, HitAction::FocusRunInput);

        let chk = Rect::new(mr.x + 20, mr.y + 118, mr.w - 40, 28);
        let box_r = Rect::new(chk.x, chk.y + 5, 18, 18);
        c.card(box_r, 4.0, if self.run_as_admin { p.accent } else { p.input_bg }, p.border);
        if self.run_as_admin {
            c.draw_text(box_r, "✓", FontKind::Semi12, p.white, TextAlign::Center);
        }
        c.draw_text(
            Rect::new(chk.x + 26, chk.y, chk.w - 26, chk.h),
            self.lang.pick("Создать задачу с правами администратора", "Create task with administrative privileges"),
            FontKind::Regular12,
            p.text_secondary,
            TextAlign::Left,
        );
        self.add_hit(chk, HitAction::ToggleRunAdmin);

        self.draw_button(
            c,
            Rect::new(mr.right() - 122, mr.bottom() - 48, 102, 34),
            self.lang.pick("Запустить", "Run"),
            true,
            false,
            p,
            HitAction::SubmitRunModal,
        );
        self.draw_button(
            c,
            Rect::new(mr.right() - 232, mr.bottom() - 48, 100, 34),
            self.lang.pick("Отмена", "Cancel"),
            false,
            false,
            p,
            HitAction::CloseRunModal,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        &mut self,
        c: &mut Canvas,
        r: Rect,
        label: &str,
        primary: bool,
        danger: bool,
        p: &Palette,
        action: HitAction,
    ) {
        let hov = r.contains(self.mouse_x, self.mouse_y);
        let (fill, border, txt_col) = if primary {
            (if hov { p.accent_hover } else { p.accent }, p.accent, p.white)
        } else if danger {
            (if hov { p.danger } else { p.danger_soft }, p.danger, if hov { p.white } else { p.text_primary })
        } else {
            (
                if hov { p.bg_card_hover } else { p.bg_card },
                if hov { p.accent } else { p.border },
                p.text_primary,
            )
        };
        c.card(r, 7.0, fill, border);
        c.draw_text(r.inset(6, 0), label, FontKind::Semi12, txt_col, TextAlign::Center);
        self.add_hit(r, action);
    }

    fn draw_segment_button(
        &mut self,
        c: &mut Canvas,
        r: Rect,
        label: &str,
        active: bool,
        p: &Palette,
        action: HitAction,
    ) {
        let hov = r.contains(self.mouse_x, self.mouse_y);
        if active {
            c.card(r, 5.0, p.bg_card, p.border);
        } else if hov {
            c.fill_rounded_rect(r, 5.0, p.bg_card_hover);
        }
        c.draw_text(
            r.inset(6, 0),
            label,
            if active { FontKind::Semi12 } else { FontKind::Regular12 },
            if active { p.text_primary } else { p.text_secondary },
            TextAlign::Center,
        );
        self.add_hit(r, action);
    }
}

fn draw_mini_bar(c: &mut Canvas, r: Rect, label: &str, pct: f32, col: Color, p: &Palette) {
    c.draw_text(Rect::new(r.x, r.y, r.w / 2, 14), label, FontKind::Regular11, p.text_secondary, TextAlign::Left);
    c.draw_text(
        Rect::new(r.x + r.w / 2, r.y, r.w / 2, 14),
        &format!("{pct:.0}%"),
        FontKind::Mono12,
        p.text_primary,
        TextAlign::Right,
    );
    draw_progress_strip(c, Rect::new(r.x, r.y + 17, r.w, 6), pct, col, p);
}

fn draw_progress_strip(c: &mut Canvas, r: Rect, pct: f32, col: Color, p: &Palette) {
    c.fill_rounded_rect(r, 3.0, p.chart_bg);
    let fw = ((pct / 100.0).clamp(0.0, 1.0) * r.w as f32) as i32;
    if fw > 1 {
        c.fill_rounded_rect(Rect::new(r.x, r.y, fw, r.h), 3.0, col);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_kpi_card(
    c: &mut Canvas,
    r: Rect,
    title: &str,
    big: &str,
    sub: &str,
    samples: &[f32],
    max_val: f32,
    col: Color,
    p: &Palette,
) {
    c.card(r, 8.0, p.bg_card, p.border_subtle);
    c.draw_text(Rect::new(r.x + 12, r.y + 7, r.w - 92, 15), title, FontKind::Regular11, p.text_secondary, TextAlign::Left);
    c.draw_text(Rect::new(r.x + 12, r.y + 23, r.w - 92, 24), big, FontKind::Bold18, p.text_primary, TextAlign::Left);
    c.draw_text(Rect::new(r.x + 12, r.y + 47, r.w - 24, 16), sub, FontKind::Regular11, p.text_muted, TextAlign::Left);
    c.draw_sparkline(
        Rect::new(r.right() - 80, r.y + 10, 68, 34),
        samples,
        max_val,
        col,
        p,
    );
}

fn draw_metric_cards(c: &mut Canvas, area: Rect, items: &[(&str, String)], p: &Palette) {
    let cols = 4;
    let gap = 10;
    let cw = (area.w - gap * (cols - 1)) / cols;
    let ch = 64;
    for (idx, (lbl, val)) in items.iter().enumerate() {
        let col = (idx as i32) % cols;
        let row = (idx as i32) / cols;
        let mr = Rect::new(area.x + col * (cw + gap), area.y + row * (ch + gap), cw, ch);
        c.card(mr, 8.0, p.bg_card, p.border_subtle);
        c.draw_text(Rect::new(mr.x + 12, mr.y + 10, mr.w - 24, 16), lbl, FontKind::Regular11, p.text_muted, TextAlign::Left);
        c.draw_text(Rect::new(mr.x + 12, mr.y + 30, mr.w - 24, 24), val, FontKind::Bold15, p.text_primary, TextAlign::Left);
    }
}

fn draw_scrollbar(c: &mut Canvas, body: Rect, scroll_y: i32, max_scroll: i32, total_h: i32, p: &Palette) {
    if max_scroll <= 0 || total_h <= body.h {
        return;
    }
    let track = Rect::new(body.right() - 7, body.y + 2, 5, body.h - 4);
    let thumb_h = ((body.h as f32 / total_h as f32) * track.h as f32).clamp(24.0, track.h as f32) as i32;
    let frac = scroll_y as f32 / max_scroll as f32;
    let thumb_y = track.y + ((track.h - thumb_h) as f32 * frac) as i32;
    c.fill_rounded_rect(Rect::new(track.x, thumb_y, track.w, thumb_h), 2.5, p.border);
}

fn copy_to_clipboard(hwnd: HWND, text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = wide.len() * 2;
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if !hmem.is_null() {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(hmem);
                SetClipboardData(13, hmem); // CF_UNICODETEXT = 13
            }
        }
        CloseClipboard();
    }
}
