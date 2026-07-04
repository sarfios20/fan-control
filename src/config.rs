use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub general: General,
    #[serde(rename = "fan")]
    pub fans: Vec<FanConfig>,
}

#[derive(Debug, Deserialize)]
pub struct General {
    pub interval_secs: u64,
    pub log_level: String,
    #[serde(default = "default_hysteresis")]
    pub hysteresis_c: f64,
}

fn default_hysteresis() -> f64 {
    2.0
}

/// A single point on a temperature-speed curve.
#[derive(Debug, Clone)]
pub struct CurvePoint {
    pub temp_c: u32,
    pub speed_pct: u32,
}

#[derive(Debug, Deserialize)]
pub struct FanConfig {
    pub name: String,
    pub pwm_path: String,
    pub sensor_path: Option<String>,
    pub sensor_command: Option<String>,
    #[serde(rename = "sensor")]
    pub sensors: Option<Vec<SensorSource>>,
    #[serde(default)]
    pub aggregation: Aggregation,
    #[serde(deserialize_with = "deserialize_curve")]
    pub curve: Vec<CurvePoint>,
}

#[derive(Debug, Deserialize)]
pub struct SensorSource {
    pub path: Option<String>,
    pub command: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Aggregation {
    #[default]
    Max,
    Min,
    Avg,
}

fn deserialize_curve<'de, D>(deserializer: D) -> std::result::Result<Vec<CurvePoint>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let map: BTreeMap<String, u32> = BTreeMap::deserialize(deserializer)?;
    let mut points: Vec<CurvePoint> = map
        .into_iter()
        .map(|(k, v)| {
            let temp_c: u32 = k.parse().map_err(serde::de::Error::custom)?;
            Ok(CurvePoint {
                temp_c,
                speed_pct: v,
            })
        })
        .collect::<std::result::Result<_, D::Error>>()?;
    points.sort_by_key(|p| p.temp_c);
    Ok(points)
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path)
            .with_context(|| format!("failed to read config file: {}", path.display()))?;
        let config: Config =
            toml::from_str(&contents).with_context(|| "failed to parse config file")?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.general.interval_secs >= 1,
            "interval_secs must be at least 1"
        );
        anyhow::ensure!(
            !self.fans.is_empty(),
            "at least one [[fan]] must be defined"
        );

        for fan in &self.fans {
            anyhow::ensure!(!fan.name.is_empty(), "fan name must not be empty");

            let pwm = Path::new(&fan.pwm_path);
            anyhow::ensure!(pwm.exists(), "pwm_path does not exist: {}", fan.pwm_path);

            let has_legacy = fan.sensor_path.is_some() || fan.sensor_command.is_some();
            let has_multi = fan.sensors.as_ref().is_some_and(|s| !s.is_empty());

            anyhow::ensure!(
                has_legacy || has_multi,
                "fan '{}': must specify sensor_path, sensor_command, or [[fan.sensor]]",
                fan.name
            );
            anyhow::ensure!(
                !(has_legacy && has_multi),
                "fan '{}': use either sensor_path/sensor_command or [[fan.sensor]], not both",
                fan.name
            );

            if let Some(ref path) = fan.sensor_path {
                anyhow::ensure!(
                    Path::new(path).exists(),
                    "fan '{}': sensor_path does not exist: {}",
                    fan.name,
                    path
                );
            }
            if let Some(ref cmd) = fan.sensor_command {
                anyhow::ensure!(
                    !cmd.is_empty(),
                    "fan '{}': sensor_command must not be empty",
                    fan.name
                );
            }
            anyhow::ensure!(
                fan.sensor_path.is_none() || fan.sensor_command.is_none(),
                "fan '{}': specify either sensor_path or sensor_command, not both",
                fan.name
            );

            if let Some(ref sources) = fan.sensors {
                anyhow::ensure!(
                    sources.len() >= 2,
                    "fan '{}': [[fan.sensor]] needs at least 2 entries (use sensor_path/sensor_command for single sensor)",
                    fan.name
                );
                for (j, src) in sources.iter().enumerate() {
                    match (&src.path, &src.command) {
                        (Some(p), None) => {
                            anyhow::ensure!(
                                Path::new(p).exists(),
                                "fan '{}': sensor[{}] path does not exist: {}",
                                fan.name,
                                j,
                                p
                            );
                        }
                        (None, Some(cmd)) => {
                            anyhow::ensure!(
                                !cmd.is_empty(),
                                "fan '{}': sensor[{}] command must not be empty",
                                fan.name,
                                j
                            );
                        }
                        _ => {
                            anyhow::bail!(
                                "fan '{}': sensor[{}] must have exactly one of path or command",
                                fan.name,
                                j
                            );
                        }
                    }
                }
            }

            anyhow::ensure!(
                fan.curve.len() >= 2,
                "fan '{}': curve must have at least 2 points",
                fan.name
            );

            for point in &fan.curve {
                anyhow::ensure!(
                    point.speed_pct <= 100,
                    "fan '{}': speed {}% exceeds 100%",
                    fan.name,
                    point.speed_pct
                );
            }
        }

        Ok(())
    }
}

/// Interpolate a temperature-to-speed curve.
/// Returns a speed percentage (0-100) for the given temperature.
/// Below the lowest point, returns that point's speed.
/// Above the highest point, returns that point's speed.
/// Between points, linearly interpolates.
#[allow(clippy::cast_precision_loss)]
pub fn interpolate_curve(curve: &[CurvePoint], temp_c: f64) -> u32 {
    if curve.is_empty() {
        return 0;
    }
    if curve.len() == 1 || temp_c <= curve[0].temp_c as f64 {
        return curve[0].speed_pct;
    }
    let last = &curve[curve.len() - 1];
    if temp_c >= last.temp_c as f64 {
        return last.speed_pct;
    }
    // Find the two surrounding points
    for w in curve.windows(2) {
        let lo = &w[0];
        let hi = &w[1];
        if temp_c >= lo.temp_c as f64 && temp_c <= hi.temp_c as f64 {
            let range_t = (hi.temp_c - lo.temp_c) as f64;
            let range_s = hi.speed_pct as f64 - lo.speed_pct as f64;
            let frac = (temp_c - lo.temp_c as f64) / range_t;
            return (lo.speed_pct as f64 + frac * range_s).round() as u32;
        }
    }
    last.speed_pct
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_curve() -> Vec<CurvePoint> {
        vec![
            CurvePoint {
                temp_c: 30,
                speed_pct: 20,
            },
            CurvePoint {
                temp_c: 50,
                speed_pct: 50,
            },
            CurvePoint {
                temp_c: 70,
                speed_pct: 100,
            },
        ]
    }

    #[test]
    fn below_minimum() {
        assert_eq!(interpolate_curve(&test_curve(), 20.0), 20);
    }

    #[test]
    fn at_minimum() {
        assert_eq!(interpolate_curve(&test_curve(), 30.0), 20);
    }

    #[test]
    fn above_maximum() {
        assert_eq!(interpolate_curve(&test_curve(), 80.0), 100);
    }

    #[test]
    fn at_maximum() {
        assert_eq!(interpolate_curve(&test_curve(), 70.0), 100);
    }

    #[test]
    fn midpoint_interpolation() {
        // 40°C is halfway between 30-50, so halfway between 20-50 = 35
        assert_eq!(interpolate_curve(&test_curve(), 40.0), 35);
    }

    #[test]
    fn exact_point() {
        assert_eq!(interpolate_curve(&test_curve(), 50.0), 50);
    }

    #[test]
    fn empty_curve() {
        assert_eq!(interpolate_curve(&[], 50.0), 0);
    }
}
