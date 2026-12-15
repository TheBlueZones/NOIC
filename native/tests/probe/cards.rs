//! Exercise the same state transitions as the toolbar using an isolated, immutable replay.
use super::*;

impl Cards {
    pub fn preview_ready(&self, drawings: &Drawings, dark: bool) -> bool {
        self.active
            .as_ref()
            .filter(|e| e.sample.is_some())
            .map(|e| &e.key)
            .or_else(|| self.order.first())
            .and_then(|key| self.items[key].drawing(dark))
            .is_some_and(|d| drawings.ready(&d))
    }

    pub fn probe_card(&mut self, step: u8, drawings: &Drawings, dark: bool) {
        let first = self.order[0];
        let flow = self.items.get_mut(&first).unwrap();
        let Some(d) = flow.drawing(dark) else {
            panic!("expected flow")
        };

        match step {
            1 => {
                assert!(
                    drawings
                        .image(&d)
                        .unwrap()
                        .vector
                        .as_ref()
                        .unwrap()
                        .contains("申请退款")
                );
                self.open(first, false);
            }
            2 => {
                let editor = self.active.as_mut().unwrap();
                editor.full = true;
                editor.mode = Mode::Canvas;
                editor.canvas.probe_select();
            }
            3 => {
                let graph = flow.graph().unwrap();
                let mut change = flow.copy.clone();
                graph.rename(2, "原路退回", &mut change.source).unwrap();
                change.layout.nodes.entry("C".into()).or_default().color = Some(1);
                flow.apply(change);
                flow.undo();
                assert_eq!(flow.original, flow.copy.source);
                flow.redo();
            }
            4 => {
                assert!(d.source.contains("原路退回") && flow.original.contains("原路退款"));
                assert!(self.close());
                let java = self.order[1];
                self.open(java, false);
                let code = self.items.get_mut(&java).unwrap();
                let mut change = code.copy.clone();
                change.source = change.source.replace("refund.complete();", "refund.markProcessing();");
                code.apply(change);
                let diff = snippet::changes(&code.original, &code.copy.source);
                assert!(diff.contains("+ ") && diff.contains("- "));
                self.active.as_mut().unwrap().diff = diff;
            }
            5 => {
                assert!(self.leave());
            }
            6 => {
                assert!(flow.copy.source.contains("原路退回"));
                assert_eq!(flow.copy.layout.nodes["C"].color, Some(1));
                assert!(
                    self.items[&self.order[1]]
                        .copy
                        .source
                        .contains("refund.markProcessing()")
                );
            }
            _ => unreachable!(),
        }
    }
}
