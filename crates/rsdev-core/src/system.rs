//! Ce que la machine dit d'elle-même : sur batterie ou non, et ce que Kiln et ses programmes prennent.

use std::collections::{HashMap, HashSet};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// La machine tourne-t-elle sur sa batterie ? Non quand on ne sait pas (ordinateur de bureau, système inconnu).
pub fn on_battery() -> bool {
    imp::on_battery()
}

#[cfg(target_os = "macos")]
mod imp {
    pub(super) fn on_battery() -> bool {
        crate::platform::command("pmset")
            .args(["-g", "batt"])
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains("'Battery Power'"))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    pub(super) fn on_battery() -> bool {
        let Ok(supplies) = std::fs::read_dir("/sys/class/power_supply") else {
            return false;
        };
        let read = |path: std::path::PathBuf| std::fs::read_to_string(path).unwrap_or_default();
        supplies.flatten().any(|supply| {
            let dir = supply.path();
            read(dir.join("type")).trim() == "Battery"
                // Les batteries de souris ou de clavier ont `scope` = `Device`.
                && read(dir.join("scope")).trim() != "Device"
                && read(dir.join("status")).trim() == "Discharging"
        })
    }
}

#[cfg(windows)]
mod imp {
    #[repr(C)]
    struct PowerStatus {
        ac_line: u8,
        flags: u8,
        percent: u8,
        reserved: u8,
        life: u32,
        full_life: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
    }

    pub(super) fn on_battery() -> bool {
        let mut status = PowerStatus {
            ac_line: 255,
            flags: 0,
            percent: 0,
            reserved: 0,
            life: 0,
            full_life: 0,
        };
        // SAFETY : la structure est celle de l'API (SYSTEM_POWER_STATUS), écrite en entier par l'appel.
        let ok = unsafe { GetSystemPowerStatus(&mut status) } != 0;
        ok && status.ac_line == 0
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod imp {
    pub(super) fn on_battery() -> bool {
        false
    }
}

/// La mémoire et le processeur pris par Kiln et par tout ce qu'il a lancé (serveurs, terminaux, tâches).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Usage {
    pub own_bytes: u64,
    pub children_bytes: u64,
    /// En pour cent d'un cœur : 250 veut dire deux cœurs et demi.
    pub cpu: f32,
}

/// Garde les mesures précédentes : le processeur se calcule entre deux relevés.
pub struct Meter(Option<System>);

impl Default for Meter {
    fn default() -> Self {
        Self(System::new().ok())
    }
}

impl Meter {
    /// Vide (tout à zéro) sur un système que `sysinfo` ne sait pas lire.
    pub fn sample(&mut self) -> Usage {
        let Some(system) = &mut self.0 else {
            return Usage::default();
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );
        let processes: HashMap<u32, (Option<u32>, u64, f32)> = system
            .processes()
            .iter()
            // Sous Linux, les fils d'un processus sont listés comme des processus : sa mémoire compterait plusieurs fois.
            .filter(|(_, p)| p.thread_kind().is_none())
            .map(|(pid, p)| {
                let parent = p.parent().map(Pid::as_u32);
                (pid.as_u32(), (parent, p.memory(), p.cpu_usage()))
            })
            .collect();
        total(&processes, std::process::id())
    }
}

/// La somme de `root` et de sa descendance.
fn total(processes: &HashMap<u32, (Option<u32>, u64, f32)>, root: u32) -> Usage {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for (pid, (parent, _, _)) in processes {
        if let Some(parent) = parent {
            children.entry(*parent).or_default().push(*pid);
        }
    }
    let mut usage = Usage::default();
    let mut seen = HashSet::new();
    let mut queue = vec![root];
    while let Some(pid) = queue.pop() {
        // Un numéro de processus réutilisé peut former une boucle.
        if !seen.insert(pid) {
            continue;
        }
        if let Some((_, memory, cpu)) = processes.get(&pid) {
            if pid == root {
                usage.own_bytes = *memory;
            } else {
                usage.children_bytes += memory;
            }
            usage.cpu += cpu;
        }
        queue.extend(children.get(&pid).into_iter().flatten());
    }
    usage
}

/// `96 Mo`, `2,3 Go`.
pub fn size_label(bytes: u64) -> String {
    let megabytes = bytes / (1024 * 1024);
    if megabytes < 1000 {
        format!("{megabytes} Mo")
    } else {
        format!("{:.1} Go", megabytes as f64 / 1024.0).replace('.', ",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kiln_and_its_descendants_are_added_up_and_nothing_else() {
        let processes = HashMap::from([
            (10, (Some(1), 100, 1.0)),
            (11, (Some(10), 200, 2.0)),
            (12, (Some(11), 300, 3.0)),
            (99, (Some(1), 5000, 50.0)),
            // Une boucle due à un numéro réutilisé ne fait pas tourner sans fin.
            (10_000, (Some(10_000), 1, 1.0)),
        ]);
        let usage = total(&processes, 10);
        assert_eq!((usage.own_bytes, usage.children_bytes), (100, 500));
        assert_eq!(usage.cpu, 6.0);
        assert_eq!(total(&processes, 10_000).own_bytes, 1);
    }

    #[test]
    fn sizes_read_in_french() {
        assert_eq!(size_label(96 * 1024 * 1024), "96 Mo");
        assert_eq!(size_label(2355 * 1024 * 1024), "2,3 Go");
    }

    #[test]
    fn this_process_is_measured() {
        let usage = Meter::default().sample();
        assert!(usage.own_bytes > 1024 * 1024, "{usage:?}");
    }
}
