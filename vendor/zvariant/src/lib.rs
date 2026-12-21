//! `zvariant` n'est plus maintenue à part (RUSTSEC-2026-0370) : son code vit dans `zbus` 6, que ce relais rend sous son
//! ancien nom. Voir vendor/zbus.

#![allow(deprecated)]

pub use zbus6::zvariant::*;
