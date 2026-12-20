//! The link over Tailscale (dispatcher 29). On the tailnet, Tailscale SSH answers port 22 and reads no keys, so the
//! link starts a dropbear of its own there: on the tailnet address alone, port 2222, keys only. The server keeps that
//! address and uses it when the tablet's own address does not answer; the host key is the same, and checked.

use super::{status, FLOOR_DISPATCHER, LinkError, Links};
use serde_json::{json, Value};

/// The link's own SSH port on a tablet's tailnet address.
pub const TAILNET_PORT: u16 = 2222;

/// Whether Tailscale SSH itself is on, as `tailnet-ssh` says from dispatcher 59: yes, no, or unknown.
fn tssh_of(stdout: &str) -> &'static str {
    let said = stdout.lines().last().and_then(|l| l.strip_prefix("homecloud-link tailnet-ssh ")).unwrap_or("");
    match said.split_whitespace().find_map(|kv| kv.strip_prefix("tssh=")) {
        Some("yes") => "yes",
        Some("no") => "no",
        _ => "unknown",
    }
}

/// What `tailnet-ssh` says: whether its hook is there, whether its unit runs, and the address it serves.
pub(super) fn state_of(stdout: &str) -> Option<(bool, String, String)> {
    let said = stdout.lines().last()?.strip_prefix("homecloud-link tailnet-ssh ")?;
    let f: std::collections::BTreeMap<&str, &str> = said.split_whitespace().filter_map(|kv| kv.split_once('=')).collect();
    let address = f.get("address").copied().unwrap_or("");
    let valid = address.rsplit_once(':').is_some_and(|(ip, port)| port == TAILNET_PORT.to_string() && ip.parse::<std::net::Ipv4Addr>().is_ok_and(|v| super::tailscale(v.into()))
        // the tests' stand-in tablets listen on the loopback address
        || cfg!(test) && ip == "127.0.0.1");
    Some((f.get("hook") == Some(&"yes"), f.get("unit").copied().unwrap_or("").to_string(), if valid { address.to_string() } else { String::new() }))
}

/// The address this server would send to `ip` from: nothing is sent, a UDP socket only picks its route.
pub fn route_from(ip: std::net::IpAddr) -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind(if ip.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).ok()?;
    socket.connect((ip, TAILNET_PORT)).ok()?;
    socket.local_addr().ok().map(|l| l.ip())
}

/// Tailscale's own IPv6 network, which every node's Tailscale interface holds an address in, beside its 100.x one.
const TAILSCALE_V6: u128 = 0xfd7a_115c_a1e0 << 80;

/// Whether one of this machine's interfaces holds a Tailscale IPv6 address (fd7a:115c:a1e0::/48), as a Tailscale
/// interface does: Linux's `/proc/net/if_inet6`.
pub fn has_tailnet_address() -> bool {
    std::fs::read_to_string("/proc/net/if_inet6").is_ok_and(|t| tailnet_in_if_inet6(&t))
}

pub(super) fn tailnet_in_if_inet6(table: &str) -> bool {
    table.lines().filter_map(|l| u128::from_str_radix(l.split_whitespace().next()?, 16).ok()).any(|a| a >> 80 == TAILSCALE_V6 >> 80)
}

/// Tailscale's own resolver, which every node reaches at this address (MagicDNS).
pub const RESOLVER: std::net::SocketAddr = std::net::SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::new(100, 100, 100, 100)), 53);

/// The name `resolver` gives an IPv4 address (a PTR lookup), or None when it gives none within 2 seconds. A node's
/// 100.x address is named by the tailnet's resolver with its MagicDNS name.
pub async fn reverse_name(ip: std::net::IpAddr, resolver: std::net::SocketAddr) -> Option<String> {
    let std::net::IpAddr::V4(v4) = ip else { return None };
    let [a, b, c, d] = v4.octets();
    let id: u16 = rand::random();
    let mut q = Vec::with_capacity(64);
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in [d.to_string(), c.to_string(), b.to_string(), a.to_string(), "in-addr".into(), "arpa".into()] {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 12, 0, 1]);
    let socket = tokio::net::UdpSocket::bind(if resolver.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }).await.ok()?;
    socket.connect(resolver).await.ok()?;
    socket.send(&q).await.ok()?;
    let mut buf = [0u8; 1500];
    let n = tokio::time::timeout(std::time::Duration::from_secs(2), socket.recv(&mut buf)).await.ok()?.ok()?;
    ptr_answer(&buf[..n], id)
}

/// The first PTR name in a DNS answer to the query `id`.
pub(super) fn ptr_answer(m: &[u8], id: u16) -> Option<String> {
    if m.len() < 12 || u16::from_be_bytes([m[0], m[1]]) != id || m[2] & 0x80 == 0 || m[3] & 0x0f != 0 {
        return None;
    }
    let questions = u16::from_be_bytes([m[4], m[5]]);
    let answers = u16::from_be_bytes([m[6], m[7]]);
    let mut at = 12;
    for _ in 0..questions {
        at = dns_name(m, at)?.1 + 4;
    }
    for _ in 0..answers {
        let (_, end) = dns_name(m, at)?;
        let head = m.get(end..end + 10)?;
        let kind = u16::from_be_bytes([head[0], head[1]]);
        let len = u16::from_be_bytes([head[8], head[9]]) as usize;
        let data = end + 10;
        m.get(data..data + len)?;
        if kind == 12 {
            return dns_name(m, data).map(|(name, _)| name);
        }
        at = data + len;
    }
    None
}

/// A name in a DNS message at `at`, with its compression pointers followed, and where the name's own bytes end.
fn dns_name(m: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *m.get(at)? as usize;
        match len {
            0 => return Some((labels.join("."), end.unwrap_or(at + 1))),
            l if l & 0xc0 == 0xc0 => {
                end.get_or_insert(at + 2);
                at = ((l & 0x3f) << 8) | *m.get(at + 1)? as usize;
            }
            l if l < 64 => {
                let label = m.get(at + 1..at + 1 + l)?;
                if !label.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_') {
                    return None;
                }
                labels.push(String::from_utf8_lossy(label).into_owned());
                at += 1 + l;
            }
            _ => return None,
        }
    }
    None
}

impl Links {
    /// Switches the link's own port on the tailnet on or off, or reads it (`on`, `off`, `state`). Switched on, the
    /// server reaches the tablet there with its own key and the pinned host key before it keeps the address.
    pub async fn tailnet(&self, device: &str, what: &str) -> Result<Value, LinkError> {
        if !matches!(what, "on" | "off" | "state") {
            return Err(LinkError::Refused("on, off or state".into()));
        }
        let _held = self.hold_after_reads(device, "a change of the tailnet port").await?;
        let mut info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
        let key = self.key(device)?;
        let mut conn = Self::reach(&info).await?;
        conn.key(&key).await?;
        let (_, dispatcher, _) = status(&mut conn).await?;
        if dispatcher < FLOOR_DISPATCHER {
            conn.close().await;
            return Err(LinkError::Outdated);
        }
        let out = conn.run(&format!("tailnet-ssh {what}"), b"").await;
        conn.close().await;
        let out = out?;
        if what != "state" {
            tracing::info!(target: "audit", "tablet link: tailnet-ssh {what} of device {device}: {}", if out.code == Some(0) { "ok" } else { "failed" });
        }
        if out.code != Some(0) {
            let said = out.stderr.trim().trim_start_matches("homecloud-link: ").to_string();
            return Err(if out.code == Some(2) { LinkError::Refused(said) } else { LinkError::Failed(said) });
        }
        let (hooked, unit, address) = state_of(&out.stdout).ok_or_else(|| LinkError::Failed("the tablet did not say how its tailnet port is".into()))?;
        let mut reached = false;
        if what == "on" {
            if address.is_empty() || unit != "active" {
                return Err(LinkError::Failed("the tablet's tailnet port did not start".into()));
            }
            // reached there with the pinned host key and this server's key before it is kept
            let mut there = info.clone();
            there.address = address.clone();
            there.tailnet = String::new();
            let mut conn = Self::reach(&there).await?;
            conn.key(&key).await?;
            status(&mut conn).await?;
            conn.close().await;
            reached = true;
        }
        let keep = if what == "off" || !hooked { String::new() } else if address.is_empty() { info.tailnet.clone() } else { address.clone() };
        if keep != info.tailnet {
            info.tailnet = keep;
            self.save(device, &info)?;
        }
        Ok(json!({"on": hooked, "running": unit == "active", "address": address, "reached": reached, "tssh": tssh_of(&out.stdout)}))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_tailnet_address_on_the_links_port_is_kept() {
        let state = super::state_of;
        assert_eq!(state("homecloud-link tailnet-ssh hook=yes unit=active address=100.100.1.2:2222"), Some((true, "active".into(), "100.100.1.2:2222".into())));
        for bad in ["192.0.2.1:2222", "100.100.1.2:22", "100.100.1.2", "example.com:2222", ""] {
            assert_eq!(state(&format!("homecloud-link tailnet-ssh hook=yes unit=active address={bad}")).unwrap().2, "", "{bad}");
        }
        assert!(state("something else").is_none());
    }
}
