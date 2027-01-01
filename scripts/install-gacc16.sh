#!/usr/bin/env bash
# Build and install gacc16 (GUI + scoped root helper + keyboard udev rule).
set -euo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if ! command -v pacman >/dev/null 2>&1; then
  echo "This installer targets Arch Linux (pacman). On other distros build" >&2
  echo "manually and install the files under packaging/ yourself." >&2
  exit 1
fi

# Build/runtime dependencies. eframe loads GUI libraries via dlopen, so the
# X11/Wayland/GL packages are listed explicitly.
sudo pacman -S --needed --noconfirm \
  rust base-devel git \
  libxkbcommon wayland libglvnd libx11 libxcb \
  lm_sensors

(cd "$repo_dir" && cargo build --release)

sudo install -m 755 "$repo_dir/target/release/gacc16" /usr/local/bin/gacc16
sudo install -m 755 "$repo_dir/packaging/gacc16-set" /usr/local/bin/gacc16-set

# Validate the sudoers drop-in before installing it.
sudo visudo -cf "$repo_dir/packaging/zz-gacc16.sudoers"
sudo install -m 440 "$repo_dir/packaging/zz-gacc16.sudoers" /etc/sudoers.d/zz-gacc16

sudo install -m 644 "$repo_dir/packaging/gacc16.desktop" /usr/share/applications/gacc16.desktop

# Keyboard RGB hidraw permissions (lighting interfaces only).
sudo install -m 644 "$repo_dir/packaging/99-gacc16-keyboard.rules" \
  /etc/udev/rules.d/99-gacc16-keyboard.rules
if getent group input >/dev/null 2>&1 && [[ -n "${SUDO_USER:-}" ]]; then
  sudo gpasswd -a "$SUDO_USER" input >/dev/null || true
  echo "Added $SUDO_USER to the input group (takes effect after re-login)."
fi
sudo udevadm control --reload-rules || true
sudo udevadm trigger --subsystem-match=hidraw --action=add || true

echo
echo "Done. Launch gacc16 from your app menu."
echo "If keyboard RGB shows 'not writable', re-plug the keyboard or log out/in once."
