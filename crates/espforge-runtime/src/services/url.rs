//! Shared URL authority parsing.

/// Split the part after the scheme (`host[:port]/path`) into its parts.
///
/// `default_port` fills in the port when the URL omits one. An empty host or an
/// unparsable port is refused, not defaulted.
pub(crate) fn parse_authority_url(rest: &str, default_port: u16) -> Option<(&str, u16, &str)> {
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return None;
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => {
            if host.is_empty() {
                return None;
            }
            let port = port.parse().ok()?;
            Some((host, port, path))
        }
        None => Some((authority, default_port, path)),
    }
}
