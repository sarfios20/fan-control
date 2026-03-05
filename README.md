# fan-control

Command-line tool written in Rust to control your PC fans based on system sensor temperatures.

## Features

- Temperature sensor reading (CPU, GPU, disks, etc.) via `lm-sensors` / sysfs.
- Fan speed control through configurable temperature-speed curves.
- TOML configuration file for defining custom profiles and curves.
- Daemon mode that monitors temperatures and adjusts fans in real time.
- Support for multiple fans with independent curves.
- Logging with configurable levels for debugging and monitoring.

## Requirements

- Linux with sysfs/hwmon support
- `lm-sensors` installed and configured (`sensors-detect`)
- Write permissions on PWM control files (`/sys/class/hwmon/...`)

## Installation

```bash
cargo build --release
sudo cp target/release/fan-control /usr/local/bin/
```

## Usage

```bash
# List detected sensors and fans
fan-control list

# Run with a configuration file
fan-control run --config /etc/fan-control/config.toml

# Run as a daemon
fan-control daemon --config /etc/fan-control/config.toml
```

## Configuration

Example `config.toml`:

```toml
[general]
interval_secs = 5
log_level = "info"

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
```

## License

MIT
