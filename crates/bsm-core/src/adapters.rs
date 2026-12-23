//! The network adapters of this PC, and which of them belong to a VPN: its
//! address looks like one at home, but nobody at home can reach it.

use std::net::Ipv4Addr;
use windows_sys::core::PWSTR;
use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    IF_TYPE_IEEE80211, IF_TYPE_PPP, IF_TYPE_PROP_VIRTUAL, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH,
};
use windows_sys::Win32::NetworkManagement::Ndis::{
    IfOperStatusDown, IfOperStatusLowerLayerDown, IfOperStatusNotPresent,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

#[derive(Debug, Clone, Default)]
pub struct Adapter {
    /// As in Windows' own list, "Wi-Fi" for example. The user can change it.
    pub name: String,
    /// What its driver calls it.
    pub driver: String,
    /// One of Windows' `IF_TYPE_` numbers.
    pub kind: u32,
    pub addresses: Vec<Ipv4Addr>,
}

/// A VPN that people join to play together: everybody in the same network of
/// it reaches the others over the internet, without a router in the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Together {
    Radmin,
    Hamachi,
    ZeroTier,
    Tailscale,
}

impl Together {
    pub fn name(self) -> &'static str {
        match self {
            Together::Radmin => "Radmin VPN",
            Together::Hamachi => "Hamachi",
            Together::ZeroTier => "ZeroTier",
            Together::Tailscale => "Tailscale",
        }
    }
}

impl Adapter {
    fn called(&self) -> String {
        format!("{}\n{}", self.name, self.driver).to_lowercase()
    }

    pub fn together(&self) -> Option<Together> {
        let called = self.called();
        let all = [
            ("radmin", Together::Radmin),
            ("hamachi", Together::Hamachi),
            ("zerotier", Together::ZeroTier),
            ("tailscale", Together::Tailscale),
        ];
        all.into_iter().find(|(name, _)| called.contains(name)).map(|(_, vpn)| vpn)
    }

    pub fn is_wifi(&self) -> bool {
        self.kind == IF_TYPE_IEEE80211
    }

    /// Whether this address of it is one in a VPN.
    pub fn is_vpn(&self, ip: Ipv4Addr) -> bool {
        const NAMES: [&str; 8] =
            ["vpn", "tap-windows", "wintun", "wireguard", "tunnel", "nordlynx", "anyconnect", "fortinet"];
        let called = self.called();
        // Some providers are dialled from the PC (PPPoE): that is the same
        // kind of adapter, with an internet address.
        let kind = matches!(self.kind, IF_TYPE_PPP | IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL);
        self.together().is_some() || NAMES.iter().any(|name| called.contains(name)) || kind && ip.is_private()
    }
}

/// All that are connected. Empty if Windows does not say.
pub fn list() -> Vec<Adapter> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    // It can grow between two calls.
    for _ in 0..4 {
        // The entries begin with a u64.
        let mut memory = vec![0u64; size.div_ceil(8) as usize];
        let first = memory.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        size = (memory.len() * 8) as u32;
        // SAFETY: `size` is the length of the memory, in bytes.
        match unsafe { GetAdaptersAddresses(AF_INET.into(), flags, std::ptr::null(), first, &mut size) } {
            NO_ERROR => return unsafe { read(first) },
            ERROR_BUFFER_OVERFLOW => continue,
            _ => break,
        }
    }
    Vec::new()
}

/// # Safety
/// `next` is null or the first entry of what Windows wrote, all of it still there.
unsafe fn read(mut next: *const IP_ADAPTER_ADDRESSES_LH) -> Vec<Adapter> {
    let mut all = Vec::new();
    while let Some(entry) = next.as_ref() {
        next = entry.Next;
        let off = [IfOperStatusDown, IfOperStatusNotPresent, IfOperStatusLowerLayerDown];
        if off.contains(&entry.OperStatus) {
            continue;
        }
        let mut addresses = Vec::new();
        let mut unicast = entry.FirstUnicastAddress;
        while let Some(one) = unicast.as_ref() {
            unicast = one.Next;
            let socket = one.Address.lpSockaddr;
            if !socket.is_null() && (*socket).sa_family == AF_INET {
                let socket = socket.cast::<SOCKADDR_IN>().read_unaligned();
                addresses.push(Ipv4Addr::from(socket.sin_addr.S_un.S_addr.to_ne_bytes()));
            }
        }
        let (name, driver) = (text(entry.FriendlyName), text(entry.Description));
        all.push(Adapter { name, driver, kind: entry.IfType, addresses });
    }
    all
}

/// # Safety
/// `from` is null or leads to a text that ends with a 0.
unsafe fn text(from: PWSTR) -> String {
    if from.is_null() {
        return String::new();
    }
    let length = (0..).take_while(|at| *from.add(*at) != 0).count();
    String::from_utf16_lossy(std::slice::from_raw_parts(from, length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vpn_is_told_from_the_home_network() {
        const ETHERNET: u32 = 6;
        const WIFI: u32 = 71;
        let home = Ipv4Addr::new(10, 5, 0, 2);
        for (name, driver, kind, vpn) in [
            ("Wi-Fi", "Intel(R) Wi-Fi 6 AX201 160MHz", WIFI, false),
            ("Ethernet 2", "Realtek PCIe GbE Family Controller", ETHERNET, false),
            ("vEthernet (Default Switch)", "Hyper-V Virtual Ethernet Adapter", ETHERNET, false),
            ("Ethernet 5", "TAP-Windows Adapter V9", ETHERNET, true),
            ("NordLynx", "NordLynx Tunnel", IF_TYPE_PROP_VIRTUAL, true),
            ("My office", "WAN Miniport (L2TP)", IF_TYPE_PPP, true),
            ("Mullvad", "Mullvad", IF_TYPE_PROP_VIRTUAL, true),
            ("ZeroTier One [8056c2e21c000001]", "ZeroTier Virtual Port", ETHERNET, true),
        ] {
            let adapter = Adapter { name: name.into(), driver: driver.into(), kind, ..Default::default() };
            assert_eq!(adapter.is_vpn(home), vpn, "{name}");
        }
        // The provider is dialled from this PC.
        let dialled = Adapter { name: "Internet".into(), kind: IF_TYPE_PPP, ..Default::default() };
        assert!(!dialled.is_vpn(Ipv4Addr::new(51, 235, 8, 110)));
        // An address that looks like the internet, but is not.
        let driver = "LogMeIn Hamachi Virtual Ethernet Adapter".to_string();
        let hamachi = Adapter { name: "Ethernet 4".into(), driver, kind: ETHERNET, ..Default::default() };
        assert!(hamachi.is_vpn(Ipv4Addr::new(25, 1, 2, 3)));
        assert_eq!(hamachi.together(), Some(Together::Hamachi));
        assert_eq!(dialled.together(), None);
    }

    #[test]
    fn windows_tells_the_adapters() {
        let all = list();
        assert!(all.iter().any(|a| a.addresses.contains(&Ipv4Addr::LOCALHOST)), "{all:?}");
        assert!(all.iter().all(|a| !a.name.is_empty()), "{all:?}");
    }
}
