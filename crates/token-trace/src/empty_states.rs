use cpui::{IconName, Ui};
use token_trace_core::TimeRangePreset;
use token_trace_engine::IndexPhase;

use crate::state::TokenTraceApp;
use crate::theme::TokenPalette;

/// Renders one of the 4 contextual empty/loading states when the workspace has no rows to show.
/// Returns `true` if an empty/loading state was rendered (caller should skip normal tab content).
pub fn render_empty_or_loading_if_needed(
    ui: &mut Ui<'_>,
    app: &mut TokenTraceApp,
    palette: &TokenPalette,
) -> bool {
    // State 1: Initial background indexing in progress
    if app.is_initial_indexing() {
        let progress = app.indexing_progress.unwrap();
        let phase_text = match progress.phase {
            IndexPhase::Discovering => "正在扫描本地 AI Harness 存储目录...",
            IndexPhase::HydratingCache => "正在加载本地增量索引缓存...",
            IndexPhase::Parsing => "正在并行解析本地会话日志 (零侵入只读)...",
            IndexPhase::Finalizing => "正在去重并计算缓存命中率与吞吐量统计...",
            IndexPhase::Ready => "索引完成",
        };
        let fraction = if progress.total_sources > 0 {
            (progress.processed_sources as f64 / progress.total_sources as f64).clamp(0.0, 1.0)
        } else {
            0.15
        };

        ui.column().fill().center().p(32).gap(14).children(|ui| {
            ui.column()
                .w(440)
                .p(24)
                .gap(14)
                .bg(palette.surface)
                .border(1, palette.border)
                .rounded(12)
                .items_center()
                .children(|ui| {
                    ui.spinner().size(28);
                    ui.text("正在索引本地遥测数据")
                        .text_size(16.0)
                        .font_semibold()
                        .text_color(palette.text_primary);
                    ui.text(phase_text).text_sm().muted();

                    ui.progress(fraction).w_fill();

                    let counter = if progress.total_sources > 0 {
                        format!(
                            "已处理 {} / {} 个源文件（缓存命中 {} · 新解析 {}）",
                            progress.processed_sources,
                            progress.total_sources,
                            progress.cached_sources,
                            progress.parsed_sources
                        )
                    } else {
                        "正在发现本地 SQLite 与 Protobuf 会话源...".to_string()
                    };
                    ui.text(counter).text_size(11.5).muted().tabular_nums(true);
                });
        });
        return true;
    }

    // State 2: Active Harness not detected & zero records indexed
    if app.snapshot.requests.is_empty() && !app.snapshot.has_detected_harness() {
        let mut open_settings = false;
        let mut trigger_rescan = false;

        ui.empty("未检测到 Google Antigravity 本地数据")
            .icon(IconName::FolderOpen)
            .description(
                "未在默认路径（~/.gemini/antigravity、~/.gemini/antigravity-cli）找到可读会话记录。您可以手动配置自定义扫描目录，Token Trace 全程严格只读。",
            )
            .children(|ui| {
                if ui
                    .button("配置自定义扫描目录")
                    .primary()
                    .icon(IconName::Settings)
                    .clicked()
                {
                    open_settings = true;
                }
                if ui
                    .button("重新扫描")
                    .outline()
                    .icon(IconName::Refresh)
                    .clicked()
                {
                    trigger_rescan = true;
                }
            });

        if open_settings {
            ui.open_dialog("settings");
        }
        if trigger_rescan {
            app.trigger_refresh();
        }
        return true;
    }

    // If rows are visible, render normal tab content
    if !app.view.filtered_indices.is_empty() {
        return false;
    }

    // State 3: Zero requests in selected time range, while historical matching records exist
    if app.view.has_records_outside_time_range {
        let range_label = if let Some(slice) = &app.filter.time_slice {
            format!("时间切片 {}", slice.label)
        } else {
            app.filter.time_range.label_zh().to_string()
        };
        let mut switch_to: Option<TimeRangePreset> = None;
        let mut clear_slice = false;
        let has_slice = app.filter.time_slice.is_some();

        ui.empty(format!("当前时间范围（{range_label}）暂无请求记录"))
            .icon(IconName::Calendar)
            .description("本地历史库中存在符合条件的遥测记录，可一键扩展时间窗口立即查看。")
            .children(|ui| {
                if has_slice
                    && ui
                        .button("清除时间切片")
                        .primary()
                        .icon(IconName::Close)
                        .clicked()
                {
                    clear_slice = true;
                }
                if ui
                    .button("切换至近 30 天")
                    .when(!has_slice, |b| b.primary())
                    .when(has_slice, |b| b.outline())
                    .clicked()
                {
                    switch_to = Some(TimeRangePreset::Last30d);
                }
                if ui.button("切换至全部时间").outline().clicked() {
                    switch_to = Some(TimeRangePreset::All);
                }
            });

        if clear_slice {
            app.filter.time_slice = None;
            app.rebuild_view_slice();
        } else if let Some(preset) = switch_to {
            app.filter.time_slice = None;
            app.filter.time_range = preset;
            app.rebuild_view_slice();
        }
        return true;
    }

    // State 4: Zero matches for active filters/search (or detected harness has 0 parsed requests)
    if !app.snapshot.requests.is_empty() {
        let mut reset_all = false;
        ui.empty("当前筛选条件无匹配请求")
            .icon(IconName::Filter)
            .description("尝试移除部分模型、项目、范围或关键词约束，或一键重置所有筛选条件。")
            .children(|ui| {
                if ui
                    .button("重置全部筛选")
                    .primary()
                    .icon(IconName::RotateCcw)
                    .clicked()
                {
                    reset_all = true;
                }
            });
        if reset_all {
            app.filter.reset_non_time_filters();
            app.rebuild_view_slice();
            if app.view.filtered_indices.is_empty() && app.view.has_records_outside_time_range {
                app.filter.time_range = TimeRangePreset::All;
                app.rebuild_view_slice();
            }
        }
        return true;
    }

    // Fallback when harness root exists on disk but contains 0 recorded LLM generations yet
    let mut open_settings = false;
    let mut trigger_rescan = false;
    ui.empty("已检测到数据目录，但尚未记录到 LLM 请求")
        .icon(IconName::Database)
        .description("开始一次 AI 会话后 Token Trace 将在 2 秒内自动捕获，或添加其他存储路径。")
        .children(|ui| {
            if ui
                .button("重新扫描")
                .primary()
                .icon(IconName::Refresh)
                .clicked()
            {
                trigger_rescan = true;
            }
            if ui.button("配置自定义扫描目录").outline().clicked() {
                open_settings = true;
            }
        });
    if open_settings {
        ui.open_dialog("settings");
    }
    if trigger_rescan {
        app.trigger_refresh();
    }
    true
}
