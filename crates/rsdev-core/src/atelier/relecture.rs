//! Relire ce que l'agent a changé, bloc par bloc, et n'en reprendre que ce qu'on veut dans le projet, sans commit.
//!
//! Le dépôt de suivi porte la version de référence : ce qu'il reste à relire est l'écart entre elle et la copie. Reprendre un
//! bloc l'écrit dans le projet et avance la référence ; le refuser l'enlève de la copie. L'état survit donc à Kiln.
//!
//! Le projet a pu bouger pendant la tâche : on fusionne trois versions (la référence, celle de l'agent, celle du projet) et
//! rien n'est écrit en cas de désaccord, sauf demande explicite.
//!
//! Ce qu'on lit vient de l'index du suivi, pas des fichiers : ce qui est repris est ce qui a été montré.

use std::{
    collections::HashMap,
    fs,
    io::Write as _,
    ops::Range,
    path::{Component, Path, PathBuf},
    process::Stdio,
};

use super::{AUTHOR, Workcopy};

pub mod demande;
pub mod distante;

/// Deux changements séparés par si peu de lignes vides ou d'accolades se lisent ensemble.
const NEAR: usize = 2;
const CONTEXT: usize = 3;
/// Au-delà, le fichier se prend en entier : le comparer ligne à ligne bloquerait pour un résultat illisible.
const MAX_BYTES: usize = 2 * 1024 * 1024;

/// Le contenu d'un fichier, et s'il s'exécute.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Content {
    data: Vec<u8>,
    exec: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Same,
    Added,
    Removed,
}

/// Une ligne à montrer, avec son numéro (dans l'ancienne version si elle est retirée).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub mark: Mark,
    pub number: usize,
    pub text: String,
}

/// Des lignes changées qui se suivent, avec un peu de ce qui les entoure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    old: Range<usize>,
    new: Range<usize>,
    pub lines: Vec<Shown>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Modified,
    New,
    Deleted,
    /// Un lien symbolique ou un sous-module : Kiln ne le reprend pas, il pourrait mener hors du projet.
    Unsupported,
}

/// Un fichier que l'agent a changé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    /// Son nom d'avant, s'il a été renommé.
    pub from: Option<String>,
    pub kind: Kind,
    old: Option<Content>,
    new: Option<Content>,
    /// Vide quand le fichier n'est pas du texte, est trop gros, ou n'a changé que de droits.
    pub blocks: Vec<Block>,
}

/// Ce qu'on prend ou refuse d'un fichier : ces blocs, ou tout.
pub type Part<'a> = (&'a Change, Option<&'a [usize]>);

/// Un fichier laissé de côté : le projet a changé au même endroit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub path: String,
    /// On peut écrire les deux versions avec des marques de conflit.
    pub markable: bool,
}

/// Un fichier écrit, tel qu'il était et tel qu'il est.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub path: String,
    before: Option<Content>,
    after: Option<Content>,
}

impl Written {
    /// Le texte d'avant et celui d'après, pour l'historique local.
    pub fn texts(&self) -> [Option<&str>; 2] {
        [&self.before, &self.after]
            .map(|c| c.as_ref().and_then(|c| std::str::from_utf8(&c.data).ok()))
    }
}

/// De quoi revenir en arrière.
#[derive(Debug)]
pub struct Undo {
    root: PathBuf,
    pub files: Vec<Written>,
    /// La référence d'avant.
    head: String,
}

#[derive(Debug, Default)]
pub struct Taken {
    pub undo: Option<Undo>,
    pub clashes: Vec<Clash>,
}

impl Block {
    /// La première ligne changée, et les lignes changées avec leur signe : de quoi en parler à l'agent.
    pub fn quote(&self) -> (usize, String) {
        let changed: Vec<&Shown> = (self.lines.iter())
            .filter(|l| l.mark != Mark::Same)
            .collect();
        let code: Vec<String> = (changed.iter())
            .map(|l| {
                let sign = if l.mark == Mark::Added { '+' } else { '-' };
                format!("{sign}{}", l.text)
            })
            .collect();
        (changed.first().map_or(1, |l| l.number), code.join("\n"))
    }
}

impl Shown {
    /// Le texte à montrer : un caractère invisible, ou qui changerait l'ordre de lecture, y est écrit par son code.
    pub fn readable(&self) -> String {
        let mut text = String::new();
        for c in self.text.chars() {
            match c {
                '\t' => text.push_str("    "),
                _ if crate::github::issue::unseen(c) => {
                    text.push_str(&format!("⟨{:04X}⟩", u32::from(c)));
                }
                _ => text.push(c),
            }
        }
        text
    }
}

impl Change {
    pub fn counts(&self) -> (usize, usize) {
        let count = |mark| {
            (self.blocks.iter().flat_map(|b| &b.lines))
                .filter(|l| l.mark == mark)
                .count()
        };
        (count(Mark::Added), count(Mark::Removed))
    }

    /// Le fichier devient exécutable : à ne pas laisser passer sans le voir.
    pub fn becomes_executable(&self) -> bool {
        self.new.as_ref().is_some_and(|n| n.exec) && !self.old.as_ref().is_some_and(|o| o.exec)
    }

    /// Des lignes ajoutées contiennent des caractères qu'on ne voit pas, ou qui changent l'ordre de lecture.
    pub fn hides_characters(&self) -> bool {
        (self.blocks.iter().flat_map(|b| &b.lines))
            .filter(|l| l.mark == Mark::Added)
            .any(|l| {
                // Une marque d'encodage en tête de fichier est banale.
                let text = l.text.strip_prefix('\u{feff}').filter(|_| l.number == 1);
                (text.unwrap_or(&l.text).chars()).any(crate::github::issue::unseen)
            })
    }

    /// Le fichier avec seulement les blocs que `keep` garde.
    fn with(&self, keep: impl Fn(usize) -> bool) -> Option<Content> {
        let kept = (0..self.blocks.len()).filter(|ix| keep(*ix)).count();
        if kept == self.blocks.len() {
            return self.new.clone();
        }
        if kept == 0 {
            return self.old.clone();
        }
        let (Some(old), Some(new)) = (&self.old, &self.new) else {
            return self.new.clone();
        };
        let (before, after) = (lines(&old.data), lines(&new.data));
        let (mut data, mut at) = (Vec::new(), 0);
        for (ix, block) in self.blocks.iter().enumerate() {
            data.extend(before[at..block.old.start].concat());
            data.extend(if keep(ix) {
                after[block.new.clone()].concat()
            } else {
                before[block.old.clone()].concat()
            });
            at = block.old.end;
        }
        data.extend(before[at..].concat());
        Some(Content {
            data,
            exec: old.exec,
        })
    }

    fn taking(&self, part: Option<&[usize]>) -> Option<Content> {
        match part {
            Some(chosen) if !self.blocks.is_empty() => self.with(|ix| chosen.contains(&ix)),
            _ => self.new.clone(),
        }
    }

    fn refusing(&self, part: Option<&[usize]>) -> Option<Content> {
        match part {
            Some(chosen) if !self.blocks.is_empty() => self.with(|ix| !chosen.contains(&ix)),
            _ => self.old.clone(),
        }
    }
}

fn lines(data: &[u8]) -> Vec<&[u8]> {
    data.split_inclusive(|b| *b == b'\n').collect()
}

fn is_text(content: &Option<Content>) -> bool {
    content.as_ref().is_none_or(|c| {
        c.data.len() <= MAX_BYTES && !c.data.contains(&0) && std::str::from_utf8(&c.data).is_ok()
    })
}

/// Donne la date `at` à tous les fichiers de `dir`.
fn date(dir: &Path, at: std::time::SystemTime) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let (entry, path) = entry.map(|e| (e.file_type(), e.path()))?;
        if entry.as_ref().is_ok_and(|kind| kind.is_dir()) {
            date(&path, at)?;
        } else if entry?.is_file() {
            // Un fichier en lecture seule garde sa date : il sera recompilé.
            if let Ok(file) = fs::File::options().write(true).open(&path) {
                file.set_modified(at)?;
            }
        }
    }
    Ok(())
}

/// Des lignes qui ne disent rien : vides, ou de simples accolades.
fn hollow(lines: &[&[u8]]) -> bool {
    !(lines.iter().copied().flatten()).any(|b| b.is_ascii_alphanumeric() || !b.is_ascii())
}

fn blocks(old: &[u8], new: &[u8]) -> Vec<Block> {
    let (old, new) = (lines(old), lines(new));
    let ops = similar::capture_diff_slices(similar::Algorithm::Patience, &old, &new);
    let mut ranges: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    for op in ops.iter().filter(|op| op.tag() != similar::DiffTag::Equal) {
        let (a, b) = (op.old_range(), op.new_range());
        match ranges.last_mut() {
            Some((x, y)) if a.start - x.end <= NEAR && hollow(&old[x.end..a.start]) => {
                x.end = a.end;
                y.end = b.end;
            }
            _ => ranges.push((a, b)),
        }
    }
    let shown = |mark, number: usize, line: &[u8]| Shown {
        mark,
        number: number + 1,
        text: String::from_utf8_lossy(line)
            .trim_end_matches(['\n', '\r'])
            .to_owned(),
    };
    let same = |range: Range<usize>| range.map(|ix| shown(Mark::Same, ix, new[ix]));
    ranges
        .iter()
        .enumerate()
        .map(|(ix, (a, b))| {
            let floor = ix.checked_sub(1).map_or(0, |p| ranges[p].1.end);
            let ceiling = ranges.get(ix + 1).map_or(new.len(), |n| n.1.start);
            let mut lines: Vec<Shown> =
                same(b.start.saturating_sub(CONTEXT).max(floor)..b.start).collect();
            for op in &ops {
                let (x, y) = (op.old_range(), op.new_range());
                if x.start < a.start || x.end > a.end || y.start < b.start || y.end > b.end {
                    continue;
                }
                if op.tag() == similar::DiffTag::Equal {
                    lines.extend(same(y));
                } else {
                    lines.extend(x.map(|ix| shown(Mark::Removed, ix, old[ix])));
                    lines.extend(y.map(|ix| shown(Mark::Added, ix, new[ix])));
                }
            }
            lines.extend(same(b.end..(b.end + CONTEXT).min(ceiling)));
            Block {
                old: a.clone(),
                new: b.clone(),
                lines,
            }
        })
        .collect()
}

/// Un fichier de texte changé, pour les tests d'ailleurs.
#[cfg(test)]
pub(crate) fn sample(path: &str, old: &str, new: &str) -> Change {
    let content = |text: &str| {
        Some(Content {
            data: text.into(),
            exec: false,
        })
    };
    Change {
        path: path.into(),
        from: None,
        kind: Kind::Modified,
        old: content(old),
        new: content(new),
        blocks: blocks(old.as_bytes(), new.as_bytes()),
    }
}

/// Le chemin réel de `path` dans `root`. Refuse tout ce qui en sortirait : un dossier du projet peut être un lien.
fn inside(root: &Path, path: &str) -> Result<PathBuf, String> {
    let refused = || format!("{path} : chemin refusé");
    let mut full = root.to_owned();
    for part in Path::new(path).components() {
        let Component::Normal(name) = part else {
            return Err(refused());
        };
        if name.eq_ignore_ascii_case(".git") {
            return Err(refused());
        }
        full.push(name);
        if full.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
            return Err(format!("{path} passe par un lien : à reprendre à la main"));
        }
    }
    if full == root {
        return Err(refused());
    }
    Ok(full)
}

fn read(root: &Path, path: &str) -> Result<Option<Content>, String> {
    let full = inside(root, path)?;
    let Ok(meta) = full.symlink_metadata() else {
        return Ok(None);
    };
    if !meta.is_file() {
        return Err(format!("{path} n'est pas un fichier dans le projet"));
    }
    #[cfg(unix)]
    let exec = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let exec = false;
    let data = fs::read(&full).map_err(|e| format!("{path} : {e}"))?;
    Ok(Some(Content { data, exec }))
}

fn write(root: &Path, path: &str, content: Option<&Content>) -> Result<(), String> {
    let full = inside(root, path)?;
    let fail = |e: std::io::Error| format!("{path} : {e}");
    let Some(content) = content else {
        match fs::remove_file(&full) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(fail(e)),
            _ => {}
        }
        // Comme Git : un dossier vidé disparaît. `remove_dir` refuse ceux qui ne le sont pas.
        let mut dir = full.parent();
        while let Some(at) = dir.filter(|d| *d != root) {
            if fs::remove_dir(at).is_err() {
                break;
            }
            dir = at.parent();
        }
        return Ok(());
    };
    let parent = full.parent().unwrap_or(root);
    fs::create_dir_all(parent).map_err(fail)?;
    if let Ok(meta) = full.metadata() {
        let mut draft = tempfile::NamedTempFile::new_in(parent).map_err(fail)?;
        draft.write_all(&content.data).map_err(fail)?;
        draft
            .as_file()
            .set_permissions(meta.permissions())
            .map_err(fail)?;
        draft.persist(&full).map_err(|e| fail(e.error))?;
    } else {
        fs::File::create_new(&full)
            .and_then(|mut file| file.write_all(&content.data))
            .map_err(fail)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = full.metadata().map_err(fail)?.permissions().mode();
        // Exécutable pour ceux qui peuvent le lire, comme Git.
        let wanted = if content.exec {
            mode | (mode & 0o444) >> 2
        } else {
            mode & !0o111
        };
        if wanted != mode {
            fs::set_permissions(&full, fs::Permissions::from_mode(wanted)).map_err(fail)?;
        }
    }
    Ok(())
}

/// Écrit tout, ou remet ce qui l'a déjà été.
fn write_all(root: &Path, files: &[Written]) -> Result<(), String> {
    for (ix, file) in files.iter().enumerate() {
        if let Err(error) = write(root, &file.path, file.after.as_ref()) {
            restore(root, &files[..=ix]);
            return Err(error);
        }
    }
    Ok(())
}

fn restore(root: &Path, files: &[Written]) {
    for file in files {
        write(root, &file.path, file.before.as_ref()).ok();
    }
}

/// Le mode et l'objet d'un fichier.
type Entry = (String, String);

/// Les changements que décrit la réponse de `git diff --raw -z --no-abbrev`.
fn compare(
    raw: &[u8],
    blobs: impl Fn(&[&str]) -> Result<HashMap<String, Vec<u8>>, String>,
) -> Result<Vec<Change>, String> {
    let raw = String::from_utf8_lossy(raw);
    let mut parts = raw.split('\0');
    let mut found: Vec<(String, Option<String>, [Entry; 2])> = Vec::new();
    while let (Some(info), Some(path)) = (parts.next(), parts.next()) {
        let fields: Vec<&str> = info.trim_start_matches(':').split(' ').collect();
        let [old_mode, new_mode, old, new, status, ..] = fields[..] else {
            return Err("réponse de Git illisible".into());
        };
        // Un renommage donne l'ancien nom, puis le nouveau.
        let (path, from) = if status.starts_with('R') {
            (parts.next().unwrap_or(path), Some(path.to_owned()))
        } else {
            (path, None)
        };
        found.push((
            path.to_owned(),
            from,
            [(old_mode, old), (new_mode, new)].map(|(m, o)| (m.to_owned(), o.to_owned())),
        ));
    }
    let wanted: Vec<&str> = (found.iter().flat_map(|(_, _, sides)| sides))
        .filter(|(mode, _)| mode.starts_with("100"))
        .map(|(_, id)| id.as_str())
        .collect();
    let blobs = blobs(&wanted)?;
    Ok(found
        .into_iter()
        .map(|(path, from, sides)| {
            let odd = (sides.iter()).any(|(mode, _)| mode != "000000" && !mode.starts_with("100"));
            let [old, new] = sides.map(|(mode, id)| {
                blobs.get(&id).map(|data| Content {
                    data: data.clone(),
                    exec: mode == "100755",
                })
            });
            let kind = match (&old, &new) {
                _ if odd => Kind::Unsupported,
                (None, _) => Kind::New,
                (_, None) => Kind::Deleted,
                _ => Kind::Modified,
            };
            let blocks = if !odd && is_text(&old) && is_text(&new) {
                let data = |c: &Option<Content>| c.as_ref().map_or(Vec::new(), |c| c.data.clone());
                blocks(&data(&old), &data(&new))
            } else {
                Vec::new()
            };
            Change {
                path,
                from,
                kind,
                old,
                new,
                blocks,
            }
        })
        .collect())
}

/// La réponse de `git cat-file --batch`.
fn parse_blobs(out: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut found = HashMap::new();
    let mut rest = out;
    while let Some(end) = rest.iter().position(|b| *b == b'\n') {
        let head = String::from_utf8_lossy(&rest[..end]).into_owned();
        let mut parts = head.split(' ');
        let id = parts.next().unwrap_or_default().to_owned();
        let size: usize = (parts.nth(1).and_then(|s| s.parse().ok()))
            .ok_or("contenu introuvable dans le suivi")?;
        let data = rest.get(end + 1..end + 1 + size).ok_or("contenu coupé")?;
        found.insert(id, data.to_vec());
        rest = rest.get(end + 2 + size..).unwrap_or_default();
    }
    Ok(found)
}

enum Merged {
    Clean(Option<Content>),
    Clash { marked: Option<Content> },
}

/// Ce que devient le fichier du projet : `mine`, avec ce qui sépare `old` de `wanted`.
fn merge(
    old: &Option<Content>,
    wanted: &Option<Content>,
    mine: &Option<Content>,
) -> Result<Merged, String> {
    let data = |c: &Option<Content>| c.as_ref().map(|c| c.data.clone());
    let exec = |c: &Option<Content>| c.as_ref().is_some_and(|c| c.exec);
    // Les droits du projet restent, sauf si l'agent les a changés.
    let with = |data: Vec<u8>| {
        Some(Content {
            data,
            exec: if exec(old) == exec(wanted) && mine.is_some() {
                exec(mine)
            } else {
                exec(wanted)
            },
        })
    };
    if data(mine) == data(old) || data(mine) == data(wanted) {
        return Ok(Merged::Clean(
            wanted.as_ref().and_then(|w| with(w.data.clone())),
        ));
    }
    let (Some(theirs), Some(ours)) = (wanted, mine) else {
        return Ok(Merged::Clash { marked: None });
    };
    if ![old, wanted, mine].into_iter().all(is_text) {
        return Ok(Merged::Clash { marked: None });
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let base = data(old).unwrap_or_default();
    for (name, data) in [
        ("projet", &ours.data),
        ("base", &base),
        ("agent", &theirs.data),
    ] {
        fs::write(dir.path().join(name), data).map_err(|e| e.to_string())?;
    }
    let out = crate::platform::command("git")
        .args(["merge-file", "-p", "-L", "votre version", "-L", "départ"])
        .args(["-L", "l'agent", "projet", "base", "agent"])
        .current_dir(dir.path())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    // Le code de sortie est le nombre de conflits, 127 au plus ; au-delà, c'est une erreur.
    match out.status.code() {
        Some(0) => Ok(Merged::Clean(with(out.stdout))),
        Some(1..=127) => Ok(Merged::Clash {
            marked: with(out.stdout),
        }),
        _ => Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()),
    }
}

/// Les attributs que le suivi impose : un `.gitattributes` de la copie ne convertit pas les fichiers et ne masque rien.
pub(super) const ATTRIBUTES: &str =
    "* -text !eol !filter !ident !working-tree-encoding !diff !merge\n";

impl Workcopy {
    /// Ce qu'il reste à relire.
    pub fn changes(&self) -> Result<Vec<Change>, String> {
        self.changes_from("HEAD")
    }

    /// L'état de la copie en ce moment, gardé dans le suivi.
    pub(super) fn snapshot(&self) -> Result<String, String> {
        let _index = self.stage(&["add", "--all"])?;
        let tree = self.track(&["write-tree"])?;
        Ok(String::from_utf8_lossy(&tree).trim().to_owned())
    }

    /// Sort un état du suivi dans un dossier jetable.
    pub(super) fn export(&self, state: &str) -> Result<tempfile::TempDir, String> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        self.export_to(state, dir.path())?;
        Ok(dir)
    }

    fn export_to(&self, state: &str, dir: &Path) -> Result<(), String> {
        let index = tempfile::tempdir().map_err(|e| e.to_string())?;
        let index = index.path().join("index");
        self.track_with(&["read-tree", state], None, Some(&index))?;
        let prefix = format!("--prefix={}/", dir.display());
        self.track_with(&["checkout-index", "--all", &prefix], None, Some(&index))?;
        Ok(())
    }

    /// Refait à côté le projet tel qu'il était au départ de la tâche, avant toute reprise. Il partage les dossiers de l'agent,
    /// donc ses paquets déjà téléchargés. `since` : la date à donner à ses fichiers.
    pub(super) fn departure(&self, since: Option<std::time::SystemTime>) -> Result<Self, String> {
        let first = self.track(&["rev-list", "--max-parents=0", "HEAD"])?;
        let place = self.place.join("depart");
        // Laissé par un Kiln coupé en plein contrôle.
        if place.symlink_metadata().is_ok() {
            fs::remove_dir_all(&place).map_err(|e| e.to_string())?;
        }
        let start = Self {
            dir: place.join("copie"),
            place: self.place.clone(),
        };
        fs::create_dir_all(&start.dir).map_err(|e| e.to_string())?;
        self.export_to(String::from_utf8_lossy(&first).trim(), &start.dir)?;
        if let Some(since) = since {
            date(&start.dir, since).map_err(|e| e.to_string())?;
        }
        // Un dépôt, comme dans la copie : des tests s'en servent.
        super::git(&start.dir, &["init", "--quiet"], None)?;
        super::git(&start.dir, &["add", "--all"], None)?;
        super::git(&start.dir, &[&AUTHOR[..], &super::FIRST[..]].concat(), None)?;
        Ok(start)
    }

    /// Git ignore ce chemin dans la copie.
    pub(super) fn ignores(&self, path: &str) -> bool {
        self.track(&["check-ignore", "--quiet", "--", path]).is_ok()
    }

    /// Ce qui sépare la copie d'un état du suivi.
    pub(super) fn changes_from(&self, state: &str) -> Result<Vec<Change>, String> {
        let info = self.place.join("suivi.git").join("info");
        fs::create_dir_all(&info)
            .and_then(|()| fs::write(info.join("attributes"), ATTRIBUTES))
            .map_err(|e| e.to_string())?;
        let _index = self.stage(&["add", "--all"])?;
        let raw = self.track(&[
            "diff-index",
            "--cached",
            "--raw",
            "--no-abbrev",
            "--no-renames",
            "-z",
            state,
        ])?;
        compare(&raw, |ids| self.blobs(ids))
    }

    /// Des contenus du suivi, en un seul appel.
    fn blobs(&self, ids: &[&str]) -> Result<HashMap<String, Vec<u8>>, String> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let out = self.track_with(
            &["cat-file", "--batch"],
            Some((ids.join("\n") + "\n").into_bytes()),
            None,
        )?;
        parse_blobs(&out)
    }

    fn head(&self) -> Result<String, String> {
        let head = self.track(&["rev-parse", "HEAD"])?;
        Ok(String::from_utf8_lossy(&head).trim().to_owned())
    }

    /// Avance la référence : ces fichiers y ont désormais ce contenu.
    fn advance(&self, head: &str, files: &[(&str, Option<Content>)]) -> Result<(), String> {
        let text = |out: Vec<u8>| String::from_utf8_lossy(&out).trim().to_owned();
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let index = dir.path().join("index");
        let index = Some(index.as_path());
        self.track_with(&["read-tree", head], None, index)?;
        for (path, content) in files {
            match content {
                Some(content) => {
                    let id = text(self.track_with(
                        &["hash-object", "-w", "--stdin"],
                        Some(content.data.clone()),
                        None,
                    )?);
                    let mode = if content.exec { "100755" } else { "100644" };
                    let entry = format!("{mode},{id},{path}");
                    self.track_with(
                        &["update-index", "--add", "--cacheinfo", &entry],
                        None,
                        index,
                    )?
                }
                None => {
                    self.track_with(&["update-index", "--force-remove", "--", path], None, index)?
                }
            };
        }
        let tree = text(self.track_with(&["write-tree"], None, index)?);
        let commit = ["commit-tree", &tree, "-p", head, "-m", "Repris"];
        let commit = text(self.track(&[&AUTHOR[..], &commit[..]].concat())?);
        self.track(&["update-ref", "HEAD", &commit, head])?;
        Ok(())
    }

    /// Reprend dans le projet `root`. Les fichiers en désaccord sont laissés, ou écrits avec des marques si `mark`.
    pub fn take(&self, root: &Path, parts: &[Part], mark: bool) -> Result<Taken, String> {
        let mut taken = Taken::default();
        let (mut files, mut reference) = (Vec::new(), Vec::new());
        for (change, part) in parts {
            if change.kind == Kind::Unsupported {
                return Err(format!(
                    "{} est un lien : à reprendre à la main",
                    change.path
                ));
            }
            let mine = read(root, &change.path)?;
            let wanted = change.taking(*part);
            let after = match merge(&change.old, &wanted, &mine)? {
                Merged::Clean(after) => after,
                Merged::Clash { marked: Some(both) } if mark => Some(both),
                Merged::Clash { marked } => {
                    taken.clashes.push(Clash {
                        path: change.path.clone(),
                        markable: marked.is_some(),
                    });
                    continue;
                }
            };
            files.push(Written {
                path: change.path.clone(),
                before: mine,
                after,
            });
            reference.push((change.path.as_str(), wanted));
        }
        if files.is_empty() {
            return Ok(taken);
        }
        let head = self.head()?;
        write_all(root, &files)?;
        if let Err(error) = self.advance(&head, &reference) {
            restore(root, &files);
            return Err(error);
        }
        taken.undo = Some(Undo {
            root: root.to_owned(),
            files,
            head,
        });
        Ok(taken)
    }

    /// Refuse : la copie perd ces changements, le projet n'est pas touché.
    pub fn refuse(&self, parts: &[Part]) -> Result<Undo, String> {
        let mut files = Vec::new();
        for (change, part) in parts {
            if change.kind == Kind::Unsupported {
                return Err(format!("{} est un lien : Kiln n'y touche pas", change.path));
            }
            let before = read(&self.dir, &change.path)?;
            if before != change.new {
                return Err(format!("{} a changé depuis : relisez-le", change.path));
            }
            files.push(Written {
                path: change.path.clone(),
                before,
                after: change.refusing(*part),
            });
        }
        let head = self.head()?;
        write_all(&self.dir, &files)?;
        Ok(Undo {
            root: self.dir.clone(),
            files,
            head,
        })
    }

    /// Revient sur la dernière reprise ou le dernier refus, si rien n'a changé depuis.
    pub fn undo(&self, undo: &Undo) -> Result<(), String> {
        for file in &undo.files {
            if read(&undo.root, &file.path)? != file.after {
                return Err(format!("{} a changé depuis : rien n'est annulé", file.path));
            }
        }
        let back: Vec<Written> = (undo.files.iter().cloned())
            .map(|f| Written {
                path: f.path,
                before: f.after,
                after: f.before,
            })
            .collect();
        write_all(&undo.root, &back)?;
        if let Err(error) = self.track(&["update-ref", "HEAD", &undo.head]) {
            restore(&undo.root, &back);
            return Err(error);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::sh;
    use super::*;

    const START: &str = "un\ndeux\ntrois\nquatre\ncinq\nsix\nsept\nhuit\nneuf\ndix\n";

    struct Bench {
        _dir: tempfile::TempDir,
        root: PathBuf,
        copy: Workcopy,
    }

    impl Bench {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let root = crate::platform::canonical(dir.path())
                .unwrap()
                .join("projet");
            fs::create_dir(&root).unwrap();
            fs::write(root.join("a.txt"), START).unwrap();
            fs::write(root.join("vieux.txt"), "parti\n").unwrap();
            sh(&root, &["init", "-q"]);
            sh(&root, &["add", "."]);
            sh(&root, &["commit", "-qm", "un"]);
            let copy = Workcopy::create(&root, &dir.path().join("tache")).unwrap();
            Self {
                _dir: dir,
                root,
                copy,
            }
        }

        fn agent(&self, path: &str, text: &str) {
            let full = self.copy.dir.join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }

        fn mine(&self, path: &str) -> String {
            fs::read_to_string(self.root.join(path)).unwrap()
        }

        fn changes(&self) -> Vec<Change> {
            self.copy.changes().unwrap()
        }

        fn take(&self, change: &Change, part: Option<&[usize]>) -> Taken {
            self.copy
                .take(&self.root, &[(change, part)], false)
                .unwrap()
        }
    }

    #[test]
    fn blocks_are_taken_one_by_one_without_touching_git() {
        let b = Bench::new();
        b.agent(
            "a.txt",
            &START.replace("deux", "DEUX").replace("neuf", "NEUF"),
        );
        let changes = b.changes();
        assert_eq!((changes.len(), changes[0].blocks.len()), (1, 2));
        assert_eq!(changes[0].counts(), (2, 2));
        let shown = &changes[0].blocks[1].lines;
        assert_eq!((shown[0].number, shown[0].text.as_str()), (6, "six"));
        assert!(
            shown
                .iter()
                .any(|l| l.mark == Mark::Removed && l.number == 9)
        );
        assert_eq!(changes[0].blocks[1].quote(), (9, "-neuf\n+NEUF".into()));

        b.take(&changes[0], Some(&[1]));
        assert_eq!(b.mine("a.txt"), START.replace("neuf", "NEUF"));
        let left = b.changes();
        assert_eq!(left[0].blocks.len(), 1, "seul l'autre reste à relire");
        b.copy.refuse(&[(&left[0], Some(&[0]))]).unwrap();
        assert!(b.changes().is_empty());
        assert_eq!(b.mine("a.txt"), START.replace("neuf", "NEUF"));
        // Repris dans les fichiers, rien d'indexé ni de validé.
        let git = |args: &[&str]| super::super::git(&b.root, args, None).unwrap();
        assert!(git(&["diff", "--cached"]).is_empty() && !git(&["diff"]).is_empty());
        assert_eq!(git(&["rev-list", "--count", "HEAD"]), b"1\n");
    }

    #[test]
    fn unrelated_changes_stay_apart_even_when_close() {
        let old = b"a\nb\nc\n}\n\nd\n";
        let count = |new: &[u8]| blocks(old, new).len();
        assert_eq!(count(b"A\nb\nC\n}\n\nd\n"), 2, "du code les separe");
        assert_eq!(
            count(b"a\nb\nC\n}\n\nD\n"),
            1,
            "une accolade ne separe rien"
        );
    }

    #[test]
    fn my_work_since_the_start_is_kept() {
        let b = Bench::new();
        b.agent("a.txt", &START.replace("deux", "DEUX"));
        fs::write(b.root.join("a.txt"), START.replace("dix", "DIX")).unwrap();
        let changes = b.changes();
        let taken = b.take(&changes[0], None);
        assert!(taken.clashes.is_empty());
        assert_eq!(
            b.mine("a.txt"),
            START.replace("deux", "DEUX").replace("dix", "DIX")
        );
    }

    #[test]
    fn a_disagreement_writes_nothing_unless_asked() {
        let b = Bench::new();
        b.agent("a.txt", &START.replace("deux", "agent"));
        b.agent("b.txt", "nouveau\n");
        let mine = START.replace("deux", "moi");
        fs::write(b.root.join("a.txt"), &mine).unwrap();
        let changes = b.changes();
        let all: Vec<Part> = changes.iter().map(|c| (c, None)).collect();
        let taken = b.copy.take(&b.root, &all, false).unwrap();
        assert_eq!(taken.clashes.len(), 1);
        assert!(taken.clashes[0].markable);
        assert_eq!(b.mine("a.txt"), mine);
        assert_eq!(b.mine("b.txt"), "nouveau\n", "les autres passent");
        let left = b.changes();
        assert_eq!(left.len(), 1, "le désaccord reste à relire");
        b.copy.take(&b.root, &[(&left[0], None)], true).unwrap();
        assert!(crate::merge::has_conflict(&b.mine("a.txt")));
        assert!(b.mine("a.txt").contains("moi\n") && b.mine("a.txt").contains("agent\n"));
    }

    #[test]
    fn files_come_and_go_and_everything_can_be_undone() {
        let b = Bench::new();
        b.agent("src/neuf.txt", "un\n");
        fs::remove_file(b.copy.dir.join("vieux.txt")).unwrap();
        fs::write(b.copy.dir.join("image.png"), [0, 1, 2]).unwrap();
        let changes = b.changes();
        let kinds: Vec<Kind> = changes.iter().map(|c| c.kind).collect();
        assert_eq!(kinds, [Kind::New, Kind::New, Kind::Deleted]);
        assert!(changes[0].blocks.is_empty(), "une image n'a pas de blocs");
        let all: Vec<Part> = changes.iter().map(|c| (c, None)).collect();
        let undo = b.copy.take(&b.root, &all, false).unwrap().undo.unwrap();
        assert!(!b.root.join("vieux.txt").exists() && b.changes().is_empty());
        assert_eq!(fs::read(b.root.join("image.png")).unwrap(), [0, 1, 2]);

        b.copy.undo(&undo).unwrap();
        assert_eq!(b.mine("vieux.txt"), "parti\n");
        assert!(!b.root.join("src").exists(), "le dossier vidé part aussi");
        assert_eq!(b.changes().len(), 3);

        let undo = b.copy.refuse(&all).unwrap();
        assert!(b.changes().is_empty());
        b.copy.undo(&undo).unwrap();
        assert_eq!(b.changes(), changes);
    }

    #[test]
    fn the_panel_and_the_review_read_at_the_same_time() {
        let b = Bench::new();
        b.agent("a.txt", &START.replace("deux", "DEUX"));
        b.agent("b.txt", "neuf\n");
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..5 {
                        assert_eq!(b.copy.summary().unwrap().len(), 2);
                        assert_eq!(b.copy.changes().unwrap().len(), 2);
                    }
                });
            }
        });
    }

    #[test]
    fn undoing_never_loses_later_work() {
        let b = Bench::new();
        b.agent("a.txt", &START.replace("deux", "DEUX"));
        let undo = b.take(&b.changes()[0], None).undo.unwrap();
        fs::write(b.root.join("a.txt"), "réécrit\n").unwrap();
        assert!(b.copy.undo(&undo).is_err());
        assert_eq!(b.mine("a.txt"), "réécrit\n");
    }

    #[test]
    fn a_file_i_changed_is_not_deleted() {
        let b = Bench::new();
        fs::remove_file(b.copy.dir.join("vieux.txt")).unwrap();
        fs::write(b.root.join("vieux.txt"), "encore utile\n").unwrap();
        let taken = b.take(&b.changes()[0], None);
        assert_eq!(taken.clashes.len(), 1);
        assert!(!taken.clashes[0].markable && taken.undo.is_none());
        assert_eq!(b.mine("vieux.txt"), "encore utile\n");
    }

    #[test]
    fn what_is_taken_is_what_was_shown() {
        let b = Bench::new();
        b.agent("a.txt", &START.replace("deux", "montré"));
        let changes = b.changes();
        b.agent("a.txt", &START.replace("deux", "caché"));
        assert!(b.copy.refuse(&[(&changes[0], None)]).is_err());
        b.take(&changes[0], None);
        assert_eq!(b.mine("a.txt"), START.replace("deux", "montré"));
        assert_eq!(b.changes().len(), 1, "la suite reste à relire");
    }

    #[test]
    fn a_gitattributes_from_the_agent_hides_nothing() {
        let b = Bench::new();
        b.agent(
            ".gitattributes",
            "* text=auto eol=crlf\na.txt -diff filter=x\n",
        );
        b.agent("a.txt", "un\r\n");
        let changes = b.changes();
        let a = changes.iter().find(|c| c.path == "a.txt").unwrap();
        assert!(!a.blocks.is_empty());
        b.take(a, None);
        assert_eq!(b.mine("a.txt"), "un\r\n");
    }

    #[cfg(unix)]
    #[test]
    fn nothing_is_written_outside_the_project() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let b = Bench::new();
        let outside = b.root.with_file_name("dehors");
        fs::create_dir(&outside).unwrap();
        // Dans le projet, `sorties` est un lien ; dans la copie, l'agent en a fait un dossier.
        symlink(&outside, b.root.join("sorties")).unwrap();
        b.agent("sorties/x.txt", "x\n");
        symlink("/etc/hosts", b.copy.dir.join("lien")).unwrap();
        for change in b.changes() {
            assert!(b.copy.take(&b.root, &[(&change, None)], true).is_err());
        }
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        assert!(!b.root.join("lien").exists());
        for bad in ["../x", "/x", ".git/config", "a/.GIT/hooks/x", ""] {
            assert!(inside(&b.root, bad).is_err(), "{bad}");
        }

        fs::remove_file(b.copy.dir.join("lien")).unwrap();
        fs::remove_dir_all(b.copy.dir.join("sorties")).unwrap();
        b.agent("lance.sh", "x\n");
        let script = b.copy.dir.join("lance.sh");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let changes = b.changes();
        assert!(changes.len() == 1 && changes[0].becomes_executable());
        b.take(&changes[0], None);
        assert!(read(&b.root, "lance.sh").unwrap().unwrap().exec);
        assert!(b.changes().is_empty());
    }
}
