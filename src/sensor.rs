use anyhow::{Context, Result};
use std::fs;
use std::path::Path;
use std::process::Command;

/// Read a temperature value from a sysfs hwmon sensor file.
/// The sysfs value is in millidegrees Celsius; this returns degrees Celsius.
pub fn read_temperature(path: &Path) -> Result<f64> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read sensor: {}", path.display()))?;
    let millidegrees: f64 = raw
        .trim()
        .parse()
        .with_context(|| format!("failed to parse sensor value: {:?}", raw.trim()))?;
    Ok(millidegrees / 1000.0)
}

/// Read a temperature value by running an external command.
/// The command is executed via `sh -c` and must output a numeric value in degrees Celsius.
pub fn read_temperature_command(command: &str) -> Result<f64> {
    let output = Command::new("sh")
        .args(["-c", command])
        .output()
        .with_context(|| format!("failed to execute sensor command: {command}"))?;

    anyhow::ensure!(
        output.status.success(),
        "sensor command failed (exit {}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let temp: f64 = stdout
        .trim()
        .parse()
        .with_context(|| format!("failed to parse sensor command output: {:?}", stdout.trim()))?;

    Ok(temp)
}

/// Discover all hwmon devices and their temperature inputs.
pub fn discover_sensors() -> Result<Vec<SensorInfo>> {
    let mut sensors = Vec::new();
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

        // Look for temp*_input files
        for i in 1..=16 {
            let temp_path = dir.join(format!("temp{i}_input"));
            if temp_path.exists() {
                let label_path = dir.join(format!("temp{i}_label"));
                let label = fs::read_to_string(label_path)
                    .ok()
                    .map(|s| s.trim().to_string());

                let temp = read_temperature(&temp_path).ok();

                sensors.push(SensorInfo {
                    hwmon_name: name.clone(),
                    label,
                    path: temp_path.to_string_lossy().to_string(),
                    current_temp_c: temp,
                });
            }
        }
    }

    sensors.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(sensors)
}

#[derive(Debug)]
pub struct SensorInfo {
    pub hwmon_name: String,
    pub label: Option<String>,
    pub path: String,
    pub current_temp_c: Option<f64>,
}
