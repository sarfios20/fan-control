# fan-control

Controls my PC's fans from Linux based on temperature. Written in Rust.

The motherboard (Gigabyte B650 Eagle AX, ITE IT8628E chip) ignores manual PWM
from sysfs: its embedded controller takes the fans back within seconds. So the
fans are driven by an ESP32 that generates the PWM signal, and this daemon tells
it which speed to set over USB serial.

## How it works

- Every few seconds the daemon reads each fan's temperature sensor, looks up
  the speed on that fan's curve and sends it to the ESP32.
- Hysteresis (2 °C by default) stops a fan from going up and down around a
  curve point.
- If a sensor read fails, that fan goes to 100%. On a clean shutdown every fan
  goes to 100% too, because the ESP32 keeps the last speed it was given.
- Fans can also be driven through sysfs PWM on boards where that works.

## ESP32

The firmware is in `firmware/esp32-fan/`. Three channels, `case`, `cpu` and
`gpu`, on pins 18, 19 and 25, with 25 kHz PWM, the standard for 4-pin fans.

Serial protocol at 115200 baud, one command per line:

- `PCT:<fan>:<0-100>` sets the speed in percent
- `PWM:<fan>:<0-255>` sets the duty cycle directly
- `GET:<fan>` or `GET` reads the current duty

Replies are `OK:<value>` or `ERR:<message>`.

Two things that took a while to find:

- The CP2102 USB bridge wires DTR to the ESP32's reset pin and RTS to GPIO0.
  Opening the port with those lines active (`stty` does, and so does the
  `serialport` crate by default) leaves the board in reset and silent. The
  daemon clears both lines right after opening the port, and turns off `HUPCL`
  so closing the port doesn't reset the board either.
- About 6% of replies arrive corrupted, with 64 bytes of `0xFF` before the
  answer, lost somewhere in the USB layer. The ESP32 still applies the speed,
  so the daemon tries the command up to three times.

## Install and usage

### Installation

```bash
cargo build --release
sudo cp target/release/fan-control /usr/local/bin/
```

### Usage

```bash
# List detected sensors and fans
fan-control list

# Run with a configuration file
fan-control run --config /etc/fan-control/config.toml

# Run as a daemon
fan-control daemon --config /etc/fan-control/config.toml
```

### Configuration

Example `config.toml`:

```toml
[general]
interval_secs = 5
log_level = "info"
# Optional; defaults to /dev/ttyUSB0
esp32_port = "/dev/ttyUSB0"

# A sysfs PWM fan
[[fan]]
name = "cpu_fan"
pwm_path = "/sys/class/hwmon/hwmon3/pwm1"
sensor_path = "/sys/class/hwmon/hwmon3/temp1_input"

[fan.curve]
# temperature (C) = speed (%)
30 = 20
50 = 40
70 = 70
85 = 100

# An ESP32-backed fan, with the temperature read from a command
[[fan]]
name = "gpu_fan"
esp32_fan = "gpu"
sensor_command = "nvidia-smi --query-gpu=temperature.gpu --format=csv,noheader"

[fan.curve]
30 = 25
50 = 45
70 = 75
85 = 100
```

Each `[[fan]]` must set exactly one output target: `pwm_path` for a sysfs PWM
device, or `esp32_fan` for an ESP32 channel. Valid ESP32 channel names are
`case`, `cpu`, and `gpu`. The daemon drives ESP32 fans; the TUI does not yet
and skips them.

Each fan reads its temperature from `sensor_path` (a sysfs file) or
`sensor_command` (any command that prints a number, such as `nvidia-smi` or
`sensors -u`). The `hwmonN` index can change between boots, so a command that
names the chip is safer than a sysfs path.

## systemd

`fan-control.service` ties the service to the ESP32's physical USB path, so it
starts when the board appears and stops if it is unplugged. Change that path
for your machine.

## ec-research

Notes from trying to control the fans through the IT8628E registers directly.
ON/OFF mode and reprogramming the automatic curve both work, but only give
three speed levels. Manual PWM does not work.

## License

MIT
