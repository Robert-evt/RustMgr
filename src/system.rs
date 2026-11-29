use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows_sys::Win32::Security::{
    GetTokenInformation, LookupAccountSidW, TokenUser, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetFileVersionInfoSizeW, GetFileVersionInfoW,
    GetLogicalDriveStringsW, GetVolumeInformationW, VerQueryValueW,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::ProcessStatus::{
    GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION, PROCESS_MEMORY_COUNTERS,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE,
    KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_QWORD, REG_SZ,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ControlService, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW,
    StartServiceW, ENUM_SERVICE_STATUS_PROCESSW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_ENUMERATE_SERVICE, SERVICE_CONTROL_STOP, SERVICE_PAUSED, SERVICE_RUNNING,
    SERVICE_START, SERVICE_STATE_ALL, SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED, SERVICE_WIN32,
};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows_sys::Win32::System::Threading::{
    GetPriorityClass, GetProcessIoCounters, GetProcessTimes, GetSystemTimes, OpenProcess,
    OpenProcessToken, QueryFullProcessImageNameW, SetPriorityClass, TerminateProcess, IO_COUNTERS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Matches `WdcChart::UpdateChartData` (`0x14009616c`): 60-sample rolling chart history.
pub const CHART_HISTORY_LEN: usize = 60;

/// Matches `WdcProcessMonitor::UpdateProcess` (`0x1400ad798`): per-process CPU display cap.
pub const PROCESS_CPU_CAP: f32 = 99.0;

/// Matches `TmWindowProc` (`0x1400020c0`) & `WdcMonitor::SetRefreshRate` (`0x140078118`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RefreshSpeed {
    High,   // 500 ms
    Normal, // 1000 ms
    Low,    // 4000 ms
    Paused, // sentinel 501 in Taskmgr.exe
}

impl RefreshSpeed {
    pub fn interval(self) -> Option<Duration> {
        match self {
            RefreshSpeed::High => Some(Duration::from_millis(500)),
            RefreshSpeed::Normal => Some(Duration::from_millis(1000)),
            RefreshSpeed::Low => Some(Duration::from_millis(4000)),
            RefreshSpeed::Paused => None,
        }
    }
}

/// Exact Win32 priority classes from `WdcListView::SetProcessPriority` (`0x140089f7c`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProcessPriority {
    Realtime,    // 256
    High,        // 128
    AboveNormal, // 32768
    Normal,      // 32
    BelowNormal, // 16384
    Low,         // 64
    Unknown,
}

impl ProcessPriority {
    pub fn from_win32(val: u32) -> Self {
        match val {
            256 => Self::Realtime,
            128 => Self::High,
            32768 => Self::AboveNormal,
            32 => Self::Normal,
            16384 => Self::BelowNormal,
            64 => Self::Low,
            _ => Self::Unknown,
        }
    }

    pub fn to_win32(self) -> Option<u32> {
        match self {
            Self::Realtime => Some(256),
            Self::High => Some(128),
            Self::AboveNormal => Some(32768),
            Self::Normal => Some(32),
            Self::BelowNormal => Some(16384),
            Self::Low => Some(64),
            Self::Unknown => None,
        }
    }

    pub fn label(self, ru: bool) -> &'static str {
        match (self, ru) {
            (Self::Realtime, true) => "Реального времени",
            (Self::Realtime, false) => "Realtime",
            (Self::High, true) => "Высокий",
            (Self::High, false) => "High",
            (Self::AboveNormal, true) => "Выше среднего",
            (Self::AboveNormal, false) => "Above normal",
            (Self::Normal, true) => "Обычный",
            (Self::Normal, false) => "Normal",
            (Self::BelowNormal, true) => "Ниже среднего",
            (Self::BelowNormal, false) => "Below normal",
            (Self::Low, true) => "Низкий",
            (Self::Low, false) => "Low",
            (Self::Unknown, _) => "—",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProcessItem {
    pub pid: u32,
    pub parent_pid: u32,
    pub create_time_100ns: u64,
    pub name: String,
    pub display_name: String,
    pub exe_path: String,
    pub threads: u32,
    pub is_app: bool,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub memory_percent: f32,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub user: String,
    pub priority: ProcessPriority,
}

#[derive(Clone, Debug)]
pub struct AppHistoryItem {
    pub name: String,
    pub cpu_seconds: f64,
    pub peak_memory_bytes: u64,
    pub total_disk_bytes: u64,
    pub active_instances: usize,
}

#[derive(Clone, Debug)]
pub struct DiskItem {
    pub label: String,
    pub mount_point: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct NetworkItem {
    pub name: String,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub total_rx: u64,
    pub total_tx: u64,
}

#[derive(Clone, Debug)]
pub struct GpuInfo {
    pub name: String,
    pub vram_bytes: u64,
    pub driver_version: String,
}

#[derive(Clone, Debug)]
pub struct StartupItem {
    pub name: String,
    pub command: String,
    pub scope: StartupScope,
    pub enabled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StartupScope {
    CurrentUser,
    LocalMachine,
}

#[derive(Clone, Debug)]
pub struct ServiceItem {
    pub name: String,
    pub display_name: String,
    pub pid: u32,
    pub state: ServiceState,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ServiceState {
    Running,
    Stopped,
    Paused,
    Pending,
}

#[derive(Clone, Debug)]
pub struct UserSummary {
    pub name: String,
    pub process_count: usize,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub top_processes: Vec<String>,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct KernelPerfCounters {
    pub commit_total_bytes: u64,
    pub commit_limit_bytes: u64,
    pub system_cache_bytes: u64,
    pub kernel_paged_bytes: u64,
    pub kernel_nonpaged_bytes: u64,
    pub handle_count: u32,
    pub process_count: u32,
    pub thread_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SystemProcessorPerformanceInfo {
    idle_time: i64,
    kernel_time: i64,
    user_time: i64,
    dpc_time: i64,
    interrupt_time: i64,
    interrupt_count: u32,
}

#[derive(Clone, Copy)]
struct PrevProcSample {
    cpu_time_100ns: u64,
    io_read: u64,
    io_write: u64,
}

struct CachedProcStatic {
    exe_path: String,
    user: String,
    priority: ProcessPriority,
}

pub struct SystemMonitor {
    pub cpu_brand: String,
    pub cpu_logical_cores: usize,
    pub cpu_freq_mhz: u64,
    pub cpu_total_percent: f32,
    pub cpu_core_usage: Vec<f32>,

    pub total_memory: u64,
    pub used_memory: u64,
    pub available_memory: u64,
    pub memory_percent: f32,

    pub total_disk_read_bps: u64,
    pub total_disk_write_bps: u64,
    pub total_net_rx_bps: u64,
    pub total_net_tx_bps: u64,
    pub gpu_percent: f32,
    pub gpu_dedicated_used: u64,
    pub gpu_shared_used: u64,

    pub uptime_secs: u64,
    pub kernel_perf: KernelPerfCounters,

    pub processes: Vec<ProcessItem>,
    pub disk_items: Vec<DiskItem>,
    pub net_items: Vec<NetworkItem>,
    pub gpus: Vec<GpuInfo>,
    pub startup_items: Vec<StartupItem>,
    pub services: Vec<ServiceItem>,
    pub user_summaries: Vec<UserSummary>,
    pub app_history: HashMap<String, AppHistoryItem>,

    pub cpu_history: VecDeque<f32>,
    pub per_core_history: Vec<VecDeque<f32>>,
    pub mem_history: VecDeque<f32>,
    pub disk_read_history: VecDeque<f32>,  // MB/s
    pub disk_write_history: VecDeque<f32>, // MB/s
    pub net_rx_history: VecDeque<f32>,     // KB/s
    pub net_tx_history: VecDeque<f32>,     // KB/s
    pub gpu_history: VecDeque<f32>,        // %

    gpu_pdh: Option<GpuPdhMonitor>,
    prev_sys_times: Option<(u64, u64, u64)>,
    prev_core_times: Vec<(i64, i64, i64)>,
    prev_procs: HashMap<u32, PrevProcSample>,
    static_cache: HashMap<u32, CachedProcStatic>,
    display_name_cache: HashMap<String, String>,
    prev_net: HashMap<u64, (u64, u64)>,
    last_refresh: Instant,
    tick_counter: u64,
}

impl SystemMonitor {
    pub fn new() -> Self {
        let mut sys_info: SYSTEM_INFO = unsafe { std::mem::zeroed() };
        unsafe { GetSystemInfo(&mut sys_info) };
        let logical_cores = (sys_info.dwNumberOfProcessors as usize).max(1);
        let (cpu_brand, cpu_freq_mhz) = read_cpu_registry_info();

        let mut per_core_history = Vec::with_capacity(logical_cores);
        for _ in 0..logical_cores {
            per_core_history.push(VecDeque::from(vec![0.0; CHART_HISTORY_LEN]));
        }

        let mut m = Self {
            cpu_brand,
            cpu_logical_cores: logical_cores,
            cpu_freq_mhz,
            cpu_total_percent: 0.0,
            cpu_core_usage: vec![0.0; logical_cores],
            total_memory: 0,
            used_memory: 0,
            available_memory: 0,
            memory_percent: 0.0,
            total_disk_read_bps: 0,
            total_disk_write_bps: 0,
            total_net_rx_bps: 0,
            total_net_tx_bps: 0,
            gpu_percent: 0.0,
            gpu_dedicated_used: 0,
            gpu_shared_used: 0,
            uptime_secs: unsafe { GetTickCount64() / 1000 },
            kernel_perf: query_kernel_perf_counters(),
            processes: Vec::new(),
            disk_items: enumerate_disks(),
            net_items: Vec::new(),
            gpus: enumerate_gpus(),
            startup_items: enumerate_startup_items(),
            services: enumerate_services(),
            user_summaries: Vec::new(),
            app_history: HashMap::new(),
            cpu_history: VecDeque::from(vec![0.0; CHART_HISTORY_LEN]),
            per_core_history,
            mem_history: VecDeque::from(vec![0.0; CHART_HISTORY_LEN]),
            disk_read_history: VecDeque::from(vec![0.0; CHART_HISTORY_LEN]),
            disk_write_history: VecDeque::from(vec![0.0; CHART_HISTORY_LEN]),
            net_rx_history: VecDeque::from(vec![0.0; CHART_HISTORY_LEN]),
            net_tx_history: VecDeque::from(vec![0.0; CHART_HISTORY_LEN]),
            gpu_history: VecDeque::from(vec![0.0; CHART_HISTORY_LEN]),
            gpu_pdh: GpuPdhMonitor::new(),
            prev_sys_times: query_system_times(),
            prev_core_times: query_per_core_times(logical_cores),
            prev_procs: HashMap::new(),
            static_cache: HashMap::new(),
            display_name_cache: HashMap::new(),
            prev_net: HashMap::new(),
            last_refresh: Instant::now(),
            tick_counter: 0,
        };
        m.refresh_metrics();
        m
    }

    pub fn refresh_services(&mut self) {
        self.services = enumerate_services();
    }

    pub fn refresh_startup(&mut self) {
        self.startup_items = enumerate_startup_items();
    }

    pub fn clear_app_history(&mut self) {
        self.app_history.clear();
    }

    pub fn refresh_metrics(&mut self) {
        let now = Instant::now();
        let dt_secs = now.duration_since(self.last_refresh).as_secs_f64().max(0.05);
        let dt_100ns = (dt_secs * 10_000_000.0) as u64;
        self.last_refresh = now;
        self.tick_counter += 1;

        // 1. System-wide CPU via GetSystemTimes
        if let Some((idle, kernel, user)) = query_system_times() {
            if let Some((p_idle, p_kernel, p_user)) = self.prev_sys_times {
                let d_idle = idle.saturating_sub(p_idle);
                let d_total = kernel.saturating_sub(p_kernel).saturating_add(user.saturating_sub(p_user));
                if d_total > 0 {
                    let busy = d_total.saturating_sub(d_idle);
                    self.cpu_total_percent = ((busy as f64 / d_total as f64) * 100.0).clamp(0.0, 100.0) as f32;
                }
            }
            self.prev_sys_times = Some((idle, kernel, user));
        }
        push_history(&mut self.cpu_history, self.cpu_total_percent);

        // 2. Per-core CPU via NtQuerySystemInformation
        let cur_cores = query_per_core_times(self.cpu_logical_cores);
        if cur_cores.len() == self.cpu_logical_cores && self.prev_core_times.len() == self.cpu_logical_cores {
            for i in 0..self.cpu_logical_cores {
                let (pi, pk, pu) = self.prev_core_times[i];
                let (ci, ck, cu) = cur_cores[i];
                let d_idle = (ci - pi).max(0) as u64;
                let d_tot = ((ck - pk).max(0) + (cu - pu).max(0)) as u64;
                let u = if d_tot > 0 {
                    ((d_tot.saturating_sub(d_idle) as f64 / d_tot as f64) * 100.0).clamp(0.0, 100.0) as f32
                } else {
                    self.cpu_core_usage[i]
                };
                self.cpu_core_usage[i] = u;
                if let Some(hist) = self.per_core_history.get_mut(i) {
                    push_history(hist, u);
                }
            }
        }
        self.prev_core_times = cur_cores;

        // 3. Memory & Kernel Counters
        let mut ms: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        ms.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if unsafe { GlobalMemoryStatusEx(&mut ms) } != 0 {
            self.total_memory = ms.ullTotalPhys;
            self.available_memory = ms.ullAvailPhys;
            self.used_memory = ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys);
            self.memory_percent = if ms.ullTotalPhys > 0 {
                (self.used_memory as f64 / ms.ullTotalPhys as f64 * 100.0) as f32
            } else {
                0.0
            };
        }
        push_history(&mut self.mem_history, self.memory_percent);
        self.uptime_secs = unsafe { GetTickCount64() / 1000 };
        self.kernel_perf = query_kernel_perf_counters();

        // 4. Disks (every 6 ticks)
        if self.tick_counter % 6 == 0 {
            self.disk_items = enumerate_disks();
        }

        // 5. Networks via GetIfTable2
        self.refresh_networks(dt_secs);

        // 6. GPU utilization & VRAM via Windows PDH counters
        if let Some(pdh) = &mut self.gpu_pdh {
            let (util, ded, sh) = pdh.sample();
            self.gpu_percent = util;
            self.gpu_dedicated_used = ded;
            self.gpu_shared_used = sh;
        }
        push_history(&mut self.gpu_history, self.gpu_percent);

        // 7. Processes via CreateToolhelp32Snapshot + Win32 process queries
        self.refresh_processes(dt_secs, dt_100ns);
    }

    fn refresh_networks(&mut self, dt_secs: f64) {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        let status = unsafe { GetIfTable2(&mut table) };
        if status != 0 || table.is_null() {
            push_history(&mut self.net_rx_history, 0.0);
            push_history(&mut self.net_tx_history, 0.0);
            return;
        }
        let mut total_rx_bps = 0u64;
        let mut total_tx_bps = 0u64;
        let mut items = Vec::new();
        let mut next_prev = HashMap::new();

        unsafe {
            let count = (*table).NumEntries as usize;
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
            for row in rows {
                // Skip loopback (type 24) and virtual non-operational tunnels with zero traffic
                if row.Type == 24 || row.InterfaceAndOperStatusFlags._bitfield & 0x01 == 0 {
                    continue;
                }
                let luid = row.InterfaceLuid.Value;
                let rx_total = row.InOctets;
                let tx_total = row.OutOctets;
                if rx_total == 0 && tx_total == 0 {
                    continue;
                }
                let (rx_bps, tx_bps) = if let Some(&(prx, ptx)) = self.prev_net.get(&luid) {
                    (
                        (rx_total.saturating_sub(prx) as f64 / dt_secs) as u64,
                        (tx_total.saturating_sub(ptx) as f64 / dt_secs) as u64,
                    )
                } else {
                    (0, 0)
                };
                next_prev.insert(luid, (rx_total, tx_total));
                total_rx_bps = total_rx_bps.saturating_add(rx_bps);
                total_tx_bps = total_tx_bps.saturating_add(tx_bps);

                let alias_len = row
                    .Alias
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(row.Alias.len());
                let desc_len = row
                    .Description
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(row.Description.len());
                let alias = String::from_utf16_lossy(&row.Alias[..alias_len]);
                let desc = String::from_utf16_lossy(&row.Description[..desc_len]);
                let name = if alias.is_empty() {
                    desc
                } else if desc.is_empty() {
                    alias
                } else {
                    format!("{alias} — {desc}")
                };

                items.push(NetworkItem {
                    name,
                    rx_bps,
                    tx_bps,
                    total_rx: rx_total,
                    total_tx: tx_total,
                });
            }
            FreeMibTable(table as *const _);
        }

        items.sort_by(|a, b| (b.rx_bps + b.tx_bps).cmp(&(a.rx_bps + a.tx_bps)).then(a.name.cmp(&b.name)));
        self.prev_net = next_prev;
        self.net_items = items;
        self.total_net_rx_bps = total_rx_bps;
        self.total_net_tx_bps = total_tx_bps;
        push_history(&mut self.net_rx_history, total_rx_bps as f32 / 1024.0);
        push_history(&mut self.net_tx_history, total_tx_bps as f32 / 1024.0);
    }

    fn refresh_processes(&mut self, dt_secs: f64, dt_100ns: u64) {
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return;
        }

        let mut pe: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        let mut next_prev = HashMap::new();
        let mut live_pids = HashSet::new();
        let mut list = Vec::with_capacity(256);
        let mut total_disk_r = 0u64;
        let mut total_disk_w = 0u64;
        let mut user_map: HashMap<String, (usize, f32, u64, Vec<(String, u64)>)> = HashMap::new();
        let mut active_counts: HashMap<String, usize> = HashMap::new();

        let refresh_static = self.tick_counter % 8 == 1;
        let logical_cpus = self.cpu_logical_cores as f64;

        unsafe {
            if Process32FirstW(snap, &mut pe) != 0 {
                loop {
                    let pid = pe.th32ProcessID;
                    if pid != 0 {
                        live_pids.insert(pid);
                        let name_len = pe
                            .szExeFile
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(pe.szExeFile.len());
                        let name = String::from_utf16_lossy(&pe.szExeFile[..name_len]);

                        let mut mem_bytes = 0u64;
                        let mut cpu_pct = 0.0f32;
                        let mut create_time_100ns = 0u64;
                        let mut read_bps = 0u64;
                        let mut write_bps = 0u64;
                        let mut delta_io_total = 0u64;

                        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                        if !h.is_null() {
                            // Memory
                            let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                            pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                            if K32GetProcessMemoryInfo(h, &mut pmc, pmc.cb) != 0 {
                                mem_bytes = pmc.WorkingSetSize as u64;
                            }

                            // CPU times matching `sub_1400A9884` (`0x1400a9884`)
                            let mut ft_create: FILETIME = std::mem::zeroed();
                            let mut ft_exit: FILETIME = std::mem::zeroed();
                            let mut ft_kern: FILETIME = std::mem::zeroed();
                            let mut ft_user: FILETIME = std::mem::zeroed();
                            let cur_cpu_100ns = if GetProcessTimes(
                                h,
                                &mut ft_create,
                                &mut ft_exit,
                                &mut ft_kern,
                                &mut ft_user,
                            ) != 0
                            {
                                create_time_100ns = filetime_to_u64(ft_create);
                                filetime_to_u64(ft_kern).saturating_add(filetime_to_u64(ft_user))
                            } else {
                                0
                            };

                            // Disk/IO counters
                            let mut ioc: IO_COUNTERS = std::mem::zeroed();
                            let (cur_r, cur_w) = if GetProcessIoCounters(h, &mut ioc) != 0 {
                                (ioc.ReadTransferCount, ioc.WriteTransferCount)
                            } else {
                                (0, 0)
                            };

                            if let Some(prev) = self.prev_procs.get(&pid) {
                                if cur_cpu_100ns > prev.cpu_time_100ns && dt_100ns > 0 {
                                    let d_cpu = cur_cpu_100ns - prev.cpu_time_100ns;
                                    // Exact formula from `0x1400a9884` + clamp from `0x1400ad798`
                                    let raw_pct = (d_cpu as f64 / dt_100ns as f64 / logical_cpus) * 100.0;
                                    cpu_pct = (raw_pct as f32).clamp(0.0, PROCESS_CPU_CAP);
                                }
                                let dr = cur_r.saturating_sub(prev.io_read);
                                let dw = cur_w.saturating_sub(prev.io_write);
                                delta_io_total = dr.saturating_add(dw);
                                read_bps = (dr as f64 / dt_secs) as u64;
                                write_bps = (dw as f64 / dt_secs) as u64;
                            }

                            next_prev.insert(
                                pid,
                                PrevProcSample {
                                    cpu_time_100ns: cur_cpu_100ns,
                                    io_read: cur_r,
                                    io_write: cur_w,
                                },
                            );

                            if refresh_static || !self.static_cache.contains_key(&pid) {
                                let exe_path = query_process_exe_path(h);
                                let user = query_process_user(h).unwrap_or_else(|| "SYSTEM".into());
                                let priority = ProcessPriority::from_win32(GetPriorityClass(h));
                                self.static_cache.insert(
                                    pid,
                                    CachedProcStatic {
                                        exe_path,
                                        user,
                                        priority,
                                    },
                                );
                            }
                            CloseHandle(h);
                        }

                        let (exe_path, user, priority) = if let Some(c) = self.static_cache.get(&pid) {
                            (c.exe_path.clone(), c.user.clone(), c.priority)
                        } else {
                            (String::new(), "SYSTEM".into(), ProcessPriority::Unknown)
                        };

                        let mem_pct = if self.total_memory > 0 {
                            (mem_bytes as f64 / self.total_memory as f64 * 100.0) as f32
                        } else {
                            0.0
                        };

                        let lower = exe_path.to_ascii_lowercase();
                        let is_app = !exe_path.is_empty()
                            && !lower.contains(r"\windows\system32\")
                            && !lower.contains(r"\windows\syswow64\")
                            && !user.eq_ignore_ascii_case("SYSTEM");

                        let display_name = if exe_path.is_empty() {
                            name.clone()
                        } else {
                            let cached_desc = if let Some(desc) = self.display_name_cache.get(&lower) {
                                desc.clone()
                            } else {
                                let desc = query_file_description(&exe_path).unwrap_or_default();
                                self.display_name_cache.insert(lower.clone(), desc.clone());
                                desc
                            };
                            if cached_desc.is_empty() {
                                name.clone()
                            } else {
                                cached_desc
                            }
                        };

                        total_disk_r = total_disk_r.saturating_add(read_bps);
                        total_disk_w = total_disk_w.saturating_add(write_bps);

                        *active_counts.entry(name.clone()).or_insert(0) += 1;
                        let hist = self.app_history.entry(name.clone()).or_insert_with(|| AppHistoryItem {
                            name: name.clone(),
                            cpu_seconds: 0.0,
                            peak_memory_bytes: 0,
                            total_disk_bytes: 0,
                            active_instances: 0,
                        });
                        hist.cpu_seconds += (cpu_pct as f64 / 100.0) * dt_secs;
                        if mem_bytes > hist.peak_memory_bytes {
                            hist.peak_memory_bytes = mem_bytes;
                        }
                        hist.total_disk_bytes = hist.total_disk_bytes.saturating_add(delta_io_total);

                        let u_ent = user_map.entry(user.clone()).or_insert_with(|| (0, 0.0, 0, Vec::new()));
                        u_ent.0 += 1;
                        u_ent.1 += cpu_pct;
                        u_ent.2 = u_ent.2.saturating_add(mem_bytes);
                        u_ent.3.push((name.clone(), mem_bytes));

                        list.push(ProcessItem {
                            pid,
                            parent_pid: pe.th32ParentProcessID,
                            create_time_100ns,
                            name,
                            display_name,
                            exe_path,
                            threads: pe.cntThreads,
                            is_app,
                            cpu_percent: cpu_pct,
                            memory_bytes: mem_bytes,
                            memory_percent: mem_pct,
                            disk_read_bps: read_bps,
                            disk_write_bps: write_bps,
                            user,
                            priority,
                        });
                    }

                    if Process32NextW(snap, &mut pe) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }

        self.prev_procs = next_prev;
        if self.tick_counter % 10 == 0 {
            self.static_cache.retain(|pid, _| live_pids.contains(pid));
        }

        for (k, v) in self.app_history.iter_mut() {
            v.active_instances = *active_counts.get(k).unwrap_or(&0);
        }

        self.total_disk_read_bps = total_disk_r;
        self.total_disk_write_bps = total_disk_w;
        push_history(&mut self.disk_read_history, total_disk_r as f32 / (1024.0 * 1024.0));
        push_history(&mut self.disk_write_history, total_disk_w as f32 / (1024.0 * 1024.0));

        let mut user_summaries: Vec<UserSummary> = user_map
            .into_iter()
            .map(|(name, (count, cpu, mem, mut top))| {
                top.sort_by(|a, b| b.1.cmp(&a.1));
                let top_names = top.into_iter().take(5).map(|(n, _)| n).collect();
                UserSummary {
                    name,
                    process_count: count,
                    cpu_percent: cpu.clamp(0.0, 100.0),
                    memory_bytes: mem,
                    top_processes: top_names,
                }
            })
            .collect();
        user_summaries.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));

        self.processes = list;
        self.user_summaries = user_summaries;
    }

    pub fn terminate_process(&mut self, pid: u32) -> Result<(), String> {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if h.is_null() {
                return Err(format!("Нет доступа к завершению PID {pid} (нужны права Администратора)"));
            }
            let ok = TerminateProcess(h, 1);
            CloseHandle(h);
            if ok != 0 {
                Ok(())
            } else {
                Err(format!("Не удалось завершить PID {pid}"))
            }
        }
    }

    /// Matches `WdcListView::KillProcessTree` (`0x1400877e8`):
    /// Only kills children created strictly after the parent (`child.create_time > parent.create_time`)
    /// to avoid killing unrelated recycled PIDs, and refuses hard-terminating self.
    pub fn terminate_process_tree(&mut self, root_pid: u32) -> Result<usize, String> {
        let own_pid = std::process::id();
        let root_create = self
            .processes
            .iter()
            .find(|p| p.pid == root_pid)
            .map(|p| p.create_time_100ns)
            .unwrap_or(0);

        let mut to_kill: Vec<(u32, u64)> = vec![(root_pid, root_create)];
        let mut idx = 0;
        while idx < to_kill.len() {
            let (cur_pid, cur_ctime) = to_kill[idx];
            idx += 1;
            for p in &self.processes {
                if p.parent_pid == cur_pid
                    && p.pid != cur_pid
                    && (cur_ctime == 0 || p.create_time_100ns > cur_ctime)
                    && !to_kill.iter().any(|&(pid, _)| pid == p.pid)
                {
                    to_kill.push((p.pid, p.create_time_100ns));
                }
            }
        }
        let mut killed = 0;
        for &(pid, _) in to_kill.iter().rev() {
            if pid == own_pid {
                continue;
            }
            if self.terminate_process(pid).is_ok() {
                killed += 1;
            }
        }
        if killed == 0 {
            Err(format!("Не удалось завершить дерево PID {root_pid}"))
        } else {
            Ok(killed)
        }
    }

    pub fn set_priority(&mut self, pid: u32, priority: ProcessPriority) -> Result<Option<String>, String> {
        let target_cls = priority
            .to_win32()
            .ok_or_else(|| "Unsupported priority".to_string())?;
        unsafe {
            let h = OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            );
            if h.is_null() {
                return Err(format!("Нет доступа к изменению приоритета PID {pid}"));
            }
            let ok = SetPriorityClass(h, target_cls);
            let actual = GetPriorityClass(h);
            CloseHandle(h);
            if ok == 0 {
                return Err(format!("Ошибка SetPriorityClass для PID {pid}"));
            }
            if let Some(c) = self.static_cache.get_mut(&pid) {
                c.priority = ProcessPriority::from_win32(actual);
            }
            // Matches `WdcListView::SetProcessPriority` (`0x140089f7c`)
            if target_cls == 256 && actual == 128 {
                return Ok(Some(
                    "Приоритет Реального времени недоступен без привилегий — установлен Высокий.".into(),
                ));
            }
            Ok(None)
        }
    }
}

fn push_history(buf: &mut VecDeque<f32>, value: f32) {
    if buf.len() >= CHART_HISTORY_LEN {
        buf.pop_front();
    }
    buf.push_back(value);
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn query_system_times() -> Option<(u64, u64, u64)> {
    unsafe {
        let mut idle: FILETIME = std::mem::zeroed();
        let mut kern: FILETIME = std::mem::zeroed();
        let mut user: FILETIME = std::mem::zeroed();
        if GetSystemTimes(&mut idle, &mut kern, &mut user) != 0 {
            Some((filetime_to_u64(idle), filetime_to_u64(kern), filetime_to_u64(user)))
        } else {
            None
        }
    }
}

fn query_per_core_times(cores: usize) -> Vec<(i64, i64, i64)> {
    type NtQuerySysInfoFn = unsafe extern "system" fn(u32, *mut core::ffi::c_void, u32, *mut u32) -> i32;
    unsafe {
        let ntdll = to_wide("ntdll.dll");
        let hmod = GetModuleHandleW(ntdll.as_ptr());
        if hmod.is_null() {
            return Vec::new();
        }
        let proc = GetProcAddress(hmod, b"NtQuerySystemInformation\0".as_ptr());
        let Some(func_ptr) = proc else {
            return Vec::new();
        };
        let func: NtQuerySysInfoFn = std::mem::transmute(func_ptr);
        let mut buf = vec![SystemProcessorPerformanceInfo::default(); cores];
        let mut ret_len = 0u32;
        let status = func(
            8, // SystemProcessorPerformanceInformation
            buf.as_mut_ptr() as *mut _,
            (buf.len() * std::mem::size_of::<SystemProcessorPerformanceInfo>()) as u32,
            &mut ret_len,
        );
        if status < 0 {
            return Vec::new();
        }
        buf.into_iter()
            .map(|x| (x.idle_time, x.kernel_time, x.user_time))
            .collect()
    }
}

unsafe fn query_process_exe_path(h: HANDLE) -> String {
    let mut buf = [0u16; 520];
    let mut len = buf.len() as u32;
    if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 && len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

fn query_file_description(exe_path: &str) -> Option<String> {
    if exe_path.is_empty() {
        return None;
    }
    let path_w: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(path_w.as_ptr(), &mut handle);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(path_w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut _) == 0 {
            return None;
        }

        let mut codepages: Vec<(u16, u16)> = Vec::new();
        let trans_sub: Vec<u16> = "\\VarFileInfo\\Translation\0".encode_utf16().collect();
        let mut trans_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut trans_len = 0u32;
        if VerQueryValueW(
            buf.as_ptr() as *const _,
            trans_sub.as_ptr(),
            &mut trans_ptr,
            &mut trans_len,
        ) != 0
            && !trans_ptr.is_null()
            && trans_len >= 4
        {
            let count = (trans_len as usize) / 4;
            let pairs = std::slice::from_raw_parts(trans_ptr as *const u16, count * 2);
            for chunk in pairs.chunks_exact(2) {
                codepages.push((chunk[0], chunk[1]));
            }
        }
        for fallback in [(0x0409, 0x04B0), (0x0409, 0x04E4), (0x0409, 0x0000)] {
            if !codepages.contains(&fallback) {
                codepages.push(fallback);
            }
        }

        for (lang, cp) in codepages {
            let sub = format!("\\StringFileInfo\\{lang:04X}{cp:04X}\\FileDescription\0");
            let sub_w: Vec<u16> = sub.encode_utf16().collect();
            let mut val_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut val_len = 0u32;
            if VerQueryValueW(
                buf.as_ptr() as *const _,
                sub_w.as_ptr(),
                &mut val_ptr,
                &mut val_len,
            ) != 0
                && !val_ptr.is_null()
                && val_len > 1
            {
                let slice = std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize);
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len()).min(260);
                let desc = String::from_utf16_lossy(&slice[..end])
                    .trim_matches(&[' ', '\t'][..])
                    .to_string();
                if !desc.is_empty() {
                    return Some(desc);
                }
            }
        }
        None
    }
}

unsafe fn query_process_user(h: HANDLE) -> Option<String> {
    let mut tok: HANDLE = std::ptr::null_mut();
    if OpenProcessToken(h, TOKEN_QUERY, &mut tok) == 0 {
        return None;
    }
    let mut buf = [0u8; 256];
    let mut ret_len = 0u32;
    let ok = GetTokenInformation(tok, TokenUser, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut ret_len);
    CloseHandle(tok);
    if ok == 0 {
        return None;
    }
    let tu = &*(buf.as_ptr() as *const TOKEN_USER);
    let mut name = [0u16; 128];
    let mut name_len = name.len() as u32;
    let mut dom = [0u16; 128];
    let mut dom_len = dom.len() as u32;
    let mut use_kind: SID_NAME_USE = 0;
    if LookupAccountSidW(
        std::ptr::null(),
        tu.User.Sid,
        name.as_mut_ptr(),
        &mut name_len,
        dom.as_mut_ptr(),
        &mut dom_len,
        &mut use_kind,
    ) != 0
    {
        Some(String::from_utf16_lossy(&name[..name_len as usize]))
    } else {
        None
    }
}

fn read_cpu_registry_info() -> (String, u64) {
    let subkey = to_wide(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
            &mut hkey,
        ) != 0
        {
            return ("x86_64 Processor".into(), 0);
        }
        let brand = reg_read_string(hkey, "ProcessorNameString")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "x86_64 Processor".into());
        let mhz = reg_read_u64_any(hkey, "~MHz").unwrap_or(0);
        RegCloseKey(hkey);
        (brand, mhz)
    }
}

fn query_kernel_perf_counters() -> KernelPerfCounters {
    unsafe {
        let mut info: PERFORMANCE_INFORMATION = std::mem::zeroed();
        info.cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
        if GetPerformanceInfo(&mut info, info.cb) == 0 {
            return KernelPerfCounters::default();
        }
        let page = info.PageSize as u64;
        KernelPerfCounters {
            commit_total_bytes: (info.CommitTotal as u64).saturating_mul(page),
            commit_limit_bytes: (info.CommitLimit as u64).saturating_mul(page),
            system_cache_bytes: (info.SystemCache as u64).saturating_mul(page),
            kernel_paged_bytes: (info.KernelPaged as u64).saturating_mul(page),
            kernel_nonpaged_bytes: (info.KernelNonpaged as u64).saturating_mul(page),
            handle_count: info.HandleCount,
            process_count: info.ProcessCount,
            thread_count: info.ThreadCount,
        }
    }
}

fn enumerate_disks() -> Vec<DiskItem> {
    let mut buf = [0u16; 512];
    let len = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
    let mut out = Vec::new();
    let mut i = 0;
    while i < len {
        let end = buf[i..len].iter().position(|&c| c == 0).unwrap_or(len - i) + i;
        if end > i {
            let root = &buf[i..=end];
            let mount = String::from_utf16_lossy(&buf[i..end]);
            let dtype = unsafe { GetDriveTypeW(root.as_ptr()) };
            if dtype == 2 || dtype == 3 || dtype == 4 {
                let mut avail = 0u64;
                let mut total = 0u64;
                let mut free = 0u64;
                let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut avail, &mut total, &mut free) };
                if ok != 0 && total > 0 {
                    let mut vol = [0u16; 128];
                    let mut fs = [0u16; 64];
                    unsafe {
                        GetVolumeInformationW(
                            root.as_ptr(),
                            vol.as_mut_ptr(),
                            vol.len() as u32,
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                            fs.as_mut_ptr(),
                            fs.len() as u32,
                        );
                    }
                    let vlen = vol.iter().position(|&c| c == 0).unwrap_or(0);
                    let flen = fs.iter().position(|&c| c == 0).unwrap_or(0);
                    out.push(DiskItem {
                        label: String::from_utf16_lossy(&vol[..vlen]),
                        mount_point: mount,
                        file_system: String::from_utf16_lossy(&fs[..flen]),
                        total_bytes: total,
                        available_bytes: avail,
                    });
                }
            }
        }
        i = end + 1;
    }
    out
}

fn enumerate_gpus() -> Vec<GpuInfo> {
    let mut out = Vec::new();
    let base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    for i in 0..8 {
        let path_w = to_wide(&format!(r"{base}\{i:04}"));
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                path_w.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                &mut hkey,
            ) != 0
            {
                continue;
            }
            if let Some(name) = reg_read_string(hkey, "DriverDesc").filter(|s| !s.is_empty()) {
                let driver_version = reg_read_string(hkey, "DriverVersion").unwrap_or_default();
                let vram_bytes = reg_read_u64_any(hkey, "HardwareInformation.qwMemorySize")
                    .or_else(|| reg_read_u64_any(hkey, "HardwareInformation.MemorySize"))
                    .unwrap_or(0);
                out.push(GpuInfo {
                    name,
                    vram_bytes,
                    driver_version,
                });
            }
            RegCloseKey(hkey);
        }
    }
    out
}

unsafe fn reg_read_string(hkey: HKEY, name: &str) -> Option<String> {
    let name_w = to_wide(name);
    let mut ty = 0u32;
    let mut sz = 0u32;
    if RegQueryValueExW(hkey, name_w.as_ptr(), std::ptr::null_mut(), &mut ty, std::ptr::null_mut(), &mut sz) != 0 {
        return None;
    }
    if sz == 0 || (ty != REG_SZ && ty != REG_EXPAND_SZ) {
        return None;
    }
    let mut buf = vec![0u16; (sz as usize / 2) + 2];
    let mut read_sz = (buf.len() * 2) as u32;
    if RegQueryValueExW(
        hkey,
        name_w.as_ptr(),
        std::ptr::null_mut(),
        &mut ty,
        buf.as_mut_ptr() as *mut u8,
        &mut read_sz,
    ) != 0
    {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

unsafe fn reg_read_u64_any(hkey: HKEY, name: &str) -> Option<u64> {
    let name_w = to_wide(name);
    let mut ty = 0u32;
    let mut buf = [0u8; 8];
    let mut sz = buf.len() as u32;
    if RegQueryValueExW(hkey, name_w.as_ptr(), std::ptr::null_mut(), &mut ty, buf.as_mut_ptr(), &mut sz) != 0 {
        return None;
    }
    if ty == REG_QWORD && sz >= 8 {
        Some(u64::from_le_bytes(buf))
    } else if (ty == REG_DWORD || ty == REG_BINARY) && sz >= 4 {
        Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64)
    } else {
        None
    }
}

fn enumerate_startup_items() -> Vec<StartupItem> {
    let mut items = Vec::new();
    let run_path = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let approved_path = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    let user_disabled = read_startup_approved(HKEY_CURRENT_USER, approved_path);
    for (name, cmd) in enum_reg_strings(HKEY_CURRENT_USER, run_path) {
        let enabled = !user_disabled.get(&name.to_ascii_lowercase()).copied().unwrap_or(false);
        items.push(StartupItem {
            name,
            command: cmd,
            scope: StartupScope::CurrentUser,
            enabled,
        });
    }

    let machine_disabled = read_startup_approved(HKEY_LOCAL_MACHINE, approved_path);
    for (name, cmd) in enum_reg_strings(HKEY_LOCAL_MACHINE, run_path) {
        let enabled = !machine_disabled.get(&name.to_ascii_lowercase()).copied().unwrap_or(false);
        items.push(StartupItem {
            name,
            command: cmd,
            scope: StartupScope::LocalMachine,
            enabled,
        });
    }

    items.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    items
}

fn enum_reg_strings(root: HKEY, subkey: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let subkey_w = to_wide(subkey);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut hkey) != 0 {
            return out;
        }
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let mut val_type = 0u32;
            let mut data_buf = [0u16; 1024];
            let mut data_bytes = (data_buf.len() * 2) as u32;
            if RegEnumValueW(
                hkey,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                &mut val_type,
                data_buf.as_mut_ptr() as *mut u8,
                &mut data_bytes,
            ) != 0
            {
                break;
            }
            idx += 1;
            if val_type == REG_SZ || val_type == REG_EXPAND_SZ {
                let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                let words = (data_bytes as usize / 2).min(data_buf.len());
                let end = data_buf[..words].iter().position(|&c| c == 0).unwrap_or(words);
                let val = String::from_utf16_lossy(&data_buf[..end]);
                if !name.is_empty() {
                    out.push((name, val));
                }
            }
        }
        RegCloseKey(hkey);
    }
    out
}

fn read_startup_approved(root: HKEY, subkey: &str) -> HashMap<String, bool> {
    let mut disabled = HashMap::new();
    let subkey_w = to_wide(subkey);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ | KEY_WOW64_64KEY, &mut hkey) != 0 {
            return disabled;
        }
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let mut val_type = 0u32;
            let mut data_buf = [0u8; 32];
            let mut data_bytes = data_buf.len() as u32;
            if RegEnumValueW(
                hkey,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                &mut val_type,
                data_buf.as_mut_ptr(),
                &mut data_bytes,
            ) != 0
            {
                break;
            }
            idx += 1;
            if val_type == REG_BINARY && data_bytes >= 1 {
                let name = String::from_utf16_lossy(&name_buf[..name_len as usize]).to_ascii_lowercase();
                disabled.insert(name, (data_buf[0] & 1) == 1);
            }
        }
        RegCloseKey(hkey);
    }
    disabled
}

pub fn set_startup_enabled(item: &StartupItem, enable: bool) -> Result<(), String> {
    let root = match item.scope {
        StartupScope::CurrentUser => HKEY_CURRENT_USER,
        StartupScope::LocalMachine => HKEY_LOCAL_MACHINE,
    };
    let subkey_w = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
    let name_w = to_wide(&item.name);
    let mut data = [0u8; 12];
    data[0] = if enable { 0x02 } else { 0x03 };

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let st = RegCreateKeyExW(
            root,
            subkey_w.as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if st != 0 {
            return Err(format!("Нет доступа к изменению автозагрузки (код {st})"));
        }
        let set_st = RegSetValueExW(hkey, name_w.as_ptr(), 0, REG_BINARY, data.as_ptr(), data.len() as u32);
        RegCloseKey(hkey);
        if set_st != 0 {
            return Err(format!("Ошибка записи автозагрузки (код {set_st})"));
        }
    }
    Ok(())
}

fn enumerate_services() -> Vec<ServiceItem> {
    let mut out = Vec::new();
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE);
        if scm.is_null() {
            return out;
        }
        let mut bytes_needed = 0u32;
        let mut count = 0u32;
        let mut resume = 0u32;
        EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            std::ptr::null_mut(),
            0,
            &mut bytes_needed,
            &mut count,
            &mut resume,
            std::ptr::null(),
        );
        if bytes_needed > 0 {
            let mut buf = vec![0u8; bytes_needed as usize + 64];
            let mut returned_count = 0u32;
            if EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut bytes_needed,
                &mut returned_count,
                &mut resume,
                std::ptr::null(),
            ) != 0
            {
                let ptr = buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW;
                for i in 0..returned_count as usize {
                    let entry = &*ptr.add(i);
                    let state = match entry.ServiceStatusProcess.dwCurrentState {
                        SERVICE_RUNNING => ServiceState::Running,
                        SERVICE_STOPPED => ServiceState::Stopped,
                        SERVICE_PAUSED => ServiceState::Paused,
                        _ => ServiceState::Pending,
                    };
                    out.push(ServiceItem {
                        name: wide_ptr_to_string(entry.lpServiceName),
                        display_name: wide_ptr_to_string(entry.lpDisplayName),
                        pid: entry.ServiceStatusProcess.dwProcessId,
                        state,
                    });
                }
            }
        }
        CloseServiceHandle(scm);
    }
    out.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    out
}

unsafe fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

pub fn control_windows_service(service_name: &str, start: bool) -> Result<(), String> {
    let name_w = to_wide(service_name);
    unsafe {
        let scm = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ENUMERATE_SERVICE);
        if scm.is_null() {
            return Err(format!("Не удалось открыть SCM (код {})", GetLastError()));
        }
        let access = if start { SERVICE_START } else { SERVICE_STOP };
        let svc = OpenServiceW(scm, name_w.as_ptr(), access);
        if svc.is_null() {
            let err = GetLastError();
            CloseServiceHandle(scm);
            return Err(format!("Нет доступа к службе '{service_name}' (код {err}; запустите от Администратора)"));
        }
        let ok = if start {
            StartServiceW(svc, 0, std::ptr::null())
        } else {
            let mut status: SERVICE_STATUS = std::mem::zeroed();
            ControlService(svc, SERVICE_CONTROL_STOP, &mut status)
        };
        let err = GetLastError();
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        if ok == 0 {
            Err(format!("Ошибка управления службой (код {err})"))
        } else {
            Ok(())
        }
    }
}

pub fn open_file_location(exe_path: &str) -> Result<(), String> {
    if exe_path.is_empty() {
        return Err("Путь к файлу недоступен".into());
    }
    std::process::Command::new("explorer.exe")
        .arg(format!("/select,{exe_path}"))
        .spawn()
        .map_err(|e| format!("Ошибка Explorer: {e}"))?;
    Ok(())
}

pub fn run_new_task(command_line: &str, as_admin: bool) -> Result<(), String> {
    let trimmed = command_line.trim();
    if trimmed.is_empty() {
        return Err("Введите команду".into());
    }
    let (file, params) = if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end_q) = rest.find('"') {
            (&rest[..end_q], rest[end_q + 1..].trim())
        } else {
            (trimmed, "")
        }
    } else if let Some(sp) = trimmed.find(' ') {
        (&trimmed[..sp], trimmed[sp + 1..].trim())
    } else {
        (trimmed, "")
    };

    let verb_w = to_wide(if as_admin { "runas" } else { "open" });
    let file_w = to_wide(file);
    let params_w = to_wide(params);
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb_w.as_ptr(),
            file_w.as_ptr(),
            if params.is_empty() {
                std::ptr::null()
            } else {
                params_w.as_ptr()
            },
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) <= 32 {
        Err(format!("Не удалось запустить '{trimmed}' (код {})", res as isize))
    } else {
        Ok(())
    }
}

pub fn format_bytes(bytes: u64, ru: bool) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if ru {
        if b >= GB {
            format!("{:.1} ГБ", b / GB)
        } else if b >= MB {
            format!("{:.1} МБ", b / MB)
        } else if b >= KB {
            format!("{:.0} КБ", b / KB)
        } else {
            format!("{bytes} Б")
        }
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_rate(bps: u64, ru: bool) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    let b = bps as f64;
    if ru {
        if b >= MB {
            format!("{:.1} МБ/с", b / MB)
        } else if b >= KB {
            format!("{:.0} КБ/с", b / KB)
        } else {
            format!("{bps} Б/с")
        }
    } else if b >= MB {
        format!("{:.1} MB/s", b / MB)
    } else if b >= KB {
        format!("{:.0} KB/s", b / KB)
    } else {
        format!("{bps} B/s")
    }
}

pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    let s = secs % 60;
    format!("{days}:{hours:02}:{mins:02}:{s:02}")
}

#[repr(C)]
union PdhFmtValueUnion {
    long_value: i32,
    double_value: f64,
    large_value: i64,
}

#[repr(C)]
struct PdhFmtCounterValue {
    c_status: u32,
    value: PdhFmtValueUnion,
}

#[repr(C)]
struct PdhFmtCounterValueItemW {
    sz_name: *mut u16,
    fmt_value: PdhFmtCounterValue,
}

type FnPdhOpenQueryW = unsafe extern "system" fn(*const u16, usize, *mut isize) -> u32;
type FnPdhAddEnglishCounterW = unsafe extern "system" fn(isize, *const u16, usize, *mut isize) -> u32;
type FnPdhCollectQueryData = unsafe extern "system" fn(isize) -> u32;
type FnPdhGetFormattedCounterArrayW =
    unsafe extern "system" fn(isize, u32, *mut u32, *mut u32, *mut u8) -> u32;
type FnPdhCloseQuery = unsafe extern "system" fn(isize) -> u32;

struct GpuPdhMonitor {
    query: isize,
    engine_counter: isize,
    dedicated_counter: isize,
    shared_counter: isize,
    collect_fn: FnPdhCollectQueryData,
    get_array_fn: FnPdhGetFormattedCounterArrayW,
    close_fn: FnPdhCloseQuery,
    buf: Vec<u8>,
}

impl GpuPdhMonitor {
    fn new() -> Option<Self> {
        unsafe {
            let dll = to_wide("pdh.dll");
            let hmod = LoadLibraryW(dll.as_ptr());
            if hmod.is_null() {
                return None;
            }
            let open_fn: FnPdhOpenQueryW =
                std::mem::transmute(GetProcAddress(hmod, b"PdhOpenQueryW\0".as_ptr())?);
            let add_fn: FnPdhAddEnglishCounterW =
                std::mem::transmute(GetProcAddress(hmod, b"PdhAddEnglishCounterW\0".as_ptr())?);
            let collect_fn: FnPdhCollectQueryData =
                std::mem::transmute(GetProcAddress(hmod, b"PdhCollectQueryData\0".as_ptr())?);
            let get_array_fn: FnPdhGetFormattedCounterArrayW =
                std::mem::transmute(GetProcAddress(hmod, b"PdhGetFormattedCounterArrayW\0".as_ptr())?);
            let close_fn: FnPdhCloseQuery =
                std::mem::transmute(GetProcAddress(hmod, b"PdhCloseQuery\0".as_ptr())?);

            let mut query: isize = 0;
            if open_fn(std::ptr::null(), 0, &mut query) != 0 || query == 0 {
                return None;
            }

            let mut engine_counter: isize = 0;
            let p_eng = to_wide(r"\GPU Engine(*)\Utilization Percentage");
            let _ = add_fn(query, p_eng.as_ptr(), 0, &mut engine_counter);

            let mut dedicated_counter: isize = 0;
            let p_ded = to_wide(r"\GPU Adapter Memory(*)\Dedicated Usage");
            let _ = add_fn(query, p_ded.as_ptr(), 0, &mut dedicated_counter);

            let mut shared_counter: isize = 0;
            let p_sh = to_wide(r"\GPU Adapter Memory(*)\Shared Usage");
            let _ = add_fn(query, p_sh.as_ptr(), 0, &mut shared_counter);

            let _ = collect_fn(query);

            Some(Self {
                query,
                engine_counter,
                dedicated_counter,
                shared_counter,
                collect_fn,
                get_array_fn,
                close_fn,
                buf: vec![0u8; 64 * 1024],
            })
        }
    }

    fn sample(&mut self) -> (f32, u64, u64) {
        const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
        const PDH_FMT_LARGE: u32 = 0x0000_0400;
        const PDH_MORE_DATA: u32 = 0x8000_07D2;

        unsafe {
            if (self.collect_fn)(self.query) != 0 {
                return (0.0, 0, 0);
            }

            let mut util = 0.0f32;
            if self.engine_counter != 0 {
                let mut sz = self.buf.len() as u32;
                let mut count = 0u32;
                let mut st = (self.get_array_fn)(
                    self.engine_counter,
                    PDH_FMT_DOUBLE,
                    &mut sz,
                    &mut count,
                    self.buf.as_mut_ptr(),
                );
                if st == PDH_MORE_DATA && sz > 0 {
                    self.buf.resize(sz as usize + 1024, 0);
                    sz = self.buf.len() as u32;
                    st = (self.get_array_fn)(
                        self.engine_counter,
                        PDH_FMT_DOUBLE,
                        &mut sz,
                        &mut count,
                        self.buf.as_mut_ptr(),
                    );
                }
                if st == 0 && count > 0 {
                    let items = std::slice::from_raw_parts(
                        self.buf.as_ptr() as *const PdhFmtCounterValueItemW,
                        count as usize,
                    );
                    let mut by_engtype: HashMap<String, f64> = HashMap::new();
                    for item in items {
                        if item.fmt_value.c_status == 0 {
                            let val = item.fmt_value.value.double_value;
                            if val.is_finite() && val >= 0.0 {
                                let name = wide_ptr_to_string(item.sz_name);
                                let et = name
                                    .rsplit("engtype_")
                                    .next()
                                    .unwrap_or("3D")
                                    .to_string();
                                *by_engtype.entry(et).or_insert(0.0) += val;
                            }
                        }
                    }
                    let max_eng = by_engtype.values().copied().fold(0.0f64, f64::max);
                    util = (max_eng as f32).clamp(0.0, 100.0);
                }
            }

            let dedicated = self.read_sum_large(self.dedicated_counter, PDH_FMT_LARGE, PDH_MORE_DATA);
            let shared = self.read_sum_large(self.shared_counter, PDH_FMT_LARGE, PDH_MORE_DATA);
            (util, dedicated, shared)
        }
    }

    unsafe fn read_sum_large(&mut self, counter: isize, fmt: u32, more_data: u32) -> u64 {
        if counter == 0 {
            return 0;
        }
        let mut sz = self.buf.len() as u32;
        let mut count = 0u32;
        let mut st = (self.get_array_fn)(counter, fmt, &mut sz, &mut count, self.buf.as_mut_ptr());
        if st == more_data && sz > 0 {
            self.buf.resize(sz as usize + 1024, 0);
            sz = self.buf.len() as u32;
            st = (self.get_array_fn)(counter, fmt, &mut sz, &mut count, self.buf.as_mut_ptr());
        }
        if st != 0 || count == 0 {
            return 0;
        }
        let items = std::slice::from_raw_parts(
            self.buf.as_ptr() as *const PdhFmtCounterValueItemW,
            count as usize,
        );
        let mut sum = 0u64;
        for item in items {
            if item.fmt_value.c_status == 0 && item.fmt_value.value.large_value > 0 {
                sum = sum.saturating_add(item.fmt_value.value.large_value as u64);
            }
        }
        sum
    }
}

impl Drop for GpuPdhMonitor {
    fn drop(&mut self) {
        if self.query != 0 {
            unsafe {
                let _ = (self.close_fn)(self.query);
            }
        }
    }
}
