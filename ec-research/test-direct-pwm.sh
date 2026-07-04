#!/usr/bin/env bash
#
# test-direct-pwm.sh — Test direct IT8628E register access for fan control
#
# Writes to the IT8628E Environmental Controller registers directly via
# I/O ports, bypassing sysfs/hwmon, to test if we can override BIOS/EC
# interference with manual PWM control.
#
# REQUIRES: root, ioperm access (or iopl)
# WARNING: Direct hardware access. Only affects fan speed registers.
#
set -eu

# IT8628E Environmental Controller I/O ports
ADDR_PORT=0xa45
DATA_PORT=0xa46

# Register addresses
REG_FAN_MAIN_CTRL=0x13
REG_FAN_CTL=0x14

# PWM control registers (bit 7: 1=auto, 0=manual)
PWM_CTRL=(0x15 0x16 0x17)   # fan1, fan2, fan3
# PWM duty registers (0-255)
PWM_DUTY=(0x63 0x6b 0x73)   # fan1, fan2, fan3

# Fan tachometer registers (16-bit: high/low)
FAN_LOW=(0x0d 0x0e 0x0f)
FAN_HIGH=(0x18 0x19 0x1a)

FAN_NAMES=("CPU_FAN" "SYS_FAN1" "SYS_FAN2")

# Sysfs paths for RPM comparison
HWMON="/sys/class/hwmon/hwmon3"

# --- Helper functions ---

ec_read() {
    # Read a register from the EC
    local reg=$1
    outb "$ADDR_PORT" "$reg"
    inb "$DATA_PORT"
}

ec_write() {
    # Write a value to an EC register
    local reg=$1 val=$2
    outb "$ADDR_PORT" "$reg"
    outb "$DATA_PORT" "$val"
}

outb() {
    # Write byte to I/O port using /dev/port
    local port=$1 val=$2
    python3 -c "
import struct, os
fd = os.open('/dev/port', os.O_RDWR)
os.lseek(fd, $port, os.SEEK_SET)
os.write(fd, struct.pack('B', $val))
os.close(fd)
"
}

inb() {
    # Read byte from I/O port using /dev/port
    local port=$1
    python3 -c "
import struct, os
fd = os.open('/dev/port', os.O_RDWR)
os.lseek(fd, $port, os.SEEK_SET)
data = os.read(fd, 1)
os.close(fd)
print(struct.unpack('B', data)[0])
"
}

read_fan_rpm() {
    # Read RPM from tachometer registers (16-bit mode)
    local idx=$1
    local low high count
    low=$(ec_read "${FAN_LOW[$idx]}")
    high=$(ec_read "${FAN_HIGH[$idx]}")
    count=$(( (high << 8) | low ))
    if [ "$count" -eq 0 ] || [ "$count" -ge 65535 ]; then
        echo 0
    else
        echo $(( 1350000 / count ))
    fi
}

read_sysfs_rpm() {
    local fan_num=$(( $1 + 1 ))
    cat "$HWMON/fan${fan_num}_input" 2>/dev/null || echo "N/A"
}

# --- Preflight checks ---

if [ "$(id -u)" -ne 0 ]; then
    echo "ERROR: Must run as root (need /dev/port access)"
    exit 1
fi

if [ ! -c /dev/port ]; then
    echo "ERROR: /dev/port not available"
    exit 1
fi

echo "============================================="
echo " IT8628E Direct Register Test"
echo " Chip base: 0xa40 (ports: $ADDR_PORT/$DATA_PORT)"
echo "============================================="
echo ""

# --- Phase 1: Read current state (backup) ---

echo ">>> Phase 1: Reading current register state..."
echo ""

BACKUP_MAIN_CTRL=$(ec_read $REG_FAN_MAIN_CTRL)
BACKUP_FAN_CTL=$(ec_read $REG_FAN_CTL)
echo "  FAN_MAIN_CTRL (0x13) = $BACKUP_MAIN_CTRL (binary: $(echo "obase=2;$BACKUP_MAIN_CTRL" | bc))"
echo "  FAN_CTL       (0x14) = $BACKUP_FAN_CTL (binary: $(echo "obase=2;$BACKUP_FAN_CTL" | bc))"

declare -a BACKUP_PWM_CTRL BACKUP_PWM_DUTY
for i in 0 1 2; do
    BACKUP_PWM_CTRL[$i]=$(ec_read "${PWM_CTRL[$i]}")
    BACKUP_PWM_DUTY[$i]=$(ec_read "${PWM_DUTY[$i]}")
    echo "  ${FAN_NAMES[$i]}: PWM_CTRL=$(printf '0x%02x' ${BACKUP_PWM_CTRL[$i]}) (bit7=$(( ${BACKUP_PWM_CTRL[$i]} >> 7 ))), DUTY=${BACKUP_PWM_DUTY[$i]}/255"
done

echo ""
echo "  Current RPMs (sysfs):"
for i in 0 1 2; do
    echo "    ${FAN_NAMES[$i]}: $(read_sysfs_rpm $i) RPM"
done

echo ""
echo ">>> Phase 2: Setting ALL fans to manual mode, 100% duty (direct register write)"
echo ""

# For IT8628E (newer autopwm):
# - Clear bit 7 in PWM_CTRL register = manual mode
# - Write 0xFF (255) to PWM_DUTY register = 100% speed
# - SmartGuardian bits in 0x13: need to be SET for manual PWM on newer chips

for i in 0 1 2; do
    # Set SmartGuardian bit in MAIN_CTRL (required for manual PWM mode on newer chips)
    current_main=$(ec_read $REG_FAN_MAIN_CTRL)
    new_main=$(( current_main | (1 << i) ))
    ec_write $REG_FAN_MAIN_CTRL $new_main

    # Clear bit 7 in PWM control register (manual mode)
    ctrl_val=${BACKUP_PWM_CTRL[$i]}
    new_ctrl=$(( ctrl_val & 0x7F ))
    ec_write "${PWM_CTRL[$i]}" $new_ctrl

    # Set duty to 255 (100%)
    ec_write "${PWM_DUTY[$i]}" 255

    echo "  ${FAN_NAMES[$i]}: Set manual mode (PWM_CTRL=$(printf '0x%02x' $new_ctrl)), duty=255"
done

echo ""
echo ">>> Phase 3: Monitoring for 20 seconds (reading every 2s)..."
echo ""
printf "  %-4s  %-10s  %-10s  %-10s  %-8s  %-8s  %-8s\n" "Time" "CPU_FAN" "SYS_FAN1" "SYS_FAN2" "Duty1" "Duty2" "Duty3"
printf "  %-4s  %-10s  %-10s  %-10s  %-8s  %-8s  %-8s\n" "----" "-------" "--------" "--------" "-----" "-----" "-----"

for t in $(seq 0 2 20); do
    rpm1=$(read_sysfs_rpm 0)
    rpm2=$(read_sysfs_rpm 1)
    rpm3=$(read_sysfs_rpm 2)
    duty1=$(ec_read "${PWM_DUTY[0]}")
    duty2=$(ec_read "${PWM_DUTY[1]}")
    duty3=$(ec_read "${PWM_DUTY[2]}")
    printf "  %3ds  %-10s  %-10s  %-10s  %-8s  %-8s  %-8s\n" "$t" "${rpm1} RPM" "${rpm2} RPM" "${rpm3} RPM" "$duty1" "$duty2" "$duty3"

    # Check if EC is overwriting our values
    if [ "$duty1" -ne 255 ] || [ "$duty2" -ne 255 ] || [ "$duty3" -ne 255 ]; then
        echo ""
        echo "  !! EC OVERRIDE DETECTED: duty changed from 255!"
        echo "  !! Re-writing duty=255 to fight the EC..."
        for i in 0 1 2; do
            ec_write "${PWM_DUTY[$i]}" 255
        done
    fi

    [ "$t" -lt 20 ] && sleep 2
done

echo ""
echo ">>> Phase 4: Restoring original state..."
echo ""

# Restore original PWM control and duty registers
for i in 0 1 2; do
    ec_write "${PWM_CTRL[$i]}" "${BACKUP_PWM_CTRL[$i]}"
    ec_write "${PWM_DUTY[$i]}" "${BACKUP_PWM_DUTY[$i]}"
    echo "  ${FAN_NAMES[$i]}: Restored PWM_CTRL=$(printf '0x%02x' ${BACKUP_PWM_CTRL[$i]}), DUTY=${BACKUP_PWM_DUTY[$i]}"
done

# Restore main control register
ec_write $REG_FAN_MAIN_CTRL $BACKUP_MAIN_CTRL
ec_write $REG_FAN_CTL $BACKUP_FAN_CTL
echo "  FAN_MAIN_CTRL restored to $BACKUP_MAIN_CTRL"
echo "  FAN_CTL restored to $BACKUP_FAN_CTL"

echo ""
echo ">>> Done. Waiting 5s for fans to settle..."
sleep 5

echo ""
echo "  Final RPMs (sysfs):"
for i in 0 1 2; do
    echo "    ${FAN_NAMES[$i]}: $(read_sysfs_rpm $i) RPM"
done

echo ""
echo "============================================="
echo " Test complete."
echo "============================================="
