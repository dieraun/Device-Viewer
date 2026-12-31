//! Snapshot rendering for TXT, Markdown, JSON and self-contained HTML exports.
//!
//! Rendering is pure: it takes a [`HardwareSnapshot`] and returns a string. The
//! GUI uses the same code for its preview and for clipboard tables, and the CLI
//! uses it for `--out`.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::device_query::{
    HardwareSnapshot, UnitSystem, format_bytes, format_duration, format_frequency,
};
use crate::i18n::I18n;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    #[default]
    Txt,
    Markdown,
    Json,
    Html,
}

impl ExportFormat {
    pub const ALL: [Self; 4] = [Self::Txt, Self::Markdown, Self::Json, Self::Html];

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::Markdown => "md",
            Self::Json => "json",
            Self::Html => "html",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Txt => "export.txt",
            Self::Markdown => "export.md",
            Self::Json => "export.json",
            Self::Html => "export.html",
        }
    }
}

pub fn render(
    snapshot: &HardwareSnapshot,
    format: ExportFormat,
    i18n: I18n,
    units: UnitSystem,
) -> String {
    match format {
        ExportFormat::Json => render_json(snapshot),
        ExportFormat::Markdown => render_markdown(snapshot, i18n, units),
        ExportFormat::Txt => markdown_to_text(&render_markdown(snapshot, i18n, units)),
        ExportFormat::Html => render_html(&render_markdown(snapshot, i18n, units), i18n),
    }
}

/// Wraps the Markdown report in a standalone, script-free HTML document.
///
/// All report text is escaped before any markup is emitted, so hardware names
/// containing `<`, `>` or `&` cannot inject HTML. Styles are inline and the
/// page has no external requests, which keeps offline and shared copies intact.
fn render_html(markdown: &str, i18n: I18n) -> String {
    let lang = match i18n.language() {
        crate::i18n::Language::Chinese => "zh-CN",
        crate::i18n::Language::English => "en",
    };
    let title = escape_html(i18n.t("app.title"));
    let body = markdown_to_html(markdown);
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{title}</title>\n<style>{HTML_STYLE}</style>\n</head>\n<body>\n<main class=\"report\">\n{body}</main>\n</body>\n</html>\n"
    )
}

const HTML_STYLE: &str = r#"
:root {
  color-scheme: light dark;
  --bg: #f5f7fb;
  --card: #ffffff;
  --text: #172033;
  --muted: #5b667a;
  --border: #dfe5ef;
  --accent: #2563eb;
  --row: #f8faff;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #0f1420;
    --card: #171e2e;
    --text: #e8edf7;
    --muted: #9aa7bd;
    --border: #2a3448;
    --accent: #7aa7ff;
    --row: #1d2639;
  }
}
* { box-sizing: border-box; }
body {
  margin: 0;
  padding: 32px 16px;
  background: var(--bg);
  color: var(--text);
  font: 15px/1.55 "Inter", "Segoe UI", "Microsoft YaHei", "PingFang SC", system-ui, sans-serif;
}
.report {
  max-width: 1120px;
  margin: 0 auto;
  padding: 32px;
  background: var(--card);
  border: 1px solid var(--border);
  border-radius: 14px;
  box-shadow: 0 12px 32px rgba(15, 23, 42, 0.08);
}
h1 { margin: 0 0 20px; font-size: 28px; letter-spacing: -0.02em; }
h2 {
  margin: 32px 0 12px;
  padding-top: 18px;
  border-top: 1px solid var(--border);
  font-size: 20px;
  color: var(--accent);
}
h3 { margin: 22px 0 8px; font-size: 16px; }
p { margin: 8px 0; }
ul { margin: 8px 0 18px; padding-left: 22px; color: var(--muted); }
li { margin: 3px 0; }
table {
  width: 100%;
  margin: 10px 0 20px;
  border-collapse: collapse;
  font-size: 14px;
}
th, td {
  padding: 8px 10px;
  border: 1px solid var(--border);
  text-align: left;
  vertical-align: top;
  overflow-wrap: anywhere;
}
th { background: var(--row); font-weight: 600; }
tbody tr:nth-child(even) { background: var(--row); }
td:first-child { color: var(--muted); }
@media print {
  body { padding: 0; background: #fff; color: #000; }
  .report { max-width: none; padding: 0; border: 0; box-shadow: none; }
  h2 { break-after: avoid; }
  table, tr { break-inside: avoid; }
}
"#;

fn escape_html(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn inline_html(value: &str) -> String {
    // Report cells are plain text; escaping is the only transformation so
    // characters such as `*`, `**` or backticks in hardware names reach the
    // reader unchanged and can never be interpreted as markup.
    escape_html(value.trim())
}

fn markdown_to_html(markdown: &str) -> String {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut output = String::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index].trim();
        if line.is_empty() {
            index += 1;
            continue;
        }
        if line.starts_with('|') {
            // Gather the whole contiguous table; the second line is usually
            // the --- separator and is skipped when rendering.
            let mut table: Vec<&str> = Vec::new();
            while index < lines.len() && lines[index].trim().starts_with('|') {
                table.push(lines[index].trim());
                index += 1;
            }
            output.push_str("<table>");
            let mut header_done = false;
            for (row_index, row) in table.into_iter().enumerate() {
                let cells = split_table_row(row);
                // Only the second source row is the Markdown header separator.
                // A later data row made entirely of dashes is real content.
                if row_index == 1
                    && cells.iter().all(|cell| {
                        let trimmed = cell.trim_matches(':');
                        !trimmed.is_empty() && trimmed.chars().all(|c| c == '-')
                    })
                {
                    continue;
                }
                if !header_done {
                    output.push_str("<thead><tr>");
                    for cell in &cells {
                        output.push_str("<th>");
                        output.push_str(&inline_html(cell));
                        output.push_str("</th>");
                    }
                    output.push_str("</tr></thead><tbody>");
                    header_done = true;
                } else {
                    output.push_str("<tr>");
                    for cell in &cells {
                        output.push_str("<td>");
                        output.push_str(&inline_html(cell));
                        output.push_str("</td>");
                    }
                    output.push_str("</tr>");
                }
            }
            if header_done {
                output.push_str("</tbody>");
            }
            output.push_str("</table>\n");
            continue;
        }
        let heading_level = line
            .chars()
            .take_while(|character| *character == '#')
            .count();
        if heading_level > 0 {
            let level = heading_level.clamp(1, 6);
            let text = line.trim_start_matches('#').trim();
            output.push_str("<h");
            output.push_str(&level.to_string());
            output.push('>');
            output.push_str(&inline_html(text));
            output.push_str("</h");
            output.push_str(&level.to_string());
            output.push_str(">\n");
            index += 1;
            continue;
        }
        if line.starts_with("- ") {
            output.push_str("<ul>\n");
            while index < lines.len()
                && let Some(item) = lines[index].trim().strip_prefix("- ")
            {
                output.push_str("<li>");
                output.push_str(&inline_html(item));
                output.push_str("</li>\n");
                index += 1;
            }
            output.push_str("</ul>\n");
            continue;
        }
        output.push_str("<p>");
        output.push_str(&inline_html(line));
        output.push_str("</p>\n");
        index += 1;
    }
    output
}

/// Serializes a snapshot as JSON after normalizing non-finite numbers.
///
/// A serialization failure must not collapse into `{}`, which looks like a
/// valid empty report; emit a JSON error document and log the cause instead.
fn render_json(snapshot: &HardwareSnapshot) -> String {
    let mut snapshot = snapshot.clone();
    snapshot.sanitize();
    match serde_json::to_string_pretty(&snapshot) {
        Ok(json) => json,
        Err(error) => {
            crate::log::error(format!("cannot serialize snapshot as JSON: {error}"));
            let document = serde_json::json!({
                "error": format!("cannot serialize snapshot: {error}")
            });
            serde_json::to_string_pretty(&document)
                .unwrap_or_else(|_| "{\"error\": \"serialization failed\"}".to_string())
        }
    }
}

pub fn markdown_table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut output = String::new();
    output.push('|');
    for header in headers {
        let _ = write!(output, " {} |", escape_cell(header));
    }
    output.push('\n');
    output.push('|');
    for _ in headers {
        output.push_str(" --- |");
    }
    output.push('\n');
    for row in rows {
        output.push('|');
        for cell in row {
            let _ = write!(output, " {} |", escape_cell(cell));
        }
        output.push('\n');
    }
    output
}

fn escape_cell(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            // Backslashes must be escaped first; otherwise a value already
            // containing `\|` would still terminate the table cell.
            '\\' => escaped.push_str("\\\\"),
            '|' => escaped.push_str("\\|"),
            '\n' | '\r' => escaped.push(' '),
            other => escaped.push(other),
        }
    }
    escaped
}

fn render_markdown(snapshot: &HardwareSnapshot, i18n: I18n, units: UnitSystem) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "# {}\n", i18n.t("app.title"));
    let _ = writeln!(
        output,
        "{}: {}\n",
        i18n.t("app.last_updated"),
        crate::state::format_timestamp(snapshot.captured_at_unix_ms)
    );
    let _ = writeln!(
        output,
        "- {}: {} ms",
        i18n.t("app.elapsed"),
        snapshot.elapsed_ms
    );
    let _ = writeln!(
        output,
        "- {}: {}",
        i18n.t("app.warnings"),
        snapshot.warning_count()
    );
    let _ = writeln!(
        output,
        "- {}: {}\n",
        i18n.t("app.errors"),
        snapshot.error_count()
    );

    let findings = crate::health::analyze(snapshot);
    let _ = writeln!(output, "## {}\n", i18n.t("health.title"));
    let rows: Vec<Vec<String>> = if findings.is_empty() {
        vec![vec![
            i18n.t("health.ok_status").to_string(),
            i18n.t("health.ok").to_string(),
        ]]
    } else {
        findings
            .iter()
            .map(|finding| {
                vec![
                    i18n.t(finding.severity.label_key()).to_string(),
                    finding.message(i18n),
                ]
            })
            .collect()
    };
    output.push_str(&markdown_table(
        &[i18n.t("common.status"), i18n.t("common.detail")],
        &rows,
    ));
    output.push('\n');

    if let Some(cpu) = &snapshot.cpu {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.cpu"));
        let mut rows = vec![
            vec![i18n.t("common.vendor").to_string(), cpu.vendor.clone()],
            vec![i18n.t("common.model").to_string(), cpu.brand.clone()],
            vec![
                i18n.t("common.architecture").to_string(),
                cpu.architecture.clone(),
            ],
            vec![
                i18n.t("common.cores").to_string(),
                format!(
                    "{} physical / {} logical",
                    cpu.physical_cores, cpu.logical_cores
                ),
            ],
            vec![
                i18n.t("common.usage").to_string(),
                format!("{:.1}%", cpu.global_usage_percent),
            ],
        ];
        if let Some(load) = cpu.load_average {
            rows.push(vec![
                i18n.t("common.load_average").to_string(),
                format!("{:.2} / {:.2} / {:.2}", load[0], load[1], load[2]),
            ]);
        }
        output.push_str(&markdown_table(
            &[i18n.t("common.name"), i18n.t("common.value")],
            &rows,
        ));
        output.push('\n');
        if !cpu.cores.is_empty() {
            let rows: Vec<Vec<String>> = cpu
                .cores
                .iter()
                .map(|core| {
                    vec![
                        core.id.to_string(),
                        format!("{:.1}%", core.usage_percent),
                        format_frequency(core.frequency_mhz),
                    ]
                })
                .collect();
            output.push_str(&markdown_table(
                &["#", i18n.t("common.usage"), i18n.t("common.frequency")],
                &rows,
            ));
            output.push('\n');
        }
    }

    if let Some(memory) = &snapshot.memory {
        let _ = writeln!(output, "## {}\n", i18n.t("common.memory"));
        let rows = vec![
            vec![
                i18n.t("common.total").to_string(),
                format_bytes(memory.total_bytes, units),
            ],
            vec![
                i18n.t("common.used").to_string(),
                format_bytes(memory.used_bytes, units),
            ],
            vec![
                i18n.t("common.free").to_string(),
                format_bytes(memory.free_bytes, units),
            ],
            vec![
                i18n.t("common.available").to_string(),
                format_bytes(memory.available_bytes, units),
            ],
            vec![
                i18n.t("common.swap").to_string(),
                format!(
                    "{} / {}",
                    format_bytes(memory.swap_used_bytes, units),
                    format_bytes(memory.swap_total_bytes, units)
                ),
            ],
        ];
        output.push_str(&markdown_table(
            &[i18n.t("common.name"), i18n.t("common.value")],
            &rows,
        ));
        output.push('\n');
        if !memory.modules.is_empty() {
            let rows: Vec<Vec<String>> = memory
                .modules
                .iter()
                .map(|module| {
                    vec![
                        module.slot.clone().unwrap_or_else(|| "-".to_string()),
                        module
                            .size_bytes
                            .map(|value| format_bytes(value, units))
                            .unwrap_or_else(|| "-".to_string()),
                        module
                            .speed_mt_s
                            .map(|value| format!("{value} MT/s"))
                            .unwrap_or_else(|| "-".to_string()),
                        module
                            .memory_type
                            .clone()
                            .unwrap_or_else(|| "-".to_string()),
                        module
                            .manufacturer
                            .clone()
                            .unwrap_or_else(|| "-".to_string()),
                    ]
                })
                .collect();
            output.push_str(&markdown_table(
                &[
                    "Slot",
                    i18n.t("common.capacity"),
                    i18n.t("common.speed"),
                    i18n.t("common.type"),
                    i18n.t("common.vendor"),
                ],
                &rows,
            ));
        }
        output.push('\n');
    }

    if let Some(pcie) = &snapshot.pcie {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.pcie"));
        let rows: Vec<Vec<String>> = pcie
            .devices
            .iter()
            .map(|device| {
                let link = device
                    .link
                    .as_ref()
                    .map(|link| {
                        format!(
                            "{}{} / {}{}",
                            link.current_speed.as_deref().unwrap_or("?"),
                            link.current_width
                                .map(|width| format!(" x{width}"))
                                .unwrap_or_default(),
                            link.max_speed.as_deref().unwrap_or("?"),
                            link.max_width
                                .map(|width| format!(" x{width}"))
                                .unwrap_or_default()
                        )
                    })
                    .unwrap_or_else(|| "-".to_string());
                vec![
                    device.address.clone(),
                    format!("{:04X}:{:04X}", device.vendor_id, device.device_id),
                    device
                        .vendor_name
                        .clone()
                        .or_else(|| device.device_name.clone())
                        .unwrap_or_else(|| "-".to_string()),
                    device.class_name.clone(),
                    device.driver.clone().unwrap_or_else(|| "-".to_string()),
                    link,
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("common.address"),
                i18n.t("common.vid_pid"),
                i18n.t("common.name"),
                i18n.t("common.class"),
                i18n.t("common.driver"),
                i18n.t("common.link"),
            ],
            &rows,
        ));
        output.push('\n');
    }

    if let Some(vulkan) = &snapshot.vulkan {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.vulkan"));
        let _ = writeln!(
            output,
            "- {}: {}",
            i18n.t("common.available"),
            yes_no(vulkan.available, i18n)
        );
        if let Some(version) = &vulkan.loader_version {
            let _ = writeln!(output, "- Loader: {version}");
        }
        let rows: Vec<Vec<String>> = vulkan
            .devices
            .iter()
            .map(|device| {
                vec![
                    device.name.clone(),
                    format!("{:04X}:{:04X}", device.vendor_id, device.device_id),
                    device.device_type.clone(),
                    device.api_version.clone(),
                    format_bytes(device.total_memory_bytes, units),
                    device
                        .used_memory_bytes
                        .map(|value| format_bytes(value, units))
                        .unwrap_or_else(|| "-".to_string()),
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("common.device"),
                i18n.t("common.vid_pid"),
                i18n.t("common.type"),
                "API",
                i18n.t("common.memory"),
                i18n.t("common.used"),
            ],
            &rows,
        ));
        output.push('\n');
    }

    if let Some(opengl) = &snapshot.opengl {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.opengl"));
        let rows = vec![
            vec![
                i18n.t("common.available").to_string(),
                yes_no(opengl.available, i18n).to_string(),
            ],
            vec![
                i18n.t("common.vendor").to_string(),
                opengl.vendor.clone().unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                i18n.t("common.renderer").to_string(),
                opengl.renderer.clone().unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                i18n.t("common.version").to_string(),
                opengl.version.clone().unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                "GLSL".to_string(),
                opengl
                    .shading_language_version
                    .clone()
                    .unwrap_or_else(|| "-".to_string()),
            ],
        ];
        output.push_str(&markdown_table(
            &[i18n.t("common.name"), i18n.t("common.value")],
            &rows,
        ));
        output.push('\n');
    }

    if let Some(opencl) = &snapshot.opencl {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.opencl"));
        for platform in &opencl.platforms {
            let _ = writeln!(output, "### {}\n", platform.name);
            let rows: Vec<Vec<String>> = platform
                .devices
                .iter()
                .map(|device| {
                    vec![
                        device.name.clone(),
                        device.device_type.clone(),
                        device.max_compute_units.to_string(),
                        format_bytes(device.global_memory_bytes, units),
                        device.driver_version.clone(),
                    ]
                })
                .collect();
            output.push_str(&markdown_table(
                &[
                    i18n.t("common.device"),
                    i18n.t("common.type"),
                    i18n.t("common.compute_units"),
                    i18n.t("common.global_memory"),
                    i18n.t("common.driver"),
                ],
                &rows,
            ));
            output.push('\n');
        }
    }

    if let Some(npu) = &snapshot.npu {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.npu"));
        let rows: Vec<Vec<String>> = npu
            .devices
            .iter()
            .map(|device| {
                vec![
                    device.name.clone(),
                    device.address.clone(),
                    device.vendor.clone().unwrap_or_else(|| "-".to_string()),
                    device.class_name.clone(),
                    device.driver.clone().unwrap_or_else(|| "-".to_string()),
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("common.device"),
                i18n.t("common.address"),
                i18n.t("common.vendor"),
                i18n.t("common.class"),
                i18n.t("common.driver"),
            ],
            &rows,
        ));
        if !npu.runtime_libraries.is_empty() {
            let _ = writeln!(
                output,
                "\n{}: {}\n",
                i18n.t("common.libraries"),
                npu.runtime_libraries.join(", ")
            );
        }
    }

    if let Some(usb) = &snapshot.usb {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.usb"));
        let rows: Vec<Vec<String>> = usb
            .devices
            .iter()
            .map(|device| {
                vec![
                    device
                        .bus
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "-".to_string()),
                    device
                        .address
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| "-".to_string()),
                    format!(
                        "{:04X}:{:04X}",
                        device.vendor_id.unwrap_or(0),
                        device.product_id.unwrap_or(0)
                    ),
                    device
                        .vendor
                        .clone()
                        .or_else(|| device.product.clone())
                        .unwrap_or_else(|| "-".to_string()),
                    device.class.clone().unwrap_or_else(|| "-".to_string()),
                    device
                        .speed_mbps
                        .map(|value| format!("{value:.1} Mb/s"))
                        .unwrap_or_else(|| "-".to_string()),
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("usb.bus"),
                i18n.t("usb.port"),
                i18n.t("common.vid_pid"),
                i18n.t("usb.product"),
                i18n.t("common.class"),
                i18n.t("common.speed"),
            ],
            &rows,
        ));
        output.push('\n');
    }

    if let Some(storage) = &snapshot.storage {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.storage"));
        let rows: Vec<Vec<String>> = storage
            .devices
            .iter()
            .map(|device| {
                let health = device
                    .health
                    .as_ref()
                    .and_then(|health| health.passed)
                    .map(|passed| {
                        if passed {
                            i18n.t("storage.smart_passed")
                        } else {
                            i18n.t("storage.smart_failed")
                        }
                    })
                    .unwrap_or_else(|| i18n.t("app.unknown"));
                vec![
                    device.model.clone().unwrap_or_else(|| device.name.clone()),
                    device
                        .capacity_bytes
                        .map(|value| format_bytes(value, units))
                        .unwrap_or_else(|| "-".to_string()),
                    device.protocol.clone().unwrap_or_else(|| "-".to_string()),
                    device.firmware.clone().unwrap_or_else(|| "-".to_string()),
                    health.to_string(),
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("common.model"),
                i18n.t("common.capacity"),
                i18n.t("common.interface"),
                i18n.t("common.firmware"),
                i18n.t("common.health"),
            ],
            &rows,
        ));
        output.push('\n');
        for device in &storage.devices {
            if let Some(health) = &device.health {
                let _ = writeln!(output, "### {}\n", device.name);
                let rows = vec![
                    vec![
                        i18n.t("common.temperature").to_string(),
                        health
                            .temperature_c
                            .map(|value| format!("{value:.1} °C"))
                            .unwrap_or_else(|| "-".to_string()),
                    ],
                    vec![
                        i18n.t("common.power_on").to_string(),
                        health
                            .power_on_hours
                            .map(|value| format!("{value} h"))
                            .unwrap_or_else(|| "-".to_string()),
                    ],
                    vec![
                        i18n.t("common.written").to_string(),
                        health
                            .total_written_bytes
                            .map(|value| format_bytes(value, units))
                            .unwrap_or_else(|| "-".to_string()),
                    ],
                    vec![
                        i18n.t("common.bad_blocks").to_string(),
                        health
                            .bad_blocks
                            .map(|value| value.to_string())
                            .unwrap_or_else(|| "-".to_string()),
                    ],
                    vec![
                        i18n.t("common.percentage_used").to_string(),
                        health
                            .percentage_used
                            .map(|value| format!("{value}%"))
                            .unwrap_or_else(|| "-".to_string()),
                    ],
                ];
                output.push_str(&markdown_table(
                    &[i18n.t("common.name"), i18n.t("common.value")],
                    &rows,
                ));
                output.push('\n');
            }
        }
    }

    if let Some(motherboard) = &snapshot.motherboard {
        let _ = writeln!(output, "## {}\n", i18n.t("overview.motherboard"));
        let rows = vec![
            vec![
                i18n.t("common.vendor").to_string(),
                motherboard
                    .vendor
                    .clone()
                    .unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                i18n.t("common.model").to_string(),
                motherboard.name.clone().unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                i18n.t("common.version").to_string(),
                motherboard
                    .version
                    .clone()
                    .unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                i18n.t("common.serial").to_string(),
                motherboard
                    .serial
                    .clone()
                    .unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                "BIOS".to_string(),
                motherboard
                    .bios
                    .as_ref()
                    .map(|bios| {
                        format!(
                            "{} {} ({})",
                            bios.vendor.as_deref().unwrap_or("-"),
                            bios.version.as_deref().unwrap_or("-"),
                            bios.release_date.as_deref().unwrap_or("-")
                        )
                    })
                    .unwrap_or_else(|| "-".to_string()),
            ],
        ];
        output.push_str(&markdown_table(
            &[i18n.t("common.name"), i18n.t("common.value")],
            &rows,
        ));
        output.push('\n');
    }

    if let Some(display) = &snapshot.display {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.display"));
        let rows: Vec<Vec<String>> = display
            .monitors
            .iter()
            .map(|monitor| {
                vec![
                    monitor.name.clone(),
                    format!("{} x {}", monitor.width, monitor.height),
                    monitor
                        .refresh_hz
                        .map(|value| format!("{value} Hz"))
                        .unwrap_or_else(|| "-".to_string()),
                    format!("{}, {}", monitor.position_x, monitor.position_y),
                    yes_no(monitor.primary, i18n).to_string(),
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("common.name"),
                i18n.t("display.resolution"),
                i18n.t("common.refresh_rate"),
                i18n.t("common.position"),
                i18n.t("common.primary"),
            ],
            &rows,
        ));
        output.push('\n');
    }

    if let Some(directx) = &snapshot.directx {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.directx"));
        let rows: Vec<Vec<String>> = directx
            .adapters
            .iter()
            .map(|adapter| {
                vec![
                    adapter.name.clone(),
                    format!("{:04X}:{:04X}", adapter.vendor_id, adapter.device_id),
                    format_bytes(adapter.dedicated_video_memory, units),
                    format_bytes(adapter.shared_system_memory, units),
                    yes_no(adapter.software, i18n).to_string(),
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("common.name"),
                i18n.t("common.vid_pid"),
                i18n.t("common.dedicated"),
                i18n.t("common.shared"),
                i18n.t("common.software"),
            ],
            &rows,
        ));
        output.push('\n');
    }

    if let Some(metal) = &snapshot.metal {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.metal"));
        let rows: Vec<Vec<String>> = metal
            .devices
            .iter()
            .map(|device| {
                vec![
                    device.name.clone(),
                    device.registry_id.to_string(),
                    yes_no(device.unified_memory, i18n).to_string(),
                    format_bytes(device.recommended_max_working_set_bytes, units),
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("common.name"),
                i18n.t("common.registry_id"),
                i18n.t("metal.unified"),
                i18n.t("common.max"),
            ],
            &rows,
        ));
        output.push('\n');
    }

    if let Some(openvx) = &snapshot.openvx {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.openvx"));
        let _ = writeln!(
            output,
            "- {}: {}\n",
            i18n.t("common.available"),
            yes_no(openvx.available, i18n)
        );
    }

    if let Some(system) = &snapshot.system {
        let _ = writeln!(output, "## {}\n", i18n.t("overview.system"));
        let rows = vec![
            vec![
                i18n.t("common.name").to_string(),
                system.os.long_name.clone(),
            ],
            vec![
                i18n.t("common.version").to_string(),
                system.os.version.clone(),
            ],
            vec![
                i18n.t("common.kernel").to_string(),
                system.os.kernel_version.clone(),
            ],
            vec![
                i18n.t("common.hostname").to_string(),
                system.os.hostname.clone(),
            ],
            vec![
                i18n.t("common.architecture").to_string(),
                system.os.architecture.clone(),
            ],
            vec![
                i18n.t("common.uptime").to_string(),
                system
                    .os
                    .uptime_seconds
                    .map(format_duration)
                    .unwrap_or_else(|| "-".to_string()),
            ],
        ];
        output.push_str(&markdown_table(
            &[i18n.t("common.name"), i18n.t("common.value")],
            &rows,
        ));
        output.push('\n');
        if !system.networks.is_empty() {
            let rows: Vec<Vec<String>> = system
                .networks
                .iter()
                .map(|interface| {
                    vec![
                        interface.name.clone(),
                        interface.mac_address.clone(),
                        interface.addresses.join(", "),
                        format_bytes(interface.received_bytes, units),
                        format_bytes(interface.transmitted_bytes, units),
                    ]
                })
                .collect();
            output.push_str(&markdown_table(
                &[
                    i18n.t("common.name"),
                    i18n.t("common.mac"),
                    i18n.t("common.address"),
                    i18n.t("common.received"),
                    i18n.t("common.transmitted"),
                ],
                &rows,
            ));
            output.push('\n');
        }
        if !system.audio.is_empty() {
            let rows: Vec<Vec<String>> = system
                .audio
                .iter()
                .map(|device| {
                    vec![
                        device.name.clone(),
                        device.vendor.clone().unwrap_or_else(|| "-".to_string()),
                    ]
                })
                .collect();
            output.push_str(&markdown_table(
                &[i18n.t("common.name"), i18n.t("common.vendor")],
                &rows,
            ));
            output.push('\n');
        }
    }

    if let Some(sensors) = &snapshot.sensors {
        let _ = writeln!(output, "## {}\n", i18n.t("nav.sensors"));
        if !sensors.temperatures.is_empty() {
            let rows: Vec<Vec<String>> = sensors
                .temperatures
                .iter()
                .map(|sensor| {
                    vec![
                        sensor.kind.clone(),
                        sensor.label.clone(),
                        format!("{:.1} °C", sensor.celsius),
                        sensor
                            .max_celsius
                            .map(|value| format!("{value:.1} °C"))
                            .unwrap_or_else(|| "-".to_string()),
                        sensor
                            .critical_celsius
                            .map(|value| format!("{value:.1} °C"))
                            .unwrap_or_else(|| "-".to_string()),
                    ]
                })
                .collect();
            output.push_str(&markdown_table(
                &[
                    i18n.t("common.type"),
                    i18n.t("common.name"),
                    i18n.t("common.temperature"),
                    i18n.t("common.max"),
                    i18n.t("common.critical"),
                ],
                &rows,
            ));
            output.push('\n');
        }
        if !sensors.fans.is_empty() {
            let rows: Vec<Vec<String>> = sensors
                .fans
                .iter()
                .map(|fan| {
                    vec![
                        fan.label.clone(),
                        fan.rpm
                            .map(|value| format!("{value} RPM"))
                            .unwrap_or_else(|| "-".to_string()),
                    ]
                })
                .collect();
            output.push_str(&markdown_table(
                &[i18n.t("common.name"), i18n.t("common.rpm")],
                &rows,
            ));
            output.push('\n');
        }
        if !sensors.voltages.is_empty() {
            let rows: Vec<Vec<String>> = sensors
                .voltages
                .iter()
                .map(|voltage| {
                    vec![
                        voltage.label.clone(),
                        voltage
                            .volts
                            .map(|value| format!("{value:.3} V"))
                            .unwrap_or_else(|| "-".to_string()),
                    ]
                })
                .collect();
            output.push_str(&markdown_table(
                &[i18n.t("common.name"), i18n.t("common.volts")],
                &rows,
            ));
            output.push('\n');
        }
    }

    if let Some(bandwidth) = &snapshot.bandwidth {
        let _ = writeln!(output, "## {}\n", i18n.t("overview.bandwidth"));
        let rows = vec![
            vec![
                i18n.t("common.read").to_string(),
                bandwidth
                    .read_megabytes_per_second
                    .map(|value| format!("{value:.1} MB/s"))
                    .unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                i18n.t("common.write").to_string(),
                bandwidth
                    .write_megabytes_per_second
                    .map(|value| format!("{value:.1} MB/s"))
                    .unwrap_or_else(|| "-".to_string()),
            ],
            vec![
                i18n.t("common.copy").to_string(),
                bandwidth
                    .copy_megabytes_per_second
                    .map(|value| format!("{value:.1} MB/s"))
                    .unwrap_or_else(|| "-".to_string()),
            ],
        ];
        output.push_str(&markdown_table(
            &[i18n.t("common.operation"), i18n.t("common.speed")],
            &rows,
        ));
        output.push('\n');
    }

    if !snapshot.failures.is_empty() {
        let _ = writeln!(output, "## {}\n", i18n.t("overview.failures"));
        let rows: Vec<Vec<String>> = snapshot
            .failures
            .iter()
            .map(|failure| {
                vec![
                    failure.module.clone(),
                    failure.level.as_str().to_string(),
                    failure.message.clone(),
                    failure.detail.clone().unwrap_or_default(),
                ]
            })
            .collect();
        output.push_str(&markdown_table(
            &[
                i18n.t("warnings.module"),
                i18n.t("warnings.level"),
                i18n.t("warnings.message"),
                i18n.t("warnings.detail"),
            ],
            &rows,
        ));
    }

    output
}

fn yes_no(value: bool, i18n: I18n) -> &'static str {
    if value {
        i18n.t("app.yes")
    } else {
        i18n.t("app.no")
    }
}

/// Splits one Markdown table row, honoring backslash-escaped `\|` and `\\`.
fn split_table_row(line: &str) -> Vec<String> {
    let inner = line
        .trim()
        .strip_prefix('|')
        .unwrap_or(line.trim())
        .strip_suffix('|')
        .unwrap_or_else(|| line.trim().strip_prefix('|').unwrap_or(line.trim()));
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut characters = inner.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\\' => match characters.peek().copied() {
                Some('\\' | '|') => {
                    cell.push(characters.next().expect("peeked character"));
                }
                _ => cell.push('\\'),
            },
            '|' => {
                cells.push(cell.trim().to_string());
                cell.clear();
            }
            other => cell.push(other),
        }
    }
    cells.push(cell.trim().to_string());
    cells
}

/// Converts exported Markdown into a tab separated plain text table.
fn markdown_to_text(markdown: &str) -> String {
    let mut output = String::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("| ---") || trimmed.starts_with("|---") {
            continue;
        }
        if trimmed.starts_with('|') {
            let cells = split_table_row(trimmed);
            output.push_str(&cells.join("\t"));
            output.push('\n');
            continue;
        }
        let cleaned = trimmed.trim_start_matches('#').trim();
        let cleaned = cleaned.replace("**", "").replace('`', "");
        output.push_str(&cleaned);
        output.push('\n');
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_tables_keep_escaped_pipes_inside_one_cell() {
        let markdown = "| 设备 | 说明 |\n| --- | --- |\n| A\\|B | two |\n";
        assert_eq!(markdown_to_text(markdown), "设备\t说明\nA|B\ttwo\n");
    }

    #[test]
    fn markdown_headings_lose_their_markers() {
        assert_eq!(markdown_to_text("## 概览\n"), "概览\n");
    }

    #[test]
    fn text_tables_flatten_newlines_and_keep_cjk() {
        let table = markdown_table(
            &["设备", "备注"],
            &[vec!["A|B".to_string(), "第一行\n第二行".to_string()]],
        );
        assert_eq!(markdown_to_text(&table), "设备\t备注\nA|B\t第一行 第二行\n");
    }

    #[test]
    fn txt_export_has_no_markdown_markers() {
        let snapshot = HardwareSnapshot::default();
        let i18n = I18n::new(crate::i18n::Language::Chinese);
        let text = render(&snapshot, ExportFormat::Txt, i18n, UnitSystem::Binary);
        assert!(!text.contains('|'), "table pipes leaked into txt: {text}");
        assert!(
            !text.lines().any(|line| line.trim_start().starts_with('#')),
            "heading markers leaked into txt: {text}"
        );
        assert!(text.contains(i18n.t("app.title")));
    }

    #[test]
    fn json_export_round_trips_through_the_snapshot_parser() {
        let snapshot = HardwareSnapshot {
            captured_at_unix_ms: 42,
            elapsed_ms: 7,
            ..Default::default()
        };
        let json = render(
            &snapshot,
            ExportFormat::Json,
            I18n::new(crate::i18n::Language::English),
            UnitSystem::Binary,
        );
        let decoded: HardwareSnapshot = serde_json::from_str(&json).expect("json round trip");
        assert_eq!(decoded.schema_version, snapshot.schema_version);
        assert_eq!(decoded.captured_at_unix_ms, 42);
        assert_eq!(decoded.elapsed_ms, 7);
    }

    #[test]
    fn markdown_cells_escape_backslashes_and_round_trip() {
        let table = markdown_table(
            &["path", "note"],
            &[vec![r"C:\tmp|dir".to_string(), r"a\b".to_string()]],
        );
        assert!(table.contains(r"C:\\tmp\|dir"), "table: {table}");
        assert_eq!(markdown_to_text(&table), "path\tnote\nC:\\tmp|dir\ta\\b\n");
    }

    #[test]
    fn json_export_sanitizes_non_finite_floats() {
        let mut cpu = crate::device_query::cpu::CpuInfo {
            global_usage_percent: f32::NAN,
            load_average: Some([f64::NAN, 0.5, f64::INFINITY]),
            ..Default::default()
        };
        cpu.cores.push(crate::device_query::cpu::CpuCore {
            id: 0,
            usage_percent: f32::INFINITY,
            frequency_mhz: 3_600,
        });
        let snapshot = HardwareSnapshot {
            cpu: Some(cpu),
            ..Default::default()
        };
        let json = render(
            &snapshot,
            ExportFormat::Json,
            I18n::new(crate::i18n::Language::English),
            UnitSystem::Binary,
        );
        assert!(
            !json.contains("\"error\""),
            "unexpected error document: {json}"
        );
        let decoded: HardwareSnapshot = serde_json::from_str(&json).expect("sanitized JSON parses");
        let cpu = decoded.cpu.expect("CPU section");
        assert!(cpu.global_usage_percent.is_finite());
        assert!(cpu.cores[0].usage_percent.is_finite());
        assert!(cpu.load_average.is_none());
    }

    #[test]
    fn html_export_is_standalone_and_escapes_markup() {
        let snapshot = HardwareSnapshot {
            cpu: Some(crate::device_query::cpu::CpuInfo {
                brand: "<script>alert(&x)</script>".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let i18n = I18n::new(crate::i18n::Language::Chinese);
        let html = render(&snapshot, ExportFormat::Html, i18n, UnitSystem::Binary);
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("lang=\"zh-CN\""));
        assert!(html.contains("<table>"));
        assert!(html.contains("&lt;script&gt;alert(&amp;x)&lt;/script&gt;"));
        assert!(!html.contains("<script>alert"));
        assert!(!html.contains("http://") && !html.contains("https://"));
    }

    #[test]
    fn html_tables_keep_cells_and_skip_separator_rows() {
        let markdown = "| 设备 | 说明 |\n| --- | --- |\n| A\\|B | <x> |\n";
        let html = markdown_to_html(markdown);
        assert!(html.contains("<th>设备</th><th>说明</th>"));
        assert!(html.contains("<td>A|B</td><td>&lt;x&gt;</td>"));
        assert!(!html.contains("---"));
        assert!(!html.contains("<td>|"));
    }

    #[test]
    fn html_tables_only_skip_the_header_separator_and_keep_plain_cells() {
        let markdown = "| A | B |\n| --- | --- |\n| --- | --- |\n| a**b | `x` |\n";
        let html = markdown_to_html(markdown);
        assert_eq!(html.matches("<table>").count(), 1);
        assert!(html.contains("<thead><tr><th>A</th><th>B</th></tr></thead><tbody>"));
        assert!(html.contains("<tr><td>---</td><td>---</td></tr>"));
        assert!(html.contains("<tr><td>a**b</td><td>`x`</td></tr>"));
        assert_eq!(
            html.matches("<tr>").count(),
            3,
            "header + two data rows: {html}"
        );
    }

    #[test]
    fn html_export_supports_every_format_extension() {
        assert_eq!(ExportFormat::Html.extension(), "html");
        assert_eq!(ExportFormat::ALL.len(), 4);
    }
}
