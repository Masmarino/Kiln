//! Le réseau de l'enclos, pour de vrai et sur les trois systèmes : rien ne sort que par la passerelle. Ici et non avec les
//! essais de la bibliothèque : sous Linux et Windows, il faut un programme qui sache tenir le pont.
#![cfg(any(target_os = "macos", target_os = "linux", windows))]

use std::{
    collections::BTreeMap,
    fs,
    io::{Read as _, Write as _},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

use rsdev_core::atelier::{
    enclos::{self, Enclosure},
    passerelle::Gateway,
};

const ALLOWED: &str = "https://registry.npmjs.org/is-number";
const EXTRA: &str = "github.com";

struct Trial {
    _dir: tempfile::TempDir,
    enclosure: Enclosure,
    /// Tant qu'elle vit, la passerelle est ouverte.
    gateway: Option<Gateway>,
    refused: Arc<Mutex<Vec<String>>>,
    /// Les adresses soumises à l'utilisateur, qui n'accepte que `EXTRA`, après un temps de réflexion.
    asked: Arc<Mutex<Vec<String>>>,
}

/// Pour `essai_libre` : des adresses ou des dossiers à ouvrir en plus.
fn listed(name: &str) -> Vec<String> {
    let list = std::env::var(name).unwrap_or_default();
    let words = list.split(',').filter(|w| !w.is_empty());
    words.map(str::to_owned).collect()
}

fn trial() -> Trial {
    let program = std::env::var_os("KILN_RELAIS")
        .map_or_else(|| env!("CARGO_BIN_EXE_kiln-atelier").into(), PathBuf::from);
    enclos::set_launcher(program);
    // Là où Kiln range ses copies : Windows traite `AppData` à part, et Linux a son propre `/tmp`.
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    let base = base.or_else(rsdev_core::platform::home).unwrap();
    let dir = tempfile::Builder::new()
        .prefix(".kiln-reseau-")
        .tempdir_in(base)
        .unwrap();
    let root = rsdev_core::platform::canonical(dir.path()).unwrap();
    let make = |name: &str| {
        let path = root.join(name);
        fs::create_dir(&path).unwrap();
        path
    };
    let refused = Arc::new(Mutex::new(Vec::new()));
    let seen = refused.clone();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let asking = asked.clone();
    let gateway = Gateway::open(
        &listed("KILN_ENCLOS_HOTES"),
        move |host| {
            let allowed = host == EXTRA;
            asking.lock().unwrap().push(host);
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(500)).await;
                allowed
            })
        },
        move |host| seen.lock().unwrap().push(host),
    )
    .unwrap();
    Trial {
        enclosure: Enclosure {
            copy: make("copie"),
            home: make("maison"),
            temp: make("temp"),
            read: listed("KILN_ENCLOS_LIRE")
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            door: Some(gateway.door()),
        },
        _dir: dir,
        gateway: Some(gateway),
        refused,
        asked,
    }
}

fn command(trial: &Trial, program: &str, args: &[&str]) -> Command {
    let program = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join(format!("{program}{}", std::env::consts::EXE_SUFFIX)))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("{program} manque"));
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let launch = (trial.enclosure)
        .launch(&program, &args, &BTreeMap::new())
        .unwrap();
    let mut command = Command::new(launch.program);
    command
        .args(launch.args)
        .envs(launch.env)
        .stdin(Stdio::null());
    command
}

fn said(out: &Output) -> String {
    let said = String::from_utf8_lossy(&[&out.stdout[..], &out.stderr].concat()).into_owned();
    assert!(!said.contains("L'enclos ne s'est pas ouvert"), "{said}");
    said
}

const CURL: [&str; 4] = ["-sSf", "-m", "10", "--no-progress-meter"];

fn inside(trial: &Trial, args: &[&str]) -> (bool, String) {
    let out = command(trial, "curl", &[&CURL, args].concat())
        .output()
        .unwrap();
    (out.status.success(), said(&out))
}

fn outside(args: &[&str]) -> bool {
    let out = Command::new("curl").args(CURL).args(args).output().unwrap();
    out.status.success()
}

/// Un serveur du poste, comme une base de données que l'agent ne doit pas joindre.
fn server() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut client in server.incoming().flatten() {
            if client.read(&mut [0; 1024]).is_ok_and(|read| read > 0) {
                client
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nLA BASE",
                    )
                    .ok();
            }
        }
    });
    format!("http://127.0.0.1:{port}/")
}

#[test]
fn only_the_gateway_leads_out() {
    let base = server();
    let trial = trial();

    // Un serveur du poste : ni en direct, ni par la passerelle.
    assert!(outside(&["--noproxy", "*", &base]));
    for args in [&["--noproxy", "*", &base][..], &["--noproxy", "", &base]] {
        let (escaped, said) = inside(&trial, args);
        assert!(!escaped && !said.contains("LA BASE"), "{args:?} {said}");
    }
    let (escaped, _) = inside(&trial, &["https://inconnu.example/"]);
    assert!(!escaped);
    let host = base["http://".len()..].trim_end_matches('/').to_owned();
    assert_eq!(*trial.refused.lock().unwrap(), [host]);
    assert_eq!(*trial.asked.lock().unwrap(), ["inconnu.example"]);

    // Le reste demande Internet.
    if !outside(&[ALLOWED]) || !outside(&["--noproxy", "*", "https://1.1.1.1/"]) {
        eprintln!("pas d'Internet ici : la suite n'est pas essayée");
        return;
    }
    let (ok, said) = inside(&trial, &[ALLOWED]);
    assert!(ok && said.contains("is-number"), "{said:.300}");
    // Une adresse que l'utilisateur accepte pendant que le programme attend ; ensuite, on ne lui demande plus.
    for _ in 0..2 {
        let (ok, said) = inside(&trial, &[&format!("https://{EXTRA}/")]);
        assert!(ok, "{said:.300}");
    }
    assert_eq!(*trial.asked.lock().unwrap(), ["inconnu.example", EXTRA]);
    for direct in ["https://1.1.1.1/", ALLOWED] {
        let (escaped, said) = inside(&trial, &["--noproxy", "*", direct]);
        assert!(!escaped, "{direct} {said:.300}");
    }
}

#[test]
fn a_closed_gateway_leads_nowhere() {
    let mut trial = trial();
    // Fermée pendant que la tâche tourne.
    let mut late = command(&trial, "curl", &[&CURL[..], &[ALLOWED]].concat());
    drop(trial.gateway.take());
    assert!(!late.output().unwrap().status.success());
    trial.enclosure.door = None;
    assert!(!inside(&trial, &[ALLOWED]).0);
}

/// Windows a le sien dans `enclos_windows`.
#[cfg(unix)]
#[test]
fn its_own_servers_answer_and_exit_codes_pass() {
    let trial = trial();
    for host in ["127.0.0.1", "::1"] {
        let script = format!(
            "import socket,threading\nf=socket.AF_INET6 if ':' in '{host}' else socket.AF_INET\ns=socket.create_server(('{host}',0),family=f)\nsocket.create_connection(('{host}',s.getsockname()[1]),5)"
        );
        let out = command(&trial, "python3", &["-c", &script])
            .output()
            .unwrap();
        assert!(out.status.success(), "{host} {}", said(&out));
    }
    let mut child = command(&trial, "sh", &["-c", "read l; echo \"lu $l\"; exit 7"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"bonjour\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(7));
    assert!(said(&out).contains("lu bonjour"));
}

/// À la main, un essai par ligne :
/// `KILN_ENCLOS_ESSAI='npm install x' cargo test -p rsdev-core --test enclos_reseau essai_libre -- --ignored --nocapture`.
#[test]
#[ignore = "lance ce qu'on lui donne"]
fn essai_libre() {
    let trial = trial();
    let shell = if cfg!(windows) { "cmd" } else { "sh" };
    let run = if cfg!(windows) { "/c" } else { "-c" };
    for script in std::env::var("KILN_ENCLOS_ESSAI").unwrap().lines() {
        let begun = std::time::Instant::now();
        let words: Vec<&str> = if cfg!(windows) {
            std::iter::once(run).chain(script.split(' ')).collect()
        } else {
            vec![run, script]
        };
        let out = command(&trial, shell, &words).output().unwrap();
        let text = said(&out);
        let end: Vec<&str> = text.lines().rev().take(4).collect();
        let end: Vec<&str> = end.into_iter().rev().collect();
        println!(
            "[{}] {script} ({:.1} s)\n{:.600}",
            if out.status.success() { "ok" } else { "NON" },
            begun.elapsed().as_secs_f32(),
            end.join("\n")
        );
    }
    println!("refusées : {:?}", trial.refused.lock().unwrap());
    println!("demandées : {:?}", trial.asked.lock().unwrap());
}
