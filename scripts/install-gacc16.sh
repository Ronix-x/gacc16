#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

sudo pacman -S --needed rust base-devel libxkbcommon wayland lm_sensors

(cd "$repo_dir" && cargo build --release)
sudo install -m 755 "$repo_dir/target/release/gacc16" /usr/local/bin/gacc16
sudo install -m 755 "$repo_dir/packaging/gacc16-set" /usr/local/bin/gacc16-set

sudo visudo -cf "$repo_dir/packaging/zz-gacc16.sudoers"
sudo install -m 440 "$repo_dir/packaging/zz-gacc16.sudoers" /etc/sudoers.d/zz-gacc16
sudo install -m 644 "$repo_dir/packaging/gacc16.desktop" /usr/share/applications/gacc16.desktop

echo "Done. Launch gacc16 from your app menu."
