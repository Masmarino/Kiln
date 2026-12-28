use super::*;
use std::cell::RefCell;

pub(in crate::github) fn address() -> Address {
    Address::parse("https://github.com/a/b/pull/7").unwrap()
}

pub(in crate::github) fn answer() -> Value {
    let person = |login: &str, link: &str, at: &str, body: &str| json!({"author": {"login": login}, "authorAssociation": link, "createdAt": at, "body": body});
    let mut minimized = person("spam", "NONE", "2026-01-01T00:00:00Z", "pub");
    minimized["isMinimized"] = json!(true);
    let review = |login: &str, at: &str, body: &str, state: &str| {
        let mut review = person(login, "MEMBER", at, body);
        review["state"] = json!(state);
        review
    };
    let mut line = person(
        "lea",
        "NONE",
        "2026-01-02T00:00:00Z",
        "Pourquoi ?<!-- x -->",
    );
    line["diffHunk"] = json!("@@ -1,4 +1,4 @@\n un\n deux\n-trois\n+TROIS");
    let mut item = person("lea", "NONE", "2026-01-01T00:00:00Z", "Corrige");
    for (key, value) in [
        ("id", json!("PR")),
        ("title", json!("Total")),
        ("state", json!("OPEN")),
        ("baseRefOid", json!("base")),
        ("headRefOid", json!("tete")),
        (
            "comments",
            json!({"nodes": [person("moi", "OWNER", "2026-01-03T00:00:00Z", "Merci"), minimized]}),
        ),
        (
            "reviews",
            json!({"nodes": [
            review("moi", "2026-01-02T00:00:00Z", "", "APPROVED"),
            review("moi", "2026-01-02T00:00:00Z", "", "COMMENTED"),
            review("moi", "2026-01-02T00:00:00Z", "secret", "PENDING")]}),
        ),
        (
            "reviewThreads",
            json!({"pageInfo": {"hasNextPage": true}, "nodes": [
            {"id": "T", "path": "a.txt", "line": null, "diffSide": "LEFT", "isResolved": false, "isOutdated": true,
             "viewerCanReply": true, "comments": {"nodes": [line]}}]}),
        ),
    ] {
        item[key] = value;
    }
    json!({"repository": {"pullRequest": item}})
}

pub(in crate::github) fn reading() -> Reading {
    parse(&address(), &answer()).unwrap().0
}

#[test]
fn addresses_are_read() {
    assert_eq!(
        (address().repository.as_str(), address().number),
        ("a/b", 7)
    );
    for url in [
        "http://github.com/a/b/pull/7",
        "https://github.com/a/b/issues/7",
        "https://github.com//b/pull/7",
    ] {
        assert_eq!(Address::parse(url), None, "{url}");
    }
}

#[test]
fn a_conversation_is_read_in_order() {
    let (reading, base) = parse(&address(), &answer()).unwrap();
    assert_eq!((base.as_str(), reading.head.as_str()), ("base", "tete"));
    assert!(!reading.member && reading.cut);
    let talk: Vec<_> = reading
        .talk
        .iter()
        .map(|s| (s.verdict, s.text.as_str()))
        .collect();
    assert_eq!(talk, [(Some(Verdict::Approve), ""), (None, "Merci")]);
    let thread = &reading.threads[0];
    assert_eq!(
        (thread.side, thread.line, thread.code.as_str()),
        (Side::Old, None, " deux\n-trois\n+TROIS")
    );
    assert_eq!(thread.said[0].text, "Pourquoi ?");
    assert!(parse(&address(), &json!({"repository": {"pullRequest": null}})).is_err());
}

fn draft() -> Draft {
    Draft {
        body: "Presque.".into(),
        comments: vec![Comment {
            path: "a.txt".into(),
            side: Side::Old,
            line: 3,
            code: "trois".into(),
            text: "Garder".into(),
        }],
        replies: vec![Reply {
            thread: "T".into(),
            text: "Parce que".into(),
        }],
    }
}

/// Un faux GitHub : refuse la question qui contient `fails`, et dit dans quel état est l'avis.
fn run(
    verdict: Verdict,
    draft: &Draft,
    fails: &str,
    state: &str,
    head: &str,
) -> (Result<(), String>, Vec<(String, Value)>) {
    let asked = RefCell::new(Vec::new());
    let done = send_with(&reading(), draft, verdict, |query, variables| {
        let name = [
            "PullRequest{",
            "PullRequestReview{",
            "addPullRequestReviewThreadReply(",
            "addPullRequestReview(",
            "submitPull",
            "deletePull",
        ]
        .iter()
        .find(|n| query.contains(**n))
        .unwrap();
        asked
            .borrow_mut()
            .push(((*name).to_owned(), variables["input"].clone()));
        if !fails.is_empty() && query.contains(fails) {
            return Err("coupé".into());
        }
        Ok(match *name {
            "PullRequest{" => json!({"node": {"state": "OPEN", "headRefOid": head}}),
            "PullRequestReview{" => json!({"node": {"state": state}}),
            _ => json!({"addPullRequestReview": {"pullRequestReview": {"id": "R"}}}),
        })
    });
    (done, asked.into_inner())
}

#[test]
fn an_opinion_leaves_in_one_go() {
    let (done, asked) = run(Verdict::Changes, &draft(), "", "", "tete");
    assert_eq!(done, Ok(()));
    let names: Vec<&str> = asked.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "PullRequest{",
            "addPullRequestReview(",
            "addPullRequestReviewThreadReply(",
            "submitPull"
        ]
    );
    // Rien n'est publié avant la dernière étape.
    assert!(asked[1].1.get("event").is_none());
    assert_eq!(
        asked[1].1["threads"][0],
        json!({"path": "a.txt", "line": 3, "side": "LEFT", "body": "Garder"})
    );
    assert_eq!(asked[3].1["event"], "REQUEST_CHANGES");
}

#[test]
fn a_failed_opinion_is_erased_and_a_sent_one_is_not_repeated() {
    let (done, asked) = run(
        Verdict::Comment,
        &draft(),
        "ThreadReply(",
        "PENDING",
        "tete",
    );
    assert_eq!(done, Err("coupé".into()));
    assert_eq!(asked.last().unwrap().0, "deletePull");
    let (done, asked) = run(
        Verdict::Comment,
        &draft(),
        "submitPull",
        "COMMENTED",
        "tete",
    );
    assert_eq!(
        (done, asked.last().unwrap().0.as_str()),
        (Ok(()), "PullRequestReview{")
    );
    let (done, _) = run(Verdict::Comment, &draft(), "submitPull", "", "tete");
    assert!(
        done.unwrap_err().contains("Regardez sur GitHub"),
        "on ne sait pas : on le dit"
    );
}

#[test]
fn an_unseen_commit_or_an_empty_opinion_is_refused() {
    let (done, asked) = run(Verdict::Approve, &Draft::default(), "", "", "autre");
    assert!(done.unwrap_err().contains("a changé") && asked.len() == 1);
    assert!(
        run(Verdict::Approve, &Draft::default(), "", "", "tete")
            .0
            .is_ok()
    );
    assert!(
        run(Verdict::Comment, &Draft::default(), "", "", "tete")
            .0
            .is_err()
    );
    let silent = Draft {
        body: " ".into(),
        ..draft()
    };
    assert!(run(Verdict::Changes, &silent, "", "", "tete").1.is_empty());
}

#[test]
fn comments_follow_their_line_or_join_the_text() {
    let change = |old: &str, new: &str| crate::atelier::relecture::sample("a.txt", old, new);
    let mut read = reading();
    read.changes = vec![change("un\ndeux\ntrois\n", "un\ndeux\nTROIS\n")];
    let mut kept = draft();
    assert!(!kept.settle(&read));
    assert_eq!(kept, draft());
    // Deux lignes de plus au-dessus : le commentaire descend avec la sienne.
    read.changes = vec![change("a\nb\nun\ndeux\ntrois\n", "a\nb\nun\ndeux\nTROIS\n")];
    kept.settle(&read);
    assert_eq!(kept.comments[0].line, 5);
    // Une ligne montrée dans deux blocs voisins reste une seule ligne.
    let mut between = draft();
    between.comments[0] = Comment {
        side: Side::New,
        line: 1,
        code: "deux".into(),
        ..between.comments[0].clone()
    };
    read.changes = vec![change("un\ndeux\ntrois\n", "UN\ndeux\nTROIS\n")];
    assert!(!between.settle(&read));
    assert_eq!(between.comments[0].line, 2);
    read.changes.clear();
    read.threads.clear();
    assert!(kept.settle(&read));
    assert!(kept.comments.is_empty() && kept.replies.is_empty());
    assert_eq!(
        kept.body,
        "Presque.\n\na.txt, ligne 5 : Garder\n\nParce que"
    );
}

#[test]
fn a_started_opinion_survives_kiln() {
    let store = tempfile::tempdir().unwrap();
    let store = store.path();
    draft().save(store, &address()).unwrap();
    assert_eq!(Draft::load(store, &address()), draft());
    let other = Address {
        number: 8,
        ..address()
    };
    assert!(Draft::load(store, &other).is_empty());
    Draft::default().save(store, &address()).unwrap();
    assert_eq!(fs::read_dir(store).unwrap().count(), 0);
    Draft::default().save(store, &address()).unwrap();
}
