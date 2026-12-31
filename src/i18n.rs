//! Minimal, dependency-free localization for English and Simplified Chinese.
//!
//! The UI looks strings up by a stable key. Missing keys fall back to the key
//! itself, which makes omissions visible during development instead of showing
//! an empty label.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    English,
    Chinese,
}

impl Language {
    /// Picks the operating-system language when it is Chinese or English,
    /// otherwise falls back to the POSIX locale variables.
    pub fn from_system() -> Self {
        #[cfg(target_os = "windows")]
        if let Some(language) = windows_language() {
            return language;
        }

        #[cfg(target_os = "macos")]
        if let Some(language) = macos_language() {
            return language;
        }

        locale_language()
    }
}

#[cfg(target_os = "windows")]
fn windows_language() -> Option<Language> {
    use windows::Win32::Globalization::GetUserDefaultUILanguage;

    // SAFETY: GetUserDefaultUILanguage 无参数、只读当前用户的语言设置，
    // 任何线程都可以调用，返回 u16 语言 ID 且不会失败。
    let language_id = unsafe { GetUserDefaultUILanguage() };
    match language_id & 0x03ff {
        0x04 => Some(Language::Chinese),
        0x09 => Some(Language::English),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn macos_language() -> Option<Language> {
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
    if value.contains("zh") {
        Some(Language::Chinese)
    } else if value.contains("en") {
        Some(Language::English)
    } else {
        None
    }
}

fn locale_language() -> Language {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(key) {
            let value = value.to_ascii_lowercase();
            if value.starts_with("zh") || value.contains("chinese") {
                return Language::Chinese;
            }
            if value.starts_with("en") || value.contains("english") {
                return Language::English;
            }
        }
    }
    Language::English
}

/// The persisted language choice. `System` resolves on startup and can be
/// revisited from Settings without losing the explicit English/Chinese choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LanguagePreference {
    #[default]
    System,
    English,
    Chinese,
}

impl LanguagePreference {
    pub const ALL: [Self; 3] = [Self::System, Self::English, Self::Chinese];

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::System => "language.system",
            Self::English => "language.english",
            Self::Chinese => "language.chinese",
        }
    }

    pub fn resolve(self) -> Language {
        match self {
            Self::System => Language::from_system(),
            Self::English => Language::English,
            Self::Chinese => Language::Chinese,
        }
    }
}

impl From<Language> for LanguagePreference {
    fn from(language: Language) -> Self {
        match language {
            Language::English => Self::English,
            Language::Chinese => Self::Chinese,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct I18n {
    language: Language,
}

impl I18n {
    pub fn new(preference: impl Into<LanguagePreference>) -> Self {
        Self {
            language: preference.into().resolve(),
        }
    }

    pub fn set_preference(&mut self, preference: LanguagePreference) {
        let language = preference.resolve();
        if self.language != language {
            self.language = language;
        }
    }

    pub fn language(self) -> Language {
        self.language
    }

    pub fn t(self, key: &'static str) -> &'static str {
        match lookup().get(key) {
            Some((en, zh)) => match self.language {
                Language::English => en,
                Language::Chinese => zh,
            },
            None => key,
        }
    }
}

/// Resolves keys through a hash map that is built once on first use. The table
/// holds hundreds of entries and every frame looks up dozens of keys, so the
/// previous linear scan was pure overhead.
fn lookup() -> &'static HashMap<&'static str, (&'static str, &'static str)> {
    static LOOKUP: OnceLock<HashMap<&'static str, (&'static str, &'static str)>> = OnceLock::new();
    LOOKUP.get_or_init(|| {
        STRINGS
            .iter()
            .map(|(key, en, zh)| (*key, (*en, *zh)))
            .collect()
    })
}

/// Whether a CJK-capable font was found on this machine.
static CJK_AVAILABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Returns true when the CJK fallback font was installed, so pages can warn
/// about missing glyphs instead of rendering tofu boxes.
#[cfg(target_os = "linux")]
pub fn cjk_available() -> bool {
    CJK_AVAILABLE.load(std::sync::atomic::Ordering::Relaxed)
}

/// 字体安装结果：设置页据此反馈“已应用”或“文件读不到”。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontStatus {
    /// 使用系统候选字体（没有配置自定义路径）。
    Default,
    /// 自定义字体已应用。
    CustomLoaded,
    /// 配置了自定义路径，但文件读不出来。
    CustomMissing,
}

/// 内置界面字体：Inter Medium，保证 Windows/macOS/Linux 的西文观感一致，
/// 不再依赖系统是否安装 Inter 或旧版 Segoe UI。
const BUNDLED_UI_FONT: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
/// 内置等宽数字字体：JetBrains Mono Medium，用于仪表盘大数字、代码与日志。
const BUNDLED_MONO_FONT: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf");
const UI_FONT_NAME: &str = "device-viewer-inter";
const MONO_FONT_NAME: &str = "device-viewer-jetbrains-mono";

fn build_fonts(custom: Option<&str>) -> (egui::FontDefinitions, FontStatus) {
    let cjk_candidates: &[&str] = if cfg!(target_os = "windows") {
        &[
            r"C:\Windows\Fonts\msyh.ttc",
            r"C:\Windows\Fonts\msyhbd.ttc",
            r"C:\Windows\Fonts\simhei.ttf",
            r"C:\Windows\Fonts\simsun.ttc",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/Library/Fonts/Arial Unicode.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            "/usr/share/fonts/truetype/arphic/uming.ttc",
        ]
    };

    let mut fonts = egui::FontDefinitions::default();
    let custom_path = custom.map(str::trim).filter(|path| !path.is_empty());
    let custom_bytes = custom_path.and_then(|path| std::fs::read(Path::new(path)).ok());
    let status = match (custom_path, custom_bytes.as_ref()) {
        (None, _) => FontStatus::Default,
        (Some(_), Some(_)) => FontStatus::CustomLoaded,
        (Some(_), None) => FontStatus::CustomMissing,
    };

    // 内置字体始终可用，用户字体只在成功读取时插入到最前面。
    fonts.font_data.insert(
        UI_FONT_NAME.to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(BUNDLED_UI_FONT)),
    );
    let proportional = fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default();
    proportional.insert(0, UI_FONT_NAME.to_owned());
    if let (FontStatus::CustomLoaded, Some(bytes)) = (status, custom_bytes) {
        let name = "device-viewer-custom".to_owned();
        fonts.font_data.insert(
            name.clone(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        proportional.insert(0, name);
    }

    // 等宽族第一位换成 JetBrains Mono：主题里的 numeral_font 以及开发页代码
    // 片段都走 Monospace，大号指标数字因此拥有清晰、稳定的字形。
    fonts.font_data.insert(
        MONO_FONT_NAME.to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(BUNDLED_MONO_FONT)),
    );
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .insert(0, MONO_FONT_NAME.to_owned());

    if let Some(bytes) = cjk_candidates
        .iter()
        .find_map(|path| std::fs::read(Path::new(path)).ok())
    {
        let name = "device-viewer-cjk".to_owned();
        fonts.font_data.insert(
            name.clone(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push(name.clone());
        }
        CJK_AVAILABLE.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    (fonts, status)
}

/// Installs the UI font stack: bundled Inter for Latin UI text, bundled
/// JetBrains Mono for numerals and code, the user's font when configured, plus
/// a system CJK fallback. Missing fonts degrade gracefully and never abort
/// startup.
pub fn install_fonts(ctx: &egui::Context, custom: Option<&str>) -> FontStatus {
    let (fonts, status) = build_fonts(custom);
    ctx.set_fonts(fonts);
    status
}

const STRINGS: &[(&str, &str, &str)] = &[
    ("app.title", "Device Viewer", "设备查看器"),
    (
        "app.subtitle",
        "Cross-platform hardware inspector",
        "跨平台硬件信息查看工具",
    ),
    ("app.version", "Version", "版本"),
    ("app.refresh", "Refresh", "刷新"),
    (
        "app.refreshing",
        "Collecting hardware...",
        "正在采集硬件信息…",
    ),
    ("app.export", "Export", "导出"),
    ("app.copy", "Copy", "复制"),
    ("app.copied", "Copied to clipboard", "已复制到剪贴板"),
    ("app.close", "Close", "关闭"),
    ("app.save", "Save", "保存"),
    ("app.cancel", "Cancel", "取消"),
    ("app.delete", "Delete", "删除"),
    ("app.edit", "Edit", "编辑"),
    ("app.load", "Load", "加载"),
    ("app.compare", "Compare", "对比"),
    ("app.preview", "Preview", "预览"),
    ("app.open", "Open", "打开"),
    ("app.apply", "Apply", "应用"),
    ("app.clear", "Clear", "清空"),
    ("app.search", "Search", "搜索"),
    ("app.filter", "Filter", "筛选"),
    ("app.all", "All", "全部"),
    ("app.none", "None", "无"),
    ("app.unknown", "Unknown", "未知"),
    ("app.yes", "Yes", "是"),
    ("app.no", "No", "否"),
    ("app.enabled", "Enabled", "已启用"),
    ("app.disabled", "Disabled", "已禁用"),
    ("app.ready", "Ready", "就绪"),
    ("app.not_available", "Not available", "不可用"),
    ("app.warning", "Warning", "警告"),
    ("app.warnings", "Warnings", "警告"),
    ("app.errors", "Errors", "错误"),
    ("app.n_a", "N/A", "不适用"),
    ("app.items", "items", "项"),
    ("app.seconds", "seconds", "秒"),
    ("app.milliseconds", "ms", "毫秒"),
    ("app.platform", "Platform", "平台"),
    ("app.elevated", "Elevated", "已提权"),
    ("app.standard_user", "Standard user", "标准用户"),
    ("app.last_updated", "Updated", "更新于"),
    ("app.elapsed", "Collection time", "采集耗时"),
    ("app.bytes", "Bytes", "字节"),
    ("app.details", "Details", "详情"),
    ("app.overview", "Overview", "概览"),
    ("app.hardware", "Hardware", "硬件"),
    ("app.system", "System", "系统"),
    ("app.tools", "Tools", "工具"),
    ("app.theme", "Theme", "主题"),
    ("app.language", "Language", "语言"),
    ("app.units", "Units", "单位"),
    ("app.dark", "Dark", "深色"),
    ("app.light", "Light", "浅色"),
    ("app.portable", "Portable mode", "便携模式"),
    ("app.minimize", "Minimize", "最小化"),
    ("app.show_details", "Show details", "显示详情"),
    ("app.hide_details", "Hide details", "隐藏详情"),
    ("section.overview", "Overview", "概览"),
    ("section.performance", "Performance", "性能"),
    ("section.graphics", "Graphics", "图形"),
    ("section.hardware", "Hardware", "硬件"),
    ("section.snapshots", "Snapshots", "快照"),
    ("section.settings", "Settings", "设置"),
    ("nav.collapse", "Collapse sidebar", "收起侧栏"),
    ("nav.expand", "Expand sidebar", "展开侧栏"),
    ("shell.more", "More", "更多"),
    (
        "shell.more_hint",
        "Export, snapshots and settings",
        "导出、快照与设置",
    ),
    ("shell.palette", "Command palette", "命令面板"),
    ("shell.palette_hint", "Jump to a page...", "搜索页面…"),
    ("shell.palette_empty", "No matching page", "没有匹配的页面"),
    ("nav.overview", "Overview", "概览"),
    ("nav.cpu", "CPU", "处理器"),
    ("nav.pcie", "PCI / PCIe", "PCI / PCIe"),
    ("nav.vulkan", "Vulkan", "Vulkan"),
    ("nav.opengl", "OpenGL", "OpenGL"),
    ("nav.opencl", "OpenCL", "OpenCL"),
    ("nav.npu", "NPU / AI", "NPU / AI"),
    ("nav.usb", "USB", "USB"),
    ("nav.storage", "Storage", "存储"),
    ("nav.display", "Display", "显示"),
    ("nav.directx", "DirectX", "DirectX"),
    ("nav.metal", "Metal", "Metal"),
    ("nav.openvx", "OpenVX", "OpenVX"),
    ("nav.sensors", "Sensors", "传感器"),
    ("nav.network", "Network", "网络"),
    ("nav.audio", "Audio", "音频"),
    ("nav.checklist", "Checklist", "能力清单"),
    ("nav.dev", "Developer", "开发者"),
    ("nav.snapshots", "Snapshots", "快照"),
    ("nav.compare", "Compare", "对比"),
    ("nav.settings", "Settings", "设置"),
    ("group.monitoring", "Monitoring", "监测"),
    ("group.system", "System", "系统"),
    ("group.tools", "Tools", "工具"),
    (
        "page.overview.sub",
        "A live summary of this machine",
        "本机硬件实时概览",
    ),
    (
        "page.cpu.sub",
        "Topology, clocks and per-core load",
        "拓扑、频率与每核心负载",
    ),
    (
        "page.pcie.sub",
        "PCI buses, functions and link status",
        "PCI 总线、功能与链路状态",
    ),
    (
        "page.vulkan.sub",
        "Adapters, heaps, budget and live GPU curves",
        "适配器、堆、预算与 GPU 实时曲线",
    ),
    (
        "page.opengl.sub",
        "Renderer capabilities and limits",
        "渲染器能力与限制",
    ),
    (
        "page.opencl.sub",
        "Platforms, devices and compute capabilities",
        "平台、设备与计算能力",
    ),
    (
        "page.npu.sub",
        "AI accelerators and runtime libraries",
        "AI 加速器与运行时库",
    ),
    (
        "page.usb.sub",
        "Buses, devices and descriptors",
        "总线、设备与描述符",
    ),
    (
        "page.storage.sub",
        "NVMe / SATA identity and SMART health",
        "NVMe / SATA 标识与 SMART 健康",
    ),
    (
        "page.display.sub",
        "Monitors, modes and adapters",
        "显示器、模式与适配器",
    ),
    (
        "page.directx.sub",
        "DXGI adapters and dedicated memory",
        "DXGI 适配器与专用显存",
    ),
    ("page.metal.sub", "Apple Metal devices", "Apple Metal 设备"),
    (
        "page.openvx.sub",
        "OpenVX runtime availability",
        "OpenVX 运行时可用性",
    ),
    (
        "page.sensors.sub",
        "Temperatures, fans and voltages",
        "温度、风扇与电压",
    ),
    (
        "page.network.sub",
        "Interfaces, addresses and counters",
        "网卡、地址与计数器",
    ),
    (
        "page.audio.sub",
        "Playback and capture devices",
        "播放与采集设备",
    ),
    (
        "page.checklist.sub",
        "Capability and permission matrix",
        "能力与权限矩阵",
    ),
    (
        "page.dev.sub",
        "Vulkan snippets, extension notes and logs",
        "Vulkan 代码、扩展说明与日志",
    ),
    (
        "page.snapshots.sub",
        "Saved .dvsnap snapshots and tags",
        "已保存的 .dvsnap 快照与标签",
    ),
    (
        "page.compare.sub",
        "Field-level differences between snapshots",
        "快照之间的字段级差异",
    ),
    (
        "page.settings.sub",
        "Appearance, language, units and storage",
        "外观、语言、单位与存储",
    ),
    ("common.vendor", "Vendor", "厂商"),
    ("common.model", "Model", "型号"),
    ("common.bios", "BIOS", "BIOS"),
    ("common.os", "Operating system", "操作系统"),
    (
        "warn.unsupported",
        "not available on this platform",
        "此平台不支持",
    ),
    ("warn.permission", "permission denied", "权限不足"),
    ("warn.timeout", "collection timed out", "采集超时"),
    ("warn.cancelled", "collection was cancelled", "采集已取消"),
    ("warn.io", "a system call failed", "系统调用失败"),
    (
        "warn.parse",
        "could not parse the driver data",
        "无法解析驱动数据",
    ),
    (
        "warn.backend",
        "the backend reported an error",
        "后端驱动报错",
    ),
    (
        "warn.not_found",
        "an optional tool is missing",
        "缺少可选工具",
    ),
    ("warn.internal", "internal error", "内部错误"),
    ("warn.unknown", "unknown problem", "未知问题"),
    ("warn.note", "note", "提示"),
    ("warn.details", "Details", "详情"),
    ("module.memory", "Memory", "内存"),
    ("module.motherboard", "Motherboard", "主板"),
    ("module.system", "System", "系统"),
    ("module.bandwidth", "Memory bandwidth", "内存带宽"),
    ("warnings.summary", "Warnings", "警告"),
    ("common.name", "Name", "名称"),
    ("common.version", "Version", "版本"),
    ("common.driver", "Driver", "驱动"),
    ("common.memory", "Memory", "内存"),
    ("common.usage", "Usage", "使用率"),
    ("common.temperature", "Temperature", "温度"),
    ("common.fan", "Fan", "风扇"),
    ("common.voltage", "Voltage", "电压"),
    ("common.serial", "Serial", "序列号"),
    ("common.capacity", "Capacity", "容量"),
    ("common.firmware", "Firmware", "固件"),
    ("common.interface", "Interface", "接口"),
    ("common.address", "Address", "地址"),
    ("common.class", "Class", "类别"),
    ("common.status", "Status", "状态"),
    ("common.health", "Health", "健康"),
    ("common.speed", "Speed", "速度"),
    ("common.width", "Width", "宽度"),
    ("common.architecture", "Architecture", "架构"),
    ("cpu.identity", "Processor", "处理器信息"),
    ("cpu.physical", "physical", "物理"),
    ("cpu.logical", "logical", "逻辑"),
    (
        "cpu.load_hint",
        "1 / 5 / 15 minute averages",
        "1 / 5 / 15 分钟平均值",
    ),
    (
        "cpu.load_windows",
        "Load average is the length of the runnable queue averaged over 1, 5 and 15 minutes. The Windows kernel does not expose it, so this build falls back to live usage and per-thread bars.",
        "平均负载是可运行队列在 1、5、15 分钟内的平均长度。Windows 内核不提供该指标，这里改用实时使用率和逐线程占用显示。",
    ),
    (
        "cpu.frequency_range",
        "Lowest / highest reported clock",
        "各核心最低 / 最高频率",
    ),
    ("cpu.topology", "Topology", "拓扑"),
    ("common.cores", "Cores", "核心"),
    ("common.threads", "Threads", "线程"),
    ("common.frequency", "Frequency", "频率"),
    ("common.load_average", "Load average", "平均负载"),
    ("common.extensions", "Extensions", "扩展"),
    ("common.platform", "Platform", "平台"),
    ("common.device", "Device", "设备"),
    ("common.devices", "Devices", "设备"),
    ("common.available", "Available", "可用"),
    ("common.total", "Total", "总计"),
    ("common.used", "Used", "已用"),
    ("common.free", "Free", "可用"),
    ("common.type", "Type", "类型"),
    ("common.count", "Count", "数量"),
    ("common.date", "Date", "日期"),
    ("common.hostname", "Hostname", "主机名"),
    ("common.kernel", "Kernel", "内核"),
    ("common.uptime", "Uptime", "运行时间"),
    ("common.mac", "MAC address", "MAC 地址"),
    ("common.received", "Received", "接收"),
    ("common.transmitted", "Transmitted", "发送"),
    ("common.refresh_rate", "Refresh rate", "刷新率"),
    ("common.primary", "Primary", "主显示器"),
    ("common.position", "Position", "位置"),
    ("common.revision", "Revision", "修订"),
    ("common.subsystem", "Subsystem", "子系统"),
    ("common.details", "Details", "详情"),
    ("common.link", "Link", "链路"),
    ("common.generation", "Generation", "代际"),
    ("common.power_on", "Power-on hours", "通电时间"),
    ("common.written", "Total written", "总写入量"),
    ("common.bad_blocks", "Bad blocks", "坏块"),
    ("common.media_errors", "Media errors", "介质错误"),
    ("common.percentage_used", "Wear level", "磨损度"),
    ("common.power_cycles", "Power cycles", "通电次数"),
    ("common.budget", "Memory budget", "内存预算"),
    ("common.heaps", "Heaps", "堆"),
    ("common.device_local", "Device local", "设备本地"),
    ("common.shared", "Shared", "共享"),
    ("common.software", "Software", "软件"),
    ("common.remote", "Remote", "远程"),
    ("common.dedicated", "Dedicated", "专用"),
    ("common.compute_units", "Compute units", "计算单元"),
    ("common.work_group", "Max work group", "最大工作组"),
    ("common.global_memory", "Global memory", "全局内存"),
    ("common.local_memory", "Local memory", "本地内存"),
    ("common.opencl_c", "OpenCL C", "OpenCL C"),
    ("common.runtime", "Runtime", "运行时"),
    ("common.libraries", "Libraries", "库"),
    ("common.compiler", "Compiler", "编译器"),
    ("common.min", "Min", "最小"),
    ("common.avg", "Avg", "平均"),
    ("common.max", "Max", "最大"),
    ("common.critical", "Critical", "临界"),
    ("common.rpm", "RPM", "转速"),
    ("common.volts", "Volts", "电压"),
    ("common.buffer", "Buffer", "缓冲区"),
    ("common.read", "Read", "读取"),
    ("common.write", "Write", "写入"),
    ("common.copy", "Copy", "复制"),
    ("common.operation", "Operation", "操作"),
    ("common.value", "Value", "数值"),
    ("common.path", "Path", "路径"),
    ("common.size", "Size", "大小"),
    ("common.tags", "Tags", "标签"),
    ("common.result", "Result", "结果"),
    ("common.source", "Source", "来源"),
    ("common.target", "Target", "目标"),
    ("common.change", "Change", "变更"),
    ("common.added", "Added", "新增"),
    ("common.removed", "Removed", "删除"),
    ("common.changed", "Changed", "变更"),
    ("common.identical", "Identical", "相同"),
    ("sensor.cpu", "CPU", "处理器"),
    ("sensor.gpu", "GPU", "显卡"),
    ("sensor.storage", "Storage", "存储"),
    ("sensor.motherboard", "Motherboard", "主板"),
    ("sensor.other", "Other", "其他"),
    (
        "sensor.no_temperatures",
        "No temperature sensors were reported",
        "未报告温度传感器",
    ),
    (
        "sensor.no_fans",
        "No fan sensors were reported",
        "未报告风扇传感器",
    ),
    (
        "sensor.no_voltages",
        "No voltage sensors were reported",
        "未报告电压传感器",
    ),
    (
        "storage.smart_unavailable",
        "SMART data is unavailable",
        "SMART 数据不可用",
    ),
    ("storage.smart_passed", "SMART passed", "SMART 通过"),
    ("storage.smart_failed", "SMART failed", "SMART 失败"),
    (
        "storage.no_devices",
        "No storage devices were reported",
        "未报告存储设备",
    ),
    ("storage.mount", "Mount point", "挂载点"),
    ("storage.file_system", "File system", "文件系统"),
    ("storage.removable", "Removable", "可移动"),
    ("storage.volume_label", "Volume label", "卷标"),
    ("storage.available_space", "Free space", "可用空间"),
    ("directx.dxgi_version", "DXGI version", "DXGI 版本"),
    (
        "directx.runtime_version",
        "DirectX runtime",
        "DirectX 运行时",
    ),
    ("directx.feature_level", "Feature level", "功能级别"),
    ("directx.d3d12", "Direct3D 12", "Direct3D 12"),
    ("directx.d3d12_yes", "Supported", "支持"),
    ("directx.d3d12_no", "Not supported", "不支持"),
    (
        "pcie.no_devices",
        "No PCI devices were reported",
        "未报告 PCI 设备",
    ),
    (
        "usb.no_devices",
        "No USB devices were reported",
        "未报告 USB 设备",
    ),
    ("usb.bus", "Bus", "总线"),
    ("usb.port", "Port", "端口"),
    ("usb.vid_pid", "VID:PID", "VID:PID"),
    ("usb.product", "Product", "产品"),
    ("usb.manufacturer", "Manufacturer", "制造商"),
    (
        "display.no_monitors",
        "No monitors were reported",
        "未报告显示器",
    ),
    ("display.resolution", "Resolution", "分辨率"),
    ("display.mode", "Mode", "模式"),
    (
        "network.no_interfaces",
        "No network interfaces were reported",
        "未报告网络接口",
    ),
    (
        "audio.no_devices",
        "No audio devices were reported",
        "未报告音频设备",
    ),
    (
        "gpu.no_runtime",
        "Live GPU counters are not available on this system",
        "此系统不提供 GPU 实时计数器",
    ),
    ("gpu.utilization", "GPU utilization", "GPU 使用率"),
    ("gpu.vram", "VRAM usage", "显存占用"),
    ("gpu.history", "Recent samples", "最近采样"),
    (
        "gpu.no_device",
        "No Vulkan device was reported",
        "未报告 Vulkan 设备",
    ),
    ("gpu.no_vulkan_support", "No Vulkan support", "无Vulkan支持"),
    (
        "gpu.no_vulkan_hint",
        "This GPU is not Vulkan-compatible; basic hardware inspection is unaffected.",
        "该GPU不兼容Vulkan，不影响基础硬件读取。",
    ),
    (
        "gpu.budget_supported",
        "Memory budget extension",
        "内存预算扩展",
    ),
    ("gpu.favorite", "Favorite", "收藏"),
    (
        "gpu.favorite_added",
        "Extension added to favorites",
        "扩展已加入收藏",
    ),
    (
        "gpu.favorite_removed",
        "Extension removed from favorites",
        "扩展已从收藏移除",
    ),
    ("checklist.module", "Module", "模块"),
    ("checklist.state", "State", "状态"),
    ("checklist.permission", "Permission", "权限"),
    ("checklist.ok", "Collected", "已采集"),
    ("checklist.warning", "Partial", "部分可用"),
    ("checklist.failed", "Failed", "失败"),
    ("checklist.missing", "No data", "无数据"),
    (
        "checklist.admin",
        "Administrator / root recommended",
        "建议管理员 / root",
    ),
    ("checklist.none", "Standard user", "标准用户"),
    (
        "checklist.refresh_hint",
        "Re-run collection to update every module",
        "重新采集以更新所有模块",
    ),
    ("permission.title", "Permission pre-check", "权限预检"),
    (
        "permission.elevated",
        "The process is elevated. Protected hardware data should be readable.",
        "进程已提权，受保护的硬件数据应可读取。",
    ),
    (
        "permission.standard",
        "The process is not elevated. SMART, low-level PCI and some sensors may be limited.",
        "进程未提权。SMART、底层 PCI 与部分传感器数据可能受限。",
    ),
    (
        "permission.items",
        "Items that may need Administrator / root:",
        "可能需要管理员 / root 的项目：",
    ),
    ("permission.dismiss", "Dismiss", "知道了"),
    (
        "loading.title",
        "Inspecting this machine",
        "正在检测本机硬件",
    ),
    (
        "loading.sub",
        "Collecting CPU, graphics, storage and sensors in parallel",
        "正在并行采集处理器、图形、存储与传感器信息",
    ),
    ("loading.modules", "Active modules", "采集模块"),
    (
        "loading.finalizing",
        "Finalizing snapshot...",
        "正在生成快照…",
    ),
    (
        "snapshot.empty",
        "No snapshots yet. Save the current machine to create one.",
        "尚无快照。保存当前机器信息以创建快照。",
    ),
    (
        "snapshot.save_current",
        "Save current snapshot",
        "保存当前快照",
    ),
    ("snapshot.label", "Label", "标签名称"),
    (
        "snapshot.tags_hint",
        "comma, separated, tags",
        "逗号分隔的标签",
    ),
    ("snapshot.saved", "Snapshot saved", "快照已保存"),
    ("snapshot.deleted", "Snapshot deleted", "快照已删除"),
    (
        "snapshot.delete_confirm",
        "Delete this snapshot? This cannot be undone.",
        "删除这个快照？此操作不可撤销。",
    ),
    (
        "snapshot.import",
        "Import .dvsnap / JSON",
        "导入 .dvsnap / JSON",
    ),
    ("snapshot.import_path", "Path to a snapshot", "快照文件路径"),
    ("snapshot.imported", "Snapshot imported", "快照已导入"),
    (
        "snapshot.drop_hint",
        "Drag a .dvsnap or JSON file here to import it",
        "将 .dvsnap 或 JSON 文件拖到此处以导入",
    ),
    (
        "snapshot.double_click",
        "Double-click a row to compare it with the current machine",
        "双击一行，与当前机器信息对比",
    ),
    ("snapshot.set_compare", "Set as baseline", "设为基准"),
    ("snapshot.baseline", "Baseline", "基准"),
    (
        "snapshot.none_selected",
        "Select a snapshot from the list first",
        "请先从列表中选择快照",
    ),
    ("snapshot.export", "Export snapshot", "导出快照"),
    ("snapshot.size", "Size", "大小"),
    ("snapshot.created", "Created", "创建于"),
    ("snapshot.count", "snapshots", "个快照"),
    ("snapshot.storage", "Snapshot folder", "快照目录"),
    (
        "compare.no_baseline",
        "Load a baseline snapshot to see field-level changes.",
        "加载基准快照以查看字段级变更。",
    ),
    (
        "compare.no_baseline_hint",
        "Pick a snapshot on the Snapshots page first.",
        "请先在快照页选择一个基线快照。",
    ),
    ("compare.filter", "Filter changed paths", "筛选变更路径"),
    ("compare.added_current", "Added in current", "当前新增"),
    (
        "compare.removed_current",
        "Removed since baseline",
        "相对基准删除",
    ),
    ("compare.changed", "Changed", "已变更"),
    ("compare.summary", "Summary", "摘要"),
    (
        "compare.copy_table",
        "Copy Markdown table",
        "复制 Markdown 表格",
    ),
    (
        "compare.no_changes",
        "No field changes detected",
        "未检测到字段变更",
    ),
    (
        "compare.no_matches",
        "No changes match the current filter",
        "当前筛选条件下没有匹配的变更",
    ),
    (
        "compare.no_matches_hint",
        "Clear the text filter or select another change kind.",
        "请清空文本筛选或选择其他变更类型。",
    ),
    ("export.title", "Export snapshot", "导出快照"),
    ("export.format", "Format", "格式"),
    ("export.path", "Destination", "目标文件"),
    ("export.generate", "Generate preview", "生成预览"),
    ("export.save", "Save file", "保存文件"),
    ("export.copy", "Copy to clipboard", "复制到剪贴板"),
    ("export.saved", "Export written", "导出已写入"),
    ("export.failed", "Export failed", "导出失败"),
    ("export.preview", "Preview", "预览"),
    (
        "export.markdown_table",
        "Copy Markdown table",
        "复制 Markdown 表格",
    ),
    ("export.txt", "Plain text", "纯文本"),
    ("export.md", "Markdown", "Markdown"),
    ("export.json", "JSON", "JSON"),
    ("export.html", "HTML report", "HTML 报告"),
    ("settings.appearance", "Appearance", "外观"),
    ("settings.language", "Language", "语言"),
    ("settings.units", "Unit system", "单位制"),
    ("settings.binary", "Binary (1024)", "二进制（1024）"),
    ("settings.decimal", "Decimal (1000)", "十进制（1000）"),
    ("settings.portable", "Portable mode", "便携模式"),
    (
        "settings.portable_hint",
        "Store configuration and snapshots next to the executable.",
        "将配置与快照保存在程序同级目录。",
    ),
    ("settings.storage", "Storage locations", "存储位置"),
    ("settings.config", "Configuration file", "配置文件"),
    ("settings.snapshots", "Snapshot directory", "快照目录"),
    ("settings.query", "Collection", "采集"),
    ("settings.timeout", "Default module timeout", "默认模块超时"),
    ("settings.filters", "Saved filters", "已保存筛选"),
    (
        "settings.favorites",
        "Favorite Vulkan extensions",
        "收藏的 Vulkan 扩展",
    ),
    ("settings.reset", "Reset settings", "重置设置"),
    ("settings.reset_done", "Settings reset", "设置已重置"),
    (
        "settings.theme_hint",
        "The theme applies immediately.",
        "主题会立即生效。",
    ),
    (
        "settings.font_missing",
        "No CJK font found; Chinese text may show as boxes",
        "未找到中文字体，中文可能显示为方块",
    ),
    (
        "settings.path_hint",
        "Portable mode changes where new files are written; existing files are not moved.",
        "便携模式只改变新文件的写入位置，不会移动已有文件。",
    ),
    ("dev.title", "Vulkan developer tools", "Vulkan 开发者工具"),
    ("dev.device", "Target device", "目标设备"),
    ("dev.language", "Snippet language", "代码语言"),
    ("dev.code", "Generated snippet", "生成的代码"),
    ("dev.extensions", "Extension reference", "扩展说明"),
    (
        "dev.no_device",
        "Select a Vulkan device to generate code.",
        "请选择 Vulkan 设备以生成代码。",
    ),
    ("dev.log", "Internal log", "内部日志"),
    ("dev.log_empty", "No log entries yet.", "暂无日志。"),
    ("dev.log_clear", "Clear log", "清空日志"),
    (
        "dev.extension_unknown",
        "Vendor or driver extension. Consult the Vulkan registry for its specification.",
        "厂商或驱动扩展。请查阅 Vulkan 注册表了解规范。",
    ),
    ("dev.favorite", "Favorite", "收藏"),
    (
        "dev.favorite_hint",
        "Favorites are persisted and shown first in extension lists.",
        "收藏会持久保存，并在扩展列表中优先显示。",
    ),
    ("dev.copy_code", "Copy code", "复制代码"),
    ("dev.copy_extensions", "Copy extension list", "复制扩展列表"),
    ("overview.quick", "Quick summary", "快速摘要"),
    ("health.title", "Health summary", "健康摘要"),
    (
        "health.ok",
        "No obvious hardware health issues detected",
        "未发现明显的硬件健康问题",
    ),
    (
        "health.ok_hint",
        "Checks cover SMART status, bad blocks, SSD wear, temperature limits and memory pressure. Missing sensors are skipped.",
        "检查范围包括 SMART 状态、坏块、SSD 磨损、温度阈值与内存压力；未报告的传感器会跳过。",
    ),
    ("health.ok_status", "OK", "正常"),
    ("health.critical", "Critical", "严重"),
    ("health.warning", "Warning", "警告"),
    (
        "health.storage_failed",
        "{}: SMART health reports failure. Back up data and inspect the drive.",
        "{}：SMART 健康状态为失败，请立即备份数据并检查硬盘。",
    ),
    (
        "health.storage_bad_blocks",
        "{}: {} bad blocks reported. Monitor the drive and keep backups current.",
        "{}：检测到 {} 个坏块，请持续观察并保持备份。",
    ),
    (
        "health.storage_wear",
        "{}: NVMe wear level reached {}%. Plan a backup and eventual replacement.",
        "{}：NVMe 磨损度已达 {}%，建议准备备份并考虑后续更换。",
    ),
    (
        "health.storage_temp",
        "{}: drive temperature is {} °C. Improve cooling or airflow.",
        "{}：硬盘温度为 {} °C，建议改善散热或风道。",
    ),
    (
        "health.sensor_critical",
        "{}: {} °C reached the sensor critical limit.",
        "{}：当前 {} °C，已达到传感器临界温度上限。",
    ),
    (
        "health.sensor_max",
        "{}: {} °C reached the sensor maximum threshold.",
        "{}：当前 {} °C，已达到传感器最大阈值。",
    ),
    (
        "health.sensor_high",
        "{}: {} °C is above the conservative warning threshold. Check cooling.",
        "{}：当前 {} °C，高于保守预警阈值，请检查散热。",
    ),
    (
        "health.memory_high",
        "Memory usage is {}%. Close unused programs or add more memory.",
        "内存占用已达 {}%，可关闭闲置程序或考虑增加内存。",
    ),
    (
        "overview.live_trends",
        "Live CPU & memory activity",
        "CPU 与内存实时趋势",
    ),
    (
        "overview.live_trends_hint",
        "One sample per second; the chart keeps the latest 120 seconds. Statistics cover the visible window only.",
        "每秒采样一次，图表保留最近 120 秒；统计范围仅限当前窗口。",
    ),
    (
        "overview.live_collecting",
        "Collecting live samples...",
        "正在采集实时样本…",
    ),
    ("overview.export_csv", "Export CSV", "导出 CSV"),
    (
        "overview.csv_saved",
        "Live trend exported",
        "实时趋势已导出",
    ),
    (
        "overview.csv_failed",
        "Could not export live trend",
        "无法导出实时趋势",
    ),
    ("overview.system", "Operating system", "操作系统"),
    ("overview.memory", "Memory", "内存"),
    ("overview.motherboard", "Motherboard & BIOS", "主板与 BIOS"),
    ("overview.bandwidth", "Memory bandwidth", "内存带宽"),
    ("overview.warnings", "Collection notes", "采集说明"),
    (
        "overview.collect_note",
        "Read-only collection: nothing on this system is modified.",
        "只读采集，不会修改系统设置。",
    ),
    (
        "overview.no_data",
        "No data collected for this section",
        "此部分尚未采集到数据",
    ),
    ("overview.storage_summary", "Storage devices", "存储设备"),
    ("overview.gpu_summary", "Graphics", "图形"),
    ("overview.failures", "Module failures", "模块失败"),
    ("warnings.none", "No warnings reported", "无警告"),
    ("warnings.module", "Module", "模块"),
    ("warnings.level", "Level", "级别"),
    ("warnings.message", "Message", "消息"),
    ("warnings.detail", "Detail", "详情"),
    (
        "toast.refreshed",
        "Hardware snapshot refreshed",
        "硬件快照已刷新",
    ),
    ("toast.query_failed", "Collection failed", "采集失败"),
    ("toast.snapshot_loaded", "Snapshot loaded", "快照已加载"),
    (
        "toast.invalid_snapshot",
        "The file is not a valid snapshot",
        "文件不是有效的快照",
    ),
    ("toast.config_saved", "Configuration saved", "配置已保存"),
    (
        "toast.portable_on",
        "Portable mode enabled",
        "便携模式已启用",
    ),
    (
        "toast.portable_off",
        "Portable mode disabled",
        "便携模式已禁用",
    ),
    ("toast.copied", "Copied", "已复制"),
    ("toast.no_data", "Nothing to copy yet", "暂无可复制内容"),
    ("table.copy_cell", "Copy this field", "复制该字段"),
    ("table.copy_row", "Copy the whole row", "复制整行"),
    ("status.ok", "OK", "正常"),
    ("status.warning", "Warning", "警告"),
    ("status.error", "Error", "错误"),
    ("status.unsupported", "Unsupported", "不支持"),
    ("status.unavailable", "Unavailable", "不可用"),
    // Aliases used by panel widgets. Kept here so every visible label resolves.
    ("app.available", "Available", "可用"),
    ("app.collecting", "Collecting", "正在采集"),
    ("checklist.items", "Capability items", "能力项"),
    ("common.adapters", "Adapters", "适配器"),
    ("common.apply", "Apply", "应用"),
    ("common.cancel", "Cancel", "取消"),
    ("common.clear", "Clear", "清除"),
    ("common.delete", "Delete", "删除"),
    ("common.detail", "Detail", "详情"),
    ("common.kind", "Kind", "类型"),
    ("common.label", "Label", "标签"),
    ("common.page", "Page", "页面"),
    ("common.protocol", "Protocol", "协议"),
    ("common.recommended_vram", "Recommended VRAM", "建议显存"),
    ("common.refresh", "Refresh", "刷新"),
    ("common.save", "Save", "保存"),
    ("common.sensors", "Sensors", "传感器"),
    ("common.shared_memory", "Shared memory", "共享内存"),
    ("common.snapshots", "Snapshots", "快照"),
    ("common.system_memory", "System memory", "系统内存"),
    ("common.threadgroup", "Threadgroup", "线程组"),
    ("common.vid_pid", "VID:PID", "厂商:设备"),
    ("common.swap", "Swap", "交换空间"),
    ("common.renderer", "Renderer", "渲染器"),
    ("common.limits", "Limits", "限制值"),
    (
        "directx.explain_title",
        "How to read this page",
        "如何看本页",
    ),
    (
        "overview.gpu_usage_missing_value",
        "No OS counter",
        "系统无计数器",
    ),
    (
        "overview.bandwidth_explain",
        "Memory bandwidth is a short copy benchmark run once at startup; a value stays empty when the probe did not finish or the host refused the allocation.",
        "内存带宽是启动时运行一次的短拷贝测试；探测未完成或系统拒绝大块内存分配时，数值会保持为空。",
    ),
    (
        "directx.runtime_unknown",
        "Windows did not report the DirectX runtime version, so this value stays empty instead of guessing.",
        "Windows 没有报告 DirectX 运行时版本，因此这里留空而不做猜测。",
    ),
    (
        "directx.d3d12_unknown",
        "The D3D12 feature probe did not run on this adapter, so support is unknown.",
        "该适配器上的 D3D12 特性探测未运行，因此无法判断是否支持。",
    ),
    (
        "opengl.no_extensions",
        "No extension matches the current filter.",
        "没有扩展匹配当前过滤条件。",
    ),
    ("vulkan.api_version", "API version", "API 版本"),
    ("vulkan.driver_version", "Driver version", "驱动版本"),
    ("vulkan.vid_pid", "VID:PID", "厂商:设备 ID"),
    ("vulkan.loader", "Loader", "加载器"),
    ("common.registry_id", "Registry ID", "注册表 ID"),
    ("common.vram", "VRAM", "显存"),
    ("common.warnings", "Warnings", "警告"),
    ("compare.all", "All", "全部"),
    ("compare.added", "Added", "新增"),
    ("compare.after", "After", "对比后"),
    ("compare.baseline", "Baseline", "基线"),
    ("compare.before", "Before", "对比前"),
    ("compare.change", "Change", "变化"),
    ("compare.field", "Field", "字段"),
    ("compare.identical", "No differences", "无差异"),
    ("compare.removed", "Removed", "移除"),
    ("dev.snippets", "Code snippets", "代码片段"),
    ("display.adapters", "Display adapters", "显示适配器"),
    ("display.position", "Position", "位置"),
    ("display.primary", "Primary", "主显示器"),
    ("display.primary_unknown", "Primary: unknown", "主屏：未知"),
    (
        "loading.reading",
        "Reading hardware information...",
        "正在读取硬件信息…",
    ),
    (
        "loading.hint",
        "This usually takes a few seconds",
        "通常需要几秒钟",
    ),
    (
        "loading.subtitle",
        "Reading hardware in parallel",
        "并行读取硬件信息",
    ),
    ("metal.unified", "Unified memory", "统一内存"),
    ("nav.export", "Export", "导出"),
    ("network.addresses", "Addresses", "地址"),
    ("network.mac", "MAC address", "MAC 地址"),
    ("network.received", "Received", "接收"),
    ("network.transmitted", "Transmitted", "发送"),
    ("openvx.runtime", "OpenVX runtime", "OpenVX 运行时"),
    (
        "permission.standard_hint",
        "Some hardware details need administrator rights",
        "部分硬件信息需要管理员权限",
    ),
    (
        "permission.item_storage",
        "storage: SMART / NVMe health",
        "存储：SMART / NVMe 健康状态",
    ),
    (
        "permission.item_pcie",
        "pcie: low-level PCI configuration",
        "PCIe：底层 PCI 配置空间",
    ),
    (
        "permission.item_sensors",
        "sensors: motherboard and fan telemetry",
        "传感器：主板与风扇遥测",
    ),
    (
        "permission.item_display",
        "display: full monitor capability data",
        "显示：完整显示器能力数据",
    ),
    ("sensors.fans", "Fans", "风扇"),
    ("sensors.temperature", "Temperature", "温度"),
    ("sensors.temperatures", "Temperatures", "温度"),
    ("sensors.voltages", "Voltages", "电压"),
    ("snapshot.choose", "Choose a snapshot", "选择快照"),
    ("snapshot.compare", "Compare", "对比"),
    ("snapshot.directory", "Snapshot directory", "快照目录"),
    ("snapshot.save", "Save snapshot", "保存快照"),
    ("snapshot.tags", "Tags", "标签"),
    ("storage.bad_blocks", "Bad blocks", "坏块"),
    ("storage.capacity", "Capacity", "容量"),
    ("storage.failing", "Failing", "故障"),
    ("storage.health", "Health", "健康状态"),
    ("storage.healthy", "Healthy", "健康"),
    ("storage.model", "Model", "型号"),
    ("storage.power_on", "Power-on hours", "通电时间"),
    ("storage.smart", "SMART", "SMART"),
    ("storage.type", "Type", "类型"),
    ("storage.used", "Used", "已用"),
    ("storage.written", "Total written", "总写入量"),
    ("language.system", "Follow system", "跟随系统"),
    ("language.english", "English", "English"),
    ("language.chinese", "简体中文", "简体中文"),
    ("theme.system", "Follow system", "跟随系统"),
    ("theme.dark", "Dark", "深色"),
    ("theme.light", "Light", "浅色"),
    ("settings.theme", "Theme", "主题"),
    (
        "settings.language_hint",
        "Follow system applies the OS language on next launch",
        "跟随系统会在下次启动时应用系统语言",
    ),
    ("settings.updates", "Updates", "更新"),
    ("app.saved", "Saved", "已保存"),
    ("nav.about", "About", "关于"),
    ("nav.updates", "Updates", "检查更新"),
    (
        "page.about.sub",
        "Application, build environment and legal information",
        "应用、构建环境与法律信息",
    ),
    (
        "page.updates.sub",
        "Compare the installed version with GitHub releases",
        "将当前版本与 GitHub 发布版本进行对比",
    ),
    (
        "update.auto",
        "Check for updates automatically on startup",
        "启动时自动检查更新",
    ),
    (
        "update.include_prerelease",
        "Include pre-releases",
        "包含预发布版本",
    ),
    (
        "update.hint",
        "Uses the public GitHub API; no account or telemetry is involved.",
        "使用公开的 GitHub API，不需要账号，也不会上传遥测数据。",
    ),
    ("update.open_updates", "Open update center", "打开更新中心"),
    ("update.current", "Current version", "当前版本"),
    ("update.check_now", "Check now", "立即检查"),
    (
        "update.idle",
        "No update check has run yet.",
        "尚未执行更新检查。",
    ),
    (
        "update.checking",
        "Checking GitHub releases…",
        "正在检查 GitHub 发布版本…",
    ),
    ("update.failed", "Update check failed", "更新检查失败"),
    (
        "update.failure_hint",
        "This is non-blocking. Check your network or try again later.",
        "此失败不会影响使用，请检查网络或稍后重试。",
    ),
    ("update.available", "Update available", "有可用更新"),
    ("update.up_to_date", "Up to date", "已是最新版本"),
    ("update.prerelease", "Pre-release", "预发布"),
    ("update.checked", "Checked", "检查时间"),
    ("update.latest", "Latest version", "最新版本"),
    ("update.tag", "Release tag", "发布标签"),
    ("update.name", "Release name", "发布名称"),
    ("update.published", "Published", "发布时间"),
    ("update.unknown", "Unknown", "未知"),
    ("update.open_release", "Open release page", "打开发布页面"),
    ("about.application", "Application", "应用信息"),
    ("about.author", "Author", "作者"),
    ("about.version", "Version", "版本"),
    ("about.license", "License", "许可协议"),
    ("about.github", "GitHub profile", "GitHub 主页"),
    ("about.repository", "Source repository", "源码仓库"),
    ("about.rust", "Rust build environment", "Rust 构建环境"),
    ("about.rustc", "Rust compiler", "Rust 编译器"),
    ("about.target", "Build target", "构建目标"),
    ("about.profile", "Build profile", "构建配置"),
    ("about.commit", "Git commit", "Git 提交"),
    ("about.built", "Build time", "构建时间"),
    ("about.runtime", "Runtime environment", "运行环境"),
    ("about.os", "Operating system", "操作系统"),
    ("about.arch", "Architecture", "架构"),
    ("about.family", "Platform family", "平台系列"),
    ("about.pointer_width", "Pointer width", "指针宽度"),
    ("about.legal", "Legal", "法律信息"),
    (
        "about.legal_hint",
        "Open-source hardware inspector, dual licensed under MIT OR Apache-2.0.",
        "开源硬件信息查看器，MIT OR Apache-2.0 双许可。",
    ),
    ("about.legal_statement", "Legal statement", "法律声明"),
    ("about.privacy", "Privacy statement", "隐私声明"),
    ("about.disclaimer", "Disclaimer", "免责声明"),
    ("about.contact", "Contact", "联系方式"),
    ("settings.font", "UI font", "界面字体"),
    (
        "settings.font_hint",
        "Point this at any .ttf or .ttc file to replace the bundled Inter interface font; leave it empty for the default. Chinese text still falls back to a system CJK font when the chosen font lacks those glyphs.",
        "填写任意 .ttf / .ttc 字体文件即可替换内置 Inter 界面字体；留空使用默认字体。所选字体不含中文字形时，中文仍会回退到系统中文字体。",
    ),
    (
        "settings.font_placeholder",
        "e.g. C:/Windows/Fonts/msyh.ttc",
        "例如 C:/Windows/Fonts/msyh.ttc",
    ),
    ("settings.font_apply", "Apply", "应用"),
    ("settings.font_reset", "Restore default", "恢复默认"),
    (
        "toast.font_loaded",
        "Custom font applied",
        "已应用自定义字体",
    ),
    (
        "toast.font_missing",
        "That font file could not be read; the previous font is still in use",
        "无法读取该字体文件，仍在使用上一个字体",
    ),
    (
        "toast.font_reset",
        "Default font restored",
        "已恢复默认字体",
    ),
    // ---- 1.5.0: 每个缺失值都说明原因，而不是只写“不适用” ----
    (
        "value.not_provided",
        "Not provided by this system",
        "系统未提供此指标",
    ),
    (
        "value.not_reported",
        "Not reported by the driver",
        "驱动未报告",
    ),
    (
        "value.not_supported_here",
        "Not supported on this platform",
        "此平台不支持",
    ),
    (
        "value.unavailable_help",
        "When a value cannot be read, the reason is shown next to it: not provided means the operating system has no such counter, not reported means the driver returned nothing, and not supported on this platform means this build cannot read it.",
        "数值读不到时，旁边会直接给出原因：“系统未提供”表示操作系统没有这项计数器，“驱动未报告”表示驱动没有返回数据，“此平台不支持”表示当前构建无法读取。",
    ),
    (
        "cpu.threads_detail",
        "{} logical threads · {} physical cores",
        "{} 个逻辑线程 · {} 个物理核心",
    ),
    (
        "cpu.load_windows_value",
        "No Windows counter",
        "Windows 无此计数器",
    ),
    (
        "cpu.load_windows_detail",
        "Unix-only metric",
        "Unix 专有指标",
    ),
    (
        "cpu.load_explain",
        "Load average counts how many processes were runnable (running or waiting for a CPU) on average over the last 1, 5 and 15 minutes. It is a Unix kernel statistic and Windows never maintains it, so this build shows live per-core usage and clock instead. On a 4-core CPU a value of 1.0 means the queue held one full core of work.",
        "平均负载表示最近 1、5、15 分钟内处于可运行状态（正在运行或等待 CPU）的进程平均数。它是 Unix 内核的统计量，Windows 从不维护该数据，因此这里改用实时每核心占用率和频率来展示。4 核 CPU 上数值 1.0 表示队列里始终有相当于一个完整核心的工作量。",
    ),
    (
        "cpu.metrics_explain",
        "Usage is sampled about every 200 ms. Frequency is the clock the driver reports right now and drops below the base clock when the CPU is idle. Each thread bar is that thread's share of one core.",
        "使用率约每 200 毫秒采样一次。频率是驱动当前报告的时钟，CPU 空闲时会低于基准频率。每个线程的横条表示它占满一个核心的比例。",
    ),
    ("cpu.summary", "Live summary", "实时摘要"),
    ("cpu.busiest", "Busiest core", "最忙核心"),
    ("cpu.average", "Average usage", "平均使用率"),
    ("cpu.frequency_now", "Current clock", "当前频率"),
    (
        "overview.gpu_usage_missing_detail",
        "Live GPU % comes from an OS counter, not from Vulkan",
        "实时 GPU 百分比来自系统计数器，并非 Vulkan 数值",
    ),
    (
        "overview.gpu_missing_explain",
        "The percentage is empty because this system exposes no GPU busy counter to the app. Windows publishes one only through the PDH GPU Engine performance counters, which this build does not read for integrated graphics. The adapter name and driver version below come from Vulkan and are correct.",
        "百分比为空是因为系统没有向应用暴露 GPU 占用计数器。Windows 只通过 PDH 的 GPU Engine 性能计数器发布该数据，当前版本不会为核显读取它。下方的适配器名称和驱动版本来自 Vulkan，是准确的。",
    ),
    (
        "overview.bandwidth_not_measured",
        "Not measured",
        "尚未测量",
    ),
    (
        "overview.why_missing",
        "Why a value is missing",
        "数值缺失的原因",
    ),
    (
        "sensors.temperatures_detail",
        "ACPI/WMI thermal zones and driver components",
        "ACPI/WMI 热区与驱动组件",
    ),
    (
        "sensors.fans_detail",
        "Needs a fan channel exposed to the OS",
        "需要操作系统暴露风扇通道",
    ),
    (
        "sensors.voltages_detail",
        "Needs a voltage rail exposed to the OS",
        "需要操作系统暴露电压通道",
    ),
    (
        "sensors.windows_limited",
        "Windows publishes temperatures through ACPI/WMI, but most laptops keep fan RPM and voltage rails inside the embedded controller, which only the vendor utility reads. A count of 0 means the channel is not exposed to user space, not that the fan or rail is missing.",
        "Windows 通过 ACPI/WMI 提供温度，但多数笔记本把风扇转速和电压轨放在嵌入式控制器（EC）里，只有厂商工具能读取。计数为 0 表示该通道没有暴露给用户态程序，并不代表风扇或电压轨不存在。",
    ),
    (
        "sensors.fan_empty",
        "No fan tachometer channel is exposed on this system. This is the normal case on most laptops and does not indicate a fault.",
        "此系统没有暴露风扇转速通道。多数笔记本都是如此，并不代表硬件故障。",
    ),
    (
        "sensors.voltage_empty",
        "No voltage rail is exposed on this system. Laptop rails usually sit behind the embedded controller.",
        "此系统没有暴露电压轨通道。笔记本的电压轨通常由嵌入式控制器管理。",
    ),
    (
        "sensors.limits_title",
        "What this page can read",
        "本页能读到什么",
    ),
    (
        "sensors.temp_none",
        "No temperature sensor was reported. On a virtual machine this is expected; on a laptop it usually means the ACPI thermal zone driver is not loaded.",
        "没有报告温度传感器。虚拟机中属正常现象；笔记本上通常表示 ACPI 热区驱动未加载。",
    ),
    ("sensors.critical", "Critical", "临界温度"),
    ("sensors.max", "Max", "最大"),
    ("sensors.reading", "Reading", "当前读数"),
    (
        "sensors.all_temperatures",
        "All temperature sensors",
        "全部温度传感器",
    ),
    ("sensors.fans_title", "Fan speed", "风扇转速"),
    ("sensors.voltages_title", "Voltage", "电压"),
    (
        "gpu.utilization_explain",
        "GPU busy percentage is not a Vulkan query. It comes from the operating system: Windows exposes it through the PDH GPU Engine performance counters, Linux through the driver sysfs counters. When the OS does not publish one, which is common for Intel integrated graphics, the percentage stays empty while adapter identity, driver version and VRAM below remain valid.",
        "GPU 占用率不是 Vulkan 查询项，而来自操作系统：Windows 通过 PDH 的 GPU Engine 性能计数器提供，Linux 通过驱动的 sysfs 计数器提供。操作系统没有发布该计数器时（Intel 核显很常见），百分比会留空，但下方的适配器标识、驱动版本和显存仍然有效。",
    ),
    (
        "gpu.runtime_source",
        "Source: OS GPU telemetry; Vulkan supplies identity and VRAM only",
        "来源：操作系统 GPU 遥测；Vulkan 只提供标识和显存",
    ),
    ("vulkan.adapter_detail", "Adapter details", "适配器详情"),
    (
        "vulkan.extensions_hint",
        "Type to filter; favourites are pinned first and the list scrolls inside this card so the page stays readable.",
        "输入以筛选；收藏项排在最前，列表在本卡片内滚动，页面不会被拉得很长。",
    ),
    (
        "vulkan.heap_explain",
        "Heaps are the memory pools the driver exposes. Device-local heaps live in VRAM; host-visible heaps live in system RAM. The VK_EXT_memory_budget badge shows whether a per-process budget can be queried.",
        "堆是驱动暴露的内存池。设备本地堆位于显存，主机可见堆位于系统内存。VK_EXT_memory_budget 徽标表示能否查询每进程预算。",
    ),
    ("vulkan.extension_count", "{} of {} shown", "显示 {} / {}"),
    ("vulkan.favorite_hint", "Pin", "收藏"),
    (
        "vulkan.no_extensions",
        "This driver reported no extensions",
        "驱动未报告任何扩展",
    ),
    (
        "directx.dxgi_detail",
        "Adapter enumeration layer",
        "适配器枚举层",
    ),
    (
        "directx.runtime_detail",
        "Installed runtime version",
        "已安装运行时版本",
    ),
    (
        "directx.adapters_detail",
        "Includes software adapters",
        "含软件适配器",
    ),
    (
        "directx.explain",
        "DXGI version is the newest DXGI interface this Windows build exposes (1.7 ships with recent Windows 11); it describes the runtime, not the GPU. Runtime version is the DirectX string recorded in the registry. Feature level is the highest Direct3D 11 capability tier the adapter supports. D3D12 records whether a Direct3D 12 device can actually be created on that adapter.",
        "DXGI 版本是当前 Windows 版本暴露的最新 DXGI 接口（1.7 随较新的 Windows 11 提供），描述的是运行时而非 GPU。运行时版本是注册表中记录的 DirectX 字符串。功能级别是适配器支持的最高 Direct3D 11 能力等级。D3D12 记录能否在该适配器上真正创建 Direct3D 12 设备。",
    ),
    ("directx.vendor", "Vendor", "厂商"),
    ("directx.luid", "LUID", "LUID"),
    ("directx.subsystem", "Subsystem ID", "子系统 ID"),
    ("directx.revision", "Revision", "修订号"),
    (
        "directx.software_note",
        "Software adapter (WARP): used only when no hardware adapter can render.",
        "软件适配器（WARP）：仅在没有硬件适配器可渲染时使用。",
    ),
    (
        "directx.no_adapters",
        "DXGI reported no display adapters",
        "DXGI 未报告任何显示适配器",
    ),
    (
        "directx.dxgi_unknown",
        "Windows did not report a DXGI version",
        "Windows 未报告 DXGI 版本",
    ),
    (
        "opengl.context_explain",
        "The version below is the context this app created through glow; it is the context the UI actually draws with and can be lower than the driver maximum. Renderer, vendor and limits are reported by the driver for that context.",
        "下面的版本是本应用通过 glow 创建的上下文，也就是界面实际绘制所用的上下文，可能低于驱动的最高支持版本。渲染器、厂商和限制均由驱动针对该上下文报告。",
    ),
    (
        "opengl.unavailable",
        "OpenGL identity is read from a live rendering context. The collector cannot create one on a worker thread, so this page fills in after the first frame is rendered.",
        "OpenGL 标识需要活动的渲染上下文。采集器无法在工作线程创建上下文，因此本页会在首帧渲染后填入数据。",
    ),
    (
        "opengl.limits_explain",
        "Limits are the values the current context guarantees through glGetIntegerv. Higher is better; texture size caps the largest single texture you can allocate.",
        "限制值是当前上下文通过 glGetIntegerv 保证的数值。数值越大越好；纹理尺寸决定单张纹理的最大边长。",
    ),
    (
        "opengl.extensions_hint",
        "Extensions are optional driver features. Type to filter; the list scrolls inside this card.",
        "扩展是驱动提供的可选特性。输入以筛选；列表在本卡片内滚动。",
    ),
    ("opengl.extension_count", "{} of {} shown", "显示 {} / {}"),
    ("opengl.no_limits", "No limits reported", "未报告限制值"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_fonts_drive_ui_and_numerals() {
        let (fonts, status) = build_fonts(None);
        assert_eq!(status, FontStatus::Default);
        assert_eq!(
            fonts.families[&egui::FontFamily::Proportional]
                .first()
                .map(String::as_str),
            Some(UI_FONT_NAME)
        );
        assert_eq!(
            fonts.families[&egui::FontFamily::Monospace]
                .first()
                .map(String::as_str),
            Some(MONO_FONT_NAME)
        );
        assert!(fonts.font_data.contains_key(UI_FONT_NAME));
        assert!(fonts.font_data.contains_key(MONO_FONT_NAME));
    }

    #[test]
    fn missing_custom_font_falls_back_to_bundled_ui() {
        let (fonts, status) = build_fonts(Some("/definitely/missing/device-viewer-font.ttf"));
        assert_eq!(status, FontStatus::CustomMissing);
        assert_eq!(
            fonts.families[&egui::FontFamily::Proportional]
                .first()
                .map(String::as_str),
            Some(UI_FONT_NAME)
        );
        assert!(!fonts.font_data.contains_key("device-viewer-custom"));
    }
}
