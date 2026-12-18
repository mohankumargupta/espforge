//! Shared TLS stream setup for the HTTPS and secure WebSocket clients.

use embassy_net::tcp::TcpSocket;
use embedded_tls::{Aes128GcmSha256, TlsConfig, TlsConnection, TlsContext, UnsecureProvider};

use super::rng::EspRng;

/// A TLS connection over a TCP socket, using `embedded-tls`.
pub(crate) type TlsStream<'a> = TlsConnection<'a, TcpSocket<'a>, Aes128GcmSha256>;

/// Open a TLS 1.3 handshake over `socket` to `host`.
///
/// The record buffers are the caller's. This runtime has no trust store, so
/// the handshake uses `UnsecureProvider`; callers enforce the `insecure` flag
/// before reaching this point.
pub(crate) async fn open_tls<'a>(
    socket: TcpSocket<'a>,
    host: &str,
    record_read: &'a mut [u8],
    record_write: &'a mut [u8],
) -> Result<TlsStream<'a>, ()> {
    let config = TlsConfig::new().with_server_name(host);
    let mut tls = TlsConnection::<_, Aes128GcmSha256>::new(socket, record_read, record_write);
    tls.open(TlsContext::new(
        &config,
        UnsecureProvider::new::<Aes128GcmSha256>(EspRng::new()),
    ))
    .await
    .map_err(|_| ())?;
    Ok(tls)
}
