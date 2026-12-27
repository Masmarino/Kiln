use super::super::avis::{Side, tests::reading};
use super::*;
use serde_json::json;

fn stamped(lines: &[&str]) -> String {
    (lines.iter())
        .map(|l| format!("2026-12-23T15:39:02.1524667Z {l}\r\n"))
        .collect()
}

#[test]
fn a_log_is_reduced_to_what_failed() {
    let mut lines = vec![
        "##[group]Run actions/checkout@v4",
        "##[endgroup]",
        "Fetching the error pages",
        "##[group]Run cargo test",
        "shell: bash",
        "##[endgroup]",
    ];
    lines.extend(["test a::error_codes ... ok"; 300]);
    lines.extend([
        "\u{1b}[31mthread 'x' panicked at src/a.rs:6:1:\u{1b}[0m",
        "assertion failed: 1 == 2",
    ]);
    lines.extend(["test result: ok. 4 passed; 0 failed"; 300]);
    lines.extend([
        "##[error]Process completed with exit code 101.",
        "Post job cleanup.",
        "fatal: error de rangement",
    ]);
    let (useful, less) = excerpt(&format!("\u{feff}{}", stamped(&lines)), 3_000);
    assert!(less);
    assert!(useful.starts_with("Run cargo test\n"), "{useful}");
    assert!(useful.contains("\nthread 'x' panicked at src/a.rs:6:1:\nassertion failed: 1 == 2\n"));
    assert!(useful.ends_with("Process completed with exit code 101."));
    assert!(useful.contains("[…]") && !useful.contains("rangement") && !useful.contains('\u{1b}'));
    assert!(useful.chars().count() < 3_100, "{}", useful.len());
    // Un journal court reste entier.
    assert_eq!(excerpt("un\ndeux", 100), ("un\ndeux".into(), false));
    assert_eq!(excerpt("", 100), (String::new(), false));
}

#[test]
fn counts_tell_failures_from_successes() {
    for line in [
        "10 failed, 3 passed",
        "test result: FAILED. 370 passed; 1 failed",
        "error[E0308]: mismatched types",
        " ✕ ajoute la remise (3 ms)",
        "src/a.ts(3,1): error TS2322: Type",
    ] {
        assert!(telling(line), "{line}");
    }
    for line in [
        "test result: ok. 3 passed; 0 failed",
        "Found 0 errors",
        "test error_codes ... ok",
        "Compiling",
    ] {
        assert!(!telling(line), "{line}");
    }
}

#[test]
fn failing_checks_are_read() {
    let run = |name: &str, end: &str| {
        json!({"databaseId": 7, "name": name, "status": "COMPLETED", "conclusion": end,
        "checkSuite": {"app": {"slug": "github-actions"}, "workflowRun": {"workflow": {"name": "CI"}}},
        "annotations": {"nodes": [
            {"path": "a.js", "annotationLevel": "FAILURE", "message": "Faux", "location": {"start": {"line": 3}}},
            {"path": "a.js", "annotationLevel": "WARNING", "message": "Vieux", "location": {"start": {"line": 1}}},
            {"path": ".github", "annotationLevel": "FAILURE", "message": "Process completed with exit code 1.", "location": {"start": {"line": 1}}}]}})
    };
    let pull = json!({"commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
        run("test", "FAILURE"), run("lint", "SUCCESS"),
        {"context": "couverture", "state": "FAILURE", "description": "80 %"},
        {"name": "lent", "status": "IN_PROGRESS", "conclusion": null}]}}}}]}});
    let (failed, pending) = failures(&pull);
    assert!(pending);
    assert_eq!(
        failed,
        [
            Failure {
                name: "CI / test".into(),
                job: Some(7),
                detail: "a.js, ligne 3 : Faux".into()
            },
            Failure {
                name: "couverture".into(),
                job: None,
                detail: "80 %".into()
            },
        ]
    );
    assert_eq!(
        failures(&json!({})),
        (Vec::new(), false),
        "sans aucun contrôle"
    );
}

#[test]
fn the_request_quotes_what_was_chosen() {
    let mut reading = reading();
    reading.failures = vec![Failure {
        name: "CI / test".into(),
        job: Some(7),
        detail: String::new(),
    }];
    reading.branch = "remise".into();
    reading.threads[0].side = Side::New;
    // Le texte d'une personne extérieure n'est jamais coché d'avance ; un simple merci non plus.
    let proposed = items(&reading);
    let checked: Vec<&Item> = proposed.iter().filter(|i| i.1).map(|i| &i.0).collect();
    assert_eq!(checked, [&Item::Check(0)]);
    assert!(proposed.contains(&(Item::Thread("T".into()), false)));

    let all: BTreeSet<Item> = [Item::Check(0), Item::Thread("T".into())].into();
    let log = |_| Ok("```\nerreur : faux\n```".to_owned());
    let brief = brief_with(&reading, &all, log).unwrap();
    assert!(
        brief
            .prompt
            .starts_with("Corrige la pull request #7 : Total\n")
    );
    // Le journal ne peut pas fermer sa barrière.
    assert!(brief.prompt.contains("````\n```\nerreur : faux\n```\n````"));
    assert!(brief.prompt.contains("## Discussion sur a.txt"));
    assert!(brief.prompt.contains("lea :\nPourquoi ?"));
    assert_eq!((brief.author.as_str(), brief.member), ("lea", false));
    assert!(brief.hidden && !brief.cut);
    let Origin::Pull(pull, start) = brief.origin else {
        panic!("une pull request");
    };
    assert_eq!(pull.url.as_deref(), Some("https://github.com/a/b/pull/7"));
    assert_eq!(
        (pull.branch.as_str(), start.commit.as_str()),
        ("remise", "tete")
    );

    // Un journal perdu se dit ; rien de choisi ou une copie du dépôt : pas de demande.
    let lost = brief_with(&reading, &all, |_| Err("HTTP 410".into())).unwrap();
    assert!(lost.prompt.contains("journal illisible : HTTP 410"));
    assert!(brief_with(&reading, &BTreeSet::new(), log).is_err());
    let long = brief_with(&reading, &all, |_| Ok("erreur é\n".repeat(20_000))).unwrap();
    assert!(long.prompt.chars().count() < 12_000);
    reading.locked = Some("copie".into());
    assert_eq!(brief_with(&reading, &all, log), Err("copie".into()));
}
