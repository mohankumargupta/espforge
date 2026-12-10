#![allow(dead_code, unused_variables)]
static __HOME_STORAGE: espforge_runtime::WifiStorage = espforge_runtime::WifiStorage::new();
static __CLIENT_STORAGE: espforge_runtime::HttpClientStorage = espforge_runtime::HttpClientStorage::new();
/// Constructed devices (none yet).
pub struct Devices {}
/// Constructed services.
pub struct Services {
    pub home: espforge_runtime::WifiStation,
    pub client: espforge_runtime::HttpClient,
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
        let client = espforge_runtime::HttpClient::new_in(
            &__CLIENT_STORAGE,
            home.stack(),
            espforge_runtime::HttpClientConfig {
                rx_buffer_size: 2048u32 as usize,
                tx_buffer_size: 1024u32 as usize,
                timeout_ms: 10000u32 as u64,
            },
        );
        Self { home, client: client }
    }
}
