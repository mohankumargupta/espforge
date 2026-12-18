#![allow(dead_code, unused_variables)]

static __HOME_STORAGE: espforge_runtime::WifiStorage = espforge_runtime::WifiStorage::new();

#[doc = " Constructed devices (none yet)."]
pub struct Devices {}

#[doc = " Constructed services."]
pub struct Services {
    pub home: espforge_runtime::WifiStation,
}

impl Services {
    pub fn new() -> Self {
        let home = espforge_runtime::WifiStation::new(espforge_runtime::WifiConfig { ssid: "Wokwi-GUEST", password: "" }, &__HOME_STORAGE);
        Self {
            home,
        }
    }
}
