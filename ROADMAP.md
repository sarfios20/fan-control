# Roadmap

## Phase 1 - Foundation

- [ ] Initialize Cargo project structure
- [ ] Define CLI interface with `clap` (list, run, daemon subcommands)
- [ ] Parse TOML configuration file with `serde` and `toml`
- [ ] Read temperature sensors from sysfs/hwmon
- [ ] Read current fan speeds and PWM values from sysfs

## Phase 2 - Core Logic

- [ ] Implement temperature-speed curve interpolation
- [ ] Write PWM values to fan control files
- [ ] Enable/disable PWM manual control mode
- [ ] Implement `fan-control list` to display detected sensors and fans
- [ ] Implement `fan-control run` main loop with configurable interval

## Phase 3 - Daemon Mode

- [ ] Implement `fan-control daemon` with background process management
- [ ] Add signal handling (SIGHUP to reload config, SIGTERM for graceful shutdown)
- [ ] Restore automatic fan control on exit
- [ ] Add PID file management
- [ ] Integrate logging with `tracing` or `env_logger`

## Phase 4 - Safety and Robustness

- [ ] Set failsafe: maximum fan speed if sensor read fails
- [ ] Validate configuration on startup (paths exist, permissions, curve values)
- [ ] Add hysteresis to prevent rapid fan speed oscillation
- [ ] Handle sensor disconnection gracefully

## Phase 5 - TUI (Terminal UI)

- [ ] Interactive terminal dashboard with `ratatui`
- [ ] Real-time temperature and fan speed graphs
- [ ] Live view of active curve per fan
- [ ] Manual fan speed override from the UI
- [ ] Keyboard shortcuts for switching profiles
- [ ] Color-coded temperature thresholds (normal, warning, critical)

## Phase 6 - Polish

- [ ] Add systemd service unit file
- [ ] Add example configurations for common setups
- [ ] Write man page
- [ ] Publish to crates.io
- [ ] AUR package
