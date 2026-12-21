#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    New,
    Rename,
    Shell,
    Diff,
    Pause,
    Restart,
    Kill,
    AddProject,
    RemoveProject,
    NewGroup,
    MoveProject,
    Filter,
    Todos,
    Help,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Navigate,
    Sessions,
    Projects,
    General,
}

pub struct Binding {
    pub key: char,
    pub action: Action,
    pub section: Section,
    pub help: &'static str,
}

const fn bind(key: char, action: Action, section: Section, help: &'static str) -> Binding {
    Binding {
        key,
        action,
        section,
        help,
    }
}

pub const BINDINGS: &[Binding] = &[
    bind('n', Action::New, Section::Sessions, "new session"),
    bind('r', Action::Rename, Section::Sessions, "rename"),
    bind('s', Action::Shell, Section::Sessions, "shell in its folder"),
    bind(
        'v',
        Action::Diff,
        Section::Sessions,
        "full diff against the base",
    ),
    bind('p', Action::Pause, Section::Sessions, "pause or resume"),
    bind('R', Action::Restart, Section::Sessions, "restart Claude"),
    bind('x', Action::Kill, Section::Sessions, "kill"),
    bind('A', Action::AddProject, Section::Projects, "add a project"),
    bind(
        'D',
        Action::RemoveProject,
        Section::Projects,
        "remove if empty",
    ),
    bind('N', Action::NewGroup, Section::Projects, "new group"),
    bind(
        'm',
        Action::MoveProject,
        Section::Projects,
        "move to a group",
    ),
    bind('t', Action::Todos, Section::Sessions, "the project's todos"),
    bind('/', Action::Filter, Section::Navigate, "filter sessions"),
    bind('?', Action::Help, Section::General, "this help"),
    bind(
        'Q',
        Action::Quit,
        Section::General,
        "quit (sessions keep going)",
    ),
];

pub const NAVIGATION: &[char] = &['j', 'k', 'h', 'l', 'g', 'G', 'J', 'K', 'q'];

pub fn action(key: char) -> Option<Action> {
    BINDINGS.iter().find(|b| b.key == key).map(|b| b.action)
}

pub fn key(action: Action) -> char {
    BINDINGS
        .iter()
        .find(|b| b.action == action)
        .map_or('?', |b| b.key)
}

pub fn label(action: Action) -> String {
    key(action).to_string()
}

pub fn help(section: Section) -> impl Iterator<Item = (String, &'static str)> {
    BINDINGS
        .iter()
        .filter(move |b| b.section == section)
        .map(|b| (b.key.to_string(), b.help))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_one_key_that_navigation_does_not_use() {
        for (i, b) in BINDINGS.iter().enumerate() {
            assert!(
                !NAVIGATION.contains(&b.key),
                "{} is a navigation key",
                b.key
            );
            assert!(!b.key.is_ascii_digit(), "{} switches tabs", b.key);
            for other in &BINDINGS[i + 1..] {
                assert_ne!(b.key, other.key, "{:?} and {:?}", b.action, other.action);
                assert_ne!(b.action, other.action, "{:?} is bound twice", b.action);
            }
        }
    }

    #[test]
    fn keys_and_actions_look_each_other_up() {
        assert_eq!(action('n'), Some(Action::New));
        assert_eq!(action('j'), None);
        assert_eq!(key(Action::Quit), 'Q');
        assert_eq!(label(Action::Filter), "/");
        let general: Vec<_> = help(Section::General).collect();
        assert_eq!(general[0], ("?".to_string(), "this help"));
        assert_eq!(general.len(), 2);
    }
}
