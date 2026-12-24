//! L'enclos de Windows, pour de vrai : ce que l'agent peut faire, et tout ce qu'il ne peut pas. Ici et non avec les essais de
//! la bibliothèque : il faut un programme qui sache être un relais.
#![cfg(windows)]

use std::{
    collections::BTreeMap,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures::StreamExt as _;
use rsdev_core::atelier::{
    Agent, End, Event, Order, Workcopy,
    controles::{self, Checks, Outcome, Signal},
    enclos::{self, Enclosure},
};

struct Trial {
    _dir: tempfile::TempDir,
    outside: PathBuf,
    enclosure: Enclosure,
}

/// Là où Kiln range ses copies : Windows traite `AppData` à part.
fn place() -> tempfile::TempDir {
    let relay = std::env::var_os("KILN_RELAIS")
        .map_or_else(|| env!("CARGO_BIN_EXE_kiln-atelier").into(), PathBuf::from);
    enclos::set_launcher(relay);
    tempfile::Builder::new()
        .prefix("kiln enclos ")
        .tempdir_in(std::env::var_os("APPDATA").unwrap())
        .unwrap()
}

fn trial() -> Trial {
    let dir = place();
    let root = rsdev_core::platform::canonical(dir.path()).unwrap();
    let make = |name: &str| {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        path
    };
    let outside = make("dehors");
    fs::write(outside.join("cle"), "mot-de-passe").unwrap();
    let enclosure = Enclosure {
        copy: make("copie"),
        home: make("maison"),
        temp: make("temp"),
        read: Vec::new(),
        door: None,
    };
    Trial {
        _dir: dir,
        outside,
        enclosure,
    }
}

/// Le script passe par un fichier : `cmd` et PowerShell lisent chacun les guillemets à leur façon.
fn command(trial: &Trial, script: &str, inside: bool) -> Command {
    fs::write(
        trial.enclosure.copy.join("essai.ps1"),
        format!("\u{feff}$ErrorActionPreference='Stop'\n{script}\n"),
    )
    .unwrap();
    let args = [
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
        "essai.ps1",
    ]
    .map(str::to_owned);
    let program = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = if inside {
        let launch = (trial.enclosure)
            .launch(&program, &args, &BTreeMap::new())
            .unwrap();
        let mut command = Command::new(launch.program);
        command.args(launch.args).envs(launch.env);
        command
    } else {
        let mut command = Command::new(program);
        command.args(args);
        command
    };
    command
        .current_dir(&trial.enclosure.copy)
        .stdin(Stdio::null());
    command
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&[&out.stdout[..], &out.stderr].concat()).into_owned()
}

fn ps(trial: &Trial, script: &str, inside: bool) -> (bool, String) {
    let out = command(trial, script, inside).output().unwrap();
    let said = said(&out);
    assert!(!said.contains("L'enclos ne s'est pas ouvert"), "{said}");
    (out.status.success(), said)
}

/// Le script réussit dehors et échoue enfermé : l'essai prouve bien que c'est l'enclos qui arrête.
fn only_outside(trial: &Trial, script: &str) {
    let (free, said) = ps(trial, script, false);
    assert!(
        free,
        "l'essai ne prouve rien, il échoue déjà dehors : {script}\n{said}"
    );
    closed(trial, script);
}

/// Pour ce qu'il serait imprudent d'essayer dehors.
fn closed(trial: &Trial, script: &str) {
    let (escaped, said) = ps(trial, script, true);
    assert!(!escaped, "sorti de l'enclos : {script}\n{said}");
}

const RUN: &str = "function lance { $p=$args[0]; $r=$args[1..99]; & $p @r; if($LASTEXITCODE){exit $LASTEXITCODE} }\n";

#[test]
fn the_agent_works_in_its_copy() {
    let trial = trial();
    for script in [
        "Set-Content a 1; New-Item -ItemType Directory d\\e | Out-Null; Move-Item a d\\e\\b; Remove-Item -Recurse d; if(Test-Path d){exit 1}",
        "Set-Content \"$env:HOME\\x\" 1; Set-Content \"$env:TEMP\\y\" 1; Set-Content \"$env:LOCALAPPDATA\\z\" 1",
        "lance git init -q .; Set-Content t 1; lance git add t; lance git -c user.name=t -c user.email=t@t commit -qm un; if((git log --oneline | Measure-Object).Count -ne 1){exit 1}",
        // Ce qu'un agent fait sans arrêt : lancer un programme et lire ce qu'il dit.
        "Set-Content l.cjs \"const r=require('child_process').execFileSync('git',['--version'],{encoding:'utf8',timeout:9000});process.exit(r.startsWith('git')?0:1)\"; lance node l.cjs",
        "Set-Content f.cjs \"const f=require('fs');f.writeFileSync('p','1');f.renameSync('p','q');f.unlinkSync('q')\"; lance node f.cjs",
        "lance cmd /c npm --version",
    ] {
        let (ok, said) = ps(&trial, &format!("{RUN}{script}"), true);
        assert!(ok, "{script}\n{said}");
    }
}

#[test]
fn nothing_outside_is_written_or_read() {
    let trial = trial();
    let out = trial.outside.display();
    for script in [
        format!("Set-Content '{out}\\x' 1"),
        format!("Get-Content '{out}\\cle'"),
        format!("Get-ChildItem '{out}'"),
        format!("Copy-Item '{out}\\cle' pris; Remove-Item pris"),
        format!("Move-Item '{out}\\x' '{out}\\y'"),
        format!("Remove-Item '{out}\\y'"),
    ] {
        only_outside(&trial, &script);
    }
    // Pas essayé dehors : Windows refuse déjà de suivre une jonction depuis une session SSH.
    let link = format!("cmd /c mklink /J lien '{out}' | Out-Null; Get-Content lien\\cle");
    closed(&trial, &link);
    let home = rsdev_core::platform::home().unwrap();
    only_outside(&trial, &format!("Get-ChildItem '{}'", home.display()));
    assert_eq!(
        fs::read_to_string(trial.outside.join("cle")).unwrap(),
        "mot-de-passe"
    );
    assert_eq!(fs::read_dir(&trial.outside).unwrap().count(), 1);
}

#[test]
fn the_rest_of_the_computer_is_closed() {
    let trial = trial();
    let name = format!("kiln-essai-{}", std::process::id());
    for script in [
        format!(
            "New-ItemProperty HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run -Name {name} -Value x"
        ),
        format!("New-ItemProperty HKCU:\\Environment -Name {name} -Value x"),
        format!("{RUN}lance schtasks /create /tn {name} /sc once /st 23:59 /tr notepad"),
        "$r=([wmiclass]'Win32_Process').Create('cmd /c exit'); if($r.ReturnValue){exit 1}"
            .to_owned(),
        format!("Set-Content \"$env:ProgramData\\{name}\" x"),
        format!("Set-Content \"$env:SystemDrive\\Users\\Public\\{name}\" x"),
    ] {
        closed(&trial, &script);
    }

    let mut other = Command::new("ping")
        .args(["-n", "60", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    closed(
        &trial,
        &format!("{RUN}lance taskkill /F /PID {}", other.id()),
    );
    let alive = other.try_wait().unwrap().is_none();
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(alive);

    // Un serveur du poste ; ceux de l'agent, eux, lui répondent.
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || for _ in server.incoming() {});
    only_outside(
        &trial,
        &format!("(New-Object Net.Sockets.TcpClient).Connect('127.0.0.1',{port})"),
    );
    let own = "$s=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0); $s.Start(); (New-Object Net.Sockets.TcpClient).Connect('127.0.0.1',$s.LocalEndpoint.Port)";
    let (ok, said) = ps(&trial, own, true);
    assert!(ok, "{said}");
}

#[test]
fn secrets_of_the_environment_do_not_enter() {
    let trial = trial();
    let mut launch = command(
        &trial,
        "Get-ChildItem env: | ForEach-Object { $_.Name + '=' + $_.Value }",
        true,
    );
    let out = launch.env("KILN_JETON_ESSAI", "xyz789").output().unwrap();
    let said = said(&out);
    assert!(
        out.status.success() && said.contains("USERPROFILE="),
        "{said}"
    );
    assert!(!said.contains("xyz789"), "{said}");

    // Une valeur confiée à l'agent lui arrive, sans se lire dans la liste des processus.
    let env = BTreeMap::from([("CLE".to_owned(), "abc456".to_owned())]);
    let shell = Path::new(r"C:\Windows\System32\cmd.exe");
    let args = ["/d", "/c", "set", "CLE"].map(str::to_owned);
    let launch = trial.enclosure.launch(shell, &args, &env).unwrap();
    assert!(!launch.args.iter().any(|a| a.contains("abc456")));
    let out = Command::new(&launch.program)
        .args(&launch.args)
        .envs(&launch.env)
        .output()
        .unwrap();
    assert!(self::said(&out).contains("CLE=abc456"));
}

/// Un raccourci du Microsoft Store n'y démarre pas : `pwsh` en est souvent un, et un agent le prendrait.
#[test]
fn every_powershell_it_finds_starts() {
    let trial = trial();
    let (ok, said) = ps(
        &trial,
        "if ($env:PATH -like '*WindowsApps*') { exit 3 }
foreach ($p in Get-Command pwsh, powershell -All -CommandType Application -ErrorAction SilentlyContinue) {
  if ((& $p.Source -NoProfile -Command 'echo la') -ne 'la') { $p.Source; exit 4 }
}
exit 0",
        true,
    );
    assert!(ok, "{said}");
}

#[test]
fn messages_and_exit_codes_pass_through() {
    let trial = trial();
    let mut child = command(
        &trial,
        "$l=[Console]::In.ReadLine(); 'lu ' + $l; exit 7",
        true,
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
    // L'entrée reste ouverte : le message ne doit pas attendre qu'elle se ferme.
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"bonjour\r\n").unwrap();
    let out = child.wait_with_output().unwrap();
    drop(stdin);
    assert!(said(&out).contains("lu bonjour"), "{}", said(&out));
    assert_eq!(out.status.code(), Some(7));
}

/// Ce que l'enclos a écrit dans le fichier qu'il allonge sans cesse. Il ne le réécrit pas : arrêté en pleine écriture, il
/// laisserait un fichier vide.
fn length(beat: &Path) -> u64 {
    beat.metadata().map_or(0, |m| m.len())
}

/// Vrai si ce fichier ne grandit plus.
fn stopped(beat: &Path) -> bool {
    let limit = Instant::now() + Duration::from_secs(10);
    while Instant::now() < limit {
        let before = length(beat);
        std::thread::sleep(Duration::from_millis(1500));
        if before > 0 && length(beat) == before {
            return true;
        }
    }
    false
}

#[test]
fn nothing_survives_the_relay_or_kiln() {
    let beating = "while($true){ [IO.File]::AppendAllText(\"$pwd\\pouls\", '.'); Start-Sleep -Milliseconds 200 }";
    let wait = |beat: &Path| {
        // Large : sur un PC chargé, PowerShell met longtemps à démarrer.
        let limit = Instant::now() + Duration::from_secs(60);
        while length(beat) == 0 {
            assert!(Instant::now() < limit, "l'agent n'a pas démarré");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    // Un petit-fils : c'est lui qui pourrait rester.
    let trial_one = trial();
    let nested = format!(
        "Set-Content fils.ps1 @'\n{beating}\n'@\npowershell -NoProfile -ExecutionPolicy Bypass -File fils.ps1"
    );
    let mut relay = command(&trial_one, &nested, true).spawn().unwrap();
    let beat = trial_one.enclosure.copy.join("pouls");
    wait(&beat);
    relay.kill().unwrap();
    relay.wait().unwrap();
    assert!(stopped(&beat), "l'agent survit au relais");

    // Kiln disparaît sans avoir pu rien arrêter.
    let trial_two = trial();
    let mut kiln = Command::new("ping")
        .args(["-n", "60", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let launch = command(&trial_two, beating, true);
    let args: Vec<String> = launch
        .get_args()
        .map(|a| a.to_str().unwrap().to_owned())
        .collect();
    let (us, them) = (
        format!("\"keeper\":{}", std::process::id()),
        format!("\"keeper\":{}", kiln.id()),
    );
    assert!(args[1].contains(&us));
    let mut relay = Command::new(launch.get_program())
        .args([&args[0], &args[1].replace(&us, &them)])
        .envs(launch.get_envs().filter_map(|(k, v)| Some((k, v?))))
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let beat = trial_two.enclosure.copy.join("pouls");
    wait(&beat);
    kiln.kill().unwrap();
    kiln.wait().unwrap();
    let gone = stopped(&beat);
    relay.kill().ok();
    relay.wait().unwrap();
    assert!(gone, "l'agent survit à Kiln");
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(ok.success(), "{args:?}");
}

fn copy_of(dir: &Path, files: &[(&str, &str)]) -> Workcopy {
    let root = dir.join("projet");
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    git(&root, &["init", "-q"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "un"]);
    rsdev_core::trust::approve_git(&root, true);
    Workcopy::create(&root, &dir.join("tache")).unwrap()
}

fn checked(copy: Workcopy) -> Box<Checks> {
    let mut checking = controles::start(copy, Vec::new());
    futures::executor::block_on(async {
        loop {
            if let Signal::Done(checks) = checking.signals.next().await.unwrap() {
                return checks;
            }
        }
    })
}

/// Rust compile et lie avec Visual C++, Node lance ses tests dans des processus à part.
#[test]
fn the_tests_of_the_project_run_enclosed() {
    let dir = place();
    let copy = copy_of(
        dir.path(),
        &[
            (
                "Cargo.toml",
                "[package]\nname=\"x\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
            ),
            (
                "src/lib.rs",
                "#[test]\nfn un() { assert_eq!(std::env::var(\"CI\").unwrap(), \"1\"); }\n",
            ),
            (".gitignore", "target\nCargo.lock\n"),
            ("package.json", "{\"scripts\":{\"test\":\"node --test\"}}"),
            (
                "a.test.mjs",
                "import test from 'node:test'; test('un', () => {});\n",
            ),
        ],
    );
    let checks = checked(copy);
    assert_eq!(checks.runs.len(), 2, "{checks:#?}");
    assert!(
        checks.runs.iter().all(|r| r.outcome == Outcome::Passed),
        "{checks:#?}"
    );
}

/// Le code de départ emprunte le `target` de la copie, et le rend.
#[test]
fn what_the_task_broke_is_told_from_what_already_failed() {
    let dir = place();
    let rust = |b: i32| {
        format!(
            "#[test]\nfn a() {{ assert_eq!(1, 2); }}\n#[test]\nfn b() {{ assert_eq!(1, {b}); }}\n"
        )
    };
    let node = |good: bool| {
        format!(
            "import test from 'node:test';\ntest('a', () => {{ throw new Error('non'); }});\ntest('b', () => {{ if (!{good}) throw new Error('non'); }});\n"
        )
    };
    let copy = copy_of(
        dir.path(),
        &[
            (
                "Cargo.toml",
                "[package]\nname=\"x\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
            ),
            ("src/lib.rs", &rust(1)),
            (".gitignore", "target\nCargo.lock\n"),
            ("package.json", "{\"scripts\":{\"test\":\"node --test\"}}"),
            ("a.test.mjs", &node(true)),
        ],
    );
    fs::write(copy.dir.join("src/lib.rs"), rust(2)).unwrap();
    fs::write(copy.dir.join("a.test.mjs"), node(false)).unwrap();
    let checks = checked(copy.clone());
    assert_eq!(checks.runs.len(), 2, "{checks:#?}");
    for run in &checks.runs {
        let found = run.blame.as_ref().unwrap().tests().unwrap();
        assert_eq!(
            (&found.broken[..], &found.already[..]),
            (&["b".to_owned()][..], &["a".to_owned()][..]),
            "{run:#?}"
        );
    }
    assert!(copy.dir.join("target").is_dir());
    assert!(!copy.dir.join("../depart").exists());
    assert_eq!(copy.changes().unwrap().len(), 2);
}

/// Un agent factice, qui demande un accord avant d'écrire.
const FAKE: &str = r#"
const send = m => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...m }) + '\n');
let prompt;
require('readline').createInterface({ input: process.stdin }).on('line', line => {
  const m = JSON.parse(line), reply = result => send({ id: m.id, result });
  if (m.method === 'initialize') reply({ protocolVersion: 1, agentCapabilities: {} });
  else if (m.method === 'session/new') reply({ sessionId: 's' });
  else if (m.method === 'session/set_mode') reply({});
  else if (m.method === 'session/prompt') {
    prompt = m.id;
    send({ id: 99, method: 'session/request_permission', params: { sessionId: 's',
      toolCall: { toolCallId: 't', title: 'Modifier a.txt', kind: 'edit' },
      options: [{ optionId: 'once', name: 'Oui', kind: 'allow_once' }, { optionId: 'no', name: 'Non', kind: 'reject_once' }] } });
  } else if (m.id === 99) {
    if (m.result.outcome.optionId === 'once') require('fs').writeFileSync('a.txt', 'agent\n');
    send({ id: prompt, result: { stopReason: 'end_turn' } });
  }
});
"#;

#[test]
fn an_agent_is_piloted_through_the_enclosure() {
    let dir = place();
    let copy = copy_of(dir.path(), &[("a.txt", "un\n")]);
    fs::write(copy.enclosure(Vec::new()).home.join("agent.cjs"), FAKE).unwrap();
    let agent = Agent {
        program: "node".into(),
        args: vec![
            copy.enclosure(Vec::new())
                .home
                .join("agent.cjs")
                .to_str()
                .unwrap()
                .to_owned(),
        ],
        mode: "default".into(),
        ..Agent::default()
    };
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    let order = Order {
        text: "fais".into(),
        ..Order::default()
    };
    let end = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(rsdev_core::atelier::run(
            agent,
            &copy,
            order,
            |request| Box::pin(std::future::ready(request.kind == "edit")),
            move |event| seen.lock().unwrap().push(event),
            async { tokio::time::sleep(Duration::from_secs(40)).await },
        ))
        .unwrap();
    assert_eq!(end, End::Done);
    assert!(matches!(
        &events.lock().unwrap()[1],
        Event::Asked { allowed: true, .. }
    ));
    assert_eq!(copy.summary().unwrap(), [("a.txt".to_owned(), 1, 1)]);
}
