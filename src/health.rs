//! Pure health checks over an existing hardware snapshot.
//!
//! The analysis never queries the operating system: it only interprets values
//! already collected (SMART status, SSD wear, bad blocks, temperature limits
//! and memory pressure). Missing sensors are skipped instead of being treated
//! as failures, so partial platforms do not produce noise.

use crate::device_query::HardwareSnapshot;
use crate::i18n::I18n;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warning,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HealthCode {
    StorageHealthFailed,
    StorageBadBlocks,
    StorageWear,
    StorageTemperature,
    SensorCriticalTemperature,
    SensorMaxTemperature,
    SensorHighTemperature,
    MemoryPressure,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HealthFinding {
    pub severity: Severity,
    pub code: HealthCode,
    pub subject: String,
    pub value: f32,
}

impl Severity {
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Warning => "health.warning",
            Self::Critical => "health.critical",
        }
    }
}

impl HealthFinding {
    pub fn message(&self, i18n: I18n) -> String {
        let key = match self.code {
            HealthCode::StorageHealthFailed => "health.storage_failed",
            HealthCode::StorageBadBlocks => "health.storage_bad_blocks",
            HealthCode::StorageWear => "health.storage_wear",
            HealthCode::StorageTemperature => "health.storage_temp",
            HealthCode::SensorCriticalTemperature => "health.sensor_critical",
            HealthCode::SensorMaxTemperature => "health.sensor_max",
            HealthCode::SensorHighTemperature => "health.sensor_high",
            HealthCode::MemoryPressure => "health.memory_high",
        };
        let template = i18n.t(key);
        let value = match self.code {
            HealthCode::StorageBadBlocks => format!("{:.0}", self.value),
            HealthCode::StorageWear => format!("{:.0}", self.value),
            _ => format!("{:.1}", self.value),
        };
        // Memory pressure is a machine-wide reading with no subject; its
        // template has a single placeholder for the percentage. Passing the
        // empty subject first would consume that placeholder and drop the
        // actual value from the exported mention.
        if self.code == HealthCode::MemoryPressure {
            fill_placeholders(template, &[&value])
        } else {
            fill_placeholders(template, &[&self.subject, &value])
        }
    }
}

/// Replaces `{}` placeholders left to right without rescanning inserted text.
///
/// Sequential `replacen` calls would interpret a literal `{}` inside a
/// hardware model name as the next placeholder; walking the template once
/// keeps user-controlled text intact.
fn fill_placeholders(template: &str, values: &[&str]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    for value in values {
        let Some(index) = rest.find("{}") else {
            break;
        };
        output.push_str(&rest[..index]);
        output.push_str(value);
        rest = &rest[index + 2..];
    }
    output.push_str(rest);
    output
}

/// Checks conservative thresholds and explicit sensor limits.
pub fn analyze(snapshot: &HardwareSnapshot) -> Vec<HealthFinding> {
    let mut findings = Vec::new();

    if let Some(storage) = &snapshot.storage {
        for device in &storage.devices {
            let subject = device
                .model
                .clone()
                .filter(|model| !model.trim().is_empty())
                .unwrap_or_else(|| device.name.clone());
            let Some(health) = &device.health else {
                continue;
            };
            if health.passed == Some(false) {
                findings.push(HealthFinding {
                    severity: Severity::Critical,
                    code: HealthCode::StorageHealthFailed,
                    subject: subject.clone(),
                    value: 0.0,
                });
            }
            if let Some(blocks) = health.bad_blocks
                && blocks > 0
            {
                findings.push(HealthFinding {
                    severity: Severity::Warning,
                    code: HealthCode::StorageBadBlocks,
                    subject: subject.clone(),
                    value: blocks as f32,
                });
            }
            if let Some(wear) = health.percentage_used
                && wear >= 90
            {
                findings.push(HealthFinding {
                    severity: Severity::Warning,
                    code: HealthCode::StorageWear,
                    subject: subject.clone(),
                    value: wear as f32,
                });
            }
            if let Some(temperature) = health.temperature_c
                && temperature >= 65.0
            {
                findings.push(HealthFinding {
                    severity: Severity::Warning,
                    code: HealthCode::StorageTemperature,
                    subject,
                    value: temperature as f32,
                });
            }
        }
    }

    if let Some(sensors) = &snapshot.sensors {
        for sensor in &sensors.temperatures {
            if !sensor.celsius.is_finite() {
                continue;
            }
            let subject = if sensor.label.trim().is_empty() {
                sensor.kind.clone()
            } else {
                sensor.label.clone()
            };
            if let Some(critical) = sensor.critical_celsius
                && critical.is_finite()
                && critical > 0.0
                && sensor.celsius >= critical
            {
                findings.push(HealthFinding {
                    severity: Severity::Critical,
                    code: HealthCode::SensorCriticalTemperature,
                    subject,
                    value: sensor.celsius,
                });
            } else if let Some(max) = sensor.max_celsius
                && max.is_finite()
                && max > 0.0
                && sensor.celsius >= max
            {
                findings.push(HealthFinding {
                    severity: Severity::Warning,
                    code: HealthCode::SensorMaxTemperature,
                    subject,
                    value: sensor.celsius,
                });
            } else {
                let threshold = match sensor.kind.as_str() {
                    "cpu" => Some(90.0),
                    "gpu" => Some(85.0),
                    _ => None,
                };
                if let Some(threshold) = threshold
                    && sensor.celsius >= threshold
                {
                    findings.push(HealthFinding {
                        severity: Severity::Warning,
                        code: HealthCode::SensorHighTemperature,
                        subject,
                        value: sensor.celsius,
                    });
                }
            }
        }
    }

    if let Some(memory) = &snapshot.memory
        && memory.total_bytes > 0
    {
        let percent = memory.used_bytes as f64 / memory.total_bytes as f64 * 100.0;
        if percent >= 95.0 {
            findings.push(HealthFinding {
                severity: Severity::Warning,
                code: HealthCode::MemoryPressure,
                subject: String::new(),
                value: percent as f32,
            });
        }
    }

    findings.sort_by(|left, right| {
        right
            .severity
            .cmp(&left.severity)
            .then_with(|| left.subject.cmp(&right.subject))
            .then_with(|| left.code.cmp(&right.code))
    });
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device_query::memory::MemoryInfo;
    use crate::device_query::sensors::{SensorsInfo, TemperatureSensor};
    use crate::device_query::storage::{StorageDevice, StorageHealth, StorageInfo};

    fn temperature(
        kind: &str,
        label: &str,
        celsius: f32,
        max: Option<f32>,
        critical: Option<f32>,
    ) -> TemperatureSensor {
        TemperatureSensor {
            kind: kind.to_string(),
            label: label.to_string(),
            celsius,
            max_celsius: max,
            critical_celsius: critical,
        }
    }

    #[test]
    fn empty_snapshot_has_no_findings() {
        assert!(analyze(&HardwareSnapshot::default()).is_empty());
    }

    #[test]
    fn storage_failure_and_wear_are_reported_with_critical_first() {
        let snapshot = HardwareSnapshot {
            storage: Some(StorageInfo {
                devices: vec![StorageDevice {
                    name: "nvme0".to_string(),
                    model: Some("Test SSD".to_string()),
                    health: Some(StorageHealth {
                        passed: Some(false),
                        temperature_c: Some(70.0),
                        bad_blocks: Some(3),
                        percentage_used: Some(91),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        let findings = analyze(&snapshot);
        assert_eq!(findings[0].severity, Severity::Critical);
        assert_eq!(findings[0].code, HealthCode::StorageHealthFailed);
        assert_eq!(findings.len(), 4);
        assert!(
            findings
                .iter()
                .any(|f| f.code == HealthCode::StorageBadBlocks)
        );
        assert!(findings.iter().any(|f| f.code == HealthCode::StorageWear));
        assert!(
            findings
                .iter()
                .any(|f| f.code == HealthCode::StorageTemperature)
        );
    }

    #[test]
    fn sensor_limits_take_precedence_over_conservative_threshold() {
        let snapshot = HardwareSnapshot {
            sensors: Some(SensorsInfo {
                temperatures: vec![
                    temperature("cpu", "CPU Package", 92.0, Some(85.0), Some(100.0)),
                    temperature("gpu", "GPU", 80.0, Some(90.0), Some(95.0)),
                ],
                ..Default::default()
            }),
            ..Default::default()
        };
        let findings = analyze(&snapshot);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].code, HealthCode::SensorMaxTemperature);
        assert_eq!(findings[0].subject, "CPU Package");

        let critical = HardwareSnapshot {
            sensors: Some(SensorsInfo {
                temperatures: vec![temperature("cpu", "CPU", 100.0, None, Some(100.0))],
                ..Default::default()
            }),
            ..Default::default()
        };
        let findings = analyze(&critical);
        assert_eq!(findings[0].severity, Severity::Critical);
        assert_eq!(findings[0].code, HealthCode::SensorCriticalTemperature);
    }

    #[test]
    fn memory_pressure_uses_a_conservative_threshold() {
        let snapshot = HardwareSnapshot {
            memory: Some(MemoryInfo {
                total_bytes: 100,
                used_bytes: 96,
                ..Default::default()
            }),
            ..Default::default()
        };
        let findings = analyze(&snapshot);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].code, HealthCode::MemoryPressure);
        assert!((findings[0].value - 96.0).abs() < 0.01);
        let message = findings[0].message(I18n::new(crate::i18n::Language::English));
        assert!(message.contains("96.0%"), "message lost value: {message}");
        assert!(
            message.contains("Close unused programs"),
            "message: {message}"
        );
        let chinese = findings[0].message(I18n::new(crate::i18n::Language::Chinese));
        assert!(chinese.contains("96.0%"), "中文提示丢失数值: {chinese}");
    }

    #[test]
    fn every_health_template_renders_all_of_its_values() {
        let i18n = I18n::new(crate::i18n::Language::English);
        let sample = |code: HealthCode, subject: &str, value: f32| {
            HealthFinding {
                severity: Severity::Warning,
                code,
                subject: subject.to_string(),
                value,
            }
            .message(i18n)
        };
        for code in [
            HealthCode::StorageHealthFailed,
            HealthCode::StorageBadBlocks,
            HealthCode::StorageWear,
            HealthCode::StorageTemperature,
            HealthCode::SensorCriticalTemperature,
            HealthCode::SensorMaxTemperature,
            HealthCode::SensorHighTemperature,
        ] {
            let message = sample(code, "Disk #1", 91.0);
            assert!(message.starts_with("Disk #1:"), "{code:?}: {message}");
            assert!(
                !message.contains("{}"),
                "unfilled placeholder for {code:?}: {message}"
            );
            if code != HealthCode::StorageHealthFailed {
                assert!(
                    message.contains("91"),
                    "value missing for {code:?}: {message}"
                );
            }
        }
        let memory = sample(HealthCode::MemoryPressure, "", 96.0);
        assert!(memory.contains("96.0%"), "{memory}");
        assert!(!memory.contains("{}%"), "{memory}");
    }

    #[test]
    fn zero_sensor_limits_are_ignored() {
        let snapshot = HardwareSnapshot {
            sensors: Some(SensorsInfo {
                temperatures: vec![temperature("cpu", "CPU", 50.0, Some(0.0), Some(0.0))],
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(analyze(&snapshot).is_empty());
    }

    #[test]
    fn placeholders_do_not_interpret_braces_in_hardware_names() {
        let i18n = I18n::new(crate::i18n::Language::English);
        let finding = HealthFinding {
            severity: Severity::Warning,
            code: HealthCode::StorageBadBlocks,
            subject: "Disk {} Special".to_string(),
            value: 4.0,
        };
        let message = finding.message(i18n);
        assert!(message.contains("Disk {} Special"));
        assert!(message.contains("4 bad blocks"));
        assert!(!message.contains("{} bad blocks"));
    }
}
