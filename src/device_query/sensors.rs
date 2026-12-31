//! Thermal, fan and voltage sensors.
//!
//! `sysinfo` exposes the platform component list (CPU package, NVMe, GPU on
//! some systems). Linux additionally exposes raw `hwmon` channels, which is the
//! only portable-ish source for fan RPM and voltage rails.

use serde::{Deserialize, Serialize};
#[cfg(feature = "sensors")]
use sysinfo::Components;
use tokio_util::sync::CancellationToken;

#[cfg(not(feature = "sensors"))]
use super::error::QueryError;
use super::error::QueryResult;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TemperatureSensor {
    /// `cpu`, `gpu`, `storage`, `motherboard` or `other`.
    pub kind: String,
    pub label: String,
    pub celsius: f32,
    pub max_celsius: Option<f32>,
    pub critical_celsius: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FanSensor {
    pub label: String,
    pub rpm: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VoltageSensor {
    pub label: String,
    pub volts: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SensorsInfo {
    pub temperatures: Vec<TemperatureSensor>,
    pub fans: Vec<FanSensor>,
    pub voltages: Vec<VoltageSensor>,
    pub warnings: Vec<String>,
    /// Informational hints. Kept apart from `warnings` so that a platform
    /// limitation (for example "no fan channel on Windows") never keeps the
    /// warning badge lit and buries actual problems.
    #[serde(default)]
    pub notes: Vec<String>,
}

#[cfg(not(feature = "sensors"))]
pub async fn query(_cancel: &CancellationToken) -> QueryResult<SensorsInfo> {
    Err(QueryError::unsupported(
        "sensors",
        "this build was compiled without the `sensors` feature",
    ))
}

#[cfg(feature = "sensors")]
pub async fn query(cancel: &CancellationToken) -> QueryResult<SensorsInfo> {
    super::run_blocking("sensors", cancel, || {
        let mut info = SensorsInfo::default();

        match Components::new_with_refreshed_list() {
            Ok(components) => {
                for component in &components {
                    if let Some(celsius) = component.temperature() {
                        let label = component.label().to_string();
                        info.temperatures.push(TemperatureSensor {
                            kind: classify(&label).to_string(),
                            label,
                            celsius,
                            max_celsius: component.max(),
                            critical_celsius: component.critical(),
                        });
                    }
                }
                if info.temperatures.is_empty() {
                    info.warnings
                        .push("no temperature component was reported by sysinfo".to_string());
                }
            }
            Err(error) => info
                .warnings
                .push(format!("component sensors unavailable: {error}")),
        }

        query_nvidia_temperatures(&mut info);

        #[cfg(target_os = "linux")]
        linux::collect(&mut info);

        #[cfg(target_os = "windows")]
        windows_note(&mut info);

        deduplicate(&mut info);
        Ok(info)
    })
    .await
}

#[cfg(feature = "sensors")]
fn classify(label: &str) -> &'static str {
    let lower = label.to_ascii_lowercase();
    if lower.contains("gpu") || lower.contains("nvidia") || lower.contains("amdgpu") {
        "gpu"
    } else if lower.contains("nvme")
        || lower.contains("ssd")
        || lower.contains("drive")
        || lower.contains("disk")
    {
        "storage"
    } else if lower.contains("cpu")
        || lower.contains("core")
        || lower.contains("package")
        || lower.contains("tdie")
    {
        "cpu"
    } else if lower.contains("board")
        || lower.contains("motherboard")
        || lower.contains("acpi")
        || lower.contains("pch")
    {
        "motherboard"
    } else {
        "other"
    }
}

/// Windows exposes fan RPM and voltage rails only through vendor tooling, so a
/// missing channel is expected rather than a problem worth a warning badge.
#[cfg(all(feature = "sensors", target_os = "windows"))]
fn windows_note(info: &mut SensorsInfo) {
    if info.fans.is_empty() && info.voltages.is_empty() {
        info.notes.push(
            "fan and voltage channels are not exposed by Windows ACPI; vendor tooling (for example nvidia-smi) is required for GPU fans"
                .to_string(),
        );
    }
}

#[cfg(all(feature = "sensors", any(target_os = "windows", target_os = "linux")))]
fn query_nvidia_temperatures(info: &mut SensorsInfo) {
    let output = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,temperature.gpu",
            "--format=csv,noheader,nounits",
        ])
        .output();
    let Ok(output) = output else { return };
    if !output.status.success() {
        return;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut seen = std::collections::HashMap::<String, usize>::new();
    for line in text.lines() {
        let Some((name, temperature)) = line.rsplit_once(',') else {
            continue;
        };
        let Ok(value) = temperature.trim().parse::<f32>() else {
            continue;
        };
        let base = name.trim().to_string();
        let count = seen.entry(base.clone()).or_insert(0);
        *count += 1;
        // 同型号多卡时 nvidia-smi 输出的名字完全相同；编号避免后续去重
        // 把两张真实存在的显卡合并成一条。
        let label = if *count == 1 {
            base
        } else {
            format!("{base} #{}", *count)
        };
        info.temperatures.push(TemperatureSensor {
            kind: "gpu".to_string(),
            label,
            celsius: value,
            max_celsius: None,
            critical_celsius: None,
        });
    }
}

#[cfg(all(
    feature = "sensors",
    not(any(target_os = "windows", target_os = "linux"))
))]
fn query_nvidia_temperatures(_info: &mut SensorsInfo) {}

#[cfg(all(feature = "sensors", target_os = "linux"))]
mod linux {
    use super::{FanSensor, SensorsInfo, TemperatureSensor, VoltageSensor, classify};
    use std::path::{Path, PathBuf};

    pub(super) fn collect(info: &mut SensorsInfo) {
        let Ok(entries) = std::fs::read_dir("/sys/class/hwmon") else {
            return;
        };

        for entry in entries.flatten() {
            let root = entry.path();
            let chip = read_trim(&root.join("name")).unwrap_or_else(|| "hwmon".to_string());
            collect_temperatures(&root, &chip, info);
            collect_fans(&root, &chip, info);
            collect_voltages(&root, &chip, info);
        }
    }

    fn collect_temperatures(root: &Path, chip: &str, info: &mut SensorsInfo) {
        for path in numbered(root, "temp", "_input") {
            let Some(raw) = read_f32(&path) else { continue };
            let stem = path
                .file_stem()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            let index = stem.trim_start_matches("temp").trim_end_matches("_input");
            let label = read_trim(&root.join(format!("temp{index}_label")))
                .unwrap_or_else(|| format!("{chip} {stem}"));
            info.temperatures.push(TemperatureSensor {
                kind: classify(&format!("{chip} {label}")).to_string(),
                label,
                celsius: raw / 1000.0,
                max_celsius: read_f32(&root.join(format!("temp{index}_max")))
                    .map(|value| value / 1000.0),
                critical_celsius: read_f32(&root.join(format!("temp{index}_crit")))
                    .map(|value| value / 1000.0),
            });
        }
    }

    fn collect_fans(root: &Path, chip: &str, info: &mut SensorsInfo) {
        for path in numbered(root, "fan", "_input") {
            let Some(raw) = read_f32(&path) else { continue };
            let stem = path
                .file_stem()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            let index = stem.trim_start_matches("fan").trim_end_matches("_input");
            let label = read_trim(&root.join(format!("fan{index}_label")))
                .unwrap_or_else(|| format!("{chip} {stem}"));
            info.fans.push(FanSensor {
                label,
                rpm: Some(raw.max(0.0) as u32),
            });
        }
    }

    fn collect_voltages(root: &Path, chip: &str, info: &mut SensorsInfo) {
        for path in numbered(root, "in", "_input") {
            let Some(raw) = read_f32(&path) else { continue };
            let stem = path
                .file_stem()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            let index = stem.trim_start_matches("in").trim_end_matches("_input");
            let label = read_trim(&root.join(format!("in{index}_label")))
                .unwrap_or_else(|| format!("{chip} {stem}"));
            info.voltages.push(VoltageSensor {
                label,
                volts: Some(raw / 1000.0),
            });
        }
    }

    fn numbered(root: &Path, prefix: &str, suffix: &str) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let Ok(entries) = std::fs::read_dir(root) else {
            return paths;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(prefix) && name.ends_with(suffix) {
                paths.push(entry.path());
            }
        }
        // `temp10_input` must follow `temp2_input`; plain string order puts
        // channel 10 before channel 2 and makes the sensor list look shuffled.
        paths.sort_by_cached_key(|path| {
            let name = path
                .file_name()
                .map(|value| value.to_string_lossy().into_owned())
                .unwrap_or_default();
            channel_sort_key(&name, prefix, suffix)
        });
        paths
    }

    fn channel_sort_key(name: &str, prefix: &str, suffix: &str) -> (u32, String) {
        let middle = name
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
            .unwrap_or(name);
        let digits: String = middle
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        (
            digits.parse().unwrap_or(u32::MAX),
            name.to_ascii_lowercase(),
        )
    }

    fn read_trim(path: &Path) -> Option<String> {
        std::fs::read_to_string(path)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn read_f32(path: &Path) -> Option<f32> {
        read_trim(path)?.parse().ok()
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn channels_sort_by_number_instead_of_text() {
            let mut names = vec![
                "temp10_input".to_string(),
                "temp2_input".to_string(),
                "temp1_input".to_string(),
            ];
            names.sort_by_cached_key(|name| channel_sort_key(name, "temp", "_input"));
            assert_eq!(names, ["temp1_input", "temp2_input", "temp10_input"]);
        }
    }
}

#[cfg(feature = "sensors")]
fn normalized_label(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// A generic label (for example sysinfo's `GPU` or hwmon's `amdgpu`) may name
/// the same card that `nvidia-smi` reports under its full model name.
#[cfg(feature = "sensors")]
fn is_generic_gpu_label(label: &str) -> bool {
    matches!(
        label,
        "gpu"
            | "gpu 0"
            | "gpu 1"
            | "gpu0"
            | "gpu1"
            | "nvidia gpu"
            | "amdgpu"
            | "nouveau"
            | "radeon"
            | "intel"
            | "i915"
            | "xe"
            | "temperature"
    ) || label.starts_with("hwmon")
}

#[cfg(feature = "sensors")]
fn gpu_labels_compatible(left: &str, right: &str) -> bool {
    let left = normalized_label(left);
    let right = normalized_label(right);
    left == right
        || left.contains(&right)
        || right.contains(&left)
        || is_generic_gpu_label(&left)
        || is_generic_gpu_label(&right)
}

/// `nvidia-smi` and `sysinfo` label the same GPU differently. Merge only when
/// one label is generic or one contains the other, and only when readings are
/// within one degree; two distinct GPU models at the same temperature must
/// both remain visible.
#[cfg(feature = "sensors")]
fn merge_gpu_readings(info: &mut SensorsInfo) {
    let mut merged: Vec<TemperatureSensor> = Vec::with_capacity(info.temperatures.len());
    for sensor in info.temperatures.drain(..) {
        if sensor.kind == "gpu"
            && let Some(existing) = merged.iter_mut().find(|other| {
                other.kind == "gpu"
                    && (other.celsius - sensor.celsius).abs() <= 1.0
                    && gpu_labels_compatible(&other.label, &sensor.label)
            })
        {
            if existing.label.len() < sensor.label.len() {
                existing.label = sensor.label;
            }
            continue;
        }
        merged.push(sensor);
    }
    info.temperatures = merged;
}

#[cfg(feature = "sensors")]
fn deduplicate(info: &mut SensorsInfo) {
    merge_gpu_readings(info);
    info.temperatures.sort_by(|left, right| {
        (&left.kind, &left.label)
            .cmp(&(&right.kind, &right.label))
            .then_with(|| {
                left.celsius
                    .partial_cmp(&right.celsius)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    // 同名多卡温度可能不同，只去掉同名且读数几乎一致的重复项。
    let mut deduped: Vec<TemperatureSensor> = Vec::with_capacity(info.temperatures.len());
    for sensor in info.temperatures.drain(..) {
        if let Some(existing) = deduped.last()
            && existing.kind == sensor.kind
            && existing.label == sensor.label
            && (existing.celsius - sensor.celsius).abs() <= 1.0
        {
            continue;
        }
        deduped.push(sensor);
    }
    info.temperatures = deduped;
    info.fans
        .sort_by(|left, right| left.label.cmp(&right.label));
    info.fans.dedup_by(|left, right| left.label == right.label);
    info.voltages
        .sort_by(|left, right| left.label.cmp(&right.label));
    info.voltages
        .dedup_by(|left, right| left.label == right.label);
}

#[cfg(all(test, feature = "sensors"))]
mod merge_tests {
    use super::*;

    fn gpu(label: &str, celsius: f32) -> TemperatureSensor {
        TemperatureSensor {
            kind: "gpu".to_string(),
            label: label.to_string(),
            celsius,
            max_celsius: None,
            critical_celsius: None,
        }
    }

    #[test]
    fn distinct_gpu_models_stay_separate_at_the_same_temperature() {
        let mut info = SensorsInfo {
            temperatures: vec![
                gpu("NVIDIA GeForce RTX 3060", 55.0),
                gpu("NVIDIA GeForce RTX 4070", 55.0),
            ],
            ..SensorsInfo::default()
        };
        deduplicate(&mut info);
        assert_eq!(info.temperatures.len(), 2);
    }

    #[test]
    fn generic_gpu_label_merges_into_named_card() {
        let mut info = SensorsInfo {
            temperatures: vec![gpu("NVIDIA GeForce RTX 3060", 55.0), gpu("GPU", 55.4)],
            ..SensorsInfo::default()
        };
        deduplicate(&mut info);
        assert_eq!(info.temperatures.len(), 1);
        assert_eq!(info.temperatures[0].label, "NVIDIA GeForce RTX 3060");
    }

    #[test]
    fn same_model_multi_gpu_with_different_temperatures_is_preserved() {
        let mut info = SensorsInfo {
            temperatures: vec![
                gpu("NVIDIA GeForce RTX 4090", 50.0),
                gpu("NVIDIA GeForce RTX 4090", 70.0),
            ],
            ..SensorsInfo::default()
        };
        deduplicate(&mut info);
        assert_eq!(info.temperatures.len(), 2);
    }
}
