#!/usr/bin/env bash
# test-approaches.sh — Test multiple approaches to override IT8628E fan control
#
# Approach A: ON/OFF mode (SmartGuardian OFF + FAN_CTL ON)
# Approach B: Manual PWM mode (SmartGuardian ON + bit7 clear + duty 255)
# Approach C: Combined (SmartGuardian OFF + FAN_CTL ON + duty 255)
#
set -eu

ADDR_PORT=0xa45
DATA_PORT=0xa46

REG_FAN_MAIN_CTRL=0x13
REG_FAN_CTL=0x14
PWM_CTRL=(0x15 0x16 0x17)
PWM_DUTY=(0x63 0x6b 0x73)
FAN_NAMES=("CPU_FAN" "SYS_FAN1" "SYS_FAN2")
HWMON="/sys/class/hwmon/hwmon3"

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

read_sysfs_rpm() {
    local fan_num=$(( $1 + 1 ))
    cat "$HWMON/fan${fan_num}_input" 2>/dev/null || echo "N/A"
}

show_state() {
    local label="$1"
    local main_ctrl fan_ctl
    main_ctrl=$(ec_read $REG_FAN_MAIN_CTRL)
    fan_ctl=$(ec_read $REG_FAN_CTL)
    echo "  [$label]"
    printf "    0x13=0x%02x  0x14=0x%02x  " "$main_ctrl" "$fan_ctl"
    for i in 0 1 2; do
        local ctrl=$(ec_read "${PWM_CTRL[$i]}")
        local duty=$(ec_read "${PWM_DUTY[$i]}")
        printf "${FAN_NAMES[$i]}:ctrl=0x%02x,duty=%d  " "$ctrl" "$duty"
    done
    echo ""
    printf "    RPMs: "
    for i in 0 1 2; do
        printf "${FAN_NAMES[$i]}=%s  " "$(read_sysfs_rpm $i)"
    done
    echo ""
}

monitor() {
    local seconds=$1
    echo "  Monitoring for ${seconds}s..."
    for t in $(seq 0 2 "$seconds"); do
        printf "    %2ds: " "$t"
        for i in 0 1 2; do
            local duty=$(ec_read "${PWM_DUTY[$i]}")
            printf "${FAN_NAMES[$i]}=%sRPM(d=%d)  " "$(read_sysfs_rpm $i)" "$duty"
        done
        echo ""
        [ "$t" -lt "$seconds" ] && sleep 2
    done
}

backup_registers() {
    BAK_MAIN_CTRL=$(ec_read $REG_FAN_MAIN_CTRL)
    BAK_FAN_CTL=$(ec_read $REG_FAN_CTL)
    for i in 0 1 2; do
        BAK_PWM_CTRL[$i]=$(ec_read "${PWM_CTRL[$i]}")
        BAK_PWM_DUTY[$i]=$(ec_read "${PWM_DUTY[$i]}")
    done
}

restore_registers() {
    echo "  Restoring registers (5s delay between writes)..."
    for i in 0 1 2; do
        ec_write "${PWM_CTRL[$i]}" "${BAK_PWM_CTRL[$i]}"
        ec_write "${PWM_DUTY[$i]}" "${BAK_PWM_DUTY[$i]}"
        sleep 5
    done
    ec_write $REG_FAN_MAIN_CTRL $BAK_MAIN_CTRL
    ec_write $REG_FAN_CTL $BAK_FAN_CTL
    echo "  Waiting 10s for fans to settle before next approach..."
    sleep 10
    show_state "After restore"
}

if [ "$(id -u)" -ne 0 ]; then
    echo "ERROR: Must run as root"
    exit 1
fi

echo "============================================="
echo " IT8628E Multi-Approach Test"
echo "============================================="

# Save initial state
declare -a BAK_PWM_CTRL BAK_PWM_DUTY
backup_registers
echo ""
show_state "Initial state"

# =============================================
echo ""
echo "============================================="
echo " APPROACH A: ON/OFF mode"
echo " SmartGuardian OFF (clear bits 0-2 in 0x13)"
echo " FAN_CTL ON (set bits 0-2 in 0x14)"
echo "============================================="
echo ""

# Clear SmartGuardian bits for fans 0-2
current_main=$(ec_read $REG_FAN_MAIN_CTRL)
new_main=$(( current_main & ~7 ))  # clear bits 0-2
ec_write $REG_FAN_MAIN_CTRL $new_main
echo "  Wrote 0x13, waiting 5s..."
sleep 5

# Set FAN_CTL bits for fans 0-2 (ON)
current_ctl=$(ec_read $REG_FAN_CTL)
new_ctl=$(( current_ctl | 7 ))  # set bits 0-2
ec_write $REG_FAN_CTL $new_ctl
echo "  Wrote 0x14, waiting 5s..."
sleep 5

show_state "Approach A applied"
monitor 16

# Check if EC reverted anything
show_state "Approach A final"
restore_registers

# =============================================
echo ""
echo "============================================="
echo " APPROACH B: Manual PWM (same as test 1 but"
echo " with monitoring of ALL control registers)"
echo " SmartGuardian ON + bit7 clear + duty 255"
echo "============================================="
echo ""

backup_registers

for i in 0 1 2; do
    # Set SmartGuardian bit
    current_main=$(ec_read $REG_FAN_MAIN_CTRL)
    new_main=$(( current_main | (1 << i) ))
    ec_write $REG_FAN_MAIN_CTRL $new_main

    # Clear bit 7 in PWM ctrl (manual mode)
    ctrl=${BAK_PWM_CTRL[$i]}
    new_ctrl=$(( ctrl & 0x7F ))
    ec_write "${PWM_CTRL[$i]}" $new_ctrl

    # Set duty 255
    ec_write "${PWM_DUTY[$i]}" 255

    echo "  ${FAN_NAMES[$i]} set, waiting 5s..."
    sleep 5
done

show_state "Approach B applied"
monitor 16
show_state "Approach B final"
restore_registers

# =============================================
echo ""
echo "============================================="
echo " APPROACH C: Combined"
echo " SmartGuardian OFF + FAN_CTL ON + manual"
echo " mode (bit7 clear) + duty 255"
echo "============================================="
echo ""

backup_registers

# Clear SmartGuardian, enable FAN_CTL
current_main=$(ec_read $REG_FAN_MAIN_CTRL)
new_main=$(( current_main & ~7 ))
ec_write $REG_FAN_MAIN_CTRL $new_main
echo "  Wrote 0x13, waiting 5s..."
sleep 5

current_ctl=$(ec_read $REG_FAN_CTL)
new_ctl=$(( current_ctl | 7 ))
ec_write $REG_FAN_CTL $new_ctl
echo "  Wrote 0x14, waiting 5s..."
sleep 5

# Also set manual mode + max duty
for i in 0 1 2; do
    ctrl=${BAK_PWM_CTRL[$i]}
    new_ctrl=$(( ctrl & 0x7F ))
    ec_write "${PWM_CTRL[$i]}" $new_ctrl
    ec_write "${PWM_DUTY[$i]}" 255
    echo "  ${FAN_NAMES[$i]} set, waiting 5s..."
    sleep 5
done

show_state "Approach C applied"
monitor 16
show_state "Approach C final"
restore_registers

echo ""
echo "============================================="
echo " All tests complete."
echo "============================================="
