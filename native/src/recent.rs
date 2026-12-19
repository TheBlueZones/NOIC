//! Cross-project recent sessions. The timestamp of the last visible completion is local to this client.
use super::*;
use std::collections::HashSet;
use std::time::SystemTime;

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(in crate::app) struct History {
    pub(super) limit: usize,
    pub(super) collapsed: bool,
    pub(super) pins_collapsed: bool,
    pub(super) show_workspace: bool,
    seen: BTreeMap<String, f64>,
    #[serde(skip)]
    file: Option<PathBuf>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            limit: PAGE,
            collapsed: false,
            pins_collapsed: false,
            show_workspace: false,
            seen: BTreeMap::new(),
            file: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Status {
    Waiting,
    Running,
    Unread,
    Failed,
    Idle,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Running,
    Attention,
    Unread,
}

impl Filter {
    pub(super) fn includes(self, status: Status) -> bool {
        match self {
            Self::All => true,
            Self::Running => status == Status::Running,
            Self::Attention => matches!(status, Status::Waiting | Status::Failed),
            Self::Unread => status == Status::Unread,
        }
    }
}

pub(super) fn filters(ui: &mut Ui, items: &[(&Value, Status)]) -> Filter {
    let key = ui.id().with("activity-filter");
    let mut chosen: Filter = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let count = |kind: Filter| items.iter().filter(|(_, s)| kind.includes(*s)).count();
    if count(chosen) == 0 {
        chosen = Filter::All;
    }
    let options = [
        (Filter::Running, "运行中"),
        (Filter::Attention, "需处理"),
        (Filter::Unread, "未读"),
    ];
    if chosen != Filter::All || items.iter().any(|(_, s)| *s != Status::Idle) && items.len() > 1 {
        let p = ripple::palette(ui);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding = vec2(5., 3.);
            for (kind, name) in [(Filter::All, "全部")].into_iter().chain(options) {
                let n = count(kind);
                if n == 0 {
                    continue;
                }
                let label = if kind == Filter::All {
                    name.into()
                } else {
                    format!("{name} {n}")
                };
                let tone = if chosen == kind { p.ink } else { p.muted };
                let button = Button::new(RichText::new(label).size(11.5).color(tone))
                    .corner_radius(6)
                    .fill(if chosen == kind { p.tint } else { p.side });
                let response = ui.add(button);
                if response.clicked() {
                    chosen = if chosen == kind { Filter::All } else { kind };
                }
                if kind == Filter::Attention {
                    response.on_hover_text("待处理和未读的失败会话");
                }
            }
        });
    }
    ui.data_mut(|d| d.insert_temp(key, chosen));
    chosen
}

pub(in crate::app) fn elapsed(row: &Value) -> Option<String> {
    let since = row["since"].as_f64()?;
    let now = SystemTime::UNIX_EPOCH.elapsed().ok()?.as_secs_f64();
    if since <= 0. || since > now {
        return None;
    }
    let seconds = (now - since) as u64;
    Some(match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        _ => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
    })
}

pub(super) fn issue(row: &Value) -> Option<&'static str> {
    Some(match text(&row["status"]) {
        "error" | "failed" => "失败",
        "interrupted" => "已停止",
        "stopped_refusal" => "已拒绝",
        "context_full" => "上下文已满",
        "stopped_max_turns" | "stopped_max_cost" | "stopped_usage_limit" => "达到上限",
        _ => return None,
    })
}

impl Status {
    pub(super) fn label(self, row: &Value) -> String {
        if self == Self::Running {
            let phase = match text(&row["doing"]["kind"]) {
                "command" | "tool" => "执行",
                "thinking" => "思考",
                "writing" => "回复",
                "retrying" => "重试",
                "compacting" => "整理",
                _ => "运行",
            };
            return match elapsed(row) {
                Some(time) => format!("{phase} {time}"),
                None => format!("{phase}中"),
            };
        }
        match self {
            Self::Waiting | Self::Unread => self.title().to_owned(),
            _ if issue(row).is_some() => issue(row).unwrap_or_default().to_owned(),
            _ if row["updated"].is_number() => age(row),
            _ => String::new(),
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Waiting => "待处理",
            Self::Running => "运行中",
            Self::Unread => "未读",
            Self::Failed => "失败",
            Self::Idle => "",
        }
    }

    fn rank(self) -> u8 {
        match self {
            Self::Waiting => 0,
            Self::Running => 1,
            Self::Unread | Self::Failed => 2,
            Self::Idle => 3,
        }
    }
}

fn updated(row: &Value) -> f64 {
    row["updated"].as_f64().unwrap_or_default()
}

pub(super) fn age(row: &Value) -> String {
    let seconds = SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs_f64() - updated(row);
    let minutes = (seconds / 60.) as u64;
    match minutes {
        0 => "刚刚".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        1440..43200 => format!("{}d", minutes / 1440),
        43200..525600 => format!("{}月", minutes / 43200),
        _ => format!("{}年", minutes / 525600),
    }
}

impl History {
    pub(in crate::app) fn load(file: PathBuf) -> Result<Self, String> {
        let mut history: Self = match std::fs::read(&file) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| "最近会话偏好格式错误，未覆盖原文件")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => return Err("无法读取最近会话偏好".into()),
        };
        history.file = Some(file);
        history.limit = history.limit.max(1);
        Ok(history)
    }

    pub(super) fn save(&self) -> Result<(), &'static str> {
        let Some(file) = &self.file else { return Ok(()) };
        let mut tmp = tempfile::NamedTempFile::new_in(file.parent().ok_or("偏好目录不可用")?)
            .map_err(|_| "无法写入最近会话偏好")?;
        serde_json::to_writer(&mut tmp, self).map_err(|_| "无法保存最近会话偏好")?;
        tmp.persist(file).map_err(|_| "无法保存最近会话偏好")?;
        Ok(())
    }

    // On first launch, old sessions aren't new notifications. Record a running session as unread
    // if it finishes in the background, even if the completion and start have identical timestamps.
    pub(in crate::app) fn observe(&mut self, items: &[Value], visible: &Value) -> Result<(), &'static str> {
        let mut dirty = false;
        for row in items {
            let id = text(&row["id"]);
            if id.is_empty() {
                continue;
            }
            let seen = row["seen"].as_f64().unwrap_or_default();
            let last = self.seen.entry(id.to_owned()).or_insert_with(|| {
                dirty = true;
                if seen > 0. { seen } else { updated(row) }
            });
            let value = if row["busy"] == true {
                0.
            } else if row["id"] == *visible {
                updated(row)
            } else {
                last.max(seen)
            };
            if *last != value {
                *last = value;
                dirty = true;
            }
        }
        if dirty {
            self.save()?;
        }
        Ok(())
    }

    pub(super) fn status(&self, row: &Value) -> Status {
        if row["status"] == "waiting" || row["pendingInteraction"] == true {
            Status::Waiting
        } else if row["busy"] == true {
            Status::Running
        } else if self.seen.get(text(&row["id"])).is_some_and(|t| updated(row) > *t) {
            if issue(row).is_some() {
                Status::Failed
            } else {
                Status::Unread
            }
        } else {
            Status::Idle
        }
    }

    pub(super) fn list<'a>(&self, items: &'a [Value]) -> Vec<(&'a Value, Status)> {
        let mut ids = HashSet::new();
        let mut result: Vec<_> = items
            .iter()
            .filter(|r| {
                r["archived"] != true
                    && r["blank"] != true
                    && r["origin"] != "subagent"
                    && !text(&r["id"]).is_empty()
                    && ids.insert(text(&r["id"]))
            })
            .map(|row| (row, self.status(row)))
            .collect();
        result.sort_by(|(a, x), (b, y)| {
            x.rank()
                .cmp(&y.rank())
                .then_with(|| updated(b).total_cmp(&updated(a)))
                .then_with(|| text(&a["id"]).cmp(text(&b["id"])))
        });
        let active = result.partition_point(|(_, status)| *status != Status::Idle);
        result.truncate(self.limit.max(active));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_and_unread_progress_survive_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.json");
        let mut history = History::load(path.clone()).unwrap();
        let rows = vec![
            json!({"id":"a","updated":11.}),
            json!({"id":"b","updated":45.,"busy":true}),
        ];
        history.observe(&rows, &Value::Null).unwrap();
        assert!(history.status(&rows[0]) == Status::Idle);
        assert!(history.status(&rows[1]) == Status::Running);
        history.limit = 1;
        history.collapsed = true;
        history.show_workspace = true;
        history.save().unwrap();
        let mut history = History::load(path.clone()).unwrap();
        assert!(history.collapsed && history.show_workspace && history.limit == 1);
        let rows = vec![
            json!({"id":"a","updated":43.}),
            json!({"id":"b","updated":45.,"status":"error"}),
        ];
        history.observe(&rows, &Value::Null).unwrap();
        let recent = history.list(&rows);
        assert_eq!(recent.len(), 2);
        assert!(recent[0].1 == Status::Failed && recent[1].1 == Status::Unread);
        history.observe(&rows, &json!("b")).unwrap();
        let history = History::load(path).unwrap();
        assert!(history.status(&rows[1]) == Status::Idle);
        assert_eq!(history.list(&rows).len(), 1);
        assert_eq!(history.list(&rows)[0].0["id"], "a");
    }

    #[test]
    fn recent_skips_duplicates_archives_blanks_and_subagents_and_orders_ties_by_id() {
        let items = vec![
            json!({"id":"b","updated":12.}),
            json!({"id":"a","updated":12.}),
            json!({"id":"b"}),
            json!({"id":"blank","blank":true,"updated":20.}),
            json!({"id":"old","archived":true}),
            json!({"id":"child","origin":"subagent","busy":true}),
            json!({"id":""}),
        ];
        let recent = History::default().list(&items);
        let ids: Vec<_> = recent.iter().map(|(v, _)| text(&v["id"])).collect();
        assert_eq!(ids, ["a", "b"]);
    }
}
