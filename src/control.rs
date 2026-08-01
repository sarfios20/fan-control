use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use log::{debug, error, info, warn};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::flag;

use crate::config::{self, Config, FanTarget};
use crate::fan;
use crate::sensor;

pub fn run_loop(config_path: &Path) -> Result<()> {
    let cfg = Config::load(config_path)?;
    let interval = Duration::from_secs(cfg.general.interval_secs);
    let esp32_port = cfg.general.esp32_port.as_deref().unwrap_or("/dev/ttyUSB0");
    let pwm_paths: Vec<String> = cfg
        .fans
        .iter()
        .filter_map(|f| match f.target() {
            FanTarget::Sysfs(path) => Some(path.to_owned()),
            FanTarget::Esp32(channel) => {
                warn!(
                    "[{}] ESP32 channel {channel:?} on {esp32_port} is not yet supported by the daemon; skipping",
                    f.name,
                );
                None
            }
        })
        .collect();

    let stop = Arc::new(AtomicBool::new(false));
    let reload = Arc::new(AtomicBool::new(false));

    flag::register(SIGINT, Arc::clone(&stop))?;
    flag::register(SIGTERM, Arc::clone(&stop))?;
    flag::register(SIGHUP, Arc::clone(&reload))?;

    info!(
        "fan-control running ({} fan(s), interval {}s, hysteresis {:.1}°C)",
        cfg.fans.len(),
        cfg.general.interval_secs,
        cfg.general.hysteresis_c
    );

    // Probe which fans support manual PWM control
    let controllable: HashMap<String, bool> = cfg
        .fans
        .iter()
        .filter_map(|f| {
            let FanTarget::Sysfs(path) = f.target() else {
                return None;
            };
            let ok = fan::supports_manual_mode(Path::new(path));
            if !ok {
                warn!(
                    "[{}] does not support manual PWM control, leaving in BIOS mode",
                    f.name
                );
            }
            Some((path.to_owned(), ok))
        })
        .collect();

    let mut current_cfg = cfg;
    // Track the last temperature that caused a PWM change, per fan name
    let mut last_applied_temp: HashMap<String, f64> = HashMap::new();

    while !stop.load(Ordering::Relaxed) {
        if reload.swap(false, Ordering::Relaxed) {
            match Config::load(config_path) {
                Ok(new_cfg) => {
                    let esp32_port = new_cfg
                        .general
                        .esp32_port
                        .as_deref()
                        .unwrap_or("/dev/ttyUSB0");
                    for fan in &new_cfg.fans {
                        if let FanTarget::Esp32(channel) = fan.target() {
                            warn!(
                                "[{}] ESP32 channel {channel:?} on {esp32_port} is not yet supported by the daemon; skipping",
                                fan.name
                            );
                        }
                    }
                    info!("Configuration reloaded");
                    current_cfg = new_cfg;
                    last_applied_temp.clear();
                }
                Err(e) => {
                    error!("Failed to reload config, keeping current: {e}");
                }
            }
        }

        let hysteresis = current_cfg.general.hysteresis_c;
        let mut cmd_cache = HashMap::new();

        for fc in &current_cfg.fans {
            let FanTarget::Sysfs(path) = fc.target() else {
                continue;
            };
            if !controllable.get(path).copied().unwrap_or(false) {
                continue;
            }

            let pwm_path = Path::new(path);
            let temp_result = sensor::read_fan_temperature(fc, &mut cmd_cache);

            match temp_result {
                Ok(temp_c) => {
                    // Hysteresis: only update if temp changed enough
                    if let Some(&last_temp) = last_applied_temp.get(&fc.name)
                        && (temp_c - last_temp).abs() < hysteresis
                    {
                        debug!(
                            "[{}] {:.1}°C (within {:.1}°C hysteresis of {:.1}°C, skipping)",
                            fc.name, temp_c, hysteresis, last_temp
                        );
                        continue;
                    }

                    let speed_pct = config::interpolate_curve(&fc.curve, temp_c);
                    let pwm_val = fan::pct_to_pwm(speed_pct);

                    if let Err(e) = fan::set_pwm(pwm_path, pwm_val) {
                        error!("[{}] failed to set PWM: {e}", fc.name);
                        continue;
                    }

                    last_applied_temp.insert(fc.name.clone(), temp_c);
                    info!(
                        "[{}] {:.1}°C -> {}% (PWM {}/255)",
                        fc.name, temp_c, speed_pct, pwm_val
                    );
                }
                Err(e) => {
                    error!("[{}] failed to read sensor: {e}", fc.name);
                    warn!("[{}] FAILSAFE: setting fan to 100%", fc.name);
                    let _ = fan::set_pwm(pwm_path, 255);
                    last_applied_temp.remove(&fc.name);
                }
            }
        }
        thread::sleep(interval);
    }

    for p in &pwm_paths {
        if controllable.get(p).copied().unwrap_or(false)
            && let Err(e) = fan::restore_auto(Path::new(p))
        {
            error!("Failed to restore {p}: {e}");
        }
    }
    info!("All fans restored to auto mode.");

    Ok(())
}
