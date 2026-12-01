//! Talking to VRChat.
//!
//! - Finds VRChat's OSCQuery service over mDNS (`VRChat-Client-*` under
//!   `_oscjson._tcp`) and reads the current avatar from it.
//! - Advertises our own OSCQuery + OSC services (random ports), so VRChat
//!   sends us `/avatar/change` and avatar parameters (AFK) without anyone
//!   fighting over port 9001.
//! - Without OSCQuery, falls back to the newest avatar config file VRChat
//!   wrote in `LocalLow\VRChat\VRChat\OSC` (Linux: the same folder inside
//!   VRChat's Proton prefix, `compatdata/438100`).

pub mod parse;

use anyhow::{anyhow, Context, Result};
use rsf_core::avatar::Avatar;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// Where VRChat listens for OSC.
pub const VRCHAT_OSC: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9000);

const OSCJSON: &str = "_oscjson._tcp.local.";
const OSC_UDP: &str = "_osc._udp.local.";

/// A plain HTTP/1.1 GET (VRChat's OSCQuery server is local and simple).
pub fn http_get(addr: SocketAddr, path: &str) -> Result<String> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .with_context(|| format!("connecting to {addr}"))?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )?;
    let mut raw = Vec::new();
    // A server that resets after answering still gave us the answer.
    if let Err(e) = (&mut s).take(8 << 20).read_to_end(&mut raw) {
        if raw.is_empty() {
            return Err(e.into());
        }
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| anyhow!("no HTTP header end"))?;
    let head = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    if !head.starts_with("http/1.1 200") && !head.starts_with("http/1.0 200") {
        return Err(anyhow!("HTTP {}", head.lines().next().unwrap_or("")));
    }
    let body = &raw[split + 4..];
    let body = if head.contains("transfer-encoding: chunked") {
        dechunk(body)
    } else {
        body.to_vec()
    };
    Ok(String::from_utf8_lossy(&body).into_owned())
}

fn dechunk(mut b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = b.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(std::str::from_utf8(&b[..eol]).unwrap_or("0").trim(), 16)
            .unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = eol + 2;
        let Some(chunk) = b.get(start..start + size) else {
            break;
        };
        out.extend_from_slice(chunk);
        b = b.get(start + size + 2..).unwrap_or(&[]);
    }
    out
}

/// Read the current avatar from VRChat's OSCQuery server. Retries while
/// the avatar changes mid-read (the id before and after must agree).
pub fn fetch_avatar(vrchat: SocketAddr) -> Result<Avatar> {
    for _ in 0..3 {
        let a = parse::oscquery_avatar(&http_get(vrchat, "/avatar")?)
            .ok_or_else(|| anyhow!("unreadable /avatar"))?;
        let again = http_get(vrchat, "/avatar/change").ok();
        let still = again.as_deref().map(|j| j.contains(&a.id)).unwrap_or(true);
        if still {
            return Ok(a);
        }
    }
    Err(anyhow!("the avatar kept changing while it was read"))
}

/// The id of the avatar VRChat has on now (`/avatar/change`). Cheap:
/// polled every few seconds, because VRChat doesn't always send us
/// `/avatar/change` (tester: stuck on an avatar from hours before).
pub fn current_avatar_id(vrchat: SocketAddr) -> Result<String> {
    parse::avatar_change_id(&http_get(vrchat, "/avatar/change")?)
        .ok_or_else(|| anyhow!("unreadable /avatar/change"))
}

/// Serve our OSCQuery answers on a random local port.
fn serve_oscquery(name: String, osc_port: u16) -> Result<u16> {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = l.local_addr()?.port();
    std::thread::Builder::new()
        .name("oscquery-http".into())
        .spawn(move || {
            for s in l.incoming().flatten() {
                let _ = answer(s, &name, osc_port);
            }
        })?;
    Ok(port)
}

fn answer(mut s: TcpStream, name: &str, osc_port: u16) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    // Read the whole request head: closing with unread bytes resets the
    // connection on Windows and the client loses the answer.
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
        let n = s.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let req = String::from_utf8_lossy(&buf);
    let path = req.split_whitespace().nth(1).unwrap_or("/");
    let (status, body) = if path.contains("HOST_INFO") {
        ("200 OK", parse::host_info(name, osc_port))
    } else if path == "/" || path.starts_with("/?") {
        ("200 OK", parse::root_node())
    } else {
        ("404 Not Found", String::new())
    };
    write!(s, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nPragma: no-cache\r\nConnection: close\r\n\r\n{body}", body.len())?;
    s.flush()?;
    s.shutdown(std::net::Shutdown::Write)
}

/// VRChat discovery + our advertisement, running in the background.
pub struct OscQuery {
    daemon: mdns_sd::ServiceDaemon,
    vrchat: Arc<Mutex<Option<SocketAddr>>>,
    pub name: String,
}

impl OscQuery {
    /// Start browsing for VRChat and advertise ourselves; VRChat will
    /// send OSC to `osc_port` (a UDP socket the caller owns).
    pub fn start(osc_port: u16) -> Result<OscQuery> {
        let daemon = mdns_sd::ServiceDaemon::new().context("starting mDNS")?;
        let suffix: String = format!(
            "{:06x}",
            std::process::id()
                ^ (SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .map(|d| d.subsec_nanos())
                    .unwrap_or(0))
                    & 0xFF_FFFF
        );
        let name = format!("RSFT-{suffix}");
        let http_port = serve_oscquery(name.clone(), osc_port)?;
        let host = format!("{}.local.", name.to_lowercase());
        for (ty, port) in [(OSCJSON, http_port), (OSC_UDP, osc_port)] {
            let info = mdns_sd::ServiceInfo::new(ty, &name, &host, "127.0.0.1", port, None)
                .context("describing our service")?;
            daemon.register(info).context("advertising over mDNS")?;
        }
        let vrchat = Arc::new(Mutex::new(None));
        let rx = daemon.browse(OSCJSON).context("browsing mDNS")?;
        let found = vrchat.clone();
        std::thread::Builder::new()
            .name("mdns-browse".into())
            .spawn(move || {
                while let Ok(ev) = rx.recv() {
                    match ev {
                        mdns_sd::ServiceEvent::ServiceResolved(info) => {
                            let full = info.get_fullname().to_string();
                            if !(full.starts_with("VRChat-Client")
                                || full.starts_with("ChilloutVR-GameClient"))
                            {
                                continue;
                            }
                            let addrs: Vec<IpAddr> = info.get_addresses().iter().copied().collect();
                            let ip = addrs
                                .iter()
                                .copied()
                                .find(IpAddr::is_loopback)
                                .or_else(|| addrs.first().copied());
                            if let Some(ip) = ip {
                                let at = SocketAddr::new(ip, info.get_port());
                                tracing::info!("VRChat's OSCQuery is at {at}");
                                *found.lock().unwrap_or_else(|e| e.into_inner()) = Some(at);
                            }
                        }
                        mdns_sd::ServiceEvent::ServiceRemoved(_, full)
                            if full.starts_with("VRChat-Client") =>
                        {
                            tracing::info!("VRChat's OSCQuery went away");
                            *found.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        }
                        _ => {}
                    }
                }
            })?;
        Ok(OscQuery {
            daemon,
            vrchat,
            name,
        })
    }

    /// VRChat's OSCQuery HTTP address, once found.
    pub fn vrchat(&self) -> Option<SocketAddr> {
        *self.vrchat.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn shutdown(self) {
        let _ = self.daemon.shutdown();
    }
}

/// `%LOCALAPPDATA%Low\VRChat\VRChat\OSC`; on Linux the same folder in
/// VRChat's Proton prefix, in whichever Steam library has it.
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(not(windows))]
    return linux_config_dir();
    #[cfg(windows)]
    windows_config_dir()
}

/// VRChat's Steam app id, which names its Proton prefix.
#[cfg(any(not(windows), test))]
const VRCHAT_APP_ID: &str = "438100";

/// Where the OSC folder is inside the Steam library at `library`.
#[cfg(any(not(windows), test))]
fn proton_osc_dir(library: &Path) -> PathBuf {
    library
        .join("steamapps")
        .join("compatdata")
        .join(VRCHAT_APP_ID)
        .join("pfx")
        .join("drive_c")
        .join("users")
        .join("steamuser")
        .join("AppData")
        .join("LocalLow")
        .join("VRChat")
        .join("VRChat")
        .join("OSC")
}

/// The `"path"` values of a `libraryfolders.vdf` (other drives' Steam
/// libraries).
#[cfg(any(not(windows), test))]
fn library_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|l| {
            let mut q = l.split('"').skip(1).step_by(2);
            (q.next()? == "path").then(|| q.next().map(|p| p.replace("\\\\", "\\")))?
        })
        .map(PathBuf::from)
        .collect()
}

#[cfg(not(windows))]
fn linux_config_dir() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let home = env("HOME");
    // Steam's own folder: native, the usual symlinks, and Flatpak.
    let mut roots: Vec<PathBuf> = Vec::new();
    roots.extend(env("XDG_DATA_HOME").map(|d| d.join("Steam")));
    if let Some(h) = &home {
        roots.push(h.join(".local/share/Steam"));
        roots.push(h.join(".steam/steam"));
        roots.push(h.join(".steam/root"));
        roots.push(h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
    }
    // Games on other drives: the libraries Steam lists.
    let more: Vec<PathBuf> = roots
        .iter()
        .filter_map(|r| std::fs::read_to_string(r.join("steamapps/libraryfolders.vdf")).ok())
        .flat_map(|t| library_paths(&t))
        .collect();
    roots
        .into_iter()
        .chain(more)
        .map(|r| proton_osc_dir(&r))
        .find(|d| d.is_dir())
}

#[cfg(windows)]
fn windows_config_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    let low = PathBuf::from(local)
        .parent()?
        .join("LocalLow")
        .join("VRChat")
        .join("VRChat")
        .join("OSC");
    low.is_dir().then_some(low)
}

/// The avatar config file VRChat wrote most recently (it writes one when
/// an avatar loads), or the one for `id`.
pub fn config_avatar(dir: &Path, id: Option<&str>) -> Option<Avatar> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for user in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(files) = std::fs::read_dir(user.path().join("Avatars")) else {
            continue;
        };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "json") {
                if let Some(id) = id {
                    if p.file_stem().is_some_and(|s| s == id) {
                        return parse::config_file(&std::fs::read_to_string(&p).ok()?);
                    }
                    continue;
                }
                let t = f
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                    best = Some((t, p));
                }
            }
        }
    }
    parse::config_file(&std::fs::read_to_string(best?.1).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vrchats_proton_prefix_and_steam_libraries_are_found() {
        let p = proton_osc_dir(Path::new("/home/u/.local/share/Steam"));
        assert!(p.ends_with("steamapps/compatdata/438100/pfx/drive_c/users/steamuser/AppData/LocalLow/VRChat/VRChat/OSC"));
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"/home/u/.local/share/Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"/mnt/games/SteamLibrary\"\n\t\t\"apps\"\n\t\t{\n\t\t\t\"438100\"\t\t\"123\"\n\t\t}\n\t}\n}\n";
        assert_eq!(
            library_paths(vdf),
            vec![
                PathBuf::from("/home/u/.local/share/Steam"),
                PathBuf::from("/mnt/games/SteamLibrary")
            ]
        );
        assert!(library_paths("nothing here").is_empty());
    }

    #[test]
    fn our_oscquery_host_answers_over_http() {
        let port = serve_oscquery("RSFT-test".into(), 45678).unwrap();
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let info = http_get(at, "/?HOST_INFO").unwrap();
        assert!(info.contains("\"OSC_PORT\":45678"), "{info}");
        assert!(http_get(at, "/").unwrap().contains("/avatar/change"));
        assert!(http_get(at, "/nope").is_err());
    }

    #[test]
    fn chunked_bodies_are_joined() {
        assert_eq!(
            dechunk(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n"),
            b"Wikipedia"
        );
        assert_eq!(dechunk(b"zz\r\n"), b"");
    }

    #[test]
    fn config_files_pick_the_newest_or_the_named_one() {
        let dir = std::env::temp_dir().join(format!("rsft-osc-{}", std::process::id()));
        let av = dir.join("usr_1").join("Avatars");
        std::fs::create_dir_all(&av).unwrap();
        let file = |id: &str| format!("{{\"id\":\"{id}\",\"name\":\"{id}\",\"parameters\":[]}}");
        std::fs::write(av.join("avtr_old.json"), file("avtr_old")).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(av.join("avtr_new.json"), file("avtr_new")).unwrap();
        assert_eq!(config_avatar(&dir, None).unwrap().id, "avtr_new");
        assert_eq!(
            config_avatar(&dir, Some("avtr_old")).unwrap().id,
            "avtr_old"
        );
        assert!(config_avatar(&dir, Some("avtr_missing")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Finds a running VRChat over mDNS and reads its avatar (needs VRChat).
    #[test]
    #[ignore]
    fn finds_a_running_vrchat() {
        let sock = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let q = OscQuery::start(sock.local_addr().unwrap().port()).unwrap();
        for _ in 0..50 {
            if let Some(at) = q.vrchat() {
                let a = fetch_avatar(at).unwrap();
                println!(
                    "{} ({}): {} params, native face {}",
                    a.name,
                    a.id,
                    a.params.len(),
                    a.full_face_tracking
                );
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        panic!("VRChat not found");
    }
}
