use super::*;

fn rel(path: &str) -> RelPath {
    RelPath(path.split('/').filter(|p| !p.is_empty()).map(Name::from).collect())
}

/// Splits a full path at its top, `/` or a drive, the way a scan of the whole
/// disk would.
fn split(full: &str) -> (&str, &str) {
    let at = full.find('/').map_or(full.len(), |i| i + 1);
    full.split_at(at)
}

fn label(root: &str, path: &str, kind: Kind) -> Option<&'static str> {
    guess(root, &rel(path), kind).map(|c| c.label)
}

/// Each case is a full path and the expected label. A trailing `!` marks a
/// file.
pub(super) fn check(cases: &[(&str, Option<&str>)]) {
    for &(case, expected) in cases {
        let (full, kind) = match case.strip_suffix('!') {
            Some(full) => (full, Kind::File),
            None => (case, Kind::Dir),
        };
        let (root, path) = split(full);
        assert_eq!(label(root, path, kind), expected, "{case}");
    }
}

#[test]
fn every_rule_is_short_and_reachable() {
    for rule in TABLES.iter().flat_map(|table| table.iter()) {
        let Cause { label: name, hint } = rule.cause;
        assert!(name.len() <= 24, "label too long: {name}");
        assert!(hint.ends_with('.') && !hint.contains(". "), "not one sentence: {hint}");
        let (root, path) = split(rule.example);
        let kind = if rule.file { Kind::File } else { Kind::Dir };
        let example = rel(path);
        assert!(rule.matches(&components(root, &example), kind).is_some(), "{}", rule.pattern);
        assert_eq!(label(root, path, kind), Some(name), "{}", rule.pattern);
    }
}

#[test]
fn the_scan_root_is_part_of_the_path() {
    let expected = Some("npm packages");
    assert_eq!(label("/", "home/demo/app/node_modules", Kind::Dir), expected);
    assert_eq!(label(r"C:\dev\app", "node_modules", Kind::Dir), expected);
    assert_eq!(label(r"\\?\C:\dev", "node_modules/x", Kind::Dir), expected);
    assert_eq!(label("/home/demo/.cargo", "registry", Kind::Dir), Some("cargo registry"));
    assert_eq!(label("/home/demo", "", Kind::Dir), None);
    assert_eq!(label("", "", Kind::Dir), None);
}

#[test]
fn what_is_true_for_every_row_is_no_guess() {
    assert_eq!(label("/tmp", "x", Kind::Dir), None);
    assert_eq!(label("/home/demo/app/node_modules", "", Kind::Dir), None);
    assert_eq!(label("/home/demo/app/node_modules/", "left-pad", Kind::Dir), None);
    // A match further down still says something.
    assert_eq!(label("/tmp", "app/node_modules", Kind::Dir), Some("npm packages"));
}

#[test]
fn only_whole_components_match() {
    check(&[
        ("/src/node_modules", Some("npm packages")),
        ("/src/Node_Modules/x", Some("npm packages")),
        ("/src/my_node_modules_backup", None),
        ("/src/node_modules.old", None),
        ("/src/node_modules!", None),
    ]);
}

#[test]
fn names_need_not_be_unicode() {
    let name = Name::from_bytes(*b"\xff\xfe");
    let path = RelPath(vec!["node_modules".into(), name.clone()]);
    assert_eq!(guess("/", &path, Kind::Dir).map(|c| c.label), Some("npm packages"));
    assert_eq!(guess("/", &RelPath(vec![name]), Kind::File), None);
}

#[test]
fn the_deepest_match_wins() {
    check(&[
        ("/app/node_modules/x/target/debug", Some("Rust build output")),
        ("/app/target/debug/node_modules", Some("npm packages")),
    ]);
}
