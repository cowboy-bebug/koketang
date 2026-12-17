use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use uuid::Uuid;

use crate::state::{Group, Project, Session, State};
use crate::status::{Activity, Status};

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    ProjectGroup {
        name: String,
        collapsed: bool,
        projects: usize,
    },
    Heading {
        group: Group,
        label: String,
        collapsed: bool,
        nested: bool,
    },
    Session(Uuid),
    Killed(Uuid),
    Placeholder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Running,
    Waiting,
    Idle,
    Paused,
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

    pub fn rank(self) -> u8 {
        match self {
            Glyph::Waiting => 0,
            Glyph::Running => 1,
            Glyph::Idle => 2,
            Glyph::Paused => 3,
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

pub fn matches(
    state: &State,
    s: &Session,
    labels: &HashMap<PathBuf, String>,
    filter: &str,
) -> bool {
    if filter.is_empty() {
        return true;
    }
    let f = filter.to_lowercase();
    let in_group = match &s.group {
        Group::Project(p) => state
            .group_of(p)
            .is_some_and(|g| g.to_lowercase().contains(&f)),
        Group::Global => false,
    };
    s.name.to_lowercase().contains(&f)
        || group_label(&s.group, labels).to_lowercase().contains(&f)
        || in_group
        || s.branch
            .as_deref()
            .is_some_and(|b| b.to_lowercase().contains(&f))
}

pub fn home_rows(
    state: &State,
    labels: &HashMap<PathBuf, String>,
    filter: &str,
    collapsed: &HashSet<Group>,
    folded: &HashSet<String>,
) -> Vec<Row> {
    if state.projects.is_empty() && state.sessions.is_empty() && state.groups.is_empty() {
        return vec![Row::Placeholder];
    }
    let filtering = !filter.is_empty();
    let section = |out: &mut Vec<Row>, g: Group, nested: bool| {
        let shown: Vec<Uuid> = state
            .sessions
            .iter()
            .filter(|s| s.group == g && matches(state, s, labels, filter))
            .map(|s| s.id)
            .collect();
        let hide = match g {
            Group::Global => shown.is_empty(),
            Group::Project(_) => filtering && shown.is_empty(),
        };
        if hide {
            return;
        }
        let is_collapsed = !filtering && collapsed.contains(&g);
        out.push(Row::Heading {
            label: group_label(&g, labels),
            group: g,
            collapsed: is_collapsed,
            nested,
        });
        if !is_collapsed {
            out.extend(shown.into_iter().map(Row::Session));
        }
    };
    let mut out = Vec::new();
    section(&mut out, Group::Global, false);
    for p in state.projects_in(None) {
        section(&mut out, Group::Project(p.path.clone()), false);
    }
    for g in &state.groups {
        let mut inner = Vec::new();
        let mut projects = 0;
        for p in state.projects_in(Some(&g.name)) {
            projects += 1;
            section(&mut inner, Group::Project(p.path.clone()), true);
        }
        if filtering && inner.is_empty() {
            continue;
        }
        let is_folded = !filtering && folded.contains(&g.name);
        out.push(Row::ProjectGroup {
            name: g.name.clone(),
            collapsed: is_folded,
            projects,
        });
        if !is_folded {
            out.extend(inner);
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

pub fn dashboard_rows(state: &State, labels: &HashMap<PathBuf, String>, filter: &str) -> Vec<Uuid> {
    state
        .sessions
        .iter()
        .filter(|s| matches(state, s, labels, filter))
        .map(|s| s.id)
        .collect()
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
            conversations: vec![],
        }
    }

    fn fixture() -> State {
        State {
            groups: vec![],
            projects: vec![Project::new("/r/consultation"), Project::new("/r/org")],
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
                Row::ProjectGroup {
                    name,
                    collapsed,
                    projects,
                } => match collapsed {
                    true => format!("▸{name}/ ({projects})"),
                    false => format!("{name}/"),
                },
                Row::Heading {
                    label,
                    collapsed,
                    nested,
                    ..
                } => format!(
                    "{}{}{label}",
                    if *nested { "  " } else { "" },
                    if *collapsed { "▸" } else { "#" }
                ),
                Row::Session(id) => state.session(*id).unwrap().name.clone(),
                Row::Placeholder => "placeholder".into(),
                Row::Killed(_) => "killed".into(),
            })
            .collect()
    }

    fn rows(state: &State, filter: &str, collapsed: &HashSet<Group>) -> Vec<String> {
        folded_rows(state, filter, collapsed, &HashSet::new())
    }

    fn folded_rows(
        state: &State,
        filter: &str,
        collapsed: &HashSet<Group>,
        folded: &HashSet<String>,
    ) -> Vec<String> {
        let labels = project_labels(&state.projects);
        shape(&home_rows(state, &labels, filter, collapsed, folded), state)
    }

    fn grouped() -> State {
        let mut s = fixture();
        s.projects.push(Project::new("/r/dotfiles"));
        s.add_group("work", None).unwrap();
        s.add_group("personal", None).unwrap();
        s.set_group(Path::new("/r/consultation"), Some("work".into()));
        s.set_group(Path::new("/r/org"), Some("personal".into()));
        s
    }

    #[test]
    fn ungrouped_projects_come_before_groups_in_their_order() {
        assert_eq!(
            rows(&grouped(), "", &HashSet::new()),
            [
                "#global",
                "confluence",
                "#dotfiles",
                "work/",
                "  #consultation",
                "vet partner",
                "squad clone",
                "personal/",
                "  #org",
            ]
        );
    }

    #[test]
    fn folded_group_hides_its_projects_and_counts_them() {
        let folded: HashSet<String> = ["work".to_string()].into();
        assert_eq!(
            folded_rows(&grouped(), "", &HashSet::new(), &folded),
            [
                "#global",
                "confluence",
                "#dotfiles",
                "▸work/ (1)",
                "personal/",
                "  #org"
            ]
        );
    }

    #[test]
    fn empty_groups_show_until_filtering() {
        let mut s = grouped();
        s.add_group("empty", None).unwrap();
        assert_eq!(rows(&s, "", &HashSet::new()).last().unwrap(), "empty/");
        assert_eq!(
            rows(&s, "squad", &HashSet::new()),
            ["work/", "  #consultation", "squad clone"]
        );
    }

    #[test]
    fn filter_matches_group_names_and_ignores_folds() {
        let folded: HashSet<String> = ["work".to_string()].into();
        assert_eq!(
            folded_rows(&grouped(), "WOR", &HashSet::new(), &folded),
            ["work/", "  #consultation", "vet partner", "squad clone"]
        );
    }

    #[test]
    fn a_project_pointing_at_a_missing_group_is_ungrouped() {
        let mut s = fixture();
        s.projects[1].group = Some("gone".into());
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
    fn groups_alone_are_not_a_placeholder() {
        let mut s = State::default();
        s.add_group("personal", None).unwrap();
        assert_eq!(rows(&s, "", &HashSet::new()), ["personal/"]);
    }

    #[test]
    fn labels_disambiguate() {
        let l = project_labels(&[
            Project::new("/a/app"),
            Project::new("/b/app"),
            Project::new("/c/web"),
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

    fn dash(state: &State, filter: &str) -> Vec<String> {
        let labels = project_labels(&state.projects);
        dashboard_rows(state, &labels, filter)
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
    fn dashboard_filter() {
        let (s, _) = dash_fixture();
        assert_eq!(dash(&s, "org"), ["asleep"]);
        assert_eq!(dash(&s, "GLOBAL"), ["confluence"]);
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
