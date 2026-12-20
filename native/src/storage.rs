//! A read-only view of aggregate storage data. A scan only starts on an explicit click.
use super::*;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct History {
    stores: u64,
    nested: u64,
    found: u64,
    busy: u64,
    unknown: u64,
}

#[derive(Deserialize)]
struct DraftCount {
    text: u64,
    complete: u64,
}

#[derive(Deserialize)]
struct Report {
    sizes: BTreeMap<String, u64>,
    drafts: DraftCount,
    history: History,
    partial: bool,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Waiting,
    Failed,
    Ready(Report),
}

#[derive(Default)]
pub(in crate::app) struct Scan {
    ticket: u64,
    state: State,
}

impl Scan {
    pub(in crate::app) fn offline(&mut self) {
        self.state = State::Idle;
    }

    pub(in crate::app) fn finish(&mut self, ticket: u64, reply: crate::api::Reply) {
        if !matches!(self.state, State::Waiting) || ticket != self.ticket {
            return;
        }
        self.state = reply
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .map_or(State::Failed, State::Ready);
    }
}

fn amount(bytes: u64) -> String {
    let kib = bytes as f64 / 1024.;
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1_048_575 => format!("{kib:.1} KiB"),
        1_048_576..=1_073_741_823 => format!("{:.1} MiB", kib / 1024.),
        _ => format!("{:.1} GiB", kib / (1024. * 1024.)),
    }
}

impl Report {
    fn show(&self, ui: &mut Ui) {
        let mut rows: Vec<_> = [
            ("sessions", "会话记录"),
            ("workspaces", "工作区文件"),
            ("snapshots", "撤销与对比快照"),
            ("native-drafts", "本机草稿"),
            ("trace", "调用记录"),
            ("trash", "废纸篓"),
            ("workbench.sqlite3", "网页界面数据"),
            ("web.log", "服务日志"),
        ]
        .into_iter()
        .filter_map(|(key, name)| self.sizes.get(key).filter(|&&b| b > 0).map(|&b| (name, b)))
        .collect();
        rows.sort_by_key(|&(_, b)| std::cmp::Reverse(b));
        let total = rows.iter().fold(0_u64, |sum, (_, b)| sum.saturating_add(*b));
        let prefix = if self.partial {
            "部分统计，至少"
        } else {
            "已统计"
        };
        ui.strong(format!("{prefix} {}", amount(total)));
        if self.partial {
            note(ui, "部分目录不可读或已达到检查上限。");
        }
        let h = &self.history;
        if h.found > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} 个快照库的历史记录包含当前资料目录的路径。", h.found),
            );
        }
        if h.nested > 0 {
            ui.label("建议将 NOIC_HOME 放在项目外。移除旧快照会影响撤销和历史对比。");
        }
        if h.busy > 0 || h.unknown > 0 {
            note(
                ui,
                &format!("{} 个正在使用 · {} 个未能核对，可稍后重试。", h.busy, h.unknown),
            );
        }
        note(
            ui,
            &format!("{} 份文字草稿 · {} 份完整副本", self.drafts.text, self.drafts.complete),
        );
        ui.add_space(5.);
        for (name, bytes) in rows {
            ui.horizontal(|ui| {
                ui.add_sized([119., 22.], egui::Label::new(name).halign(Align::LEFT));
                let width = (ui.available_width() - 96.).max(24.);
                let (track, _) = ui.allocate_exact_size(vec2(width, 5.), egui::Sense::hover());
                let p = ripple::palette(ui);
                ui.painter().rect_filled(track, 2., p.border);
                let fraction = (bytes as f64 / total as f64) as f32;
                let fill = vec2((width * fraction).max(1.), track.height());
                ui.painter()
                    .rect_filled(egui::Rect::from_min_size(track.min, fill), 2., p.accent);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(amount(bytes));
                });
            });
        }
        ui.add_space(5.);
        note(
            ui,
            &format!("发现 {} 个快照库。仅核对本机提交和引用日志中的当前资料路径。", h.stores),
        );
    }
}

impl App {
    pub(super) fn storage_preferences(&mut self, ui: &mut Ui) {
        let status = &self.preferences.storage.state;
        let label = match status {
            State::Idle => "检查本机存储",
            State::Waiting => "正在检查…",
            State::Failed => "重试",
            State::Ready(_) => "重新检查",
        };
        let mut start = false;
        let mut drafts = false;
        ui.horizontal_wrapped(|ui| {
            let enabled = !self.disconnected && !matches!(status, State::Waiting);
            start = ui.add_enabled(enabled, Button::new(label)).clicked();
            if matches!(status, State::Waiting) {
                ui.spinner();
            }
            drafts = ui.button("管理草稿").clicked();
        });
        ui.add_space(6.);
        if self.disconnected {
            note(ui, "请先到「通用」重新连接本机服务。");
        } else {
            match status {
                State::Failed => note(ui, "暂时无法检查。请稍后重试，或在「通用」确认服务已更新。"),
                State::Idle | State::Waiting => {
                    ui.strong("本机文件与快照");
                    ui.label("统计会话、工作区和草稿等数据的大小，检查旧快照中是否出现过当前资料目录。");
                    note(ui, "只在本机检查，不会删除文件或调用模型。");
                }
                State::Ready(report) => report.show(ui),
            }
        }
        if drafts {
            self.preferences.show_drafts(ui.ctx());
        } else if start {
            let scan = &mut self.preferences.storage;
            scan.ticket = scan.ticket.wrapping_add(1);
            scan.state = State::Waiting;
            let ticket = scan.ticket;
            self.dispatch(Action::Storage(ticket));
        }
    }
}
