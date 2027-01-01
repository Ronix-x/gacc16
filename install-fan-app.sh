#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ -f "$repo_dir/scripts/install-gacc16.sh" ]]; then
  exec "$repo_dir/scripts/install-gacc16.sh"
fi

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
