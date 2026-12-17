use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Hash, Debug)]
pub enum Group {
    Global,
    Project(PathBuf),
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Project {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ProjectGroup {
    pub name: String,
}

impl Project {
    pub fn new(path: impl Into<PathBuf>) -> Project {
        Project {
            path: path.into(),
            group: None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Session {
    pub id: Uuid,
    pub name: String,
    pub group: Group,
    pub branch: Option<String>,
    pub base: Option<String>,
    pub worktree: Option<PathBuf>,
    pub created_at: i64,
    pub paused: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct State {
    #[serde(default)]
    pub groups: Vec<ProjectGroup>,
    pub projects: Vec<Project>,
    pub sessions: Vec<Session>,
}

impl Session {
    pub fn tmux_name(&self) -> String {
        format!("kkt-{}", crate::slug::short_id(&self.id))
    }

    pub fn in_place(&self) -> bool {
        matches!(self.group, Group::Project(_)) && self.branch.is_none() && self.worktree.is_some()
    }
}

impl State {
    pub fn load(path: &Path) -> anyhow::Result<State> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)
            .with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("saving {}", path.display()))
    }

    pub fn add_project(&mut self, path: PathBuf, group: Option<String>) -> bool {
        if self.projects.iter().any(|p| p.path == path) {
            return false;
        }
        self.projects.push(Project { path, group });
        true
    }

    pub fn remove_project(&mut self, path: &Path) -> Result<(), &'static str> {
        let group = Group::Project(path.to_path_buf());
        if self.sessions_in(&group).next().is_some() {
            return Err("project has sessions");
        }
        self.projects.retain(|p| p.path != path);
        Ok(())
    }

    pub fn move_project(&mut self, path: &Path, delta: isize) {
        let Some(i) = self.projects.iter().position(|p| p.path == path) else {
            return;
        };
        let group = self.group_of(path).map(String::from);
        let same = |p: &Project| self.group_name(p) == group.as_deref();
        let neighbour = if delta < 0 {
            self.projects[..i].iter().rposition(same)
        } else {
            self.projects[i + 1..]
                .iter()
                .position(same)
                .map(|j| i + 1 + j)
        };
        if let Some(j) = neighbour {
            self.projects.swap(i, j);
        }
    }

    fn group_name<'a>(&self, p: &'a Project) -> Option<&'a str> {
        p.group
            .as_deref()
            .filter(|g| self.groups.iter().any(|x| x.name == *g))
    }

    pub fn group_of(&self, path: &Path) -> Option<&str> {
        let p = self.projects.iter().find(|p| p.path == path)?;
        self.group_name(p)
    }

    pub fn projects_in<'a>(&'a self, group: Option<&'a str>) -> impl Iterator<Item = &'a Project> {
        self.projects
            .iter()
            .filter(move |p| self.group_name(p) == group)
    }

    pub fn add_group(&mut self, name: &str, after: Option<&str>) -> Result<String, &'static str> {
        let name = self.valid_group_name(name, None)?;
        let at = after
            .and_then(|a| self.groups.iter().position(|g| g.name == a))
            .map_or(self.groups.len(), |i| i + 1);
        self.groups.insert(at, ProjectGroup { name: name.clone() });
        Ok(name)
    }

    pub fn rename_group(&mut self, old: &str, new: &str) -> Result<String, &'static str> {
        let new = self.valid_group_name(new, Some(old))?;
        for g in self.groups.iter_mut().filter(|g| g.name == old) {
            g.name = new.clone();
        }
        for p in self
            .projects
            .iter_mut()
            .filter(|p| p.group.as_deref() == Some(old))
        {
            p.group = Some(new.clone());
        }
        Ok(new)
    }

    fn valid_group_name(&self, name: &str, keep: Option<&str>) -> Result<String, &'static str> {
        let name = name.trim().trim_end_matches('/').trim_end();
        if name.is_empty() {
            return Err("a group needs a name");
        }
        if Some(name) != keep && self.groups.iter().any(|g| g.name == name) {
            return Err("a group with that name already exists");
        }
        Ok(name.to_string())
    }

    pub fn remove_group(&mut self, name: &str) -> Result<(), &'static str> {
        if self.projects_in(Some(name)).next().is_some() {
            return Err("group has projects");
        }
        self.groups.retain(|g| g.name != name);
        Ok(())
    }

    pub fn move_group(&mut self, name: &str, delta: isize) {
        let Some(i) = self.groups.iter().position(|g| g.name == name) else {
            return;
        };
        let j = i as isize + delta.signum();
        if j >= 0 && (j as usize) < self.groups.len() {
            self.groups.swap(i, j as usize);
        }
    }

    pub fn set_group(&mut self, path: &Path, group: Option<String>) {
        let Some(i) = self.projects.iter().position(|p| p.path == path) else {
            return;
        };
        let mut p = self.projects.remove(i);
        p.group = group;
        self.projects.push(p);
    }

    pub fn move_session(&mut self, id: Uuid, delta: isize) {
        let Some(i) = self.sessions.iter().position(|s| s.id == id) else {
            return;
        };
        let group = self.sessions[i].group.clone();
        let neighbour = if delta < 0 {
            self.sessions[..i].iter().rposition(|s| s.group == group)
        } else {
            self.sessions[i + 1..]
                .iter()
                .position(|s| s.group == group)
                .map(|j| i + 1 + j)
        };
        if let Some(j) = neighbour {
            self.sessions.swap(i, j);
        }
    }

    pub fn rename(&mut self, id: Uuid, name: String) {
        if let Some(s) = self.session_mut(id) {
            s.name = name;
        }
    }

    pub fn session(&self, id: Uuid) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    pub fn session_mut(&mut self, id: Uuid) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    pub fn remove_session(&mut self, id: Uuid) {
        self.sessions.retain(|s| s.id != id);
    }

    pub fn sessions_in<'a>(&'a self, g: &'a Group) -> impl Iterator<Item = &'a Session> {
        self.sessions.iter().filter(move |s| &s.group == g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(name: &str, group: Group) -> Session {
        Session {
            id: Uuid::new_v4(),
            name: name.into(),
            group,
            branch: None,
            base: None,
            worktree: None,
            created_at: 0,
            paused: false,
        }
    }

    fn p(s: &str) -> Group {
        Group::Project(PathBuf::from(s))
    }

    fn names(st: &State) -> Vec<&str> {
        st.sessions.iter().map(|s| s.name.as_str()).collect()
    }

    #[test]
    fn roundtrip_atomic() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let mut st = State::default();
        st.add_project("/r/app".into(), None);
        st.sessions.push(session("a", p("/r/app")));
        st.sessions.push(session("g", Group::Global));
        st.save(&path).unwrap();
        assert_eq!(State::load(&path).unwrap(), st);
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, vec![std::ffi::OsString::from("state.json")]);
    }

    #[test]
    fn missing_state_is_empty() {
        assert_eq!(
            State::load(Path::new("/nonexistent/state.json")).unwrap(),
            State::default()
        );
    }

    #[test]
    fn move_session_skips_other_groups() {
        let mut st = State {
            sessions: vec![
                session("a", p("/p1")),
                session("x", p("/p2")),
                session("b", p("/p1")),
            ],
            ..Default::default()
        };
        let b = st.sessions[2].id;
        st.move_session(b, -1);
        assert_eq!(names(&st), ["b", "x", "a"]);
        st.move_session(b, -1);
        assert_eq!(names(&st), ["b", "x", "a"]);
    }

    #[test]
    fn move_project_bounds() {
        let mut st = State::default();
        for d in ["/a", "/b", "/c"] {
            st.add_project(d.into(), None);
        }
        let order = |st: &State| {
            st.projects
                .iter()
                .map(|p| p.path.clone())
                .collect::<Vec<_>>()
        };
        st.move_project(Path::new("/a"), -1);
        assert_eq!(order(&st), [PathBuf::from("/a"), "/b".into(), "/c".into()]);
        st.move_project(Path::new("/a"), 1);
        assert_eq!(order(&st), [PathBuf::from("/b"), "/a".into(), "/c".into()]);
    }

    #[test]
    fn remove_project_refuses_when_sessions() {
        let mut st = State::default();
        st.add_project("/a".into(), None);
        st.sessions.push(session("s", p("/a")));
        assert_eq!(
            st.remove_project(Path::new("/a")),
            Err("project has sessions")
        );
        let id = st.sessions[0].id;
        st.remove_session(id);
        assert_eq!(st.remove_project(Path::new("/a")), Ok(()));
        assert!(st.projects.is_empty());
    }

    #[test]
    fn add_project_dedupes() {
        let mut st = State::default();
        assert!(st.add_project("/a".into(), None));
        assert!(!st.add_project("/a".into(), None));
        assert_eq!(st.projects.len(), 1);
    }

    fn grouped() -> State {
        let mut st = State::default();
        for d in ["/a", "/b", "/c", "/d"] {
            st.add_project(d.into(), None);
        }
        st
    }

    fn order(st: &State) -> Vec<&str> {
        st.projects
            .iter()
            .map(|p| p.path.to_str().unwrap())
            .collect()
    }

    #[test]
    fn add_group_validates_and_places_after() {
        let mut st = State::default();
        assert_eq!(st.add_group(" work/ ", None), Ok("work".into()));
        assert_eq!(st.add_group("personal", None), Ok("personal".into()));
        assert_eq!(st.add_group("mid", Some("work")), Ok("mid".into()));
        assert_eq!(
            st.add_group("work", None),
            Err("a group with that name already exists")
        );
        assert_eq!(st.add_group(" / ", None), Err("a group needs a name"));
        let names: Vec<&str> = st.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["work", "mid", "personal"]);
    }

    #[test]
    fn set_group_appends_to_the_end_of_the_group() {
        let mut st = grouped();
        st.add_group("g", None).unwrap();
        st.set_group(Path::new("/c"), Some("g".into()));
        st.set_group(Path::new("/a"), Some("g".into()));
        assert_eq!(order(&st), ["/b", "/d", "/c", "/a"]);
        let in_g: Vec<_> = st.projects_in(Some("g")).map(|p| p.path.clone()).collect();
        assert_eq!(in_g, [PathBuf::from("/c"), "/a".into()]);
        assert_eq!(st.group_of(Path::new("/a")), Some("g"));
        st.set_group(Path::new("/c"), None);
        assert_eq!(st.group_of(Path::new("/c")), None);
    }

    #[test]
    fn move_project_stays_inside_its_group() {
        let mut st = grouped();
        st.add_group("g", None).unwrap();
        st.set_group(Path::new("/b"), Some("g".into()));
        st.set_group(Path::new("/d"), Some("g".into()));
        assert_eq!(order(&st), ["/a", "/c", "/b", "/d"]);
        st.move_project(Path::new("/d"), -1);
        assert_eq!(order(&st), ["/a", "/c", "/d", "/b"]);
        st.move_project(Path::new("/d"), -1);
        assert_eq!(order(&st), ["/a", "/c", "/d", "/b"]);
        st.move_project(Path::new("/c"), -1);
        assert_eq!(order(&st), ["/c", "/a", "/d", "/b"]);
    }

    #[test]
    fn rename_group_carries_its_projects() {
        let mut st = grouped();
        st.add_group("old", None).unwrap();
        st.add_group("other", None).unwrap();
        st.set_group(Path::new("/a"), Some("old".into()));
        assert_eq!(
            st.rename_group("old", "other"),
            Err("a group with that name already exists")
        );
        assert_eq!(st.rename_group("old", "old/"), Ok("old".into()));
        assert_eq!(st.rename_group("old", "new"), Ok("new".into()));
        assert_eq!(st.group_of(Path::new("/a")), Some("new"));
        assert_eq!(st.groups[0].name, "new");
    }

    #[test]
    fn remove_group_only_when_empty_and_move_group_bounds() {
        let mut st = grouped();
        st.add_group("x", None).unwrap();
        st.add_group("y", None).unwrap();
        st.set_group(Path::new("/a"), Some("x".into()));
        assert_eq!(st.remove_group("x"), Err("group has projects"));
        st.move_group("x", 1);
        st.move_group("x", 1);
        let names: Vec<&str> = st.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["y", "x"]);
        st.set_group(Path::new("/a"), None);
        assert_eq!(st.remove_group("x"), Ok(()));
        assert_eq!(st.groups.len(), 1);
    }

    #[test]
    fn old_state_without_groups_loads() {
        let st: State =
            serde_json::from_str(r#"{"projects":[{"path":"/a"}],"sessions":[]}"#).unwrap();
        assert!(st.groups.is_empty());
        assert_eq!(st.projects[0].group, None);
    }

    #[test]
    fn rename_and_lookup() {
        let mut st = State::default();
        st.sessions.push(session("old", Group::Global));
        let id = st.sessions[0].id;
        st.rename(id, "new".into());
        assert_eq!(st.session(id).unwrap().name, "new");
    }

    #[test]
    fn tmux_name_from_uuid() {
        let mut s = session("a", Group::Global);
        s.id = Uuid::parse_str("1a2b3c4d-0000-4000-8000-000000000000").unwrap();
        assert_eq!(s.tmux_name(), "kkt-1a2b3c4d");
    }
}
