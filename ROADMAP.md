# Roadmap

## Phase 1 - Foundation

- [x] Initialize Cargo project structure
- [x] Define CLI interface with `clap` (list, run, daemon subcommands)
- [x] Parse TOML configuration file with `serde` and `toml`
- [x] Read temperature sensors from sysfs/hwmon
- [x] Read current fan speeds and PWM values from sysfs

## Phase 2 - Core Logic

- [x] Implement temperature-speed curve interpolation
- [x] Write PWM values to fan control files
- [x] Enable/disable PWM manual control mode
- [x] Implement `fan-control list` to display detected sensors and fans
- [x] Implement `fan-control run` main loop with configurable interval

## Phase 3 - Daemon Mode

- [x] Implement `fan-control daemon` with background process management
- [x] Add signal handling (SIGHUP to reload config, SIGTERM for graceful shutdown)
- [x] Restore automatic fan control on exit
- [x] Add PID file management
- [x] Integrate logging with `env_logger`

## Phase 4 - Safety and Robustness

- [x] Set failsafe: maximum fan speed if sensor read fails
- [x] Validate configuration on startup (paths exist, permissions, curve values)
- [x] Add hysteresis to prevent rapid fan speed oscillation
- [x] Handle sensor disconnection gracefully

## Phase 5 - TUI (Terminal UI)

- [x] Interactive terminal dashboard with `ratatui`
- [x] Real-time temperature and fan speed graphs
- [x] Live view of active curve per fan
- [x] Manual fan speed override from the UI
- [x] Keyboard shortcuts (select fan, manual/auto, adjust speed, reload config)
- [x] Color-coded temperature thresholds (green <50, yellow 50-70, red >70)

## Phase 6 - Polish

- [x] Add systemd service unit file
- [x] Add example configurations for common setups
- [ ] Write man page
- [ ] Publish to crates.io
- [ ] AUR package
