//! Rejouer sur le code de départ de la tâche les commandes de test qui échouent, pour savoir ce qu'elle a cassé.
//!
//! Ce code ne change jamais : ses résultats sont gardés avec la tâche, et les contrôles suivants ne le relancent pas.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    time::{Duration, Instant, SystemTime},
};

use futures::channel::oneshot;

use super::{
    Workcopy,
    controles::{Checks, Net, Outcome, PATIENCE, commands, installs, restore, run},
    echecs::{Blame, Constat, judge},
};
use crate::task;

/// Au plus tant de passages de plus de chaque côté, avant d'accuser la tâche.
pub(super) const REPLAYS: usize = 4;
/// Le temps visé pour ces passages. Un au moins a toujours lieu.
const REPLAY: u64 = 90;

/// Ce que Cargo a compilé pour le code de départ, gardé le temps d'une comparaison.
const TARGET: &str = "depart-target";

/// Les passages déjà faits sur le code de départ, par commande.
type Past = BTreeMap<String, Vec<Constat>>;

/// Le code de départ, refait à neuf pour un passage.
struct Departure<'a> {
    copy: &'a Workcopy,
    start: Workcopy,
    /// La copie prête ses paquets installés.
    lent: bool,
}

impl<'a> Departure<'a> {
    /// `since` : la date des fichiers du premier passage. Avec elle, Cargo reconnaît ce qu'il a déjà compilé.
    fn new(copy: &'a Workcopy, since: &mut Option<SystemTime>) -> Result<Self, String> {
        let start = copy.departure(*since)?;
        since.get_or_insert_with(SystemTime::now);
        let mut made = Self {
            copy,
            start,
            lent: false,
        };
        // Jamais le `target` de la copie : Cargo n'y distingue pas les deux codes, et relancerait les tests de l'autre.
        let (kept, target) = (copy.place.join(TARGET), made.start.dir.join("target"));
        if kept.is_dir() && target.symlink_metadata().is_err() {
            fs::rename(kept, target).ok();
        }
        let same = |name: &str| {
            fs::read(copy.dir.join(name)).ok() == fs::read(made.start.dir.join(name)).ok()
        };
        // Les paquets installés ne servent que si la tâche n'a pas changé leur liste.
        let packages = [
            "package.json",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
        ];
        let (from, to) = (
            copy.dir.join("node_modules"),
            made.start.dir.join("node_modules"),
        );
        // Ni un lien, ni un dossier que la relecture montrerait.
        made.lent = packages.into_iter().all(same)
            && from.symlink_metadata().is_ok_and(|m| m.is_dir())
            && to.symlink_metadata().is_err()
            && copy.ignores("node_modules/x")
            && fs::rename(&from, &to).is_ok();
        Ok(made)
    }
}

impl Drop for Departure<'_> {
    fn drop(&mut self) {
        let start = &self.start.dir;
        if self.lent {
            back(
                &start.join("node_modules"),
                &self.copy.dir.join("node_modules"),
            );
        }
        let target = start.join("target");
        if target.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            back(&target, &self.copy.place.join(TARGET));
        }
        if let Some(place) = start.parent() {
            fs::remove_dir_all(place).ok();
        }
    }
}

/// Remet un dossier à sa place. Windows garde un instant les fichiers d'un programme qui vient de finir.
fn back(from: &Path, to: &Path) {
    for _ in 0..20 {
        if to.exists() || fs::rename(from, to).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// De quoi rejouer une commande des deux côtés.
pub(super) struct Comparison<'a> {
    pub copy: &'a Workcopy,
    pub snapshot: &'a str,
    pub net: &'a Net,
    pub stopped: &'a mut oneshot::Receiver<()>,
    pub since: Option<SystemTime>,
}

impl Comparison<'_> {
    /// Dit à qui chaque échec est dû. `found` : le constat de chaque commande de `checks`. Arrêtée, elle garde ce qu'elle sait
    /// déjà.
    pub(super) async fn blame(
        mut self,
        checks: &mut Checks,
        found: Vec<Constat>,
        tell: &impl Fn(String),
        show: &impl Fn(&Checks),
    ) -> Result<(), String> {
        let failed: Vec<(usize, Constat)> = (found.into_iter().enumerate())
            .filter(|(ix, _)| matches!(checks.runs[*ix].outcome, Outcome::Failed(_)))
            // L'installation des paquets n'est pas un test.
            .filter(|(ix, _)| !checks.runs[*ix].command.contains("--ignore-scripts"))
            .collect();
        // Arrêtés en route : on ne relance rien.
        if failed.is_empty() || !matches!(self.stopped.try_recv(), Ok(None)) {
            return Ok(());
        }
        show(checks);
        // Laissé par un Kiln coupé en route, ou vide.
        let target = self.copy.place.join(TARGET);
        fs::remove_dir_all(&target).ok();
        let ended = self.compare(checks, failed, tell, show).await;
        fs::remove_dir_all(&target).ok();
        ended
    }

    async fn compare(
        &mut self,
        checks: &mut Checks,
        failed: Vec<(usize, Constat)>,
        tell: &impl Fn(String),
        show: &impl Fn(&Checks),
    ) -> Result<(), String> {
        let kept = self.copy.place.join("depart.json");
        let mut past: Past = (fs::read(&kept).ok())
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        for (ix, first) in failed {
            let label = checks.runs[ix].command.clone();
            let past = past.entry(label.clone()).or_default();
            let mut now = vec![first];
            let started = Instant::now();
            if past.is_empty() {
                match self.at_start(&label, tell).await {
                    Ok(Some(constat)) => past.push(constat),
                    Ok(None) => break,
                    Err(why) => {
                        checks.runs[ix].blame = Some(Blame::Unclear(why));
                        continue;
                    }
                }
            }
            let verdict = judge(&now, past);
            let doubt = verdict.accuses();
            checks.runs[ix].blame = Some(verdict);
            show(checks);
            if !doubt {
                continue;
            }
            // Un test instable accuserait la tâche à tort.
            let round = checks.runs[ix].seconds + started.elapsed().as_secs() + 1;
            let rounds = ((REPLAY / round) as usize).clamp(1, REPLAYS);
            let mut halted = false;
            while past.len() <= rounds && !halted {
                match self.at_start(&label, tell).await {
                    Ok(Some(constat)) => past.push(constat),
                    Ok(None) => halted = true,
                    Err(_) => break,
                }
            }
            for _ in 0..rounds {
                if halted {
                    break;
                }
                match self.again(&label, tell).await? {
                    Some(constat) => now.push(constat),
                    None => halted = true,
                }
            }
            checks.runs[ix].blame = Some(judge(&now, past));
            show(checks);
            if halted {
                break;
            }
        }
        // Une adresse refusée a pu faire échouer le départ : une autre fois, elle sera peut-être permise.
        if self.net.refused.lock().unwrap().is_empty() {
            let text = serde_json::to_vec(&past).map_err(|e| e.to_string())?;
            fs::write(&kept, text).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Un passage sur le code de départ, refait à neuf. `None` : arrêté.
    async fn at_start(
        &mut self,
        label: &str,
        tell: &impl Fn(String),
    ) -> Result<Option<Constat>, String> {
        let copy = self.copy;
        let departure = Departure::new(copy, &mut self.since)?;
        let start = &departure.start;
        let (install, tests): (Vec<_>, Vec<_>) = commands(&start.dir, |path| copy.ignores(path))
            .into_iter()
            .partition(installs);
        let Some(mut task) = tests.into_iter().find(|task| task.label == label) else {
            // Le projet n'avait pas ces tests.
            return Ok(Some(Constat::good()));
        };
        if matches!(task.program.as_str(), "npm" | "node")
            && !task::node_dependencies(&start.dir).is_empty()
            && !start.dir.join("node_modules").is_dir()
        {
            let mut outcome = Outcome::Failed(None);
            if let Some(install) = install.first() {
                tell(format!("Au départ : {}", install.label));
                outcome = run(start, self.net, install, self.stopped, PATIENCE)
                    .await
                    .0;
            }
            match outcome {
                Outcome::Passed => {}
                Outcome::Stopped => return Ok(None),
                _ => return Err("les paquets du départ n'ont pas pu être installés".into()),
            }
        }
        fresh(&mut task);
        tell(format!("Comparaison avec le code de départ : {label}"));
        let (outcome, _, constat) = run(start, self.net, &task, self.stopped, PATIENCE).await;
        match outcome {
            Outcome::Passed | Outcome::Failed(_) => Ok(Some(constat)),
            Outcome::Stopped => Ok(None),
            Outcome::TimedOut => Err("les mêmes tests ne finissaient pas au départ".into()),
            Outcome::Missing(what) => Err(format!("{what} manque")),
            Outcome::Blocked(why) => Err(why),
        }
    }

    /// Un passage de plus sur la copie, remise dans l'état où l'agent l'a laissée. `None` : arrêté, ou sans réponse.
    async fn again(
        &mut self,
        label: &str,
        tell: &impl Fn(String),
    ) -> Result<Option<Constat>, String> {
        restore(self.copy, self.snapshot)?;
        let mut tests = commands(&self.copy.dir, |path| self.copy.ignores(path)).into_iter();
        let Some(mut task) = tests.find(|task| task.label == label) else {
            return Ok(None);
        };
        fresh(&mut task);
        tell(format!("L'échec est-il stable ? {label}"));
        let (outcome, _, constat) = run(self.copy, self.net, &task, self.stopped, PATIENCE).await;
        Ok(matches!(outcome, Outcome::Passed | Outcome::Failed(_)).then_some(constat))
    }
}

/// Go redonnerait le résultat du passage d'avant.
fn fresh(task: &mut task::Task) {
    if task.program == "go" {
        task.args.insert(1, "-count=1".into());
    }
}
