//! The data a lowered `<wifi_station>` carries.
//!
//! The element that reads the attributes and reports the diagnostics lives in
//! `espforge-elements`; the two values it produces are data.

use crate::model::Ident;

/// The password as the generated Rust writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Password {
    /// An open network: the runtime sees an empty password.
    Open,
    /// A literal, compiled into the firmware verbatim.
    Literal(String),
}

/// One lowered `<wifi_station>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiStationService {
    pub id: Ident,
    /// The `<wifi>` radio it rides on.
    pub radio: Ident,
    pub ssid: String,
    pub password: Password,
}
