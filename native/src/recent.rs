//! Cross-project recent sessions. The timestamp of the last visible completion is local to this client.
use super::*;
use std::collections::HashSet;
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq)]
struct Preferences {
    limit: usize,
    collapsed: bool,
    pins_collapsed: bool,
    show_workspace: bool,
}

// A newly discovered idle conversation starts read only if no other window has seen it running.
struct Progress {
    initial: f64,
    acknowledged: f64,
}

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
    #[serde(skip)]
    saved: Option<Preferences>,
    #[serde(skip)]
    pending: BTreeMap<String, Progress>,
    #[serde(skip)]
    retry: Option<(Instant, usize)>,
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
            saved: None,
            pending: BTreeMap::new(),
            retry: None,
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
    age_minutes((seconds / 60.) as u64)
}

pub(in crate::app) fn age_minutes(minutes: u64) -> String {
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
    pub(in crate::app) fn load(file: PathBuf) -> Result<Self, &'static str> {
        let mut history: Self = match std::fs::read(&file) {
            Ok(data) => serde_json::from_slice(&data).map_err(|_| "最近会话偏好格式错误，未覆盖原文件")?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(_) => return Err("无法读取最近会话偏好"),
        };
        history.file = Some(file);
        history.limit = history.limit.max(1);
        history.saved = Some(history.preferences());
        Ok(history)
    }

    fn preferences(&self) -> Preferences {
        Preferences {
            limit: self.limit,
            collapsed: self.collapsed,
            pins_collapsed: self.pins_collapsed,
            show_workspace: self.show_workspace,
        }
    }

    // A background completion should not roll back a preference or a read marker from another window.
    // Only overlay fields the person actually changed here since our last successful read or write.
    fn refresh(&mut self) -> Result<(), &'static str> {
        let Some(file) = self.file.clone() else { return Ok(()) };
        let other = Self::load(file)?;
        if let Some(saved) = self.saved {
            if self.limit == saved.limit {
                self.limit = other.limit;
            }
            if self.collapsed == saved.collapsed {
                self.collapsed = other.collapsed;
            }
            if self.pins_collapsed == saved.pins_collapsed {
                self.pins_collapsed = other.pins_collapsed;
            }
            if self.show_workspace == saved.show_workspace {
                self.show_workspace = other.show_workspace;
            }
        }
        self.seen = other.seen;
        self.saved = other.saved;
        Ok(())
    }

    fn merge(&mut self) -> bool {
        let mut dirty = self.saved.is_some_and(|saved| saved != self.preferences());
        for (id, mark) in &self.pending {
            let last = self.seen.entry(id.clone()).or_insert_with(|| {
                dirty = true;
                mark.initial
            });
            if mark.acknowledged > *last {
                *last = mark.acknowledged;
                dirty = true;
            }
        }
        dirty
    }

    pub(super) fn save(&mut self) -> Result<(), &'static str> {
        let Some(file) = &self.file else {
            self.pending.clear();
            return Ok(());
        };
        let attempts = self.retry.take().map_or(0, |(_, n)| n);
        let _guard = match local_state::try_lock(&file.with_extension("lock")) {
            Ok(guard) => guard,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && attempts < 5 => {
                let delay = Duration::from_millis(40 << attempts);
                self.retry = Some((Instant::now() + delay, attempts + 1));
                return Ok(());
            }
            Err(_) => return Err("暂时无法更新最近会话，请重试"),
        };
        self.refresh()?;
        if self.merge() {
            self.persist()?;
        }
        self.pending.clear();
        Ok(())
    }

    pub(in crate::app) fn tick(&mut self, ctx: &Context) -> Result<bool, &'static str> {
        let Some((at, _)) = self.retry else { return Ok(false) };
        if at <= Instant::now() {
            self.save()?;
            if self.retry.is_none() {
                return Ok(true);
            }
        }
        if let Some((at, _)) = self.retry {
            ctx.request_repaint_after(at.saturating_duration_since(Instant::now()));
        }
        Ok(false)
    }

    fn persist(&mut self) -> Result<(), &'static str> {
        let Some(file) = &self.file else { return Ok(()) };
        let mut tmp = tempfile::NamedTempFile::new_in(file.parent().ok_or("偏好目录不可用")?)
            .map_err(|_| "无法写入最近会话偏好")?;
        serde_json::to_writer(&mut tmp, self).map_err(|_| "无法保存最近会话偏好")?;
        tmp.persist(file).map_err(|_| "无法保存最近会话偏好")?;
        self.saved = Some(self.preferences());
        Ok(())
    }

    // On first launch, old sessions aren't new notifications. Record a running session as unread
    // if it finishes in the background, even if the completion and start have identical timestamps.
    pub(in crate::app) fn observe(&mut self, items: &[Value], visible: &Value) -> Result<(), &'static str> {
        // persist() publishes by atomic rename. An ordinary poll can read the last complete version
        // without taking a writer lock. Only changed fields are replayed under lock before saving.
        self.refresh()?;
        for row in items {
            let id = text(&row["id"]);
            if id.is_empty() {
                continue;
            }
            let seen = row["seen"].as_f64().unwrap_or_default();
            let busy = row["busy"] == true;
            let acknowledged = if !busy && row["id"] == *visible {
                seen.max(updated(row))
            } else {
                seen
            };
            if self.seen.get(id).is_some_and(|last| *last >= acknowledged) {
                continue;
            }
            let mark = self.pending.entry(id.to_owned()).or_insert_with(|| Progress {
                initial: if seen > 0. || busy { seen } else { updated(row) },
                acknowledged,
            });
            mark.acknowledged = mark.acknowledged.max(acknowledged);
        }
        if self.merge() {
            if self.retry.is_none() {
                self.save()?;
            }
        } else {
            self.pending.clear();
            self.retry = None;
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
    fn a_read_only_poll_remains_available_while_another_window_is_writing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recent.json");
        let mut history = History::load(file.clone()).unwrap();
        let _guard = local_state::try_lock(&file.with_extension("lock")).unwrap();
        history.observe(&[], &Value::Null).unwrap();
        assert!(!file.exists());

        let mut other = History::load(file.clone()).unwrap();
        other.seen.insert("a".to_owned(), 2.);
        other.show_workspace = true;
        other.persist().unwrap();
        let before = std::fs::read(&file).unwrap();
        let rows = [json!({"id":"a","updated":3.})];
        history.observe(&rows, &Value::Null).unwrap();
        assert!(history.show_workspace);
        assert!(history.status(&rows[0]) == Status::Unread);
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    #[test]
    fn deferred_reads_merge_with_the_winning_window_and_keep_unrelated_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recent.json");
        let mut history = History::load(file.clone()).unwrap();
        let rows = [json!({"id":"a","updated":30.}), json!({"id":"b","updated":50.})];
        let guard = local_state::try_lock(&file.with_extension("lock")).unwrap();
        history.limit = 17;
        history.observe(&rows, &json!("a")).unwrap();
        assert!(history.retry.is_some());
        assert!(history.status(&rows[0]) == Status::Idle);
        history
            .observe(&[json!({"id":"a","updated":20.})], &json!("a"))
            .unwrap();

        let mut other = History::load(file.clone()).unwrap();
        other.show_workspace = true;
        other.seen.insert("a".to_owned(), 10.);
        other.seen.insert("b".to_owned(), 15.);
        other.persist().unwrap();
        drop(guard);

        history.retry.as_mut().unwrap().0 = Instant::now();
        assert!(history.tick(&Context::default()).unwrap());
        assert!(history.pending.is_empty() && history.retry.is_none());
        let read = History::load(file).unwrap();
        assert_eq!(read.limit, 17);
        assert!(read.show_workspace);
        assert_eq!(read.seen["a"], 30.);
        assert_eq!(read.seen["b"], 15.);
        assert!(read.status(&rows[1]) == Status::Unread);
    }

    #[test]
    fn a_stuck_writer_reports_failure_without_blocking_or_overwriting_history() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recent.json");
        let mut history = History::load(file.clone()).unwrap();
        let guard = local_state::try_lock(&file.with_extension("lock")).unwrap();
        history.collapsed = true;
        history.save().unwrap();
        let ctx = Context::default();
        for n in 1..=5 {
            let (at, retries) = history.retry.as_mut().unwrap();
            assert_eq!(*retries, n);
            *at = Instant::now();
            assert_eq!(history.tick(&ctx).is_err(), n == 5);
        }
        assert!(history.retry.is_none() && !file.exists());
        drop(guard);
        history.save().unwrap();
        assert!(History::load(file).unwrap().collapsed);
    }

    #[test]
    fn a_second_window_cannot_overwrite_new_preferences_or_revive_a_read_failure() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recent.json");
        let mut one = History::load(file.clone()).unwrap();
        let mut two = History::load(file.clone()).unwrap();
        let running = [json!({"id":"a","updated":12.,"busy":true})];
        let completed = [json!({"id":"a","updated":14.,"status":"failed"})];
        one.observe(&running, &Value::Null).unwrap();
        two.observe(&running, &Value::Null).unwrap();
        two.observe(&completed, &Value::Null).unwrap();
        assert!(two.status(&completed[0]) == Status::Failed);
        one.observe(&completed, &json!("a")).unwrap();
        one.show_workspace = true;
        one.save().unwrap();
        two.limit = 17;
        two.save().unwrap();
        let reopened = History::load(file).unwrap();
        assert_eq!(reopened.limit, 17);
        assert!(reopened.show_workspace);
        assert!(reopened.status(&completed[0]) == Status::Idle);
        one.observe(&completed, &Value::Null).unwrap();
        assert_eq!(one.limit, 17);
        assert!(two.status(&completed[0]) == Status::Idle);
    }

    #[test]
    fn a_delayed_busy_update_cannot_undo_a_more_recent_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recent.json");
        let mut one = History::load(file.clone()).unwrap();
        let mut two = History::load(file).unwrap();
        let latest = json!({"id":"a","updated":125.});
        one.observe(std::slice::from_ref(&latest), &json!("a")).unwrap();
        for stamp in [124., 125.] {
            two.observe(&[json!({"id":"a","busy":true,"updated":stamp})], &Value::Null)
                .unwrap();
            two.observe(std::slice::from_ref(&latest), &Value::Null).unwrap();
            assert!(two.status(&latest) == Status::Idle, "resurrected at {stamp}");
        }
        two.observe(&[json!({"id":"a","updated":120.})], &json!("a")).unwrap();
        assert!(two.status(&latest) == Status::Idle);
    }

    #[test]
    fn unread_updates_do_not_replace_a_newly_damaged_preference_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("recent.json");
        let mut history = History::load(file.clone()).unwrap();
        std::fs::write(&file, "unfinished").unwrap();
        assert!(
            history
                .observe(&[json!({"id":"a","updated":30.})], &Value::Null)
                .is_err()
        );
        history.limit = 9;
        assert!(history.save().is_err());
        assert_eq!(std::fs::read_to_string(file).unwrap(), "unfinished");
    }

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
