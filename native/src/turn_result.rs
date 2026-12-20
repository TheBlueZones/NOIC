//! Evidence from one turn only. A missing end checkpoint must never fall back to the live working tree.
use super::*;

fn checkpoint(value: &Value) -> Option<&str> {
    let id = value.as_str()?;
    ((7..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        .then_some(id)
}

pub(super) fn show(ui: &mut Ui, chat: &Conversation, index: usize, bridge: &mut Bridge, workbench: &mut Workbench) {
    let turn = &chat.turns[index];
    if index + 1 == chat.turns.len() && !turn.finished && chat.busy() {
        return;
    }
    let files = rows(&turn.changes["files"]);
    let p = ripple::palette(ui);
    if !files.is_empty() {
        let delta = |key: &str| {
            files
                .iter()
                .filter_map(|f| f[key].as_u64())
                .fold(0, u64::saturating_add)
        };
        let partial = if files.len() >= 200 { "至少 " } else { "" };
        let label = format!(
            "本轮修改 {partial}{} 个文件   +{}  −{}",
            files.len(),
            delta("added"),
            delta("deleted")
        );
        let pair = checkpoint(&turn.changes["commit"]).zip(checkpoint(&turn.changes["to"]));
        if let Some((start, end)) = pair {
            let open = Button::new(RichText::new(label).color(p.soft).size(13.)).frame_when_inactive(false);
            if ui.add(open).on_hover_text("查看本轮文件列表和差异").clicked() {
                workbench.show_turn(index + 1, start, end, bridge);
            }
        } else {
            ui.weak(format!("{label}　快照不完整"));
        }
    }
    let mut ran = false;
    for (i, item) in chat.messages[turn.start..chat.end(index)].iter().enumerate() {
        let Message::Tools(group) = item else { continue };
        for (j, (run, log)) in group.checks().enumerate() {
            ran = true;
            let tone = if run.failed {
                ui.visuals().error_fg_color
            } else if run.skipped {
                ripple::rgb(if ui.visuals().dark_mode { 0xe2b776 } else { 0x93541b })
            } else {
                p.soft
            };
            let id = ui.id().with(("test-output", i, j));
            let mut open = ui.data(|d| d.get_temp(id)).unwrap_or(false);
            let title = RichText::new(format!("测试　{}", run.label)).size(13.).color(tone);
            let icon = ripple::icon(ui, if open { "down" } else { "right" }, p.muted, 12.);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Button::image_and_text(icon, title).frame_when_inactive(false))
                    .on_hover_text("查看测试命令和输出")
                    .clicked()
                {
                    open = !open;
                    ui.data_mut(|d| d.insert_temp(id, open));
                }
                if let Some((key, warning)) = &run.snapshot {
                    if !warning.is_empty() {
                        ui.label(RichText::new(*warning).size(12.).color(ui.visuals().warn_fg_color));
                    }
                    let compare = Button::new(RichText::new("核对当前文件").size(12.).color(p.accent));
                    if ui
                        .add(compare.frame_when_inactive(false))
                        .on_hover_text("对比测试开始时与现在的文件，不执行命令")
                        .clicked()
                    {
                        workbench.show_check(index + 1, key, bridge);
                    }
                }
            });
            if open {
                Frame::new()
                    .fill(p.code)
                    .inner_margin(11)
                    .corner_radius(9)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // The centered column starts with zero height. Size the log from the window so a
                        // short summary fits without scrolling, then shrink to the content when it is smaller.
                        let limit = (ui.ctx().content_rect().height() * 0.4).clamp(110., 220.);
                        ScrollArea::vertical()
                            .max_height(limit)
                            .min_scrolled_height(limit)
                            .auto_shrink([false, true])
                            .id_salt(id.with("log"))
                            .show(ui, |ui| {
                                ui.horizontal_top(|ui| {
                                    if tool(ui, "copy", "复制测试命令") {
                                        ui.ctx().copy_text(run.command.clone());
                                    }
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&run.command).monospace().size(12.5).color(p.muted),
                                        )
                                        .wrap(),
                                    );
                                });
                                if run.snapshot.is_none() {
                                    ui.small("没有此命令的文件快照，仅显示历史输出");
                                }
                                if log.is_empty() {
                                    ui.weak("没有可用的命令输出");
                                } else {
                                    ui.add(
                                        egui::Label::new(RichText::new(log).monospace().size(12.5))
                                            .wrap()
                                            .selectable(true),
                                    );
                                }
                            });
                    });
            }
        }
    }
    if !ran && !files.is_empty() {
        ui.small("未检测到测试命令");
    }
}
