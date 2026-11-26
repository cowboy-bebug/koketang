use uuid::Uuid;

const MAX: usize = 50;

pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c.to_ascii_lowercase());
        } else {
            gap = true;
        }
    }
    if let Some((key, rest)) = out.split_once('-')
        && !key.is_empty()
        && key.bytes().all(|b| b.is_ascii_alphabetic())
        && rest
            .split('-')
            .next()
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        out = format!("{}-{rest}", key.to_ascii_uppercase());
    }
    out.truncate(MAX);
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "session".to_string()
    } else {
        out.to_string()
    }
}

pub fn branch_name(prefix: &str, name: &str, exists: impl Fn(&str) -> bool) -> String {
    let base = format!("{prefix}{}", slugify(name));
    if !exists(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|b| !exists(b))
        .unwrap()
}

pub fn short_id(id: &Uuid) -> String {
    id.simple().to_string()[..8].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slugify("vet partner"), "vet-partner");
        assert_eq!(
            slugify("  Fix: \"quotes\" & $HOME/path  "),
            "fix-quotes-home-path"
        );
        assert_eq!(slugify("蟹 crab 🦀"), "crab");
        assert_eq!(slugify("🦀🦀"), "session");
        assert_eq!(slugify("a--b__c"), "a-b-c");
        assert_eq!(slugify(&"x".repeat(80)).len(), 50);
        assert!(!slugify(&format!("{}-b", "a".repeat(49))).ends_with('-'));
    }

    #[test]
    fn leading_ticket_keys_stay_uppercase() {
        assert_eq!(
            slugify("EZ-89311 dictation double words"),
            "EZ-89311-dictation-double-words"
        );
        assert_eq!(slugify("ez-89311: Fix it"), "EZ-89311-fix-it");
        assert_eq!(slugify("chore bump go"), "chore-bump-go");
        assert_eq!(slugify("fix EZ-1 thing"), "fix-ez-1-thing");
        assert_eq!(slugify("v2-beta plan"), "v2-beta-plan");
        assert_eq!(
            branch_name("whisper/el/", "EZ-89311 dictation", |_| false),
            "whisper/el/EZ-89311-dictation"
        );
    }

    #[test]
    fn branch_collisions() {
        let taken = ["me/vet-partner", "me/vet-partner-2"];
        let exists = |b: &str| taken.contains(&b);
        assert_eq!(
            branch_name("me/", "vet partner", exists),
            "me/vet-partner-3"
        );
        assert_eq!(branch_name("", "new thing", |_| false), "new-thing");
    }

    #[test]
    fn short_id_is_eight_hex() {
        let id = Uuid::parse_str("1a2b3c4d-0000-4000-8000-000000000000").unwrap();
        assert_eq!(short_id(&id), "1a2b3c4d");
    }
}
