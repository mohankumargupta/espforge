//! The `invariants` half of the lowering suite.

use super::support::*;
use crate::l0::diag::codes;

// ---- transactional lowering (WS-B) ---------------------------------
//
// Each case below is one mistake followed by a correct element that reuses
// the resources the failed element had already claimed. Exactly one
// diagnostic means the failed element's claims were rolled back; without
// the journal the second element reports phantom conflicts of its own.
#[test]
fn a_failed_i2c_bus_leaves_its_pins_free() {
    let src = I2C.replace(
        "  <i2c id=\"i2c0\" sda=\"6\" scl=\"7\" frequency=\"100kHz\" />\n",
        "  <i2c id=\"i2c0\" sda=\"6\" scl=\"6\" frequency=\"100kHz\" />\n\
             \x20 <i2c id=\"i2c1\" sda=\"6\" scl=\"7\" frequency=\"100kHz\" />\n",
    );
    // A second controller needs a chip that has one: esp32c3 has only
    // `I2C0`, so this rollback case runs on an esp32s3.
    let errors = lower_on("esp32s3", &src).unwrap_err();
    assert_eq!(
        errors.len(),
        1,
        "one wiring mistake, one diagnostic: {errors:#?}"
    );
    assert_eq!(errors[0].code, codes::CONFLICT_I2C_WIRING);
}

/// esp32c3 has one general-purpose controller, so a second `<spi>` cannot
/// pick another id: it is a duplicate id, refused before it claims a pin.
/// The pin rollback this case used to exercise is covered by the i2c and
/// uart cases around it.
#[test]
fn a_second_spi_controller_is_refused_before_any_pin_is_claimed() {
    let src = "# espforge\n\
            \x20 <project name=\"spi\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" miso=\"9\" mode=\"0\" />\n\
            \x20 <spi id=\"spi2\" sclk=\"10\" mosi=\"7\" miso=\"18\" mode=\"0\" />\n\
            # devices\n\
            # services\n";
    let errors = lower_src(src).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::ID_DUPLICATE);
    assert_eq!(
        errors[0].labels[0].text,
        "<spi id=\"spi2\">: `spi2` is already the id of <spi id=\"spi2\">"
    );
}

#[test]
fn failed_uart_lowering_rolls_back_its_peripheral_and_pins() {
    let src = "# espforge\n\
            \x20 <project name=\"uart\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <uart id=\"uart1\" uart=\"UART1\" tx=\"6\" rx=\"5\" />\n\
            \x20 <uart id=\"other\" uart=\"UART2\" tx=\"7\" rx=\"5\" />\n\
            \x20 <uart id=\"third\" uart=\"UART2\" tx=\"7\" rx=\"8\" />\n\
            # devices\n\
            # services\n";
    // A third port needs a chip that has one: esp32c3 has `UART0..UART1`.
    let errors = lower_on("esp32s3", src).unwrap_err();
    // `other` claimed UART2 and TX 7 before RX 5 clashed: `third` gets both
    // back, so the only problem left is the RX conflict itself.
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
    assert_eq!(
        errors[0].labels[0].text,
        "<uart id=\"uart1\"> and <uart id=\"other\"> both use GPIO5"
    );
}

#[test]
fn failed_device_lowering_rolls_back_its_aux_pins() {
    let src = "# espforge\n\
            \x20 <project name=\"tft\" />\n\
            \x20 <chip type=\"esp32c3\" />\n\
            \x20 <runtime type=\"blocking\" />\n\
            # peripherals\n\
            \x20 <spi id=\"spi2\" sclk=\"8\" mosi=\"7\" mode=\"0\" />\n\
            \x20 <gpio id=\"gpio4\" pin=\"4\" direction=\"output\" />\n\
            \x20 <gpio id=\"gpio5\" pin=\"5\" direction=\"output\" />\n\
            \x20 <gpio id=\"gpio6\" pin=\"6\" direction=\"output\" />\n\
            \x20 <gpio id=\"gpio20\" pin=\"20\" direction=\"output\" />\n\
            # devices\n\
            \x20 <ili9341 id=\"tft\" bus=\"$spi2\" cs=\"9\" dc=\"$gpio4\" reset=\"$gpio5\" />\n\
            \x20 <ili9341 id=\"lcd\" bus=\"$spi2\" cs=\"10\" dc=\"$gpio6\" reset=\"$gpio5\" />\n\
            \x20 <ili9341 id=\"third\" bus=\"$spi2\" cs=\"18\" dc=\"$gpio6\" reset=\"$gpio20\" />\n\
            # services\n";
    let errors = lower_src(src).unwrap_err();
    // `lcd` claimed DC 6 before its RESET clashed with `tft`; `third` can
    // use DC 6, so the display after the broken one is not blamed too.
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, codes::CONFLICT_PIN);
    assert_eq!(
        errors[0].labels[0].text,
        "<ili9341 id=\"tft\"> and <ili9341 id=\"lcd\"> both use GPIO5"
    );
}
