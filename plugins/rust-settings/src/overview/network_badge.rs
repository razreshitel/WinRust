use crate::net::Adapter;
use windows_sys::Win32::NetworkManagement::IpHelper::GetBestInterface;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NetworkBadge {
    Ethernet { limited: bool },
    Wifi { limited: bool },
    Offline,
    Unknown,
}

impl NetworkBadge {
    pub(crate) fn glyph(self) -> &'static str {
        match self {
            Self::Ethernet { .. } => "\u{E839}",
            Self::Wifi { .. } => "\u{E701}",
            Self::Offline => "\u{F384}",
            Self::Unknown => "\u{E774}",
        }
    }

    pub(crate) fn limited(self) -> bool {
        matches!(self, Self::Ethernet { limited: true } | Self::Wifi { limited: true } | Self::Offline)
    }
}

#[derive(Clone, Copy)]
struct Link {
    index: u32,
    wifi: bool,
    up: bool,
    internet: Option<bool>,
}

fn choose(links: &[Link], route: Option<u32>) -> NetworkBadge {
    let from = |wifi, limited| if wifi { NetworkBadge::Wifi { limited } } else { NetworkBadge::Ethernet { limited } };
    if let Some(link) = links.iter().find(|l| l.up && Some(l.index) == route) {
        return from(link.wifi, link.internet == Some(false));
    }
    let mut up = links.iter().filter(|l| l.up);
    let Some(first) = up.next() else {
        return if route.is_none() && !links.is_empty() { NetworkBadge::Offline } else { NetworkBadge::Unknown };
    };
    // Virtual routes are not physical links.
    let mut preferred = links.iter().filter(|l| l.up && l.internet == Some(true));
    if let Some(first) = preferred.next() {
        return if preferred.all(|l| l.wifi == first.wifi) { from(first.wifi, false) } else { NetworkBadge::Unknown };
    }
    let mut limited = first.internet == Some(false);
    for link in up {
        if link.wifi != first.wifi { return NetworkBadge::Unknown; }
        limited &= link.internet == Some(false);
    }
    from(first.wifi, limited)
}

pub(super) fn read(adapters: &[Adapter]) -> NetworkBadge {
    let mut index = 0;
    let route = (unsafe { GetBestInterface(0, &mut index) } == 0).then_some(index);
    let links: Vec<_> = adapters.iter().map(|a| Link { index: a.if_index, wifi: a.wifi, up: a.up, internet: a.internet }).collect();
    choose(&links, route)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(index: u32, wifi: bool, up: bool, internet: Option<bool>) -> Link { Link { index, wifi, up, internet } }

    #[test]
    fn physical_default_route_selects_correct_type() {
        let links = [link(14, false, true, Some(true)), link(9, true, true, Some(true))];
        assert_eq!(choose(&links, Some(14)), NetworkBadge::Ethernet { limited: false });
        assert_eq!(choose(&links, Some(9)), NetworkBadge::Wifi { limited: false });
        assert_eq!(choose(&links, Some(99)), NetworkBadge::Unknown);
    }

    #[test]
    fn virtual_route_uses_unambiguous_physical_link() {
        let links = [link(14, false, false, Some(false)), link(9, true, true, None)];
        assert_eq!(choose(&links, Some(99)), NetworkBadge::Wifi { limited: false });
        let links = [link(14, false, true, Some(true)), link(9, true, true, Some(false))];
        assert_eq!(choose(&links, Some(99)), NetworkBadge::Ethernet { limited: false });
    }

    #[test]
    fn disconnected_and_unknown_do_not_claim_ethernet() {
        let links = [link(14, false, false, Some(false)), link(9, true, false, None)];
        assert_eq!(choose(&links, None), NetworkBadge::Offline);
        assert_eq!(choose(&links, Some(99)), NetworkBadge::Unknown);
        assert_eq!(choose(&[], None), NetworkBadge::Unknown);
        let links = [link(9, true, true, Some(false))];
        assert_eq!(choose(&links, Some(9)), NetworkBadge::Wifi { limited: true });
    }

    #[test]
    fn glyphs_match_native_link_icons() {
        assert_eq!(NetworkBadge::Ethernet { limited: false }.glyph(), "\u{E839}");
        assert_eq!(NetworkBadge::Wifi { limited: false }.glyph(), "\u{E701}");
        assert_eq!(NetworkBadge::Offline.glyph(), "\u{F384}");
        assert_eq!(NetworkBadge::Unknown.glyph(), "\u{E774}");
        assert!(NetworkBadge::Ethernet { limited: true }.limited());
        assert!(!NetworkBadge::Unknown.limited());
    }
}
