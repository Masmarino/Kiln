//! Envoyer des changements de l'agent dans une pull request, sans toucher aux fichiers, à l'index ni à la branche en cours.
//!
//! Le commit se fabrique à côté, sur la branche visée telle que GitHub la connaît : le travail en cours n'y entre pas. Les
//! fichiers y passent par les mêmes conversions que `git add` (fins de ligne, filtres). Si la branche visée a bougé, on
//! fusionne ; en cas de désaccord, rien n'est envoyé.
//!
//! Ce qui est parti n'est plus à relire : la référence avance, et la suite de la tâche s'ajoute à la même pull request.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Stdio,
};

use serde::{Deserialize, Serialize};

use super::{Change, Content, Kind, Merged, Part, Workcopy, merge, parse_blobs, write};

/// Une pull request née d'une tâche.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    /// `propriétaire/nom`.
    pub repository: String,
    /// La branche où elle veut entrer.
    pub base: String,
    pub branch: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
    /// Absente quand la branche est partie mais que GitHub n'a pas créé la pull request.
    pub url: Option<String>,
}

/// Ce qu'il faut savoir avant d'envoyer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ready {
    /// Le dépôt distant, tel que Git le nomme.
    pub remote: String,
    pub repository: String,
    pub public: bool,
    pub base: String,
    /// La pull request déjà ouverte par cette tâche : on y ajoute un commit.
    pub open: Option<Pull>,
    /// Les fichiers du projet qui diffèrent de la branche visée : la tâche en dépend peut-être, et ils ne partent pas.
    pub missing: Vec<String>,
    /// Les crochets de commit du projet, que Kiln ne lance pas.
    pub hooks: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    /// Ces fichiers ont changé au même endroit dans la branche visée : rien n'est parti.
    Clash(Vec<String>),
}

/// Le projet, son dépôt, et de quoi travailler à côté de son index.
pub(super) struct Aside<'a> {
    root: &'a Path,
    index: Option<PathBuf>,
    /// Le dossier que Git prend pour celui du projet.
    tree: Option<(PathBuf, PathBuf)>,
}

impl<'a> Aside<'a> {
    pub(super) fn new(root: &'a Path) -> Self {
        Self {
            root,
            index: None,
            tree: None,
        }
    }

    pub(super) fn run(&self, args: &[&str], input: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
        let mut command = crate::trust::git(self.root);
        command
            .current_dir(self.tree.as_ref().map_or(self.root, |(_, tree)| tree))
            // Rien ne peut répondre à une question de Git ici.
            .env("GIT_TERMINAL_PROMPT", "0")
            // Lire l'état du projet ne réécrit pas son index.
            .env("GIT_OPTIONAL_LOCKS", "0");
        for setting in [
            "core.fsmonitor=false",
            "core.untrackedCache=false",
            "core.splitIndex=false",
            "core.sparseCheckout=false",
            "core.safecrlf=false",
        ] {
            command.args(["-c", setting]);
        }
        if let Some(index) = &self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        if let Some((git, tree)) = &self.tree {
            command.env("GIT_DIR", git).env("GIT_WORK_TREE", tree);
        }
        let mut child = command
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        // Sur un autre fil : Git peut répondre avant d'avoir tout lu, et les deux s'attendraient.
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            std::thread::spawn(move || stdin.write_all(&input).ok());
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }

    pub(super) fn text(&self, args: &[&str]) -> Result<String, String> {
        (self.run(args, None)).map(|out| String::from_utf8_lossy(&out).trim().to_owned())
    }

    fn names(&self, args: &[&str]) -> Result<BTreeSet<String>, String> {
        let out = self.run(args, None)?;
        Ok(String::from_utf8_lossy(&out)
            .split('\0')
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Les entrées de l'index : le mode et l'objet de chaque chemin.
    fn entries(&self) -> Result<BTreeMap<String, (String, String)>, String> {
        let out = self.run(&["ls-files", "--stage", "-z"], None)?;
        Ok(String::from_utf8_lossy(&out)
            .split('\0')
            .filter_map(|line| {
                let (info, path) = line.split_once('\t')?;
                let mut info = info.split(' ');
                Some((
                    path.to_owned(),
                    (info.next()?.to_owned(), info.next()?.to_owned()),
                ))
            })
            .collect())
    }

    fn blobs(&self, ids: &[&str]) -> Result<HashMap<String, Vec<u8>>, String> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let input = (ids.join("\n") + "\n").into_bytes();
        parse_blobs(&self.run(&["cat-file", "--batch"], Some(input))?)
    }
}

/// Le dépôt distant du projet : `origin`, sinon le seul qu'il ait.
pub(super) fn remote(git: &Aside) -> Result<String, String> {
    let list = git.text(&["remote"])?;
    let names: Vec<&str> = list.lines().collect();
    match names[..] {
        [] => Err("ce projet n'a pas de dépôt distant".into()),
        _ if names.contains(&"origin") => Ok("origin".into()),
        [only] => Ok(only.to_owned()),
        _ => Err("plusieurs dépôts distants, et aucun ne s'appelle « origin »".into()),
    }
}

fn remote_ref(remote: &str, branch: &str) -> String {
    format!("refs/remotes/{remote}/{branch}")
}

/// Va chercher la branche, sans toucher à celles du projet.
fn fetch(git: &Aside, remote: &str, branch: &str) -> Result<(), String> {
    let spec = format!("+refs/heads/{branch}:{}", remote_ref(remote, branch));
    let args = ["fetch", "--quiet", "--no-tags", "--", remote, &spec];
    git.run(&args, None).map(drop)
}

#[cfg(unix)]
fn runs(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    (path.metadata()).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runs(path: &Path) -> bool {
    path.is_file()
}

/// Les crochets de commit que le projet lancerait.
fn hooks(git: &Aside) -> Vec<String> {
    let Ok(dir) = git.text(&["rev-parse", "--git-path", "hooks"]) else {
        return Vec::new();
    };
    let dir = git.root.join(dir);
    (["pre-commit", "prepare-commit-msg", "commit-msg"].iter())
        // Comme Git : un crochet qui n'est pas exécutable ne compte pas.
        .filter(|name| runs(&dir.join(name)))
        .map(|name| (*name).to_owned())
        .collect()
}

/// Ce que le projet a et que la branche visée n'a pas, ou pas pareil. Ce qui n'a changé que dans la branche visée ne compte
/// pas.
fn missing(git: &Aside, tip: &str) -> Result<Vec<String>, String> {
    let against = |state: &str| git.names(&["diff", "--name-only", "--no-renames", "-z", state]);
    let mut found = against(tip)?;
    if let Ok(common) = git.text(&["merge-base", "HEAD", tip]) {
        let mine = against(&common)?;
        found.retain(|path| mine.contains(path));
    }
    let known = git.names(&["ls-tree", "-r", "--name-only", "-z", tip])?;
    let new = git.names(&["ls-files", "--others", "--exclude-standard", "-z"])?;
    found.extend(new.into_iter().filter(|path| !known.contains(path)));
    Ok(found.into_iter().collect())
}

/// La pull request où ajouter un commit ; aucune : il en faut une nouvelle.
fn target(
    before: Option<&Pull>,
    fixing: bool,
    place: &crate::github::Place,
    state: impl Fn(&str) -> Result<String, String>,
) -> Result<Option<Pull>, String> {
    let Some(pull) = before else {
        return Ok(None);
    };
    if pull.repository != place.repository {
        return if fixing {
            Err(format!(
                "la pull request est dans {}, pas dans {}",
                pull.repository, place.repository
            ))
        } else {
            Ok(None)
        };
    }
    let open = match &pull.url {
        Some(url) => match state(url)?.as_str() {
            "OPEN" => true,
            // Fusionnée, son code est dans la branche visée : la suite peut en faire une nouvelle.
            "CLOSED" if fixing => {
                return Err("cette pull request est fermée : rien ne peut y être ajouté".into());
            }
            _ => false,
        },
        None => true,
    };
    if open && pull.branch == place.branch {
        return Err(format!(
            "{} est la branche principale : Kiln n'y envoie rien",
            pull.branch
        ));
    }
    Ok(open.then(|| pull.clone()))
}

/// Demande à GitHub et au projet de quoi remplir le formulaire. `before` : la pull request déjà faite par cette tâche, ou celle
/// qu'elle corrige si `fixing`.
pub fn prepare(root: &Path, before: Option<&Pull>, fixing: bool) -> Result<Ready, String> {
    let git = Aside::new(root);
    let remote = remote(&git)?;
    let url = git.text(&["remote", "get-url", "--", &remote])?;
    let place = crate::github::place(root, &url)?;
    if let Some(parent) = place.parent {
        return Err(format!(
            "{} est une copie de {parent} : Kiln ne sait pas encore proposer une pull request depuis une copie",
            place.repository
        ));
    }
    let found = |url: &str| crate::github::state(root, url);
    let open = target(before, fixing, &place, found)?;
    let base = match before {
        Some(pull) if fixing => pull.base.clone(),
        _ => (open.as_ref()).map_or(place.branch, |pull| pull.base.clone()),
    };
    fetch(&git, &remote, &base)?;
    Ok(Ready {
        // Une correction part du code de la pull request : le projet n'y est pour rien.
        missing: if fixing {
            Vec::new()
        } else {
            missing(&git, &remote_ref(&remote, &base))?
        },
        hooks: hooks(&git),
        remote,
        repository: place.repository,
        public: place.public,
        base,
        open,
    })
}

/// Un nom de branche tiré d'un titre.
pub fn branch_name(title: &str) -> String {
    let mut name = String::new();
    for c in title.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => name.push(c),
            'à' | 'â' | 'ä' => name.push('a'),
            'ç' => name.push('c'),
            'é' | 'è' | 'ê' | 'ë' => name.push('e'),
            'î' | 'ï' => name.push('i'),
            'ô' | 'ö' => name.push('o'),
            'ù' | 'û' | 'ü' => name.push('u'),
            'œ' => name.push_str("oe"),
            _ if !name.is_empty() && !name.ends_with('-') => name.push('-'),
            _ => {}
        }
        if name.len() > 40 {
            // Pas au milieu d'un mot, s'il y en a plusieurs.
            name.truncate(name.rfind('-').unwrap_or(40));
            break;
        }
    }
    let name = name.trim_matches('-');
    format!("kiln/{}", if name.is_empty() { "tache" } else { name })
}

/// Les chemins dont un fichier prendrait la place d'un dossier de la branche visée, ou l'inverse.
fn collides(path: &str, known: &BTreeMap<String, (String, String)>, gone: &BTreeSet<&str>) -> bool {
    let above = (path.match_indices('/')).any(|(at, _)| {
        let dir = &path[..at];
        known.contains_key(dir) && !gone.contains(dir)
    });
    let inside = format!("{path}/");
    let below = (known.range(inside.clone()..))
        .take_while(|(name, _)| name.starts_with(&inside))
        .any(|(name, _)| !gone.contains(name.as_str()));
    above || below
}

/// Comme ces fichiers seraient dans Git : par `git add`, dans un dossier à part.
fn converted(
    git: &Aside,
    tip_index: &Path,
    attributes: &[(&str, &Content)],
    files: &[(&str, &Content)],
) -> Result<BTreeMap<String, (String, String)>, String> {
    if files.is_empty() {
        return Ok(BTreeMap::new());
    }
    let place = tempfile::tempdir().map_err(|e| e.to_string())?;
    // Sans lien : Git compare des chemins réels.
    let place = crate::platform::canonical(place.path())
        .map(|real| (real, place))
        .map_err(|e| e.to_string())?;
    let tree = place.0.join("projet");
    let index = place.0.join("index");
    fs::create_dir(&tree)
        .and_then(|()| fs::copy(tip_index, &index).map(drop))
        .map_err(|e| e.to_string())?;
    for (path, content) in attributes.iter().chain(files) {
        write(&tree, path, Some(content))?;
    }
    let aside = Aside {
        root: git.root,
        index: Some(index),
        tree: Some((
            PathBuf::from(git.text(&["rev-parse", "--absolute-git-dir"])?),
            tree,
        )),
    };
    let names: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
    aside.run(
        &[
            "--literal-pathspecs",
            "add",
            "--force",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ],
        Some(names.join("\0").into_bytes()),
    )?;
    let mut entries = aside.entries()?;
    entries.retain(|path, _| names.contains(&path.as_str()));
    Ok(entries)
}

/// Le commit de ces changements sur `tip`, ou les fichiers en désaccord.
fn commit(
    root: &Path,
    tip: &str,
    changes: &[(&str, &Option<Content>, Option<Content>)],
    message: &str,
) -> Result<Result<String, Vec<String>>, String> {
    let place = tempfile::tempdir().map_err(|e| e.to_string())?;
    let index = place.path().join("index");
    let git = Aside {
        index: Some(index.clone()),
        ..Aside::new(root)
    };
    git.run(&["read-tree", tip], None)?;
    let known = git.entries()?;

    // Les attributs de la branche visée, puis ceux que les changements y mettent.
    let is_attributes = |path: &str| path == ".gitattributes" || path.ends_with("/.gitattributes");
    let ids: Vec<(&str, &str)> = (known.iter())
        .filter(|(path, (mode, _))| is_attributes(path) && mode.starts_with("100"))
        .map(|(path, (_, id))| (path.as_str(), id.as_str()))
        .collect();
    let blobs = git.blobs(&ids.iter().map(|(_, id)| *id).collect::<Vec<_>>())?;
    let attributes: Vec<(&str, Content)> = (ids.iter())
        .filter_map(|(path, id)| {
            let data = blobs.get(*id)?.clone();
            Some((*path, Content { data, exec: false }))
        })
        .collect();
    let old_attributes: Vec<_> = attributes.iter().map(|(p, c)| (*p, c)).collect();
    let new_attributes: Vec<_> = (old_attributes.iter().copied())
        .filter(|(path, _)| {
            !changes
                .iter()
                .any(|(p, _, wanted)| p == path && wanted.is_none())
        })
        .collect();
    let old: Vec<_> = (changes.iter())
        .filter_map(|(path, old, _)| Some((*path, old.as_ref()?)))
        .collect();
    let wanted: Vec<_> = (changes.iter())
        .filter_map(|(path, _, wanted)| Some((*path, wanted.as_ref()?)))
        .collect();
    let old = converted(&git, &index, &old_attributes, &old)?;
    let wanted = converted(&git, &index, &new_attributes, &wanted)?;

    let ids: BTreeSet<&str> = (changes.iter())
        .flat_map(|(path, ..)| [&known, &old, &wanted].map(|side| side.get(*path)))
        .flatten()
        .filter(|(mode, _)| mode.starts_with("100"))
        .map(|(_, id)| id.as_str())
        .collect();
    let blobs = git.blobs(&ids.into_iter().collect::<Vec<_>>())?;
    let content = |side: &BTreeMap<String, (String, String)>, path: &str, exec: Option<bool>| {
        side.get(path).and_then(|(mode, id)| {
            Some(Content {
                data: blobs.get(id)?.clone(),
                exec: exec.unwrap_or(mode == "100755"),
            })
        })
    };
    let gone: BTreeSet<&str> = (changes.iter())
        .filter(|(_, _, wanted)| wanted.is_none())
        .map(|(path, ..)| *path)
        .collect();
    let (mut clashes, mut lines) = (Vec::new(), Vec::new());
    let nothing = "0".repeat(tip.len());
    for (path, before, after) in changes {
        // Un lien ou un sous-module dans la branche visée.
        let odd = known.get(*path).is_some_and(|(m, _)| !m.starts_with("100"));
        if odd || after.is_some() && collides(path, &known, &gone) {
            clashes.push((*path).to_owned());
            continue;
        }
        // Les droits viennent de la copie : sous Windows, Git ne les voit pas.
        let base = content(&old, path, before.as_ref().map(|c| c.exec));
        let theirs = content(&wanted, path, after.as_ref().map(|c| c.exec));
        let Merged::Clean(result) = merge(&base, &theirs, &content(&known, path, None))? else {
            clashes.push((*path).to_owned());
            continue;
        };
        match result {
            // Les suppressions d'abord : un dossier peut prendre la place d'un fichier.
            None if known.contains_key(*path) => {
                lines.insert(0, format!("0 {nothing}\t{path}\0"));
            }
            None => {}
            Some(result) => {
                let id = ([&wanted, &known].iter())
                    .filter_map(|side| side.get(*path))
                    .find(|(_, id)| blobs.get(id) == Some(&result.data))
                    .map(|(_, id)| id.clone());
                let id = match id {
                    Some(id) => id,
                    None => {
                        let out = git.run(&["hash-object", "-w", "--stdin"], Some(result.data))?;
                        String::from_utf8_lossy(&out).trim().to_owned()
                    }
                };
                let mode = if result.exec { "100755" } else { "100644" };
                lines.push(format!("{mode} {id}\t{path}\0"));
            }
        }
    }
    if !clashes.is_empty() {
        return Ok(Err(clashes));
    }
    git.run(
        &["update-index", "-z", "--index-info"],
        Some(lines.concat().into_bytes()),
    )?;
    let tree = git.text(&["write-tree"])?;
    if tree == git.text(&["rev-parse", &format!("{tip}^{{tree}}")])? {
        return Err("ces changements sont déjà dans la branche visée".into());
    }
    let mut args = vec!["commit-tree", &tree, "-p", tip];
    // `commit-tree` ne regarde pas ce réglage, au contraire de `git commit`.
    let signed = git.text(&["config", "--type=bool", "--get", "commit.gpgSign"]);
    if signed.as_deref() == Ok("true") {
        args.push("-S");
    }
    let made = git.run(&args, Some(message.as_bytes().to_vec()))?;
    Ok(Ok(String::from_utf8_lossy(&made).trim().to_owned()))
}

impl Workcopy {
    /// Envoie ces changements dans la branche `branch` du dépôt distant : une nouvelle, faite sur `ready.base`, ou celle de la
    /// pull request ouverte. Ils ne sont alors plus à relire.
    pub fn send(
        &self,
        root: &Path,
        parts: &[Part],
        ready: &Ready,
        branch: &str,
        message: &str,
    ) -> Result<Outcome, String> {
        if parts.is_empty() {
            return Err("aucun changement choisi".into());
        }
        if message.trim().is_empty() {
            return Err("le titre est vide".into());
        }
        if let Some((change, _)) = (parts.iter()).find(|(c, _)| c.kind == Kind::Unsupported) {
            return Err(format!("{} est un lien : à envoyer à la main", change.path));
        }
        let git = Aside::new(root);
        let full = format!("refs/heads/{branch}");
        if branch.starts_with('-') || git.run(&["check-ref-format", &full], None).is_err() {
            return Err(format!("« {branch} » n'est pas un nom de branche"));
        }
        let there = git.text(&["ls-remote", "--", &ready.remote, &full])?;
        let onto = match (&ready.open, there.is_empty()) {
            (Some(pull), false) if pull.branch == branch => branch,
            (Some(_), _) => return Err(format!("la branche {branch} n'est plus sur GitHub")),
            (None, false) => {
                return Err(format!(
                    "la branche {branch} existe déjà sur GitHub : choisissez un autre nom"
                ));
            }
            (None, true) => &ready.base,
        };
        fetch(&git, &ready.remote, onto)?;
        let tip = git.text(&["rev-parse", &remote_ref(&ready.remote, onto)])?;
        let changes: Vec<_> = (parts.iter())
            .map(|(change, part)| (change.path.as_str(), &change.old, change.taking(*part)))
            .collect();
        let head = self.head()?;
        let commit = match commit(root, &tip, &changes, &format!("{}\n", message.trim()))? {
            Ok(commit) => commit,
            Err(paths) => return Ok(Outcome::Clash(paths)),
        };
        // Sans `--force` : GitHub refuse si la branche a bougé entre-temps.
        let spec = format!("{commit}:{full}");
        git.run(&["push", "--quiet", "--", &ready.remote, &spec], None)?;
        let reference: Vec<_> = (changes.into_iter())
            .map(|(path, _, wanted)| (path, wanted))
            .collect();
        self.advance(&head, &reference).map_err(|e| {
            format!("la branche {branch} est envoyée, mais la relecture n'a pas suivi : {e}")
        })?;
        Ok(Outcome::Sent)
    }
}

/// Un envoi, tel qu'il était à l'écran au moment du clic.
#[derive(Debug, Clone)]
pub struct Job {
    pub root: PathBuf,
    pub copy: Workcopy,
    /// Vide quand il ne reste qu'à créer la pull request.
    pub parts: Vec<(Change, Option<Vec<usize>>)>,
    pub ready: Ready,
    /// La pull request voulue ; son titre et son texte sont aussi le message du commit.
    pub pull: Pull,
}

/// Ce qu'un envoi a donné.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Published {
    /// Tout est fait : la pull request a son adresse.
    Done(Pull),
    /// La branche est partie, mais GitHub n'a pas créé la pull request.
    Half(Pull, String),
    Clash(Vec<String>),
}

impl Job {
    /// Envoie la branche, puis crée la pull request si elle n'existe pas.
    pub fn publish(self) -> Result<Published, String> {
        self.publish_with(crate::github::propose)
    }

    fn publish_with(
        self,
        propose: impl Fn(&Path, &Pull) -> Result<String, String>,
    ) -> Result<Published, String> {
        let mut pull = self.pull;
        if pull.title.trim().is_empty() {
            return Err("le titre est vide".into());
        }
        if !self.parts.is_empty() || self.ready.open.is_none() {
            let parts: Vec<Part> = (self.parts.iter())
                .map(|(change, part)| (change, part.as_deref()))
                .collect();
            let message = format!("{}\n\n{}", pull.title.trim(), pull.body.trim());
            let sent = (self.copy).send(&self.root, &parts, &self.ready, &pull.branch, &message)?;
            if let Outcome::Clash(paths) = sent {
                return Ok(Published::Clash(paths));
            }
        }
        match (&self.ready.open, &pull.url) {
            // Un commit de plus : la pull request garde son titre et son texte.
            (Some(open), Some(_)) => Ok(Published::Done(open.clone())),
            _ => match propose(&self.root, &pull) {
                Ok(url) => {
                    pull.url = Some(url);
                    Ok(Published::Done(pull))
                }
                Err(error) => Ok(Published::Half(pull, error)),
            },
        }
    }
}

#[cfg(test)]
mod tests;
