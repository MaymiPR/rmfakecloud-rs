//! The first link over home Wi-Fi with the root password, behind three checks made before the password leaves:
//!
//! 1. The address the connection reached: private (RFC 1918 or link-local IPv4, a unique local IPv6 address), not
//!    loopback, not a Tailscale address and not this server's own; and on the home network: one of
//!    `RM_HOME_NETWORKS` when it is set, else one of the networks the server reaches directly (its route table, not a
//!    guess at the prefix). A server in a container sees only the container's networks: without `RM_HOME_NETWORKS` it
//!    cannot tell the home network, and says so on the page before the password is asked.
//! 2. The device: it answers with Dropbear's identification, with the host key the first contact saw and the owner
//!    confirmed on the page, and offers root a password login. That turns away a computer, a printer or a phone
//!    typed by mistake; a router or another device running Dropbear passes it, and so does one made to look like a
//!    reMarkable: the fingerprint the owner confirms is the check against those (see SECURITY.md).
//! 3. Once only: the password is used for this one connection, never kept or logged, and the host key that answered
//!    is pinned; every later connection uses this server's key and refuses another host key.

use super::{tailscale, Conn, LinkError};
use russh::MethodKind;
use std::net::{IpAddr, SocketAddr};

/// What the server can see of its own networks.
#[derive(Debug, Default)]
pub struct NetView {
    /// The networks it reaches directly, without a gateway (address, prefix length); None where it cannot read them.
    pub onlink: Option<Vec<(IpAddr, u8)>>,
    /// It runs in a container, whose networks are not the home network's: being on none of them says nothing.
    pub container: bool,
    /// `RM_HOME_NETWORKS`, the owner's own list: when set, the only networks the password goes to.
    pub listed: Vec<(IpAddr, u8)>,
}

/// `RM_HOME_NETWORKS`, as the server started with it.
static LISTED: crate::sync::RwLock<Vec<(IpAddr, u8)>> = crate::sync::RwLock::new(Vec::new());

/// Keeps `RM_HOME_NETWORKS` for the checks: called once as the server starts.
pub fn set_listed(nets: Vec<(IpAddr, u8)>) {
    *LISTED.write() = nets;
}

/// How far the address check went, said to the owner.
#[derive(Debug, PartialEq)]
pub enum Checked {
    /// The address is on one of the server's own networks.
    SameNetwork,
    /// The address is in `RM_HOME_NETWORKS`.
    Listed,
    /// The server cannot see the home network (a container, or no route table to read) and `RM_HOME_NETWORKS` is not
    /// set: private only. The page says so, and the fingerprint the owner confirms is then the only check of the device.
    PrivateOnly,
}

impl Checked {
    /// As the page reads it: "same", "listed" or "unknown".
    pub fn name(&self) -> &'static str {
        match self {
            Checked::SameNetwork => "same",
            Checked::Listed => "listed",
            Checked::PrivateOnly => "unknown",
        }
    }
}

/// An address the password may go to (check 1), from the address alone and what the server sees of its networks.
pub fn home_address(ip: IpAddr, view: &NetView, own: impl Fn(IpAddr) -> bool) -> Result<Checked, LinkError> {
    let ip = ip.to_canonical();
    if tailscale(ip) {
        return Err(LinkError::Tailscale);
    }
    let private = match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    };
    if !private {
        return Err(LinkError::NotHome(format!("{ip} is not a private home network address")));
    }
    if own(ip) {
        return Err(LinkError::NotHome(format!("{ip} is this server's own address, not the tablet's")));
    }
    if !view.listed.is_empty() {
        return match view.listed.iter().any(|(net, len)| within(ip, *net, *len)) {
            true => Ok(Checked::Listed),
            false => Err(LinkError::NotHome(format!("{ip} is not on the home networks this server was given (RM_HOME_NETWORKS)"))),
        };
    }
    match &view.onlink {
        Some(nets) if nets.iter().any(|(net, len)| within(ip, *net, *len)) => Ok(Checked::SameNetwork),
        Some(_) if !view.container => Err(LinkError::NotHome(format!("{ip} is not on this server's own network"))),
        _ => Ok(Checked::PrivateOnly),
    }
}

fn within(ip: IpAddr, net: IpAddr, len: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) if len <= 32 => len == 0 || (u32::from(a) ^ u32::from(n)) >> (32 - len) == 0,
        (IpAddr::V6(a), IpAddr::V6(n)) if len <= 128 => len == 0 || (u128::from(a) ^ u128::from(n)) >> (128 - len) == 0,
        _ => false,
    }
}

/// The directly reached networks in Linux's `/proc/net/route`: no gateway, up, not the loopback, not the default.
pub fn onlink_v4(table: &str) -> Vec<(IpAddr, u8)> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let hex = |i: usize| f.get(i).and_then(|s| u32::from_str_radix(s, 16).ok());
            let (dest, gateway, flags, mask) = (hex(1)?, hex(2)?, hex(3)?, hex(7)?);
            // the kernel prints the address's bytes as one number in this machine's byte order
            let dest = std::net::Ipv4Addr::from(dest.to_ne_bytes());
            let len = mask.count_ones() as u8;
            (f[0] != "lo" && gateway == 0 && flags & 1 == 1 && len > 0).then_some((IpAddr::V4(dest), len))
        })
        .collect()
}

/// The same from `/proc/net/ipv6_route`: no next hop, up, not the loopback, a prefix that is not the default.
pub fn onlink_v6(table: &str) -> Vec<(IpAddr, u8)> {
    table
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let dest = u128::from_str_radix(f.first()?, 16).ok()?;
            let len = u8::from_str_radix(f.get(1)?, 16).ok()?;
            let next = u128::from_str_radix(f.get(4)?, 16).ok()?;
            let flags = u32::from_str_radix(f.get(8)?, 16).ok()?;
            let ip = std::net::Ipv6Addr::from(dest);
            (f.get(9) != Some(&"lo") && next == 0 && flags & 1 == 1 && len > 0 && !ip.is_multicast() && (ip.segments()[0] & 0xffc0) != 0xfe80)
                .then_some((IpAddr::V6(ip), len))
        })
        .collect()
}

/// What this server sees of its networks, read now.
pub fn net_view() -> NetView {
    let v4 = std::fs::read_to_string("/proc/net/route").ok();
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    let onlink = v4.map(|t| onlink_v4(&t).into_iter().chain(onlink_v6(&v6)).collect());
    let container = ["/.dockerenv", "/run/.containerenv"].iter().any(|p| std::path::Path::new(p).exists());
    NetView { onlink, container, listed: LISTED.read().clone() }
}

/// Check 1 for an address, with what this server sees now.
pub fn home_check(ip: IpAddr) -> Result<Checked, LinkError> {
    home_address(ip, &net_view(), own_address)
}

/// Whether an address is one of this machine's own: a socket can be bound to it.
pub fn own_address(ip: IpAddr) -> bool {
    std::net::UdpSocket::bind(SocketAddr::new(ip, 0)).is_ok()
}

/// Why the device does not answer like a reMarkable from the root login methods it offers, or None when it does.
pub fn not_a_remarkable(none_login: Result<&[MethodKind], ()>) -> Option<&'static str> {
    match none_login {
        Err(()) => Some("it let root in with no password, which a reMarkable does not"),
        Ok(methods) if !methods.contains(&MethodKind::Password) => Some("it offers root no password login, as a reMarkable does"),
        Ok(_) => None,
    }
}

impl Conn {
    /// Check 2, before the password: the identification was Dropbear's (`Conn::open`) and the host key the pinned
    /// one; here root's login methods are asked with "none", which sends nothing secret.
    pub async fn looks_like_a_remarkable(&mut self) -> Result<(), LinkError> {
        // what the device's SSH said is not passed on: one answer, as for no tablet at all
        let said = self.handle.authenticate_none("root").await.map_err(|e| {
            tracing::info!("tablet link: the device at the address failed the none login: {e}");
            LinkError::NoTablet
        })?;
        let methods = match &said {
            russh::client::AuthResult::Success => Err(()),
            russh::client::AuthResult::Failure { remaining_methods, .. } => Ok(&**remaining_methods),
        };
        match not_a_remarkable(methods) {
            Some(why) => {
                tracing::info!("tablet link: the device at the address does not answer like a reMarkable: {why}");
                Err(LinkError::NoTablet)
            }
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A network written as `address/length`.
    fn net(n: &str) -> (IpAddr, u8) {
        let (ip, len) = n.split_once('/').unwrap();
        (ip.parse().unwrap(), len.parse().unwrap())
    }

    fn view(nets: &[&str], container: bool) -> NetView {
        NetView { onlink: Some(nets.iter().map(|n| net(n)).collect()), container, listed: Vec::new() }
    }

    #[test]
    fn only_a_private_address_on_the_servers_own_network_takes_the_password() {
        let lan = view(&["192.168.0.0/16", "fd12:3456::/64"], false);
        let mine = |ip: IpAddr| ip == "192.168.1.2".parse::<IpAddr>().unwrap();
        let check = |ip: &str, v: &NetView| home_address(ip.parse().unwrap(), v, mine);
        assert_eq!(check("192.168.1.20", &lan), Ok(Checked::SameNetwork));
        assert_eq!(check("::ffff:192.168.1.20", &lan), Ok(Checked::SameNetwork));
        assert_eq!(check("fd12:3456::20", &lan), Ok(Checked::SameNetwork));
        // public, loopback, unspecified, Tailscale, the server itself, another private network: refused
        for bad in ["192.0.2.10", "8.8.8.8", "2001:db8::1", "127.0.0.1", "::1", "0.0.0.0", "::", "fe80::1", "192.168.1.2", "10.0.0.20", "172.16.0.2"] {
            assert!(matches!(check(bad, &lan), Err(LinkError::NotHome(_))), "{bad}");
        }
        assert_eq!(check("100.100.1.2", &lan), Err(LinkError::Tailscale));
        // link-local IPv4 is private; on no network of the server's it is refused all the same
        assert!(matches!(check("169.254.1.1", &lan), Err(LinkError::NotHome(_))));
        assert_eq!(check("169.254.1.1", &view(&["169.254.0.0/16"], false)), Ok(Checked::SameNetwork));
        // in a container (Docker's own network) or with no route table, the server cannot see the home network
        let docker = view(&["172.17.0.0/16"], true);
        assert_eq!(check("192.168.1.20", &docker), Ok(Checked::PrivateOnly));
        assert_eq!(check("172.17.0.9", &docker), Ok(Checked::SameNetwork));
        assert!(matches!(check("192.0.2.10", &docker), Err(LinkError::NotHome(_))));
        assert_eq!(check("10.0.0.20", &NetView::default()), Ok(Checked::PrivateOnly));
        assert!(matches!(check("192.168.1.2", &NetView::default()), Err(LinkError::NotHome(_))));
        // RM_HOME_NETWORKS: in a container it names the home network; anywhere, it is the only one taken
        let listed = NetView { listed: vec![net("192.168.1.0/24"), net("10.1.0.0/16")], ..view(&["172.17.0.0/16"], true) };
        assert_eq!(check("192.168.1.20", &listed), Ok(Checked::Listed));
        assert_eq!(check("::ffff:192.168.1.20", &listed), Ok(Checked::Listed));
        assert_eq!(check("10.1.0.20", &listed), Ok(Checked::Listed));
        for bad in ["10.2.0.20", "10.0.0.20", "172.17.0.9", "192.168.1.2", "100.100.1.2", "192.0.2.10"] {
            assert!(check(bad, &listed).is_err(), "{bad}");
        }
        assert!(check("10.2.0.20", &listed).unwrap_err().to_string().contains("RM_HOME_NETWORKS"));
        let lan_listed = NetView { listed: vec![net("10.1.0.0/16")], ..view(&["10.0.0.0/8"], false) };
        assert!(check("10.2.0.20", &lan_listed).is_err(), "the list narrows what the route table would take");
        assert_eq!([Checked::SameNetwork.name(), Checked::Listed.name(), Checked::PrivateOnly.name()], ["same", "listed", "unknown"]);
    }

    #[test]
    fn the_route_tables_give_the_networks_reached_directly() {
        let v4 = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                  eth0\t00000000\t0101A8C0\t0003\t0\t0\t0\t00000000\t0\t0\t0\n\
                  eth0\t0000A8C0\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n\
                  docker0\t000011AC\t00000000\t0000\t0\t0\t0\t0000FFFF\t0\t0\t0\n\
                  lo\t0000007F\t00000000\t0001\t0\t0\t0\t000000FF\t0\t0\t0\n";
        assert_eq!(onlink_v4(v4), vec![net("192.168.0.0/16")], "the default route, a down link and the loopback are left out");
        let v6 = "fd123456000000000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000001 00000000 00000001     eth0\n\
                  fe800000000000000000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000001 00000000 00000001     eth0\n\
                  00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000400 00000001 00000000 00000003     eth0\n";
        assert_eq!(onlink_v6(v6), vec![net("fd12:3456::/64")]);
        assert!(onlink_v4("").is_empty() && onlink_v6("garbage line").is_empty());
    }

    #[test]
    fn a_device_answers_like_a_remarkable_only_when_root_has_a_password_login() {
        assert_eq!(not_a_remarkable(Ok(&[MethodKind::PublicKey, MethodKind::Password])), None);
        assert!(not_a_remarkable(Ok(&[MethodKind::PublicKey])).is_some());
        assert!(not_a_remarkable(Err(())).is_some());
    }
}
