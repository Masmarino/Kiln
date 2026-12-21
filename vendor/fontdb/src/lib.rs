//! `fontdb` 0.23 s'appuie sur `ttf-parser`, qui n'est plus maintenue ; la 0.24, à la même interface, non. `cosmic-text`
//! demande encore la 0.23 : ce relais lui donne la 0.24. À retirer quand il la demandera de lui-même.

pub use fontdb24::*;
