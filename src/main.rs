use eframe::egui::{self, Color32, RichText};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const ICE: Color32 = Color32::from_rgb(72, 196, 240);
const OK: Color32 = Color32::from_rgb(120, 225, 165);
const WARN: Color32 = Color32::from_rgb(245, 175, 70);
const ERR: Color32 = Color32::from_rgb(240, 110, 110);

#[derive(PartialEq, Clone, Copy, Default)]
enum Tab {
    #[default]
    Dashboard,
    Fans,
    Profiles,
    Gpu,
    Battery,
    Display,
    Keyboard,
    System,
    Diagnostics,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FanModeKind {
    Auto,
    Manual,
    Curve,
    Quiet,
    Balanced,
    Performance,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PerfProfile {
    Quiet,
    Balanced,
    Performance,
    Gaming,
    Custom,
}

#[derive(Default, Clone)]
struct CpuStat {
    idle: u64,
    total: u64,
}

#[derive(Default, Clone)]
struct CurvePoint {
    temp_c: f32,
    duty_pct: f32,
}

#[derive(Default, Clone)]
struct GpuProcess {
    pid: String,
    name: String,
    vram_mib: String,
}

#[derive(Default, Clone)]
struct DisplayInfo {
    name: String,
    connected: bool,
    resolution: String,
    refresh_hz: String,
}

#[derive(Clone)]
struct AppConfig {
    dark_theme: bool,
    start_minimized: bool,
    launch_on_login: bool,
    system_tray: bool,
    auto_profile_switch: bool,
    saved_profile: String,
    saved_fan_preset: String,
    saved_charge_limit: i64,
    saved_rgb_effect: String,
    saved_rgb_color: [u8; 3],
    fan_curve_cpu: Vec<CurvePoint>,
    fan_curve_gpu: Vec<CurvePoint>,
    independent_fans: bool,
    cpu_boost: bool,
    cpu_power_limit_w: i64,
    gpu_power_limit_w: i64,
    color_temp_k: i64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            dark_theme: true,
            start_minimized: false,
            launch_on_login: false,
            system_tray: true,
            auto_profile_switch: true,
            saved_profile: "Balanced".into(),
            saved_fan_preset: "Balanced".into(),
            saved_charge_limit: 80,
            saved_rgb_effect: "Static".into(),
            saved_rgb_color: [72, 196, 240],
            fan_curve_cpu: vec![
                CurvePoint { temp_c: 40.0, duty_pct: 25.0 },
                CurvePoint { temp_c: 60.0, duty_pct: 45.0 },
                CurvePoint { temp_c: 75.0, duty_pct: 70.0 },
                CurvePoint { temp_c: 90.0, duty_pct: 100.0 },
            ],
            fan_curve_gpu: vec![
                CurvePoint { temp_c: 40.0, duty_pct: 30.0 },
                CurvePoint { temp_c: 65.0, duty_pct: 55.0 },
                CurvePoint { temp_c: 80.0, duty_pct: 85.0 },
                CurvePoint { temp_c: 90.0, duty_pct: 100.0 },
            ],
            independent_fans: false,
            cpu_boost: true,
            cpu_power_limit_w: 45,
            gpu_power_limit_w: 115,
            color_temp_k: 6500,
        }
    }
}

fn read_trim(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

fn num(p: impl AsRef<Path>) -> Option<i64> {
    read_trim(p)?.parse().ok()
}

fn detect_platform_dir() -> Option<PathBuf> {
    for c in [
        "/sys/devices/platform/aorus_laptop",
        "/sys/devices/platform/gigabyte_laptop",
        "/sys/devices/platform/gigabyte_wmi",
    ] {
        let p = PathBuf::from(c);
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

fn detect_hwmon(platform: Option<&Path>) -> Option<PathBuf> {
    let entries = fs::read_dir("/sys/class/hwmon").ok()?;
    let mut fallback = None;
    for e in entries.flatten() {
        let p = e.path();
        if let Some(name) = read_trim(p.join("name")) {
            match name.as_str() {
                "aorus_laptop" | "gigabyte_laptop" | "gigabyte_wmi" => return Some(p),
                "coretemp" | "k10temp" | "zenpower" => fallback = fallback.or(Some(p)),
                _ => {}
            }
        }
    }
    platform
        .and_then(|d| {
            fs::read_dir(d)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|x| x.join("fan1_input").exists())
        })
        .or(fallback)
}

fn detect_battery_dir() -> Option<PathBuf> {
    fs::read_dir("/sys/class/power_supply")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| read_trim(p.join("type")).as_deref() == Some("Battery"))
}

fn detect_ac_online() -> Option<bool> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if matches!(read_trim(p.join("type")).as_deref(), Some("Mains" | "USB_PD")) {
            if let Some(v) = num(p.join("online")) {
                return Some(v == 1);
            }
        }
    }
    None
}

fn detect_backlight_dir() -> Option<PathBuf> {
    fs::read_dir("/sys/class/backlight")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.join("max_brightness").exists() && p.join("brightness").exists())
}

fn detect_kbd_backlight_dir() -> Option<PathBuf> {
    fs::read_dir("/sys/class/leds")
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            n.contains("kbd") && p.join("max_brightness").exists()
        })
}

fn read_cpu_stat() -> Option<CpuStat> {
    let s = fs::read_to_string("/proc/stat").ok()?;
    let line = s.lines().next()?;
    let vals: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|x| x.parse().ok())
        .collect();
    if vals.len() < 5 {
        return None;
    }
    let idle = vals[3] + vals[4];
    let total: u64 = vals.iter().sum();
    Some(CpuStat { idle, total })
}

fn read_mem_gb() -> (f32, f32) {
    let (mut total_kb, mut avail_kb) = (0.0_f32, 0.0_f32);
    if let Ok(c) = fs::read_to_string("/proc/meminfo") {
        for line in c.lines() {
            if let Some(r) = line.strip_prefix("MemTotal:") {
                total_kb = r
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
            } else if let Some(r) = line.strip_prefix("MemAvailable:") {
                avail_kb = r
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
            }
        }
    }
    (
        (total_kb - avail_kb).max(0.0) / 1_048_576.0,
        total_kb / 1_048_576.0,
    )
}

fn read_uptime_str() -> String {
    let Some(s) = read_trim("/proc/uptime") else {
        return "N/A".into();
    };
    let secs: f64 = s
        .split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let total = secs as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let sec = total % 60;
    format!("{h}h {m}m {sec}s")
}

fn read_rapl_power_w(path: &str) -> Option<f32> {
    let uj: f64 = read_trim(path)?.parse().ok()?;
    Some((uj / 1_000_000.0) as f32)
}

fn read_gpu_full() -> (
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<f32>,
    Option<String>,
    Vec<GpuProcess>,
) {
    let out = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,temperature.gpu,utilization.gpu,memory.used,memory.total,clocks.current.graphics,power.draw,driver_version",
            "--format=csv,noheader,nounits",
        ])
        .output();
    let (mut name, mut temp, mut util, mut vram_used, mut vram_total, mut clk, mut pwr, mut drv) =
        (None, None, None, None, None, None, None, None);
    if let Ok(o) = out {
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout);
            let parts: Vec<&str> = s.trim().split(',').map(|x| x.trim()).collect();
            if parts.len() >= 8 {
                name = Some(parts[0].to_string());
                temp = parts[1].parse().ok();
                util = parts[2].parse().ok();
                vram_used = parts[3].parse().ok();
                vram_total = parts[4].parse().ok();
                clk = parts[5].parse().ok();
                pwr = parts[6].parse().ok();
                drv = Some(parts[7].to_string());
            }
        }
    }

    let mut procs = Vec::new();
    if let Ok(o) = Command::new("nvidia-smi")
        .args([
            "--query-compute-apps=pid,process_name,used_memory",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        if o.status.success() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let parts: Vec<&str> = line.split(',').map(|x| x.trim()).collect();
                if parts.len() >= 3 {
                    procs.push(GpuProcess {
                        pid: parts[0].to_string(),
                        name: parts[1].to_string(),
                        vram_mib: format!("{} MiB", parts[2]),
                    });
                }
            }
        }
    }

    (name, temp, util, vram_used, vram_total, clk, pwr, drv, procs)
}

fn read_hwmon_names() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for e in entries.flatten() {
            let p = e.path();
            let n = read_trim(p.join("name")).unwrap_or_else(|| "?".into());
            out.push(format!("{} ({n})", p.display()));
        }
    }
    out.sort();
    out
}

fn read_displays() -> Vec<DisplayInfo> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
        if !name.contains('-') {
            continue;
        }
        let status = read_trim(p.join("status")).unwrap_or_default();
        let connected = status == "connected";
        let mut res = String::new();
        if let Ok(modes) = fs::read_to_string(p.join("modes")) {
            if let Some(first) = modes.lines().next() {
                res = first.trim().to_string();
            }
        }
        out.push(DisplayInfo {
            name,
            connected,
            resolution: if res.is_empty() { "N/A".into() } else { res },
            refresh_hz: "N/A".into(),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn read_cpu_model() -> String {
    let Ok(c) = fs::read_to_string("/proc/cpuinfo") else {
        return "N/A".into();
    };
    for line in c.lines() {
        if let Some(v) = line.strip_prefix("model name") {
            return v.trim_start_matches(':').trim().to_string();
        }
    }
    "N/A".into()
}

fn read_os_release() -> String {
    let Ok(c) = fs::read_to_string("/etc/os-release") else {
        return "Linux".into();
    };
    for line in c.lines() {
        if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
            return v.trim_matches('"').to_string();
        }
    }
    "Linux".into()
}

fn read_kernel_version() -> String {
    read_trim("/proc/sys/kernel/osrelease").unwrap_or_else(|| "N/A".into())
}

fn read_dmi(field: &str) -> String {
    read_trim(format!("/sys/devices/virtual/dmi/id/{field}")).unwrap_or_else(|| "N/A".into())
}

fn read_ssd_info() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/block") {
        for e in entries.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name.starts_with("nvme") || name.starts_with("sd") {
                let model = read_trim(p.join("device/model")).unwrap_or_else(|| "Drive".into());
                let sectors = num(p.join("size")).unwrap_or(0);
                let gb = (sectors as f64 * 512.0) / 1_000_000_000.0;
                out.push(format!("{name}: {model} ({gb:.0} GB)"));
            }
        }
    }
    out.sort();
    out
}

fn read_recent_logs() -> Vec<String> {
    if let Ok(o) = Command::new("journalctl")
        .args(["-n", "25", "--no-pager"])
        .output()
    {
        if o.status.success() {
            return String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.to_string())
                .collect();
        }
    }
    Vec::new()
}

fn config_file_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".config/gacc16/config.txt")
}

fn eval_curve(curve: &[CurvePoint], temp: f32) -> f32 {
    if curve.is_empty() {
        return 50.0;
    }
    if temp <= curve[0].temp_c {
        return curve[0].duty_pct;
    }
    for w in curve.windows(2) {
        if temp <= w[1].temp_c {
            let span = (w[1].temp_c - w[0].temp_c).max(0.001);
            let t = ((temp - w[0].temp_c) / span).clamp(0.0, 1.0);
            return w[0].duty_pct + (w[1].duty_pct - w[0].duty_pct) * t;
        }
    }
    curve.last().unwrap().duty_pct
}

struct App {
    tab: Tab,
    cfg: AppConfig,
    platform_dir: Option<PathBuf>,
    hwmon_dir: Option<PathBuf>,
    bat_dir: Option<PathBuf>,
    backlight_dir: Option<PathBuf>,
    kbd_dir: Option<PathBuf>,
    has_platform_profile: bool,
    has_fan_mode: bool,
    has_custom_fan: bool,
    has_charge_limit: bool,
    has_cpu_boost: bool,
    has_acpi_wmi: bool,
    ac_online: Option<bool>,
    prev_cpu: Option<CpuStat>,
    cpu_util_pct: f32,
    cpu_power_w: Option<f32>,
    fans: [Option<i64>; 2],
    temps: [Option<i64>; 2],
    gpu_name: Option<String>,
    gpu_temp: Option<i64>,
    gpu_util: Option<i64>,
    gpu_vram_used_mib: Option<i64>,
    gpu_vram_total_mib: Option<i64>,
    gpu_power_w: Option<f32>,
    gpu_clk_mhz: Option<i64>,
    gpu_driver: Option<String>,
    gpu_procs: Vec<GpuProcess>,
    hybrid_mode: String,
    mux_state: String,
    mem_used_gb: f32,
    mem_total_gb: f32,
    uptime: String,
    bat_cap: Option<i64>,
    bat_health_pct: Option<i64>,
    bat_wear_pct: Option<i64>,
    bat_cycles: Option<i64>,
    bat_status: String,
    bat_model: String,
    bat_vendor: String,
    platform_profile: String,
    hwmon_names: Vec<String>,
    displays: Vec<DisplayInfo>,
    selected_resolution: usize,
    selected_refresh: usize,
    cpu_model: String,
    os_release: String,
    kernel_ver: String,
    bios_ver: String,
    board_name: String,
    ssd_info: Vec<String>,
    logs: Vec<String>,
    history: Vec<f32>,
    mode: Option<i64>,
    fan_mode_kind: FanModeKind,
    perf_profile: PerfProfile,
    speed: i64,
    cpu_fan_pct: f32,
    gpu_fan_pct: f32,
    limit: i64,
    brightness_pct: i64,
    kbd_brightness: i64,
    kbd_max_brightness: i64,
    import_export_path: String,
    diag_export_path: String,
    update_status: String,
    last: Option<Instant>,
    message: String,
    message_ok: bool,
}

impl Default for App {
    fn default() -> Self {
        let cfg = AppConfig::default();
        Self {
            tab: Tab::Dashboard,
            limit: cfg.saved_charge_limit,
            cfg,
            platform_dir: None,
            hwmon_dir: None,
            bat_dir: None,
            backlight_dir: None,
            kbd_dir: None,
            has_platform_profile: false,
            has_fan_mode: false,
            has_custom_fan: false,
            has_charge_limit: false,
            has_cpu_boost: false,
            has_acpi_wmi: false,
            ac_online: None,
            prev_cpu: None,
            cpu_util_pct: 0.0,
            cpu_power_w: None,
            fans: [None; 2],
            temps: [None; 2],
            gpu_name: None,
            gpu_temp: None,
            gpu_util: None,
            gpu_vram_used_mib: None,
            gpu_vram_total_mib: None,
            gpu_power_w: None,
            gpu_clk_mhz: None,
            gpu_driver: None,
            gpu_procs: Vec::new(),
            hybrid_mode: "Unknown".into(),
            mux_state: "BIOS/EC controlled".into(),
            mem_used_gb: 0.0,
            mem_total_gb: 0.0,
            uptime: String::new(),
            bat_cap: None,
            bat_health_pct: None,
            bat_wear_pct: None,
            bat_cycles: None,
            bat_status: "Unknown".into(),
            bat_model: "N/A".into(),
            bat_vendor: "N/A".into(),
            platform_profile: "unavailable".into(),
            hwmon_names: Vec::new(),
            displays: Vec::new(),
            selected_resolution: 0,
            selected_refresh: 0,
            cpu_model: String::new(),
            os_release: String::new(),
            kernel_ver: String::new(),
            bios_ver: String::new(),
            board_name: String::new(),
            ssd_info: Vec::new(),
            logs: Vec::new(),
            history: Vec::new(),
            mode: None,
            fan_mode_kind: FanModeKind::Auto,
            perf_profile: PerfProfile::Balanced,
            speed: 60,
            cpu_fan_pct: 45.0,
            gpu_fan_pct: 45.0,
            brightness_pct: 70,
            kbd_brightness: 0,
            kbd_max_brightness: 100,
            import_export_path: config_file_path().to_string_lossy().to_string(),
            diag_export_path: "/tmp/gacc16-diag.txt".into(),
            update_status: "Not checked".into(),
            last: None,
            message: String::new(),
            message_ok: true,
        }
    }
}

impl App {
    fn set_cmd(&mut self, args: &[&str]) {
        let out = Command::new("sudo")
            .arg("-n")
            .arg("/usr/local/bin/gacc16-set")
            .args(args)
            .output();
        match out {
            Ok(o) if o.status.success() => {
                self.message = format!("Applied: {}", args.join(" "));
                self.message_ok = true;
            }
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                self.message = if err.is_empty() {
                    format!("Command failed ({})", o.status)
                } else {
                    err
                };
                self.message_ok = false;
            }
            Err(e) => {
                self.message = e.to_string();
                self.message_ok = false;
            }
        }
        self.last = None;
    }

    fn apply_perf_profile(&mut self, profile: PerfProfile, acpi: &str, fan_mode: i64, label: &str) {
        self.perf_profile = profile;
        self.cfg.saved_profile = label.into();
        if self.has_platform_profile {
            self.set_cmd(&["profile", acpi]);
        }
        if self.has_fan_mode {
            self.set_cmd(&["mode", &fan_mode.to_string()]);
        }
        self.message = format!("Profile: {label}");
        self.message_ok = true;
    }

    fn save_config_to(&mut self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let body = format!(
            "dark_theme={}\nstart_minimized={}\nlaunch_on_login={}\nsystem_tray={}\nauto_profile_switch={}\nprofile={}\nfan_preset={}\ncharge_limit={}\nrgb_effect={}\nrgb_color={},{},{}\ncpu_boost={}\ncpu_power_limit_w={}\ngpu_power_limit_w={}\ncolor_temp_k={}\n",
            self.cfg.dark_theme,
            self.cfg.start_minimized,
            self.cfg.launch_on_login,
            self.cfg.system_tray,
            self.cfg.auto_profile_switch,
            self.cfg.saved_profile,
            self.cfg.saved_fan_preset,
            self.cfg.saved_charge_limit,
            self.cfg.saved_rgb_effect,
            self.cfg.saved_rgb_color[0],
            self.cfg.saved_rgb_color[1],
            self.cfg.saved_rgb_color[2],
            self.cfg.cpu_boost,
            self.cfg.cpu_power_limit_w,
            self.cfg.gpu_power_limit_w,
            self.cfg.color_temp_k,
        );
        match fs::write(path, body) {
            Ok(_) => {
                self.message = format!("Saved config to {}", path.display());
                self.message_ok = true;
            }
            Err(e) => {
                self.message = e.to_string();
                self.message_ok = false;
            }
        }
    }

    fn load_config_from(&mut self, path: &Path) {
        match fs::read_to_string(path) {
            Ok(content) => {
                for line in content.lines() {
                    let Some((k, v)) = line.split_once('=') else {
                        continue;
                    };
                    match k.trim() {
                        "dark_theme" => self.cfg.dark_theme = v.trim() == "true",
                        "start_minimized" => self.cfg.start_minimized = v.trim() == "true",
                        "launch_on_login" => self.cfg.launch_on_login = v.trim() == "true",
                        "system_tray" => self.cfg.system_tray = v.trim() == "true",
                        "auto_profile_switch" => self.cfg.auto_profile_switch = v.trim() == "true",
                        "profile" => self.cfg.saved_profile = v.trim().into(),
                        "fan_preset" => self.cfg.saved_fan_preset = v.trim().into(),
                        "charge_limit" => {
                            if let Ok(n) = v.trim().parse::<i64>() {
                                self.cfg.saved_charge_limit = n;
                                self.limit = n;
                            }
                        }
                        "rgb_effect" => self.cfg.saved_rgb_effect = v.trim().into(),
                        "rgb_color" => {
                            let parts: Vec<u8> = v
                                .trim()
                                .split(',')
                                .filter_map(|x| x.trim().parse().ok())
                                .collect();
                            if parts.len() == 3 {
                                self.cfg.saved_rgb_color = [parts[0], parts[1], parts[2]];
                            }
                        }
                        "cpu_boost" => self.cfg.cpu_boost = v.trim() == "true",
                        "cpu_power_limit_w" => {
                            if let Ok(n) = v.trim().parse() {
                                self.cfg.cpu_power_limit_w = n;
                            }
                        }
                        "gpu_power_limit_w" => {
                            if let Ok(n) = v.trim().parse() {
                                self.cfg.gpu_power_limit_w = n;
                            }
                        }
                        "color_temp_k" => {
                            if let Ok(n) = v.trim().parse() {
                                self.cfg.color_temp_k = n;
                            }
                        }
                        _ => {}
                    }
                }
                self.message = format!("Loaded config from {}", path.display());
                self.message_ok = true;
            }
            Err(e) => {
                self.message = e.to_string();
                self.message_ok = false;
            }
        }
    }

    fn export_diagnostics(&mut self) {
        let mut report = String::new();
        report.push_str(&format!("Model: {}\n", self.board_name));
        report.push_str(&format!("BIOS: {}\n", self.bios_ver));
        report.push_str(&format!("Kernel: {}\n", self.kernel_ver));
        report.push_str(&format!("OS: {}\n", self.os_release));
        report.push_str(&format!("CPU: {}\n", self.cpu_model));
        report.push_str(&format!("Uptime: {}\n", self.uptime));
        report.push_str(&format!("ACPI profile: {}\n", self.platform_profile));
        report.push_str(&format!("ACPI WMI present: {}\n", self.has_acpi_wmi));
        report.push_str(&format!("Fans: {:?}\n", self.fans));
        report.push_str(&format!("Temps: {:?}\n", self.temps));
        report.push_str(&format!(
            "GPU: {:?} ({:?} C, {:?}%)\n",
            self.gpu_name, self.gpu_temp, self.gpu_util
        ));
        report.push_str("hwmon:\n");
        for n in &self.hwmon_names {
            report.push_str(&format!("  {n}\n"));
        }
        report.push_str("Recent logs:\n");
        for l in &self.logs {
            report.push_str(&format!("  {l}\n"));
        }
        match fs::write(&self.diag_export_path, report) {
            Ok(_) => {
                self.message = format!("Exported diagnostics to {}", self.diag_export_path);
                self.message_ok = true;
            }
            Err(e) => {
                self.message = e.to_string();
                self.message_ok = false;
            }
        }
    }

    fn check_updates(&mut self) {
        let out = Command::new("git")
            .args(["ls-remote", "--tags", "https://github.com/Ronix-x/gacc16.git"])
            .output();
        match out {
            Ok(o) if o.status.success() => {
                let s = String::from_utf8_lossy(&o.stdout);
                let latest = s
                    .lines()
                    .last()
                    .and_then(|l| l.split('/').last())
                    .unwrap_or("none");
                self.update_status = format!("Current: v0.3.0 | Latest tag: {latest}");
            }
            _ => {
                self.update_status = "Current: v0.3.0 | Unable to reach remote".into();
            }
        }
    }

    fn refresh(&mut self) {
        self.platform_dir = detect_platform_dir();
        self.hwmon_dir = detect_hwmon(self.platform_dir.as_deref());
        self.bat_dir = detect_battery_dir();
        self.backlight_dir = detect_backlight_dir();
        self.kbd_dir = detect_kbd_backlight_dir();
        self.ac_online = detect_ac_online();
        self.hwmon_names = read_hwmon_names();
        self.displays = read_displays();
        self.uptime = read_uptime_str();

        if self.cpu_model.is_empty() {
            self.cpu_model = read_cpu_model();
            self.os_release = read_os_release();
            self.kernel_ver = read_kernel_version();
            self.bios_ver = read_dmi("bios_version");
            self.board_name = format!("{} {}", read_dmi("sys_vendor"), read_dmi("product_name"));
            self.ssd_info = read_ssd_info();
        }
        self.logs = read_recent_logs();

        self.has_platform_profile = Path::new("/sys/firmware/acpi/platform_profile").exists();
        self.has_fan_mode = self
            .platform_dir
            .as_ref()
            .map_or(false, |d| d.join("fan_mode").exists());
        self.has_custom_fan = self
            .platform_dir
            .as_ref()
            .map_or(false, |d| d.join("fan_custom_speed").exists());
        self.has_charge_limit = self
            .platform_dir
            .as_ref()
            .map_or(false, |d| d.join("charge_limit").exists());
        self.has_cpu_boost = Path::new("/sys/devices/system/cpu/cpufreq/boost").exists()
            || Path::new("/sys/devices/system/cpu/intel_pstate/no_turbo").exists();
        self.has_acpi_wmi = Path::new("/sys/bus/wmi/devices").exists();

        self.cpu_power_w = read_rapl_power_w("/sys/class/powercap/intel-rapl:0/energy_uj");

        if let Some(cur) = read_cpu_stat() {
            if let Some(prev) = self.prev_cpu.take() {
                let dt = cur.total.saturating_sub(prev.total) as f32;
                let di = cur.idle.saturating_sub(prev.idle) as f32;
                if dt > 0.0 {
                    self.cpu_util_pct = ((dt - di) / dt * 100.0).clamp(0.0, 100.0);
                }
            }
            self.prev_cpu = Some(cur);
        }

        let read_hw = |f: &str| self.hwmon_dir.as_ref().and_then(|b| num(b.join(f)));
        self.fans = [read_hw("fan1_input"), read_hw("fan2_input")];
        self.temps = [read_hw("temp1_input"), read_hw("temp2_input")]
            .map(|t| t.map(|v| if v > 200 { v / 1000 } else { v }));

        let (gname, gt, gu, vu, vt, gc, gp, gdrv, gprocs) = read_gpu_full();
        self.gpu_name = gname;
        self.gpu_temp = gt;
        self.gpu_util = gu;
        self.gpu_vram_used_mib = vu;
        self.gpu_vram_total_mib = vt;
        self.gpu_clk_mhz = gc;
        self.gpu_power_w = gp;
        self.gpu_driver = gdrv;
        self.gpu_procs = gprocs;

        self.hybrid_mode = if self.gpu_name.is_some() && Path::new("/sys/class/drm/card1").exists() {
            "Hybrid (iGPU + dGPU)".into()
        } else if self.gpu_name.is_some() {
            "Discrete / Single".into()
        } else {
            "Integrated only".into()
        };

        let (used, total) = read_mem_gb();
        self.mem_used_gb = used;
        self.mem_total_gb = total;

        if let Some(ref b) = self.bat_dir {
            self.bat_cap = num(b.join("capacity"));
            self.bat_status = read_trim(b.join("status")).unwrap_or_else(|| "Unknown".into());
            self.bat_cycles = num(b.join("cycle_count"));
            self.bat_model = read_trim(b.join("model_name")).unwrap_or_else(|| "N/A".into());
            self.bat_vendor = read_trim(b.join("manufacturer")).unwrap_or_else(|| "N/A".into());
            let full = num(b.join("charge_full")).or_else(|| num(b.join("energy_full")));
            let design =
                num(b.join("charge_full_design")).or_else(|| num(b.join("energy_full_design")));
            self.bat_health_pct = match (full, design) {
                (Some(f), Some(d)) if d > 0 => Some((f * 100 / d).clamp(0, 100)),
                _ => None,
            };
            self.bat_wear_pct = self.bat_health_pct.map(|h| (100 - h).clamp(0, 100));
        }

        if let Some(ref bl) = self.backlight_dir {
            if let (Some(cur), Some(max)) = (
                num(bl.join("brightness")),
                num(bl.join("max_brightness")),
            ) {
                if max > 0 {
                    self.brightness_pct = ((cur * 100) / max).clamp(1, 100);
                }
            }
        }

        if let Some(ref kb) = self.kbd_dir {
            self.kbd_brightness = num(kb.join("brightness")).unwrap_or(0);
            self.kbd_max_brightness = num(kb.join("max_brightness")).unwrap_or(100).max(1);
        }

        self.platform_profile = read_trim("/sys/firmware/acpi/platform_profile")
            .unwrap_or_else(|| "unavailable".into());
        self.mode = self
            .platform_dir
            .as_ref()
            .and_then(|d| num(d.join("fan_mode")));

        if self.cfg.auto_profile_switch && self.has_platform_profile {
            let target = if self.ac_online == Some(false) {
                "low-power"
            } else {
                "balanced"
            };
            if self.platform_profile != target {
                self.set_cmd(&["profile", target]);
            }
        }

        let hottest = [self.temps[0], self.temps[1], self.gpu_temp]
            .into_iter()
            .flatten()
            .max();
        if let Some(hot) = hottest {
            self.history.push(hot as f32);
            if self.history.len() > 120 {
                self.history.remove(0);
            }
            if self.fan_mode_kind == FanModeKind::Curve {
                let cpu_t = self.temps[0].unwrap_or(hot) as f32;
                let gpu_t = self.gpu_temp.or(self.temps[1]).unwrap_or(hot) as f32;
                self.cpu_fan_pct = eval_curve(&self.cfg.fan_curve_cpu, cpu_t);
                self.gpu_fan_pct = eval_curve(&self.cfg.fan_curve_gpu, gpu_t);
                let target = self.cpu_fan_pct.max(self.gpu_fan_pct).round() as i64;
                let snapped = ((target / 5) * 5).clamp(40, 100);
                if self.has_custom_fan && self.has_fan_mode {
                    self.set_cmd(&["speed", &snapped.to_string()]);
                }
            }
            if hot >= 88 && self.mode == Some(5) && self.has_fan_mode {
                self.set_cmd(&["mode", "0"]);
                self.message = "Thermal guard: exited fixed speed at >= 88 C.".into();
                self.message_ok = false;
            }
        }
        self.last = Some(Instant::now());
    }

    fn badge(ui: &mut egui::Ui, label: &str, ok: bool) {
        let color = if ok { OK } else { WARN };
        let txt = if ok {
            format!("{label}: ready")
        } else {
            format!("{label}: missing")
        };
        ui.colored_label(color, txt);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.set_visuals(if self.cfg.dark_theme {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });

        if self
            .last
            .map_or(true, |t| t.elapsed() >= Duration::from_secs(1))
        {
            self.refresh();
        }

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(RichText::new("gacc16").color(ICE));
                ui.label(RichText::new(&self.board_name).weak());
            });
            ui.horizontal_wrapped(|ui| {
                for (t, label) in [
                    (Tab::Dashboard, "Dashboard"),
                    (Tab::Fans, "Fans"),
                    (Tab::Profiles, "Profiles"),
                    (Tab::Gpu, "GPU"),
                    (Tab::Battery, "Battery"),
                    (Tab::Display, "Display"),
                    (Tab::Keyboard, "Keyboard & RGB"),
                    (Tab::System, "System"),
                    (Tab::Diagnostics, "Diagnostics"),
                    (Tab::Settings, "Settings"),
                ] {
                    if ui.selectable_label(self.tab == t, label).clicked() {
                        self.tab = t;
                    }
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                match self.tab {
                    Tab::Dashboard => {
                        egui::Grid::new("dash_grid")
                            .num_columns(2)
                            .spacing([24.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("CPU");
                                let pwr = self
                                    .cpu_power_w
                                    .map_or(String::new(), |w| format!(" · {w:.1} W"));
                                let t = self.temps[0].map_or("N/A".into(), |v| format!("{v} C"));
                                ui.label(format!("{t} · {:.0}%{pwr}", self.cpu_util_pct));
                                ui.end_row();
                                ui.label("GPU");
                                let g = match (self.gpu_temp, self.gpu_util, self.gpu_power_w) {
                                    (Some(t), Some(u), Some(w)) => format!("{t} C · {u}% · {w:.1} W"),
                                    (Some(t), Some(u), None) => format!("{t} C · {u}%"),
                                    _ => "N/A".into(),
                                };
                                ui.label(g);
                                ui.end_row();
                                ui.label("RAM");
                                ui.label(format!("{:.1} / {:.1} GB", self.mem_used_gb, self.mem_total_gb));
                                ui.end_row();
                                ui.label("Battery");
                                let ac = match self.ac_online {
                                    Some(true) => "Charging / AC",
                                    Some(false) => "Discharging",
                                    None => "Unknown",
                                };
                                let cap = self.bat_cap.map_or("N/A".into(), |c| format!("{c}%"));
                                ui.label(format!("{cap} · {} · {ac}", self.bat_status));
                                ui.end_row();
                                ui.label("Fan 1 / Fan 2");
                                let f1 = self.fans[0].map_or("N/A".into(), |v| format!("{v} RPM"));
                                let f2 = self.fans[1].map_or("N/A".into(), |v| format!("{v} RPM"));
                                ui.label(format!("{f1} / {f2}"));
                                ui.end_row();
                                ui.label("Uptime");
                                ui.label(&self.uptime);
                                ui.end_row();
                                ui.label("Hardware");
                                ui.label(format!("{} · BIOS {}", self.board_name, self.bios_ver));
                                ui.end_row();
                            });
                    }
                    Tab::Fans => {
                        ui.horizontal_wrapped(|ui| {
                            for (kind, name) in [
                                (FanModeKind::Auto, "Auto"),
                                (FanModeKind::Manual, "Manual"),
                                (FanModeKind::Curve, "Curve"),
                                (FanModeKind::Quiet, "Quiet"),
                                (FanModeKind::Balanced, "Balanced"),
                                (FanModeKind::Performance, "Performance"),
                            ] {
                                if ui.selectable_label(self.fan_mode_kind == kind, name).clicked() {
                                    self.fan_mode_kind = kind;
                                    self.cfg.saved_fan_preset = name.into();
                                    match kind {
                                        FanModeKind::Auto | FanModeKind::Balanced => {
                                            if self.has_fan_mode {
                                                self.set_cmd(&["mode", "0"]);
                                            }
                                        }
                                        FanModeKind::Quiet => {
                                            if self.has_fan_mode {
                                                self.set_cmd(&["mode", "1"]);
                                            }
                                        }
                                        FanModeKind::Performance => {
                                            if self.has_fan_mode {
                                                self.set_cmd(&["mode", "2"]);
                                            }
                                        }
                                        FanModeKind::Manual | FanModeKind::Curve => {}
                                    }
                                }
                            }
                        });
                        ui.separator();
                        egui::Grid::new("fans_grid")
                            .num_columns(3)
                            .spacing([24.0, 8.0])
                            .show(ui, |ui| {
                                for i in 0..2 {
                                    ui.label(format!("Fan {}", i + 1));
                                    let rpm = self.fans[i].map_or("-".into(), |v| format!("{v} RPM"));
                                    let temp = self.temps[i].map_or("-".into(), |v| format!("{v} C"));
                                    ui.label(RichText::new(rpm).size(16.0));
                                    ui.label(RichText::new(temp).size(16.0));
                                    ui.end_row();
                                }
                            });
                        let (r, painter) = ui.allocate_painter(
                            egui::vec2(ui.available_width(), 96.0),
                            egui::Sense::hover(),
                        );
                        let rect = r.rect;
                        painter.rect_stroke(rect, 4.0, egui::Stroke::new(1.0, Color32::DARK_GRAY));
                        if self.history.len() >= 2 {
                            let pts: Vec<_> = self
                                .history
                                .iter()
                                .enumerate()
                                .map(|(i, t)| {
                                    let denom = (self.history.len() - 1).max(1) as f32;
                                    egui::pos2(
                                        rect.left() + rect.width() * (i as f32 / denom),
                                        rect.bottom()
                                            - rect.height() * ((t - 30.0) / 70.0).clamp(0.0, 1.0),
                                    )
                                })
                                .collect();
                            painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0, ICE)));
                        }
                        ui.separator();
                        ui.checkbox(&mut self.cfg.independent_fans, "Independent CPU/GPU fan control");
                        ui.add_enabled_ui(self.has_custom_fan && self.has_fan_mode, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Slider::new(&mut self.speed, 40..=100)
                                        .step_by(5.0)
                                        .suffix("%"),
                                );
                                if ui.button("Set manual speed").clicked() {
                                    self.fan_mode_kind = FanModeKind::Manual;
                                    self.set_cmd(&["speed", &self.speed.to_string()]);
                                }
                            });
                        });
                        ui.label(RichText::new("Fan Curve Editor (CPU)").strong());
                        for pt in &mut self.cfg.fan_curve_cpu {
                            ui.horizontal(|ui| {
                                ui.add(egui::Slider::new(&mut pt.temp_c, 30.0..=100.0).suffix(" C"));
                                ui.add(egui::Slider::new(&mut pt.duty_pct, 0.0..=100.0).suffix("%"));
                            });
                        }
                        if self.cfg.independent_fans {
                            ui.label(RichText::new("Fan Curve Editor (GPU)").strong());
                            for pt in &mut self.cfg.fan_curve_gpu {
                                ui.horizontal(|ui| {
                                    ui.add(egui::Slider::new(&mut pt.temp_c, 30.0..=100.0).suffix(" C"));
                                    ui.add(egui::Slider::new(&mut pt.duty_pct, 0.0..=100.0).suffix("%"));
                                });
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Save profile").clicked() {
                                let p = config_file_path();
                                self.save_config_to(&p);
                            }
                            if ui.button("Load profile").clicked() {
                                let p = config_file_path();
                                self.load_config_from(&p);
                            }
                        });
                    }
                    Tab::Profiles => {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Quiet").clicked() {
                                self.apply_perf_profile(PerfProfile::Quiet, "low-power", 1, "Quiet");
                            }
                            if ui.button("Balanced").clicked() {
                                self.apply_perf_profile(PerfProfile::Balanced, "balanced", 0, "Balanced");
                            }
                            if ui.button("Performance").clicked() {
                                self.apply_perf_profile(PerfProfile::Performance, "performance", 2, "Performance");
                            }
                            if ui.button("Gaming").clicked() {
                                self.apply_perf_profile(PerfProfile::Gaming, "performance", 2, "Gaming");
                            }
                            if ui.button("Custom").clicked() {
                                self.perf_profile = PerfProfile::Custom;
                            }
                        });
                        ui.separator();
                        ui.checkbox(&mut self.cfg.cpu_boost, "CPU boost enabled");
                        ui.add(
                            egui::Slider::new(&mut self.cfg.cpu_power_limit_w, 15..=95)
                                .text("CPU power limit")
                                .suffix(" W"),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.cfg.gpu_power_limit_w, 45..=175)
                                .text("NVIDIA power limit")
                                .suffix(" W"),
                        );
                        ui.label(format!("ACPI Profile: {}", self.platform_profile));
                    }
                    Tab::Gpu => {
                        egui::Grid::new("gpu_grid")
                            .num_columns(2)
                            .spacing([24.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("GPU");
                                ui.label(self.gpu_name.as_deref().unwrap_or("N/A"));
                                ui.end_row();
                                ui.label("Driver");
                                ui.label(self.gpu_driver.as_deref().unwrap_or("N/A"));
                                ui.end_row();
                                ui.label("Temperature");
                                ui.label(self.gpu_temp.map_or("N/A".into(), |v| format!("{v} C")));
                                ui.end_row();
                                ui.label("Utilization");
                                ui.label(self.gpu_util.map_or("N/A".into(), |v| format!("{v}%")));
                                ui.end_row();
                                ui.label("VRAM");
                                let vram = match (self.gpu_vram_used_mib, self.gpu_vram_total_mib) {
                                    (Some(u), Some(t)) => format!("{u} / {t} MiB"),
                                    _ => "N/A".into(),
                                };
                                ui.label(vram);
                                ui.end_row();
                                ui.label("Clock");
                                ui.label(self.gpu_clk_mhz.map_or("N/A".into(), |v| format!("{v} MHz")));
                                ui.end_row();
                                ui.label("Power");
                                ui.label(self.gpu_power_w.map_or("N/A".into(), |v| format!("{v:.1} W")));
                                ui.end_row();
                                ui.label("Hybrid Graphics");
                                ui.label(&self.hybrid_mode);
                                ui.end_row();
                                ui.label("MUX Switch");
                                ui.label(&self.mux_state);
                                ui.end_row();
                            });
                        ui.separator();
                        ui.label(RichText::new("GPU Processes").strong());
                        for p in &self.gpu_procs {
                            ui.monospace(format!("PID {}  {}  {}", p.pid, p.name, p.vram_mib));
                        }
                    }
                    Tab::Battery => {
                        egui::Grid::new("bat_grid")
                            .num_columns(2)
                            .spacing([24.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Charge");
                                ui.label(self.bat_cap.map_or("N/A".into(), |v| format!("{v}%")));
                                ui.end_row();
                                ui.label("Status");
                                ui.label(&self.bat_status);
                                ui.end_row();
                                ui.label("Health");
                                ui.label(self.bat_health_pct.map_or("N/A".into(), |v| format!("{v}%")));
                                ui.end_row();
                                ui.label("Wear Level");
                                ui.label(self.bat_wear_pct.map_or("N/A".into(), |v| format!("{v}%")));
                                ui.end_row();
                                ui.label("Cycle Count");
                                ui.label(self.bat_cycles.map_or("N/A".into(), |v| v.to_string()));
                                ui.end_row();
                                ui.label("Model / Vendor");
                                ui.label(format!("{} / {}", self.bat_model, self.bat_vendor));
                                ui.end_row();
                            });
                        ui.separator();
                        ui.add_enabled_ui(self.has_charge_limit, |ui| {
                            ui.horizontal(|ui| {
                                for preset in [60_i64, 80, 100] {
                                    if ui.button(format!("{preset}%")).clicked() {
                                        self.limit = preset;
                                        self.cfg.saved_charge_limit = preset;
                                        self.set_cmd(&["limit", &preset.to_string()]);
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.add(egui::Slider::new(&mut self.limit, 60..=100).suffix("%"));
                                if ui.button("Apply limit").clicked() {
                                    self.cfg.saved_charge_limit = self.limit;
                                    self.set_cmd(&["limit", &self.limit.to_string()]);
                                }
                            });
                        });
                    }
                    Tab::Display => {
                        ui.add_enabled_ui(self.backlight_dir.is_some(), |ui| {
                            ui.horizontal(|ui| {
                                ui.add(egui::Slider::new(&mut self.brightness_pct, 5..=100).suffix("%"));
                                if ui.button("Apply brightness").clicked() {
                                    self.set_cmd(&["brightness", &self.brightness_pct.to_string()]);
                                }
                            });
                        });
                        ui.add(
                            egui::Slider::new(&mut self.cfg.color_temp_k, 2700..=8000)
                                .text("Color temperature")
                                .suffix(" K"),
                        );
                        let res_opts = ["1920x1200", "2560x1600", "1920x1080"];
                        egui::ComboBox::from_label("Resolution")
                            .selected_text(res_opts[self.selected_resolution])
                            .show_ui(ui, |ui| {
                                for (i, r) in res_opts.iter().enumerate() {
                                    ui.selectable_value(&mut self.selected_resolution, i, *r);
                                }
                            });
                        let hz_opts = ["60 Hz", "120 Hz", "165 Hz", "240 Hz"];
                        egui::ComboBox::from_label("Refresh rate")
                            .selected_text(hz_opts[self.selected_refresh])
                            .show_ui(ui, |ui| {
                                for (i, h) in hz_opts.iter().enumerate() {
                                    ui.selectable_value(&mut self.selected_refresh, i, *h);
                                }
                            });
                        ui.separator();
                        for d in &self.displays {
                            let state = if d.connected { "connected" } else { "disconnected" };
                            ui.monospace(format!("{}  {state}  {}", d.name, d.resolution));
                        }
                    }
                    Tab::Keyboard => {
                        ui.add_enabled_ui(self.kbd_dir.is_some(), |ui| {
                            ui.add(
                                egui::Slider::new(&mut self.kbd_brightness, 0..=self.kbd_max_brightness)
                                    .text("Backlight"),
                            );
                        });
                        let effects = ["Static", "Breathing", "Wave", "Off"];
                        egui::ComboBox::from_label("RGB Effect")
                            .selected_text(&self.cfg.saved_rgb_effect)
                            .show_ui(ui, |ui| {
                                for e in effects {
                                    ui.selectable_value(&mut self.cfg.saved_rgb_effect, e.into(), e);
                                }
                            });
                        ui.horizontal(|ui| {
                            ui.label("RGB Color");
                            ui.color_edit_button_srgb(&mut self.cfg.saved_rgb_color);
                        });
                    }
                    Tab::System => {
                        egui::Grid::new("sys_grid")
                            .num_columns(2)
                            .spacing([24.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("CPU");
                                ui.label(&self.cpu_model);
                                ui.end_row();
                                ui.label("GPU");
                                ui.label(self.gpu_name.as_deref().unwrap_or("N/A"));
                                ui.end_row();
                                ui.label("RAM");
                                ui.label(format!("{:.1} GB", self.mem_total_gb));
                                ui.end_row();
                                ui.label("BIOS");
                                ui.label(&self.bios_ver);
                                ui.end_row();
                                ui.label("Kernel");
                                ui.label(&self.kernel_ver);
                                ui.end_row();
                                ui.label("Distribution");
                                ui.label(&self.os_release);
                                ui.end_row();
                                ui.label("Driver");
                                ui.label(self.gpu_driver.as_deref().unwrap_or("N/A"));
                                ui.end_row();
                            });
                        ui.separator();
                        for s in &self.ssd_info {
                            ui.monospace(s);
                        }
                    }
                    Tab::Diagnostics => {
                        Self::badge(ui, "Platform dir", self.platform_dir.is_some());
                        Self::badge(ui, "ACPI platform_profile", self.has_platform_profile);
                        Self::badge(ui, "fan_mode", self.has_fan_mode);
                        Self::badge(ui, "fan_custom_speed", self.has_custom_fan);
                        Self::badge(ui, "charge_limit", self.has_charge_limit);
                        Self::badge(ui, "Backlight", self.backlight_dir.is_some());
                        Self::badge(ui, "ACPI/WMI", self.has_acpi_wmi);
                        Self::badge(ui, "NVIDIA driver", self.gpu_driver.is_some());
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut self.diag_export_path);
                            if ui.button("Export report").clicked() {
                                self.export_diagnostics();
                            }
                        });
                        ui.separator();
                        for n in &self.hwmon_names {
                            ui.monospace(n);
                        }
                        ui.separator();
                        for l in &self.logs {
                            ui.monospace(l);
                        }
                    }
                    Tab::Settings => {
                        ui.checkbox(&mut self.cfg.dark_theme, "Dark theme");
                        ui.checkbox(&mut self.cfg.start_minimized, "Start minimized");
                        ui.checkbox(&mut self.cfg.launch_on_login, "Launch on login");
                        ui.checkbox(&mut self.cfg.system_tray, "System tray");
                        ui.checkbox(&mut self.cfg.auto_profile_switch, "Automatic profile switching");
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut self.import_export_path);
                            if ui.button("Export").clicked() {
                                let p = PathBuf::from(&self.import_export_path);
                                self.save_config_to(&p);
                            }
                            if ui.button("Import").clicked() {
                                let p = PathBuf::from(&self.import_export_path);
                                self.load_config_from(&p);
                            }
                        });
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button("Check updates").clicked() {
                                self.check_updates();
                            }
                            ui.label(&self.update_status);
                        });
                    }
                }

                if !self.message.is_empty() {
                    ui.separator();
                    let c = if self.message_ok { OK } else { ERR };
                    ui.colored_label(c, &self.message);
                }
            });
        });
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([680.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "gacc16",
        options,
        Box::new(|_| {
            Ok(Box::new(App {
                speed: 60,
                limit: 80,
                brightness_pct: 70,
                ..Default::default()
            }))
        }),
    )
}
