mod kbd;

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

const HELPER_PATH: &str = "/usr/local/bin/gacc16-set";
const HELPER_MARKER: &str = "# gacc16-helper-version:";
const REPO_TAGS_URL: &str = "https://github.com/Ronix-x/gacc16.git";
const THERMAL_GUARD_C: i64 = 88;
const THERMAL_CLEAR_C: i64 = 80;
const CURVE_FLOOR_PCT: i64 = 40;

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
    Performance,
}

impl FanModeKind {
    fn from_preset(s: &str) -> Self {
        match s {
            "Quiet" => Self::Quiet,
            "Performance" => Self::Performance,
            "Manual" => Self::Manual,
            "Curve" => Self::Curve,
            // "Balanced" was the old name for EC Normal/Auto on this driver.
            _ => Self::Auto,
        }
    }

    /// Hardware fan_mode value for the fixed EC modes. Manual/Curve drive the
    /// EC Fixed mode (5) through the speed helper instead.
    fn hw_mode(self) -> Option<i64> {
        match self {
            Self::Auto => Some(0),
            Self::Quiet => Some(1),
            Self::Performance => Some(2),
            Self::Manual | Self::Curve => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PerfProfile {
    Quiet,
    Balanced,
    Performance,
    Gaming,
    Custom,
}

impl PerfProfile {
    fn from_label(s: &str) -> Self {
        match s {
            "Quiet" => Self::Quiet,
            "Performance" => Self::Performance,
            "Gaming" => Self::Gaming,
            "Custom" => Self::Custom,
            _ => Self::Balanced,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Quiet => "Quiet",
            Self::Balanced => "Balanced",
            Self::Performance => "Performance",
            Self::Gaming => "Gaming",
            Self::Custom => "Custom",
        }
    }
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
struct GpuInfo {
    name: Option<String>,
    temp: Option<i64>,
    util: Option<i64>,
    vram_used: Option<i64>,
    vram_total: Option<i64>,
    clk: Option<i64>,
    power: Option<f32>,
    power_limit: Option<f32>,
    power_min: Option<f32>,
    power_max: Option<f32>,
    driver: Option<String>,
    procs: Vec<GpuProcess>,
}

#[derive(Default, Clone)]
struct ConnectorInfo {
    name: String,
    connected: bool,
    resolution: String,
}

#[derive(Default, Clone)]
struct OutputMode {
    id: u32,
    width: u32,
    height: u32,
    hz: f32,
    current: bool,
}

#[derive(Default, Clone)]
struct DisplayOutput {
    name: String,
    enabled: bool,
    connected: bool,
    modes: Vec<OutputMode>,
    current: Option<usize>,
}

#[derive(Clone)]
struct AppConfig {
    dark_theme: bool,
    start_minimized: bool,
    launch_on_login: bool,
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
    gpu_boost_mode: i64,
    rgb_brightness: i64,
    rgb_speed: i64,
    rgb_applied: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            dark_theme: true,
            start_minimized: false,
            launch_on_login: false,
            auto_profile_switch: true,
            saved_profile: "Balanced".into(),
            saved_fan_preset: "Auto".into(),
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
            gpu_boost_mode: 0,
            rgb_brightness: 80,
            rgb_speed: 5,
            rgb_applied: false,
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
            (n.contains("kbd") || n.contains("keyboard")) && p.join("max_brightness").exists()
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
                total_kb = r.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            } else if let Some(r) = line.strip_prefix("MemAvailable:") {
                avail_kb = r.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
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
    let secs: f64 = s.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let total = secs as u64;
    format!("{}h {}m {}s", total / 3600, (total % 3600) / 60, total % 60)
}

fn read_gpu_full() -> GpuInfo {
    let mut gpu = GpuInfo::default();

    if let Ok(o) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,temperature.gpu,utilization.gpu,memory.used,memory.total,clocks.current.graphics,power.draw,power.limit,driver_version",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout);
            let parts: Vec<&str> = s.trim().split(',').map(|x| x.trim()).collect();
            if parts.len() >= 9 {
                gpu.name = Some(parts[0].to_string());
                gpu.temp = parts[1].parse().ok();
                gpu.util = parts[2].parse().ok();
                gpu.vram_used = parts[3].parse().ok();
                gpu.vram_total = parts[4].parse().ok();
                gpu.clk = parts[5].parse().ok();
                gpu.power = parts[6].parse().ok();
                gpu.power_limit = parts[7].parse().ok();
                gpu.driver = Some(parts[8].to_string());
            }
        }
    }

    // Min/max power limits are best-effort (older drivers may lack them).
    if let Ok(o) = Command::new("nvidia-smi")
        .args([
            "--query-gpu=power.min_limit,power.max_limit",
            "--format=csv,noheader,nounits",
        ])
        .output()
    {
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout);
            let parts: Vec<&str> = s.trim().split(',').map(|x| x.trim()).collect();
            if parts.len() >= 2 {
                gpu.power_min = parts[0].parse().ok();
                gpu.power_max = parts[1].parse().ok();
            }
        }
    }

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
                    gpu.procs.push(GpuProcess {
                        pid: parts[0].to_string(),
                        name: parts[1].to_string(),
                        vram_mib: format!("{} MiB", parts[2]),
                    });
                }
            }
        }
    }

    gpu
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

fn read_connectors() -> Vec<ConnectorInfo> {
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
        out.push(ConnectorInfo {
            name,
            connected,
            resolution: if res.is_empty() { "N/A".into() } else { res },
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Strip ANSI escape sequences (kscreen-doctor colors its output even when
/// piped in some configurations).
fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for e in chars.by_ref() {
                    if (0x40..=0x7e).contains(&(e as u32)) {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Parse `kscreen-doctor -o` output into structured outputs/modes.
fn parse_kscreen_doctor(raw: &str) -> Vec<DisplayOutput> {
    let text = strip_ansi(raw);
    let mut outputs: Vec<DisplayOutput> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Output:") {
            let tokens: Vec<&str> = rest.split_whitespace().collect();
            // tokens: [id, name, uuid?]
            if tokens.len() >= 2 {
                outputs.push(DisplayOutput {
                    name: tokens[1].to_string(),
                    ..Default::default()
                });
            }
            continue;
        }

        let Some(out) = outputs.last_mut() else {
            continue;
        };

        let first = trimmed.split_whitespace().next().unwrap_or("");
        if first == "enabled" {
            out.enabled = true;
        } else if first == "disabled" {
            out.enabled = false;
        }
        if first == "connected" {
            out.connected = true;
        }

        // Scan for:  <id>:<w>x<h>@<hz>[!|*]
        let bytes = trimmed.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let start = i;
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                // Need ':' right after the id digits.
                if j < bytes.len() && bytes[j] == b':' {
                    let id: u32 = trimmed[start..j].parse().unwrap_or(0);
                    let k = j + 1;
                    if let Some((mode, next)) = parse_mode_at(trimmed, k, id) {
                        out.modes.push(mode);
                        i = next;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    for out in &mut outputs {
        out.current = out.modes.iter().position(|m| m.current);
    }
    outputs
}

/// Parse `1920x1200@165.01*` starting at `pos` (just after "id:").
/// Returns the mode and the index just past the parsed token.
fn parse_mode_at(s: &str, pos: usize, id: u32) -> Option<(OutputMode, usize)> {
    let rest = &s[pos..];
    let x_pos = rest.find('x')?;
    let w: u32 = rest[..x_pos].parse().ok()?;
    let after_x = &rest[x_pos + 1..];
    let at_pos = after_x.find('@')?;
    let h: u32 = after_x[..at_pos].parse().ok()?;
    let after_at = &after_x[at_pos + 1..];
    let hz_end = after_at
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(after_at.len());
    let hz: f32 = after_at[..hz_end].parse().ok()?;
    let mut current = false;
    let mut consumed = pos + x_pos + 1 + at_pos + 1 + hz_end;
    if s.as_bytes().get(consumed) == Some(&b'*') {
        current = true;
        consumed += 1;
    }
    Some((
        OutputMode { id, width: w, height: h, hz, current },
        consumed,
    ))
}

fn read_kscreen_outputs() -> Vec<DisplayOutput> {
    let Ok(o) = Command::new("kscreen-doctor").arg("-o").output() else {
        return Vec::new();
    };
    if !o.status.success() {
        return Vec::new();
    }
    parse_kscreen_doctor(&String::from_utf8_lossy(&o.stdout))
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

fn autostart_file_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".config/autostart/gacc16.desktop")
}

fn autostart_desktop(use_minimized: bool) -> String {
    let exec = if Path::new("/usr/local/bin/gacc16").exists() {
        "/usr/local/bin/gacc16".to_string()
    } else {
        std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "gacc16".to_string())
    };
    let flag = if use_minimized { " --minimized" } else { "" };
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=gacc16\n\
         Comment=Gigabyte A16 hardware control\n\
         Exec={exec}{flag}\n\
         Icon=preferences-system\n\
         Terminal=false\n\
         Categories=System;Settings;\n\
         X-GNOME-Autostart-enabled=true\n"
    )
}

fn set_autostart(enabled: bool, use_minimized: bool) -> Result<(), String> {
    let p = autostart_file_path();
    if enabled {
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&p, autostart_desktop(use_minimized)).map_err(|e| e.to_string())?;
    } else if p.exists() {
        fs::remove_file(&p).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn eval_curve(curve: &[CurvePoint], temp: f32) -> f32 {
    if curve.is_empty() {
        return 50.0;
    }
    // Sliders can leave points out of temperature order; interpolation needs
    // ascending temperatures, so evaluate against a sorted copy.
    let mut pts: Vec<(f32, f32)> = curve.iter().map(|p| (p.temp_c, p.duty_pct)).collect();
    pts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    if temp <= pts[0].0 {
        return pts[0].1;
    }
    for w in pts.windows(2) {
        if temp <= w[1].0 {
            let span = (w[1].0 - w[0].0).max(0.001);
            let t = ((temp - w[0].0) / span).clamp(0.0, 1.0);
            return w[0].1 + (w[1].1 - w[0].1) * t;
        }
    }
    pts.last().unwrap().1
}

fn curve_to_string(curve: &[CurvePoint]) -> String {
    curve
        .iter()
        .map(|p| format!("{}:{}", p.temp_c.round() as i64, p.duty_pct.round() as i64))
        .collect::<Vec<_>>()
        .join(",")
}

fn curve_from_string(s: &str) -> Vec<CurvePoint> {
    s.split(',')
        .filter_map(|pair| {
            let (t, d) = pair.split_once(':')?;
            Some(CurvePoint {
                temp_c: t.trim().parse().ok()?,
                duty_pct: d.trim().parse().ok()?,
            })
        })
        .collect()
}

fn version_key(tag: &str) -> Vec<u64> {
    tag.trim()
        .trim_start_matches('v')
        .split(['.', '-', '+'])
        .filter_map(|p| p.parse::<u64>().ok())
        .collect()
}

fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let va = version_key(a);
    let vb = version_key(b);
    let n = va.len().max(vb.len());
    for i in 0..n {
        let x = va.get(i).copied().unwrap_or(0);
        let y = vb.get(i).copied().unwrap_or(0);
        if x != y {
            return x.cmp(&y);
        }
    }
    std::cmp::Ordering::Equal
}

/// Read the installed helper script and extract its version marker.
/// None = helper not installed; Some(1) = original helper without marker.
fn detect_helper_version() -> Option<u32> {
    let s = fs::read_to_string(HELPER_PATH).ok()?;
    for line in s.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix(HELPER_MARKER) {
            return rest.trim().parse().ok();
        }
    }
    Some(1)
}

fn read_boost_enabled() -> bool {
    if let Some(no_turbo) = num("/sys/devices/system/cpu/intel_pstate/no_turbo") {
        return no_turbo == 0;
    }
    if let Some(boost) = num("/sys/devices/system/cpu/cpufreq/boost") {
        return boost == 1;
    }
    true
}

fn read_rapl_limit_w() -> Option<i64> {
    let uw = num("/sys/class/powercap/intel-rapl:0/constraint_0_power_limit_uw")?;
    Some((uw / 1_000_000).clamp(1, 1000))
}

fn read_fan_custom_pct(platform: &Path) -> Option<i64> {
    let raw = num(platform.join("fan_custom_speed"))?;
    if platform.join("fan_pwm").exists() {
        // Modern EC protocol: 0-229 raw duty.
        Some((raw as f32 * 100.0 / 229.0).round().clamp(0.0, 100.0) as i64)
    } else {
        Some(raw.clamp(0, 100))
    }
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
    gpu: GpuInfo,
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
    connectors: Vec<ConnectorInfo>,
    outputs: Vec<DisplayOutput>,
    selected_output: usize,
    selected_mode: usize,
    display_inited: bool,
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
    limit: i64,
    brightness_pct: i64,
    kbd_brightness: i64,
    kbd_max_brightness: i64,
    tdp_slider: i64,
    gpu_boost: i64,
    gpu_boost_sel: i64,
    kbd_dev: Option<kbd::Device>,
    kbd_writable: bool,
    kbd_scan_at: Option<Instant>,
    kbd_restore_done: bool,
    helper_ver: Option<u32>,
    import_export_path: String,
    diag_export_path: String,
    update_status: String,
    last: Option<Instant>,
    last_gpu: Option<Instant>,
    last_logs: Option<Instant>,
    last_outputs: Option<Instant>,
    last_energy: Option<Instant>,
    prev_energy_uj: Option<u64>,
    prev_energy_at: Option<Instant>,
    last_curve_sent: Option<i64>,
    thermal_latch: bool,
    hw_synced: bool,
    minimize_on_start: bool,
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
            gpu: GpuInfo::default(),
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
            connectors: Vec::new(),
            outputs: Vec::new(),
            selected_output: 0,
            selected_mode: 0,
            display_inited: false,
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
            brightness_pct: 70,
            kbd_brightness: 0,
            kbd_max_brightness: 100,
            tdp_slider: 45,
            gpu_boost: 0,
            gpu_boost_sel: 0,
            kbd_dev: None,
            kbd_writable: false,
            kbd_scan_at: None,
            kbd_restore_done: false,
            helper_ver: detect_helper_version(),
            import_export_path: config_file_path().to_string_lossy().to_string(),
            diag_export_path: "/tmp/gacc16-diag.txt".into(),
            update_status: "Not checked".into(),
            last: None,
            last_gpu: None,
            last_logs: None,
            last_outputs: None,
            last_energy: None,
            prev_energy_uj: None,
            prev_energy_at: None,
            last_curve_sent: None,
            thermal_latch: false,
            hw_synced: false,
            minimize_on_start: false,
            message: String::new(),
            message_ok: true,
        }
    }
}

impl App {
    fn new(force_minimized: bool) -> Self {
        let mut app = Self::default();
        app.load_config_from(&config_file_path(), false);
        app.fan_mode_kind = FanModeKind::from_preset(&app.cfg.saved_fan_preset);
        app.perf_profile = PerfProfile::from_label(&app.cfg.saved_profile);
        // The autostart file is the source of truth for the login toggle.
        app.cfg.launch_on_login = autostart_file_path().exists();
        app.minimize_on_start = force_minimized || app.cfg.start_minimized;
        app
    }

    /// Run the root helper and return stdout on success.
    fn run_helper(&self, args: &[&str]) -> Result<String, String> {
        let out = Command::new("sudo")
            .arg("-n")
            .arg(HELPER_PATH)
            .args(args)
            .output()
            .map_err(|e| format!("could not launch sudo/helper: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() {
                format!("helper failed ({})", out.status)
            } else {
                err
            })
        }
    }

    /// User-initiated helper action: surfaces the result in the message bar.
    fn set_cmd(&mut self, args: &[&str]) {
        match self.run_helper(args) {
            Ok(_) => {
                self.message = format!("Applied: {}", args.join(" "));
                self.message_ok = true;
            }
            Err(e) => {
                self.message = self.helper_error_hint(args, e);
                self.message_ok = false;
            }
        }
        self.last = None;
    }

    fn helper_error_hint(&self, args: &[&str], err: String) -> String {
        let needs_v2 = matches!(
            args.first().copied(),
            Some("boost" | "tdp" | "gpu-boost" | "kbd" | "energy")
        );
        if self.helper_ver.is_none() {
            format!("{err} — install the helper: bash scripts/install-gacc16.sh")
        } else if needs_v2 && self.helper_ver == Some(1) {
            format!("{err} — this control needs helper v2; rerun scripts/install-gacc16.sh")
        } else {
            err
        }
    }

    fn persist_quiet(&self) {
        let _ = self.write_config(&config_file_path());
    }

    fn apply_profile_preset(&mut self, profile: PerfProfile) {
        self.perf_profile = profile;
        self.cfg.saved_profile = profile.label().to_string();

        let (acpi, fan) = match profile {
            PerfProfile::Quiet => (Some("low-power"), Some(1_i64)),
            PerfProfile::Balanced => (Some("balanced"), Some(0)),
            PerfProfile::Performance => (Some("performance"), Some(2)),
            PerfProfile::Gaming => (Some("performance"), Some(2)),
            PerfProfile::Custom => (None, None),
        };

        let mut errors = Vec::new();
        if let Some(acpi) = acpi {
            if self.has_platform_profile {
                if let Err(e) = self.run_helper(&["profile", acpi]) {
                    errors.push(e);
                }
            }
        }
        if let Some(mode) = fan {
            if self.has_fan_mode {
                match self.run_helper(&["mode", &mode.to_string()]) {
                    Ok(_) => self.mode = Some(mode),
                    Err(e) => errors.push(e),
                }
            }
        }

        self.persist_quiet();
        if errors.is_empty() {
            self.message = format!("Profile {} applied", profile.label());
            self.message_ok = true;
        } else {
            self.message = format!("Profile {}: {}", profile.label(), errors.join("; "));
            self.message_ok = false;
        }
        self.last = None;
    }

    fn apply_manual_fan_speed(&mut self) {
        let pct = self.speed.clamp(CURVE_FLOOR_PCT, 100);
        self.speed = pct;
        match self.run_helper(&["speed", &pct.to_string()]) {
            Ok(_) => {
                self.fan_mode_kind = FanModeKind::Manual;
                self.cfg.saved_fan_preset = "Manual".into();
                self.mode = Some(5);
                self.last_curve_sent = Some(pct);
                self.persist_quiet();
                self.message = format!("Fixed fan speed: {pct}%");
                self.message_ok = true;
            }
            Err(e) => {
                self.message = self.helper_error_hint(&["speed"], e);
                self.message_ok = false;
            }
        }
        self.last = None;
    }

    /// Push the current RGB state to the keyboard. Returns Ok on success.
    fn push_keyboard_rgb(&self) -> Result<(), String> {
        let dev = self
            .kbd_dev
            .as_ref()
            .ok_or_else(|| "Keyboard HID interface not found".to_string())?;
        let effect = kbd::Effect::parse(&self.cfg.saved_rgb_effect);
        kbd::apply(
            dev,
            effect,
            self.cfg.saved_rgb_color,
            self.cfg.rgb_brightness.clamp(0, 100) as u8,
            self.cfg.rgb_speed.clamp(1, 10) as u8,
        )
    }

    fn apply_keyboard_rgb(&mut self) {
        match self.push_keyboard_rgb() {
            Ok(()) => {
                self.cfg.rgb_applied = true;
                self.persist_quiet();
                let effect = kbd::Effect::parse(&self.cfg.saved_rgb_effect);
                self.message = format!(
                    "Keyboard: {} applied ({}).",
                    effect.name(),
                    match self.kbd_dev.as_ref().map(|d| d.protocol) {
                        Some(kbd::Protocol::Vendor) => "firmware effects",
                        Some(kbd::Protocol::LampArray) => "LampArray static colour",
                        None => "",
                    }
                );
                self.message_ok = true;
            }
            Err(e) => {
                self.message = format!("Keyboard RGB failed: {e}");
                self.message_ok = false;
            }
        }
    }

    fn save_config_to(&mut self, path: &Path) {
        match self.write_config(path) {
            Ok(()) => {
                self.message = format!("Saved config to {}", path.display());
                self.message_ok = true;
            }
            Err(e) => {
                self.message = e;
                self.message_ok = false;
            }
        }
    }

    fn write_config(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = format!(
            "dark_theme={}\n\
             start_minimized={}\n\
             launch_on_login={}\n\
             auto_profile_switch={}\n\
             profile={}\n\
             fan_preset={}\n\
             charge_limit={}\n\
             rgb_effect={}\n\
             rgb_color={},{},{}\n\
             independent_fans={}\n\
             curve_cpu={}\n\
             curve_gpu={}\n\
             cpu_boost={}\n\
             cpu_power_limit_w={}\n\
             gpu_boost_mode={}\n\
             rgb_brightness={}\n\
             rgb_speed={}\n\
             rgb_applied={}\n",
            self.cfg.dark_theme,
            self.cfg.start_minimized,
            self.cfg.launch_on_login,
            self.cfg.auto_profile_switch,
            self.cfg.saved_profile,
            self.cfg.saved_fan_preset,
            self.cfg.saved_charge_limit,
            self.cfg.saved_rgb_effect,
            self.cfg.saved_rgb_color[0],
            self.cfg.saved_rgb_color[1],
            self.cfg.saved_rgb_color[2],
            self.cfg.independent_fans,
            curve_to_string(&self.cfg.fan_curve_cpu),
            curve_to_string(&self.cfg.fan_curve_gpu),
            self.cfg.cpu_boost,
            self.cfg.cpu_power_limit_w,
            self.cfg.gpu_boost_mode,
            self.cfg.rgb_brightness,
            self.cfg.rgb_speed,
            self.cfg.rgb_applied,
        );
        fs::write(path, body).map_err(|e| e.to_string())
    }

    fn load_config_from(&mut self, path: &Path, verbose: bool) {
        let content = match fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) => {
                if verbose {
                    self.message = e.to_string();
                    self.message_ok = false;
                }
                return;
            }
        };

        for line in content.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "dark_theme" => self.cfg.dark_theme = v == "true",
                "start_minimized" => self.cfg.start_minimized = v == "true",
                "launch_on_login" => self.cfg.launch_on_login = v == "true",
                "auto_profile_switch" => self.cfg.auto_profile_switch = v == "true",
                "profile" => self.cfg.saved_profile = v.into(),
                "fan_preset" => self.cfg.saved_fan_preset = v.into(),
                "charge_limit" => {
                    if let Ok(n) = v.parse::<i64>() {
                        self.cfg.saved_charge_limit = n.clamp(60, 100);
                        self.limit = self.cfg.saved_charge_limit;
                    }
                }
                "rgb_effect" => self.cfg.saved_rgb_effect = v.into(),
                "rgb_color" => {
                    let parts: Vec<u8> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if parts.len() == 3 {
                        self.cfg.saved_rgb_color = [parts[0], parts[1], parts[2]];
                    }
                }
                "independent_fans" => self.cfg.independent_fans = v == "true",
                "curve_cpu" => {
                    let c = curve_from_string(v);
                    if !c.is_empty() {
                        self.cfg.fan_curve_cpu = c;
                    }
                }
                "curve_gpu" => {
                    let c = curve_from_string(v);
                    if !c.is_empty() {
                        self.cfg.fan_curve_gpu = c;
                    }
                }
                "cpu_boost" => self.cfg.cpu_boost = v == "true",
                "cpu_power_limit_w" => {
                    if let Ok(n) = v.parse::<i64>() {
                        self.cfg.cpu_power_limit_w = n.clamp(10, 150);
                    }
                }
                "gpu_boost_mode" => {
                    if let Ok(n) = v.parse::<i64>() {
                        self.cfg.gpu_boost_mode = n.clamp(0, 3);
                    }
                }
                "rgb_brightness" => {
                    if let Ok(n) = v.parse::<i64>() {
                        self.cfg.rgb_brightness = n.clamp(0, 100);
                    }
                }
                "rgb_speed" => {
                    if let Ok(n) = v.parse::<i64>() {
                        self.cfg.rgb_speed = n.clamp(1, 10);
                    }
                }
                "rgb_applied" => self.cfg.rgb_applied = v == "true",
                // Keys from older versions (system_tray, gpu_power_limit_w,
                // color_temp_k) are intentionally ignored.
                _ => {}
            }
        }

        if verbose {
            self.message = format!("Loaded config from {}", path.display());
            self.message_ok = true;
        }
    }

    fn export_diagnostics(&mut self) {
        let mut r = String::new();
        r.push_str(&format!("gacc16 version: {}\n", env!("CARGO_PKG_VERSION")));
        r.push_str(&format!("Helper: {HELPER_PATH} version {:?}\n", self.helper_ver));
        r.push_str(&format!("Model: {}\n", self.board_name));
        r.push_str(&format!("BIOS: {}\n", self.bios_ver));
        r.push_str(&format!("Kernel: {}\n", self.kernel_ver));
        r.push_str(&format!("OS: {}\n", self.os_release));
        r.push_str(&format!("CPU: {}\n", self.cpu_model));
        r.push_str(&format!("Uptime: {}\n", self.uptime));
        r.push_str(&format!("ACPI profile: {}\n", self.platform_profile));
        r.push_str(&format!("ACPI WMI present: {}\n", self.has_acpi_wmi));
        r.push_str(&format!("Platform dir: {}\n", self.platform_dir.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "none".into())));
        r.push_str(&format!("hwmon dir: {}\n", self.hwmon_dir.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "none".into())));
        r.push_str(&format!("EC fan mode: {:?}\n", self.mode));
        r.push_str(&format!(
            "Keyboard RGB: {} writable={}\n",
            self.kbd_dev
                .as_ref()
                .map(|d| format!("{} ({:?})", d.path.display(), d.protocol))
                .unwrap_or_else(|| "not detected".into()),
            self.kbd_writable
        ));
        r.push_str(&format!("Fans RPM: {:?}\n", self.fans));
        r.push_str(&format!("Temps C: {:?}\n", self.temps));
        r.push_str(&format!(
            "GPU: {:?} ({:?} C, {:?}%, {:?} W / limit {:?} W)\n",
            self.gpu.name, self.gpu.temp, self.gpu.util, self.gpu.power, self.gpu.power_limit
        ));
        r.push_str(&format!("CPU package power: {:?} W\n", self.cpu_power_w));
        r.push_str(&format!("Charge limit slider: {} (battery {}%)\n", self.limit, self.bat_cap.map_or("?".into(), |v| v.to_string())));
        r.push_str("Display outputs:\n");
        for o in &self.outputs {
            let modes: Vec<String> = o.modes.iter().map(|m| format!("{}x{}@{}", m.width, m.height, m.hz)).collect();
            r.push_str(&format!("  {} enabled={} connected={} modes=[{}]\n", o.name, o.enabled, o.connected, modes.join(", ")));
        }
        r.push_str("hwmon:\n");
        for n in &self.hwmon_names {
            r.push_str(&format!("  {n}\n"));
        }
        r.push_str("Recent logs:\n");
        for l in &self.logs {
            r.push_str(&format!("  {l}\n"));
        }
        match fs::write(&self.diag_export_path, r) {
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
            .args(["ls-remote", "--tags", REPO_TAGS_URL])
            .output();
        match out {
            Ok(o) if o.status.success() => {
                let mut tags: Vec<String> = String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(|l| l.split('/').last().map(|t| t.to_string()))
                    .filter(|t| !t.ends_with("^{}"))
                    .collect();
                tags.sort_by(|a, b| compare_versions(a, b));
                let Some(latest) = tags.last() else {
                    self.update_status = format!("v{} | no tags found", env!("CARGO_PKG_VERSION"));
                    return;
                };
                let current = env!("CARGO_PKG_VERSION");
                self.update_status = match compare_versions(latest, current) {
                    std::cmp::Ordering::Greater => {
                        format!("v{current} installed · {latest} available")
                    }
                    std::cmp::Ordering::Equal => format!("v{current} is up to date ({latest})"),
                    std::cmp::Ordering::Less => {
                        format!("v{current} is newer than latest tag {latest}")
                    }
                };
            }
            _ => {
                self.update_status =
                    format!("v{} | unable to reach remote", env!("CARGO_PKG_VERSION"));
            }
        }
    }

    /// One-shot sync of slider/selector state from live hardware so the UI
    /// reflects reality instead of stale config defaults.
    fn sync_controls_from_hardware(&mut self) {
        if self.hw_synced {
            return;
        }
        self.hw_synced = true;

        if let Some(d) = self.platform_dir.clone() {
            if let Some(pct) = read_fan_custom_pct(&d) {
                self.speed = pct.clamp(CURVE_FLOOR_PCT, 100);
            }
            if let Some(v) = num(d.join("charge_limit")) {
                self.limit = v.clamp(60, 100);
            }
            if let Some(v) = num(d.join("gpu_boost")) {
                self.gpu_boost = v;
                self.gpu_boost_sel = v;
                self.cfg.gpu_boost_mode = v;
            }
        }
        if let Some(bl) = self.backlight_dir.clone() {
            if let (Some(cur), Some(max)) = (num(bl.join("brightness")), num(bl.join("max_brightness"))) {
                if max > 0 {
                    self.brightness_pct = ((cur * 100) / max).clamp(5, 100);
                }
            }
        }
        if let Some(kb) = self.kbd_dir.clone() {
            self.kbd_brightness = num(kb.join("brightness")).unwrap_or(0);
            self.kbd_max_brightness = num(kb.join("max_brightness")).unwrap_or(100).max(1);
        }
        if let Some(w) = read_rapl_limit_w() {
            self.tdp_slider = w.clamp(10, 125);
            self.cfg.cpu_power_limit_w = self.tdp_slider;
        }
        self.cfg.cpu_boost = read_boost_enabled();
    }

    fn refresh(&mut self) {
        let now = Instant::now();

        // --- Cheap sysfs discovery, every second ---
        self.platform_dir = detect_platform_dir();
        self.hwmon_dir = detect_hwmon(self.platform_dir.as_deref());
        self.bat_dir = detect_battery_dir();
        self.backlight_dir = detect_backlight_dir();
        self.kbd_dir = detect_kbd_backlight_dir();
        self.ac_online = detect_ac_online();
        self.hwmon_names = read_hwmon_names();
        self.connectors = read_connectors();
        self.uptime = read_uptime_str();

        if self.cpu_model.is_empty() {
            self.cpu_model = read_cpu_model();
            self.os_release = read_os_release();
            self.kernel_ver = read_kernel_version();
            self.bios_ver = read_dmi("bios_version");
            let vendor = read_dmi("sys_vendor");
            let product = read_dmi("product_name");
            self.board_name = if product.to_lowercase().contains(&vendor.to_lowercase()) {
                product
            } else {
                format!("{vendor} {product}")
            };
            self.ssd_info = read_ssd_info();
        }

        // Journalctl is relatively expensive; load once, then only refresh
        // while the Diagnostics tab is open (every ~5 s).
        let logs_due = self
            .last_logs
            .map_or(true, |t| now.duration_since(t) >= Duration::from_secs(5));
        if logs_due && (self.logs.is_empty() || self.tab == Tab::Diagnostics) {
            self.logs = read_recent_logs();
            self.last_logs = Some(now);
        }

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

        // CPU utilization delta.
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

        // Fans and temperatures (needed by the curve engine every second).
        let read_hw = |f: &str| self.hwmon_dir.as_ref().and_then(|b| num(b.join(f)));
        self.fans = [read_hw("fan1_input"), read_hw("fan2_input")];
        self.temps = [read_hw("temp1_input"), read_hw("temp2_input")]
            .map(|t| t.map(|v| if v > 200 { v / 1000 } else { v }));

        // GPU telemetry spawns nvidia-smi; throttle to every 3 s.
        if self
            .last_gpu
            .map_or(true, |t| now.duration_since(t) >= Duration::from_secs(3))
        {
            self.gpu = read_gpu_full();
            self.last_gpu = Some(now);
        }

        // Display modes spawn kscreen-doctor; throttle to every 5 s and allow
        // immediate rescan after an apply (last_outputs set to None).
        if self
            .last_outputs
            .map_or(true, |t| now.duration_since(t) >= Duration::from_secs(5))
        {
            self.outputs = read_kscreen_outputs();
            if !self.display_inited {
                if let Some((idx, out)) = self
                    .outputs
                    .iter()
                    .enumerate()
                    .find(|(_, o)| o.enabled && o.current.is_some())
                    .or_else(|| self.outputs.iter().enumerate().find(|(_, o)| o.connected))
                {
                    self.selected_output = idx;
                    self.selected_mode = out.current.unwrap_or(0);
                    self.display_inited = true;
                }
            } else {
                self.selected_output = self.selected_output.min(self.outputs.len().saturating_sub(1));
                if let Some(out) = self.outputs.get(self.selected_output) {
                    self.selected_mode = self.selected_mode.min(out.modes.len().saturating_sub(1));
                }
            }
            self.last_outputs = Some(now);
        }

        // Keyboard RGB HID interface scan (sysfs reads; throttle to 5 s).
        if self
            .kbd_scan_at
            .map_or(true, |t| now.duration_since(t) >= Duration::from_secs(5))
        {
            self.kbd_dev = kbd::find_device();
            self.kbd_writable = self.kbd_dev.as_ref().map_or(false, kbd::is_writable);
            self.kbd_scan_at = Some(now);
        }

        // Restore the last keyboard state once per launch, but only if the
        // user has explicitly applied an RGB setting before. Opening the app
        // on a fresh install must not change keyboard lighting.
        if !self.kbd_restore_done && self.kbd_writable && self.cfg.rgb_applied {
            let _ = self.push_keyboard_rgb();
            self.kbd_restore_done = true;
        }

        // CPU package power: RAPL energy counter is cumulative and root-only.
        // Sample the counter through the helper every 2 s and convert the
        // delta over elapsed time into watts.
        if self.helper_ver >= Some(2)
            && self
                .last_energy
                .map_or(true, |t| now.duration_since(t) >= Duration::from_secs(2))
        {
            if let Ok(s) = self.run_helper(&["energy"]) {
                if let Ok(uj) = s.trim().parse::<u64>() {
                    if let (Some(prev), Some(prev_t)) = (self.prev_energy_uj, self.prev_energy_at)
                    {
                        let dt = now.duration_since(prev_t).as_secs_f64();
                        if dt > 0.0 {
                            let mut delta = uj as f64 - prev as f64;
                            if delta < 0.0 {
                                let max = read_trim(
                                    "/sys/class/powercap/intel-rapl:0/max_energy_range_uj",
                                )
                                .and_then(|v| v.parse::<u64>().ok())
                                .unwrap_or(u64::MAX);
                                delta += max as f64;
                            }
                            self.cpu_power_w = Some((delta / 1_000_000.0 / dt) as f32);
                        }
                    }
                    self.prev_energy_uj = Some(uj);
                    self.prev_energy_at = Some(now);
                }
            }
            self.last_energy = Some(now);
        }

        self.hybrid_mode = if self.gpu.name.is_some() && Path::new("/sys/class/drm/card1").exists()
        {
            "Hybrid (iGPU + dGPU)".into()
        } else if self.gpu.name.is_some() {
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
            let design = num(b.join("charge_full_design"))
                .or_else(|| num(b.join("energy_full_design")));
            self.bat_health_pct = match (full, design) {
                (Some(f), Some(d)) if d > 0 => Some((f * 100 / d).clamp(0, 100)),
                _ => None,
            };
            self.bat_wear_pct = self.bat_health_pct.map(|h| (100 - h).clamp(0, 100));
        }

        self.platform_profile = read_trim("/sys/firmware/acpi/platform_profile")
            .unwrap_or_else(|| "unavailable".into());
        self.mode = self
            .platform_dir
            .as_ref()
            .and_then(|d| num(d.join("fan_mode")));

        self.sync_controls_from_hardware();

        // Automatic ACPI profile switching (only on firmware that exposes it).
        if self.cfg.auto_profile_switch && self.has_platform_profile {
            let target = if self.ac_online == Some(false) {
                "low-power"
            } else {
                "balanced"
            };
            if self.platform_profile != target {
                if self.run_helper(&["profile", target]).is_ok() {
                    self.platform_profile = target.to_string();
                }
            }
        }

        // Thermal guard: if the EC is in Fixed mode and temperatures are
        // dangerous, hand control back to EC Normal mode. Latch until cool to
        // avoid fighting the user/software curve every second.
        let hottest = [self.temps[0], self.temps[1], self.gpu.temp]
            .into_iter()
            .flatten()
            .max();

        if let Some(hot) = hottest {
            if hot < THERMAL_CLEAR_C {
                self.thermal_latch = false;
            }
            if hot >= THERMAL_GUARD_C && self.mode == Some(5) && !self.thermal_latch {
                if self.run_helper(&["mode", "0"]).is_ok() {
                    self.mode = Some(0);
                    self.fan_mode_kind = FanModeKind::Auto;
                    self.thermal_latch = true;
                    self.last_curve_sent = None;
                    self.message = format!(
                        "Thermal guard: {hot} C reached, returned fans to EC Auto (Normal)."
                    );
                    self.message_ok = false;
                }
            }

            self.history.push(hot as f32);
            if self.history.len() > 120 {
                self.history.remove(0);
            }

            // Software curve: evaluate CPU/GPU curves and drive Fixed mode.
            // Only one duty value is exposed by the EC, so the highest target
            // wins (and the GPU curve is only used when separately enabled).
            if self.fan_mode_kind == FanModeKind::Curve
                && !self.thermal_latch
                && self.helper_ver.is_some()
                && self.has_custom_fan
                && self.has_fan_mode
            {
                let cpu_t = self.temps[0].unwrap_or(hot) as f32;
                let target = if self.cfg.independent_fans {
                    let gpu_t = self.gpu.temp.or(self.temps[1]).unwrap_or(hot) as f32;
                    eval_curve(&self.cfg.fan_curve_cpu, cpu_t)
                        .max(eval_curve(&self.cfg.fan_curve_gpu, gpu_t))
                } else {
                    eval_curve(&self.cfg.fan_curve_cpu, cpu_t)
                };
                let snapped = ((target.round() as i64 / 5) * 5).clamp(CURVE_FLOOR_PCT, 100);
                if self.last_curve_sent != Some(snapped) {
                    if self.run_helper(&["speed", &snapped.to_string()]).is_ok() {
                        self.last_curve_sent = Some(snapped);
                        self.mode = Some(5);
                    }
                }
            }
        }

        self.last = Some(now);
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

    fn helper_status_line(&self, ui: &mut egui::Ui) {
        match self.helper_ver {
            Some(v) => {
                ui.colored_label(OK, format!("Root helper installed: {HELPER_PATH} (v{v})"));
            }
            None => {
                ui.colored_label(
                    ERR,
                    format!("Root helper not found at {HELPER_PATH}. Run: bash scripts/install-gacc16.sh"),
                );
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if self.minimize_on_start {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            self.minimize_on_start = false;
        }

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
            egui::ScrollArea::vertical().show(ui, |ui| self.render_content(ui));
        });

        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

impl App {
    fn render_content(&mut self, ui: &mut egui::Ui) {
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
                                let g = match (self.gpu.temp, self.gpu.util, self.gpu.power) {
                                    (Some(t), Some(u), Some(w)) => {
                                        format!("{t} C · {u}% · {w:.1} W")
                                    }
                                    (Some(t), Some(u), None) => format!("{t} C · {u}%"),
                                    _ => "N/A".into(),
                                };
                                ui.label(g);
                                ui.end_row();

                                ui.label("RAM");
                                ui.label(format!(
                                    "{:.1} / {:.1} GB",
                                    self.mem_used_gb, self.mem_total_gb
                                ));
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
                        self.helper_status_line(ui);
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for (kind, name) in [
                                (FanModeKind::Auto, "Auto"),
                                (FanModeKind::Quiet, "Quiet"),
                                (FanModeKind::Performance, "Performance"),
                                (FanModeKind::Manual, "Manual"),
                                (FanModeKind::Curve, "Curve"),
                            ] {
                                if ui
                                    .selectable_label(self.fan_mode_kind == kind, name)
                                    .clicked()
                                {
                                    self.fan_mode_kind = kind;
                                    self.cfg.saved_fan_preset = name.to_string();
                                    match kind.hw_mode() {
                                        Some(m) if self.has_fan_mode => {
                                            self.set_cmd(&["mode", &m.to_string()]);
                                            self.mode = Some(m);
                                        }
                                        _ => {}
                                    }
                                    if kind == FanModeKind::Manual {
                                        self.apply_manual_fan_speed();
                                    }
                                    if kind == FanModeKind::Curve {
                                        self.last_curve_sent = None;
                                        self.persist_quiet();
                                    } else if kind != FanModeKind::Manual {
                                        self.persist_quiet();
                                    }
                                }
                            }
                        });
                        if let Some(m) = self.mode {
                            let name = match m {
                                0 => "Normal/Auto",
                                1 => "Silent",
                                2 => "Gaming",
                                3 => "Custom",
                                4 => "Auto(custom)",
                                5 => "Fixed",
                                _ => "Unknown",
                            };
                            ui.label(RichText::new(format!("EC fan mode: {name} ({m})")).weak());
                        }
                        if self.thermal_latch {
                            ui.colored_label(WARN, "Thermal guard active — fans returned to EC Auto. They can be re-controlled after temperatures drop below 80 C.");
                        }
                        ui.separator();

                        egui::Grid::new("fans_grid")
                            .num_columns(3)
                            .spacing([24.0, 8.0])
                            .show(ui, |ui| {
                                for i in 0..2 {
                                    ui.label(format!("Fan {}", i + 1));
                                    let rpm =
                                        self.fans[i].map_or("-".into(), |v| format!("{v} RPM"));
                                    let temp =
                                        self.temps[i].map_or("-".into(), |v| format!("{v} C"));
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
                        painter.rect_stroke(
                            rect,
                            4.0_f32,
                            egui::Stroke::new(1.0_f32, Color32::DARK_GRAY),
                        );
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
                                            - rect.height()
                                                * ((t - 30.0) / 70.0).clamp(0.0, 1.0),
                                    )
                                })
                                .collect();
                            painter.add(egui::Shape::line(
                                pts,
                                egui::Stroke::new(2.0_f32, ICE),
                            ));
                        }
                        ui.separator();

                        ui.add_enabled_ui(self.has_custom_fan && self.has_fan_mode, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Slider::new(&mut self.speed, CURVE_FLOOR_PCT..=100)
                                        .step_by(5.0)
                                        .suffix("%"),
                                );
                                if ui.button("Set fixed speed").clicked() {
                                    self.apply_manual_fan_speed();
                                }
                            });
                        });
                        if !self.has_custom_fan || !self.has_fan_mode {
                            ui.colored_label(WARN, "Fixed/custom fan control is not exposed by the driver on this machine.");
                        }

                        ui.checkbox(
                            &mut self.cfg.independent_fans,
                            "Separate CPU/GPU curves (the higher target is applied)",
                        );

                        ui.label(RichText::new("Fan curve — CPU").strong());
                        ui.label(RichText::new("Points should rise left-to-right; the app sorts them when evaluating.").weak());
                        let mut reset_curves = false;
                        for pt in &mut self.cfg.fan_curve_cpu {
                            ui.horizontal(|ui| {
                                ui.add(egui::Slider::new(&mut pt.temp_c, 30.0..=100.0).suffix(" C"));
                                ui.add(egui::Slider::new(&mut pt.duty_pct, 0.0..=100.0).suffix("%"));
                            });
                        }
                        if self.cfg.independent_fans {
                            ui.label(RichText::new("Fan curve — GPU").strong());
                            for pt in &mut self.cfg.fan_curve_gpu {
                                ui.horizontal(|ui| {
                                    ui.add(egui::Slider::new(&mut pt.temp_c, 30.0..=100.0).suffix(" C"));
                                    ui.add(egui::Slider::new(&mut pt.duty_pct, 0.0..=100.0).suffix("%"));
                                });
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Reset curves to defaults").clicked() {
                                reset_curves = true;
                            }
                            if ui.button("Save profile").clicked() {
                                self.save_config_to(&config_file_path());
                            }
                            if ui.button("Load profile").clicked() {
                                self.load_config_from(&config_file_path(), true);
                            }
                        });
                        if reset_curves {
                            self.cfg.fan_curve_cpu = AppConfig::default().fan_curve_cpu;
                            self.cfg.fan_curve_gpu = AppConfig::default().fan_curve_gpu;
                            self.message = "Curves reset to defaults (remember to Save).".into();
                            self.message_ok = true;
                        }
                    }

                    Tab::Profiles => {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Quiet").clicked() {
                                self.apply_profile_preset(PerfProfile::Quiet);
                            }
                            if ui.button("Balanced").clicked() {
                                self.apply_profile_preset(PerfProfile::Balanced);
                            }
                            if ui.button("Performance").clicked() {
                                self.apply_profile_preset(PerfProfile::Performance);
                            }
                            if ui.button("Gaming").clicked() {
                                self.apply_profile_preset(PerfProfile::Gaming);
                            }
                            if ui.button("Custom").clicked() {
                                self.perf_profile = PerfProfile::Custom;
                                self.cfg.saved_profile = "Custom".into();
                                self.persist_quiet();
                            }
                        });
                        ui.label(format!("Selected profile: {}", self.perf_profile.label()));
                        ui.separator();

                        // CPU boost
                        let boost_text = if self.has_cpu_boost {
                            "CPU boost / Turbo enabled"
                        } else {
                            "CPU boost control unavailable"
                        };
                        let resp = ui.add_enabled(
                            self.has_cpu_boost,
                            egui::Checkbox::new(&mut self.cfg.cpu_boost, boost_text),
                        );
                        if resp.changed() {
                            let on = self.cfg.cpu_boost;
                            match self.run_helper(&["boost", if on { "1" } else { "0" }]) {
                                Ok(_) => {
                                    self.message = format!("CPU boost {}", if on { "enabled" } else { "disabled" });
                                    self.message_ok = true;
                                    self.persist_quiet();
                                }
                                Err(e) => {
                                    self.cfg.cpu_boost = !on;
                                    self.message = self.helper_error_hint(&["boost"], e);
                                    self.message_ok = false;
                                }
                            }
                        }

                        // CPU sustained power limit (RAPL PL1)
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Slider::new(&mut self.tdp_slider, 10..=125)
                                    .text("CPU sustained power (PL1)")
                                    .suffix(" W"),
                            );
                            if ui.button("Apply CPU limit").clicked() {
                                let w = self.tdp_slider;
                                match self.run_helper(&["tdp", &w.to_string()]) {
                                    Ok(_) => {
                                        self.cfg.cpu_power_limit_w = w;
                                        self.persist_quiet();
                                        self.message = format!("CPU long-term power limit set to {w} W");
                                        self.message_ok = true;
                                    }
                                    Err(e) => {
                                        self.message = self.helper_error_hint(&["tdp"], e);
                                        self.message_ok = false;
                                    }
                                }
                            }
                        });
                        if let Some(w) = read_rapl_limit_w() {
                            ui.label(RichText::new(format!("Current RAPL PL1 limit: {w} W")).weak());
                        }

                        ui.separator();

                        // GPU telemetry + EC Dynamic Boost
                        ui.label(RichText::new("GPU power").strong());
                        let limit_txt = match (self.gpu.power_limit, self.gpu.power_min, self.gpu.power_max) {
                            (Some(l), Some(lo), Some(hi)) => {
                                format!("Current draw {:.1} W · limit {:.0} W (allowed {:.0}-{:.0} W via nvidia-smi)",
                                    self.gpu.power.unwrap_or(0.0), l, lo, hi)
                            }
                            (Some(l), _, _) => format!("Current draw {:.1} W · limit {l:.0} W", self.gpu.power.unwrap_or(0.0)),
                            _ => "GPU power telemetry unavailable (nvidia-smi missing?)".into(),
                        };
                        ui.label(limit_txt);
                        ui.label(RichText::new(
                            "On GeForce laptop GPUs nvidia-smi cannot change the power limit; \
                             the EC Dynamic Boost level below is the firmware-supported control.",
                        ).weak());

                        ui.horizontal(|ui| {
                            egui::ComboBox::from_label("GPU Boost (EC)")
                                .selected_text(format!("Level {}", self.gpu_boost_sel))
                                .show_ui(ui, |ui| {
                                    for lvl in 0..=3_i64 {
                                        ui.selectable_value(
                                            &mut self.gpu_boost_sel,
                                            lvl,
                                            format!("Level {lvl}"),
                                        );
                                    }
                                });
                            if ui.button("Apply GPU boost").clicked() {
                                let lvl = self.gpu_boost_sel;
                                match self.run_helper(&["gpu-boost", &lvl.to_string()]) {
                                    Ok(_) => {
                                        self.gpu_boost = lvl;
                                        self.cfg.gpu_boost_mode = lvl;
                                        self.persist_quiet();
                                        self.message = format!("GPU Dynamic Boost level {lvl} set");
                                        self.message_ok = true;
                                    }
                                    Err(e) => {
                                        self.message = self.helper_error_hint(&["gpu-boost"], e);
                                        self.message_ok = false;
                                    }
                                }
                            }
                        });
                        ui.label(RichText::new(format!("Current EC gpu_boost: {}", self.gpu_boost)).weak());

                        ui.separator();
                        if self.has_platform_profile {
                            ui.label(format!("ACPI platform profile: {}", self.platform_profile));
                        } else {
                            ui.label(RichText::new(
                                "ACPI platform_profile is not exposed by firmware on this model; \
                                 preset buttons control the EC fan mode only.",
                            ).weak());
                        }
                    }

                    Tab::Gpu => {
                        egui::Grid::new("gpu_grid")
                            .num_columns(2)
                            .spacing([24.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("GPU");
                                ui.label(self.gpu.name.as_deref().unwrap_or("N/A"));
                                ui.end_row();
                                ui.label("Driver");
                                ui.label(self.gpu.driver.as_deref().unwrap_or("N/A"));
                                ui.end_row();
                                ui.label("Temperature");
                                ui.label(self.gpu.temp.map_or("N/A".into(), |v| format!("{v} C")));
                                ui.end_row();
                                ui.label("Utilization");
                                ui.label(self.gpu.util.map_or("N/A".into(), |v| format!("{v}%")));
                                ui.end_row();
                                ui.label("VRAM");
                                let vram = match (self.gpu.vram_used, self.gpu.vram_total) {
                                    (Some(u), Some(t)) => format!("{u} / {t} MiB"),
                                    _ => "N/A".into(),
                                };
                                ui.label(vram);
                                ui.end_row();
                                ui.label("Clock");
                                ui.label(self.gpu.clk.map_or("N/A".into(), |v| format!("{v} MHz")));
                                ui.end_row();
                                ui.label("Power");
                                ui.label(self.gpu.power.map_or("N/A".into(), |v| format!("{v:.1} W")));
                                ui.end_row();
                                ui.label("Power limit");
                                ui.label(self.gpu.power_limit.map_or("N/A".into(), |v| format!("{v:.0} W")));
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
                        if self.gpu.procs.is_empty() {
                            ui.label(RichText::new("No compute processes reported.").weak());
                        }
                        for p in &self.gpu.procs {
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
                        if self.has_charge_limit {
                            ui.horizontal(|ui| {
                                for preset in [60_i64, 80, 100] {
                                    if ui.button(format!("{preset}%")).clicked() {
                                        self.limit = preset;
                                        self.cfg.saved_charge_limit = preset;
                                        self.set_cmd(&["limit", &preset.to_string()]);
                                        self.persist_quiet();
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.add(egui::Slider::new(&mut self.limit, 60..=100).suffix("%"));
                                if ui.button("Apply limit").clicked() {
                                    let v = self.limit;
                                    self.cfg.saved_charge_limit = v;
                                    self.set_cmd(&["limit", &v.to_string()]);
                                    self.persist_quiet();
                                }
                            });
                            ui.label(RichText::new(
                                "The helper enables custom charging mode automatically.",
                            ).weak());
                        } else {
                            ui.colored_label(WARN, "Charge limit node not exposed by the driver on this machine.");
                        }
                    }

                    Tab::Display => {
                        ui.add_enabled_ui(self.backlight_dir.is_some(), |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Slider::new(&mut self.brightness_pct, 5..=100)
                                        .suffix("%"),
                                );
                                if ui.button("Apply brightness").clicked() {
                                    let v = self.brightness_pct;
                                    self.set_cmd(&["brightness", &v.to_string()]);
                                }
                            });
                        });
                        if self.backlight_dir.is_none() {
                            ui.colored_label(WARN, "No writable backlight device detected.");
                        }
                        ui.separator();

                        if !self.outputs.is_empty() {
                            let out_names: Vec<String> =
                                self.outputs.iter().map(|o| o.name.clone()).collect();
                            let current_out = self
                                .outputs
                                .get(self.selected_output)
                                .map(|o| o.name.as_str())
                                .unwrap_or("");
                            ui.horizontal(|ui| {
                                egui::ComboBox::from_label("Output")
                                    .selected_text(current_out)
                                    .show_ui(ui, |ui| {
                                        for (i, name) in out_names.iter().enumerate() {
                                            if ui
                                                .selectable_value(&mut self.selected_output, i, name)
                                                .clicked()
                                            {
                                                if let Some(o) = self.outputs.get(i) {
                                                    self.selected_mode = o.current.unwrap_or(0);
                                                }
                                            }
                                        }
                                    });

                                let mode_labels: Vec<String> = self
                                    .outputs
                                    .get(self.selected_output)
                                    .map(|o| {
                                        o.modes
                                            .iter()
                                            .map(|m| {
                                                format!(
                                                    "{}x{}@{}Hz{}",
                                                    m.width,
                                                    m.height,
                                                    m.hz.round() as i64,
                                                    if m.current { " (current)" } else { "" }
                                                )
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                let selected_label = mode_labels
                                    .get(self.selected_mode)
                                    .cloned()
                                    .unwrap_or_else(|| "No modes".into());
                                egui::ComboBox::from_label("Mode")
                                    .selected_text(selected_label)
                                    .show_ui(ui, |ui| {
                                        for (i, label) in mode_labels.iter().enumerate() {
                                            ui.selectable_value(&mut self.selected_mode, i, label);
                                        }
                                    });

                                if ui.button("Apply mode").clicked() {
                                    if let Some(out) = self.outputs.get(self.selected_output) {
                                        if let Some(mode) = out.modes.get(self.selected_mode) {
                                            let target =
                                                format!("{}.mode.{}", out.name, mode.id);
                                            match Command::new("kscreen-doctor")
                                                .args([
                                                    format!("output.{target}"),
                                                ])
                                                .output()
                                            {
                                                Ok(o) if o.status.success() => {
                                                    self.message = format!(
                                                        "Display mode set: {}x{}@{}",
                                                        mode.width, mode.height, mode.hz
                                                    );
                                                    self.message_ok = true;
                                                    self.last_outputs = None;
                                                }
                                                Ok(o) => {
                                                    let e = String::from_utf8_lossy(&o.stderr)
                                                        .trim()
                                                        .to_string();
                                                    self.message = if e.is_empty() {
                                                        format!("kscreen-doctor failed ({})", o.status)
                                                    } else {
                                                        e
                                                    };
                                                    self.message_ok = false;
                                                }
                                                Err(e) => {
                                                    self.message = format!(
                                                        "kscreen-doctor unavailable: {e}"
                                                    );
                                                    self.message_ok = false;
                                                }
                                            }
                                        }
                                    }
                                }
                            });
                            ui.label(RichText::new("Mode changes are applied through kscreen-doctor (KDE Plasma).").weak());
                        } else {
                            ui.colored_label(
                                WARN,
                                "kscreen-doctor not available or no outputs reported; \
                                 install kscreen (KDE) for resolution/refresh control.",
                            );
                        }

                        ui.separator();
                        ui.label(RichText::new("DRM connectors").strong());
                        for d in &self.connectors {
                            let state = if d.connected { "connected" } else { "disconnected" };
                            ui.monospace(format!("{}  {state}  {}", d.name, d.resolution));
                        }
                    }

                    Tab::Keyboard => {
                        // ---- USB HID RGB keyboard (Gigabyte A16 CVH/CTH) ----
                        let rgb_present = self.kbd_dev.is_some();
                        match &self.kbd_dev {
                            Some(dev) => {
                                let proto = match dev.protocol {
                                    kbd::Protocol::Vendor => "vendor effects · usage page FF01",
                                    kbd::Protocol::LampArray => "HID LampArray · usage page 0x59",
                                };
                                ui.colored_label(
                                    OK,
                                    format!("RGB keyboard: {} ({proto})", dev.path.display()),
                                );
                                if !self.kbd_writable {
                                    ui.colored_label(
                                        WARN,
                                        "Node found but not writable — run the updated installer \
                                         to install the udev rule, then re-plug the keyboard or \
                                         log out/in.",
                                    );
                                }
                            }
                            None => {
                                ui.colored_label(
                                    WARN,
                                    "No Gigabyte USB-HID RGB keyboard (0414:8104/8105) detected.",
                                );
                            }
                        }

                        ui.add_enabled_ui(rgb_present, |ui| {
                            ui.horizontal(|ui| {
                                let effects = ["Static", "Breathing", "Wave", "Off"];
                                egui::ComboBox::from_label("Effect")
                                    .selected_text(&self.cfg.saved_rgb_effect)
                                    .show_ui(ui, |ui| {
                                        for e in effects {
                                            ui.selectable_value(
                                                &mut self.cfg.saved_rgb_effect,
                                                e.to_string(),
                                                e,
                                            );
                                        }
                                    });
                                if self.kbd_dev.as_ref().map(|d| d.protocol)
                                    == Some(kbd::Protocol::Vendor)
                                {
                                    ui.add(
                                        egui::Slider::new(&mut self.cfg.rgb_speed, 1..=10)
                                            .text("Speed (1 fast – 10 slow)"),
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.cfg.rgb_brightness,
                                        0..=100,
                                    )
                                    .suffix("%")
                                    .text("Brightness"),
                                );
                                ui.label("Color");
                                ui.color_edit_button_srgb(&mut self.cfg.saved_rgb_color);
                            });
                            ui.horizontal(|ui| {
                                if ui.button("Apply").clicked() {
                                    self.apply_keyboard_rgb();
                                }
                                if ui.button("Turn off").clicked() {
                                    self.cfg.saved_rgb_effect = "Off".to_string();
                                    self.apply_keyboard_rgb();
                                }
                            });
                        });

                        if let Some(dev) = &self.kbd_dev {
                            match dev.protocol {
                                kbd::Protocol::Vendor => ui.label(RichText::new(
                                    "Effects run in keyboard firmware. Color is matched to the \
                                     firmware's 8-color palette.",
                                ).weak()),
                                kbd::Protocol::LampArray => ui.label(RichText::new(
                                    "LampArray interface supports static full-RGB color; \
                                     breathing/wave require the vendor interface.",
                                ).weak()),
                            };
                        }

                        ui.separator();

                        // ---- sysfs keyboard backlight (other models) ----
                        let kbd_available = self.kbd_dir.is_some();
                        ui.add_enabled_ui(kbd_available, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Slider::new(
                                        &mut self.kbd_brightness,
                                        0..=self.kbd_max_brightness,
                                    )
                                    .text("Backlight"),
                                );
                                if ui.button("Apply backlight").clicked() {
                                    let max = self.kbd_max_brightness.max(1);
                                    let pct =
                                        ((self.kbd_brightness as f32 / max as f32) * 100.0) as i64;
                                    self.set_cmd(&["kbd", &pct.clamp(0, 100).to_string()]);
                                }
                            });
                        });
                        if !kbd_available {
                            ui.label(RichText::new(
                                "No keyboard backlight LED under /sys/class/leds on this model; \
                                 RGB is controlled over USB HID above.",
                            ).weak());
                        }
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
                                ui.label(self.gpu.name.as_deref().unwrap_or("N/A"));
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
                                ui.label("GPU Driver");
                                ui.label(self.gpu.driver.as_deref().unwrap_or("N/A"));
                                ui.end_row();
                                ui.label("Root helper");
                                ui.label(match self.helper_ver {
                                    Some(v) => format!("{HELPER_PATH} (v{v})"),
                                    None => "not installed".to_string(),
                                });
                                ui.end_row();
                            });
                        ui.separator();
                        for s in &self.ssd_info {
                            ui.monospace(s);
                        }
                    }

                    Tab::Diagnostics => {
                        self.helper_status_line(ui);
                        ui.add_space(4.0);
                        Self::badge(ui, "Platform dir", self.platform_dir.is_some());
                        Self::badge(ui, "ACPI platform_profile", self.has_platform_profile);
                        Self::badge(ui, "fan_mode", self.has_fan_mode);
                        Self::badge(ui, "fan_custom_speed", self.has_custom_fan);
                        Self::badge(ui, "charge_limit", self.has_charge_limit);
                        Self::badge(ui, "Backlight", self.backlight_dir.is_some());
                        Self::badge(ui, "Keyboard LED", self.kbd_dir.is_some());
                        Self::badge(ui, "Keyboard RGB HID", self.kbd_dev.is_some());
                        Self::badge(ui, "ACPI/WMI", self.has_acpi_wmi);
                        Self::badge(ui, "NVIDIA driver", self.gpu.driver.is_some());
                        Self::badge(ui, "kscreen-doctor", !self.outputs.is_empty());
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
                        if ui
                            .checkbox(&mut self.cfg.dark_theme, "Dark theme")
                            .changed()
                        {
                            self.persist_quiet();
                        }
                        if ui
                            .checkbox(&mut self.cfg.start_minimized, "Start minimized")
                            .on_hover_text("Applies on next launch; restore from the taskbar.")
                            .changed()
                        {
                            if self.cfg.launch_on_login {
                                if let Err(e) = set_autostart(true, self.cfg.start_minimized) {
                                    self.message = e;
                                    self.message_ok = false;
                                }
                            }
                            self.persist_quiet();
                        }
                        let login = ui.checkbox(
                            &mut self.cfg.launch_on_login,
                            "Launch gacc16 when I log in",
                        );
                        if login.changed() {
                            let enabled = self.cfg.launch_on_login;
                            if let Err(e) = set_autostart(enabled, self.cfg.start_minimized) {
                                self.cfg.launch_on_login = !enabled;
                                self.message = format!("Could not update autostart: {e}");
                                self.message_ok = false;
                            } else {
                                self.persist_quiet();
                                self.message = if enabled {
                                    "Autostart entry installed.".into()
                                } else {
                                    "Autostart entry removed.".into()
                                };
                                self.message_ok = true;
                            }
                        }
                        ui.add_enabled_ui(self.has_platform_profile, |ui| {
                            if ui
                                .checkbox(
                                    &mut self.cfg.auto_profile_switch,
                                    "Automatic ACPI profile switching (AC vs battery)",
                                )
                                .changed()
                            {
                                self.persist_quiet();
                            }
                        });
                        if !self.has_platform_profile {
                            ui.label(RichText::new(
                                "Automatic profile switching needs /sys/firmware/acpi/platform_profile, which this firmware does not expose.",
                            ).weak());
                        }
                        ui.label(RichText::new(
                            "A system-tray icon is not included in this build; closing the window exits gacc16.",
                        ).weak());
                        ui.separator();
                        ui.label(format!("Config file: {}", config_file_path().display()));
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut self.import_export_path);
                            if ui.button("Export").clicked() {
                                let p = PathBuf::from(&self.import_export_path);
                                self.save_config_to(&p);
                            }
                            if ui.button("Import").clicked() {
                                let p = PathBuf::from(&self.import_export_path);
                                self.load_config_from(&p, true);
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
    }
}

fn parse_hex_color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    Some([
        u8::from_str_radix(&s[0..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..6], 16).ok()?,
    ])
}

/// `gacc16 --kbd <static|breathing|wave|off> [RRGGBB] [brightness 0-100] [speed 1-10]`
///
/// Exercises the same HID code path as the GUI without opening a window, which
/// is useful for testing and scripting.
fn kbd_cli(args: &[String]) -> ! {
    let effect = match args.first().map(String::as_str) {
        Some("breathing") => kbd::Effect::Breathing,
        Some("wave") => kbd::Effect::Wave,
        Some("off") => kbd::Effect::Off,
        _ => kbd::Effect::Static,
    };
    let rgb = args
        .get(1)
        .and_then(|h| parse_hex_color(h))
        .unwrap_or([72, 196, 240]);
    let brightness = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(80);
    let speed = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(5);

    let Some(dev) = kbd::find_device() else {
        eprintln!("No Gigabyte keyboard HID interface found (0414:8104/8105).");
        std::process::exit(2);
    };
    println!("Using {} ({:?})", dev.path.display(), dev.protocol);
    match kbd::apply(&dev, effect, rgb, brightness, speed) {
        Ok(()) => {
            println!("OK: {} {:02x}{:02x}{:02x} @ {brightness}%", effect.name(), rgb[0], rgb[1], rgb[2]);
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--kbd") {
        kbd_cli(&args[2..]);
    }

    let force_minimized = args.iter().any(|a| a == "--minimized");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([880.0, 680.0]),
        ..Default::default()
    };
    eframe::run_native(
        "gacc16",
        options,
        Box::new(move |_| Ok(Box::new(App::new(force_minimized)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_evaluation_clamps_and_interpolates() {
        let c = AppConfig::default().fan_curve_cpu;
        assert_eq!(eval_curve(&c, 20.0), 25.0); // below first point
        assert_eq!(eval_curve(&c, 100.0), 100.0); // above last
        let mid = eval_curve(&c, 50.0); // between 40/25 and 60/45
        assert!((mid - 35.0).abs() < 0.01);
        assert_eq!(eval_curve(&[], 50.0), 50.0);
    }

    #[test]
    fn curve_evaluation_sorts_unsorted_points() {
        let c = vec![
            CurvePoint { temp_c: 90.0, duty_pct: 100.0 },
            CurvePoint { temp_c: 40.0, duty_pct: 20.0 },
        ];
        assert_eq!(eval_curve(&c, 40.0), 20.0);
        assert_eq!(eval_curve(&c, 90.0), 100.0);
        let mid = eval_curve(&c, 65.0);
        assert!((mid - 60.0).abs() < 0.01);
    }

    #[test]
    fn curve_serialization_roundtrip() {
        let c = vec![
            CurvePoint { temp_c: 40.0, duty_pct: 25.0 },
            CurvePoint { temp_c: 77.0, duty_pct: 88.0 },
        ];
        let s = curve_to_string(&c);
        let back = curve_from_string(&s);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].temp_c, 40.0);
        assert_eq!(back[1].duty_pct, 88.0);
    }

    #[test]
    fn version_comparison_picks_highest_tag() {
        assert_eq!(compare_versions("v0.10.0", "v0.9.0"), std::cmp::Ordering::Greater);
        assert_eq!(compare_versions("0.3.0", "v0.3.0"), std::cmp::Ordering::Equal);
        let mut tags = vec!["v0.1.0".to_string(), "v0.3.0".to_string(), "v0.2.1".to_string()];
        tags.sort_by(|a, b| compare_versions(a, b));
        assert_eq!(tags.last().unwrap(), "v0.3.0");
    }

    #[test]
    fn parses_kscreen_doctor_output() {
        let sample = "\u{1b}[01;32mOutput:\u{1b}[0;0m 1 eDP-1 201806ae-dead\n\
            \t\u{1b}[01;32menabled\u{1b}[0;0m\n\
            \t\u{1b}[01;32mconnected\u{1b}[0;0m\n\
            \tModes:  1:1920x1200@60.02!  2:\u{1b}[01;32m1920x1200@165.01*\u{1b}[0;0m\n";
        let outs = parse_kscreen_doctor(sample);
        assert_eq!(outs.len(), 1);
        let o = &outs[0];
        assert_eq!(o.name, "eDP-1");
        assert!(o.enabled && o.connected);
        assert_eq!(o.modes.len(), 2);
        assert_eq!(o.modes[1].id, 2);
        assert_eq!(o.modes[1].height, 1200);
        assert!((o.modes[1].hz - 165.01).abs() < 0.01);
        assert_eq!(o.current, Some(1));
    }

    #[test]
    fn config_roundtrip_preserves_curves_and_settings() {
        let path = std::env::temp_dir().join(format!(
            "gacc16_test_{}_{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut app = App::default();
        app.cfg.independent_fans = true;
        app.cfg.fan_curve_cpu = vec![CurvePoint { temp_c: 55.0, duty_pct: 66.0 }];
        app.cfg.gpu_boost_mode = 2;
        app.cfg.saved_fan_preset = "Curve".into();
        app.write_config(&path).unwrap();

        let mut loaded = App::default();
        loaded.load_config_from(&path, false);
        assert!(loaded.cfg.independent_fans);
        assert_eq!(loaded.cfg.fan_curve_cpu.len(), 1);
        assert_eq!(loaded.cfg.fan_curve_cpu[0].temp_c, 55.0);
        assert_eq!(loaded.cfg.fan_curve_cpu[0].duty_pct, 66.0);
        assert_eq!(loaded.cfg.gpu_boost_mode, 2);
        assert_eq!(loaded.cfg.saved_fan_preset, "Curve");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn refresh_does_not_panic_with_or_without_hardware() {
        let mut app = App::new(false);
        app.refresh();
        // A second refresh exercises the delta paths.
        app.refresh();
    }

    #[test]
    fn every_tab_renders_without_panic() {
        let mut app = App::new(false);
        app.refresh();
        app.refresh();

        let tabs = [
            Tab::Dashboard,
            Tab::Fans,
            Tab::Profiles,
            Tab::Gpu,
            Tab::Battery,
            Tab::Display,
            Tab::Keyboard,
            Tab::System,
            Tab::Diagnostics,
            Tab::Settings,
        ];
        let ctx = egui::Context::default();
        for tab in tabs {
            app.tab = tab;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100.0, 900.0),
                )),
                ..Default::default()
            };
            // One or two frames so deferred layout/popups settle.
            for _ in 0..2 {
                let _ = ctx.run(input.clone(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.render_content(ui);
                    });
                });
            }
        }
    }
}
