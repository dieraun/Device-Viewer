//! Panel components. Every function here consumes an already collected
//! [`crate::device_query::HardwareSnapshot`]; no hardware query is issued.

pub mod panel_audio;
pub mod panel_checklist;
pub mod panel_cpu;
pub mod panel_dev;
pub mod panel_directx;
pub mod panel_display;
pub mod panel_metal;
pub mod panel_network;
pub mod panel_npu;
pub mod panel_opencl;
pub mod panel_opengl;
pub mod panel_openvx;
pub mod panel_pcie;
pub mod panel_sensors;
pub mod panel_storage;
pub mod panel_usb;
pub mod panel_vulkan;
pub mod settings;
pub mod sidebar;
pub mod snapshot_compare;
pub mod snapshot_list;
pub mod theme;
pub mod widgets;

use egui::RichText;

use crate::device_query::{format_bytes, format_duration};
use crate::i18n::I18n;
use crate::state::{AppState, HistoryStats, Page};

pub fn show_page(ui: &mut egui::Ui, state: &mut AppState, i18n: I18n) {
    // 标题由顶栏吸顶显示；这里只画当前分区的页签，再画唯一的一层滚动。
    let section = sidebar::section_of(state.settings.page);
    // 徽标和清单页读同一份诊断，条数天然一致。
    let diagnostics = state.diagnostics();
    let mut selected = None;
    ui.horizontal(|ui| {
        if section.pages.len() > 1 {
            selected = widgets::tabs(ui, i18n, section.pages, state.settings.page);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            widgets::warnings_chip(ui, i18n, &diagnostics);
        });
    });
    if let Some(page) = selected {
        state.settings.page = page;
        state.mark_dirty();
    }
    ui.add_space(theme::SPACE_2);
    egui::ScrollArea::vertical()
        .id_salt("page-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| match state.settings.page {
            Page::Overview => overview(ui, state, i18n),
            Page::Cpu => panel_cpu::show(ui, state, i18n),
            Page::Pcie => panel_pcie::show(ui, state, i18n),
            Page::Vulkan => panel_vulkan::show(ui, state, i18n),
            Page::OpenGl => panel_opengl::show(ui, state, i18n),
            Page::OpenCl => panel_opencl::show(ui, state, i18n),
            Page::Npu => panel_npu::show(ui, state, i18n),
            Page::Usb => panel_usb::show(ui, state, i18n),
            Page::Storage => panel_storage::show(ui, state, i18n),
            Page::Display => panel_display::show(ui, state, i18n),
            Page::DirectX => panel_directx::show(ui, state, i18n),
            Page::Metal => panel_metal::show(ui, state, i18n),
            Page::OpenVx => panel_openvx::show(ui, state, i18n),
            Page::Sensors => panel_sensors::show(ui, state, i18n),
            Page::Network => panel_network::show(ui, state, i18n),
            Page::Audio => panel_audio::show(ui, state, i18n),
            Page::Checklist => panel_checklist::show(ui, state, i18n),
            Page::Dev => panel_dev::show(ui, state, i18n),
            Page::Snapshots => snapshot_list::show(ui, state, i18n),
            Page::Compare => snapshot_compare::show(ui, state, i18n),
            Page::About => settings::about(ui, state, i18n),
            Page::Updates => settings::updates(ui, state, i18n),
            Page::Settings => settings::show(ui, state, i18n),
        });
}

fn overview(ui: &mut egui::Ui, state: &mut AppState, i18n: I18n) {
    let units = state.settings.units;
    let snapshot = &state.snapshot;
    let t = theme::theme(ui);

    let cpu_value = snapshot
        .cpu
        .as_ref()
        .map(|cpu| format!("{:.1}%", cpu.global_usage_percent))
        .unwrap_or_else(|| i18n.t("app.n_a").to_string());
    let cpu_detail = snapshot.cpu.as_ref().map(|cpu| {
        let topology =
            i18n.t("cpu.threads_detail")
                .replacen("{}", &cpu.logical_cores.to_string(), 1);
        let topology = topology.replacen("{}", &cpu.physical_cores.to_string(), 1);
        format!("{} · {topology}", cpu.brand)
    });

    let (memory_value, memory_detail) = snapshot
        .memory
        .as_ref()
        .map(|memory| {
            (
                format_bytes(memory.used_bytes, units),
                Some(format!(
                    "{} / {}",
                    format_bytes(memory.used_bytes, units),
                    format_bytes(memory.total_bytes, units)
                )),
            )
        })
        .unwrap_or_else(|| (i18n.t("app.n_a").to_string(), None));

    let no_vulkan = snapshot
        .vulkan
        .as_ref()
        .is_none_or(|info| !info.available || info.devices.is_empty());
    let gpu_utilization = state
        .gpu_runtime
        .first()
        .and_then(|gpu| gpu.utilization_percent);
    let gpu_value = gpu_utilization
        .map(|value| format!("{value:.1}%"))
        .unwrap_or_else(|| {
            if no_vulkan {
                i18n.t("gpu.no_vulkan_support").to_string()
            } else {
                i18n.t("overview.gpu_usage_missing_value").to_string()
            }
        });
    let gpu_detail = state
        .gpu_runtime
        .first()
        .map(|gpu| gpu.name.clone())
        .or_else(|| {
            snapshot
                .vulkan
                .as_ref()
                .and_then(|info| info.devices.first())
                .map(|device| device.name.clone())
        });

    let storage_value = snapshot
        .storage
        .as_ref()
        .map(|storage| format!("{}", storage.devices.len()))
        .unwrap_or_else(|| "0".to_string());

    widgets::metric_grid(
        ui,
        &[
            (i18n.t("nav.cpu"), cpu_value, cpu_detail),
            (i18n.t("overview.memory"), memory_value, memory_detail),
            (i18n.t("overview.gpu_summary"), gpu_value, gpu_detail),
            (
                i18n.t("overview.storage_summary"),
                storage_value,
                Some(i18n.t("common.devices").to_string()),
            ),
        ],
    );

    if gpu_utilization.is_none() && !no_vulkan {
        ui.add_space(theme::SPACE_2);
        widgets::hint(ui, i18n.t("overview.gpu_missing_explain"));
    }

    ui.add_space(theme::SPACE_4);
    let findings = crate::health::analyze(&state.snapshot);
    widgets::card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(i18n.t("health.title")).strong());
            if findings.is_empty() {
                widgets::badge(
                    ui,
                    format!("{}: {}", i18n.t("health.ok_status"), i18n.t("health.ok")),
                    widgets::BadgeKind::Ok,
                );
            } else {
                let critical = findings
                    .iter()
                    .filter(|finding| finding.severity == crate::health::Severity::Critical)
                    .count();
                let warning = findings.len() - critical;
                if critical > 0 {
                    widgets::badge(
                        ui,
                        format!("{}: {critical}", i18n.t("health.critical")),
                        widgets::BadgeKind::Error,
                    );
                }
                if warning > 0 {
                    widgets::badge(
                        ui,
                        format!("{}: {warning}", i18n.t("health.warning")),
                        widgets::BadgeKind::Warning,
                    );
                }
            }
        });
        if findings.is_empty() {
            widgets::hint(ui, i18n.t("health.ok_hint"));
        } else {
            for finding in &findings {
                let kind = if finding.severity == crate::health::Severity::Critical {
                    widgets::BadgeKind::Error
                } else {
                    widgets::BadgeKind::Warning
                };
                ui.horizontal_wrapped(|ui| {
                    widgets::badge(ui, i18n.t(finding.severity.label_key()), kind);
                    ui.label(finding.message(i18n));
                });
            }
        }
    });

    ui.add_space(theme::SPACE_4);
    let cpu_history: Vec<f32> = state
        .ui
        .live_history
        .iter()
        .map(|point| point.cpu_percent)
        .collect();
    let memory_history: Vec<f32> = state
        .ui
        .live_history
        .iter()
        .map(|point| point.memory_percent)
        .collect();
    let cpu_stats = HistoryStats::from_values(cpu_history.iter().copied());
    let memory_stats = HistoryStats::from_values(memory_history.iter().copied());
    let mut export_csv = false;
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(i18n.t("overview.live_trends")).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(widgets::ghost_button(i18n.t("overview.export_csv")))
                    .clicked()
                {
                    export_csv = true;
                }
            });
        });
        widgets::hint(ui, i18n.t("overview.live_trends_hint"));
        ui.add_space(theme::SPACE_2);
        if cpu_history.len() < 2 {
            widgets::hint(ui, i18n.t("overview.live_collecting"));
            return;
        }
        widgets::two_pane(
            ui,
            |ui| {
                ui.label(RichText::new(i18n.t("nav.cpu")).strong());
                widgets::sparkline(
                    ui,
                    "overview-cpu-spark",
                    &cpu_history,
                    100.0,
                    widgets::SparkKind::Utilization,
                    96.0,
                );
                ui.label(
                    RichText::new(format!(
                        "{} {:.1}% · {} {:.1}% · {} {:.1}%",
                        i18n.t("common.min"),
                        cpu_stats.min,
                        i18n.t("common.avg"),
                        cpu_stats.avg,
                        i18n.t("common.max"),
                        cpu_stats.max
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(t.text_tertiary),
                );
            },
            |ui| {
                ui.label(RichText::new(i18n.t("overview.memory")).strong());
                widgets::sparkline(
                    ui,
                    "overview-memory-spark",
                    &memory_history,
                    100.0,
                    widgets::SparkKind::Memory,
                    96.0,
                );
                ui.label(
                    RichText::new(format!(
                        "{} {:.1}% · {} {:.1}% · {} {:.1}%",
                        i18n.t("common.min"),
                        memory_stats.min,
                        i18n.t("common.avg"),
                        memory_stats.avg,
                        i18n.t("common.max"),
                        memory_stats.max
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(t.text_tertiary),
                );
            },
        );
    });
    if export_csv {
        match state.export_live_history_csv() {
            Ok(path) => state.ui.notify_success(format!(
                "{}: {}",
                i18n.t("overview.csv_saved"),
                path.display()
            )),
            Err(error) => state
                .ui
                .notify_error(format!("{}: {error}", i18n.t("overview.csv_failed"))),
        }
    }

    ui.add_space(theme::SPACE_6);
    hairline(ui, &t);

    widgets::section(ui, i18n.t("overview.memory"));
    if let Some(memory) = &snapshot.memory {
        let ratio = if memory.total_bytes == 0 {
            0.0
        } else {
            memory.used_bytes as f32 / memory.total_bytes as f32
        };
        ui.add(
            egui::ProgressBar::new(ratio)
                .desired_height(8.0)
                .corner_radius(egui::CornerRadius::same(theme::RADIUS_CONTROL))
                .fill(t.accent),
        );
        ui.add_space(theme::SPACE_2);
        widgets::kv_grid(
            ui,
            "overview-memory",
            &[
                (
                    i18n.t("common.used"),
                    format_bytes(memory.used_bytes, units),
                ),
                (
                    i18n.t("common.free"),
                    format_bytes(memory.free_bytes, units),
                ),
                (
                    i18n.t("common.total"),
                    format_bytes(memory.total_bytes, units),
                ),
                (
                    i18n.t("common.swap"),
                    format_bytes(memory.swap_used_bytes, units),
                ),
            ],
        );
    } else {
        widgets::empty(ui, i18n.t("overview.no_data"));
    }

    widgets::section(ui, i18n.t("overview.motherboard"));
    if let Some(board) = &snapshot.motherboard {
        let bios = board.bios.as_ref();
        let mut rows = vec![
            (
                i18n.t("common.vendor"),
                board.vendor.clone().unwrap_or_default(),
            ),
            (
                i18n.t("common.model"),
                board.name.clone().unwrap_or_default(),
            ),
        ];
        if let Some(bios) = bios {
            rows.push((
                i18n.t("common.bios"),
                format!(
                    "{} {}",
                    bios.vendor.clone().unwrap_or_default(),
                    bios.version.clone().unwrap_or_default()
                ),
            ));
        }
        widgets::kv_grid(ui, "overview-board", &rows);
    } else {
        widgets::empty(ui, i18n.t("overview.no_data"));
    }

    widgets::section(ui, i18n.t("overview.system"));
    if let Some(system) = &snapshot.system {
        let mut rows = vec![
            (i18n.t("common.os"), system.os.long_name.clone()),
            (i18n.t("common.kernel"), system.os.kernel_version.clone()),
            (
                i18n.t("common.architecture"),
                system.os.architecture.clone(),
            ),
            (i18n.t("common.hostname"), system.os.hostname.clone()),
        ];
        if let Some(uptime) = system.os.uptime_seconds {
            rows.push((i18n.t("common.uptime"), format_duration(uptime)));
        }
        widgets::kv_grid(ui, "overview-system", &rows);
        ui.add_space(theme::SPACE_2);
        ui.label(
            egui::RichText::new(i18n.t("overview.collect_note"))
                .size(theme::FONT_CAPTION)
                .color(theme::theme(ui).text_tertiary),
        );
    } else {
        widgets::empty(ui, i18n.t("overview.no_data"));
    }

    widgets::section(ui, i18n.t("overview.bandwidth"));
    if let Some(bandwidth) = &snapshot.bandwidth {
        let value = |speed: Option<f64>| {
            speed
                .map(|value| format!("{value:.1} MB/s"))
                .unwrap_or_else(|| i18n.t("overview.bandwidth_not_measured").to_string())
        };
        widgets::kv_grid(
            ui,
            "overview-bandwidth",
            &[
                (
                    i18n.t("common.read"),
                    value(bandwidth.read_megabytes_per_second),
                ),
                (
                    i18n.t("common.write"),
                    value(bandwidth.write_megabytes_per_second),
                ),
                (
                    i18n.t("common.copy"),
                    value(bandwidth.copy_megabytes_per_second),
                ),
            ],
        );
        ui.add_space(theme::SPACE_1);
        widgets::hint(ui, i18n.t("overview.bandwidth_explain"));
    } else {
        widgets::empty(ui, i18n.t("overview.no_data"));
    }
}

/// A one pixel divider between two sections.
fn hairline(ui: &mut egui::Ui, t: &theme::Theme) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::new(width, 1.0), egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::ZERO, t.border_subtle);
}
