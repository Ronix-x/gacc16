#!/usr/bin/env bash
set -euo pipefail

sudo pacman -S --needed rust base-devel libxkbcommon wayland lm_sensors

dir="$HOME/gacc16"
mkdir -p "$dir/src"

cat > "$dir/Cargo.toml" <<'EOF'
[package]
name = "gacc16"
version = "0.3.0"
edition = "2021"

[dependencies]
eframe = "0.29"

[profile.release]
opt-level = "z"
lto = true
strip = true
EOF

cat > "$dir/src/main.rs" <<'EOF'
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
    Overview,
    Cooling,
    Power,
    Display,
    Diagnostics,
}

#[derive(Default, Clone)]
struct CpuStat {
    idle: u64,
    total: u64,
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

fn read_gpu_stats() -> (Option<i64>, Option<i64>, Option<f32>, Option<i64>) {
    let out = Command::new("nvidia-smi")
        .args([
            "--query-gpu=temperature.gpu,utilization.gpu,power.draw,clocks.current.graphics",
            "--format=csv,noheader,nounits",
        ])
        .output();
    let Ok(o) = out else {
        return (None, None, None, None);
    };
    if !o.status.success() {
        return (None, None, None, None);
    }
    let s = String::from_utf8_lossy(&o.stdout);
    let parts: Vec<&str> = s.trim().split(',').map(|x| x.trim()).collect();
    if parts.len() < 4 {
        return (None, None, None, None);
    }
    (
        parts[0].parse().ok(),
        parts[1].parse().ok(),
        parts[2].parse().ok(),
        parts[3].parse().ok(),
    )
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

#[derive(Default)]
struct App {
    tab: Tab,
    platform_dir: Option<PathBuf>,
    hwmon_dir: Option<PathBuf>,
    bat_dir: Option<PathBuf>,
    backlight_dir: Option<PathBuf>,
    has_platform_profile: bool,
    has_fan_mode: bool,
    has_custom_fan: bool,
    has_charge_limit: bool,
    ac_online: Option<bool>,
    prev_cpu: Option<CpuStat>,
    cpu_util_pct: f32,
    fans: [Option<i64>; 2],
    temps: [Option<i64>; 2],
    gpu_temp: Option<i64>,
    gpu_util: Option<i64>,
    gpu_power_w: Option<f32>,
    gpu_clk_mhz: Option<i64>,
    mem_used_gb: f32,
    mem_total_gb: f32,
    bat_cap: Option<i64>,
    bat_health_pct: Option<i64>,
    bat_status: String,
    platform_profile: String,
    hwmon_names: Vec<String>,
    history: Vec<f32>,
    mode: Option<i64>,
    speed: i64,
    limit: i64,
    brightness_pct: i64,
    ai_preset: String,
    last: Option<Instant>,
    message: String,
    message_ok: bool,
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

    fn apply_preset(&mut self, name: &str, profile: &str, fan_mode: i64) {
        self.ai_preset = name.into();
        let mut applied = Vec::new();
        let mut errors = Vec::new();
        if self.has_platform_profile {
            self.set_cmd(&["profile", profile]);
            if self.message_ok {
                applied.push("profile");
            } else {
                errors.push(self.message.clone());
            }
        }
        if self.has_fan_mode {
            self.set_cmd(&["mode", &fan_mode.to_string()]);
            if self.message_ok {
                applied.push("fan_mode");
            } else {
                errors.push(self.message.clone());
            }
        }
        if errors.is_empty() && !applied.is_empty() {
            self.message = format!("{name} -> {}", applied.join(", "));
            self.message_ok = true;
        } else if applied.is_empty() {
            self.message = format!("{name} saved locally (no sysfs profile/fan hooks exposed yet)");
            self.message_ok = false;
        } else {
            self.message = errors.join(" | ");
            self.message_ok = false;
        }
    }

    fn refresh(&mut self) {
        self.platform_dir = detect_platform_dir();
        self.hwmon_dir = detect_hwmon(self.platform_dir.as_deref());
        self.bat_dir = detect_battery_dir();
        self.backlight_dir = detect_backlight_dir();
        self.ac_online = detect_ac_online();
        self.hwmon_names = read_hwmon_names();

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

        let (gt, gu, gp, gc) = read_gpu_stats();
        self.gpu_temp = gt;
        self.gpu_util = gu;
        self.gpu_power_w = gp;
        self.gpu_clk_mhz = gc;

        let (used, total) = read_mem_gb();
        self.mem_used_gb = used;
        self.mem_total_gb = total;

        if let Some(ref b) = self.bat_dir {
            self.bat_cap = num(b.join("capacity"));
            self.bat_status = read_trim(b.join("status")).unwrap_or_else(|| "Unknown".into());
            let full = num(b.join("charge_full")).or_else(|| num(b.join("energy_full")));
            let design =
                num(b.join("charge_full_design")).or_else(|| num(b.join("energy_full_design")));
            self.bat_health_pct = match (full, design) {
                (Some(f), Some(d)) if d > 0 => Some((f * 100 / d).clamp(0, 100)),
                _ => None,
            };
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

        self.platform_profile = read_trim("/sys/firmware/acpi/platform_profile")
            .unwrap_or_else(|| "unavailable".into());
        self.mode = self
            .platform_dir
            .as_ref()
            .and_then(|d| num(d.join("fan_mode")));

        let hottest = [self.temps[0], self.temps[1], self.gpu_temp]
            .into_iter()
            .flatten()
            .max();
        if let Some(hot) = hottest {
            self.history.push(hot as f32);
            if self.history.len() > 120 {
                self.history.remove(0);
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
        if self
            .last
            .map_or(true, |t| t.elapsed() >= Duration::from_secs(1))
        {
            self.refresh();
        }

        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(RichText::new("gacc16").color(ICE));
                ui.label(RichText::new("Gaming A16 CVH · i7-13th · RTX 5060 · DDR5").weak());
            });
            ui.horizontal_wrapped(|ui| {
                for (t, label) in [
                    (Tab::Overview, "AI Mate"),
                    (Tab::Cooling, "Cooling"),
                    (Tab::Power, "Power Gear"),
                    (Tab::Display, "Visual & RGB"),
                    (Tab::Diagnostics, "Diagnostics"),
                ] {
                    if ui.selectable_label(self.tab == t, label).clicked() {
                        self.tab = t;
                    }
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            match self.tab {
                Tab::Overview => {
                    ui.label(RichText::new("Scenario Presets").strong());
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Quiet / Study").clicked() {
                            self.apply_preset("Quiet / Study", "low-power", 1);
                        }
                        if ui.button("AI Balance").clicked() {
                            self.apply_preset("AI Balance", "balanced", 0);
                        }
                        if ui.button("Turbo Gaming").clicked() {
                            self.apply_preset("Turbo Gaming", "performance", 2);
                        }
                    });
                    if !self.ai_preset.is_empty() {
                        ui.label(format!("Selected preset: {}", self.ai_preset));
                    }
                    ui.separator();
                    egui::Grid::new("ov_grid")
                        .num_columns(2)
                        .spacing([24.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("ACPI Profile");
                            ui.label(&self.platform_profile);
                            ui.end_row();
                            ui.label("CPU Load");
                            ui.label(format!("{:.0}%", self.cpu_util_pct));
                            ui.end_row();
                            ui.label("GPU (RTX 5060)");
                            let gpu_txt = match (
                                self.gpu_temp,
                                self.gpu_util,
                                self.gpu_power_w,
                                self.gpu_clk_mhz,
                            ) {
                                (Some(t), Some(u), Some(w), Some(c)) => {
                                    format!("{t} C · {u}% · {w:.1} W · {c} MHz")
                                }
                                (Some(t), Some(u), Some(w), None) => {
                                    format!("{t} C · {u}% · {w:.1} W")
                                }
                                _ => "unavailable / runtime-suspended".into(),
                            };
                            ui.label(gpu_txt);
                            ui.end_row();
                            ui.label("DDR5 Memory");
                            ui.label(format!(
                                "{:.1} / {:.1} GB",
                                self.mem_used_gb, self.mem_total_gb
                            ));
                            ui.end_row();
                            ui.label("Power / Battery");
                            let ac_str = match self.ac_online {
                                Some(true) => "AC plugged",
                                Some(false) => "On battery",
                                None => "AC unknown",
                            };
                            let bat_str = self.bat_cap.map_or("N/A".into(), |c| {
                                let h = self
                                    .bat_health_pct
                                    .map_or(String::new(), |p| format!(" · health {p}%"));
                                format!("{c}% ({}){h}", self.bat_status)
                            });
                            ui.label(format!("{ac_str} · {bat_str}"));
                            ui.end_row();
                        });
                }
                Tab::Cooling => {
                    egui::Grid::new("fans")
                        .num_columns(3)
                        .spacing([24.0, 8.0])
                        .show(ui, |ui| {
                            for i in 0..2 {
                                ui.label(format!("Fan {}", i + 1));
                                let rpm = self.fans[i].map_or("-".into(), |v| format!("{v} RPM"));
                                let temp = self.temps[i].map_or("-".into(), |v| format!("{v} C"));
                                ui.label(RichText::new(rpm).size(18.0));
                                ui.label(RichText::new(temp).size(18.0));
                                ui.end_row();
                            }
                        });
                    let (r, painter) = ui.allocate_painter(
                        egui::vec2(ui.available_width(), 86.0),
                        egui::Sense::hover(),
                    );
                    let rect = r.rect;
                    painter.rect_stroke(
                        rect,
                        4.0,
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
                                        - rect.height() * ((t - 30.0) / 70.0).clamp(0.0, 1.0),
                                )
                            })
                            .collect();
                        painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0_f32, ICE)));
                    }
                    ui.separator();
                    ui.add_enabled_ui(self.has_fan_mode, |ui| {
                        ui.horizontal(|ui| {
                            for (n, name) in [(1, "Silent"), (0, "Normal"), (2, "Gaming")] {
                                if ui.selectable_label(self.mode == Some(n), name).clicked() {
                                    self.set_cmd(&["mode", &n.to_string()]);
                                }
                            }
                        });
                    });
                    ui.add_enabled_ui(self.has_custom_fan && self.has_fan_mode, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Slider::new(&mut self.speed, 40..=100)
                                    .step_by(5.0)
                                    .suffix("%"),
                            );
                            if ui.button("Set fixed speed").clicked() {
                                self.set_cmd(&["speed", &self.speed.to_string()]);
                            }
                        });
                    });
                    if !self.has_fan_mode {
                        ui.colored_label(
                            WARN,
                            "Fan mode sysfs not exposed by current kernel module.",
                        );
                    }
                }
                Tab::Power => {
                    ui.add_enabled_ui(self.has_charge_limit, |ui| {
                        ui.label("Battery Charge Limit");
                        ui.horizontal(|ui| {
                            ui.add(egui::Slider::new(&mut self.limit, 60..=100).suffix("%"));
                            if ui.button("Set limit").clicked() {
                                self.set_cmd(&["limit", &self.limit.to_string()]);
                            }
                        });
                    });
                    if !self.has_charge_limit {
                        ui.colored_label(
                            WARN,
                            "Charge threshold sysfs not exposed; check Diagnostics tab.",
                        );
                    }
                    ui.separator();
                    ui.label(RichText::new("MUX Switch & Firmware").color(WARN));
                    ui.label(
                        "GPU mux switching on A16 laptops is BIOS/EC-controlled and requires a reboot when supported.",
                    );
                }
                Tab::Display => {
                    ui.add_enabled_ui(self.backlight_dir.is_some(), |ui| {
                        ui.label("Panel Backlight");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Slider::new(&mut self.brightness_pct, 5..=100).suffix("%"),
                            );
                            if ui.button("Apply").clicked() {
                                self.set_cmd(&["brightness", &self.brightness_pct.to_string()]);
                            }
                        });
                    });
                    ui.separator();
                    ui.label("Keyboard RGB / AI Visual profiles need HID/EC support outside generic sysfs.");
                }
                Tab::Diagnostics => {
                    Self::badge(ui, "Platform dir", self.platform_dir.is_some());
                    Self::badge(ui, "ACPI platform_profile", self.has_platform_profile);
                    Self::badge(ui, "fan_mode", self.has_fan_mode);
                    Self::badge(ui, "fan_custom_speed", self.has_custom_fan);
                    Self::badge(ui, "charge_limit", self.has_charge_limit);
                    Self::badge(ui, "Backlight", self.backlight_dir.is_some());
                    ui.separator();
                    ui.label("Detected hwmon devices:");
                    for n in &self.hwmon_names {
                        ui.monospace(n);
                    }
                }
            }

            if !self.message.is_empty() {
                ui.separator();
                let c = if self.message_ok { OK } else { ERR };
                ui.colored_label(c, &self.message);
            }
        });
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([520.0, 500.0]),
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
EOF

(cd "$dir" && cargo build --release)
sudo install -m 755 "$dir/target/release/gacc16" /usr/local/bin/gacc16

sudo tee /usr/local/bin/gacc16-set >/dev/null <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

d=""
for cand in /sys/devices/platform/aorus_laptop /sys/devices/platform/gigabyte_laptop /sys/devices/platform/gigabyte_wmi; do
  if [[ -d "$cand" ]]; then d="$cand"; break; fi
done

op="${1:-}"
v="${2:-}"

case "$op" in
  mode)
    [[ "$v" =~ ^[012]$ ]] || exit 2
    [[ -n "$d" && -w "$d/fan_mode" ]] || { echo "fan_mode not writable" >&2; exit 1; }
    printf '%s\n' "$v" > "$d/fan_mode"
    ;;
  speed)
    [[ "$v" =~ ^[0-9]{1,3}$ ]] || exit 2
    (( v >= 40 && v <= 100 && v % 5 == 0 )) || exit 2
    [[ -n "$d" && -w "$d/fan_mode" && -w "$d/fan_custom_speed" ]] || { echo "custom fan sysfs missing" >&2; exit 1; }
    printf '5\n' > "$d/fan_mode"
    printf '%s\n' "$v" > "$d/fan_custom_speed"
    ;;
  limit)
    [[ "$v" =~ ^[0-9]{1,3}$ ]] || exit 2
    (( v >= 60 && v <= 100 )) || exit 2
    [[ -n "$d" && -w "$d/charge_mode" && -w "$d/charge_limit" ]] || { echo "charge_limit sysfs missing" >&2; exit 1; }
    printf '1\n' > "$d/charge_mode"
    printf '%s\n' "$v" > "$d/charge_limit"
    ;;
  profile)
    case "$v" in low-power|balanced|performance) ;; *) exit 2 ;; esac
    [[ -w /sys/firmware/acpi/platform_profile ]] || { echo "platform_profile not writable" >&2; exit 1; }
    printf '%s\n' "$v" > /sys/firmware/acpi/platform_profile
    ;;
  brightness)
    [[ "$v" =~ ^[0-9]{1,3}$ ]] || exit 2
    (( v >= 5 && v <= 100 )) || exit 2
    bl=$(find /sys/class/backlight -maxdepth 1 -mindepth 1 | head -n1 || true)
    [[ -n "$bl" && -r "$bl/max_brightness" && -w "$bl/brightness" ]] || { echo "backlight not writable" >&2; exit 1; }
    max=$(<"$bl/max_brightness")
    target=$(( max * v / 100 ))
    printf '%s\n' "$target" > "$bl/brightness"
    ;;
  *)
    exit 2
    ;;
esac
EOF
sudo chmod 755 /usr/local/bin/gacc16-set

tmp=$(mktemp)
echo '%wheel ALL=(root) NOPASSWD: /usr/local/bin/gacc16-set' > "$tmp"
sudo visudo -cf "$tmp"
sudo install -m 440 "$tmp" /etc/sudoers.d/zz-gacc16
rm "$tmp"

sudo tee /usr/share/applications/gacc16.desktop >/dev/null <<'EOF'
[Desktop Entry]
Type=Application
Name=gacc16
Exec=/usr/local/bin/gacc16
Icon=preferences-system
Categories=System;
EOF
echo "Done. Launch gacc16 from your app menu."
