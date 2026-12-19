//! A display-only digest of adjacent tool events. Never summarize arbitrary command output as instructions.
use crate::chat::text;
use crate::checks::Check;
use crate::ripple;
use eframe::egui::{self, RichText, Ui};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Running,
    Done,
    Failed,
    Unconfirmed,
}

struct Step {
    title: String,
    output: String,
    streams: bool,
    status: String,
    outcome: Outcome,
    check: Option<Check>,
}

#[derive(Default)]
pub struct Activity {
    steps: Vec<Step>,
    summary: std::cell::OnceCell<String>,
}

fn short(title: &str) -> String {
    let line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = line.trim_end_matches(['。', '，', '；', '！']).chars();
    let mut head = chars.by_ref().take(44).collect::<String>();
    if chars.next().is_some() {
        head.push('…');
    }
    head
}

impl Activity {
    pub fn start(&mut self, event: &Value) -> Option<&str> {
        let description = text(&event["args"]["description"]).trim();
        let title = if description.is_empty() {
            match text(&event["name"]) {
                "bash" => "执行命令",
                "view_image" => "查看图片",
                "apply_patch" => "应用补丁",
                "" => "调用工具",
                name => name,
            }
        } else {
            description
        };
        self.steps.push(Step {
            title: title.to_owned(),
            output: String::new(),
            streams: event["name"] == "bash",
            status: String::new(),
            outcome: Outcome::Running,
            check: if event["name"] == "bash" {
                Check::start(text(&event["args"]["command"]))
            } else {
                None
            },
        });
        if event["type"] == "tool" && event["running"] != true {
            self.finish(event);
        } else {
            self.summary.take();
            self.preview(text(&event["output"]));
        }
        self.running().then(|| self.steps.last().unwrap().title.as_str())
    }

    pub fn running(&self) -> bool {
        self.steps.last().is_some_and(|step| step.outcome == Outcome::Running)
    }

    pub fn preview(&mut self, delta: &str) {
        const LIMIT: usize = 16 * 1024;
        let Some(step) = self.steps.last_mut() else { return };
        if !step.streams || step.outcome != Outcome::Running || delta.is_empty() {
            return;
        }
        step.output.push_str(delta);
        if step.output.len() > LIMIT {
            let mut first = step.output.len() - LIMIT;
            while !step.output.is_char_boundary(first) {
                first += 1;
            }
            step.output.drain(..first);
        }
    }

    pub fn finish(&mut self, event: &Value) {
        let Some(step) = self.steps.last_mut() else { return };
        if matches!(text(&event["type"]), "tool" | "tool_end") {
            step.output = text(&event["output"]).into();
        }
        step.status = text(&event["status"]).into();
        step.outcome = if event["done"] == false
            || matches!(step.status.as_str(), "no result" | "stopped")
            || !matches!(text(&event["type"]), "tool" | "tool_end")
        {
            Outcome::Unconfirmed
        } else if event["ok"] == false {
            Outcome::Failed
        } else if event["ok"] == true || event["done"] == true {
            Outcome::Done
        } else {
            Outcome::Unconfirmed
        };
        if let Some(run) = &mut step.check {
            run.finish(
                &step.output,
                match step.outcome {
                    Outcome::Done => Some(true),
                    Outcome::Failed => Some(false),
                    _ => None,
                },
            );
        }
        self.summary.take();
    }

    pub fn checks(&self) -> impl Iterator<Item = (&Check, &str)> {
        self.steps
            .iter()
            .filter_map(|s| Some((s.check.as_ref()?, s.output.as_str())))
    }

    pub fn bind_checks(&mut self, call: &mut u64, records: &std::collections::HashMap<u64, &Value>) {
        for step in &mut self.steps {
            *call += 1;
            if matches!(step.outcome, Outcome::Done | Outcome::Failed)
                && let Some(check) = step.check.as_mut()
                && let Some(record) = records.get(call)
            {
                check.bind(record);
            }
        }
    }

    // Keep a bounded paragraph even when replaying a long investigation. Highlight an intermediate
    // change when present; a successful command is not evidence that the task itself is solved.
    fn summary(&self) -> &str {
        // Replaying many past calls should only build the paragraph once, not after every event.
        self.summary.get_or_init(|| self.summarize())
    }

    fn summarize(&self) -> String {
        let mut done = Vec::new();
        let mut failed = Vec::new();
        let mut missing = Vec::new();
        let mut pending = None;
        for step in &self.steps {
            match step.outcome {
                Outcome::Done => {
                    if done.last() != Some(&step.title.as_str()) {
                        done.push(step.title.as_str());
                    }
                }
                Outcome::Failed => failed.push(step),
                Outcome::Unconfirmed => missing.push(step),
                Outcome::Running => pending = Some(step),
            }
        }
        let mut summary = match done.as_slice() {
            [] => String::new(),
            [one] => format!("已执行「{}」。", short(one)),
            [first, last] => format!("先{}，再{}。", short(first), short(last)),
            [first, second, last] => format!("先{}，随后{}，再{}。", short(first), short(second), short(last)),
            [first, second, third, last] => format!(
                "先{}，再{}、{}，随后{}。",
                short(first),
                short(second),
                short(third),
                short(last)
            ),
            [first, middle @ .., last] => {
                let mut highlights = middle
                    .iter()
                    .rev()
                    .filter(|title| {
                        [
                            "修改",
                            "写入",
                            "新增",
                            "创建",
                            "删除",
                            "移除",
                            "提交",
                            "推送",
                            "更新",
                            "应用补丁",
                        ]
                        .iter()
                        .any(|word| title.starts_with(word))
                    })
                    .take(2)
                    .map(|title| short(title))
                    .collect::<Vec<_>>();
                if highlights.is_empty() {
                    highlights.push(short(middle[middle.len() / 2]));
                }
                highlights.reverse();
                format!(
                    "先{}，期间执行了「{}」等操作，随后{}。",
                    short(first),
                    highlights.join("」、「"),
                    short(last)
                )
            }
        };
        if let Some(step) = failed.last() {
            let status = if step.status.is_empty() {
                String::new()
            } else {
                format!("（{}）", short(&step.status))
            };
            if failed.len() == 1 {
                summary.push_str(&format!("「{}」失败{status}。", short(&step.title)));
            } else {
                summary.push_str(&format!(
                    "有 {} 次失败，最近一次是「{}」{status}。",
                    failed.len(),
                    short(&step.title)
                ));
            }
        }
        if let Some(step) = missing.last() {
            let count = if missing.len() > 1 {
                format!("等 {} 次操作", missing.len())
            } else {
                String::new()
            };
            summary.push_str(&format!("「{}」{count}未收到结果。", short(&step.title)));
        }
        if let Some(step) = pending {
            summary.push_str(&format!("正在{}。", short(&step.title)));
        }
        summary
    }

    pub fn show(&self, ui: &mut Ui) -> (egui::Rect, f32) {
        let p = ripple::palette(ui);
        let id = ui.id().with("activity");
        let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default();
        let header_end = ui
            .horizontal(|ui| {
                ui.label(RichText::new("Harness").size(13.).color(p.muted).strong());
                ui.weak(format!("{} 次操作", self.steps.len()));
                let toggle = if open { "收起详情" } else { "查看详情" };
                if ui
                    .add(egui::Button::new(RichText::new(toggle).size(12.).color(p.accent)).frame(false))
                    .clicked()
                {
                    open = !open;
                    ui.data_mut(|d| d.insert_temp(id, open));
                }
                ui.cursor().left()
            })
            .inner;
        let paragraph = ui
            .add(
                egui::Label::new(RichText::new(self.summary()).size(14.).color(p.ink))
                    .selectable(true)
                    .wrap(),
            )
            .rect;
        if open {
            egui::Frame::new()
                .fill(p.code)
                .corner_radius(10)
                .inner_margin(12)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("tool-results")
                        .auto_shrink([false, true])
                        .min_scrolled_height(150.)
                        .max_height(240.)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for (i, step) in self.steps.iter().enumerate() {
                                let (state, color) = match step.outcome {
                                    Outcome::Done => ("已执行", p.muted),
                                    Outcome::Failed => ("失败", ui.visuals().error_fg_color),
                                    Outcome::Unconfirmed => ("无结果", p.muted),
                                    Outcome::Running => ("执行中", p.accent),
                                };
                                ui.colored_label(
                                    color,
                                    format!("{} · {state}  {}  {}", i + 1, step.title, step.status),
                                );
                                if !step.output.is_empty() {
                                    ui.add(
                                        egui::Label::new(RichText::new(&step.output).monospace().size(12.)).wrap(),
                                    );
                                }
                            }
                        });
                });
        }
        (paragraph, header_end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compact_history_keeps_a_change_current_step_and_failure_without_dumping_output() {
        let mut group = Activity::default();
        for title in [
            "检查工作区",
            "更新会话索引",
            "检查会话",
            "检查会话",
            "读取配置",
            "核对分组",
        ] {
            group.start(&json!({"type":"tool","args":{"description":title},"ok":true,"output":"raw log"}));
        }
        group.start(&json!({"type":"tool","args":{"description":"测试连接"}, "done":true,
                            "ok":false,"status":"exit 1 · 0.1s","output":"raw log"}));
        group.start(&json!({"type":"tool_start","args":{"description":"查看\n服务状态"}}));
        let summary = group.summary();
        for phrase in [
            "检查工作区",
            "更新会话索引",
            "核对分组",
            "测试连接",
            "exit 1",
            "正在查看 服务状态",
        ] {
            assert!(summary.contains(phrase), "{summary}");
        }
        assert!(!summary.contains('\n') && !summary.contains("raw log"));
        assert_eq!(group.steps.len(), 8);
        assert_eq!(group.steps[6].output, "raw log");
    }

    #[test]
    fn long_digest_marks_omissions_and_keeps_intervening_writes_in_order() {
        let mut group = Activity::default();
        for description in [
            "查看项目",
            "确认分支",
            "写入测试",
            "读取依赖",
            "删除临时文件",
            "复查配置",
            "运行回归",
        ] {
            group.start(&json!({"type":"tool", "ok":true, "args":{"description":description}}));
        }
        let before = group.summary();
        assert!(before.find("写入测试").unwrap() < before.find("删除临时文件").unwrap());
        assert!(before.contains("查看项目") && before.contains("运行回归") && before.contains("等"));
        group.start(&json!({"type":"tool_start", "args":{"description":"检查输出"}}));
        assert!(group.summary().ends_with("正在检查输出。"));
        group.finish(&json!({"type":"tool_end", "ok":true}));
        assert!(!group.summary().contains("正在"));
    }

    #[test]
    fn opening_mid_command_recovers_the_preview_and_keeps_tailing_across_a_correction() {
        use crate::chat::{Conversation, Message};
        let mut chat = Conversation::default();
        chat.restore(&json!({"state":{"busy":true},"history":[
            {"type":"user","text":"核对报表"},
            {"type":"tool","name":"bash","args":{"description":"核对合计"},
                "done":false,"running":true,"output":"第一行\n"},
            {"type":"user","queued":true,"text":"再看下第二列"}
        ]}));
        assert_eq!(chat.activity, "核对合计");
        chat.apply(&json!({"type":"tool_output","delta":"第二行\n"}));
        let Message::Tools(group) = &chat.messages[1] else {
            panic!()
        };
        assert!(group.running());
        assert_eq!(group.steps[0].output, "第一行\n第二行\n");
        chat.apply(&json!({"type":"tool_end","ok":true,"output":"完整结果"}));
        let Message::Tools(group) = &chat.messages[1] else {
            panic!()
        };
        assert!(!group.running());
        assert_eq!(group.steps[0].output, "完整结果");
        assert!(chat.activity.is_empty());
        assert!(matches!(chat.messages.last(), Some(Message::User(_))));
    }

    #[test]
    fn interrupted_preview_preserves_only_a_bounded_utf8_tail_and_confirms_nothing() {
        let mut group = Activity::default();
        group.start(&json!({"type":"tool_start","name":"bash","args":{"command":"cargo test"}}));
        group.preview(&"日志".repeat(10000));
        group.preview(" last output");
        group.finish(&json!({"type":"interrupt"}));
        group.preview(" late");
        let step = group.steps.last().unwrap();
        assert!(step.output.len() <= 16384 && step.output.ends_with("志 last output"));
        assert!(!group.running() && group.summary().contains("未收到结果"));
        group.start(&json!({"type":"tool_start","name":"apply_patch"}));
        group.preview("late");
        assert!(group.steps.last().unwrap().output.is_empty());
    }

    #[test]
    fn a_stopped_or_missing_result_is_never_called_successful() {
        let mut group = Activity::default();
        group.start(&json!({"type":"tool","name":"bash","done":false,"ok":false,"status":"stopped"}));
        group.start(&json!({"type":"tool_start","name":"view_image"}));
        assert!(group.summary().contains("正在查看图片"));
        group.finish(&json!({"type":"idle"}));
        assert!(!group.running());
        assert!(group.summary().contains("未收到结果"));
        assert!(!group.summary().contains("已执行") && !group.summary().contains("失败"));
    }
}
