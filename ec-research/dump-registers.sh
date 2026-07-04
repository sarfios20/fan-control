#!/usr/bin/env bash
# dump-registers.sh — Dump all relevant IT8628E registers for analysis
set -eu

ADDR_PORT=0xa45
DATA_PORT=0xa46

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

hex() {
    printf '0x%02x' "$1"
}

bin8() {
    python3 -c "print(format($1, '08b'))"
}

if [ "$(id -u)" -ne 0 ]; then
    echo "ERROR: Must run as root"
    exit 1
fi

echo "============================================="
echo " IT8628E Full Register Dump"
echo "============================================="
echo ""

echo "=== General Config ==="
for reg in 0x00 0x01 0x02 0x03 0x04 0x05 0x06 0x07 0x08 0x0a 0x0b 0x0c; do
    val=$(ec_read $reg)
    echo "  Reg $(printf '0x%02x' $reg) = $(hex $val) ($(bin8 $val)) dec=$val"
done

echo ""
echo "=== Fan Main Control & On/Off ==="
for reg in 0x13 0x14; do
    val=$(ec_read $reg)
    echo "  Reg $(printf '0x%02x' $reg) = $(hex $val) ($(bin8 $val)) dec=$val"
done

echo ""
echo "=== PWM Control Registers (bit7=auto/manual, bits0-6=?) ==="
for reg in 0x15 0x16 0x17 0x7f 0xa7 0xaf; do
    val=$(ec_read $reg)
    echo "  Reg $(printf '0x%02x' $reg) = $(hex $val) ($(bin8 $val)) bit7=$(( val >> 7 )) low7=$(( val & 0x7F ))"
done

echo ""
echo "=== PWM Duty Registers ==="
for reg in 0x63 0x6b 0x73 0x7b 0xa3 0xab; do
    val=$(ec_read $reg)
    echo "  Reg $(printf '0x%02x' $reg) = $(hex $val) dec=$val  ($(( val * 100 / 255 ))%)"
done

echo ""
echo "=== Fan Tachometer Registers ==="
echo "  --- 16-bit fan counts (low/high) ---"
for i in 0 1 2; do
    low_reg=$((0x0d + i))
    high_reg=$((0x18 + i))
    low=$(ec_read $low_reg)
    high=$(ec_read $high_reg)
    count=$(( (high << 8) | low ))
    if [ "$count" -gt 0 ] && [ "$count" -lt 65535 ]; then
        rpm=$(( 1350000 / count ))
    else
        rpm=0
    fi
    echo "  Fan$((i+1)): low=$(hex $low) high=$(hex $high) count=$count RPM=$rpm"
done
for i in 0 1 2; do
    low_reg=$((0x80 + i))
    high_reg=$((0x88 + i))
    low=$(ec_read $low_reg)
    high=$(ec_read $high_reg)
    count=$(( (high << 8) | low ))
    if [ "$count" -gt 0 ] && [ "$count" -lt 65535 ]; then
        rpm=$(( 1350000 / count ))
    else
        rpm=0
    fi
    echo "  Fan$((i+4)): low=$(hex $low) high=$(hex $high) count=$count RPM=$rpm"
done

echo ""
echo "=== SmartGuardian Automatic Fan Control Registers ==="
echo "  These registers define auto fan curves the chip uses internally."
echo ""
echo "  --- Temperature limits (auto fan curve points) ---"
# IT8628E SmartGuardian temp limit registers per fan (from IT8728F datasheet)
# Fan1: 0x60, 0x61, 0x62 (temp off, start, full)
# Fan2: 0x68, 0x69, 0x6a
# Fan3: 0x70, 0x71, 0x72
for fan in 1 2 3; do
    base=$(( 0x60 + (fan - 1) * 8 ))
    t_off=$(ec_read $base)
    t_start=$(ec_read $((base + 1)))
    t_full=$(ec_read $((base + 2)))
    echo "  Fan$fan: temp_off=$(hex $t_off)=${t_off}C  temp_start=$(hex $t_start)=${t_start}C  temp_full=$(hex $t_full)=${t_full}C"
done

echo ""
echo "  --- PWM start/slope values ---"
# Fan1: 0x64, 0x65, 0x66, 0x67
# Fan2: 0x6c, 0x6d, 0x6e, 0x6f
# Fan3: 0x74, 0x75, 0x76, 0x77
for fan in 1 2 3; do
    base=$(( 0x64 + (fan - 1) * 8 ))
    pwm_start=$(ec_read $base)
    # delta/slope registers
    r1=$(ec_read $((base + 1)))
    r2=$(ec_read $((base + 2)))
    r3=$(ec_read $((base + 3)))
    echo "  Fan$fan: pwm_start=$pwm_start  delta1=$r1  delta2=$r2  delta3=$r3"
done

echo ""
echo "  --- SmartGuardian temp source mapping ---"
# Register 0x56 bits define which temp sensor each fan follows
for reg in 0x56 0x57 0x58 0x59 0x5a 0x5b 0x5c 0x5d 0x5e 0x5f; do
    val=$(ec_read $reg)
    echo "  Reg $(printf '0x%02x' $reg) = $(hex $val) ($(bin8 $val))"
done

echo ""
echo "=== Temperature Sensor Readings ==="
# Temp registers: 0x29, 0x2a, 0x2b (+ extended at 0x50, 0x51, 0x52)
for i in 0 1 2; do
    main_reg=$((0x29 + i))
    ext_reg=$((0x50 + i))
    main=$(ec_read $main_reg)
    ext=$(ec_read $ext_reg)
    echo "  Temp$((i+1)): main=${main}C  ext_bits=$(hex $ext)"
done
# Extra temp sensors
for i in 0 1 2; do
    reg=$((0x2d + i))
    val=$(ec_read $reg)
    echo "  Temp$((i+4)): ${val}C  (reg $(printf '0x%02x' $reg))"
done

echo ""
echo "=== PWM Clock/Frequency Registers ==="
for reg in 0x00 0x01 0x02 0x03 0x04 0x05 0x06; do
    # These are in the 0x00-0x07 range but some overlap with config
    # Let's read PWM frequency specific registers
    true
done
# PWM frequency registers (from driver: IT87_REG_PWM_FREQ)
# Varies by chip, but commonly:
for reg in 0x10 0x11 0x12; do
    val=$(ec_read $reg)
    echo "  Reg $(printf '0x%02x' $reg) = $(hex $val) ($(bin8 $val))"
done

echo ""
echo "=== Full hex dump of registers 0x00-0xbf ==="
for row in $(seq 0 16 176); do
    printf '  0x%02x: ' $row
    for col in $(seq 0 15); do
        reg=$((row + col))
        if [ $reg -le 191 ]; then
            val=$(ec_read $reg)
            printf '%02x ' "$val"
        fi
    done
    echo ""
done

echo ""
echo "============================================="
echo " Dump complete."
echo "============================================="
