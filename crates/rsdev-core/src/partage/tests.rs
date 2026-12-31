use super::*;
use serde_json::json;

/// Une machine, avec son état et ses extraits, reliée au dossier commun.
struct Machine {
    state: State,
    snippets: Json,
    link: Link,
    mac: bool,
}

impl Machine {
    fn new(mac: bool) -> Self {
        Self {
            state: State::default(),
            snippets: json!({}),
            link: Link::new("/commun".into()),
            mac,
        }
    }

    fn sync(&mut self, folder: &mut Option<Items>, side: Side) {
        let (state, snippets) = (&mut self.state, &mut self.snippets);
        let (next, link) = merge(&self.link, folder.as_ref(), state, snippets, side, self.mac);
        (*folder, self.link) = (Some(next), link);
    }

    fn set(&mut self, id: &str, value: Value) {
        settings::set(&mut self.state, id, value).unwrap();
    }
}

fn pair() -> (Machine, Machine, Option<Items>) {
    let (mut a, mut b, mut folder) = (Machine::new(true), Machine::new(false), None);
    a.sync(&mut folder, Side::Here);
    b.sync(&mut folder, Side::Folder);
    (a, b, folder)
}

#[test]
fn each_change_travels_alone_and_the_other_machine_keeps_its_own() {
    let (mut a, mut b, mut folder) = pair();
    a.set("tab_size", Value::Text("2".into()));
    b.set("soft_wrap", Value::Bool(true));
    for _ in 0..2 {
        a.sync(&mut folder, Side::Here);
        b.sync(&mut folder, Side::Here);
    }
    for m in [&a, &b] {
        assert_eq!((m.state.tab_size, m.state.soft_wrap), (2, true));
    }
    let settled = folder.clone();
    a.sync(&mut folder, Side::Here);
    b.sync(&mut folder, Side::Here);
    assert_eq!(folder, settled, "rien ne bouge quand rien n'a changé");
}

#[test]
fn joining_takes_the_side_that_was_chosen() {
    for (side, expected) in [(Side::Folder, 2), (Side::Here, 8)] {
        let (mut a, mut b, mut folder) = (Machine::new(true), Machine::new(true), None);
        a.set("tab_size", Value::Text("2".into()));
        a.sync(&mut folder, Side::Here);
        b.set("tab_size", Value::Text("8".into()));
        b.sync(&mut folder, side);
        a.sync(&mut folder, Side::Here);
        assert_eq!((a.state.tab_size, b.state.tab_size), (expected, expected));
    }
}

#[test]
fn nothing_private_ever_leaves() {
    let secret = "SECRET";
    let mut state = State::default();
    state.assistant.endpoint = secret.into();
    state.assistant.key_env = secret.into();
    state.assistant.consented.push(secret.into());
    state.allow_atelier(Path::new(secret), crate::atelier::outils::Kind::Claude);
    (state.atelier_hosts).insert(secret.into(), [secret.to_owned()].into());
    state.opened(Path::new(secret));
    state.open.push(secret.into());
    state.sessions.insert(secret.into(), Default::default());
    let items = collect(&state, &json!({}), true);
    assert!(!serde_json::to_string(&items).unwrap().contains(secret));
    for id in ["scan_on_open", "security_marks", "server_effort"] {
        assert!(!items.contains_key(&format!("reglages/{id}")), "{id}");
    }
}

#[test]
fn a_hostile_file_changes_nothing_it_should_not() {
    let (_, mut b, mut folder) = pair();
    let before = b.state.clone();
    folder.as_mut().unwrap().extend([
        ("reglages/scan_on_open".into(), json!(false)),
        ("reglages/security_marks".into(), json!(false)),
        ("reglages/tab_size".into(), json!("-1")),
        ("reglages/soft_wrap".into(), json!([1])),
        ("reglages/inconnu".into(), json!(true)),
        ("trusted_projects".into(), json!(["/"])),
        (
            "raccourcis".into(),
            json!({"mac": false, "touches": {"ctrl-s": "DropEverything", "a": "Save", "shift-e": "Save"}}),
        ),
        ("extraits/rust".into(), json!("x")),
        (
            "extraits/rust/a".into(),
            json!({"prefix": "b", "body": "x"}),
        ),
        ("extraits/rust/c".into(), json!({"prefix": "c", "body": 3})),
    ]);
    b.sync(&mut folder, Side::Here);
    assert_eq!(b.state, before);
    assert_eq!(b.snippets, json!({}));
    // Ce qu'une version plus récente a pu y mettre n'est pas effacé pour autant.
    assert!(folder.unwrap().contains_key("reglages/inconnu"));
}

#[test]
fn a_font_that_is_missing_here_stays_the_choice_of_the_other() {
    let (_, mut b, mut folder) = pair();
    let font = "reglages/code_font";
    (folder.as_mut().unwrap()).insert(font.into(), json!("Police d'ailleurs"));
    for _ in 0..2 {
        b.sync(&mut folder, Side::Here);
    }
    assert_eq!(b.state.font_family, None);
    assert_eq!(folder.unwrap()[font], "Police d'ailleurs");
}

#[test]
fn shortcuts_change_keyboard_and_come_back_unchanged() {
    let (mut a, mut b, mut folder) = pair();
    let own = [
        ("cmd-d", "SelectNextOccurrence"),
        ("ctrl--", "GoBack"),
        ("ctrl-x", "Save"),
        ("cmd-k cmd-r", "SaveAll"),
        ("ctrl-cmd-y", "GoToLine"),
        ("shift-f5", "StopDebug"),
    ];
    a.state.shortcuts = own.map(|(k, v)| (k.into(), v.into())).into();
    a.sync(&mut folder, Side::Here);
    b.sync(&mut folder, Side::Here);
    let there: Vec<_> = (b.state.shortcuts.iter())
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        there,
        [
            ("alt-left", "GoBack"),
            ("ctrl-d", "SelectNextOccurrence"),
            ("ctrl-k ctrl-r", "SaveAll"),
            ("ctrl-x", "Save"),
            ("shift-f5", "StopDebug"),
        ]
    );
    // Un autre réglage changé là-bas ne renvoie pas des raccourcis traduits deux fois.
    let mine = a.state.shortcuts.clone();
    b.set("hard_tabs", Value::Bool(true));
    b.sync(&mut folder, Side::Here);
    a.sync(&mut folder, Side::Here);
    assert!(a.state.hard_tabs);
    assert_eq!(a.state.shortcuts, mine);
}

#[test]
fn snippets_are_added_changed_and_removed_one_by_one() {
    let (mut a, mut b, mut folder) = pair();
    let make = |p: &str, body: &str| json!({"prefix": p, "body": body, "note": "gardée"});
    a.snippets = json!({"rust": [make("un", "1"), make("deux", "2")]});
    b.snippets = json!({"rust": [make("trois", "3")]});
    for _ in 0..2 {
        a.sync(&mut folder, Side::Here);
        b.sync(&mut folder, Side::Here);
    }
    assert_eq!(b.snippets["rust"].as_array().unwrap().len(), 3);
    // Effacé ici, il s'efface là-bas ; changé là-bas entre-temps, il reste.
    a.snippets = json!({"rust": [make("trois", "3")]});
    place(
        &mut b.snippets,
        "rust",
        "deux",
        Some(&make("deux", "changé")),
    );
    b.sync(&mut folder, Side::Here);
    a.sync(&mut folder, Side::Here);
    b.sync(&mut folder, Side::Here);
    let expected = [make("deux", "changé"), make("trois", "3")];
    for m in [&a, &b] {
        let mut list = m.snippets["rust"].as_array().unwrap().clone();
        list.sort_by_key(|s| s["prefix"].to_string());
        assert_eq!(list, expected);
    }
}

#[test]
fn a_file_that_vanished_is_written_again_and_erases_nothing() {
    let (mut a, _, mut folder) = pair();
    a.snippets = json!({"all": [{"prefix": "x", "body": "y"}]});
    a.sync(&mut folder, Side::Here);
    let whole = folder.take();
    a.sync(&mut folder, Side::Here);
    assert_eq!(folder, whole);
    assert_eq!(a.snippets["all"][0]["body"], "y");
}

#[test]
fn files_are_exchanged_and_damage_stops_everything() {
    let temp = tempfile::tempdir().unwrap();
    let common = temp.path().join("commun");
    let stores = ["un", "deux"].map(|name| {
        let dir = temp.path().join(name);
        fs::create_dir(&dir).unwrap();
        dir.join("state.json")
    });
    let link = Link::new(common.clone());
    assert!(read(&common).unwrap_err().contains("introuvable"));
    fs::create_dir(&common).unwrap();
    assert_eq!(read(&common), Ok(None));

    let mut state = State {
        tab_size: 2,
        ..State::default()
    };
    state.opened(Path::new("/projet"));
    state.save(&stores[0]).unwrap();
    let first = exchange(&stores[0], &link, None, Side::Here).unwrap();
    assert!(first.arrived.is_empty());
    let text = first.write.unwrap();
    assert_eq!(write(&common, Some(b"autre"), &text), Ok(false));
    assert_eq!(write(&common, None, &text), Ok(true));
    first.link.save(&stores[0]).unwrap();
    assert_eq!(Link::load(&stores[0]), Some(first.link));

    // La seconde machine a un extrait du même préfixe : le sien est remplacé, l'ancien fichier reste à côté.
    let mine = r#"{"all": [{"prefix": "a", "body": "ici"}]}"#;
    fs::write(stores[1].with_file_name("snippets.json"), mine).unwrap();
    let mut shared: Json = serde_json::from_slice(&text).unwrap();
    shared["valeurs"]["extraits/all/a"] = json!({"prefix": "a", "body": "commun"});
    let shared = serde_json::to_vec(&shared).unwrap();
    let second = exchange(&stores[1], &link, Some(&shared), Side::Folder).unwrap();
    assert!(second.write.is_none(), "rien à apprendre aux autres");
    let arrived: Vec<_> = second.arrived.iter().map(String::as_str).collect();
    assert_eq!(arrived, ["extraits/all/a", "reglages/tab_size"]);
    let state = State::load(&stores[1]);
    assert_eq!((state.tab_size, state.recent.len()), (2, 0));
    let kept = stores[1].with_file_name("snippets.avant-partage.json");
    assert_eq!(fs::read_to_string(kept).unwrap(), mine);

    // Un fichier coupé, vide ou d'une version future ne touche à rien.
    let half = &shared[..shared.len() / 2];
    for bad in [half, b"", br#"{"version": 2, "valeurs": {}}"#] {
        assert!(exchange(&stores[1], &second.link, Some(bad), Side::Here).is_err());
    }
    fs::write(stores[1].with_file_name("snippets.json"), "{").unwrap();
    assert!(exchange(&stores[1], &second.link, Some(&shared), Side::Here).is_err());
    assert_eq!(State::load(&stores[1]), state);
    Link::forget(&stores[0]).unwrap();
    Link::forget(&stores[0]).unwrap();
    assert_eq!(Link::load(&stores[0]), None);
}
