//! Relire une pull request : ce qu'elle change, ce qui s'y est dit, et l'avis qu'on lui donne.
//!
//! L'avis se prépare sur cette machine et part en une fois, sur un clic : GitHub le garde en attente jusqu'à ce que tout y soit.
//! S'il manque une pièce, il est effacé et rien n'est publié.

use std::{
    collections::BTreeSet,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Stdio,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    corriger::{Failure, failures},
    explain,
    issue::{member, visible},
    text,
};
use crate::atelier::relecture::{Change, Mark, Shown, distante};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    /// Une ligne retirée.
    Old,
    New,
}

impl Side {
    pub fn of(mark: Mark) -> Self {
        if mark == Mark::Removed {
            Self::Old
        } else {
            Self::New
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Old => "LEFT",
            Self::New => "RIGHT",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Comment,
    Approve,
    Changes,
}

/// Ce que quelqu'un a écrit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub author: String,
    /// L'auteur peut écrire dans le dépôt.
    pub member: bool,
    pub when: String,
    pub text: String,
    /// Du texte que GitHub ne montre pas a été retiré.
    pub hidden: bool,
    /// L'avis donné avec, s'il y en a un.
    pub verdict: Option<Verdict>,
}

/// Une discussion sur une ligne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thread {
    pub id: String,
    pub path: String,
    pub side: Side,
    /// Absente quand la ligne a changé depuis, ou quand la discussion porte sur tout le fichier.
    pub line: Option<usize>,
    /// Le code dont on parlait.
    pub code: String,
    pub resolved: bool,
    pub outdated: bool,
    pub open: bool,
    pub said: Vec<Said>,
}

/// Une pull request, telle qu'elle est au moment où on l'ouvre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// Son nom interne chez GitHub.
    pub id: String,
    pub address: Address,
    pub title: String,
    pub author: String,
    pub member: bool,
    /// GitHub ne laisse pas approuver sa propre pull request.
    pub mine: bool,
    pub draft: bool,
    pub base: String,
    pub branch: String,
    /// Le commit lu.
    pub head: String,
    pub body: String,
    pub talk: Vec<Said>,
    pub threads: Vec<Thread>,
    /// Les contrôles en échec sur ce commit.
    pub failures: Vec<Failure>,
    /// Des contrôles tournent encore.
    pub pending: bool,
    /// Pourquoi Kiln ne peut rien y ajouter.
    pub locked: Option<String>,
    /// GitHub en a plus que ce qui est montré.
    pub cut: bool,
    pub changes: Vec<Change>,
}

/// Où est une pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    /// `propriétaire/nom`.
    pub repository: String,
    pub number: u32,
}

impl Address {
    pub fn parse(url: &str) -> Option<Self> {
        let mut parts = url.strip_prefix("https://")?.split('/');
        let (host, owner, name) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next()? != "pull" || [host, owner, name].contains(&"") {
            return None;
        }
        Some(Self {
            host: host.to_owned(),
            repository: format!("{owner}/{name}"),
            number: parts.next()?.parse().ok()?,
        })
    }

    pub fn url(&self) -> String {
        format!(
            "https://{}/{}/pull/{}",
            self.host, self.repository, self.number
        )
    }
}

/// Un commentaire à écrire sur une ligne.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub path: String,
    pub side: Side,
    pub line: usize,
    /// La ligne commentée, pour la retrouver si la pull request change.
    pub code: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// La discussion à laquelle on répond.
    pub thread: String,
    pub text: String,
}

/// L'avis en préparation, gardé sur cette machine jusqu'à l'envoi.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub body: String,
    pub comments: Vec<Comment>,
    pub replies: Vec<Reply>,
}

/// La ligne `line` de ce côté, telle qu'elle est montrée.
fn shown(change: &Change, side: Side, line: usize) -> Option<&Shown> {
    (change.blocks.iter().flat_map(|b| &b.lines))
        .find(|l| l.number == line && Side::of(l.mark) == side)
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.body.trim().is_empty() && self.comments.is_empty() && self.replies.is_empty()
    }

    /// Le dossier des avis en préparation.
    pub fn store() -> Result<PathBuf, String> {
        crate::platform::private_data_dir("avis")
    }

    fn file(store: &Path, address: &Address) -> PathBuf {
        let name = format!("{}/{}", address.host, address.repository).replace('/', "--");
        store.join(format!("{name}--{}.json", address.number))
    }

    pub fn load(store: &Path, address: &Address) -> Self {
        fs::read(Self::file(store, address))
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    /// Garde l'avis ; vide, il disparaît.
    pub fn save(&self, store: &Path, address: &Address) -> Result<(), String> {
        let file = Self::file(store, address);
        if self.is_empty() {
            return match fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let text = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        fs::write(file, text).map_err(|e| e.to_string())
    }

    /// Remet chaque commentaire sur sa ligne quand la pull request a changé. Ceux qui n'ont plus de place vont dans le texte de
    /// l'avis. Vrai s'il y en a eu.
    pub fn settle(&mut self, reading: &Reading) -> bool {
        let mut lost = Vec::new();
        self.comments.retain_mut(|comment| {
            let change = (reading.changes.iter()).find(|c| c.path == comment.path);
            if change
                .and_then(|c| shown(c, comment.side, comment.line))
                .is_some_and(|l| l.text == comment.code)
            {
                return true;
            }
            let same: BTreeSet<usize> = (change.iter().flat_map(|c| &c.blocks))
                .flat_map(|b| &b.lines)
                .filter(|l| Side::of(l.mark) == comment.side && l.text == comment.code)
                // Une ligne entre deux blocs voisins est montrée dans les deux.
                .map(|l| l.number)
                .collect();
            if let (Some(line), 1) = (same.first(), same.len()) {
                comment.line = *line;
                return true;
            }
            lost.push(format!(
                "{}, ligne {} : {}",
                comment.path, comment.line, comment.text
            ));
            false
        });
        self.replies.retain(|reply| {
            let there = (reading.threads.iter()).any(|t| t.id == reply.thread && t.open);
            if !there {
                lost.push(reply.text.clone());
            }
            there
        });
        for text in &lost {
            if !self.body.trim().is_empty() {
                self.body.push_str("\n\n");
            }
            self.body.push_str(text);
        }
        !lost.is_empty()
    }
}

/// Une question à GitHub. En cas d'erreur, `gh` donne quand même la réponse, avec le détail.
fn ask(dir: &Path, host: &str, query: &str, variables: &Value) -> Result<Value, String> {
    let mut child = crate::platform::command("gh")
        .args(["api", "graphql", "--hostname", host, "--input", "-"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .spawn()
        .map_err(|_| "La commande « gh » est introuvable : installez la CLI GitHub".to_owned())?;
    let input = json!({"query": query, "variables": variables}).to_string();
    if let Some(mut stdin) = child.stdin.take() {
        std::thread::spawn(move || stdin.write_all(input.as_bytes()).ok());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    if let Some(error) = answer["errors"][0]["message"].as_str() {
        return Err(if error.contains("one pending review") {
            "vous avez déjà un avis commencé sur GitHub pour cette pull request : envoyez-le ou effacez-le là-bas"
                .into()
        } else {
            error.to_owned()
        });
    }
    if !out.status.success() {
        return Err(explain(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(answer["data"].clone())
}

const READ: &str = "query($owner:String!,$name:String!,$number:Int!){
  repository(owner:$owner,name:$name){defaultBranchRef{name} pullRequest(number:$number){
    id title body state isDraft isCrossRepository viewerDidAuthor baseRefName baseRefOid headRefName headRefOid
    author{login} authorAssociation
    comments(first:100){pageInfo{hasNextPage} nodes{author{login} authorAssociation createdAt body isMinimized}}
    reviews(first:100){pageInfo{hasNextPage} nodes{author{login} authorAssociation createdAt body state}}
    commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100){nodes{
      ... on CheckRun{databaseId name status conclusion title summary
        checkSuite{app{slug} workflowRun{workflow{name}}}
        annotations(first:20){nodes{path message annotationLevel location{start{line}}}}}
      ... on StatusContext{context state description}}}}}}}
    reviewThreads(first:100){pageInfo{hasNextPage} nodes{
      id path line diffSide isResolved isOutdated viewerCanReply
      comments(first:50){pageInfo{hasNextPage} nodes{author{login} authorAssociation createdAt body diffHunk}}}}
  }}}";

fn nodes(value: &Value) -> impl Iterator<Item = &Value> {
    value["nodes"].as_array().into_iter().flatten()
}

fn said(item: &Value) -> Said {
    let (shown_text, hidden) = visible(&text(item, "body"));
    Said {
        author: (item["author"]["login"].as_str())
            .unwrap_or("compte supprimé")
            .to_owned(),
        member: member(&text(item, "authorAssociation")),
        when: text(item, "createdAt"),
        text: shown_text,
        hidden,
        verdict: match item["state"].as_str() {
            Some("APPROVED") => Some(Verdict::Approve),
            Some("CHANGES_REQUESTED") => Some(Verdict::Changes),
            _ => None,
        },
    }
}

fn thread(item: &Value) -> Thread {
    let hunk = nodes(&item["comments"])
        .next()
        .map_or(String::new(), |c| text(c, "diffHunk"));
    let hunk: Vec<&str> = hunk.lines().filter(|l| !l.starts_with("@@")).collect();
    Thread {
        id: text(item, "id"),
        path: text(item, "path"),
        side: if item["diffSide"] == "LEFT" {
            Side::Old
        } else {
            Side::New
        },
        line: (item["line"].as_u64()).and_then(|n| usize::try_from(n).ok()),
        code: hunk[hunk.len().saturating_sub(3)..].join("\n"),
        resolved: item["isResolved"] == true,
        outdated: item["isOutdated"] == true,
        open: item["viewerCanReply"] == true,
        said: nodes(&item["comments"]).map(said).collect(),
    }
}

/// La pull request sans ses changements, et la branche visée au moment de la lecture.
fn parse(address: &Address, answer: &Value) -> Result<(Reading, String), String> {
    let item = &answer["repository"]["pullRequest"];
    let id = item["id"]
        .as_str()
        .ok_or("cette pull request est introuvable sur GitHub")?;
    let mut talk: Vec<Said> = nodes(&item["comments"])
        .filter(|c| c["isMinimized"] != true)
        .map(said)
        .collect();
    // Un avis sans texte ni décision ne fait que porter ses commentaires de ligne ; un avis en attente n'est pas publié.
    talk.extend(
        nodes(&item["reviews"])
            .filter(|r| r["state"] != "PENDING")
            .map(said)
            .filter(|s| s.verdict.is_some() || !s.text.is_empty()),
    );
    // Des dates ISO, toutes en UTC : l'ordre du texte est celui du temps.
    talk.sort_by(|a, b| a.when.cmp(&b.when));
    let more = |v: &Value| v["pageInfo"]["hasNextPage"] == true;
    let cut = ["comments", "reviews", "reviewThreads"]
        .iter()
        .any(|k| more(&item[k]))
        || nodes(&item["reviewThreads"]).any(|t| more(&t["comments"]));
    let opening = said(item);
    let branch = text(item, "headRefName");
    let locked = if item["state"] != "OPEN" {
        Some("cette pull request n'est plus ouverte".to_owned())
    } else if item["isCrossRepository"] == true {
        Some("elle vient d'une copie du dépôt : Kiln la lit, mais n'y ajoute rien".to_owned())
    } else if answer["repository"]["defaultBranchRef"]["name"] == branch.as_str() {
        Some(format!(
            "elle part de {branch}, la branche principale : Kiln n'y envoie rien"
        ))
    } else {
        None
    };
    let (failures, pending) = failures(item);
    let reading = Reading {
        id: id.to_owned(),
        address: address.clone(),
        title: visible(&text(item, "title")).0,
        author: opening.author,
        member: opening.member,
        mine: item["viewerDidAuthor"] == true,
        draft: item["isDraft"] == true,
        base: text(item, "baseRefName"),
        branch,
        head: text(item, "headRefOid"),
        body: opening.text,
        talk,
        threads: nodes(&item["reviewThreads"]).map(thread).collect(),
        failures,
        pending,
        locked,
        cut,
        changes: Vec::new(),
    };
    Ok((reading, text(item, "baseRefOid")))
}

/// Lit une pull request, son code et ce qui s'y est dit.
pub fn read(root: &Path, url: &str) -> Result<Reading, String> {
    let address = Address::parse(url).ok_or("adresse de pull request illisible")?;
    let (owner, name) = address.repository.split_once('/').unwrap_or_default();
    let variables = json!({"owner": owner, "name": name, "number": address.number});
    let answer = ask(root, &address.host, READ, &variables)?;
    let (mut reading, base) = parse(&address, &answer)?;
    reading.changes = distante::changes(root, &address.repository, &base, &reading.head)?;
    Ok(reading)
}

/// Publie l'avis.
pub fn send(root: &Path, reading: &Reading, draft: &Draft, verdict: Verdict) -> Result<(), String> {
    send_with(reading, draft, verdict, |query, variables| {
        ask(root, &reading.address.host, query, &variables)
    })
}

fn send_with(
    reading: &Reading,
    draft: &Draft,
    verdict: Verdict,
    ask: impl Fn(&str, Value) -> Result<Value, String>,
) -> Result<(), String> {
    let body = draft.body.trim();
    if draft.is_empty() && verdict != Verdict::Approve {
        return Err("votre avis est vide".into());
    }
    if body.is_empty() && verdict == Verdict::Changes {
        return Err("dites en une phrase ce qui doit changer".into());
    }
    let now = ask(
        "query($id:ID!){node(id:$id){... on PullRequest{state headRefOid}}}",
        json!({"id": reading.id}),
    )?;
    if now["node"]["state"] != "OPEN" {
        return Err("cette pull request n'est plus ouverte".into());
    }
    if now["node"]["headRefOid"] != reading.head.as_str() {
        return Err(
            "la pull request a changé depuis que vous l'avez ouverte : actualisez-la et relisez avant d'envoyer".into(),
        );
    }
    let threads: Vec<Value> = (draft.comments.iter())
        .map(|c| json!({"path": c.path, "line": c.line, "side": c.side.name(), "body": c.text}))
        .collect();
    let started = ask(
        "mutation($input:AddPullRequestReviewInput!){addPullRequestReview(input:$input){pullRequestReview{id}}}",
        json!({"input": {"pullRequestId": reading.id, "commitOID": reading.head, "threads": threads}}),
    )?;
    let review = started["addPullRequestReview"]["pullRequestReview"]["id"]
        .as_str()
        .ok_or("GitHub n'a pas créé l'avis")?;
    let finish = || {
        for reply in &draft.replies {
            ask(
                "mutation($input:AddPullRequestReviewThreadReplyInput!){addPullRequestReviewThreadReply(input:$input){comment{id}}}",
                json!({"input": {"pullRequestReviewId": review, "pullRequestReviewThreadId": reply.thread, "body": reply.text}}),
            )?;
        }
        let event = match verdict {
            Verdict::Comment => "COMMENT",
            Verdict::Approve => "APPROVE",
            Verdict::Changes => "REQUEST_CHANGES",
        };
        ask(
            "mutation($input:SubmitPullRequestReviewInput!){submitPullRequestReview(input:$input){pullRequestReview{state}}}",
            json!({"input": {"pullRequestReviewId": review, "event": event, "body": body}}),
        )
    };
    let Err(error) = finish() else {
        return Ok(());
    };
    // La réponse a pu se perdre alors que l'avis est bien parti : le renvoyer le doublerait.
    let state = ask(
        "query($id:ID!){node(id:$id){... on PullRequestReview{state}}}",
        json!({"id": review}),
    );
    match state.as_ref().map(|s| s["node"]["state"].as_str()) {
        Ok(Some(state)) if !matches!(state, "PENDING" | "") => Ok(()),
        Ok(Some("PENDING"))
            if ask(
                "mutation($input:DeletePullRequestReviewInput!){deletePullRequestReview(input:$input){clientMutationId}}",
                json!({"input": {"pullRequestReviewId": review}}),
            )
            .is_ok() =>
        {
            Err(error)
        }
        _ => Err(format!(
            "{error}. Regardez sur GitHub si votre avis y est, avant de le renvoyer"
        )),
    }
}

#[cfg(test)]
pub(super) mod tests;
