//! Les ports du Mac où quelqu'un écoute déjà. `sandbox-exec` ne distingue pas un serveur de l'agent d'un autre : on lui ferme
//! ceux-là.
//!
//! `lsof` donne ceux du compte, dont Docker. Il tait ceux des autres comptes (une base installée pour tout le Mac) : on essaie
//! donc aussi de prendre un par un les ports où ils se mettent. `netstat` dirait tout, mais macOS lui fait rendre une liste vide,
//! sans erreur, selon le programme qui l'appelle.

use std::{
    collections::BTreeSet,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Mutex,
    time::Instant,
};

use socket2::{Domain, Socket, Type};

/// Ceux où des bases et des conteneurs écouteraient s'ils démarraient après l'agent : Docker, SQL Server, Oracle, MySQL,
/// PostgreSQL, RabbitMQ, Redis, Kubernetes, Elasticsearch, Memcached, MongoDB.
const USUAL: [u16; 13] = [
    1433, 1521, 2375, 2376, 3306, 5432, 5433, 5672, 6379, 6443, 9200, 11211, 27017,
];
/// Jusqu'où on essaie de les prendre. Au-delà, ce serait trop de sockets à la fois pour le système.
const TRIED: u16 = 10_000;

/// Un quart de seconde environ : à lancer hors de l'interface.
pub(super) fn busy() -> Result<BTreeSet<u16>, String> {
    // Une seule recherche à la fois : deux se gêneraient. Celle qui a commencé pendant qu'on attendait son tour est aussi
    // fraîche que la nôtre l'aurait été.
    static LAST: Mutex<Option<(Instant, BTreeSet<u16>)>> = Mutex::new(None);
    let asked = Instant::now();
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((started, found)) = &*last
        && *started > asked
    {
        return Ok(found.clone());
    }
    let started = Instant::now();
    let found = search()?;
    *last = Some((started, found.clone()));
    Ok(found)
}

fn search() -> Result<BTreeSet<u16>, String> {
    let said = crate::platform::command("/usr/sbin/lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-Fn"])
        .output()
        .map_err(|e| e.to_string())?;
    let mut found = listening(&String::from_utf8_lossy(&said.stdout));
    for address in [
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    ] {
        for port in 1..=TRIED {
            if taken(address, port).map_err(|e| e.to_string())? {
                found.insert(port);
            }
        }
    }
    found.extend(USUAL);
    Ok(found)
}

/// Les ports que donne `lsof -Fn` : une ligne `n127.0.0.1:5432` par serveur.
fn listening(said: &str) -> BTreeSet<u16> {
    said.lines()
        .filter_map(|line| line.strip_prefix('n')?.rsplit(':').next()?.parse().ok())
        .collect()
}

/// Sans y écouter, et sans partage : refusé dès que quelqu'un s'en sert, à n'importe quelle adresse du Mac.
fn taken(address: IpAddr, port: u16) -> io::Result<bool> {
    let address = SocketAddr::new(address, port);
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, None)?;
    match socket.bind(&address.into()) {
        Ok(()) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::AddrInUse => Ok(true),
        // Réservé au système, donc à l'agent aussi.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(true),
        // IPv6 éteint.
        Err(e) if e.kind() == io::ErrorKind::AddrNotAvailable => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn the_servers_of_the_mac_are_found() {
        assert_eq!(
            listening("p12\nf3\nn127.0.0.1:62968\nn*:5435\nn[::1]:9000\n"),
            [5435, 9000, 62968].into()
        );
        let servers = ["127.0.0.1", "::1", "0.0.0.0", "::"]
            .map(|a| TcpListener::bind((a.parse::<IpAddr>().unwrap(), 0)).unwrap());
        let busy = busy().unwrap();
        for server in &servers {
            let at = server.local_addr().unwrap();
            assert!(busy.contains(&at.port()), "{at}");
            // L'autre façon de faire le voit aussi : c'est la seule pour les serveurs d'un autre compte.
            assert!(taken(Ipv4Addr::UNSPECIFIED.into(), at.port()).unwrap() || at.is_ipv6());
            assert!(taken(Ipv6Addr::UNSPECIFIED.into(), at.port()).unwrap() || at.is_ipv4());
        }
        // Une base démarrée après l'agent reste fermée.
        assert!(busy.contains(&5432));
    }
}
