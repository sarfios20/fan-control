use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

/// Read the current PWM value (0-255) from a sysfs pwm file.
pub fn read_pwm(path: &Path) -> Result<u32> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read PWM: {}", path.display()))?;
    let value: u32 = raw
        .trim()
        .parse()
        .with_context(|| format!("failed to parse PWM value: {:?}", raw.trim()))?;
    Ok(value)
}

/// Read the current fan speed in RPM from a fan*_input file.
pub fn read_fan_rpm(path: &Path) -> Result<u32> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read fan RPM: {}", path.display()))?;
    let rpm: u32 = raw
        .trim()
        .parse()
        .with_context(|| format!("failed to parse fan RPM: {:?}", raw.trim()))?;
    Ok(rpm)
}

/// Discover all hwmon devices and their PWM/fan outputs.
pub fn discover_fans() -> Result<Vec<FanInfo>> {
    let mut fans = Vec::new();
    let hwmon = Path::new("/sys/class/hwmon");

    if !hwmon.exists() {
        anyhow::bail!("sysfs hwmon not available at /sys/class/hwmon");
    }

    for entry in fs::read_dir(hwmon).context("failed to read /sys/class/hwmon")? {
        let entry = entry?;
        let dir = entry.path();

        let name = fs::read_to_string(dir.join("name"))
            .unwrap_or_default()
            .trim()
            .to_string();

        for i in 1..=16 {
            let pwm_path = dir.join(format!("pwm{i}"));
            if pwm_path.exists() {
                let fan_input_path = dir.join(format!("fan{i}_input"));
                let rpm = if fan_input_path.exists() {
                    read_fan_rpm(&fan_input_path).ok()
                } else {
                    None
                };

                let pwm = read_pwm(&pwm_path).ok();

                let enable_path = dir.join(format!("pwm{i}_enable"));
                let mode = fs::read_to_string(&enable_path)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok());

                fans.push(FanInfo {
                    hwmon_name: name.clone(),
                    pwm_path: pwm_path.to_string_lossy().to_string(),
                    current_pwm: pwm,
                    current_rpm: rpm,
                    mode,
                });
            }
        }
    }

    fans.sort_by(|a, b| a.pwm_path.cmp(&b.pwm_path));
    Ok(fans)
}

/// Set a fan to manual mode and write a PWM value (0-255).
///
/// Some chips (e.g. IT8628E on certain headers) reject manual mode —
/// writing pwm_enable=1 silently reverts to 0 (off), stopping the fan.
/// This function detects that and returns an error instead of leaving the fan off.
pub fn set_pwm(pwm_path: &Path, value: u32) -> Result<()> {
    let enable_path = pwm_enable_path(pwm_path);

    // Read current mode before changing
    let current_mode = fs::read_to_string(&enable_path)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());

    // Only switch to manual if not already in manual mode
    if current_mode != Some(1) {
        fs::write(&enable_path, "1")
            .with_context(|| format!("failed to set manual mode: {}", enable_path.display()))?;

        // Verify the chip accepted manual mode
        let readback = fs::read_to_string(&enable_path)
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());

        if readback != Some(1) {
            // Restore auto mode so the fan doesn't stay off
            let _ = fs::write(&enable_path, "2");
            anyhow::bail!(
                "{}: chip rejected manual mode (pwm_enable reverted to {}), restored auto mode",
                pwm_path.display(),
                readback.map(|v| v.to_string()).unwrap_or("?".into())
            );
        }
    }

    let clamped = value.min(255);
    fs::write(pwm_path, clamped.to_string())
        .with_context(|| format!("failed to write PWM {clamped}: {}", pwm_path.display()))?;
    Ok(())
}

/// Probe whether a fan supports manual PWM control.
/// Returns true if pwm_enable=1 is accepted by the hardware.
/// Restores the original mode after probing.
pub fn supports_manual_mode(pwm_path: &Path) -> bool {
    let enable_path = pwm_enable_path(pwm_path);

    let original = fs::read_to_string(&enable_path)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());

    if original == Some(1) {
        return true;
    }

    if fs::write(&enable_path, "1").is_err() {
        return false;
    }

    let readback = fs::read_to_string(&enable_path)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok());

    // Restore original mode
    if let Some(orig) = original {
        let _ = fs::write(&enable_path, orig.to_string());
    }

    readback == Some(1)
}

/// Restore a fan to automatic (BIOS) mode.
pub fn restore_auto(pwm_path: &Path) -> Result<()> {
    let enable_path = pwm_enable_path(pwm_path);
    fs::write(&enable_path, "2")
        .with_context(|| format!("failed to restore auto mode: {}", enable_path.display()))?;
    Ok(())
}

/// Convert a speed percentage (0-100) to a PWM value (0-255).
pub fn pct_to_pwm(pct: u32) -> u32 {
    (pct.min(100) as f64 * 255.0 / 100.0).round() as u32
}

/// Derive the pwm_enable path from a pwm path (e.g. pwm3 -> pwm3_enable).
fn pwm_enable_path(pwm_path: &Path) -> std::path::PathBuf {
    let mut s = pwm_path.as_os_str().to_os_string();
    s.push("_enable");
    std::path::PathBuf::from(s)
}

#[derive(Debug)]
pub struct FanInfo {
    pub hwmon_name: String,
    pub pwm_path: String,
    pub current_pwm: Option<u32>,
    pub current_rpm: Option<u32>,
    /// PWM enable mode: 0=off, 1=manual, 2=automatic
    pub mode: Option<u32>,
}
