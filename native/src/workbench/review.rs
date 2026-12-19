//! Inspect the user's changes against the saved version. Only an explicit action on the
//! final preview returns a new draft; writing still goes through the normal revision check.
use super::{
    Reply,
    editor::FileFormat,
    merge::{Proposal, Side, comparison},
    reader::Reader,
};
use eframe::egui::{self, Key, Modifiers, Ui};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Changes,
    Base,
    Draft,
    Disk,
    Conflicts,
    Preview,
}

pub(super) enum Decision {
    Back,
    Retry,
    Apply,
}

pub(super) struct Version {
    pub text: String,
    pub revision: String,
    pub format: FileFormat,
}

impl Version {
    fn read(path: &str, result: Reply) -> Result<Self, String> {
        let data = result?;
        if data["path"] != path {
            return Err("文件路径已变化，未采用返回的内容".into());
        }
        let revision = data["revision"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("未收到文件版本")?;
        Ok(Self {
            text: data["text"].as_str().ok_or("缺少完整文件内容")?.into(),
            revision: revision.into(),
            format: FileFormat::read(&data),
        })
    }
}

enum Disk {
    New,
    Checking,
    Same,
    Failed(String),
    Changed(Version, Option<Proposal>),
}

pub(super) struct Review {
    base: String,
    revision: Option<String>,
    draft: String,
    language: String,
    disk: Disk,
    tab: Tab,
    reader: Reader,
    index: usize,
    original: bool,
    full: bool,
}

fn diff(before: &str, after: &str) -> Reader {
    let message = match comparison(before, after) {
        None => "文件较长，请切换到全文分别查找和复制。",
        Some(s) if s.is_empty() => "文字内容相同",
        Some(s) => return Reader::new("review", s, "diff"),
    };
    Reader::new("review", message.into(), "")
}

impl Review {
    pub fn new(path: &str, base: &str, revision: Option<String>, draft: String) -> Self {
        let reader = diff(base, &draft);
        let language = Path::new(path).extension().and_then(|s| s.to_str()).unwrap_or("");
        Self {
            base: base.to_owned(),
            disk: if revision.is_some() { Disk::Checking } else { Disk::New },
            revision,
            draft,
            language: language.into(),
            tab: Tab::Changes,
            reader,
            index: 0,
            original: false,
            full: false,
        }
    }

    pub fn received(&mut self, path: &str, reply: Reply) {
        if !matches!(self.disk, Disk::Checking) {
            return;
        }
        self.disk = match Version::read(path, reply) {
            Ok(version) if Some(&version.revision) == self.revision.as_ref() => Disk::Same,
            Ok(version) => {
                let proposal = Proposal::build(&self.base, &self.draft, &version.text);
                Disk::Changed(version, proposal)
            }
            Err(e) => Disk::Failed(e),
        };
        // A slow check must not pull the user out of an original or draft they already opened.
        if let Disk::Changed(_, Some(plan)) = &self.disk
            && self.tab == Tab::Changes
            && !self.reader.searching()
        {
            self.select(if plan.conflicts.is_empty() {
                Tab::Preview
            } else {
                Tab::Conflicts
            });
        }
    }

    pub fn applied(&self, revision: Option<&str>, body: &str) -> Option<(Version, String)> {
        if self.tab != Tab::Preview || revision != self.revision.as_deref() || body != self.draft {
            return None;
        }
        let Disk::Changed(version, Some(plan)) = &self.disk else {
            return None;
        };
        let base = Version {
            text: version.text.clone(),
            revision: version.revision.clone(),
            format: version.format,
        };
        Some((base, plan.result()?))
    }

    pub fn keys(&mut self, ctx: &egui::Context) -> bool {
        self.reader.keys(ctx);
        ctx.input_mut(|input| {
            input.consume_key(Modifiers::COMMAND, Key::S);
            input.consume_key(Modifiers::NONE, Key::Escape)
        })
    }

    fn select(&mut self, tab: Tab) {
        let code = |text: &str| Reader::new("review", text.into(), &self.language);
        self.reader = match (tab, &self.disk) {
            (Tab::Changes, _) => diff(&self.base, &self.draft),
            (Tab::Base, _) => code(&self.base),
            (Tab::Draft, _) => code(&self.draft),
            (Tab::Disk, Disk::Changed(file, _)) => code(&file.text),
            (Tab::Conflicts, Disk::Changed(_, Some(plan))) => {
                let Some(c) = plan.conflicts.get(self.index) else {
                    return;
                };
                if self.original {
                    code(&c.old)
                } else {
                    diff(&c.disk, &c.draft)
                }
            }
            (Tab::Preview, Disk::Changed(file, Some(plan))) => {
                let Some(result) = plan.result() else {
                    return;
                };
                if self.full {
                    code(&result)
                } else {
                    diff(&file.text, &result)
                }
            }
            _ => return,
        };
        self.tab = tab;
    }

    fn choices(&mut self, ui: &mut Ui) {
        let Disk::Changed(_, Some(plan)) = &mut self.disk else {
            return;
        };
        let n = plan.conflicts.len();
        let c = &mut plan.conflicts[self.index];
        let mut repaint = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("第 {} 行", c.line));
            if n > 1 {
                ui.label(format!("{} / {n}", self.index + 1));
                let back = ui.button("前一段").clicked();
                if ui.button("后一段").clicked() || back {
                    self.index = (self.index + if back { n - 1 } else { 1 }) % n;
                    self.original = false;
                    repaint = true;
                }
            }
            for (which, label) in [(Side::Draft, "保留草稿"), (Side::Disk, "采用磁盘")] {
                if ui.selectable_label(c.choice == Some(which), label).clicked() {
                    c.choice = Some(which);
                }
            }
            if ui.toggle_value(&mut self.original, "原文片段").changed() {
                repaint = true;
            }
        });
        if repaint {
            self.select(Tab::Conflicts);
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Decision> {
        let mut decision = None;
        let mut switch = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("继续编辑").clicked() {
                decision = Some(Decision::Back);
            }
            let mut option = |tab, name: &str| {
                if ui.selectable_label(self.tab == tab, name).clicked() {
                    switch = Some(tab);
                }
            };
            option(Tab::Changes, "我的改动");
            option(Tab::Base, "原文");
            option(Tab::Draft, "草稿");
            if let Disk::Changed(_, plan) = &self.disk {
                option(Tab::Disk, "磁盘");
                if let Some(plan) = plan {
                    if !plan.conflicts.is_empty() {
                        option(Tab::Conflicts, "冲突");
                    }
                    if plan.conflicts.iter().all(|c| c.choice.is_some()) {
                        option(Tab::Preview, "合并预览");
                    }
                }
            }
        });
        if let Some(tab) = switch {
            self.select(tab);
        }
        if self.tab == Tab::Conflicts {
            self.choices(ui);
        }
        let mut toggle = false;
        ui.horizontal_wrapped(|ui| {
            match &self.disk {
                Disk::New => ui.weak("新文件 · 尚未保存"),
                Disk::Checking => {
                    ui.spinner();
                    ui.weak("正在核对磁盘版本…")
                }
                Disk::Same => ui.weak("磁盘版本未变"),
                Disk::Failed(e) => {
                    if ui.button("重新核对").clicked() {
                        decision = Some(Decision::Retry);
                    }
                    ui.add(egui::Label::new("读取失败，已保留草稿").truncate())
                        .on_hover_text(e)
                }
                Disk::Changed(_, None) => ui.weak("磁盘已有改动 · 文件过长，请切换全文核对"),
                Disk::Changed(_, Some(plan)) if self.tab == Tab::Conflicts => {
                    let open = plan.conflicts.iter().filter(|c| c.choice.is_none()).count();
                    let hint = if open == 0 {
                        "可查看合并预览".into()
                    } else {
                        format!("还需选择 {open} 处")
                    };
                    if self.original {
                        ui.weak(format!("原文 · {hint}"))
                    } else {
                        ui.weak(format!("− 磁盘  ＋ 草稿 · {hint}"))
                    }
                }
                Disk::Changed(_, Some(_)) if self.tab == Tab::Preview => {
                    if ui.button("应用到草稿").clicked() {
                        decision = Some(Decision::Apply);
                    }
                    toggle = ui.toggle_value(&mut self.full, "合并全文").changed();
                    ui.weak(if self.full {
                        "仍需手动保存"
                    } else {
                        "相对磁盘 · 仍需保存"
                    })
                }
                Disk::Changed(..) => ui.weak("磁盘已有改动"),
            };
            self.reader.tools(ui);
        });
        if toggle {
            self.select(Tab::Preview);
        }
        self.reader.show(ui);
        decision
    }
}
