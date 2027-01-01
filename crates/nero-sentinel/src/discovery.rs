//! Finds database servers on the addresses the operator allowed, and nowhere else.
//!
//! A server is recognised by its protocol before any sign-in. No user name or password is ever
//! sent. With SSH configured, a machine is also asked which ports it listens on, which finds
//! servers on other ports and those that only answer locally.

use crate::fleet::DbEngine;
use serde::Serialize;
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

pub const MAX_ADDRESSES: usize = 1024;
const MAX_PORTS: usize = 16;
const MAX_PORTS_FROM_SSH: usize = 64;
const MAX_CONNECTIONS: usize = 128;
const MAX_SSH_SESSIONS: usize = 8;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
const SSH_TIMEOUT: Duration = Duration::from_secs(10);
const SSH_PORT: u16 = 22;
const DEFAULT_PORTS: [(u16, DbEngine); 3] = [
    (5432, DbEngine::Postgresql),
    (1521, DbEngine::Oracle),
    (6379, DbEngine::Valkey),
];
/// The only command sent over SSH. The key can be limited to it in `authorized_keys`.
pub const SSH_COMMAND: &str = "cat /proc/net/tcp /proc/net/tcp6";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DiscoveryError {
    #[error("no address is allowed: set NERO_SENTINEL_DISCOVERY_ALLOW on the server")]
    Off,
    #[error("'{0}' is not an IP address or a network such as 192.0.2.0/24")]
    Address(String),
    #[error("more than {MAX_ADDRESSES} addresses are allowed")]
    TooMany,
    #[error("the port list is not valid (at most {MAX_PORTS} ports)")]
    Ports,
    #[error("SSH needs NERO_SENTINEL_SSH_USER, _KEY_FILE and _KNOWN_HOSTS together")]
    Ssh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshAccess {
    user: String,
    key_file: PathBuf,
    known_hosts: PathBuf,
}

/// What may be searched. It is read from the server's environment only, so nobody can widen it
/// through the API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryScope {
    addresses: BTreeSet<IpAddr>,
    ports: BTreeSet<u16>,
    ssh: Option<SshAccess>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct FoundDatabase {
    pub address: IpAddr,
    pub port: u16,
    pub engine: DbEngine,
    /// False when only the port number suggests the engine, as on a server that answers locally.
    pub confirmed: bool,
    /// The server listens only on its own machine, so it cannot be registered as it is.
    pub local_only: bool,
    /// PostgreSQL: whether it offers TLS.
    pub tls: Option<bool>,
    /// Valkey: it answers commands without any sign-in.
    pub open_access: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiscoveryProblem {
    pub address: IpAddr,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DiscoveryReport {
    pub addresses: usize,
    pub found: Vec<FoundDatabase>,
    pub problems: Vec<DiscoveryProblem>,
}

impl DiscoveryScope {
    /// `NERO_SENTINEL_DISCOVERY_ALLOW`, `NERO_SENTINEL_DISCOVERY_PORTS` and the three
    /// `NERO_SENTINEL_SSH_*` variables.
    pub fn from_env() -> Result<Self, DiscoveryError> {
        let read = |name: &str| std::env::var(name).unwrap_or_default();
        Self::parse(
            &read("NERO_SENTINEL_DISCOVERY_ALLOW"),
            &read("NERO_SENTINEL_DISCOVERY_PORTS"),
            [
                &read("NERO_SENTINEL_SSH_USER"),
                &read("NERO_SENTINEL_SSH_KEY_FILE"),
                &read("NERO_SENTINEL_SSH_KNOWN_HOSTS"),
            ],
        )
    }

    /// `ssh` is the user, the key file and the known hosts file.
    pub fn parse(allow: &str, ports: &str, ssh: [&str; 3]) -> Result<Self, DiscoveryError> {
        let mut addresses = BTreeSet::new();
        for entry in entries(allow) {
            addresses.extend(expand(entry)?);
            if addresses.len() > MAX_ADDRESSES {
                return Err(DiscoveryError::TooMany);
            }
        }
        if addresses.is_empty() {
            return Err(DiscoveryError::Off);
        }
        let mut wanted = entries(ports)
            .map(|p| p.parse::<u16>().ok().filter(|p| *p > 0))
            .collect::<Option<BTreeSet<u16>>>()
            .ok_or(DiscoveryError::Ports)?;
        if wanted.is_empty() {
            wanted.extend(DEFAULT_PORTS.map(|(port, _)| port));
        }
        if wanted.len() > MAX_PORTS {
            return Err(DiscoveryError::Ports);
        }
        let [user, key_file, known_hosts] = ssh.map(str::trim);
        let ssh = match [user, key_file, known_hosts].map(str::is_empty) {
            [true, true, true] => None,
            [false, false, false] if is_user_name(user) => Some(SshAccess {
                user: user.to_string(),
                key_file: key_file.into(),
                known_hosts: known_hosts.into(),
            }),
            _ => return Err(DiscoveryError::Ssh),
        };
        Ok(Self {
            addresses,
            ports: wanted,
            ssh,
        })
    }

    #[must_use]
    pub fn address_count(&self) -> usize {
        self.addresses.len()
    }

    #[must_use]
    pub fn uses_ssh(&self) -> bool {
        self.ssh.is_some()
    }

    /// Looks at every allowed address once. `stop` is asked before each new connection.
    pub async fn run(&self, stop: impl Fn() -> bool + Send + Sync + 'static) -> DiscoveryReport {
        let limits = Arc::new(Limits {
            connections: Semaphore::new(MAX_CONNECTIONS),
            ssh: Semaphore::new(MAX_SSH_SESSIONS),
            stop: Box::new(stop),
        });
        // Dropping the set, as when the caller goes away, ends the search.
        let mut machines = JoinSet::new();
        for address in &self.addresses {
            let (address, scope, limits) = (*address, self.clone(), Arc::clone(&limits));
            machines.spawn(async move { scope.look_at(address, &limits).await });
        }
        let mut report = DiscoveryReport {
            addresses: self.addresses.len(),
            ..DiscoveryReport::default()
        };
        while let Some(Ok((found, problem))) = machines.join_next().await {
            report.found.extend(found);
            report.problems.extend(problem);
        }
        report.found.sort();
        report.problems.sort_by_key(|p| p.address);
        report
    }

    async fn look_at(
        &self,
        address: IpAddr,
        limits: &Arc<Limits>,
    ) -> (Vec<FoundDatabase>, Option<DiscoveryProblem>) {
        let mut ports = self.ports.clone();
        let mut local = BTreeSet::new();
        let mut problem = None;
        if let Some(ssh) = &self.ssh {
            if limits.connect(address, SSH_PORT).await.is_some() {
                match ssh.listening_ports(address, limits).await {
                    Ok(listeners) => {
                        for (bound, port) in listeners {
                            if bound.is_loopback() {
                                local.insert(port);
                            } else if port != SSH_PORT && ports.len() < MAX_PORTS_FROM_SSH {
                                ports.insert(port);
                            }
                        }
                    }
                    Err(message) => problem = Some(DiscoveryProblem { address, message }),
                }
            }
        }
        let mut probes = JoinSet::new();
        for port in ports {
            let limits = Arc::clone(limits);
            probes.spawn(async move { identify(address, port, &limits).await });
        }
        let mut found = Vec::new();
        while let Some(Ok(answer)) = probes.join_next().await {
            found.extend(answer);
        }
        for (port, engine) in DEFAULT_PORTS {
            if local.contains(&port) && !found.iter().any(|f| f.port == port) {
                found.push(FoundDatabase {
                    address,
                    port,
                    engine,
                    confirmed: false,
                    local_only: true,
                    tls: None,
                    open_access: false,
                });
            }
        }
        (found, problem)
    }
}

struct Limits {
    connections: Semaphore,
    ssh: Semaphore,
    stop: Box<dyn Fn() -> bool + Send + Sync>,
}

impl Limits {
    async fn connect(&self, address: IpAddr, port: u16) -> Option<TcpStream> {
        let _slot = self.connections.acquire().await.ok()?;
        if (self.stop)() {
            return None;
        }
        tokio::time::timeout(
            CONNECT_TIMEOUT,
            TcpStream::connect(SocketAddr::new(address, port)),
        )
        .await
        .ok()?
        .ok()
    }

    /// Sends one message on a new connection and returns the first bytes of the answer.
    async fn ask(&self, address: IpAddr, port: u16, question: &[u8]) -> Option<Vec<u8>> {
        let mut stream = self.connect(address, port).await?;
        tokio::time::timeout(ANSWER_TIMEOUT, async {
            stream.write_all(question).await.ok()?;
            let mut answer = vec![0; 512];
            let size = stream.read(&mut answer).await.ok()?;
            answer.truncate(size);
            Some(answer)
        })
        .await
        .ok()?
    }
}

/// Asks the usual protocol of the port first, then the others.
async fn identify(address: IpAddr, port: u16, limits: &Limits) -> Option<FoundDatabase> {
    limits.connect(address, port).await?;
    let usual = DEFAULT_PORTS
        .iter()
        .find(|(p, _)| *p == port)
        .map(|(_, e)| *e);
    let others = DEFAULT_PORTS
        .iter()
        .map(|(_, e)| *e)
        .filter(|e| Some(*e) != usual);
    for engine in usual.into_iter().chain(others) {
        let question = match engine {
            DbEngine::Postgresql => PG_SSL_REQUEST.to_vec(),
            DbEngine::Oracle => tns_ping(),
            DbEngine::Valkey => b"PING\r\n".to_vec(),
        };
        let Some(answer) = limits.ask(address, port, &question).await else {
            continue;
        };
        if let Some((tls, open_access)) = recognise(engine, &answer) {
            return Some(FoundDatabase {
                address,
                port,
                engine,
                confirmed: true,
                local_only: false,
                tls,
                open_access,
            });
        }
    }
    None
}

/// PostgreSQL's `SSLRequest`: the server answers with one byte and no sign-in has started.
const PG_SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x2f];

/// What `tnsping` sends: the listener answers itself and no session is opened.
fn tns_ping() -> Vec<u8> {
    const DATA: &[u8] = b"(CONNECT_DATA=(COMMAND=ping))";
    const DATA_OFFSET: u8 = 58;
    let mut packet = vec![0u8; usize::from(DATA_OFFSET)];
    packet[1] = DATA_OFFSET + DATA.len() as u8; // packet length
    packet[4] = 1; // CONNECT
    packet[8..10].copy_from_slice(&312u16.to_be_bytes()); // version
    packet[10..12].copy_from_slice(&300u16.to_be_bytes()); // oldest version accepted
    packet[14..16].copy_from_slice(&8192u16.to_be_bytes()); // session data unit
    packet[16..18].copy_from_slice(&32767u16.to_be_bytes()); // transport data unit
    packet[18..20].copy_from_slice(&0x4f98u16.to_be_bytes()); // protocol characteristics
    packet[23] = 1; // byte order
    packet[25] = DATA.len() as u8;
    packet[27] = DATA_OFFSET;
    packet.extend_from_slice(DATA);
    packet
}

/// Whether the answer is that engine's, with its TLS offer and open access.
fn recognise(engine: DbEngine, answer: &[u8]) -> Option<(Option<bool>, bool)> {
    match engine {
        DbEngine::Postgresql => match answer {
            b"S" => Some((Some(true), false)),
            b"N" => Some((Some(false), false)),
            _ => None,
        },
        DbEngine::Oracle => {
            // Packet type: accept, refuse, redirect or resend.
            let tns = answer.len() > 8 && matches!(answer[4], 2 | 4 | 5 | 11);
            let length = answer.get(..2).map(|l| u16::from_be_bytes([l[0], l[1]]));
            (tns && length.is_some_and(|l| usize::from(l) == answer.len())).then_some((None, false))
        }
        DbEngine::Valkey => {
            if answer == b"+PONG\r\n" {
                Some((None, true))
            } else {
                (answer.starts_with(b"-NOAUTH") || answer.starts_with(b"-DENIED"))
                    .then_some((None, false))
            }
        }
    }
}

impl SshAccess {
    /// Runs `SSH_COMMAND` with OpenSSH, which refuses a host key that is not already known.
    async fn listening_ports(
        &self,
        address: IpAddr,
        limits: &Limits,
    ) -> Result<BTreeSet<(IpAddr, u16)>, String> {
        let _slot = limits.ssh.acquire().await.map_err(|e| e.to_string())?;
        if (limits.stop)() {
            return Ok(BTreeSet::new());
        }
        let path = |name: &str, path: &std::path::Path| {
            // Quoted for ssh's own option parser.
            format!("{name}=\"{}\"", path.display())
        };
        let mut command = tokio::process::Command::new("ssh");
        // -F none: no setting of the service account can weaken the ones below.
        command.args(["-F", "none", "-T", "-x", "-a", "-p", "22"]);
        for option in [
            "BatchMode=yes",
            "StrictHostKeyChecking=yes",
            "GlobalKnownHostsFile=/dev/null",
            "UpdateHostKeys=no",
            "PreferredAuthentications=publickey",
            "IdentitiesOnly=yes",
            "IdentityAgent=none",
            "ClearAllForwardings=yes",
            "ConnectTimeout=3",
            &path("UserKnownHostsFile", &self.known_hosts),
            &path("IdentityFile", &self.key_file),
        ] {
            command.args(["-o", option]);
        }
        let output = command
            .args(["-l", &self.user, "--", &address.to_string(), SSH_COMMAND])
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output();
        let output = tokio::time::timeout(SSH_TIMEOUT, output)
            .await
            .map_err(|_| "SSH: no answer in time".to_string())?
            .map_err(|e| format!("SSH cannot start: {e}"))?;
        // `cat` fails when IPv6 is off, after it printed the IPv4 table.
        let listeners = parse_listeners(&String::from_utf8_lossy(&output.stdout));
        if listeners.is_empty() && !output.status.success() {
            return Err(ssh_problem(&String::from_utf8_lossy(&output.stderr)).to_string());
        }
        Ok(listeners)
    }
}

fn ssh_problem(stderr: &str) -> &'static str {
    for (sign, meaning) in [
        (
            "IDENTIFICATION HAS CHANGED",
            "SSH: the host key has changed, check the machine before trusting it again",
        ),
        (
            "Host key verification failed",
            "SSH: the host key is not in the known hosts file",
        ),
        ("Permission denied", "SSH: the key was refused"),
    ] {
        if stderr.contains(sign) {
            return meaning;
        }
    }
    "SSH: the connection failed"
}

/// Reads the listening sockets from Linux's `/proc/net/tcp` and `/proc/net/tcp6`.
fn parse_listeners(text: &str) -> BTreeSet<(IpAddr, u16)> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace().skip(1);
            let (address, port) = fields.next()?.split_once(':')?;
            (fields.nth(1)? == "0A").then_some(())?;
            Some((
                parse_kernel_address(address)?,
                u16::from_str_radix(port, 16).ok()?,
            ))
        })
        .collect()
}

/// The kernel prints 32-bit words in the byte order of the machine, little endian here.
fn parse_kernel_address(hex: &str) -> Option<IpAddr> {
    let mut bytes = hex::decode(hex).ok()?;
    bytes.chunks_mut(4).for_each(<[u8]>::reverse);
    if let Ok(v4) = <[u8; 4]>::try_from(bytes.as_slice()) {
        return Some(Ipv4Addr::from(v4).into());
    }
    let v6 = Ipv6Addr::from(<[u8; 16]>::try_from(bytes.as_slice()).ok()?);
    Some(v6.to_ipv4_mapped().map_or(v6.into(), IpAddr::from))
}

fn entries(list: &str) -> impl Iterator<Item = &str> {
    list.split([',', ' ', '\n'])
        .map(str::trim)
        .filter(|e| !e.is_empty())
}

fn is_user_name(name: &str) -> bool {
    name.len() <= 32
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// The addresses of one entry. Names are refused: what they point to can change.
fn expand(entry: &str) -> Result<Vec<IpAddr>, DiscoveryError> {
    let wrong = || DiscoveryError::Address(entry.to_string());
    let (address, prefix) = match entry.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix.parse::<u32>().map_err(|_| wrong())?)),
        None => (entry, None),
    };
    let address: IpAddr = address.parse().map_err(|_| wrong())?;
    let (bits, value) = match address {
        IpAddr::V4(v4) => (32, u128::from(u32::from(v4))),
        IpAddr::V6(v6) => (128, u128::from(v6)),
    };
    let host_bits = bits
        - prefix
            .filter(|p| *p <= bits)
            .or(prefix.is_none().then_some(bits))
            .ok_or_else(wrong)?;
    if host_bits > MAX_ADDRESSES.ilog2() {
        return Err(DiscoveryError::TooMany);
    }
    let size = 1u128 << host_bits;
    let first = value & !(size - 1);
    // The first and last address of an IPv4 network are not machines.
    let edge = u128::from(address.is_ipv4() && host_bits > 1);
    Ok((first + edge..first + size - edge)
        .map(|n| match address {
            IpAddr::V4(_) => Ipv4Addr::from(n as u32).into(),
            IpAddr::V6(_) => Ipv6Addr::from(n).into(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const NO_SSH: [&str; 3] = [""; 3];

    fn scope(allow: &str) -> Result<DiscoveryScope, DiscoveryError> {
        DiscoveryScope::parse(allow, "", NO_SSH)
    }

    #[test]
    fn only_written_addresses_are_in_scope() {
        assert_eq!(scope(" , "), Err(DiscoveryError::Off));
        let small = scope("192.0.2.9/30, 192.0.2.10 2001:db8::1").expect("valid");
        let listed: Vec<String> = small.addresses.iter().map(ToString::to_string).collect();
        assert_eq!(listed, ["192.0.2.9", "192.0.2.10", "2001:db8::1"]);
        assert_eq!(scope("192.0.2.0/24").expect("valid").address_count(), 254);
        assert_eq!(scope("192.0.2.4/31").expect("valid").address_count(), 2);
        for wrong in ["db.example.com", "192.0.2.0/33", "192.0.2.0/x", "::1/129"] {
            assert_eq!(
                scope(wrong),
                Err(DiscoveryError::Address(wrong.to_string()))
            );
        }
        for large in [
            "0.0.0.0/0",
            "::/0",
            "192.0.0.0/21",
            "198.18.0.0/22 198.18.4.0/22",
        ] {
            assert_eq!(scope(large), Err(DiscoveryError::TooMany), "{large}");
        }
    }

    #[test]
    fn ports_and_ssh_are_checked() {
        let parse = |ports, ssh| DiscoveryScope::parse("192.0.2.1", ports, ssh);
        assert_eq!(parse("0", NO_SSH), Err(DiscoveryError::Ports));
        assert_eq!(parse("5432,x", NO_SSH), Err(DiscoveryError::Ports));
        assert_eq!(parse("", ["nero", "", ""]), Err(DiscoveryError::Ssh));
        assert_eq!(parse("", ["-oX=y", "k", "h"]), Err(DiscoveryError::Ssh));
        assert!(parse("", ["nero", "k", "h"]).expect("valid").uses_ssh());
    }

    #[test]
    fn listeners_are_read_from_the_kernel_tables() {
        let table = "\
  sl  local_address rem_address   st tx_queue rx_queue
   0: 0100007F:1538 00000000:0000 0A 00000000:00000000
   1: 00000000:0016 00000000:0000 0A 00000000:00000000
   2: 0100007F:1538 0100007F:9C40 01 00000000:00000000
   0: 00000000000000000000000001000000:18EB 00000000000000000000000000000000:0000 0A 0:0
   1: 0000000000000000FFFF00000100007F:05F1 00000000000000000000000000000000:0000 0A 0:0
cut line 0100007F";
        let listed: Vec<String> = parse_listeners(table)
            .iter()
            .map(|(a, p)| SocketAddr::new(*a, *p).to_string())
            .collect();
        assert_eq!(
            listed,
            [
                "0.0.0.0:22",
                "127.0.0.1:1521",
                "127.0.0.1:5432",
                "[::1]:6379"
            ]
        );
    }

    async fn server(answer: fn(&[u8]) -> &'static [u8]) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut question = [0; 256];
                    let size = stream.read(&mut question).await.unwrap_or(0);
                    let _ = stream.write_all(answer(&question[..size])).await;
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn servers_are_recognised_on_any_port_and_others_are_not() {
        let postgres = server(|q| if q == PG_SSL_REQUEST { b"N" } else { b"" }).await;
        let locked = server(|q| match q {
            b"PING\r\n" => b"-NOAUTH Authentication required.\r\n",
            _ => b"-ERR unknown command\r\n",
        })
        .await;
        let web = server(|_| b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
        let ports = format!("{postgres},{locked},{web}");
        let scope = DiscoveryScope::parse("127.0.0.1", &ports, NO_SSH).expect("valid");

        let report = scope.run(|| false).await;
        let mut found: Vec<_> = report
            .found
            .iter()
            .map(|f| (f.port, f.engine, f.tls))
            .collect();
        found.sort_by_key(|f| f.1);
        assert_eq!(
            found,
            [
                (postgres, DbEngine::Postgresql, Some(false)),
                (locked, DbEngine::Valkey, None)
            ]
        );
        assert!(report.found.iter().all(|f| f.confirmed && !f.open_access));

        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let stopped = scope
            .run(move || {
                count.fetch_add(1, Ordering::Relaxed);
                true
            })
            .await;
        assert!(stopped.found.is_empty());
        assert_eq!(asked.load(Ordering::Relaxed), 3);
    }
}
