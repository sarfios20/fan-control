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
use crate::esp32::Esp32;
use crate::fan;
use crate::sensor;

pub fn run_loop(config_path: &Path) -> Result<()> {
    let cfg = Config::load(config_path)?;
    let interval = Duration::from_secs(cfg.general.interval_secs);
    let has_esp32_fans = cfg
        .fans
        .iter()
        .any(|fan| matches!(fan.target(), FanTarget::Esp32(_)));
    let mut esp32 = if has_esp32_fans {
        match Esp32::open(cfg.general.esp32_port.as_deref()) {
            Ok(mut connection) => {
                match connection.get_all() {
                    Ok(duties) => debug!("ESP32 connected; current fan duties: {duties:?}"),
                    Err(e) => warn!("ESP32 connected, but initial duty readback failed: {e}"),
                }
                Some(connection)
            }
            Err(e) => {
                error!("Failed to open ESP32 connection: {e}");
                None
            }
        }
    } else {
        None
    };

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
        .map(|f| {
            let ok = match f.target() {
                FanTarget::Sysfs(path) => fan::supports_manual_mode(Path::new(path)),
                FanTarget::Esp32(_) => esp32.is_some(),
            };
            if !ok && matches!(f.target(), FanTarget::Sysfs(_)) {
                warn!(
                    "[{}] does not support manual PWM control, leaving in BIOS mode",
                    f.name
                );
            }
            (f.name.clone(), ok)
        })
        .collect();

    let mut current_cfg = cfg;
    // Track the last temperature that caused a PWM change, per fan name
    let mut last_applied_temp: HashMap<String, f64> = HashMap::new();

    while !stop.load(Ordering::Relaxed) {
        if reload.swap(false, Ordering::Relaxed) {
            match Config::load(config_path) {
                Ok(new_cfg) => {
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
            if !controllable.get(&fc.name).copied().unwrap_or(false) {
                continue;
            }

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

                    let write_result = match fc.target() {
                        FanTarget::Sysfs(path) => fan::set_pwm(Path::new(path), pwm_val),
                        FanTarget::Esp32(channel) => match esp32.as_mut() {
                            Some(connection) => connection.set_pct(channel, speed_pct).map(|_| ()),
                            None => continue,
                        },
                    };
                    if let Err(e) = write_result {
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
                    match fc.target() {
                        FanTarget::Sysfs(path) => {
                            let _ = fan::set_pwm(Path::new(path), 255);
                        }
                        FanTarget::Esp32(channel) => {
                            if let Some(connection) = esp32.as_mut() {
                                let _ = connection.set_pct(channel, 100);
                            }
                        }
                    }
                    last_applied_temp.remove(&fc.name);
                }
            }
        }
        thread::sleep(interval);
    }

    for fc in &current_cfg.fans {
        match fc.target() {
            FanTarget::Sysfs(path) => {
                if controllable.get(&fc.name).copied().unwrap_or(false)
                    && let Err(e) = fan::restore_auto(Path::new(path))
                {
                    error!("Failed to restore {path}: {e}");
                }
            }
            FanTarget::Esp32(channel) => {
                if let Some(connection) = esp32.as_mut() {
                    match connection.set_pct(channel, 100) {
                        Ok(_) => info!(
                            "[{}] ESP32 channel {channel:?}: set fan to 100% for clean shutdown",
                            fc.name
                        ),
                        Err(e) => error!(
                            "[{}] failed to set ESP32 channel {channel:?} to 100% on shutdown: {e}",
                            fc.name
                        ),
                    }
                }
            }
        }
    }
    info!("Fan shutdown restoration complete.");

    Ok(())
}
