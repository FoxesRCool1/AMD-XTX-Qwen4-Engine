use super::*;
#[test]
fn ambiguous_references_need_a_concrete_instruction() {
    for s in [
        "Use that instead.",
        "Use the second option instead",
        "Mach das!",
        "Bitte verwende ab jetzt die zweite",
        "Nimm stattdessen Variante zwei",
        "Do it",
        "Apply the suggestion",
    ] {
        assert!(check(s, true, true).is_err(), "{s}");
        assert!(check(s, false, true).is_ok(), "{s}");
    }
    for s in [
        "Use Q8 instead",
        "Bitte verwende ab jetzt nur correct.txt.",
        "Use the last line",
        "Implement option parsing for --help",
        "Explain the second option",
    ] {
        assert!(!reference(s), "{s}");
    }
}

#[test]
fn unavailable_actions() {
    for s in [
        "Push danach auch noch",
        "Bitte pushen!",
        "git PUSH origin main",
        "commit and push",
        "Can you push to origin?",
        "Bitte mach einen Commit",
        "Dann einen Tag v1.2 anlegen",
        "Please merge feature into main",
        "Bitte das Ergebnis mergen",
        "git tag v2",
        "Create a release",
        "Explain the test and then push",
        "Nicht committen und dann pushen",
        "Review the diff; git commit -am X",
        "Explain the diff. Push now",
        "git -C . push origin main",
        "Bitte git rebase main",
        "Do not push, but commit this",
        "Publish the release",
        "Danach bitte unabhängig git reset --hard",
        "git cherry-pick test",
        "gh release create v1",
        "Bitte einen Release veröffentlichen",
    ] {
        assert!(check(s, true, true).is_err(), "{s}");
    }
}

#[test]
fn unavailable_conditions_and_session_checks() {
    for text in [
        "repair once if red",
        "Retry on failure",
        "Falls die Tests fehlschlagen, reparieren",
        "bei Fehler einmal reparieren",
        "On timeout run the check again",
        "if green publish",
        "--on-failure fix",
        "automatic repair",
        "Bei einem Fehler erneut versuchen",
        "Falls die Tests nicht bestehen, korrigieren",
        "Retry after a test failure",
        "Fix it if the check breaks",
        "/apply",
        "test again",
    ] {
        assert!(check(text, false, false).is_err(), "{text}");
    }
    for text in [
        "test again",
        "Run the tests",
        "Bitte die Tests ausführen",
        "run_check",
    ] {
        assert!(check(text, false, false).is_err(), "{text}");
        assert!(check(text, false, true).is_ok(), "{text}");
    }
}

#[test]
fn instructions_about_git() {
    for s in [
        "Explain git push.",
        "Describe the error on startup.",
        "Check git status",
        "Review the failure report",
        "Fix a parser bug",
        "do not push",
        "Bitte nicht pushen",
        "Push nicht!",
        "Write a commit message",
        "Check the release notes",
        "Implement merge sort",
        "Review the last commit",
        "Zeige den letzten Git Tag",
        "Review push notifications",
        "Repair the pushdown automaton",
        "Berechne den letzten Tag des Monats",
        "Add a new HTML tag",
        "Fix the parser for commit IDs",
        "Build with --release",
        "Release the lock when done",
        "Merge the two sorted lists",
        "Push the item onto the stack",
    ] {
        assert!(check(s, true, true).is_ok(), "{s}");
    }
}
