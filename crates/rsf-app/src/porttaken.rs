//! "Port N is taken" messages that name what's actually holding the port
//! when we can find out (Linux: /proc), instead of always guessing
//! VRCFaceTracking. On a Steam Frame, Babble's own runtime holds the Frame
//! link port 6767, and the old hint sent people looking for the wrong app.

/// The message shown when binding UDP `port` for `what` failed.
pub fn message(what: &str, port: u16) -> String {
    match udp_owner(port) {
        Some(name) => format!("{what}: port {port} is taken by {name}"),
        None => format!(
            "{what}: port {port} is taken by another app (VRCFaceTracking, or Babble's runtime on a Steam Frame?)"
        ),
    }
}

/// The name of the process holding UDP `port`, if the system tells us.
#[cfg(target_os = "linux")]
pub fn udp_owner(port: u16) -> Option<String> {
    let inode = ["/proc/net/udp", "/proc/net/udp6"]
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .find_map(|t| inode_for_port(&t, port))?;
    let want = format!("socket:[{inode}]");
    for proc in std::fs::read_dir("/proc").ok()?.flatten() {
        let Ok(fds) = std::fs::read_dir(proc.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            if std::fs::read_link(fd.path()).is_ok_and(|l| l.to_string_lossy() == want) {
                let comm = std::fs::read_to_string(proc.path().join("comm")).ok()?;
                return Some(comm.trim().to_owned());
            }
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
pub fn udp_owner(_port: u16) -> Option<String> {
    None
}

/// The socket inode bound to local `port` in a /proc/net/udp table.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn inode_for_port(table: &str, port: u16) -> Option<u64> {
    let hex = format!(":{port:04X}");
    table.lines().skip(1).find_map(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        // sl local_address rem_address st tx:rx tr:when retrnsmt uid timeout inode
        let local = cols.get(1)?;
        (local.ends_with(&hex)).then(|| cols.get(9)?.parse().ok())?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_inode_of_a_bound_port() {
        let t = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops\n\
                 \x20 12: 00000000:1A6F 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 98765 2 0000000000000000 0\n\
                 \x20 13: 00000000:22B8 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 11111 2 0000000000000000 0\n";
        // 0x1A6F = 6767
        assert_eq!(inode_for_port(t, 6767), Some(98765));
        assert_eq!(inode_for_port(t, 8888), Some(11111));
        assert_eq!(inode_for_port(t, 9000), None);
    }

    #[test]
    fn the_fallback_names_both_usual_suspects() {
        // Nothing listens on port 1 here, so no owner is found.
        let m = message("Steam Frame link", 1);
        assert!(m.contains("VRCFaceTracking") && m.contains("Babble"), "{m}");
    }
}
