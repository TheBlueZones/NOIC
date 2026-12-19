//! Row indices are valid for one task snapshot. No transcript or session JSON is copied into the list.
use super::*;
use std::collections::HashMap;

pub(in crate::app) struct Order {
    pub(super) pinned: Vec<usize>,
    pub(super) groups: BTreeMap<String, Vec<usize>>,
    pub(super) linked: BTreeMap<String, Vec<usize>>,
    pub(super) recent: Vec<(usize, Status)>,
    pub(super) by_id: HashMap<String, usize>,
    project_revision: u64,
    limit: usize,
}

impl Order {
    pub(super) fn fresh(&self, projects: &Projects, history: &History) -> bool {
        self.project_revision == projects.revision && self.limit == history.limit
    }

    pub(super) fn new(items: &[Value], tickets: &[Value], projects: &Projects, history: &History) -> Self {
        let mut order = Self {
            pinned: Vec::new(),
            groups: BTreeMap::new(),
            linked: BTreeMap::new(),
            recent: Vec::new(),
            by_id: HashMap::with_capacity(items.len()),
            project_revision: projects.revision,
            limit: history.limit,
        };
        let mut all = Vec::with_capacity(items.len());
        for (i, task) in items.iter().enumerate() {
            let id = text(&task["id"]);
            if task["archived"] != true && !id.is_empty() && !order.by_id.contains_key(id) {
                order.by_id.insert(id.to_owned(), i);
                all.push(i);
            }
        }
        // One stable order for pins, local projects and linked IDEA worktrees.
        let mut rank = vec![0; items.len()];
        all.sort_by(|&i, &j| {
            let a = &items[i];
            let b = &items[j];
            (b["pinned"] == true).cmp(&(a["pinned"] == true)).then_with(|| {
                b["updated"]
                    .as_f64()
                    .unwrap_or_default()
                    .total_cmp(&a["updated"].as_f64().unwrap_or_default())
            })
        });
        for (pos, i) in all.into_iter().enumerate() {
            rank[i] = pos;
            if items[i]["pinned"] == true {
                order.pinned.push(i);
            }
            let name = projects.group(text(&items[i]["id"]));
            order.groups.entry(name.to_owned()).or_default().push(i);
        }
        for ticket in tickets {
            let mut members: Vec<_> = rows(&ticket["sessions"])
                .iter()
                .filter_map(|id| order.by_id.get(text(id)).copied())
                .collect();
            members.sort_unstable_by_key(|&i| rank[i]);
            members.dedup();
            order.linked.insert(text(&ticket["id"]).to_owned(), members);
        }
        order.recent = history
            .list(items)
            .iter()
            .filter_map(|(row, state)| order.by_id.get(text(&row["id"])).map(|&i| (i, *state)))
            .collect();
        order
    }
}

// Opening a result deep in the archive must not unfold every row between it and the first page.
pub(super) fn page(members: &[usize], active: Option<usize>, limit: usize) -> (&[usize], Option<usize>) {
    let (normal, rest) = members.split_at(limit.min(members.len()));
    (normal, active.filter(|i| rest.contains(i)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_page_pinned_and_recent_sessions_without_hiding_the_active_one() {
        let items: Vec<_> = (0..13)
            .map(|i| json!({"id":i.to_string(),"updated":i,"pinned":i==0,"archived":i==11}))
            .collect();
        let tickets = [json!({"id":"issue","sessions":["4","11","12","0","4","missing"]})];
        let order = Order::new(&items, &tickets, &Projects::default(), &History::default());
        let tasks = &order.groups[""];
        assert_eq!(tasks.len(), 12);
        assert_eq!(tasks[..3], [0, 12, 10]);
        assert_eq!(order.pinned, [0]);
        assert_eq!(order.linked["issue"], [0, 12, 4]);
        assert_eq!(page(tasks, None, PAGE), (&tasks[..5], None));
        assert_eq!(page(tasks, Some(12), 2 * PAGE), (&tasks[..10], None));
        assert_eq!(page(tasks, Some(1), PAGE), (&tasks[..5], Some(1)));
        assert_eq!(page(tasks, Some(11), PAGE), (&tasks[..5], None));
        assert_eq!(page(&[], None, PAGE), (&[][..], None));
    }

    #[test]
    fn change_to_recent_limit_invalidates_the_order() {
        let mut history = History::default();
        let items: Vec<_> = (0..20).map(|i| json!({"id":i.to_string(),"updated":i})).collect();
        let projects = Projects::default();
        let order = Order::new(&items, &[], &projects, &history);
        assert!(order.fresh(&projects, &history));
        assert_eq!(order.recent.len(), PAGE);
        history.limit = 10;
        assert!(!order.fresh(&projects, &history));
        assert_eq!(Order::new(&items, &[], &projects, &history).recent.len(), 10);
    }
}
