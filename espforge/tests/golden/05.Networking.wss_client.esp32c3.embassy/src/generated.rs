#![allow(dead_code, unused_variables)]
static __HOME_STORAGE: espforge_runtime::WifiStorage = espforge_runtime::WifiStorage::new();
/// Constructed devices (none yet).
pub struct Devices {}
/// Constructed services.
pub struct Services {
    pub home: espforge_runtime::WifiStation,
    pub secure_ws: espforge_runtime::WssClient,
}
impl Services {
    pub fn new() -> Self {
        let home = espforge_runtime::WifiStation::new(
            espforge_runtime::WifiConfig {
                ssid: "Wokwi-GUEST",
                password: "",
            },
            &__HOME_STORAGE,
        );
        let secure_ws = espforge_runtime::WssClient::new(
            home.stack(),
            espforge_runtime::WssClientConfig {
                rx_buffer_size: 4096u32 as usize,
                tx_buffer_size: 2048u32 as usize,
                timeout_ms: 15000u32 as u64,
            },
            true,
        );
        Self { home, secure_ws: secure_ws }
    }
}
