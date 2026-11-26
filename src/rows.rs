use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use uuid::Uuid;

use crate::state::{Group, Project, Session, State};
use crate::status::{Activity, Status};

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Heading {
        group: Group,
        label: String,
        collapsed: bool,
    },
    Session(Uuid),
    Placeholder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Running,
    Waiting,
    Idle,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortBy {
    Status,
    Project,
    Active,
}

impl Glyph {
    pub fn char(self) -> char {
        match self {
            Glyph::Running => '◐',
            Glyph::Waiting => '◎',
            Glyph::Idle => '●',
            Glyph::Paused => '○',
        }
    }

    fn rank(self) -> u8 {
        match self {
            Glyph::Waiting => 0,
            Glyph::Running => 1,
            Glyph::Idle => 2,
            Glyph::Paused => 3,
        }
    }
}

impl SortBy {
    pub fn next(self) -> SortBy {
        match self {
            SortBy::Status => SortBy::Project,
            SortBy::Project => SortBy::Active,
            SortBy::Active => SortBy::Status,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SortBy::Status => "status",
            SortBy::Project => "project",
            SortBy::Active => "active",
        }
    }
}

fn tail(p: &std::path::Path, n: usize) -> String {
    let parts: Vec<_> = p
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    parts[parts.len().saturating_sub(n)..].join("/")
}

pub fn project_labels(projects: &[Project]) -> HashMap<PathBuf, String> {
    let mut out = HashMap::new();
    for p in projects {
        let mut n = 1;
        loop {
            let label = tail(&p.path, n);
            let clash = projects
                .iter()
                .any(|o| o.path != p.path && tail(&o.path, n) == label);
            if !clash || n >= p.path.components().count() {
                out.insert(p.path.clone(), label);
                break;
            }
            n += 1;
        }
    }
    out
}

pub fn group_label(group: &Group, labels: &HashMap<PathBuf, String>) -> String {
    match group {
        Group::Global => "global".into(),
        Group::Project(p) => labels.get(p).cloned().unwrap_or_else(|| tail(p, 1)),
    }
}

pub fn matches(s: &Session, labels: &HashMap<PathBuf, String>, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    let f = filter.to_lowercase();
    s.name.to_lowercase().contains(&f)
        || group_label(&s.group, labels).to_lowercase().contains(&f)
        || s.branch
            .as_deref()
            .is_some_and(|b| b.to_lowercase().contains(&f))
}

pub fn home_rows(
    state: &State,
    labels: &HashMap<PathBuf, String>,
    filter: &str,
    collapsed: &HashSet<Group>,
) -> Vec<Row> {
    if state.projects.is_empty() && state.sessions.is_empty() {
        return vec![Row::Placeholder];
    }
    let filtering = !filter.is_empty();
    let mut groups = vec![Group::Global];
    groups.extend(
        state
            .projects
            .iter()
            .map(|p| Group::Project(p.path.clone())),
    );
    let mut out = Vec::new();
    for g in groups {
        let shown: Vec<Uuid> = state
            .sessions
            .iter()
            .filter(|s| s.group == g && matches(s, labels, filter))
            .map(|s| s.id)
            .collect();
        let hide = match g {
            Group::Global => shown.is_empty(),
            Group::Project(_) => filtering && shown.is_empty(),
        };
        if hide {
            continue;
        }
        let is_collapsed = !filtering && collapsed.contains(&g);
        out.push(Row::Heading {
            label: group_label(&g, labels),
            group: g,
            collapsed: is_collapsed,
        });
        if !is_collapsed {
            out.extend(shown.into_iter().map(Row::Session));
        }
    }
    out
}

pub fn glyph(s: &Session, status: Option<&Status>) -> Glyph {
    if s.paused {
        return Glyph::Paused;
    }
    match status.map(|st| st.activity) {
        Some(Activity::Running) => Glyph::Running,
        Some(Activity::Waiting) => Glyph::Waiting,
        _ => Glyph::Idle,
    }
}

pub fn active_at(s: &Session, statuses: &HashMap<Uuid, Status>) -> i64 {
    statuses.get(&s.id).map_or(s.created_at, |st| st.at)
}

pub fn dashboard_rows(
    state: &State,
    labels: &HashMap<PathBuf, String>,
    statuses: &HashMap<Uuid, Status>,
    filter: &str,
    sort: SortBy,
) -> Vec<Uuid> {
    let mut list: Vec<&Session> = state
        .sessions
        .iter()
        .filter(|s| matches(s, labels, filter))
        .collect();
    let project_rank = |g: &Group| match g {
        Group::Global => (0, String::new()),
        Group::Project(_) => (1, group_label(g, labels)),
    };
    match sort {
        SortBy::Status => {
            list.sort_by_key(|s| (glyph(s, statuses.get(&s.id)).rank(), s.name.to_lowercase()))
        }
        SortBy::Project => list.sort_by_key(|s| (project_rank(&s.group), s.name.to_lowercase())),
        SortBy::Active => list.sort_by_key(|s| std::cmp::Reverse(active_at(s, statuses))),
    }
    list.into_iter().map(|s| s.id).collect()
}

pub fn waiting_count(state: &State, statuses: &HashMap<Uuid, Status>) -> usize {
    state
        .sessions
        .iter()
        .filter(|s| glyph(s, statuses.get(&s.id)) == Glyph::Waiting)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sess(name: &str, group: Group, branch: Option<&str>) -> Session {
        Session {
            id: Uuid::new_v4(),
            name: name.into(),
            group,
            branch: branch.map(String::from),
            base: None,
            worktree: None,
            created_at: 0,
            paused: false,
        }
    }

    fn proj(p: &str) -> Group {
        Group::Project(PathBuf::from(p))
    }

    fn st(e: Activity, at: i64) -> Status {
        Status {
            activity: e,
            at,
            detail: None,
            pending_tool: None,
            last_message: None,
            prompted: true,
            resume_id: None,
        }
    }

    fn fixture() -> State {
        State {
            projects: vec![
                Project {
                    path: "/r/consultation".into(),
                },
                Project {
                    path: "/r/org".into(),
                },
            ],
            sessions: vec![
                sess(
                    "vet partner",
                    proj("/r/consultation"),
                    Some("elim/vet-partner"),
                ),
                sess("confluence", Group::Global, None),
                sess("squad clone", proj("/r/consultation"), Some("elim/squad")),
            ],
        }
    }

    fn shape(rows: &[Row], state: &State) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Heading {
                    label, collapsed, ..
                } => format!("{}{label}", if *collapsed { "▸" } else { "#" }),
                Row::Session(id) => state.session(*id).unwrap().name.clone(),
                Row::Placeholder => "placeholder".into(),
            })
            .collect()
    }

    fn rows(state: &State, filter: &str, collapsed: &HashSet<Group>) -> Vec<String> {
        let labels = project_labels(&state.projects);
        shape(&home_rows(state, &labels, filter, collapsed), state)
    }

    #[test]
    fn labels_disambiguate() {
        let l = project_labels(&[
            Project {
                path: "/a/app".into(),
            },
            Project {
                path: "/b/app".into(),
            },
            Project {
                path: "/c/web".into(),
            },
        ]);
        assert_eq!(l[Path::new("/a/app")], "a/app");
        assert_eq!(l[Path::new("/b/app")], "b/app");
        assert_eq!(l[Path::new("/c/web")], "web");
    }

    #[test]
    fn global_first_then_projects_in_order() {
        let s = fixture();
        assert_eq!(
            rows(&s, "", &HashSet::new()),
            [
                "#global",
                "confluence",
                "#consultation",
                "vet partner",
                "squad clone",
                "#org"
            ]
        );
    }

    #[test]
    fn no_global_heading_without_global_sessions() {
        let mut s = fixture();
        s.sessions.retain(|x| x.group != Group::Global);
        assert_eq!(rows(&s, "", &HashSet::new())[0], "#consultation");
    }

    #[test]
    fn collapsed_hides_sessions() {
        let s = fixture();
        let c: HashSet<Group> = [proj("/r/consultation")].into();
        assert_eq!(
            rows(&s, "", &c),
            ["#global", "confluence", "▸consultation", "#org"]
        );
    }

    #[test]
    fn filter_matches_name_label_and_branch_and_ignores_collapse() {
        let s = fixture();
        let c: HashSet<Group> = [proj("/r/consultation")].into();
        assert_eq!(rows(&s, "VET", &c), ["#consultation", "vet partner"]);
        assert_eq!(rows(&s, "elim/squad", &c), ["#consultation", "squad clone"]);
        assert_eq!(
            rows(&s, "consult", &c),
            ["#consultation", "vet partner", "squad clone"]
        );
        assert_eq!(rows(&s, "zzz", &c), Vec::<String>::new());
    }

    #[test]
    fn empty_state_is_placeholder() {
        assert_eq!(
            rows(&State::default(), "", &HashSet::new()),
            ["placeholder"]
        );
    }

    #[test]
    fn glyph_rules() {
        let mut s = sess("a", Group::Global, None);
        assert_eq!(glyph(&s, None), Glyph::Idle);
        assert_eq!(glyph(&s, Some(&st(Activity::Waiting, 0))), Glyph::Waiting);
        assert_eq!(glyph(&s, Some(&st(Activity::Running, 0))), Glyph::Running);
        s.paused = true;
        assert_eq!(glyph(&s, Some(&st(Activity::Running, 0))), Glyph::Paused);
        assert_eq!(
            [Glyph::Running, Glyph::Waiting, Glyph::Idle, Glyph::Paused].map(Glyph::char),
            ['◐', '◎', '●', '○']
        );
    }

    #[test]
    fn sort_cycles() {
        assert_eq!(SortBy::Status.next(), SortBy::Project);
        assert_eq!(SortBy::Project.next(), SortBy::Active);
        assert_eq!(SortBy::Active.next(), SortBy::Status);
    }

    fn dash(
        state: &State,
        statuses: &HashMap<Uuid, Status>,
        filter: &str,
        sort: SortBy,
    ) -> Vec<String> {
        let labels = project_labels(&state.projects);
        dashboard_rows(state, &labels, statuses, filter, sort)
            .into_iter()
            .map(|id| state.session(id).unwrap().name.clone())
            .collect()
    }

    fn dash_fixture() -> (State, HashMap<Uuid, Status>) {
        let mut s = fixture();
        s.sessions.push(sess("asleep", proj("/r/org"), None));
        s.sessions[3].paused = true;
        let mut m = HashMap::new();
        m.insert(s.sessions[0].id, st(Activity::Waiting, 10));
        m.insert(s.sessions[1].id, st(Activity::Idle, 30));
        m.insert(s.sessions[2].id, st(Activity::Running, 20));
        (s, m)
    }

    #[test]
    fn dashboard_status_sort() {
        let (s, m) = dash_fixture();
        assert_eq!(
            dash(&s, &m, "", SortBy::Status),
            ["vet partner", "squad clone", "confluence", "asleep"]
        );
    }

    #[test]
    fn dashboard_project_sort() {
        let (s, m) = dash_fixture();
        assert_eq!(
            dash(&s, &m, "", SortBy::Project),
            ["confluence", "squad clone", "vet partner", "asleep"]
        );
    }

    #[test]
    fn dashboard_active_sort() {
        let (s, m) = dash_fixture();
        assert_eq!(
            dash(&s, &m, "", SortBy::Active),
            ["confluence", "squad clone", "vet partner", "asleep"]
        );
    }

    #[test]
    fn dashboard_filter() {
        let (s, m) = dash_fixture();
        assert_eq!(dash(&s, &m, "org", SortBy::Status), ["asleep"]);
        assert_eq!(dash(&s, &m, "GLOBAL", SortBy::Status), ["confluence"]);
    }

    #[test]
    fn waiting_counts_unpaused_waiting() {
        let (mut s, mut m) = dash_fixture();
        assert_eq!(waiting_count(&s, &m), 1);
        m.insert(s.sessions[3].id, st(Activity::Waiting, 1));
        assert_eq!(waiting_count(&s, &m), 1);
        s.sessions[3].paused = false;
        assert_eq!(waiting_count(&s, &m), 2);
    }
}
