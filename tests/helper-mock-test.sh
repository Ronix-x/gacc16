#!/usr/bin/env bash
set -u

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$REPO/packaging/gacc16-set"
MOCK="$(mktemp -d /tmp/gacc16-mock.XXXXXX)"
trap 'rm -rf "$MOCK"' EXIT

mkdir -p "$MOCK/sys/devices/platform/aorus_laptop"
mkdir -p "$MOCK/sys/class/backlight/bl0"
mkdir -p "$MOCK/sys/devices/system/cpu/intel_pstate"
mkdir -p "$MOCK/sys/class/powercap/intel-rapl:0"
mkdir -p "$MOCK/sys/class/leds/kbd_backlight"
mkdir -p "$MOCK/sys/firmware/acpi"

D="$MOCK/sys/devices/platform/aorus_laptop"
echo 0 > "$D/fan_mode"; echo 40 > "$D/fan_custom_speed"; touch "$D/fan_pwm"
echo 0 > "$D/charge_mode"; echo 100 > "$D/charge_limit"; echo 0 > "$D/gpu_boost"
echo 100 > "$MOCK/sys/class/backlight/bl0/max_brightness"; echo 70 > "$MOCK/sys/class/backlight/bl0/brightness"
echo 0 > "$MOCK/sys/devices/system/cpu/intel_pstate/no_turbo"
echo 70000000 > "$MOCK/sys/class/powercap/intel-rapl:0/constraint_0_power_limit_uw"
echo 123456789 > "$MOCK/sys/class/powercap/intel-rapl:0/energy_uj"
echo 100 > "$MOCK/sys/class/leds/kbd_backlight/max_brightness"; echo 0 > "$MOCK/sys/class/leds/kbd_backlight/brightness"
echo balanced > "$MOCK/sys/firmware/acpi/platform_profile"

HELPER="$MOCK/gacc16-set"
sed "s#/sys/#$MOCK/sys/#g" "$SRC" > "$HELPER"
chmod +x "$HELPER"

pass=0; fail=0
check() {
  if [[ "$2" == "$3" ]]; then pass=$((pass+1));
  else fail=$((fail+1)); echo "FAIL: $1 — expected [$2], got [$3]"; fi
}
run() { "$HELPER" "$@" >/dev/null 2>&1; }
run_out() { "$HELPER" "$@" 2>/dev/null; }

check "version" "2" "$(run_out version)"

run mode 2; rc=$?; check "mode 2 rc" 0 "$rc"; check "mode write" "2" "$(cat "$D/fan_mode")"
run mode 9; rc=$?; check "mode 9 rejected" 2 "$rc"; check "mode unchanged" "2" "$(cat "$D/fan_mode")"
run mode abc; rc=$?; check "mode abc rejected" 2 "$rc"

run speed 50; check "speed sets fixed mode" "5" "$(cat "$D/fan_mode")"
check "speed 50% -> raw 114" "114" "$(cat "$D/fan_custom_speed")"
run speed 100; check "speed 100% -> raw 229" "229" "$(cat "$D/fan_custom_speed")"
run speed 40; check "speed 40% -> raw 91" "91" "$(cat "$D/fan_custom_speed")"
run speed 200; check "speed 200 rejected" 2 "$?"
run speed 12; check "speed 12 accepted" 0 "$?"
check "speed 12% -> raw 27" "27" "$(cat "$D/fan_custom_speed")"

rm "$D/fan_pwm"
run speed 50; check "legacy speed 50" "50" "$(cat "$D/fan_custom_speed")"
run speed 42; check "legacy speed 42 rounds 40" "40" "$(cat "$D/fan_custom_speed")"
run speed 3; check "legacy speed 3 clamps 25" "25" "$(cat "$D/fan_custom_speed")"
touch "$D/fan_pwm"

run limit 80; check "charge mode custom" "1" "$(cat "$D/charge_mode")"; check "limit 80" "80" "$(cat "$D/charge_limit")"
run limit 50; check "limit 50 rejected" 2 "$?"; check "limit unchanged" "80" "$(cat "$D/charge_limit")"

run brightness 50; check "brightness 50% of 100" "50" "$(cat "$MOCK/sys/class/backlight/bl0/brightness")"
echo 255 > "$MOCK/sys/class/backlight/bl0/max_brightness"
run brightness 50; check "brightness 50% of 255" "127" "$(cat "$MOCK/sys/class/backlight/bl0/brightness")"
run brightness 0; check "brightness 0 rejected" 2 "$?"

run boost 0; check "boost off -> no_turbo 1" "1" "$(cat "$MOCK/sys/devices/system/cpu/intel_pstate/no_turbo")"
run boost 1; check "boost on -> no_turbo 0" "0" "$(cat "$MOCK/sys/devices/system/cpu/intel_pstate/no_turbo")"
run boost 7; check "boost 7 rejected" 2 "$?"

run tdp 60; check "tdp 60W -> uW" "60000000" "$(cat "$MOCK/sys/class/powercap/intel-rapl:0/constraint_0_power_limit_uw")"
run tdp 5; check "tdp 5 rejected" 2 "$?"
run tdp 999; check "tdp 999 rejected" 2 "$?"

run gpu-boost 3; check "gpu-boost 3" "3" "$(cat "$D/gpu_boost")"
run gpu-boost 4; check "gpu-boost 4 rejected" 2 "$?"

run kbd 50; check "kbd 50% of 100" "50" "$(cat "$MOCK/sys/class/leds/kbd_backlight/brightness")"
echo 255 > "$MOCK/sys/class/leds/kbd_backlight/max_brightness"
run kbd 25; check "kbd 25% of 255" "63" "$(cat "$MOCK/sys/class/leds/kbd_backlight/brightness")"

check "energy passthrough" "123456789" "$(run_out energy)"

run profile low-power; check "profile write" "low-power" "$(cat "$MOCK/sys/firmware/acpi/platform_profile")"
run profile ultra; check "bad profile rejected" 2 "$?"

run bogus; check "unknown op rejected" 2 "$?"
run; check "missing op rejected" 2 "$?"

echo ""
echo "Helper mock tests: $pass passed, $fail failed"
[[ $fail -eq 0 ]]
