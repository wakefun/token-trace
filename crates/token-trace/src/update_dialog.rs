use cpui::{IconName, Ui};

use crate::components::{StatusCapsuleExt, TokenUiExt};
use crate::state::TokenTraceApp;
use crate::theme::TokenPalette;
use crate::updater::UpdateUiState;

/// Renders the user-confirmed software update progress, `SHA-512` verification, and restart
/// modal dialog (`ui.dialog("auto-update")`).
pub fn render_update_dialog(ui: &mut Ui<'_>, app: &mut TokenTraceApp, palette: &TokenPalette) {
    let update_state = app.update_state.clone();
    let available_release = update_state.available_release().cloned();
    let running_version = app.updater.config().running_version.clone();
    let will_fallback_install = available_release
        .as_ref()
        .is_some_and(|_| app.updater.will_use_desktop_install_fallback());

    let mut start_download = false;
    let mut retry_check = false;
    let mut close_dialog = false;

    ui.dialog("auto-update").title("软件更新").children(|ui| {
        ui.column().w(456).gap(12).children(|ui| {
            if let Some(ref rel) = available_release {
                // Version comparison & target package orbital summary card
                ui.telemetry_surface(palette)
                    .prism_bar()
                    .elevated()
                    .px(14.0)
                    .py(12.0)
                    .gap(6.0)
                    .rounded(9.0)
                    .children(|ui| {
                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .gap(8)
                            .children(|ui| {
                                ui.text(format!("v{running_version} → v{}", rel.version))
                                    .text_size(15.0)
                                    .font_semibold()
                                    .text_color(palette.text_primary)
                                    .tabular_nums(true);
                                ui.status_capsule(format!("v{}", rel.version), palette.accent)
                                    .with_dot()
                                    .mono(true)
                                    .compact(true);
                            });

                        ui.text(format!(
                            "平台包: {} · 来源: {}",
                            rel.package_name,
                            rel.source.label_zh()
                        ))
                        .text_size(11.5)
                        .mono()
                        .muted();
                    });

                if will_fallback_install {
                    ui.telemetry_surface(palette)
                        .px(12.0)
                        .py(10.0)
                        .rounded(8.0)
                        .bg(palette.accent.alpha(0.08))
                        .border_color(palette.accent.alpha(0.28))
                        .children(|ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.icon(IconName::Info)
                                    .size(15)
                                    .text_color(palette.accent);
                                ui.text("当前运行于临时缓存（如 npx）或只读目录，更新将自动安装至本机应用程序目录并创建桌面入口后重启。")
                                    .text_size(11.5)
                                    .text_color(palette.text_secondary);
                            });
                        });
                } else {
                    ui.text("更新包下载完成后将先在内存中完成 SHA-512 完整性校验，再原子替换并自动重启应用。")
                        .text_size(11.5)
                        .muted();
                }
            }

            match &update_state {
                UpdateUiState::Available(_) => {
                    ui.telemetry_surface(palette)
                        .sunken()
                        .px(12.0)
                        .py(10.0)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.icon(IconName::ShieldCheck)
                                    .size(15)
                                    .text_color(palette.success);
                                ui.text("点击下方确认按钮后才会开始下载更新包（不会在后台静默下载）。")
                                    .text_size(12.0)
                                    .text_color(palette.text_secondary);
                            });
                        });

                    ui.row().w_fill().pt(4).gap(8).justify_end().children(|ui| {
                        if ui.button("稍后").outline().small().clicked() {
                            close_dialog = true;
                        }
                        if ui
                            .button("下载并重启更新")
                            .primary()
                            .small()
                            .icon(IconName::Download)
                            .clicked()
                        {
                            start_download = true;
                        }
                    });
                }
                UpdateUiState::Downloading {
                    downloaded_bytes,
                    total_bytes,
                    ..
                } => {
                    let fraction = total_bytes
                        .filter(|&total| total > 0)
                        .map(|total| (*downloaded_bytes as f64 / total as f64).clamp(0.0, 1.0));
                    let progress_text = match (total_bytes, fraction) {
                        (Some(total), Some(frac)) => format!(
                            "已下载 {} / {} ({:.0}%)",
                            format_megabytes(*downloaded_bytes),
                            format_megabytes(*total),
                            frac * 100.0
                        ),
                        _ => format!("已下载 {}", format_megabytes(*downloaded_bytes)),
                    };

                    ui.telemetry_surface(palette)
                        .elevated()
                        .accent_bar(palette.prism_cyan)
                        .px(12.0)
                        .py(10.0)
                        .gap(8.0)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.row()
                                .w_fill()
                                .justify_between()
                                .items_center()
                                .gap(8)
                                .children(|ui| {
                                    ui.status_capsule("正在下载更新包", palette.prism_cyan)
                                        .with_dot()
                                        .compact(true);
                                    ui.text(&progress_text)
                                        .text_size(12.0)
                                        .font_medium()
                                        .text_color(palette.text_primary)
                                        .tabular_nums(true);
                                });
                            ui.progress(fraction).w_fill();
                        });

                    ui.row().w_fill().pt(4).justify_end().children(|ui| {
                        ui.button("正在下载更新…")
                            .primary()
                            .small()
                            .disabled(true);
                    });
                }
                UpdateUiState::VerifyingAndApplying { .. } => {
                    ui.telemetry_surface(palette)
                        .elevated()
                        .accent_bar(palette.prism_violet)
                        .px(12.0)
                        .py(10.0)
                        .gap(8.0)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                if ui.theme().motion > 0.0 {
                                    ui.spinner().size(16);
                                }
                                ui.status_capsule("SHA-512 校验", palette.prism_violet)
                                    .with_dot()
                                    .compact(true);
                                ui.text("正在校验 SHA-512 完整性并替换应用文件…")
                                    .text_size(12.0)
                                    .font_medium()
                                    .text_color(palette.text_primary);
                            });
                            ui.progress(1.0).w_fill();
                        });
                }
                UpdateUiState::Restarting { target, .. } => {
                    ui.telemetry_surface(palette)
                        .accent_bar(palette.success)
                        .px(12.0)
                        .py(10.0)
                        .gap(6.0)
                        .rounded(8.0)
                        .bg(palette.success.alpha(0.09))
                        .border_color(palette.success.alpha(0.32))
                        .children(|ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.status_capsule("校验通过", palette.success)
                                    .with_dot()
                                    .compact(true);
                                ui.icon(IconName::ShieldCheck)
                                    .size(16)
                                    .text_color(palette.success);
                            });
                            ui.text(format!(
                                "更新校验通过并已启动新版本（{}），当前进程即将退出…",
                                target.path().display()
                            ))
                            .text_size(12.0)
                            .text_color(palette.text_primary);
                        });
                }
                UpdateUiState::Failed { release, message } => {
                    ui.telemetry_surface(palette)
                        .accent_bar(palette.danger)
                        .px(12.0)
                        .py(10.0)
                        .gap(6.0)
                        .rounded(8.0)
                        .bg(palette.danger.alpha(0.09))
                        .border_color(palette.danger.alpha(0.35))
                        .children(|ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.status_capsule("完整性或传输异常", palette.danger)
                                    .with_dot()
                                    .compact(true);
                                ui.text("更新失败")
                                    .text_size(12.5)
                                    .font_semibold()
                                    .text_color(palette.danger);
                            });
                            ui.text(message)
                                .text_size(11.5)
                                .text_color(palette.text_primary);
                        });

                    ui.row().w_fill().pt(4).gap(8).justify_end().children(|ui| {
                        if ui.button("关闭").outline().small().clicked() {
                            close_dialog = true;
                        }
                        if ui
                            .button("重试")
                            .primary()
                            .small()
                            .icon(IconName::Refresh)
                            .clicked()
                        {
                            if release.is_some() {
                                start_download = true;
                            } else {
                                retry_check = true;
                            }
                        }
                    });
                }
                UpdateUiState::Checking => {
                    ui.telemetry_surface(palette)
                        .elevated()
                        .px(12.0)
                        .py(10.0)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                if ui.theme().motion > 0.0 {
                                    ui.spinner().size(16);
                                }
                                ui.status_capsule("检查中", palette.accent)
                                    .with_dot()
                                    .compact(true);
                                ui.text("正在检查新版本…")
                                    .text_size(12.5)
                                    .text_color(palette.text_primary);
                            });
                        });
                }
                UpdateUiState::Idle | UpdateUiState::UpToDate => {
                    ui.telemetry_surface(palette)
                        .elevated()
                        .px(12.0)
                        .py(10.0)
                        .rounded(8.0)
                        .children(|ui| {
                            ui.row().w_fill().gap(8).items_center().children(|ui| {
                                ui.status_capsule("已是最新", palette.success)
                                    .with_dot()
                                    .compact(true);
                                ui.text(format!("当前已是最新版本 v{running_version}。"))
                                    .text_size(12.5)
                                    .text_color(palette.text_secondary);
                            });
                        });
                    ui.row().w_fill().pt(4).justify_end().children(|ui| {
                        if ui.button("关闭").outline().small().clicked() {
                            close_dialog = true;
                        }
                    });
                }
            }
        });
    });

    if start_download {
        app.trigger_confirmed_update_download();
    } else if retry_check {
        app.trigger_manual_update_check();
    }
    if close_dialog {
        ui.close_dialog("auto-update");
    }
}

fn format_megabytes(bytes: u64) -> String {
    format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
}
