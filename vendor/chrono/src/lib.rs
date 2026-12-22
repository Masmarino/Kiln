//! `chrono` n'est plus maintenue (RUSTSEC-2026-0543). Cette coquille prend sa place chez ceux qui la citent encore :
//!
//! - `serde_with`, que demande le protocole des agents : dans une option que personne n'active, donc jamais compilée ;
//! - `mxc-sdk`, sous Windows : pour lire une date dans son journal de refus sur Mac et dans son mode W365. Kiln n'emploie ni
//!   l'un ni l'autre, et les deux acceptent une date illisible : c'est ce que tout rend ici.
#![no_std]

#[cfg(not(windows))]
compile_error!("chrono est maintenant vraiment demandée : trouvez par qui (`cargo tree -i chrono`), voir vendor/README.md");

/// Une date que cette coquille ne sait pas lire.
#[derive(Debug)]
pub struct Unreadable;

/// Sans valeur possible : ses méthodes ne peuvent pas être appelées.
#[derive(Debug, Clone, Copy)]
pub enum DateTime {}

#[derive(Debug, Clone, Copy)]
pub enum NaiveDateTime {}

impl DateTime {
    pub fn parse_from_str(_: &str, _: &str) -> Result<Self, Unreadable> {
        Err(Unreadable)
    }

    pub fn timestamp(&self) -> i64 {
        match *self {}
    }

    pub fn timestamp_subsec_nanos(&self) -> u32 {
        match *self {}
    }
}

impl NaiveDateTime {
    pub fn parse_from_str(_: &str, _: &str) -> Result<Self, Unreadable> {
        Err(Unreadable)
    }

    pub fn format(&self, _: &str) -> &'static str {
        match *self {}
    }
}
