//! A local, opt-in example of the two comparisons in the shipping demo. No session, file or model access.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Step {
    Reproduce,
    Fix,
    Edit,
    Compare,
    Retest,
}

pub(super) struct Example {
    step: Step,
    fee: u8,
}

impl Default for Example {
    fn default() -> Self {
        Self {
            step: Step::Reproduce,
            fee: 6,
        }
    }
}

const ORDERS: [(u8, u8); 3] = [(99, 8), (100, 0), (101, 0)];

impl Example {
    fn charge(&self, subtotal: u8) -> u8 {
        // Historical results continue to show the last verified version until the user recalculates.
        if subtotal > 100 || (subtotal == 100 && self.step != Step::Reproduce) {
            0
        } else if self.step == Step::Retest {
            self.fee
        } else {
            8
        }
    }

    fn description(&self) -> String {
        match self.step {
            Step::Reproduce => "满 100 元包邮，刚好 100 元却收了 8 元。".into(),
            Step::Fix => "把 > 改成 >=，刚好 100 元也包邮了。".into(),
            Step::Edit => "测试通过后，再改一次普通订单的运费。".into(),
            Step::Compare if self.fee == 8 => "本次核对未发现文件差异。".into(),
            Step::Compare => "运费改了，刚修好的包邮条件还在。".into(),
            Step::Retest if self.fee < 8 => format!("99 元的订单少收了 {} 元。", 8 - self.fee),
            Step::Retest if self.fee > 8 => format!("99 元的订单多收了 {} 元。", self.fee - 8),
            Step::Retest => "运费仍是 8 元，三笔订单都符合预期。".into(),
        }
    }

    fn file(&self, ui: &mut Ui) {
        let p = ripple::palette(ui);
        Frame::new()
            .fill(p.code)
            .corner_radius(9)
            .stroke(Stroke::new(1_f32, p.border))
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let title = match self.step {
                    Step::Reproduce => "原始文件",
                    Step::Fix => "本轮修改",
                    Step::Compare => "测试时 → 当前",
                    _ => "当前文件",
                };
                ui.label(
                    RichText::new(format!("shipping.py　·　{title}"))
                        .size(12.5)
                        .color(p.muted),
                );
                ui.add_space(4.);
                let mut line = |text: &str| {
                    let color = match text.as_bytes().first() {
                        Some(b'-') => ui.visuals().error_fg_color,
                        Some(b'+') => ripple::rgb(if ui.visuals().dark_mode { 0x78dba9 } else { 0x13704b }),
                        _ => p.soft,
                    };
                    let size = if ui.available_width() < 280. { 11. } else { 13.5 };
                    ui.add(egui::Label::new(RichText::new(text).monospace().size(size).color(color)).wrap());
                };
                line("  def shipping(subtotal):");
                if self.step == Step::Fix {
                    line("-     if subtotal > 100:");
                    line("+     if subtotal >= 100:");
                } else if self.step == Step::Reproduce {
                    line("      if subtotal > 100:");
                } else {
                    line("      if subtotal >= 100:");
                }
                line("          return 0");
                if self.step == Step::Compare && self.fee != 8 {
                    line("-     return 8");
                    line(&format!("+     return {}", self.fee));
                } else {
                    let fee = if matches!(self.step, Step::Reproduce | Step::Fix) {
                        8
                    } else {
                        self.fee
                    };
                    line(&format!("      return {fee}"));
                }
            });
    }

    fn results(&self, ui: &mut Ui) {
        let p = ripple::palette(ui);
        let old = matches!(self.step, Step::Edit | Step::Compare);
        let passed = ORDERS
            .iter()
            .filter(|&&(amount, expected)| self.charge(amount) == expected)
            .count();
        let note = if old { "上次测试" } else { "示例测试" };
        let counts = if passed == ORDERS.len() {
            format!("{note}　{passed} 通过")
        } else {
            format!("{note}　{passed} 通过 · {} 失败", ORDERS.len() - passed)
        };
        ui.strong(counts);
        if old {
            let detail = match self.step {
                Step::Edit => "上次测试使用的是 8 元运费。点击「核对当前文件」，看看现在的代码有什么变化。",
                Step::Compare if self.fee == 8 => "核对只比较快照覆盖的文件。环境变化也可能影响测试结果。",
                _ => "「本轮修改」保留了包邮条件的修正。「核对当前文件」只对比测试开始时与现在的文件。",
            };
            ui.label(RichText::new(detail).color(p.muted).size(13.));
            return;
        }
        ui.columns(4, |cells| {
            for (cell, name) in cells.iter_mut().zip(["订单金额", "应收运费", "实收运费", "结果"]) {
                cell.label(RichText::new(name).size(12.).color(p.muted));
            }
        });
        ui.separator();
        for (amount, expected) in ORDERS {
            let actual = self.charge(amount);
            let pass = expected == actual;
            let tone = if pass { p.soft } else { ui.visuals().error_fg_color };
            ui.columns(4, |cells| {
                for (cell, value) in cells.iter_mut().zip([amount, expected, actual]) {
                    cell.label(RichText::new(format!("{value} 元")).color(tone).size(13.));
                }
                cells[3].label(RichText::new(if pass { "通过" } else { "失败" }).size(13.).color(tone));
            });
        }
    }

    fn show(&mut self, ctx: &Context) -> bool {
        use Step::*;
        let (number, back, label, next) = match self.step {
            Reproduce => (1, None, "修正条件", Some(Fix)),
            Fix => (2, Some(Reproduce), "模拟后续改价", Some(Edit)),
            Edit => (3, Some(Fix), "核对当前文件", Some(Compare)),
            Compare => (4, Some(Edit), "重新计算", Some(Retest)),
            Retest => (5, Some(Edit), "完成", None),
        };
        let mut done = false;
        let close = ripple::dialog(ctx, "check", "测试核对 · 离线示例", 536., |ui| {
            let height = (ctx.content_rect().height() - 174.).clamp(72., 356.);
            ScrollArea::vertical()
                .id_salt(("shipping", self.step))
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(crate::typography::strong(
                        ui,
                        RichText::new(self.description()).size(16.),
                    ));
                    ui.add_space(6.);
                    if self.step == Edit {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("普通运费");
                            for price in [6, 8, 10] {
                                if ui.selectable_label(self.fee == price, format!("{price} 元")).clicked() {
                                    self.fee = price;
                                }
                            }
                        });
                        ui.add_space(5.);
                    }
                    self.file(ui);
                    ui.add_space(9.);
                    self.results(ui);
                });
            ui.separator();
            ui.horizontal(|ui| {
                ui.weak(format!("{number} / 5"));
                if let Some(previous) = back {
                    let title = if self.step == Retest {
                        "换个价格"
                    } else {
                        "上一步"
                    };
                    if ui.button(title).clicked() {
                        self.step = previous;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ripple::primary(ui, label, true) {
                        if let Some(step) = next {
                            self.step = step;
                        } else {
                            done = true;
                        }
                    }
                });
            });
            ui.small("仅在本机演算，不运行命令、不读取项目、不调用模型。");
        });
        done || close
    }
}

impl App {
    pub(super) fn example_panel(&mut self, ctx: &Context) {
        if self.example.as_mut().is_some_and(|example| example.show(ctx)) {
            self.example = None;
            self.focus_chat();
            ctx.request_repaint();
        }
    }
}
