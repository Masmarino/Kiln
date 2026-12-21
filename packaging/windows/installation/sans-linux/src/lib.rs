//! L'installeur ne se construit que pour Windows (et sur Mac, pour ses captures). La vraie partie Linux de GPUI n'est jamais
//! compilée ici, mais elle amenait dans le verrou `zvariant`, `zvariant_derive` et `zbus_names`, qui ne sont plus
//! maintenues. Cette coquille la remplace.

#[cfg(target_os = "linux")]
compile_error!("l'installeur de Kiln ne se construit pas sous Linux");
