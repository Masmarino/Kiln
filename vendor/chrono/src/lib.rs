//! `chrono` n'est plus maintenue (RUSTSEC-2026-0543). `serde_with`, que demande le protocole des agents, la cite dans une option
//! que personne n'active : Cargo l'inscrit au verrou sans jamais la compiler. Cette coquille prend sa place.

compile_error!("chrono est maintenant vraiment demandée : trouvez par qui (`cargo tree -i chrono`), voir vendor/README.md");
