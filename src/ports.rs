//! TCP ports that the server listens on, and who can reach them. Read from the host's /proc,
//! because no OpenTelemetry receiver reports them.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::Path,
};

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    /// Every network that the server is on.
    All,
    Lan,
    Tailnet,
    Local,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Port {
    pub address: String,
    pub port: u16,
    pub reach: Reach,
}

/// Open ports, the most exposed first.
pub fn read(proc: &Path) -> Vec<Port> {
    let mut out: Vec<Port> = Vec::new();
    for file in ["1/net/tcp", "1/net/tcp6"] {
        let text = std::fs::read_to_string(proc.join(file)).unwrap_or_default();
        for p in text.lines().skip(1).filter_map(parse) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| (a.reach, a.port, &a.address).cmp(&(b.reach, b.port, &b.address)));
    out
}

/// One line of /proc/net/tcp{,6}. State 0A is LISTEN.
fn parse(line: &str) -> Option<Port> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if *fields.get(3)? != "0A" {
        return None;
    }
    let (address, port) = fields[1].split_once(':')?;
    // 32-bit words in the byte order of the machine, which is little-endian everywhere we run.
    let words =
        address.as_bytes().chunks(8).map(|w| u32::from_str_radix(std::str::from_utf8(w).ok()?, 16).ok()).collect::<Option<Vec<_>>>()?;
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    let ip = match bytes.len() {
        4 => IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(bytes).ok()?)),
        16 => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)).to_canonical(),
        _ => return None,
    };
    let reach = match ip {
        _ if ip.is_unspecified() => Reach::All,
        _ if ip.is_loopback() => Reach::Local,
        IpAddr::V4(a) if a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64 => Reach::Tailnet,
        IpAddr::V6(a) if a.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0] => Reach::Tailnet,
        _ => Reach::Lan,
    };
    Some(Port { address: ip.to_string(), port: u16::from_str_radix(port, 16).ok()?, reach })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listeners() {
        let p = |line| parse(line).map(|p| (p.address, p.port, p.reach));
        assert_eq!(p("0: 00000000:0016 00000000:0000 0A 0"), Some(("0.0.0.0".into(), 22, Reach::All)));
        assert_eq!(p("1: 0100007F:1F90 00000000:0000 0A 0"), Some(("127.0.0.1".into(), 8080, Reach::Local)));
        assert_eq!(p("2: 01024064:01BB 00000000:0000 0A 0"), Some(("100.64.2.1".into(), 443, Reach::Tailnet)));
        assert_eq!(p("3: 07000A0A:0050 00000000:0000 0A 0"), Some(("10.10.0.7".into(), 80, Reach::Lan)));
        assert_eq!(p("4: 00000000000000000000000000000000:0016 00:0 0A 0"), Some(("::".into(), 22, Reach::All)));
        assert_eq!(p("5: 5C117AFD0000E0A10000000001000000:01BB 00:0 0A 0").map(|p| p.2), Some(Reach::Tailnet));
        assert_eq!(p("6: 0100007F:1F90 0100007F:9999 01 0"), None);
    }
}
