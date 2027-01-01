# gacc16

A GiMATE-inspired desktop telemetry and hardware-control utility written in **Rust** (`eframe` / `egui` v0.29), built for Arch-based Linux distributions (tested on **CachyOS** with **KDE Plasma Wayland**). It targets the **Gigabyte Gaming A16 CVH** (13th Gen Intel Core i7-13620H, NVIDIA GeForce RTX 5060 Laptop GPU, DDR5 RAM), pairing a GUI with a scoped root helper script (`gacc16-set`) and live sysfs capability probes.

## Features

- **AI Mate (Overview):** Quick scenario presets (*Quiet / Study*, *AI Balance*, *Turbo Gaming*) plus live ACPI `platform_profile`, CPU utilization, RTX 5060 telemetry (`nvidia-smi`), DDR5 memory usage, AC status, and battery health.
- **Cooling:** Dual fan RPM/temperature readouts, a rolling thermal history graph, fan mode selectors, fixed-speed controls (with an 88 °C thermal guard that requests a return to Normal mode), and capability gating when sysfs nodes are absent.
- **Power Gear:** Battery charge-limit controls (when exposed by firmware/EC) and firmware notes for MUX switching.
- **Visual & RGB:** Backlight brightness slider and notes on keyboard RGB / AI visual profiles.
- **Diagnostics:** Shows `ready` / `missing` badges for platform sysfs paths, ACPI profiles, fan/charge attributes, and detected `/sys/class/hwmon` devices.

## Hardware & Kernel Notes

Arch Linux support for Gigabyte Gaming A16 laptops varies by kernel version and EC/WMI exposure:

- Read-only telemetry (CPU, RAM, battery, backlight, and `nvidia-smi` when active) generally works out of the box.
- Vendor-specific fan modes, custom fan speeds, and charge thresholds require a compatible platform/hwmon driver exposing those nodes.
- Firmware-gated features (such as BIOS-level MUX switching or proprietary keyboard lighting/LUTs) may remain read-only or unavailable in sysfs.

## Installation

1. Save the installer script as `install-gacc16.sh`.
2. Run it from **Bash** (if your interactive shell is `fish`, invoke `bash` explicitly rather than using POSIX heredocs directly in `fish`):

```bash
chmod +x install-gacc16.sh
bash install-gacc16.sh
