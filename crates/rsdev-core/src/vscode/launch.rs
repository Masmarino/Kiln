//! Les configurations de lancement d'un projet (`.vscode/launch.json`), pour Chrome et Node. Elles lancent des commandes :
//! comme les tâches, elles demandent un projet approuvé.

use std::path::{Path, PathBuf};

use serde_json::{Value as Json, json};

use super::{Task, json as read_json, resolve, system, task};

fn configurations(root: &Path) -> Result<Vec<Json>, String> {
    let file = read_json(&root.join(".vscode/launch.json"))?.unwrap_or_default();
    Ok(file["configurations"]
        .as_array()
        .cloned()
        .unwrap_or_default())
}

/// Les noms des configurations du projet, dans l'ordre du fichier.
pub fn launches(root: &Path) -> Result<Vec<String>, String> {
    let names = configurations(root)?;
    Ok((names.iter())
        .filter_map(|c| Some(c["name"].as_str()?.to_owned()))
        .collect())
}

/// Ce qu'il faut demander à l'adaptateur de Node et de Chrome pour lancer la configuration `name`, et le dossier où le faire.
/// `active` est le fichier ouvert. Ce que Kiln ne sait pas suivre est une erreur : lancer à moitié tromperait. Peut compiler,
/// donc être long.
pub fn launch(root: &Path, name: &str, active: Option<&Path>) -> Result<(PathBuf, Json), String> {
    let config = (configurations(root)?.into_iter())
        .find(|c| c["name"] == name)
        .ok_or_else(|| format!("launch.json n'a plus de configuration « {name} »"))?;
    let get = |key: &str| {
        [&config[system()][key], &config[key]]
            .into_iter()
            .find(|v| !v.is_null())
    };
    let text = |key: &str| -> Result<Option<String>, String> {
        (get(key).and_then(Json::as_str))
            .map(|t| expand(t, root, active))
            .transpose()
    };
    let words = |key: &str| -> Result<Vec<String>, String> {
        let list = get(key).and_then(Json::as_array).into_iter().flatten();
        list.filter_map(Json::as_str)
            .map(|t| expand(t, root, active))
            .collect()
    };
    if get("request").is_some_and(|r| r != "launch") {
        return Err("Kiln ne sait pas encore s'attacher à un programme déjà lancé".into());
    }
    for key in ["envFile", "postDebugTask"] {
        if get(key).is_some() {
            return Err(format!("Kiln ne sait pas suivre « {key} »"));
        }
    }
    let before = (text("preLaunchTask")?)
        .map(|name| before(root, &name))
        .transpose()?;
    let kind = get("type").and_then(Json::as_str).unwrap_or_default();
    match kind.strip_prefix("pwa-").unwrap_or(kind) {
        "chrome" | "msedge" => {
            let url = text("url")?.ok_or("il faut une « url »")?;
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err(format!("« {url} » n'est pas une adresse http"));
            }
            let web = text("webRoot")?.map_or_else(|| root.to_owned(), |dir| root.join(dir));
            // Souvent `src` : les adresses et les cartes de source partent, elles, du projet.
            let project = (web.ancestors())
                .take_while(|d| d.starts_with(root))
                .find(|d| d.join("package.json").is_file())
                .unwrap_or(&web)
                .to_owned();
            let mut request = crate::debug::browser_request(&project)?;
            request["url"] = url.into();
            request["before"] = before.unwrap_or_default();
            // Le profil reste à part, et le débogage passe par un tuyau que rien d'autre ne lit.
            request["options"] = (words("runtimeArgs")?.into_iter())
                .filter(|a| !a.starts_with("--user-data-dir") && !a.starts_with("--remote-debug"))
                .collect();
            Ok((project, request))
        }
        "node" => {
            if text("runtimeExecutable")?.is_some_and(|r| r != "node") {
                return Err("Kiln ne lance que Node, pas un autre « runtimeExecutable »".into());
            }
            let cwd = text("cwd")?.map_or_else(|| root.to_owned(), |dir| root.join(dir));
            let options = words("runtimeArgs")?;
            let mut args = words("args")?;
            if let Some(program) = text("program")? {
                let mut program = root.join(program);
                // Un chargeur (`-r ts-node/register`) compile lui-même.
                if options.is_empty() {
                    let project = crate::task::language_project(root, &program);
                    program = crate::debug::node_program(root, &project, &program)?;
                }
                args.insert(0, program.to_string_lossy().into_owned());
            }
            if args.is_empty() {
                return Err("il faut un « program »".into());
            }
            let mut env = serde_json::Map::new();
            for (name, value) in get("env").and_then(Json::as_object).into_iter().flatten() {
                let value = match value {
                    Json::String(text) => expand(text, root, active)?.into(),
                    Json::Null => Json::Null,
                    other => other.to_string().into(),
                };
                env.insert(name.clone(), value);
            }
            let program = args.remove(0);
            let request = json!({"program": program, "args": args, "options": options, "cwd": cwd,
                "env": env, "before": before});
            Ok((cwd, request))
        }
        other => Err(format!(
            "Kiln lance les configurations « chrome », « msedge » et « node », pas « {other} »"
        )),
    }
}

fn expand(text: &str, root: &Path, active: Option<&Path>) -> Result<String, String> {
    resolve(text, root, active).ok_or_else(|| {
        format!(
            "« {text} » demande un fichier ouvert, ou emploie une variable que Kiln ne connaît pas"
        )
    })
}

/// La tâche à lancer d'abord : celle de `tasks.json` qui porte ce nom, sinon le script npm ou la compilation TypeScript que VS
/// Code nomme ainsi de lui-même.
fn before(root: &Path, name: &str) -> Result<Json, String> {
    let file = read_json(&root.join(".vscode/tasks.json"))?.unwrap_or_default();
    let items = file["tasks"].as_array().cloned().unwrap_or_default();
    let named = |item: &&Json| {
        if name == "${defaultBuildTask}" {
            return item["group"]["kind"] == "build" && item["group"]["isDefault"] == true;
        }
        item["label"] == name || item["taskName"] == name || npm_name(item).as_deref() == Some(name)
    };
    let item = items.iter().find(named);
    let found = match item {
        Some(item) => task(root, &file, item),
        None => implied(root, name),
    };
    let Task {
        program, args, dir, ..
    } = found.ok_or_else(|| {
        let why = if item.is_some() {
            "ne sait pas lancer"
        } else {
            "ne trouve pas"
        };
        format!("Kiln {why} la tâche « {name} » que cette configuration demande d'abord")
    })?;
    // `npm` est un script sous Windows : il lui faut un interpréteur.
    let (program, args) = if cfg!(windows) && program == "npm" {
        let line = format!("npm {}", args.join(" "));
        ("cmd".to_owned(), vec!["/D".into(), "/C".into(), line])
    } else {
        (program, args)
    };
    let ready = item.filter(|i| i["isBackground"] == true).map(ready);
    Ok(json!({"label": name, "program": program, "args": args,
        "cwd": dir.unwrap_or_else(|| root.to_owned()), "background": ready.is_some(),
        "ready": ready.flatten()}))
}

fn npm_name(item: &Json) -> Option<String> {
    let script = (item["type"] == "npm").then(|| item["script"].as_str())??;
    Some(match item["path"].as_str().filter(|p| !p.is_empty()) {
        Some(path) => format!("npm: {script} - {}", path.trim_end_matches('/')),
        None => format!("npm: {script}"),
    })
}

fn implied(root: &Path, name: &str) -> Option<Task> {
    if let Some(config) = name.strip_prefix("tsc: build - ") {
        let tsc = root.join("node_modules/typescript/bin/tsc");
        return tsc.is_file().then(|| Task {
            label: name.into(),
            program: "node".into(),
            args: vec![
                tsc.to_string_lossy().into_owned(),
                "-p".into(),
                config.into(),
            ],
            dir: None,
        });
    }
    let script = name.strip_prefix("npm: ")?;
    let (script, dir) = match script.split_once(" - ") {
        Some((script, path)) => (script, root.join(path)),
        None => (script, root.to_owned()),
    };
    let package = std::fs::read_to_string(dir.join("package.json")).ok()?;
    let package: Json = serde_json::from_str(&package).ok()?;
    package["scripts"].get(script)?;
    Some(Task {
        label: name.into(),
        program: "npm".into(),
        args: vec!["run".into(), script.into()],
        dir: Some(dir),
    })
}

/// Ce qu'écrit une tâche de fond quand elle a fini son premier tour, d'après son `problemMatcher`.
fn ready(item: &Json) -> Option<String> {
    let matcher = &item["problemMatcher"];
    let matcher = matcher.get(0).unwrap_or(matcher);
    if matcher == "$tsc-watch" {
        return Some(r"Found \d+ errors?\. Watching for file changes".into());
    }
    let ends = &matcher["background"]["endsPattern"];
    (ends.as_str().or(ends["regexp"].as_str())).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(launch: &str, tasks: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        std::fs::create_dir_all(root.join(".vscode")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write(".vscode/launch.json", launch);
        write(".vscode/tasks.json", tasks);
        write(
            "package.json",
            r#"{"scripts":{"start":"ng serve","build":"tsc"}}"#,
        );
        (dir, root)
    }

    #[test]
    fn the_angular_configuration_starts_its_task_first() {
        let (_dir, root) = project(
            r#"{
                // Écrit par `ng new`.
                "configurations": [
                    {"name": "ng serve", "type": "chrome", "request": "launch",
                     "preLaunchTask": "npm: start", "url": "http://localhost:4200/",
                     "webRoot": "${workspaceFolder}/src",
                     "runtimeArgs": ["--lang=fr", "--user-data-dir=/chez/moi"]},
                ]
            }"#,
            r#"{"tasks": [{"type": "npm", "script": "start", "isBackground": true, "problemMatcher":
                {"background": {"endsPattern": {"regexp": "bundle generation (complete|failed)"}}}}]}"#,
        );
        assert_eq!(launches(&root), Ok(vec!["ng serve".into()]));
        // Sans navigateur sur le poste, il n'y a rien à lancer.
        let Ok((dir, request)) = launch(&root, "ng serve", None) else {
            return;
        };
        assert_eq!(dir, root);
        assert_eq!(request["url"], "http://localhost:4200/");
        assert_eq!(request["options"], json!(["--lang=fr"]));
        let before = &request["before"];
        assert_eq!(before["background"], true);
        assert_eq!(before["ready"], "bundle generation (complete|failed)");
        if !cfg!(windows) {
            assert_eq!(before["program"], "npm");
            assert_eq!(before["args"], json!(["run", "start"]));
        }
    }

    #[test]
    fn node_configurations_keep_their_arguments() {
        let (_dir, root) = project(
            r#"{"configurations": [
                {"name": "ouvert", "type": "pwa-node", "request": "launch", "program": "${file}",
                 "args": ["${fileBasenameNoExtension}"], "cwd": "src", "preLaunchTask": "npm: build",
                 "env": {"PORT": 3000, "DOSSIER": "${relativeFileDirname}", "RIEN": null}}
            ]}"#,
            "{}",
        );
        let file = root.join("src").join("outil.js");
        std::fs::write(&file, "").unwrap();
        let (cwd, request) = launch(&root, "ouvert", Some(&file)).unwrap();
        assert_eq!(cwd, root.join("src"));
        assert_eq!(Path::new(request["program"].as_str().unwrap()), file);
        assert_eq!(request["args"], json!(["outil"]));
        assert_eq!(
            request["env"],
            json!({"PORT": "3000", "DOSSIER": "src", "RIEN": null})
        );
        assert_eq!(request["before"]["background"], false);
        let error = launch(&root, "ouvert", None).unwrap_err();
        assert!(error.contains("${file"), "{error}");
    }

    #[test]
    fn what_kiln_cannot_follow_is_refused_by_name() {
        let (_dir, root) = project(
            r#"{"configurations": [
                {"name": "a", "type": "node", "request": "attach", "port": 9229},
                {"name": "b", "type": "node", "request": "launch", "program": "${input:quoi}"},
                {"name": "c", "type": "node", "request": "launch", "program": "x.js", "envFile": ".env"},
                {"name": "d", "type": "php", "request": "launch"},
                {"name": "e", "type": "node", "request": "launch", "program": "x.js", "preLaunchTask": "tout"},
                {"name": "f", "type": "node", "request": "launch", "program": "x.js", "preLaunchTask": "rien"},
                {"name": "g", "type": "node", "request": "launch", "runtimeExecutable": "npm"}
            ]}"#,
            r#"{"tasks": [{"label": "tout", "dependsOn": ["a"]}]}"#,
        );
        for (name, said) in [
            ("a", "attacher"),
            ("b", "${input:quoi}"),
            ("c", "envFile"),
            ("d", "php"),
            ("e", "ne sait pas lancer la tâche « tout »"),
            ("f", "ne trouve pas la tâche « rien »"),
            ("g", "runtimeExecutable"),
            ("h", "n'a plus"),
        ] {
            let error = launch(&root, name, None).unwrap_err();
            assert!(error.contains(said), "{name} : {error}");
        }
    }
}
