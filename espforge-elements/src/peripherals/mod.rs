//! Elements that live in `# peripherals`: hardware the chip provides.
//!
//! `i2c` and `spi` are declared in `espforge-schema/src/peripherals.kdl` and
//! lowered by `recipe`. `uart` and `rmt` stay hand-written: each needs
//! single-class behaviour (a second naming route and framing for UART, a
//! cap-derived clock and channel-slot pool for RMT) that the catalogue
//! deliberately does not encode. The reasons are recorded at the end of
//! Phase 3 in `revised-espforge-elements.md`.

pub mod gpio;
pub mod recipe;
pub mod reserve;
pub mod rmt;
pub mod uart;
pub mod wifi;

/// A `frequency=` value like `100kHz`, `1MHz` or `400000Hz` -> kHz; anything
/// else is told off. `tag` is the element name used in the diagnostics (`i2c`,
/// `spi`).
///
/// The three spellings match `driver.rs`'s documentation: a manifest may write
/// `frequency "40000kHz"` or `"40MHz"` and both mean the same clock.
pub(crate) fn parse_khz(raw: &str, tag: &str, id: &str) -> Result<u32, String> {
    let t = raw.trim().to_ascii_lowercase();
    let split = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let n: u32 = num.parse().map_err(|_| {
        format!("<{tag} id=\"{id}\"> frequency=\"{raw}\" is not a frequency: use e.g. `100kHz`")
    })?;
    match unit.trim() {
        "khz" => Ok(n),
        "mhz" => Ok(n.saturating_mul(1_000)),
        "hz" => {
            if n == 0 || n % 1_000 != 0 {
                return Err(format!(
                    "<{tag} id=\"{id}\"> frequency=\"{raw}\" is not a whole number of kHz: use \
                     a multiple of 1000Hz, or `kHz`/`MHz`"
                ));
            }
            Ok(n / 1_000)
        }
        other => Err(format!(
            "<{tag} id=\"{id}\"> frequency=\"{raw}\" unit `{other}` is not supported: use `kHz`, `MHz` or `Hz`"
        )),
    }
}

/// A `frequency=` value like `50Hz`, `24kHz` or `40MHz` -> Hz.
///
/// `parse_khz` rejects a period that is not a whole number of kHz, which is
/// right for a bus clock and wrong for PWM: a servo runs at 50Hz.
pub(crate) fn parse_hz(raw: &str, tag: &str, id: &str) -> Result<u32, String> {
    let t = raw.trim().to_ascii_lowercase();
    let split = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let n: u32 = num.parse().map_err(|_| {
        format!("<{tag} id=\"{id}\"> frequency=\"{raw}\" is not a frequency: use e.g. `50Hz`")
    })?;
    match unit.trim() {
        "hz" => Ok(n),
        "khz" => Ok(n.saturating_mul(1_000)),
        "mhz" => Ok(n.saturating_mul(1_000_000)),
        other => Err(format!(
            "<{tag} id=\"{id}\"> frequency=\"{raw}\" unit `{other}` is not supported: use `Hz`, `kHz` or `MHz`"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pwm_period_keeps_its_hertz() {
        assert_eq!(parse_hz("50Hz", "ledc", "servo"), Ok(50));
        assert_eq!(parse_hz("24kHz", "ledc", "leds"), Ok(24_000));
        assert_eq!(parse_hz("1MHz", "ledc", "leds"), Ok(1_000_000));
        assert!(parse_hz("0Hz", "ledc", "leds").is_ok());
        assert!(parse_hz("24miles", "ledc", "leds").is_err());
    }

    #[test]
    fn the_three_spellings_are_the_same_clock() {
        assert_eq!(parse_khz("100kHz", "spi", "spi2"), Ok(100));
        assert_eq!(parse_khz("40MHz", "spi", "spi2"), Ok(40_000));
        assert_eq!(parse_khz("40000kHz", "spi", "spi2"), Ok(40_000));
        assert_eq!(parse_khz("400000Hz", "spi", "spi2"), Ok(400));
    }

    #[test]
    fn hz_must_be_a_whole_number_of_khz() {
        assert!(parse_khz("0Hz", "spi", "spi2").is_err());
        assert!(parse_khz("1500Hz", "spi", "spi2").is_err());
        assert!(parse_khz("100miles", "spi", "spi2").is_err());
    }
}
