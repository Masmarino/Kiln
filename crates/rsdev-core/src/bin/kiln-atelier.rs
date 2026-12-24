//! Essai de l'atelier : confie une tâche à un agent ACP dans une copie du projet, et montre ce qu'il a changé.
//!
//! `kiln-atelier <projet> <dossier de la tâche> <accord: oui|non|edits|reseau> <arrêt en s, 0 : jamais> <tâche> -- <programme> [arguments]`
//!
//! `KILN_ATELIER_LIRE` : les dossiers du programme, séparés comme le `PATH`. `KILN_ATELIER_ENV` : les noms des variables à lui
//! transmettre, séparés par des virgules. `KILN_ATELIER_HOTES` : les adresses à lui ouvrir en plus, de même. Le mode est celui de Claude
//! Code. Un `<programme>` nommé `codex` ou `claude` est l'agent tel que Kiln le prépare.

use std::{io::Write as _, path::PathBuf, time::Duration};

use rsdev_core::atelier::{
    Agent, Event, Workcopy,
    outils::{self, Kind},
    run,
};

fn main() {
    rsdev_core::atelier::enclos::relay_if_asked();
    if let Err(error) = start() {
        eprintln!("Échec : {error}");
        std::process::exit(1);
    }
}

fn start() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cut = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let ([root, target, consent, stop, task], [_, program, rest @ ..]) = args.split_at(cut) else {
        return Err("usage : kiln-atelier <projet> <copie> <oui|non|edits|reseau> <arrêt> <tâche> -- <programme> …".into());
    };
    let consent = consent.clone();
    let stop: u64 = stop.parse().map_err(|_| "arrêt : un nombre de secondes")?;
    let copy = Workcopy::create(&PathBuf::from(root), &PathBuf::from(target))?;
    println!("Copie : {}", copy.dir.display());
    let known = Kind::ALL
        .into_iter()
        .find(|kind| rest.is_empty() && *program == format!("{kind:?}").to_lowercase());
    let made = Agent {
        program: program.into(),
        args: rest.to_vec(),
        env: std::env::var("KILN_ATELIER_ENV")
            .unwrap_or_default()
            .split(',')
            .filter_map(|name| Some((name.to_owned(), std::env::var(name).ok()?)))
            .collect(),
        read: std::env::split_paths(&std::env::var_os("KILN_ATELIER_LIRE").unwrap_or_default())
            .collect(),
        hosts: std::env::var("KILN_ATELIER_HOTES")
            .unwrap_or_default()
            .split(',')
            .map(str::to_owned)
            .collect(),
        mode: "default".into(),
        ..Agent::default()
    };
    let agent = match known {
        Some(kind) => outils::agent(kind).map_err(|missing| format!("il manque {missing:?}"))?,
        None => made,
    };
    let begun = std::time::Instant::now();
    let end = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(run(
            agent,
            &copy,
            rsdev_core::atelier::Order {
                text: task.to_string(),
                ..Default::default()
            },
            move |request| {
                let allowed = match consent.as_str() {
                    "oui" => true,
                    "edits" => request.kind == "edit",
                    // Une adresse que l'agent veut joindre, et rien d'autre.
                    "reseau" => request.network,
                    _ => false,
                };
                Box::pin(std::future::ready(allowed))
            },
            |event| match event {
                Event::Session(_) => {}
                Event::Refused(host) => println!("\n[réseau] adresse refusée : {host}"),
                Event::Text(text) => {
                    print!("{text}");
                    std::io::stdout().flush().ok();
                }
                Event::Tool { title, status } => println!("\n[outil] {status} {title}"),
                Event::Asked { request, allowed } => println!(
                    "\n[accord] {} ({}) : {}",
                    request.title,
                    if request.network {
                        "réseau"
                    } else {
                        &request.kind
                    },
                    if allowed { "oui" } else { "non" }
                ),
            },
            async move {
                match stop {
                    0 => std::future::pending().await,
                    s => tokio::time::sleep(Duration::from_secs(s)).await,
                }
            },
        ))?;
    println!("\nFin : {end:?} en {:.1} s", begun.elapsed().as_secs_f32());
    println!("--- changements\n{}", copy.diff()?);
    Ok(())
}
