//! Capability checklist across every collector.

use egui::RichText;

use crate::device_query::HardwareSnapshot;
use crate::i18n::I18n;
use crate::state::AppState;
use crate::ui::theme;
use crate::ui::widgets;

struct Row {
    /// Collector key used by `AppState::diagnostics` (for example
    /// `module.memory` or `module.system`), which can differ from the page a
    /// row navigates to.
    module_key: &'static str,
    title_key: &'static str,
    available: bool,
    detail: String,
}

pub fn show(ui: &mut egui::Ui, state: &mut AppState, i18n: I18n) {
    let rows = checklist_rows(&state.snapshot, i18n);

    ui.horizontal(|ui| {
        widgets::badge(
            ui,
            format!(
                "{}: {}",
                i18n.t("checklist.items"),
                rows.iter().filter(|row| row.available).count()
            ),
            widgets::BadgeKind::Ok,
        );
        if state.permission.elevated {
            widgets::badge(ui, i18n.t("permission.elevated"), widgets::BadgeKind::Info);
        } else {
            widgets::badge(
                ui,
                i18n.t("permission.standard"),
                widgets::BadgeKind::Warning,
            );
        }
    });
    ui.add_space(6.0);

    let diagnostics = state.diagnostics();
    widgets::page_body(ui, |ui| {
        let table_rows: Vec<widgets::Row> = rows
            .iter()
            .map(|row| {
                let status = if row.available {
                    widgets::Cell::Badge(
                        i18n.t("app.available").to_string(),
                        widgets::BadgeKind::Ok,
                    )
                } else {
                    widgets::Cell::Badge(
                        i18n.t("app.not_available").to_string(),
                        widgets::BadgeKind::Warning,
                    )
                };
                // 不可用的模块直接说出原因（“此平台不支持”“缺少可选工具”），
                // 不再只留一个“-”让用户猜。
                let detail = if row.available {
                    row.detail.clone()
                } else {
                    diagnostics
                        .iter()
                        .find(|item| item.module_key == row.module_key)
                        .map(|item| i18n.t(item.reason_key).to_string())
                        .unwrap_or_else(|| row.detail.clone())
                };
                widgets::Row::new(vec![
                    widgets::Cell::Text(i18n.t(row.title_key).to_string()),
                    status,
                    widgets::Cell::Muted(detail),
                ])
            })
            .collect();
        let table = widgets::data_table(
            ui,
            i18n,
            "checklist-grid",
            &[
                i18n.t("common.page"),
                i18n.t("common.status"),
                i18n.t("common.detail"),
            ],
            &[1.4, 1.0, 3.0],
            &table_rows,
            false,
        );
        if table.clicked_row.is_some() {
            state.ui.notify(i18n.t("toast.copied"));
        }
    });

    if !state.permission.items.is_empty() {
        ui.add_space(8.0);
        widgets::card(ui, |ui| {
            ui.label(RichText::new(i18n.t("permission.items")).strong());
            for item in &state.permission.items {
                ui.label(i18n.t(item));
            }
        });
    }

    if !diagnostics.is_empty() {
        ui.add_space(8.0);
        widgets::card(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "{} ({})",
                    i18n.t("common.warnings"),
                    diagnostics.len()
                ))
                .strong(),
            );
            ui.add_space(theme::SPACE_1);
            for item in &diagnostics {
                let kind = if item.level.is_error() {
                    widgets::BadgeKind::Error
                } else {
                    widgets::BadgeKind::Warning
                };
                ui.horizontal_wrapped(|ui| {
                    widgets::badge(ui, i18n.t(item.module_key), kind);
                    ui.label(RichText::new(i18n.t(item.reason_key)).strong());
                });
                if let Some(detail) = &item.detail {
                    ui.label(RichText::new(detail).weak().size(theme::FONT_CAPTION));
                }
                ui.add_space(theme::SPACE_1);
            }
        });
    }
}

fn checklist_rows(snapshot: &HardwareSnapshot, i18n: I18n) -> Vec<Row> {
    let mut rows = Vec::with_capacity(17);
    let mut push =
        |module_key: &'static str, title_key: &'static str, available: bool, detail: String| {
            rows.push(Row {
                module_key,
                title_key,
                available,
                detail,
            });
        };

    push(
        "nav.cpu",
        "nav.cpu",
        snapshot.cpu.is_some(),
        snapshot
            .cpu
            .as_ref()
            .map(|cpu| format!("{} threads", cpu.logical_cores))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "module.memory",
        "module.memory",
        snapshot.memory.is_some(),
        snapshot
            .memory
            .as_ref()
            .map(|memory| format!("{} modules", memory.modules.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.pcie",
        "nav.pcie",
        snapshot.pcie.is_some(),
        snapshot
            .pcie
            .as_ref()
            .map(|pcie| format!("{} devices", pcie.devices.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.vulkan",
        "nav.vulkan",
        snapshot.vulkan.as_ref().is_some_and(|info| info.available),
        snapshot
            .vulkan
            .as_ref()
            .map(|info| format!("{} devices", info.devices.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.opengl",
        "nav.opengl",
        snapshot.opengl.as_ref().is_some_and(|info| info.available),
        snapshot
            .opengl
            .as_ref()
            .and_then(|info| info.renderer.clone())
            .unwrap_or_else(|| i18n.t("app.not_available").to_string()),
    );
    push(
        "nav.opencl",
        "nav.opencl",
        snapshot.opencl.as_ref().is_some_and(|info| info.available),
        snapshot
            .opencl
            .as_ref()
            .map(|info| format!("{} platforms", info.platforms.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.npu",
        "nav.npu",
        snapshot
            .npu
            .as_ref()
            .is_some_and(|info| !info.devices.is_empty()),
        snapshot
            .npu
            .as_ref()
            .map(|info| format!("{} devices", info.devices.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.usb",
        "nav.usb",
        snapshot
            .usb
            .as_ref()
            .is_some_and(|info| !info.devices.is_empty()),
        snapshot
            .usb
            .as_ref()
            .map(|info| format!("{} devices", info.devices.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.storage",
        "nav.storage",
        snapshot
            .storage
            .as_ref()
            .is_some_and(|info| !info.devices.is_empty()),
        snapshot
            .storage
            .as_ref()
            .map(|info| format!("{} devices", info.devices.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.display",
        "nav.display",
        snapshot
            .display
            .as_ref()
            .is_some_and(|info| !info.monitors.is_empty()),
        snapshot
            .display
            .as_ref()
            .map(|info| format!("{} monitors", info.monitors.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.directx",
        "nav.directx",
        snapshot.directx.as_ref().is_some_and(|info| info.available),
        snapshot
            .directx
            .as_ref()
            .map(|info| format!("{} adapters", info.adapters.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.metal",
        "nav.metal",
        snapshot.metal.as_ref().is_some_and(|info| info.available),
        snapshot
            .metal
            .as_ref()
            .map(|info| format!("{} devices", info.devices.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.openvx",
        "nav.openvx",
        snapshot.openvx.as_ref().is_some_and(|info| info.available),
        snapshot
            .openvx
            .as_ref()
            .map(|info| {
                if info.available {
                    i18n.t("app.available").to_string()
                } else {
                    i18n.t("app.not_available").to_string()
                }
            })
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "nav.sensors",
        "nav.sensors",
        snapshot
            .sensors
            .as_ref()
            .is_some_and(|info| !info.temperatures.is_empty()),
        snapshot
            .sensors
            .as_ref()
            .map(|info| format!("{} sensors", info.temperatures.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    // Network and audio both come from the `system` collector, so their
    // failure reason is keyed `module.system`, while the row title stays
    // specific to the panel the user expects.
    push(
        "module.system",
        "nav.network",
        snapshot
            .system
            .as_ref()
            .is_some_and(|info| !info.networks.is_empty()),
        snapshot
            .system
            .as_ref()
            .map(|info| format!("{} interfaces", info.networks.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "module.system",
        "nav.audio",
        snapshot
            .system
            .as_ref()
            .is_some_and(|info| !info.audio.is_empty()),
        snapshot
            .system
            .as_ref()
            .map(|info| format!("{} endpoints", info.audio.len()))
            .unwrap_or_else(|| "-".to_string()),
    );
    push(
        "module.bandwidth",
        "module.bandwidth",
        snapshot.bandwidth.is_some(),
        snapshot
            .bandwidth
            .as_ref()
            .map(|info| {
                info.read_megabytes_per_second
                    .map(|value| format!("{value:.0} MB/s read"))
                    .unwrap_or_else(|| "-".to_string())
            })
            .unwrap_or_else(|| "-".to_string()),
    );

    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    #[test]
    fn checklist_rows_use_collector_keys_for_diagnostics() {
        let rows = checklist_rows(&HardwareSnapshot::default(), I18n::new(Language::English));
        let row = |module_key: &str| {
            rows.iter()
                .find(|row| row.module_key == module_key)
                .expect("checklist row")
        };
        assert_eq!(row("module.memory").title_key, "module.memory");
        assert_eq!(row("module.bandwidth").title_key, "module.bandwidth");
        // Network and audio rows both need the system collector's diagnostics.
        assert_eq!(
            rows.iter()
                .filter(|row| row.module_key == "module.system")
                .count(),
            2
        );
        assert!(rows.iter().any(|row| row.title_key == "nav.network"));
        assert!(rows.iter().any(|row| row.title_key == "nav.audio"));
    }
}
