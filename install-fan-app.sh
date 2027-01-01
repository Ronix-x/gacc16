#!/usr/bin/env bash
# Installs "A16 Fans". Run with: bash install-fan-app.sh
set -euo pipefail

sudo pacman -S --needed python python-pyqt6

# Root helper: accepts only the three safe fan modes
sudo install -d /usr/local/bin
sudo tee /usr/local/bin/a16-fan-set >/dev/null <<'EOF'
#!/bin/sh
case "$1" in
  0|1|2) echo "$1" > /sys/devices/platform/aorus_laptop/fan_mode ;;
  *) echo "usage: a16-fan-set 0|1|2" >&2; exit 2 ;;
esac
EOF
sudo chmod 755 /usr/local/bin/a16-fan-set

# Let admin users run only that helper without a password
tmp=$(mktemp)
echo '%wheel ALL=(root) NOPASSWD: /usr/local/bin/a16-fan-set' > "$tmp"
sudo visudo -cf "$tmp"
sudo install -m 440 "$tmp" /etc/sudoers.d/zz-a16-fan
rm "$tmp"

sudo tee /usr/local/bin/a16-fans >/dev/null <<'EOF'
#!/usr/bin/python3
import glob, subprocess, sys
from pathlib import Path
from PyQt6.QtCore import Qt, QTimer
from PyQt6.QtWidgets import (QApplication, QButtonGroup, QGridLayout,
                             QHBoxLayout, QLabel, QPushButton, QVBoxLayout, QWidget)

MODE = Path("/sys/devices/platform/aorus_laptop/fan_mode")
MODES = [(1, "Silent"), (0, "Normal"), (2, "Gaming")]

def read(path):
    try:
        return int(Path(path).read_text().strip())
    except (OSError, ValueError):
        return None

def hwmon():
    for d in glob.glob("/sys/class/hwmon/hwmon*"):
        try:
            if Path(d, "name").read_text().strip() == "aorus_laptop":
                return Path(d)
        except OSError:
            pass

class App(QWidget):
    def __init__(self):
        super().__init__()
        self.setWindowTitle("A16 Fans")
        self.setMinimumWidth(340)
        layout = QVBoxLayout(self)
        grid = QGridLayout()
        self.values = {}
        rows = [("fan1_input", "Fan 1"), ("fan2_input", "Fan 2"),
                ("temp1_input", "Temperature 1"), ("temp2_input", "Temperature 2")]
        for row, (key, text) in enumerate(rows):
            value = QLabel("-")
            value.setStyleSheet("font-size: 22px; font-weight: 600;")
            grid.addWidget(QLabel(text), row, 0)
            grid.addWidget(value, row, 1, Qt.AlignmentFlag.AlignRight)
            self.values[key] = value
        layout.addLayout(grid)

        buttons = QHBoxLayout()
        self.group = QButtonGroup(self)
        for number, text in MODES:
            button = QPushButton(text)
            button.setCheckable(True)
            button.setMinimumHeight(40)
            button.setStyleSheet("QPushButton:checked { background: palette(highlight);"
                                 " color: palette(highlighted-text); }")
            button.clicked.connect(lambda _, n=number: self.set_mode(n))
            self.group.addButton(button, number)
            buttons.addWidget(button)
        layout.addLayout(buttons)
        self.status = QLabel()
        self.status.setWordWrap(True)
        layout.addWidget(self.status)

        timer = QTimer(self)
        timer.timeout.connect(self.refresh)
        timer.start(1500)
        self.refresh()

    def set_mode(self, number):
        try:
            result = subprocess.run(["sudo", "-n", "/usr/local/bin/a16-fan-set", str(number)],
                                    capture_output=True, text=True, timeout=10)
            error = result.stderr.strip() if result.returncode else ""
        except (OSError, subprocess.TimeoutExpired) as e:
            error = str(e)
        self.status.setText(f"Could not change mode: {error}" if error else "")
        self.refresh()

    def refresh(self):
        base = hwmon()
        for key, label in self.values.items():
            n = read(base / key) if base else None
            if n is None:
                label.setText("-")
            elif key.startswith("fan"):
                label.setText(f"{n} RPM")
            else:
                label.setText(f"{n / 1000:.0f} °C")
        mode = read(MODE)
        button = self.group.button(mode) if mode is not None else None
        self.group.setExclusive(False)
        for b in self.group.buttons():
            b.setChecked(b is button)
        self.group.setExclusive(True)
        if not MODE.exists():
            self.status.setText("Fan driver not loaded. Run: sudo modprobe aorus_laptop")

app = QApplication(sys.argv)
window = App()
window.show()
sys.exit(app.exec())
EOF
sudo chmod 755 /usr/local/bin/a16-fans

sudo tee /usr/share/applications/a16-fans.desktop >/dev/null <<'EOF'
[Desktop Entry]
Type=Application
Name=A16 Fans
Comment=Fan speeds and modes for Gigabyte Gaming A16
Exec=/usr/local/bin/a16-fans
Icon=preferences-system
Categories=System;
EOF

echo "Done. Open 'A16 Fans' from your app menu."
