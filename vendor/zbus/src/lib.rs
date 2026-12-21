//! `zbus` 5 s'appuie sur `zvariant`, `zvariant_derive` et `zbus_names`, qui ne sont plus maintenues à part : `zbus` 6 les a
//! reprises. L'accessibilité (`accesskit`, `atspi`) et les portails de Linux demandent encore la 5 : ce relais leur donne
//! la 6. À retirer quand ils la demanderont d'eux-mêmes.

#![allow(deprecated)]

pub use zbus6::*;
