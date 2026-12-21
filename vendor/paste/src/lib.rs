//! `paste` n'est plus maintenue (RUSTSEC-2024-0436) et arrive par `oracle` et `gpui-component` : ce relais leur donne
//! `pastey`, sa reprise maintenue, sous le même nom. À retirer quand aucune des deux ne la demandera.
#![no_std]

pub use pastey::paste;
// Les anciens noms, qu'`oracle` emploie encore.
pub use pastey::paste as expr;
pub use pastey::paste as item;
