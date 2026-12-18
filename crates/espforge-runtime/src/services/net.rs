//! Shared IPv4 resolution for the network services.

use core::net::{Ipv4Addr, SocketAddrV4};

use embassy_net::Stack;
use embassy_net::dns::DnsQueryType;

/// Resolve `host` to an IPv4 socket address.
///
/// A literal IPv4 address needs no DNS. A host name takes the first IPv4
/// answer from the stack's resolver.
pub(crate) async fn resolve_ipv4(
    stack: Stack<'_>,
    host: &str,
    port: u16,
) -> Result<SocketAddrV4, ()> {
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Ok(SocketAddrV4::new(ip, port));
    }
    match stack.dns_query(host, DnsQueryType::A).await {
        Ok(addresses) => match addresses.first() {
            Some(embassy_net::IpAddress::Ipv4(v4)) => Ok(SocketAddrV4::new(*v4, port)),
            _ => Err(()),
        },
        Err(_) => Err(()),
    }
}
