# gacc16

Linux hardware control center for the **Gigabyte GAMING A16 CVH** (board SKU
`GA6CVH`), written in Rust with [`eframe`/`egui`](https://github.com/emilk/egui).

It pairs an unprivileged GUI with a small, argument-validated root helper
(`gacc16-set`) exposed through a single sudoers entry. Telemetry is read
directly from sysfs, `/proc`, `nvidia-smi` and `kscreen-doctor`.

Tested on Arch/CachyOS with an Intel Core i7-13620H + NVIDIA RTX 5060 Laptop,
using the [`aorus_laptop`](https://github.com/tangalbert919/gigabyte-laptop-wmi)
kernel driver for the EC fan / charging / GPU-boost interfaces.

## Features

| Tab | What works |
| --- | --- |
| **Dashboard** | CPU utilization + package power (RAPL), GPU temp/util/power, RAM, battery, fan RPM, uptime, board/BIOS |
| **Fans** | EC modes Auto/Normal (0), Silent (1), Gaming (2); fixed-speed mode (5); software temperature curve with CPU/GPU targets; rolling temperature graph; 88 °C thermal guard that returns control to EC Auto |
| **Profiles** | Quiet / Balanced / Performance / Gaming presets (fan mode + optional ACPI profile); CPU turbo toggle (`intel_pstate/no_turbo` or `cpufreq/boost`); sustained RAPL power limit (PL1); EC Dynamic Boost level (`gpu_boost`, 0–3) |
| **GPU** | `nvidia-smi` telemetry, power limit range, driver, hybrid-graphics detection, compute-process list |
| **Battery** | Capacity, status, health/wear (charge-full vs design), cycle count, model/vendor; 60/80/100 % charge thresholds |
| **Display** | Backlight brightness; real output/mode enumeration and mode switching through `kscreen-doctor` (KDE Plasma); DRM connector list |
| **Keyboard & RGB** | USB-HID RGB for `0414:8104/8105`: Static / Breathing / Wave / Off, brightness, effect speed and color (firmware palette on the vendor interface, full RGB over LampArray); sysfs keyboard-backlight slider when the driver exposes one |
| **System** | CPU/GPU/RAM/BIOS/kernel/distro/driver, NVMe/SATA drive list, helper version |
| **Diagnostics** | Ready/missing capability badges, hwmon inventory, recent journal, one-click report export |
| **Settings** | Dark theme, start minimized, login autostart, automatic AC/battery profile switching, config import/export, semver-aware update check |

Settings (including fan curves and RGB state) are persisted to
`~/.config/gacc16/config.txt` and restored on launch.

## Requirements

- An Arch-based distribution for the bundled installer (other distros can
  build manually and install the files under `packaging/`).
- The **`aorus_laptop` kernel driver** for fan mode, custom fan speed, charge
  limit and GPU boost. Without it the app still runs and shows telemetry, but
  those controls are marked missing. See
  [gigabyte-laptop-wmi](https://github.com/tangalbert919/gigabyte-laptop-wmi).
- `nvidia-smi` (NVIDIA driver) for GPU telemetry.
- `kscreen-doctor` (the `libkscreen` package, installed with KDE Plasma) for
  resolution/refresh switching. The brightness slider uses sysfs backlight.

## Install

First install/load the `aorus_laptop` kernel driver (see its README), then:

```bash
git clone https://github.com/Ronix-x/gacc16.git
cd gacc16
bash scripts/install-gacc16.sh
```

The installer:

1. Installs build/runtime packages (`rust`, `base-devel`, GUI libraries, …).
2. Builds the release binary with Cargo.
3. Installs:
   - `gacc16` → `/usr/local/bin/gacc16`
   - `gacc16-set` → `/usr/local/bin/gacc16-set`
   - the sudoers drop-in → `/etc/sudoers.d/zz-gacc16`
   - the desktop entry → `/usr/share/applications/gacc16.desktop`
   - the keyboard HID udev rule → `/etc/udev/rules.d/99-gacc16-keyboard.rules`
4. Adds the invoking user to the `input` group and reloads udev.

For keyboard RGB access, **log out and back in** once (or re-plug the keyboard).
The udev rule also adds an active-session ACL (`uaccess`), which can make it
work immediately.

You can also run the repository-root wrapper, which forwards to the same
installer:

```bash
bash install-fan-app.sh
```

### Keyboard RGB from the CLI

The same HID code used by the GUI is available without opening a window:

```bash
gacc16 --kbd static 48c4f0 80 5      # effect color brightness[%] speed[1-10]
gacc16 --kbd breathing 00ffff 70 5
gacc16 --kbd wave ffffff 80 5
gacc16 --kbd off
```

## How fan control maps to the hardware

The driver exposes six EC fan modes: `0 Normal, 1 Silent, 2 Gaming,
3 Custom, 4 Auto, 5 Fixed`. The app uses 0/1/2 for the Auto/Quiet/Performance
buttons and mode 5 (Fixed) for the manual slider and the software curve.

On current drivers the custom-speed node takes a raw **0–229** duty value
(`229 == 100 %`); older 0.1.x drivers took a percentage in steps of 5. The
helper detects the protocol via the `fan_pwm` attribute and converts the
percentage the GUI sends into the right native value. The GUI always speaks
percentages.

Because the EC exposes a single fan duty for both fans, the CPU/GPU curve
editor evaluates both curves and applies the higher target. The 88 °C thermal
guard forces EC Normal mode and latches until temperatures drop below 80 °C.

## Security model

The GUI never runs as root. Privileged writes go through
`/usr/local/bin/gacc16-set`, which:

- is installed root-owned and is the only binary allowed by the sudoers rule
  (`%wheel ALL=(root) NOPASSWD: /usr/local/bin/gacc16-set`);
- validates every operation and value with strict regexes/ranges before
  touching sysfs;
- only writes to the known Gigabyte platform device, the ACPI profile,
  backlight/RAPL/boost nodes and the keyboard LED.

Keyboard RGB does **not** use the root helper: the udev rule grants the
interactive user access to only the two lighting HID interfaces (USB
interfaces 3 and 4); the standard keyboard/mouse interfaces stay locked down.

## Configuration

`~/.config/gacc16/config.txt` is a simple `key=value` file. You can also
export/import it from the **Settings** tab. Login autostart is managed with
`~/.config/autostart/gacc16.desktop`; enabling *Start minimized* makes that
entry launch `gacc16 --minimized`.

## Uninstall

```bash
bash scripts/uninstall.sh          # removes installed files, keeps config
bash scripts/uninstall.sh --purge  # also removes ~/.config/gacc16
```

## Development

```bash
cargo build            # debug build
cargo test             # unit tests (curves, config, versioning, HID reports, UI render)
cargo clippy           # lints
cargo fmt              # formatting
```

The root helper can be tested without real hardware by running
`bash tests/helper-mock-test.sh`, which generates a mock `/sys` tree and
exercises every helper operation and input-validation branch.

## Credits / references

- [`tangalbert919/gigabyte-laptop-wmi`](https://github.com/tangalbert919/gigabyte-laptop-wmi) — the `aorus_laptop` kernel driver and its sysfs ABI.
- [`Luminous418/Gigabyte-Gaming-A16-Linux-KB-Drivers`](https://github.com/Luminous418/Gigabyte-Gaming-A16-Linux-KB-Drivers) — HID LampArray research for `0414:8104/8105`.
- [`mssgzzang-hue/a16-command`](https://github.com/mssgzzang-hue/a16-command) — the vendor `0xFF01` effect-report format for the A16 CVH.

## License

No license file is present in the repository yet.
