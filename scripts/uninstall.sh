#!/usr/bin/env bash
set -euo pipefail

purge=0
if [[ "${1:-}" == "--purge" ]]; then
  purge=1
fi

sudo rm -f \
  /usr/local/bin/gacc16 \
  /usr/local/bin/gacc16-set \
  /etc/sudoers.d/zz-gacc16 \
  /usr/share/applications/gacc16.desktop \
  /etc/udev/rules.d/99-gacc16-keyboard.rules

sudo udevadm control --reload-rules 2>/dev/null || true
rm -f "$HOME/.config/autostart/gacc16.desktop"

if (( purge )); then
  rm -rf "$HOME/.config/gacc16"
  echo "gacc16 removed (including ~/.config/gacc16)."
else
  echo "gacc16 removed. User config kept in ~/.config/gacc16 (use --purge to delete)."
fi
