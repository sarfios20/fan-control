# IT8628E Direct Fan Control — Gigabyte B650 Eagle AX

## Overview

The Gigabyte B650 Eagle AX uses an ITE IT8628E Super I/O chip for fan control.
The BIOS/EC firmware interferes with standard sysfs `pwm_enable=1` (manual mode),
causing fans to ramp down to 0 RPM within ~20 seconds.

**Solution**: Use the chip's ON/OFF mode via direct register writes, which the EC
does NOT override.

## Hardware Access

The IT8628E Environmental Controller is accessed via I/O ports:
- **Address port**: `0xa45` (write register number here)
- **Data port**: `0xa46` (read/write register value here)

Requires root access to `/dev/port`.

### Read a register
```
write register_number → port 0xa45
read value ← port 0xa46
```

### Write a register
```
write register_number → port 0xa45
write value → port 0xa46
```

## Control Registers

### Register 0x13 — FAN_MAIN_CTRL (SmartGuardian enable)

| Bit | Fan |
|-----|-----|
| 0   | CPU_FAN (fan1) |
| 1   | SYS_FAN1 (fan2) |
| 2   | SYS_FAN2 (fan3) |

- **Bit = 1**: SmartGuardian active (BIOS auto control)
- **Bit = 0**: ON/OFF mode (manual control via reg 0x14)

Default (BIOS auto): `0x77` (bits 0-2 all set)

### Register 0x14 — FAN_CTL (fan on/off)

Only effective when the corresponding SmartGuardian bit in 0x13 is CLEAR.

| Bit | Fan |
|-----|-----|
| 0   | CPU_FAN (fan1) |
| 1   | SYS_FAN1 (fan2) |
| 2   | SYS_FAN2 (fan3) |

- **Bit = 1**: Fan ON (full speed)
- **Bit = 0**: Fan OFF (0 RPM, or minimum if fan can't fully stop)

Default: `0xC0` (bits 6-7 set for other purposes, bits 0-2 clear)

## How To Control a Fan

### Step 1: Disable SmartGuardian for the fan
Clear the fan's bit in register 0x13.

### Step 2: Set ON or OFF in register 0x14
Set (ON) or clear (OFF) the fan's bit in register 0x14.

### Step 3: To restore auto mode
Set the fan's bit back in register 0x13. The BIOS SmartGuardian resumes control.

## Fan Mapping

| Fan Index | Bit | Header   | Register 0x13 | Register 0x14 | Notes |
|-----------|-----|----------|---------------|---------------|-------|
| 0         | 0   | CPU_FAN  | bit 0         | bit 0         | CPU heatsink, ~2100 RPM at full |
| 1         | 1   | SYS_FAN1 | bit 1         | bit 1         | GPU radiator, ~1490 RPM at full |
| 2         | 2   | SYS_FAN2 | bit 2         | bit 2         | 3x chassis fans via splitter, ~1236 RPM at full, ~340 RPM min (won't reach 0) |

## Examples

### Stop SYS_FAN1
```python
# Clear bit 1 in 0x13 (SmartGuardian OFF)
main = ec_read(0x13)
ec_write(0x13, main & ~0x02)

# Ensure bit 1 in 0x14 is clear (fan OFF)
ctl = ec_read(0x14)
ec_write(0x14, ctl & ~0x02)
```
Result: SYS_FAN1 → 0 RPM

### Full speed SYS_FAN1
```python
# Clear bit 1 in 0x13 (SmartGuardian OFF) — if not already
main = ec_read(0x13)
ec_write(0x13, main & ~0x02)

# Set bit 1 in 0x14 (fan ON)
ctl = ec_read(0x14)
ec_write(0x14, ctl | 0x02)
```
Result: SYS_FAN1 → ~1490 RPM

### Restore SYS_FAN1 to BIOS auto
```python
# Set bit 1 in 0x13 (SmartGuardian ON)
main = ec_read(0x13)
ec_write(0x13, main | 0x02)
```
Result: SYS_FAN1 → BIOS-controlled speed (~840 RPM at idle)

### Restore ALL fans to BIOS auto
```python
ec_write(0x13, 0x77)  # SmartGuardian ON for all
ec_write(0x14, 0xC0)  # FAN_CTL default
```

## Limitations

- **Binary control only**: ON/OFF mode gives full speed or off — no intermediate PWM.
- **No variable speed via manual PWM**: Writing to PWM duty registers (0x63/0x6b/0x73)
  while in manual mode (bit 7 clear in PWM ctrl) has no effect on actual fan speed.
  The chip accepts the register writes but doesn't change the output.
- **SYS_FAN2 doesn't fully stop**: The 3-fan splitter/hub has a minimum speed of ~340 RPM.

## Possible Path to Variable Speed

The SmartGuardian has programmable fan curve registers (0x60-0x77) that define
temperature thresholds and PWM slopes. Reprogramming these could allow custom
curves without fighting the EC. This is the next area to investigate.

## Safety Notes

- Always keep CPU_FAN running — CPU can overheat in seconds.
- Wait at least 5 seconds between register writes to avoid chip issues.
- Restore to auto mode (`ec_write(0x13, 0x77)`) on any failure.
