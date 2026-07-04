# IT8628E Direct Register Access — Research Notes

## Chip Location
- **Super I/O chip**: ITE IT8628E, revision 2
- **Base address**: 0xa40 (from `dmesg`)
- **Environmental Controller I/O ports**: 0xa45 (address), 0xa46 (data)
  - Write register number to 0xa45, then read/write data at 0xa46

## Register Map (from it87 driver source)

### General
| Register | Addr | Description |
|----------|------|-------------|
| CONFIG   | 0x00 | Configuration. Bit 6 = start measurement |
| BANK     | 0x06 | Bank selection |
| FAN_DIV  | 0x0b | Fan clock dividers |
| FAN_16BIT| 0x0c | 16-bit fan mode enable |

### Fan Control (key registers)
| Register         | Addr                       | Description |
|------------------|----------------------------|-------------|
| FAN_MAIN_CTRL    | 0x13                       | SmartGuardian enable. Bits 0-2 = fans 0-2. Bit set = SmartGuardian (auto), bit clear = ON/OFF mode |
| FAN_CTL          | 0x14                       | Fan on/off control. Bits 0-2 = fans 0-2 |
| PWM[0..5]        | 0x15, 0x16, 0x17, 0x7f, 0xa7, 0xaf | PWM control register. Bit 7: 1=auto, 0=manual |
| PWM_DUTY[0..5]   | 0x63, 0x6b, 0x73, 0x7b, 0xa3, 0xab | PWM duty cycle (0-255) |

### Fan Tachometer (RPM reading)
| Register    | Addr                       | Description |
|-------------|----------------------------|-------------|
| FAN[1..3]   | 0x0d, 0x0e, 0x0f          | Fan count (low byte) |
| FANX[1..3]  | 0x18, 0x19, 0x1a          | Fan count (high byte, 16-bit mode) |
| FAN[4..6]   | 0x80, 0x81, 0x82          | Fan 4-6 count (low byte) |
| FANX[4..6]  | 0x88, 0x89, 0x8a          | Fan 4-6 count (high byte) |

RPM formula (16-bit mode): `RPM = 1350000 / (high_byte << 8 | low_byte)`
If count = 0xFFFF or 0, fan is stopped or not present.

## Fan Mapping (hwmon3, confirmed)
| hwmon  | Header   | PWM reg | DUTY reg | Fan count regs | Status |
|--------|----------|---------|----------|----------------|--------|
| fan1/pwm1 | CPU_FAN  | 0x15 | 0x63 | 0x0d/0x18 | ~1962 RPM, PWM=66, auto |
| fan2/pwm2 | SYS_FAN1 | 0x16 | 0x6b | 0x0e/0x19 | ~744 RPM, PWM=63, auto |
| fan3/pwm3 | SYS_FAN2 | 0x17 | 0x73 | 0x0f/0x1a | ~633 RPM, PWM=63, auto |
| fan4/pwm4 | SYS_FAN3 | 0x7f | 0x7b | 0x80/0x88 | No fan connected |
| fan5/pwm5 | (none)   | 0xa7 | 0xa3 | 0x81/0x89 | No fan connected |

## The Problem
When setting `pwm_enable=1` via sysfs (manual mode), the BIOS/EC periodically overwrites
the PWM registers, causing fans to ramp down to 0 RPM within ~20 seconds.

## Approach: Direct Register Bypass
The sysfs driver sets manual mode by:
1. Setting SmartGuardian bit in reg 0x13 (yes, SET for manual on newer chips)
2. Clearing bit 7 in PWM control register (0x15/0x16/0x17)
3. Writing duty to PWM_DUTY register (0x63/0x6b/0x73)

The EC/BIOS likely polls and restores these registers on a timer. Two possible approaches:

### A) Aggressive manual write loop
Write PWM duty directly to registers every ~1 second, faster than the EC can override.
Simple but crude — races with the EC constantly.

### B) Disable SmartGuardian + set manual in one atomic operation
Some ITE chips have an "EC lock" or "force" bit. If we can find it, we can tell the EC
to back off. This would be cleaner but may not exist on IT8628E.

### C) Investigate what the BIOS EC firmware actually does
Read register 0x13 and PWM registers in a loop to see how the EC changes them over time.
This tells us the exact interference pattern.

## Next Step
1. First: read all relevant registers to understand current state
2. Try approach A: set manual mode + 100% duty via direct I/O, monitor for 20 seconds
3. If EC overwrites, try continuous write loop approach
