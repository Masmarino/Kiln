//! Lire ce que change une pull request sans changer de branche : ses commits arrivent dans le dépôt, sans nom et sans que rien
//! n'en sorte. Aucun fichier du projet n'est écrit et rien de son code ne se lance.

use std::{collections::HashMap, path::Path};

use super::{
    Change, MAX_BYTES, compare,
    demande::{Aside, remote},
    parse_blobs,
};

/// Le `propriétaire/nom` au bout d'une adresse, https ou SSH.
fn slug(url: &str) -> String {
    let url = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let mut parts = url.rsplit(['/', ':']);
    let name = parts.next().unwrap_or_default();
    format!("{}/{name}", parts.next().unwrap_or_default()).to_lowercase()
}

/// Le dépôt distant du projet qui porte ce nom sur GitHub.
fn source(git: &Aside, repository: &str) -> Result<String, String> {
    for name in git.text(&["remote"])?.lines() {
        if git
            .text(&["remote", "get-url", "--", name])
            .is_ok_and(|url| slug(&url) == repository.to_lowercase())
        {
            return Ok(name.to_owned());
        }
    }
    // Un dépôt renommé garde son ancienne adresse, et une copie connaît les commits de son origine.
    remote(git)
}

/// Des contenus du dépôt. Un fichier énorme n'est pas lu : il est montré comme un fichier binaire.
fn blobs(git: &Aside, ids: &[&str]) -> Result<HashMap<String, Vec<u8>>, String> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ask = |mode: &str, ids: &[&str]| {
        git.run(&["cat-file", mode], Some((ids.join("\n") + "\n").into()))
    };
    let sizes = ask("--batch-check=%(objectname) %(objectsize)", ids)?;
    let sizes = String::from_utf8_lossy(&sizes).into_owned();
    let (mut small, mut found) = (Vec::new(), HashMap::new());
    for line in sizes.lines() {
        let (id, size) = line.split_once(' ').ok_or("réponse de Git illisible")?;
        if size.parse().is_ok_and(|size: usize| size <= MAX_BYTES) {
            small.push(id);
        } else {
            found.insert(id.to_owned(), vec![0]);
        }
    }
    if !small.is_empty() {
        found.extend(parse_blobs(&ask("--batch", &small)?)?);
    }
    Ok(found)
}

fn is_commit(id: &str) -> bool {
    id.len() >= 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Va chercher ces commits de `repository`, sans leur donner de nom dans le projet.
fn fetch(git: &Aside, repository: &str, commits: &[&str]) -> Result<(), String> {
    if !commits.iter().all(|id| is_commit(id)) {
        return Err("GitHub a donné un commit illisible".into());
    }
    let from = source(git, repository)?;
    let mut fetch = vec!["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"];
    fetch.extend(["--no-recurse-submodules", "--", &from]);
    fetch.extend(commits);
    git.run(&fetch, None).map(drop)
}

/// S'assure que le projet a ce commit. Git efface un jour ceux qui n'ont pas de nom.
pub fn obtain(root: &Path, repository: &str, commit: &str) -> Result<(), String> {
    let git = Aside::new(root);
    let known = format!("{commit}^{{commit}}");
    if is_commit(commit) && git.run(&["cat-file", "-e", &known], None).is_ok() {
        return Ok(());
    }
    fetch(&git, repository, &[commit])
}

/// Ce que `head` change depuis qu'il a quitté `base`, comme GitHub le montre. Les deux sont des commits de `repository`.
pub fn changes(
    root: &Path,
    repository: &str,
    base: &str,
    head: &str,
) -> Result<Vec<Change>, String> {
    let git = Aside::new(root);
    fetch(&git, repository, &[base, head])?;
    let start = git.text(&["merge-base", base, head]).map_err(|_| {
        "le début de cette pull request manque dans votre copie du dépôt : lancez « git fetch --unshallow »"
            .to_owned()
    })?;
    let raw = git.run(
        &[
            "diff-tree",
            "-r",
            "--raw",
            "--no-abbrev",
            "--find-renames",
            "-z",
            &start,
            head,
        ],
        None,
    )?;
    compare(&raw, |ids| blobs(&git, ids))
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, Mark};
    use super::*;
    use std::{fs, process::Command};

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?} : {error}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[test]
    fn addresses_name_their_repository() {
        for url in [
            "https://github.com/Moi/Kiln.git",
            "https://jeton@github.com/moi/kiln/",
            "git@github.com:moi/kiln.git",
            "ssh://git@perso/moi/kiln",
        ] {
            assert_eq!(slug(url), "moi/kiln", "{url}");
        }
    }

    #[test]
    fn a_pull_request_is_read_without_touching_the_project() {
        let temp = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(temp.path()).unwrap();
        git(&dir, &["init", "-q", "--bare", "-b", "main", "github.git"]);
        let github = dir.join("github.git");
        git(
            &github,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        git(&dir, &["init", "-q", "-b", "main", "autre"]);
        let other = dir.join("autre");
        let long: String = (1..=30).map(|n| format!("ligne {n}\n")).collect();
        fs::write(other.join("a.txt"), &long).unwrap();
        fs::write(other.join("vieux.txt"), long.replace("ligne", "mot")).unwrap();
        git(&other, &["add", "."]);
        git(&other, &["commit", "-qm", "un"]);
        git(&other, &["push", "-q", "../github.git", "main"]);
        git(&dir, &["clone", "-q", "github.git", "projet"]);
        let root = dir.join("projet");

        git(&other, &["switch", "-qc", "pr"]);
        fs::write(
            other.join("a.txt"),
            long.replace("ligne 5\n", "LIGNE\u{202e} 5\n"),
        )
        .unwrap();
        git(&other, &["mv", "vieux.txt", "neuf.txt"]);
        let renamed = long.replace("ligne", "mot").replace("mot 9\n", "MOT 9\n");
        fs::write(other.join("neuf.txt"), renamed).unwrap();
        fs::write(other.join("gros.txt"), vec![b'a'; MAX_BYTES + 1]).unwrap();
        git(&other, &["add", "."]);
        git(&other, &["commit", "-qm", "pr"]);
        git(
            &other,
            &["push", "-q", "../github.git", "pr:refs/pull/1/head"],
        );
        let head = git(&other, &["rev-parse", "HEAD"]);
        // `main` avance ailleurs : ce n'est pas la pull request qui l'a changé.
        git(&other, &["switch", "-q", "main"]);
        fs::write(other.join("ailleurs.txt"), "x\n").unwrap();
        git(&other, &["add", "."]);
        git(&other, &["commit", "-qm", "deux"]);
        git(&other, &["push", "-q", "../github.git", "main"]);
        let base = git(&other, &["rev-parse", "HEAD"]);

        fs::write(root.join("a.txt"), "en cours\n").unwrap();
        let state = |root: &Path| {
            let refs = git(root, &["for-each-ref"]);
            (
                refs,
                git(root, &["status", "--porcelain"]),
                git(root, &["rev-parse", "HEAD"]),
            )
        };
        let before = state(&root);
        let found = changes(&root, "x/github", &base, &head).unwrap();
        assert_eq!(state(&root), before);
        assert!(!root.join(".git/FETCH_HEAD").exists());

        let names: Vec<_> = (found.iter())
            .map(|c| (c.path.as_str(), c.kind, c.counts()))
            .collect();
        assert_eq!(
            names,
            [
                ("a.txt", Kind::Modified, (1, 1)),
                ("gros.txt", Kind::New, (0, 0)),
                ("neuf.txt", Kind::Modified, (1, 1)),
            ]
        );
        assert_eq!(found[2].from.as_deref(), Some("vieux.txt"));
        assert!(found[0].hides_characters() && !found[2].hides_characters());
        let line = (found[0].blocks[0].lines.iter()).find(|l| l.mark == Mark::Added);
        assert_eq!(line.unwrap().number, 5);
        assert_eq!(line.unwrap().readable(), "LIGNE⟨202E⟩ 5");

        assert!(changes(&root, "x/github", "--upload-pack=x", &head).is_err());
    }
}
