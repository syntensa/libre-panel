//! This computer's addresses in the home network, for a phone that is to reach it (phones.rs):
//! which addresses are a home network's at all, which of this computer's comes first, and the
//! names it may be asked by.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether an address is of the kind a home network has: private, link-local or this computer
/// itself, and the shared range (100.64/10) Tailscale and the like give their devices. Every
/// other address is out on the internet.
pub fn at_home(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_private()
                || v4.is_link_local()
                || v4.is_loopback()
                || (a == 100 && b & 0xC0 == 64)
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6 == Ipv6Addr::LOCALHOST || first & 0xFFC0 == 0xFE80 || first & 0xFE00 == 0xFC00
        }
    }
}

/// The endings routers and mDNS put behind a computer's name at home. None of them is a
/// stranger's to register, so a page out on the internet cannot come in under one.
const HOME_ENDINGS: [&str; 5] = ["", ".local", ".lan", ".home.arpa", ".fritz.box"];

/// Whether a request's Host is this server under an address of the home network or under this
/// computer's name (`own`), on its port. Any other name may be a web page's own, led here to get
/// at what its browser reaches (DNS rebinding).
pub fn host_is_own(host: &str, port: u16, own: &str) -> bool {
    let Some((name, asked)) = host.rsplit_once(':') else {
        return false;
    };
    if asked != port.to_string() {
        return false;
    }
    if let Some(v6) = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        return v6.parse::<Ipv6Addr>().is_ok_and(|v6| at_home(v6.into()));
    }
    if let Ok(v4) = name.parse::<Ipv4Addr>() {
        return at_home(v4.into());
    }
    let name = name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase();
    if name == "localhost" {
        return true;
    }
    let own = own.to_ascii_lowercase();
    !own.is_empty()
        && (name.strip_prefix(own.as_str())).is_some_and(|ending| HOME_ENDINGS.contains(&ending))
}

/// This computer's name in the network, as a phone may type it ("" where it has none that an
/// address can hold).
pub fn own_name() -> String {
    let name = lp_services::mqtt::computer_name();
    let name = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let fits = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    match !name.is_empty() && name.bytes().all(fits) {
        true => name,
        false => String::new(),
    }
}

/// One address of this computer, and the adapter it is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    /// as the system calls it ("Ethernet", "WLAN", "enp3s0")
    pub name: String,
    pub address: Ipv4Addr,
    /// a way out of the network is known on it
    pub gateway: bool,
    /// no card in the computer: a VPN's, a virtual machine's or a container's
    pub made_up: bool,
}

/// What the names of adapters say that are no card in the computer (Windows tells them by the
/// adapter's description; Linux by where the kernel has it, and by these).
const MADE_UP: [&str; 24] = [
    "hyper-v",
    "vethernet",
    "wsl",
    "virtualbox",
    "vboxnet",
    "vmware",
    "vmnet",
    "docker",
    "podman",
    "veth",
    "virbr",
    "wireguard",
    "wintun",
    "tailscale",
    "zerotier",
    "openvpn",
    "tap-",
    "nordlynx",
    "vpn",
    "hamachi",
    "radmin",
    "anyconnect",
    "fortinet",
    "loopback",
];

/// Whether an adapter's name or description says that it is none in the computer.
fn sounds_made_up(what: &str) -> bool {
    let what = what.to_lowercase();
    MADE_UP.iter().any(|word| what.contains(word))
}

/// The addresses a phone could reach, the likeliest first: a card in the computer before what a
/// VPN or a virtual machine made, one with a way out before one without, then the one the
/// default route uses (`first`). An address the computer gave itself for want of another
/// (169.254) only where there is no other.
fn ordered(mut found: Vec<Adapter>, first: Option<Ipv4Addr>) -> Vec<Adapter> {
    found.retain(|one| at_home(one.address.into()) && !one.address.is_loopback());
    if found.iter().any(|one| !one.address.is_link_local()) {
        found.retain(|one| !one.address.is_link_local());
    }
    found.sort_by_key(|one| (one.made_up, !one.gateway, Some(one.address) != first));
    found.dedup_by_key(|one| one.address);
    found
}

/// This computer's addresses in the home network, the likeliest first. (The tests make them up:
/// LP_TEST_ADAPTERS, "WLAN=192.168.178.31;docker0=172.17.0.1", those with a card with a way out.)
pub fn here() -> Vec<Adapter> {
    if let Some(told) = lp_devices::rights::believed_var_os("LP_TEST_ADAPTERS") {
        let told = told.to_string_lossy().into_owned();
        let found = told.split(';').filter_map(|one| {
            let (name, address) = one.split_once('=')?;
            let made_up = sounds_made_up(name);
            Some(Adapter {
                name: name.to_string(),
                address: address.parse().ok()?,
                gateway: !made_up,
                made_up,
            })
        });
        return ordered(found.collect(), None);
    }
    // (the address towards the internet: a question to the routing table, nothing is sent)
    let first = crate::osinfo::local_ip().parse().ok();
    let mut found = adapters();
    if found.is_empty() {
        found.extend(first.map(|address| Adapter {
            name: String::new(),
            address,
            gateway: true,
            made_up: false,
        }));
    }
    ordered(found, first)
}

#[cfg(unix)]
fn adapters() -> Vec<Adapter> {
    let ways_out = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let mut found = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: the list is written where it is told and freed below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return found;
    }
    let mut at = list;
    while !at.is_null() {
        // SAFETY: an entry of the list, which lives until it is freed; its name ends with a
        // null, and an address of the family AF_INET is a sockaddr_in.
        let (entry, address) = unsafe {
            let entry = &*at;
            let v4 = !entry.ifa_addr.is_null()
                && i32::from((*entry.ifa_addr).sa_family) == libc::AF_INET;
            let address = v4.then(|| {
                let address = entry.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr))
            });
            (entry, address)
        };
        at = entry.ifa_next;
        let up = entry.ifa_flags & libc::IFF_UP as libc::c_uint != 0;
        let Some(address) = address.filter(|_| up) else {
            continue;
        };
        // SAFETY: as above.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.ifa_name) };
        let name = name.to_string_lossy().into_owned();
        let virtual_place = std::fs::canonicalize(format!("/sys/class/net/{name}"))
            .is_ok_and(|place| place.to_string_lossy().contains("/devices/virtual/"));
        found.push(Adapter {
            gateway: has_way_out(&ways_out, &name),
            made_up: virtual_place || sounds_made_up(&name),
            name,
            address,
        });
    }
    // SAFETY: the list getifaddrs made, freed once.
    unsafe { libc::freeifaddrs(list) };
    found
}

/// Whether /proc/net/route has a way out (a route to 0.0.0.0) on that adapter.
#[cfg(unix)]
fn has_way_out(routes: &str, name: &str) -> bool {
    routes.lines().skip(1).any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some(name) && words.next() == Some("00000000")
    })
}

#[cfg(windows)]
fn adapters() -> Vec<Adapter> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    const INCLUDE_GATEWAYS: u32 = 0x80;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    const UP: i32 = 1;
    // (PPP, "proprietary virtual" and tunnel: how VPNs name theirs)
    const TUNNELS: [u32; 3] = [23, 53, 131];
    let mut size: u32 = 16 * 1024;
    let mut buffer: Vec<u64> = Vec::new();
    let mut code = ERROR_BUFFER_OVERFLOW;
    for _ in 0..4 {
        buffer = vec![0u64; (size as usize).div_ceil(8)];
        let first = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: a buffer of the size given, which the call fills.
        code = unsafe {
            GetAdaptersAddresses(
                u32::from(AF_INET),
                INCLUDE_GATEWAYS,
                std::ptr::null(),
                first,
                &mut size,
            )
        };
        if code != ERROR_BUFFER_OVERFLOW {
            break;
        }
    }
    let mut found = Vec::new();
    if code != 0 {
        return found;
    }
    let text = |from: *const u16| {
        let mut wide = Vec::new();
        // SAFETY: a text of the filled buffer, which ends with a null.
        unsafe {
            while !from.is_null() && *from.add(wide.len()) != 0 {
                wide.push(*from.add(wide.len()));
            }
        }
        String::from_utf16_lossy(&wide)
    };
    let mut at = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    while !at.is_null() {
        // SAFETY: an entry of the filled buffer, which lives through the loop; the address of
        // the family AF_INET is a SOCKADDR_IN.
        unsafe {
            let adapter = &*at;
            at = adapter.Next;
            if adapter.OperStatus != UP {
                continue;
            }
            let (name, what) = (text(adapter.FriendlyName), text(adapter.Description));
            let made_up =
                TUNNELS.contains(&adapter.IfType) || sounds_made_up(&name) || sounds_made_up(&what);
            let mut own = adapter.FirstUnicastAddress;
            while !own.is_null() {
                let address = (*own).Address.lpSockaddr;
                if !address.is_null() && (*address).sa_family == AF_INET {
                    let v4 = (*address.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr;
                    found.push(Adapter {
                        name: name.clone(),
                        address: Ipv4Addr::from(u32::from_be(v4)),
                        gateway: !adapter.FirstGatewayAddress.is_null(),
                        made_up,
                    });
                }
                own = (*own).Next;
            }
        }
    }
    found
}

#[cfg(not(any(unix, windows)))]
fn adapters() -> Vec<Adapter> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_home_networks_addresses_are_at_home() {
        for home in [
            "10.0.0.1",
            "10.255.1.2",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.178.20",
            "169.254.3.4",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "::1",
            "fe80::1",
            "febf::1",
            "fc00::1",
            "fd12:3456::1",
            "::ffff:192.168.1.2",
        ] {
            assert!(at_home(home.parse().unwrap()), "{home}");
        }
        for out in [
            "8.8.8.8",
            "172.15.0.1",
            "172.32.0.1",
            "192.167.1.1",
            "192.169.1.1",
            "100.63.0.1",
            "100.128.0.1",
            "169.253.0.1",
            "11.0.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "::",
            "2001:db8::1",
            "fec0::1",
            "fe00::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!at_home(out.parse().unwrap()), "{out}");
        }
    }

    #[test]
    fn a_host_is_a_home_address_or_this_computers_name() {
        let own = |host: &str| host_is_own(host, 8766, "My-PC");
        for host in [
            "192.168.1.5:8766",
            "10.0.0.2:8766",
            "127.0.0.1:8766",
            "localhost:8766",
            "[::1]:8766",
            "[fe80::1]:8766",
            "my-pc:8766",
            "MY-PC.local:8766",
            "my-pc.local.:8766",
            "my-pc.fritz.box:8766",
            "my-pc.lan:8766",
        ] {
            assert!(own(host), "{host}");
        }
        for host in [
            "",
            "192.168.1.5",
            "192.168.1.5:80",
            "192.168.1.5:08766",
            "8.8.8.8:8766",
            "evil.com:8766",
            "my-pc.evil.com:8766",
            "my-pc.com:8766",
            "my-pcs:8766",
            "x.my-pc:8766",
            "192.168.1.5.evil.com:8766",
            "my-pc:8766:8766",
            "[2001:db8::1]:8766",
            "[::1:8766",
            "192.168.1.5 :8766",
            "3232235781:8766",
            "0x7f.1:8766",
        ] {
            assert!(!own(host), "{host}");
        }
        // (a computer without a name: no name fits)
        assert!(!host_is_own(":8766", 8766, "") && !host_is_own(".local:8766", 8766, ""));
    }

    fn adapter(name: &str, address: &str, gateway: bool) -> Adapter {
        Adapter {
            name: name.into(),
            address: address.parse().unwrap(),
            gateway,
            made_up: sounds_made_up(name),
        }
    }

    #[test]
    fn a_real_card_comes_before_a_vpn_and_a_virtual_machine() {
        let names = |found: Vec<Adapter>, first: &str| -> Vec<String> {
            let first = first.parse().ok();
            ordered(found, first)
                .into_iter()
                .map(|one| one.name)
                .collect()
        };
        // a VPN has the default route, WSL and VirtualBox stand first in the list
        let found = vec![
            adapter("vEthernet (WSL (Hyper-V firewall))", "172.22.96.1", false),
            adapter("VirtualBox Host-Only Network", "192.168.56.1", false),
            adapter("NordLynx", "10.5.0.2", true),
            adapter("Loopback Pseudo-Interface 1", "127.0.0.1", false),
            adapter("Ethernet 2", "169.254.10.20", false),
            adapter("WLAN", "192.168.178.31", true),
            adapter("Ethernet", "192.168.178.30", true),
            adapter("Public", "93.184.216.34", true),
        ];
        assert_eq!(
            names(found.clone(), "10.5.0.2"),
            [
                "WLAN",
                "Ethernet",
                "NordLynx",
                "vEthernet (WSL (Hyper-V firewall))",
                "VirtualBox Host-Only Network",
            ]
        );
        // of two cards the one the default route uses
        assert_eq!(names(found, "192.168.178.30")[..2], ["Ethernet", "WLAN"]);
        // a computer whose network goes through a virtual switch of its own: the one with a way out
        let switched = vec![
            adapter("vEthernet (WSL)", "172.22.96.1", false),
            adapter("vEthernet (External)", "192.168.1.9", true),
        ];
        assert_eq!(names(switched, "")[0], "vEthernet (External)");
        // nothing but an address the computer gave itself
        let alone = vec![adapter("Ethernet", "169.254.10.20", false)];
        assert_eq!(names(alone, ""), ["Ethernet"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_way_out_is_the_adapters_default_route() {
        let routes = "Iface\tDestination\tGateway\nwlan0\t00000000\t01B2A8C0\t0003\n\
                      wlan0\t00B2A8C0\t00000000\t0001\ndocker0\t000011AC\t00000000\t0001\n";
        assert!(has_way_out(routes, "wlan0"));
        assert!(!has_way_out(routes, "docker0") && !has_way_out(routes, "wlan"));
        assert!(!has_way_out("", "wlan0"));
    }

    #[test]
    fn this_computers_own_are_found() {
        // (whatever it has: each is a home's and none is the computer talking to itself)
        for one in here() {
            assert!(at_home(one.address.into()) && !one.address.is_loopback());
        }
        let name = own_name();
        assert!(name.is_empty() || host_is_own(&format!("{name}:1"), 1, &name));
    }
}
