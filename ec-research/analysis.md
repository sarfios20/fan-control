# Register Dump Analysis

## Key Finding: Why duty=255 didn't work

In the first test, we set manual mode (bit 7 clear in PWM ctrl) + duty=255.
The registers held their values (EC didn't overwrite), but fans DIDN'T speed up.
SYS_FAN1 and SYS_FAN2 actually got SLOWER.

## Root Cause Hypothesis

Looking at the it87 driver source, the IT8628E has `FEAT_FANCTL_ONOFF`. This means
the chip has TWO separate fan control mechanisms:

### Mechanism 1: SmartGuardian + PWM (what we tested)
- Register 0x13 bit N = 1 → SmartGuardian active for fan N
- PWM ctrl register bit 7: 1=auto, 0=manual
- In manual mode, PWM_DUTY register should set speed

### Mechanism 2: ON/OFF mode via FAN_CTL (what we SHOULD test)
- Register 0x13 bit N = 0 → SmartGuardian OFF, ON/OFF mode
- Register 0x14 bit N = 1 → Fan ON (full speed)
- Register 0x14 bit N = 0 → Fan OFF

The driver uses Mechanism 2 for `pwm_enable=0` (full speed):
```c
case 0: /* Full speed - for chips with has_fanctl_onoff */
    fan_main_ctrl &= ~BIT(nr);   // CLEAR SmartGuardian in 0x13
    write(FAN_MAIN_CTRL, ...);
    write(FAN_CTL, read(FAN_CTL) | BIT(nr));  // SET bit in 0x14
```

And Mechanism 1 for `pwm_enable=1` (manual PWM):
```c
case 1: /* Manual */
    pwm_ctrl &= ~0x80;           // CLEAR bit 7 in PWM ctrl
    write(PWM[nr], ...);
    fan_main_ctrl |= BIT(nr);    // SET SmartGuardian in 0x13
    write(FAN_MAIN_CTRL, ...);
```

## Current Register State (auto/BIOS mode)
- 0x13 = 0x77 = 01110111 → bits 0,1,2 SET (SmartGuardian active for fans 1-3)
- 0x14 = 0xC0 = 11000000 → bits 0,1,2 CLEAR (FAN_CTL off for fans 1-3)
- PWM ctrl regs all have bit 7 SET (auto mode)

## TEST RESULTS (2026-03-08)

### Approach A: ON/OFF mode — IT WORKS!
Registers: 0x13 bits 0-2 CLEARED (SmartGuardian off), 0x14 bits 0-2 SET (FAN_CTL on)

| Fan | Before (auto) | After (ON/OFF) | Change |
|-----|--------------|-----------------|--------|
| CPU_FAN  | 2163 RPM | 2177 RPM | ~same (was already fast) |
| SYS_FAN1 | 839 RPM  | 1490 RPM | +78% ! |
| SYS_FAN2 | 709 RPM  | 1236 RPM | +74% ! |

- RPMs held steady for 16 seconds — EC did NOT override
- Duty registers stayed at original values (66/63/63) — ON/OFF mode ignores duty
- This is binary: fans ON at hardware-level full, or OFF. No intermediate speed.

### Approach B & C: Not yet tested (script crashed)
Need to fix and re-run.

### Key Insight
ON/OFF mode via registers 0x13/0x14 works and the EC doesn't interfere!
But it's binary — we need to find how to do variable speed control.

Possible paths for variable speed:
1. ON/OFF mode + software PWM (rapid on/off cycling) — crude, bad for fans
2. Use the SmartGuardian auto-curve registers to program our OWN curves
   - Write custom temp limits and slopes to 0x60-0x77
   - Let the chip do its own fan curve, but with OUR parameters
   - This works WITH the chip instead of fighting it
3. Find if there's a way to make manual PWM work with ON/OFF mode disabled

## Next Test Plan

### Test A: ON/OFF mode (full speed) via direct registers
1. Clear bits 0-2 in reg 0x13 (SmartGuardian OFF)
2. Set bits 0-2 in reg 0x14 (FAN_CTL ON → full speed)
Expected: fans at maximum RPM

### Test B: Manual PWM with ON/OFF mode combined
1. Clear bits 0-2 in reg 0x13
2. Set bits 0-2 in reg 0x14
3. Also clear bit 7 in PWM ctrl + set duty
Expected: maybe the combination works

### Test C: Just write PWM ctrl registers with different bit patterns
The lower 7 bits of PWM ctrl (0x15/0x16/0x17) might encode something.
Current values: 0xD0 (CPU), 0xC0 (SYS1), 0xC0 (SYS2).
Bits 4-6 of 0xD0 = 101, of 0xC0 = 100. Could be PWM frequency or temp source.

## SmartGuardian Auto Curves (programmed by BIOS)
| Fan | Temp Off | Temp Start | Temp Full | Current Duty | PWM Start |
|-----|----------|------------|-----------|--------------|-----------|
| 1 (CPU)  | 0°C | 20°C | 70°C | 66/255 (25%) | 6 |
| 2 (SYS1) | 0°C | 20°C | 60°C | 63/255 (24%) | 5 |
| 3 (SYS2) | 0°C | 20°C | 60°C | 63/255 (24%) | 5 |

## Temperature readings
- Temp1: 35°C, Temp2: 42°C, Temp3: 78°C
- Temp4: 47°C, Temp5: 57°C

---

## SmartGuardian Curve Reprogramming Tests (2026-03-10)

### Register Layout (NEWER_AUTOPWM, from kernel it87 driver patch)
Each fan has 8 bytes at base: Fan1=0x60, Fan2=0x68, Fan3=0x70
```
+0: temp_off      (temperature where fan turns off)
+1: temp_start    (temperature where fan begins ramping)
+2: temp_full     (temperature where fan is at 100%)
+3: duty          (READ-ONLY: chip's current calculated duty cycle)
+4: slope         (bits 0-6: PWM increment per degree, bit 7: reserved)
+5: hysteresis    (bits 0-4: degrees of hysteresis)
+6: unknown       (all fans read 0)
+7: unknown       (Fan1=0xC0, Fan2=0xFF, Fan3=0x3E)
```

### Temperature Source
All 3 fans follow **Temp1** (~37-38°C, motherboard sensor).
Configured by bits 0-2 of PWM ctrl registers: 0x15=0xD0, 0x16=0xC0, 0x17=0xC0.
All have bits 0-2 = 0 → Temp1.

### Test Results: SYS_FAN2 (base 0x70)

#### temp_full sweep (temp_start=20, Temp1≈38°C)
| temp_full | RPM | Notes |
|-----------|-----|-------|
| 20-35 | ~1220 | Full speed (temp > temp_full) |
| 37 | ~1218 | Still full |
| 38 | ~1128 | Transition zone |
| 39 | ~780-914 | Transition/normal |
| 40+ | ~770-775 | Normal speed (temp between start and full) |

#### temp_start sweep (temp_full=60, Temp1≈37-38°C)
| temp_start | RPM | Notes |
|------------|-----|-------|
| 10-37 | ~770-776 | Normal speed (temp > temp_start) |
| 38 | ~771 | Still normal |
| 39 | ~582 | Low speed (temp < temp_start) |
| 40+ | ~579-581 | Low speed |

### Key Findings

1. **3 discrete speed levels, NOT linear PWM:**
   - Full (~1220 RPM): Temp >= temp_full
   - Normal (~770 RPM): temp_start <= Temp < temp_full
   - Low (~580 RPM): Temp < temp_start

2. **EC does NOT override** the SmartGuardian curve registers — values persist.

3. **slope register has NO visible effect** — tested values 1, 5, 50, 127.
   All produce same 3-level behavior.

4. **Register +3 is READ-ONLY** — always reflects current duty (~63),
   not a configurable parameter.

5. **Transition zone is ~1°C** — very abrupt level changes.

6. **Control is relative to Temp1** — since all fans follow the same sensor,
   we can independently place each fan in a different speed level by
   setting different temp_start/temp_full per fan.

### What doesn't work
- Changing slope → no effect
- Writing to +3 (duty) → chip overwrites with its own calculated value
- Manual PWM mode (bit 7 clear in PWM ctrl) → BIOS overrides

### Possible next steps
- Change temp source (bits 0-2 of PWM ctrl 0x15-0x17) to follow different sensors
- Test if other temp sources (Temp2=44°C, Temp3=70°C) give better control range
- Combine ON/OFF mode for full-speed override with SmartGuardian for variable
