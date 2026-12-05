use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;

use uuid::Uuid;

use crate::app::App;
use crate::cost;
use crate::format::{ago, now};
use crate::history::Killed;
use crate::lifecycle::worktree_missing;
use crate::rows;
use crate::state::Session;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Col {
    Status,
    Name,
    Repo,
    Branch,
    Diff,
    Pr,
    Model,
    Ctx,
    Cost,
    Age,
    Active,
    Lived,
    Killed,
}

pub const COLUMNS: [Col; 11] = [
    Col::Status,
    Col::Name,
    Col::Repo,
    Col::Branch,
    Col::Diff,
    Col::Pr,
    Col::Model,
    Col::Ctx,
    Col::Cost,
    Col::Age,
    Col::Active,
];

pub const KILLED_COLUMNS: [Col; 6] = [
    Col::Name,
    Col::Repo,
    Col::Branch,
    Col::Cost,
    Col::Lived,
    Col::Killed,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub col: Col,
    pub desc: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Sort {
            col: Col::Status,
            desc: false,
        }
    }
}

impl Sort {
    pub fn killed() -> Sort {
        Sort {
            col: Col::Killed,
            desc: false,
        }
    }
}

impl Col {
    pub fn label(self) -> &'static str {
        match self {
            Col::Status => "ST",
            Col::Name => "NAME",
            Col::Repo => "REPO",
            Col::Branch => "BRANCH",
            Col::Diff => "DIFF",
            Col::Pr => "PR",
            Col::Model => "MODEL",
            Col::Ctx => "CTX",
            Col::Cost => "COST",
            Col::Age => "AGE",
            Col::Active => "ACTIVE",
            Col::Lived => "LIVED",
            Col::Killed => "KILLED",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Col::Status => "status",
            Col::Name => "name",
            Col::Repo => "repo",
            Col::Branch => "branch",
            Col::Diff => "diff",
            Col::Pr => "PR",
            Col::Model => "model",
            Col::Ctx => "context",
            Col::Cost => "cost",
            Col::Age => "age",
            Col::Active => "active",
            Col::Lived => "lived",
            Col::Killed => "killed",
        }
    }

    pub fn width(self) -> usize {
        match self {
            Col::Status => 6,
            Col::Name => 20,
            Col::Repo => 14,
            Col::Branch => 20,
            Col::Diff => 11,
            Col::Pr => 7,
            Col::Model => 12,
            Col::Ctx => 6,
            Col::Cost => 8,
            Col::Age => 6,
            Col::Active => 9,
            Col::Lived => 7,
            Col::Killed => 8,
        }
    }

    pub fn right_aligned(self) -> bool {
        self == Col::Cost
    }

    fn optional(self) -> bool {
        matches!(
            self,
            Col::Branch | Col::Diff | Col::Pr | Col::Model | Col::Ctx | Col::Cost
        )
    }

    fn desc_first(self) -> bool {
        matches!(
            self,
            Col::Diff | Col::Pr | Col::Ctx | Col::Cost | Col::Lived
        )
    }
}

impl Sort {
    pub fn toggle(self, col: Col) -> Sort {
        if col == self.col {
            Sort {
                col,
                desc: !self.desc,
            }
        } else {
            Sort {
                col,
                desc: col.desc_first(),
            }
        }
    }

    pub fn chevron(self) -> &'static str {
        if self.desc { "▾" } else { "▴" }
    }
}

fn diff(app: &App, s: &Session) -> Option<(u32, u32)> {
    app.stats.get(&s.id).copied().filter(|&d| d != (0, 0))
}

pub const IN_PLACE_LABEL: &str = "* in place";

pub fn text(app: &App, labels: &HashMap<PathBuf, String>, s: &Session, col: Col) -> String {
    let usage = app.usage.get(&s.id);
    match col {
        Col::Status => String::new(),
        Col::Name => s.name.clone(),
        Col::Repo => rows::group_label(&s.group, labels),
        Col::Branch if s.in_place() => IN_PLACE_LABEL.into(),
        Col::Branch => s.branch.clone().unwrap_or_default(),
        Col::Diff => diff(app, s)
            .map(|(a, d)| format!("+{a} −{d}"))
            .unwrap_or_default(),
        Col::Pr => app.prs.get(&s.id).cloned().unwrap_or_default(),
        Col::Model => usage.and_then(|u| u.model.clone()).unwrap_or_default(),
        Col::Ctx => usage
            .and_then(|u| u.context_pct)
            .map(|p| format!("{p}%"))
            .unwrap_or_default(),
        Col::Cost => app
            .costs
            .get(&s.id)
            .map(|c| cost::format(*c))
            .unwrap_or_default(),
        Col::Age => ago(now() - s.created_at),
        Col::Active if worktree_missing(s) => "gone".into(),
        Col::Active => ago(now() - rows::active_at(s, &app.statuses)),
        Col::Lived | Col::Killed => String::new(),
    }
}

pub fn visible(app: &App, labels: &HashMap<PathBuf, String>, ids: &[Uuid]) -> Vec<Col> {
    COLUMNS
        .into_iter()
        .filter(|c| {
            !c.optional()
                || ids
                    .iter()
                    .filter_map(|id| app.state.session(*id))
                    .any(|s| !text(app, labels, s, *c).is_empty())
        })
        .collect()
}

enum Key {
    Num(f64),
    Text(String),
}

fn key(app: &App, labels: &HashMap<PathBuf, String>, s: &Session, col: Col) -> Option<Key> {
    let usage = app.usage.get(&s.id);
    let text = |t: String| Some(Key::Text(t.to_lowercase()));
    match col {
        Col::Status => Some(Key::Num(f64::from(
            rows::glyph(s, app.statuses.get(&s.id)).rank(),
        ))),
        Col::Name => text(s.name.clone()),
        Col::Repo => text(rows::group_label(&s.group, labels)),
        Col::Branch if s.in_place() => text(IN_PLACE_LABEL.into()),
        Col::Branch => s.branch.clone().and_then(text),
        Col::Diff => diff(app, s).map(|(a, d)| Key::Num(f64::from(a + d))),
        Col::Pr => app.prs.get(&s.id).map(|p| {
            let digits: String = p.chars().filter(char::is_ascii_digit).collect();
            Key::Num(digits.parse().unwrap_or(0.0))
        }),
        Col::Model => usage.and_then(|u| u.model.clone()).and_then(text),
        Col::Ctx => usage
            .and_then(|u| u.context_pct)
            .map(|p| Key::Num(f64::from(p))),
        Col::Cost => app.costs.get(&s.id).map(|c| Key::Num(*c)),
        Col::Age => Some(Key::Num(-(s.created_at as f64))),
        Col::Active => Some(Key::Num(-(rows::active_at(s, &app.statuses) as f64))),
        Col::Lived | Col::Killed => None,
    }
}

fn compare(a: &Key, b: &Key) -> Ordering {
    match (a, b) {
        (Key::Num(x), Key::Num(y)) => x.total_cmp(y),
        (Key::Text(x), Key::Text(y)) => x.cmp(y),
        _ => Ordering::Equal,
    }
}

fn ordered<T: Copy>(items: &mut [T], desc: bool, sort_key: impl Fn(&T) -> (String, Option<Key>)) {
    let keys: Vec<(String, Option<Key>)> = items.iter().map(sort_key).collect();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        let ((an, ak), (bn, bk)) = (&keys[a], &keys[b]);
        let primary = match (ak, bk) {
            (Some(x), Some(y)) if desc => compare(y, x),
            (Some(x), Some(y)) => compare(x, y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        primary.then_with(|| an.cmp(bn))
    });
    let sorted: Vec<T> = order.iter().map(|&i| items[i]).collect();
    items.copy_from_slice(&sorted);
}

pub fn sort(app: &App, labels: &HashMap<PathBuf, String>, ids: &mut [Uuid]) {
    let Sort { col, desc } = app.sort;
    ordered(ids, desc, |id| match app.state.session(*id) {
        Some(s) => (s.name.to_lowercase(), key(app, labels, s, col)),
        None => (String::new(), None),
    });
}

pub fn killed_text(labels: &HashMap<PathBuf, String>, k: &Killed, col: Col) -> String {
    match col {
        Col::Name => k.name.clone(),
        Col::Repo => rows::group_label(&k.group, labels),
        Col::Branch => k.branch.clone().unwrap_or_default(),
        Col::Cost => k.cost.map(cost::format).unwrap_or_default(),
        Col::Lived => ago(k.killed_at - k.created_at),
        Col::Killed => ago(now() - k.killed_at),
        _ => String::new(),
    }
}

fn killed_key(labels: &HashMap<PathBuf, String>, k: &Killed, col: Col) -> Option<Key> {
    let text = |t: String| Some(Key::Text(t.to_lowercase()));
    match col {
        Col::Name => text(k.name.clone()),
        Col::Repo => text(rows::group_label(&k.group, labels)),
        Col::Branch => k.branch.clone().and_then(text),
        Col::Cost => k.cost.map(Key::Num),
        Col::Lived => Some(Key::Num((k.killed_at - k.created_at) as f64)),
        Col::Killed => Some(Key::Num(-(k.killed_at as f64))),
        _ => None,
    }
}

pub fn sort_killed(labels: &HashMap<PathBuf, String>, sort: Sort, list: &mut [&Killed]) {
    ordered(list, sort.desc, |k| {
        (k.name.to_lowercase(), killed_key(labels, k, sort.col))
    });
}

pub fn visible_killed(labels: &HashMap<PathBuf, String>, list: &[&Killed]) -> Vec<Col> {
    KILLED_COLUMNS
        .into_iter()
        .filter(|c| !c.optional() || list.iter().any(|k| !killed_text(labels, k, *c).is_empty()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Group, Project, State};
    use crate::status::{Activity, Status};

    fn sess(name: &str, group: Group, created_at: i64) -> Session {
        Session {
            id: Uuid::new_v4(),
            name: name.into(),
            group,
            branch: None,
            base: None,
            worktree: None,
            created_at,
            paused: false,
        }
    }

    fn status(activity: Activity, at: i64) -> Status {
        Status {
            activity,
            at,
            detail: None,
            pending_tool: None,
            last_message: None,
            prompted: true,
            resume_id: None,
            conversations: vec![],
        }
    }

    fn app() -> App {
        let org = Group::Project("/r/org".into());
        let state = State {
            projects: vec![Project {
                path: "/r/org".into(),
            }],
            sessions: vec![
                sess("vet partner", org.clone(), 10),
                sess("confluence", Group::Global, 30),
                sess("squad clone", org.clone(), 20),
                sess("asleep", org, 5),
            ],
        };
        let ids: Vec<Uuid> = state.sessions.iter().map(|s| s.id).collect();
        let mut a = App::new(state, "/h".into(), "/h".into());
        a.statuses.insert(ids[0], status(Activity::Waiting, 10));
        a.statuses.insert(ids[1], status(Activity::Idle, 30));
        a.statuses.insert(ids[2], status(Activity::Running, 20));
        a.state.sessions[3].paused = true;
        a
    }

    fn sorted(mut a: App, sort: Sort) -> Vec<String> {
        a.sort = sort;
        let mut ids: Vec<Uuid> = a.state.sessions.iter().map(|s| s.id).collect();
        super::sort(&a, &a.labels(), &mut ids);
        ids.iter()
            .map(|id| a.state.session(*id).unwrap().name.clone())
            .collect()
    }

    fn by(col: Col, desc: bool) -> Sort {
        Sort { col, desc }
    }

    #[test]
    fn status_sort_puts_waiting_first() {
        assert_eq!(
            sorted(app(), Sort::default()),
            ["vet partner", "squad clone", "confluence", "asleep"]
        );
    }

    #[test]
    fn text_columns_sort_alphabetically() {
        assert_eq!(
            sorted(app(), by(Col::Name, false)),
            ["asleep", "confluence", "squad clone", "vet partner"]
        );
        assert_eq!(
            sorted(app(), by(Col::Name, true)),
            ["vet partner", "squad clone", "confluence", "asleep"]
        );
    }

    #[test]
    fn age_ascending_puts_the_newest_first() {
        assert_eq!(
            sorted(app(), by(Col::Age, false)),
            ["confluence", "squad clone", "vet partner", "asleep"]
        );
    }

    #[test]
    fn blank_cells_sort_last_both_ways() {
        let costed = || {
            let mut a = app();
            let ids: Vec<Uuid> = a.state.sessions.iter().map(|s| s.id).collect();
            a.costs.insert(ids[0], 1.0);
            a.costs.insert(ids[2], 5.0);
            a.costs.insert(ids[3], 0.2);
            a
        };
        assert_eq!(
            sorted(costed(), by(Col::Cost, true)),
            ["squad clone", "vet partner", "asleep", "confluence"]
        );
        assert_eq!(
            sorted(costed(), by(Col::Cost, false)),
            ["asleep", "vet partner", "squad clone", "confluence"]
        );
    }

    #[test]
    fn toggling_flips_the_same_column_and_starts_others_at_their_default() {
        let s = Sort::default().toggle(Col::Cost);
        assert_eq!(s, by(Col::Cost, true));
        assert_eq!(s.toggle(Col::Cost), by(Col::Cost, false));
        assert_eq!(s.toggle(Col::Name), by(Col::Name, false));
        assert_eq!(by(Col::Name, false).chevron(), "▴");
        assert_eq!(by(Col::Cost, true).chevron(), "▾");
    }

    fn gone(name: &str, created_at: i64, killed_at: i64, cost: Option<f64>) -> Killed {
        Killed {
            id: Uuid::new_v4(),
            name: name.into(),
            group: Group::Project("/r/org".into()),
            branch: None,
            branch_kept: false,
            created_at,
            killed_at,
            cost,
            conversations: vec![],
        }
    }

    fn killed_names(list: &[Killed], sort: Sort) -> Vec<String> {
        let mut refs: Vec<&Killed> = list.iter().collect();
        sort_killed(&HashMap::new(), sort, &mut refs);
        refs.iter().map(|k| k.name.clone()).collect()
    }

    #[test]
    fn killed_sessions_sort_newest_first_by_default() {
        let list = [
            gone("middle", 0, 20, Some(1.0)),
            gone("oldest", 0, 10, None),
            gone("newest", 25, 30, Some(4.0)),
        ];
        assert_eq!(
            killed_names(&list, Sort::killed()),
            ["newest", "middle", "oldest"]
        );
        assert_eq!(
            killed_names(&list, by(Col::Lived, true)),
            ["middle", "oldest", "newest"]
        );
        assert_eq!(
            killed_names(&list, by(Col::Cost, true)),
            ["newest", "middle", "oldest"]
        );
        assert_eq!(
            killed_names(&list, by(Col::Name, false)),
            ["middle", "newest", "oldest"]
        );
        assert_eq!(Sort::default().toggle(Col::Lived), by(Col::Lived, true));
    }

    #[test]
    fn killed_columns_hide_blank_branches_and_costs() {
        let list = [gone("a", 0, 1, None)];
        let refs: Vec<&Killed> = list.iter().collect();
        assert_eq!(
            visible_killed(&HashMap::new(), &refs),
            [Col::Name, Col::Repo, Col::Lived, Col::Killed]
        );
        assert_eq!(killed_text(&HashMap::new(), &list[0], Col::Repo), "org");
    }

    #[test]
    fn optional_columns_hide_when_blank() {
        let a = app();
        let ids: Vec<Uuid> = a.state.sessions.iter().map(|s| s.id).collect();
        let cols = visible(&a, &a.labels(), &ids);
        assert_eq!(
            cols,
            [Col::Status, Col::Name, Col::Repo, Col::Age, Col::Active]
        );
    }
}
