//! Snapshot comparison with added / removed / changed highlighting.

use egui::RichText;
use serde_json::Value;

use crate::device_query::HardwareSnapshot;
use crate::i18n::I18n;
use crate::state::AppState;
use crate::ui::theme;
use crate::ui::widgets;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangeKind {
    Added,
    Removed,
    Changed,
}

impl ChangeKind {
    fn label(self, i18n: I18n) -> &'static str {
        match self {
            Self::Added => i18n.t("compare.added"),
            Self::Removed => i18n.t("compare.removed"),
            Self::Changed => i18n.t("compare.changed"),
        }
    }

    fn color(self, t: theme::Theme) -> egui::Color32 {
        match self {
            Self::Added => t.ok,
            Self::Removed => t.err,
            Self::Changed => t.warn,
        }
    }

    fn badge(self) -> widgets::BadgeKind {
        match self {
            Self::Added => widgets::BadgeKind::Ok,
            Self::Removed => widgets::BadgeKind::Error,
            Self::Changed => widgets::BadgeKind::Warning,
        }
    }
}

struct DiffRow {
    path: String,
    kind: ChangeKind,
    before: String,
    after: String,
}

/// Memoized diff between the live snapshot and the chosen baseline.
///
/// Stored on AppState and validated by the revision counters, so repainting
/// the page (or switching only the kind/text filter) reuses the computed rows.
pub struct CompareCache {
    snapshot_revision: u64,
    compare_revision: u64,
    rows: Vec<DiffRow>,
}

/// Returns the diff rows for the given snapshot revisions, recomputing them
/// only when either revision differs from the cached pair.
fn cached_diff_rows<'a>(
    snapshot_revision: u64,
    compare_revision: u64,
    snapshot: &HardwareSnapshot,
    compare: &HardwareSnapshot,
    cache: &'a mut Option<CompareCache>,
) -> &'a [DiffRow] {
    let is_fresh = cache.as_ref().is_some_and(|cached| {
        cached.snapshot_revision == snapshot_revision && cached.compare_revision == compare_revision
    });
    if !is_fresh {
        let before = serde_json::to_value(compare).unwrap_or(Value::Null);
        let after = serde_json::to_value(snapshot).unwrap_or(Value::Null);
        let mut rows = Vec::new();
        diff_values("", &before, &after, &mut rows);
        *cache = Some(CompareCache {
            snapshot_revision,
            compare_revision,
            rows,
        });
    }
    cache
        .as_ref()
        .map(|cached| cached.rows.as_slice())
        .unwrap_or(&[])
}

/// Splits "a.b[2].c" into the leaf name and the remaining parent path.
fn split_path(path: &str) -> (&str, &str) {
    match path.rfind('.') {
        Some(index) => (&path[index + 1..], &path[..index]),
        None => (path, ""),
    }
}

pub fn show(ui: &mut egui::Ui, state: &mut AppState, i18n: I18n) {
    let t = theme::theme(ui);
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(i18n.t("compare.baseline"))
                    .size(theme::FONT_CAPTION)
                    .color(t.text_tertiary),
            );
            let baseline_name = state
                .compare_file
                .clone()
                .unwrap_or_else(|| state.compare_label.clone());
            ui.label(
                RichText::new(if baseline_name.is_empty() {
                    i18n.t("app.none").to_string()
                } else {
                    baseline_name
                })
                .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(widgets::secondary_button(i18n.t("snapshot.choose")))
                    .clicked()
                {
                    state.settings.page = crate::state::Page::Snapshots;
                }
            });
        });
    });

    if state.compare.is_none() {
        widgets::empty_state(
            ui,
            t,
            theme::Icon::Snapshot,
            i18n.t("compare.no_baseline"),
            i18n.t("compare.no_baseline_hint"),
            Some(i18n.t("snapshot.choose")),
        );
        return;
    }
    // Both snapshots are only serialized when one of the revisions moved.
    // Filter clicks, theme changes and ordinary repaints reuse the cached rows.
    let rows: &[DiffRow] = {
        let compare = state.compare.as_ref().expect("checked immediately above");
        cached_diff_rows(
            state.snapshot_revision,
            state.compare_revision,
            &state.snapshot,
            compare,
            &mut state.compare_cache,
        )
    };

    let added = rows.iter().filter(|r| r.kind == ChangeKind::Added).count();
    let removed = rows
        .iter()
        .filter(|r| r.kind == ChangeKind::Removed)
        .count();
    let changed = rows
        .iter()
        .filter(|r| r.kind == ChangeKind::Changed)
        .count();

    ui.add_space(theme::SPACE_4);
    ui.horizontal(|ui| {
        for kind in [
            None,
            Some(ChangeKind::Added),
            Some(ChangeKind::Removed),
            Some(ChangeKind::Changed),
        ] {
            let (label, count) = match kind {
                None => (i18n.t("compare.all"), rows.len()),
                Some(kind) => (
                    kind.label(i18n),
                    match kind {
                        ChangeKind::Added => added,
                        ChangeKind::Removed => removed,
                        ChangeKind::Changed => changed,
                    },
                ),
            };
            let selected = match kind {
                None => {
                    !state.ui.compare_show_added
                        && !state.ui.compare_show_removed
                        && !state.ui.compare_show_changed
                }
                Some(ChangeKind::Added) => state.ui.compare_show_added,
                Some(ChangeKind::Removed) => state.ui.compare_show_removed,
                Some(ChangeKind::Changed) => state.ui.compare_show_changed,
            };
            if ui
                .selectable_label(selected, format!("{label} {count}"))
                .clicked()
            {
                let (a, r, c) = match kind {
                    None => (false, false, false),
                    Some(ChangeKind::Added) => (true, false, false),
                    Some(ChangeKind::Removed) => (false, true, false),
                    Some(ChangeKind::Changed) => (false, false, true),
                };
                state.ui.compare_show_added = a;
                state.ui.compare_show_removed = r;
                state.ui.compare_show_changed = c;
            }
        }
        ui.add_space(theme::SPACE_3);
        widgets::filter_input(ui, i18n, &mut state.ui.compare_filter);
    });

    let filter = state.ui.compare_filter.to_lowercase();
    let no_kind_filter = !state.ui.compare_show_added
        && !state.ui.compare_show_removed
        && !state.ui.compare_show_changed;
    // Filter into a view instead of mutating the cached rows so the same
    // diff can be shown again as soon as the filter is cleared.
    let visible: Vec<&DiffRow> = rows
        .iter()
        .filter(|row| {
            let kind_ok = match row.kind {
                ChangeKind::Added => no_kind_filter || state.ui.compare_show_added,
                ChangeKind::Removed => no_kind_filter || state.ui.compare_show_removed,
                ChangeKind::Changed => no_kind_filter || state.ui.compare_show_changed,
            };
            kind_ok && (filter.is_empty() || row.path.to_lowercase().contains(&filter))
        })
        .collect();

    ui.add_space(theme::SPACE_4);
    if visible.is_empty() {
        // An active kind/text filter can hide every row even though the two
        // snapshots differ; do not claim they are identical in that case.
        let (icon, title, hint) = if rows.is_empty() {
            (
                theme::Icon::Check,
                i18n.t("compare.identical"),
                i18n.t("compare.no_changes"),
            )
        } else {
            (
                theme::Icon::Search,
                i18n.t("compare.no_matches"),
                i18n.t("compare.no_matches_hint"),
            )
        };
        widgets::empty_state(ui, t, icon, title, hint, None);
        return;
    }

    // 与其它面板共用同一张表：整行 hover、左侧变更色条、单击复制、右键复制字段/整行。
    // 表头吸顶由 data_table 在滚动区顶部按需重绘实现，页面保持全站单层滚动。
    let table_rows: Vec<widgets::Row> = visible
        .iter()
        .map(|row| {
            let (leaf, parent) = split_path(&row.path);
            let mut table_row = widgets::Row::new(vec![
                widgets::Cell::Secondary {
                    primary: leaf.to_string(),
                    secondary: parent.to_string(),
                },
                widgets::Cell::Badge(row.kind.label(i18n).to_string(), row.kind.badge()),
                widgets::Cell::Text(row.before.clone()),
                widgets::Cell::Text(row.after.clone()),
            ]);
            table_row.copy = format!("{}\t{}\t{}", row.path, row.before, row.after);
            table_row.with_tint(row.kind.color(t))
        })
        .collect();
    let table = widgets::data_table(
        ui,
        i18n,
        "compare-table",
        &[
            i18n.t("compare.field"),
            i18n.t("compare.change"),
            i18n.t("compare.before"),
            i18n.t("compare.after"),
        ],
        &[2.6, 0.9, 2.0, 2.0],
        &table_rows,
        true,
    );
    if table.clicked_row.is_some() {
        state.ui.notify(i18n.t("toast.copied"));
    }
}

fn diff_values(path: &str, before: &Value, after: &Value, rows: &mut Vec<DiffRow>) {
    match (before, after) {
        (Value::Object(left), Value::Object(right)) => {
            for (key, value) in left {
                let child = object_child_path(path, key);
                match right.get(key) {
                    Some(other) => diff_values(&child, value, other, rows),
                    None => rows.push(DiffRow {
                        path: child,
                        kind: ChangeKind::Removed,
                        before: compact(value),
                        after: String::new(),
                    }),
                }
            }
            for (key, value) in right {
                if !left.contains_key(key) {
                    rows.push(DiffRow {
                        path: object_child_path(path, key),
                        kind: ChangeKind::Added,
                        before: String::new(),
                        after: compact(value),
                    });
                }
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            let length = left.len().max(right.len());
            for index in 0..length {
                let child = format!("{path}[{index}]");
                match (left.get(index), right.get(index)) {
                    (Some(value), Some(other)) => diff_values(&child, value, other, rows),
                    (Some(value), None) => rows.push(DiffRow {
                        path: child,
                        kind: ChangeKind::Removed,
                        before: compact(value),
                        after: String::new(),
                    }),
                    (None, Some(value)) => rows.push(DiffRow {
                        path: child,
                        kind: ChangeKind::Added,
                        before: String::new(),
                        after: compact(value),
                    }),
                    (None, None) => {}
                }
            }
        }
        _ if before != after => rows.push(DiffRow {
            path: path.to_string(),
            kind: ChangeKind::Changed,
            before: compact(before),
            after: compact(after),
        }),
        _ => {}
    }
}

fn object_child_path(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn compact(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Array(items) => {
            if items.len() > 4 {
                format!("[{} items]", items.len())
            } else {
                serde_json::to_string(items).unwrap_or_default()
            }
        }
        Value::Object(map) => {
            if map.len() > 3 {
                format!("{{{} fields}}", map.len())
            } else {
                serde_json::to_string(map).unwrap_or_default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_level_fields_have_no_leading_dot() {
        let before = serde_json::json!({"cpu": {"cores": 8}, "old": 1});
        let after = serde_json::json!({"cpu": {"cores": 12}, "new": 2});
        let mut rows = Vec::new();
        diff_values("", &before, &after, &mut rows);
        let paths: Vec<_> = rows.iter().map(|row| row.path.as_str()).collect();
        assert!(paths.contains(&"cpu.cores"), "paths: {paths:?}");
        assert!(paths.contains(&"old"), "paths: {paths:?}");
        assert!(paths.contains(&"new"), "paths: {paths:?}");
        assert!(paths.iter().all(|path| !path.starts_with('.')));
    }

    fn row<'a>(rows: &'a [DiffRow], path: &str) -> &'a DiffRow {
        rows.iter()
            .find(|row| row.path == path)
            .unwrap_or_else(|| panic!("missing diff row {path}"))
    }

    #[test]
    fn comparison_cache_is_reused_until_a_revision_moves() {
        let baseline = HardwareSnapshot {
            elapsed_ms: 1,
            ..HardwareSnapshot::default()
        };
        let mut current = HardwareSnapshot {
            elapsed_ms: 2,
            ..HardwareSnapshot::default()
        };
        let mut cache = None;

        let rows = cached_diff_rows(1, 1, &current, &baseline, &mut cache);
        let elapsed = row(rows, "elapsed_ms");
        assert_eq!(elapsed.kind, ChangeKind::Changed);
        assert_eq!(
            (elapsed.before.as_str(), elapsed.after.as_str()),
            ("1", "2")
        );

        // A repaint with the same revisions must reuse the cached rows.
        current.elapsed_ms = 7;
        let cached = cached_diff_rows(1, 1, &current, &baseline, &mut cache);
        assert_eq!(row(cached, "elapsed_ms").after, "2");

        // A new live sample bumps the snapshot revision: recompute once.
        let refreshed = cached_diff_rows(2, 1, &current, &baseline, &mut cache);
        assert_eq!(row(refreshed, "elapsed_ms").after, "7");

        // Loading another baseline bumps the comparison revision as well.
        let other_baseline = HardwareSnapshot {
            elapsed_ms: 5,
            ..HardwareSnapshot::default()
        };
        let rebound = cached_diff_rows(2, 2, &current, &other_baseline, &mut cache);
        let elapsed = row(rebound, "elapsed_ms");
        assert_eq!(
            (elapsed.before.as_str(), elapsed.after.as_str()),
            ("5", "7")
        );
    }
}
