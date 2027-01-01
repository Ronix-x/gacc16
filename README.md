# gacc16

A GiMATE-inspired desktop telemetry and hardware-control utility written in **Rust** (`eframe` / `egui` v0.29), built for Arch-based Linux distributions (tested on **CachyOS** with **KDE Plasma Wayland**). It targets the **Gigabyte Gaming A16 CVH** (13th Gen Intel Core i7-13620H, NVIDIA GeForce RTX 5060 Laptop GPU, DDR5 RAM), pairing a GUI with a scoped root helper script (`gacc16-set`) and live sysfs capability probes.

## Features

- **AI Mate (Overview):** Scenario presets (*Quiet / Study*, *AI Balance*, *Turbo Gaming*) plus live ACPI `platform_profile`, CPU utilization, RTX 5060 telemetry (`nvidia-smi`), DDR5 memory usage, AC status, and battery health.
- **Cooling:** Dual fan RPM/temperature readouts, rolling thermal history graph, fan mode selectors, fixed-speed controls (with an 88 °C thermal guard), and capability gating when sysfs nodes are absent.
- **Power Gear:** Battery charge-limit controls (when exposed by firmware/EC) and firmware notes for MUX switching.
- **Visual & RGB:** Backlight brightness slider and notes on keyboard RGB / AI visual profiles.
- **Diagnostics:** Shows `ready` / `missing` badges for platform sysfs paths, ACPI profiles, fan/charge attributes, and detected `/sys/class/hwmon` devices.

## Installation

From inside the repository (invoke with `bash` if your shell is `fish`):

```bash
chmod +x scripts/install-gacc16.sh packaging/gacc16-set
bash scripts/install-gacc16.sh
