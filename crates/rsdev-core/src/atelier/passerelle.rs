//! La passerelle : le seul chemin de l'agent vers Internet. Son enclos n'a pas de réseau ; il parle à Kiln, qui ne le relie
//! qu'aux adresses permises, en HTTPS. Une adresse inconnue attend la réponse de l'utilisateur.
//!
//! Sur Mac, c'est un port de la machine, seul ouvert par `sandbox-exec`. Sous Linux et Windows, l'enclos n'a que son propre
//! `localhost` : la passerelle est une socket ou un tube nommé, et un pont (`pont`), dans l'enclos, en fait un port.
//!
//! Ce qu'elle ne ferme pas : une adresse permise peut recevoir du code. Kiln voit l'adresse, pas ce qui y passe.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use futures::{
    FutureExt as _,
    channel::oneshot,
    future::{BoxFuture, Shared},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, copy_bidirectional},
    net::TcpStream,
};

/// Les dépôts de paquets, permis à toutes les tâches. Aucun hôte où n'importe qui range des fichiers (`storage.googleapis.com`).
const PACKAGES: [&str; 17] = [
    "registry.npmjs.org",
    "registry.yarnpkg.com",
    "crates.io",
    "index.crates.io",
    "static.crates.io",
    "static.rust-lang.org",
    "pypi.org",
    "files.pythonhosted.org",
    "proxy.golang.org",
    "sum.golang.org",
    "repo.maven.apache.org",
    "repo1.maven.org",
    "plugins.gradle.org",
    "plugins-artifacts.gradle.org",
    "services.gradle.org",
    "downloads.gradle.org",
    "api.nuget.org",
];

/// Une demande tient largement là-dedans.
const HEAD: usize = 16 * 1024;
const PATIENCE: Duration = Duration::from_secs(20);
/// Combien d'adresses inconnues on soumet à l'utilisateur, avant de refuser les suivantes sans rien demander.
const ASKED: usize = 20;

/// Par où l'enclos joint la passerelle : un port sur Mac, le chemin d'une socket ou le nom d'un tube ailleurs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door(pub(super) String);

/// Ouverte tant qu'elle vit.
pub struct Gateway {
    door: Door,
    _stop: oneshot::Sender<()>,
    #[cfg(target_os = "linux")]
    _dir: tempfile::TempDir,
}

impl Gateway {
    /// Ouvre une passerelle vers les dépôts de paquets et `hosts`. `ask` dit si on peut joindre une autre adresse, tant que la
    /// passerelle vit. `refused` reçoit, une fois chacune, celles que Kiln refuse sans rien demander.
    pub fn open(
        hosts: &[String],
        ask: impl Fn(String) -> BoxFuture<'static, bool> + Send + Sync + 'static,
        refused: impl Fn(String) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let allowed: BTreeSet<String> = PACKAGES
            .into_iter()
            .map(str::to_owned)
            .chain(hosts.iter().map(|h| plain(h)))
            .collect();
        let rules = Arc::new(Rules {
            allowed,
            ask: Box::new(ask),
            asked: Default::default(),
            refused: Box::new(refused),
            told: Default::default(),
        });
        let failed = |e: io::Error| format!("la passerelle réseau ne s'ouvre pas : {e}");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(failed)?;
        #[cfg(target_os = "linux")]
        let dir = tempfile::tempdir().map_err(failed)?;
        let listener = {
            // Écouter demande d'être dans le moteur.
            let _inside = runtime.enter();
            #[cfg(target_os = "linux")]
            let at = dir.path().join("s");
            #[cfg(target_os = "linux")]
            let listener = Listener::open(&at);
            #[cfg(not(target_os = "linux"))]
            let listener = Listener::open();
            listener.map_err(failed)?
        };
        let door = Door(listener.name().map_err(failed)?);
        let (stop, stopped) = oneshot::channel::<()>();
        thread::Builder::new()
            .name("passerelle".into())
            .spawn(move || {
                let mut listener = listener;
                let serve = async {
                    loop {
                        match listener.next().await {
                            Ok(from) => {
                                let rules = rules.clone();
                                tokio::spawn(async move { rules.serve(from).await.ok() });
                            }
                            // Trop de connexions à la fois : elle reprend dès qu'il s'en ferme.
                            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                        }
                    }
                };
                // Le moteur lâché coupe aussi les connexions en cours.
                runtime.block_on(async {
                    futures::pin_mut!(serve);
                    futures::future::select(serve, stopped).await;
                });
            })
            .map_err(failed)?;
        Ok(Self {
            door,
            _stop: stop,
            #[cfg(target_os = "linux")]
            _dir: dir,
        })
    }

    pub fn door(&self) -> Door {
        self.door.clone()
    }
}

/// Un nom d'hôte tel qu'on le compare.
fn plain(host: &str) -> String {
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

/// Ce que Kiln fait d'une demande.
#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Open(String),
    /// Une adresse inconnue : à l'utilisateur de dire.
    Ask(String),
    Refuse(String),
}

type Decided = Shared<BoxFuture<'static, bool>>;

struct Rules {
    allowed: BTreeSet<String>,
    ask: Box<dyn Fn(String) -> BoxFuture<'static, bool> + Send + Sync>,
    /// Les adresses demandées, et leur réponse dès qu'elle est là : chacune ne se demande qu'une fois.
    asked: Mutex<BTreeMap<String, Decided>>,
    refused: Box<dyn Fn(String) + Send + Sync>,
    told: Mutex<BTreeSet<String>>,
}

/// Un nom qu'on peut soumettre à l'utilisateur : celui d'un site, pas une adresse IP, dont il ne saurait rien dire.
fn named(host: &str) -> bool {
    let clean = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let last = host.rsplit('.').next().unwrap_or_default();
    host.len() <= 253
        && host.chars().all(clean)
        && host.split('.').count() > 1
        && host.split('.').all(|part| !part.is_empty())
        && last.starts_with(|c: char| c.is_ascii_alphabetic())
}

/// Hors du poste et du réseau local. Un nom, même permis, peut y mener : c'est son propriétaire qui choisit où.
fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            // 100.64/10 : le réseau d'un opérateur, ou d'un VPN comme Tailscale.
            let shared = a == 100 && (64..128).contains(&b);
            !(a == 0
                || shared
                || ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_multicast()
                || ip.is_broadcast())
        }
        IpAddr::V6(ip) => {
            let parts = ip.segments();
            // Une adresse IPv4 dans une IPv6 : telle quelle, ou traduite par le réseau (64:ff9b::/96).
            if let Some(ip) = ip.to_ipv4_mapped() {
                return public(ip.into());
            }
            if parts[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                let [.., a, b, c, d] = ip.octets();
                return public(Ipv4Addr::new(a, b, c, d).into());
            }
            // Seules celles de 2000::/3 sont sur Internet.
            parts[0] & 0xe000 == 0x2000
        }
    }
}

impl Rules {
    /// Seul `CONNECT` vers le port 443 passe : pas de HTTP en clair, qu'un intermédiaire pourrait changer, ni d'autre service.
    fn judge(&self, line: &str) -> Verdict {
        let mut words = line.split(' ');
        let (method, target) = (
            words.next().unwrap_or_default(),
            words.next().unwrap_or_default(),
        );
        if method != "CONNECT" {
            let after = target.split_once("://").map_or(target, |(_, rest)| rest);
            let host = after.split('/').next().unwrap_or_default();
            return Verdict::Refuse(host.rsplit('@').next().unwrap_or_default().to_owned());
        }
        match target.rsplit_once(':') {
            Some((host, "443")) => match plain(host) {
                host if self.allowed.contains(&host) => Verdict::Open(host),
                host if named(&host) => Verdict::Ask(host),
                host => Verdict::Refuse(host),
            },
            _ => Verdict::Refuse(target.to_owned()),
        }
    }

    /// La réponse de l'utilisateur pour cette adresse. Rien, si trop ont déjà été demandées.
    fn decision(&self, host: &str) -> Option<Decided> {
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(decided) = asked.get(host) {
            return Some(decided.clone());
        }
        // Un agent qui en essaie des milliers ne noie pas l'utilisateur de questions.
        if asked.len() >= ASKED {
            return None;
        }
        let decided = (self.ask)(host.to_owned()).shared();
        asked.insert(host.to_owned(), decided.clone());
        Some(decided)
    }

    /// Le dit à la tâche, une fois par adresse. L'agent écrit ce nom : court et sans caractère de contrôle, puisqu'il s'affiche.
    fn refuse(&self, host: &str) -> String {
        let host: String = (host.chars().filter(|c| !c.is_control()).take(120)).collect();
        let new = {
            let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
            // De même : ni la mémoire, ni la fiche de la tâche ne se remplissent.
            told.len() < 50 && told.insert(host.clone())
        };
        if new {
            (self.refused)(host.clone());
        }
        host
    }

    async fn serve(&self, mut from: impl AsyncRead + AsyncWrite + Unpin) -> io::Result<()> {
        let head = tokio::time::timeout(PATIENCE, head(&mut from)).await??;
        let host = match self.judge(head.lines().next().unwrap_or_default()) {
            Verdict::Open(host) => Ok(host),
            Verdict::Refuse(host) => Err(self.refuse(&host)),
            // Le programme attend avec nous. S'il renonce avant la réponse, elle vaudra pour son prochain essai.
            Verdict::Ask(host) => match self.decision(&host) {
                Some(decided) => match decided.await {
                    true => Ok(host),
                    false => Err(host),
                },
                None => Err(self.refuse(&host)),
            },
        };
        let host = match host {
            Ok(host) => host,
            Err(host) => {
                let said = format!("Kiln : {host} n'est pas une adresse permise à cette tâche.\n");
                return close(&mut from, "403 Forbidden", &said).await;
            }
        };
        let found = tokio::time::timeout(PATIENCE, tokio::net::lookup_host((host.as_str(), 443)));
        let found: Vec<SocketAddr> = match found.await {
            Ok(Ok(found)) => found.collect(),
            _ => Vec::new(),
        };
        let open: Vec<SocketAddr> = (found.iter().copied())
            .filter(|address| public(address.ip()))
            .collect();
        if open.is_empty() && !found.is_empty() {
            self.refuse(&host);
            let said = format!("Kiln : {host} mène à votre réseau local, fermé à cette tâche.\n");
            return close(&mut from, "403 Forbidden", &said).await;
        }
        // Les adresses déjà vérifiées, et non le nom, qui pourrait mener ailleurs la fois suivante.
        let to = tokio::time::timeout(PATIENCE, TcpStream::connect(&open[..])).await;
        let Ok(Ok(mut to)) = to else {
            let said = format!("Kiln : {host} ne répond pas.\n");
            return close(&mut from, "502 Bad Gateway", &said).await;
        };
        from.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await?;
        copy_bidirectional(&mut from, &mut to).await?;
        Ok(())
    }
}

async fn close(to: &mut (impl AsyncWrite + Unpin), status: &str, said: &str) -> io::Result<()> {
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}",
        said.len()
    );
    to.write_all(reply.as_bytes()).await?;
    to.shutdown().await
}

/// L'en-tête d'une demande. Octet par octet : ce qui suit est déjà pour l'hôte.
async fn head(from: &mut (impl AsyncRead + Unpin)) -> io::Result<String> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() == HEAD {
            return Err(io::ErrorKind::InvalidData.into());
        }
        head.push(from.read_u8().await?);
    }
    String::from_utf8(head).map_err(|_| io::ErrorKind::InvalidData.into())
}

#[cfg(target_os = "linux")]
struct Listener(tokio::net::UnixListener, std::path::PathBuf);

#[cfg(target_os = "linux")]
impl Listener {
    fn open(at: &std::path::Path) -> io::Result<Self> {
        Ok(Self(tokio::net::UnixListener::bind(at)?, at.to_owned()))
    }
    fn name(&self) -> io::Result<String> {
        let name = self.1.to_str().map(str::to_owned);
        name.ok_or(io::ErrorKind::InvalidFilename.into())
    }
    async fn next(&mut self) -> io::Result<tokio::net::UnixStream> {
        Ok(self.0.accept().await?.0)
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
struct Listener(tokio::net::TcpListener);

#[cfg(not(any(target_os = "linux", windows)))]
impl Listener {
    fn open() -> io::Result<Self> {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        Ok(Self(tokio::net::TcpListener::from_std(listener)?))
    }
    fn name(&self) -> io::Result<String> {
        Ok(self.0.local_addr()?.port().to_string())
    }
    async fn next(&mut self) -> io::Result<TcpStream> {
        Ok(self.0.accept().await?.0)
    }
}

#[cfg(windows)]
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions};

#[cfg(windows)]
struct Listener {
    name: String,
    waiting: NamedPipeServer,
}

#[cfg(windows)]
impl Listener {
    fn open() -> io::Result<Self> {
        let name = format!(r"\\.\pipe\kiln-{}", uuid::Uuid::new_v4());
        let waiting = pipe(&name, true)?;
        Ok(Self { name, waiting })
    }
    fn name(&self) -> io::Result<String> {
        Ok(self.name.clone())
    }
    async fn next(&mut self) -> io::Result<NamedPipeServer> {
        self.waiting.connect().await?;
        Ok(std::mem::replace(
            &mut self.waiting,
            pipe(&self.name, false)?,
        ))
    }
}

/// Un tube de cette machine, que les conteneurs peuvent ouvrir : sans cette mention, Windows les en écarte tous. D'autres
/// programmes du poste le peuvent aussi, sans rien y gagner : il ne mène qu'aux adresses permises.
#[cfg(windows)]
fn pipe(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            SECURITY_ATTRIBUTES,
        },
    };
    let rights: Vec<u16> = "D:P(A;;GA;;;WD)(A;;GRGW;;;AC)S:(ML;;NW;;;LW)\0"
        .encode_utf16()
        .collect();
    let mut descriptor = std::ptr::null_mut();
    // SAFETY : `rights` finit par un zéro et `descriptor` reçoit un bloc que Windows alloue, rendu plus bas.
    let made = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rights.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if made == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    // SAFETY : `attributes` et ce qu'il désigne vivent jusqu'à la fin de l'appel, qui les copie.
    let made = unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(name, (&raw mut attributes).cast())
    };
    // SAFETY : alloué par Windows ci-dessus, et plus utilisé.
    unsafe { LocalFree(descriptor) };
    made
}

/// De quoi faire passer par la passerelle les outils courants. `port` : celui de la passerelle, ou du pont ; `home` et
/// `temp` : les dossiers de l'agent.
pub(super) fn settings(port: u16, home: &str, temp: &str) -> BTreeMap<String, String> {
    let proxy = format!("http://127.0.0.1:{port}");
    let own = "localhost,127.0.0.1,::1";
    // Java ne lit ni les variables des autres, ni `HOME` et `TMPDIR` : Maven et Gradle iraient dans les vrais dossiers,
    // fermés.
    let java = format!(
        "-Duser.home=\"{home}\" -Djava.io.tmpdir=\"{temp}\" -Dhttps.proxyHost=127.0.0.1 -Dhttps.proxyPort={port} -Dhttp.proxyHost=127.0.0.1 -Dhttp.proxyPort={port} -Daether.connector.http.useSystemProperties=true -Daether.transport.http.useSystemProperties=true"
    );
    let mut set = BTreeMap::from([
        ("HTTPS_PROXY".to_owned(), proxy.clone()),
        ("HTTP_PROXY".to_owned(), proxy.clone()),
        ("NO_PROXY".to_owned(), own.to_owned()),
        ("NODE_USE_ENV_PROXY".to_owned(), "1".to_owned()),
        ("JAVA_TOOL_OPTIONS".to_owned(), java),
    ]);
    // Windows ne distingue pas la casse.
    if cfg!(not(windows)) {
        set.extend([
            ("https_proxy".to_owned(), proxy.clone()),
            ("http_proxy".to_owned(), proxy),
            ("no_proxy".to_owned(), own.to_owned()),
        ]);
    }
    set
}

/// La variable qui dit au pont quoi faire.
#[cfg(any(target_os = "linux", windows))]
pub(super) const BRIDGE: &str = "KILN_PONT";

/// Ce que fait le pont, une fois dans l'enclos.
#[cfg(any(target_os = "linux", windows))]
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) struct Bridge {
    /// Sans porte, le programme n'a que son propre `localhost`.
    pub door: Option<String>,
    pub program: String,
    pub args: Vec<String>,
    /// Des variables à remettre : Windows change celles d'un conteneur à son départ.
    pub set: BTreeMap<String, String>,
}

/// Dans l'enclos : ouvre un port qui mène à la passerelle, puis lance le programme et rend son code de sortie.
#[cfg(any(target_os = "linux", windows))]
pub(super) fn bridge() -> Option<i32> {
    let asked = std::env::var(BRIDGE).ok()?;
    let ended = serde_json::from_str::<Bridge>(&asked)
        .map_err(|e| e.to_string())
        .and_then(cross);
    Some(ended.unwrap_or_else(|why| {
        eprintln!("L'enclos ne s'est pas ouvert : {why}");
        super::enclos::FAILED
    }))
}

#[cfg(any(target_os = "linux", windows))]
fn cross(bridge: Bridge) -> Result<i32, String> {
    let mut command = crate::platform::command(&bridge.program);
    command
        .args(&bridge.args)
        .env_remove(BRIDGE)
        .envs(&bridge.set);
    if let Some(door) = bridge.door {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .and_then(|l| l.set_nonblocking(true).map(|()| l))
            .map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        thread::spawn(move || {
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener)?;
                loop {
                    let Ok((mut from, _)) = listener.accept().await else {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    };
                    let door = door.clone();
                    tokio::spawn(async move {
                        let mut to = knock(&door).await?;
                        copy_bidirectional(&mut from, &mut to).await
                    });
                }
                #[allow(unreachable_code)]
                io::Result::Ok(())
            })
        });
        let var = |name| std::env::var(name).unwrap_or_default();
        command.envs(settings(port, &var("HOME"), &var("TMPDIR")));
    }
    let ended = command
        .status()
        .map_err(|e| format!("{} : {e}", bridge.program))?;
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&ended) {
        return Ok(128 + signal);
    }
    Ok(ended.code().unwrap_or(super::enclos::FAILED))
}

#[cfg(target_os = "linux")]
async fn knock(door: &str) -> io::Result<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(door).await
}

#[cfg(windows)]
async fn knock(door: &str) -> io::Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;
    loop {
        match ClientOptions::new().open(door) {
            // Le temps que Kiln en ouvre un autre.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Seen = Arc<Mutex<Vec<String>>>;

    /// `ask` répond oui aux adresses qui commencent par « oui ». Rend aussi celles demandées, et celles refusées.
    fn rules(hosts: &[&str]) -> (Rules, Seen, Seen) {
        let (asked, refused) = (Seen::default(), Seen::default());
        let (ask, refuse) = (asked.clone(), refused.clone());
        let rules = Rules {
            allowed: hosts.iter().map(|h| plain(h)).collect(),
            ask: Box::new(move |host| {
                let yes = host.starts_with("oui");
                ask.lock().unwrap().push(host);
                Box::pin(std::future::ready(yes))
            }),
            asked: Default::default(),
            refused: Box::new(move |host| refuse.lock().unwrap().push(host)),
            told: Default::default(),
        };
        (rules, asked, refused)
    }

    #[test]
    fn only_allowed_hosts_and_https_pass() {
        let (rules, ..) = rules(&["Permis.example"]);
        for line in [
            "CONNECT permis.example:443 HTTP/1.1",
            "CONNECT PERMIS.example.:443 HTTP/1.1",
        ] {
            let open = Verdict::Open("permis.example".into());
            assert_eq!(rules.judge(line), open, "{line}");
        }
        for host in ["autre.example", "x.permis.example", "xn--prmis-csa.example"] {
            let line = format!("CONNECT {host}:443 HTTP/1.1");
            assert_eq!(rules.judge(&line), Verdict::Ask(host.into()));
        }
        for (line, host) in [
            ("CONNECT permis.example:22 HTTP/1.1", "permis.example:22"),
            ("CONNECT permis.example HTTP/1.1", "permis.example"),
            ("CONNECT 127.0.0.1:443 HTTP/1.1", "127.0.0.1"),
            ("CONNECT 1.1.1.1:443 HTTP/1.1", "1.1.1.1"),
            ("CONNECT 0x7f.1:443 HTTP/1.1", "0x7f.1"),
            ("CONNECT localhost:443 HTTP/1.1", "localhost"),
            ("CONNECT a..example:443 HTTP/1.1", "a..example"),
            (
                "CONNECT permis.example/@x.fr:443 HTTP/1.1",
                "permis.example/@x.fr",
            ),
            ("CONNECT [::1]:443 HTTP/1.1", "[::1]"),
            ("GET http://a:b@permis.example/x HTTP/1.1", "permis.example"),
            ("GET / HTTP/1.1", ""),
            ("", ""),
        ] {
            assert_eq!(rules.judge(line), Verdict::Refuse(host.into()), "{line}");
        }
    }

    #[test]
    fn the_local_network_stays_closed() {
        for closed in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.1.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "::ffff:192.168.1.1",
            "64:ff9b::a00:1",
        ] {
            assert!(!public(closed.parse().unwrap()), "{closed}");
        }
        for open in [
            "1.1.1.1",
            "140.82.121.3",
            "100.63.0.1",
            "2606:4700::1111",
            "64:ff9b::101:101",
        ] {
            assert!(public(open.parse().unwrap()), "{open}");
        }
    }

    fn send(rules: &Rules, text: String) -> String {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let (mut us, them) = tokio::io::duplex(64 * 1024);
                us.write_all(text.as_bytes()).await.unwrap();
                rules.serve(them).await.ok();
                let mut said = String::new();
                us.read_to_string(&mut said).await.unwrap();
                said
            })
    }

    #[test]
    fn an_unknown_address_is_asked_once() {
        let (rules, asked, refused) = rules(&[]);
        for _ in 0..2 {
            let said = send(&rules, "CONNECT non.invalid:443 HTTP/1.1\r\n\r\n".into());
            assert!(said.starts_with("HTTP/1.1 403") && said.contains("non.invalid"));
            // Permise, mais ce nom n'existe pas.
            let said = send(&rules, "CONNECT oui.invalid:443 HTTP/1.1\r\n\r\n".into());
            assert!(said.starts_with("HTTP/1.1 502"), "{said}");
        }
        assert_eq!(*asked.lock().unwrap(), ["non.invalid", "oui.invalid"]);
        // La réponse de l'utilisateur, Kiln la connaît déjà.
        assert!(refused.lock().unwrap().is_empty());
        for n in 0..100 {
            send(&rules, format!("CONNECT h{n}.invalid:443 HTTP/1.1\r\n\r\n"));
        }
        assert_eq!(asked.lock().unwrap().len(), ASKED);
        assert_eq!(refused.lock().unwrap().len(), 50);
    }

    #[test]
    fn a_refusal_is_said_once_and_cleaned() {
        let (rules, asked, refused) = rules(&[]);
        for _ in 0..2 {
            let said = send(&rules, "CONNECT 10.0.0.1:443 HTTP/1.1\r\n\r\n".into());
            assert!(said.starts_with("HTTP/1.1 403") && said.contains("10.0.0.1"));
        }
        send(&rules, "CONNECT a\u{1b}[31m:443 HTTP/1.1\r\n\r\n".into());
        assert_eq!(*refused.lock().unwrap(), ["10.0.0.1", "a[31m"]);
        assert!(asked.lock().unwrap().is_empty());
        // Un en-tête sans fin est coupé, sans réponse.
        assert_eq!(send(&rules, "x".repeat(HEAD + 1)), "");
    }

    /// Un nom permis dont le propriétaire vise le poste.
    #[test]
    fn an_allowed_name_does_not_open_this_computer() {
        let (rules, _, refused) = rules(&["localhost"]);
        let said = send(&rules, "CONNECT localhost:443 HTTP/1.1\r\n\r\n".into());
        assert!(said.starts_with("HTTP/1.1 403") && said.contains("réseau local"));
        assert_eq!(*refused.lock().unwrap(), ["localhost"]);
    }
}
