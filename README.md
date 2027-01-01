# gacc16

Linux hardware control utility for Gigabyte A16 CVH laptops built with Rust and egui.

## Features

- Dashboard with CPU, GPU, RAM, battery, fan RPM, uptime, and hardware summary
- Fan control with Auto, Manual, Curve, Quiet, Balanced, and Performance modes plus CPU/GPU curve editors
- Performance profiles with CPU boost, CPU power limit, and NVIDIA power limit controls
- GPU tab with telemetry, driver details, hybrid/MUX status, and compute process list
- Battery tab with health, wear level, cycle count, and 60/80/100% charge threshold controls
- Display tab with backlight, color temperature, resolution, refresh rate, and DRM connector list
- Keyboard & RGB tab with backlight brightness, effects, and color selection
- System, Diagnostics (with report export and journal logs), and Settings (import/export and update check)

## Install

Run `chmod +x scripts/install-gacc16.sh` to grant permissions then run `bash install-fan-app.sh` from the repository root.
