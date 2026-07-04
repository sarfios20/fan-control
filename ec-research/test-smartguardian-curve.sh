#!/usr/bin/env bash
# test-smartguardian-curve.sh — Test reprogramming SmartGuardian auto curves
#
# Modifies SYS_FAN1 SmartGuardian curve parameters to test variable speed
# control while staying in auto mode (SmartGuardian ON).
#
set -eu

ADDR_PORT=0xa45
DATA_PORT=0xa46
HWMON="/sys/class/hwmon/hwmon3"

# SYS_FAN1 SmartGuardian registers (base = 0x68)
REG_TEMP_OFF=0x68    # base+0: temperature for fan OFF
REG_TEMP_START=0x69  # base+1: temperature where PWM begins
REG_TEMP_FULL=0x6a   # base+2: temperature for 100% PWM
REG_PWM_START=0x6b   # base+3: PWM duty (start/current)
REG_SLOPE=0x6c       # base+4: PWM slope
REG_HYST=0x6d        # base+5: hysteresis

outb() {
    python3 -c "
import struct, os
fd = os.open('/dev/port', os.O_RDWR)
os.lseek(fd, $1, os.SEEK_SET)
os.write(fd, struct.pack('B', $2))
os.close(fd)
"
}

inb() {
    python3 -c "
import struct, os
fd = os.open('/dev/port', os.O_RDWR)
os.lseek(fd, $1, os.SEEK_SET)
data = os.read(fd, 1)
os.close(fd)
print(struct.unpack('B', data)[0])
"
}

ec_read() {
    outb "$ADDR_PORT" "$1"
    inb "$DATA_PORT"
}

ec_write() {
    outb "$ADDR_PORT" "$1"
    outb "$DATA_PORT" "$2"
}

if [ "$(id -u)" -ne 0 ]; then
    echo "ERROR: Must run as root"
    exit 1
fi

echo "============================================="
echo " SmartGuardian Curve Reprogramming Test"
echo " Target: SYS_FAN1 (base 0x68)"
echo "============================================="
echo ""

# --- Backup current curve ---
BAK_TEMP_OFF=$(ec_read $REG_TEMP_OFF)
BAK_TEMP_START=$(ec_read $REG_TEMP_START)
BAK_TEMP_FULL=$(ec_read $REG_TEMP_FULL)
BAK_PWM_START=$(ec_read $REG_PWM_START)
BAK_SLOPE=$(ec_read $REG_SLOPE)
BAK_HYST=$(ec_read $REG_HYST)

echo "Current SYS_FAN1 curve:"
echo "  temp_off=${BAK_TEMP_OFF}C  temp_start=${BAK_TEMP_START}C  temp_full=${BAK_TEMP_FULL}C"
echo "  pwm_duty=${BAK_PWM_START}  slope=${BAK_SLOPE}  hyst=${BAK_HYST}C"
echo "  Current RPM: $(cat $HWMON/fan2_input)"
echo ""

restore() {
    echo ""
    echo ">>> Restoring original curve..."
    ec_write $REG_TEMP_OFF $BAK_TEMP_OFF
    sleep 5
    ec_write $REG_TEMP_START $BAK_TEMP_START
    sleep 5
    ec_write $REG_TEMP_FULL $BAK_TEMP_FULL
    sleep 5
    ec_write $REG_PWM_START $BAK_PWM_START
    sleep 5
    ec_write $REG_SLOPE $BAK_SLOPE
    sleep 5
    ec_write $REG_HYST $BAK_HYST
    echo "  Restored. Waiting 10s..."
    sleep 10
    echo "  RPM: $(cat $HWMON/fan2_input), duty=$(ec_read $REG_PWM_START)"
}

# Trap to restore on exit/error
trap restore EXIT

# =============================================
echo "============================================="
echo " TEST 1: Set temp_full = 25C"
echo " (below current temp, should force max speed)"
echo "============================================="
echo ""

ec_write $REG_TEMP_FULL 25
echo "  Wrote temp_full=25C, waiting 5s..."
sleep 5

echo "  Monitoring for 20s..."
for t in $(seq 0 5 20); do
    duty=$(ec_read $REG_PWM_START)
    rpm=$(cat $HWMON/fan2_input)
    echo "    ${t}s: RPM=${rpm}  duty=${duty}"
    [ "$t" -lt 20 ] && sleep 5
done

# Restore temp_full before next test
ec_write $REG_TEMP_FULL $BAK_TEMP_FULL
echo "  Restored temp_full=${BAK_TEMP_FULL}C, waiting 10s to settle..."
sleep 10
echo "  RPM: $(cat $HWMON/fan2_input)"

# =============================================
echo ""
echo "============================================="
echo " TEST 2: Set temp_full = 100C"
echo " (way above current temp, should force min speed)"
echo "============================================="
echo ""

# Temp start and full very high → fan at minimum
ec_write $REG_TEMP_FULL 100
echo "  Wrote temp_full=100C, waiting 5s..."
sleep 5

echo "  Monitoring for 20s..."
for t in $(seq 0 5 20); do
    duty=$(ec_read $REG_PWM_START)
    rpm=$(cat $HWMON/fan2_input)
    echo "    ${t}s: RPM=${rpm}  duty=${duty}"
    [ "$t" -lt 20 ] && sleep 5
done

# Restore temp_full before next test
ec_write $REG_TEMP_FULL $BAK_TEMP_FULL
echo "  Restored temp_full=${BAK_TEMP_FULL}C, waiting 10s to settle..."
sleep 10
echo "  RPM: $(cat $HWMON/fan2_input)"

# =============================================
echo ""
echo "============================================="
echo " TEST 3: Set slope = 127 (max)"
echo " (should amplify PWM response to temperature)"
echo "============================================="
echo ""

ec_write $REG_SLOPE 127
echo "  Wrote slope=127 (max), waiting 5s..."
sleep 5

echo "  Monitoring for 20s..."
for t in $(seq 0 5 20); do
    duty=$(ec_read $REG_PWM_START)
    rpm=$(cat $HWMON/fan2_input)
    echo "    ${t}s: RPM=${rpm}  duty=${duty}"
    [ "$t" -lt 20 ] && sleep 5
done

# Restore slope before next test
ec_write $REG_SLOPE $BAK_SLOPE
echo "  Restored slope=${BAK_SLOPE}, waiting 10s to settle..."
sleep 10
echo "  RPM: $(cat $HWMON/fan2_input)"

# =============================================
echo ""
echo "============================================="
echo " TEST 4: Set pwm_start = 200"
echo " (high minimum PWM, should raise floor speed)"
echo "============================================="
echo ""

ec_write $REG_PWM_START 200
echo "  Wrote pwm_start=200, waiting 5s..."
sleep 5

echo "  Monitoring for 20s..."
for t in $(seq 0 5 20); do
    duty=$(ec_read $REG_PWM_START)
    rpm=$(cat $HWMON/fan2_input)
    echo "    ${t}s: RPM=${rpm}  duty=${duty}"
    [ "$t" -lt 20 ] && sleep 5
done

echo ""
echo "============================================="
echo " Tests complete. Restoring via trap..."
echo "============================================="
