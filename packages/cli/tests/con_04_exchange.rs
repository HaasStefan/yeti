mod common;

use common::Fixture;

#[test]
fn con_04_rejects_invalid_commands_before_connection() {
    let fixture = Fixture::new();
    for args in [
        &["sync", "--revision", "--help"][..],
        &["sync", "--accel", "tcg"],
        &["vm", "list"],
        &["vm", "--", "exec", "fix"],
        &["vm", "--", "create", "repo", "main", "../bad"],
        &["vm", "--", "remove", "fix", "--force"],
        &["exec", "fix", "--"],
        &["exec", "fix", "git", "status"],
        &["export", "fix", "-x"],
        &["export", "fix", "refs/heads/main"],
        &["export", "fix", "../name"],
    ] {
        let failure = fixture.run(args, 2);
        assert_eq!(failure["error"], "invalid");
        assert_eq!(failure["retry"], "never");
    }
    assert!(!fixture.home.exists());
}

#[test]
fn con_04_requires_running_guest() {
    let fixture = Fixture::new();
    for args in [
        &["sync", "--revision", "topic/dev", "--include-dirty"][..],
        &[
            "vm", "--name", "review", "--", "create", "repo", "main", "fix",
        ],
        &["vm", "--", "list"],
        &["vm", "--", "remove", "fix", "--retain"],
        &["exec", "fix", "--", "printf", "%s", "--name", ""],
        &["export", "fix", "review/fix"],
    ] {
        let failure = fixture.run(args, 4);
        assert_eq!(failure["version"], 1);
        assert_eq!(failure["error"], "not_found");
    }
}
