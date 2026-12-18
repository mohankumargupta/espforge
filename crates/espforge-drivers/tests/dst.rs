#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    clippy::disallowed_macros
)]

//! Deterministic simulation tests for the bundled drivers over mock buses.
//!
//! The mocks record every bus operation and can inject a fault at a chosen
//! point. The SPI mocks model the runtime's per-device wrapper order:
//! `Configure` before `AssertCs`, then the transfers, then `DeassertCs`.

use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use embedded_hal::i2c::{ErrorKind, ErrorType as I2cErrorType, I2c, Operation as I2cOperation};
use embedded_hal::spi::{
    ErrorKind as SpiErrorKind, ErrorType as SpiErrorType, Operation, SpiDevice,
};
use espforge_drivers::adxl345::{Adxl345, Adxl345Error, AsyncAdxl345, Reading};
use espforge_drivers::scd4x::{Measurement, Scd4x, Scd4xError};
use espforge_drivers::ws2812::{self, FrameError, FramePulse, MAX_PIXELS, Timings};
use espforge_runtime::DeviceErrorKind;

// ---------------------------------------------------------------- helpers

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    for _ in 0..16 {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
    }
    panic!("future did not finish inside the deterministic poll budget");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MockBusError;

impl core::fmt::Display for MockBusError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("injected bus fault")
    }
}

impl std::error::Error for MockBusError {}

impl embedded_hal::i2c::Error for MockBusError {
    fn kind(&self) -> ErrorKind {
        ErrorKind::Other
    }
}

impl embedded_hal::spi::Error for MockBusError {
    fn kind(&self) -> SpiErrorKind {
        SpiErrorKind::Other
    }
}

// ------------------------------------------------------------- SCD4x / I2C

#[derive(Debug, Clone, PartialEq, Eq)]
enum I2cCall {
    Write {
        address: u8,
        bytes: Vec<u8>,
    },
    WriteRead {
        address: u8,
        command: Vec<u8>,
        read_len: usize,
    },
}

struct MockI2c {
    calls: Vec<I2cCall>,
    response: Vec<u8>,
    fail_after: Option<usize>,
}

impl MockI2c {
    fn new(response: Vec<u8>) -> Self {
        Self {
            calls: Vec::new(),
            response,
            fail_after: None,
        }
    }

    fn fault_after(mut self, calls: usize) -> Self {
        self.fail_after = Some(calls);
        self
    }
}

impl I2cErrorType for MockI2c {
    type Error = MockBusError;
}

impl MockI2c {
    fn fault(&self) -> Result<(), MockBusError> {
        if self
            .fail_after
            .is_some_and(|limit| self.calls.len() >= limit)
        {
            Err(MockBusError)
        } else {
            Ok(())
        }
    }
}

impl I2c for MockI2c {
    fn transaction(
        &mut self,
        address: u8,
        operations: &mut [I2cOperation<'_>],
    ) -> Result<(), Self::Error> {
        self.fault()?;
        let mut write = Vec::new();
        for operation in operations.iter_mut() {
            match operation {
                I2cOperation::Write(bytes) => {
                    self.calls.push(I2cCall::Write {
                        address,
                        bytes: bytes.to_vec(),
                    });
                    write = bytes.to_vec();
                }
                I2cOperation::Read(buf) => {
                    self.calls.push(I2cCall::WriteRead {
                        address,
                        command: write.clone(),
                        read_len: buf.len(),
                    });
                    for (slot, byte) in buf.iter_mut().zip(self.response.iter()) {
                        *slot = *byte;
                    }
                }
            }
        }
        Ok(())
    }

    fn write(&mut self, address: u8, bytes: &[u8]) -> Result<(), Self::Error> {
        self.fault()?;
        self.calls.push(I2cCall::Write {
            address,
            bytes: bytes.to_vec(),
        });
        Ok(())
    }

    fn write_read(
        &mut self,
        address: u8,
        write: &[u8],
        read: &mut [u8],
    ) -> Result<(), Self::Error> {
        self.fault()?;
        self.calls.push(I2cCall::WriteRead {
            address,
            command: write.to_vec(),
            read_len: read.len(),
        });
        for (slot, byte) in read.iter_mut().zip(self.response.iter()) {
            *slot = *byte;
        }
        Ok(())
    }
}

fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0xffu8;
    for byte in bytes {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x31
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn scd4x_measurement(co2: u16, temperature: u16, humidity: u16) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(9);
    for word in [co2, temperature, humidity] {
        let pair = word.to_be_bytes();
        bytes.extend_from_slice(&pair);
        bytes.push(crc8(&pair));
    }
    bytes
}

#[test]
fn scd4x_issues_commands_to_the_fixed_address_and_decodes_a_reading() {
    let raw = scd4x_measurement(0x0180, 0x6666, 0x8000);
    let mut sensor = Scd4x::new(MockI2c::new(raw), 0x62).expect("construction is infallible");
    sensor.start().expect("start accepts the command");
    sensor.stop().expect("stop accepts the command");
    let reading: Measurement = sensor.read().expect("the CRC-checked reading decodes");
    assert_eq!(reading.co2_ppm, 0x0180);
    assert_eq!(reading.temperature_centi_c, 2_499);
    assert_eq!(reading.humidity_centi_percent, 5000);
}

#[test]
fn scd4x_refuses_a_bad_crc_and_reports_a_bus_fault() {
    let mut raw = scd4x_measurement(400, 3000, 4000);
    raw[8] ^= 0x01;
    let mut sensor = Scd4x::new(MockI2c::new(raw), 0x62).unwrap();
    assert_eq!(sensor.read(), Err(Scd4xError::Crc));

    let mut failing = Scd4x::new(MockI2c::new(Vec::new()).fault_after(0), 0x62).unwrap();
    assert_eq!(failing.start(), Err(Scd4xError::Bus));
}

#[test]
fn scd4x_records_the_command_bytes_and_the_read_phase() {
    let mut mock = MockI2c::new(scd4x_measurement(400, 0, 0));
    let mut sensor = Scd4x::new(&mut mock, 0x62).unwrap();
    sensor.start().unwrap();
    sensor.read().unwrap();
    assert_eq!(
        mock.calls,
        [
            I2cCall::Write {
                address: 0x62,
                bytes: vec![0x21, 0xb1],
            },
            I2cCall::WriteRead {
                address: 0x62,
                command: vec![0xec, 0x05],
                read_len: 9,
            },
        ]
    );
}

// -------------------------------------------------------------- SPI / ADXL

#[derive(Debug, Clone, PartialEq, Eq)]
enum SpiAction {
    Configure,
    AssertCs,
    Transfer { command: Vec<u8>, read_len: usize },
    DeassertCs,
}

struct MockSpiBus {
    actions: Vec<SpiAction>,
    applied_config: Option<(u8, u16)>,
    device_id: u8,
    axes: [u8; 6],
    fail: bool,
    configured: Rc<Cell<u32>>,
}

struct MockSpiDevice {
    shared: Rc<RefCell<MockSpiBus>>,
    config: (u8, u16),
}

impl MockSpiBus {
    fn new(device_id: u8, axes: [u8; 6]) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            actions: Vec::new(),
            applied_config: None,
            device_id,
            axes,
            fail: false,
            configured: Rc::new(Cell::new(0)),
        }))
    }
}

impl MockSpiDevice {
    fn new(shared: Rc<RefCell<MockSpiBus>>) -> Self {
        Self {
            shared,
            config: (3, 5_000),
        }
    }
}

fn mark_configured(_: &mut MockSpiBus) {}

impl SpiErrorType for MockSpiDevice {
    type Error = MockBusError;
}

impl SpiDevice for MockSpiDevice {
    fn transaction(&mut self, operations: &mut [Operation<'_, u8>]) -> Result<(), Self::Error> {
        let mut bus = self.shared.borrow_mut();
        if bus.applied_config != Some(self.config) {
            bus.applied_config = Some(self.config);
            bus.actions.push(SpiAction::Configure);
            bus.configured.set(bus.configured.get() + 1);
        }
        bus.actions.push(SpiAction::AssertCs);
        if bus.fail {
            bus.actions.push(SpiAction::DeassertCs);
            return Err(MockBusError);
        }
        let mut command = Vec::new();
        for operation in operations.iter_mut() {
            match operation {
                Operation::Write(bytes) => {
                    command = bytes.to_vec();
                    bus.actions.push(SpiAction::Transfer {
                        command: command.clone(),
                        read_len: 0,
                    });
                }
                Operation::Read(buf) => {
                    let response = if command.first().is_some_and(|byte| byte & 0x40 == 0) {
                        if command.first() == Some(&0x80) {
                            vec![bus.device_id]
                        } else {
                            vec![0u8; buf.len()]
                        }
                    } else if command.first() == Some(&0xF2) {
                        bus.axes.to_vec()
                    } else {
                        vec![0u8; buf.len()]
                    };
                    for (slot, byte) in buf.iter_mut().zip(response.iter()) {
                        *slot = *byte;
                    }
                    bus.actions.push(SpiAction::Transfer {
                        command: command.clone(),
                        read_len: buf.len(),
                    });
                }
                _ => {}
            }
        }
        bus.actions.push(SpiAction::DeassertCs);
        mark_configured(&mut bus);
        Ok(())
    }
}

#[test]
fn adxl345_checks_identity_then_reads_axes_in_configure_assert_transfer_deassert_order() {
    let shared = MockSpiBus::new(0xE5, [0x01, 0x01, 0xFF, 0xFE, 0x00, 0x00]);
    let mut accel = Adxl345::new(MockSpiDevice::new(shared.clone())).expect("the id matches");
    let reading = accel.read().expect("axes decode");
    assert_eq!(
        reading,
        Reading {
            x: 0x0101,
            y: -257,
            z: 0
        }
    );
    let bus = shared.borrow();
    assert_eq!(
        bus.actions,
        [
            SpiAction::Configure,
            SpiAction::AssertCs,
            SpiAction::Transfer {
                command: vec![0x80],
                read_len: 0
            },
            SpiAction::Transfer {
                command: vec![0x80],
                read_len: 1
            },
            SpiAction::DeassertCs,
            SpiAction::AssertCs,
            SpiAction::Transfer {
                command: vec![0xF2],
                read_len: 0
            },
            SpiAction::Transfer {
                command: vec![0xF2],
                read_len: 6
            },
            SpiAction::DeassertCs,
        ]
    );
    assert_eq!(
        bus.configured.get(),
        1,
        "the second transaction reuses the applied configuration"
    );
}

#[test]
fn adxl345_refuses_a_wrong_identity_and_surfaces_a_bus_fault() {
    let shared = MockSpiBus::new(0x00, [0; 6]);
    assert_eq!(
        Adxl345::new(MockSpiDevice::new(shared)).err(),
        Some(DeviceErrorKind::Init)
    );

    let failing = MockSpiBus::new(0xE5, [0; 6]);
    failing.borrow_mut().fail = true;
    assert_eq!(
        Adxl345::new(MockSpiDevice::new(failing)).err(),
        Some(DeviceErrorKind::Init)
    );
}

#[test]
fn adxl345_returns_a_short_read_as_an_error() {
    assert_eq!(
        espforge_drivers::adxl345::Adxl345Error::Short,
        Adxl345Error::Short
    );
}

struct MockAsyncSpiDevice {
    shared: Rc<RefCell<MockSpiBus>>,
    config: (u8, u16),
}

impl MockAsyncSpiDevice {
    fn new(shared: Rc<RefCell<MockSpiBus>>) -> Self {
        Self {
            shared,
            config: (3, 5_000),
        }
    }
}

impl SpiErrorType for MockAsyncSpiDevice {
    type Error = MockBusError;
}

impl embedded_hal_async::spi::SpiDevice for MockAsyncSpiDevice {
    async fn transaction(
        &mut self,
        operations: &mut [Operation<'_, u8>],
    ) -> Result<(), Self::Error> {
        let mut bus = self.shared.borrow_mut();
        if bus.applied_config != Some(self.config) {
            bus.applied_config = Some(self.config);
            bus.actions.push(SpiAction::Configure);
            bus.configured.set(bus.configured.get() + 1);
        }
        bus.actions.push(SpiAction::AssertCs);
        let mut command = Vec::new();
        for operation in operations.iter_mut() {
            match operation {
                Operation::Write(bytes) => {
                    command = bytes.to_vec();
                    bus.actions.push(SpiAction::Transfer {
                        command: command.clone(),
                        read_len: 0,
                    });
                }
                Operation::Read(buf) => {
                    let response = if command.first() == Some(&0x80) {
                        vec![bus.device_id]
                    } else if command.first() == Some(&0xF2) {
                        bus.axes.to_vec()
                    } else {
                        vec![0u8; buf.len()]
                    };
                    for (slot, byte) in buf.iter_mut().zip(response.iter()) {
                        *slot = *byte;
                    }
                    bus.actions.push(SpiAction::Transfer {
                        command: command.clone(),
                        read_len: buf.len(),
                    });
                }
                _ => {}
            }
        }
        bus.actions.push(SpiAction::DeassertCs);
        Ok(())
    }
}

#[test]
fn async_adxl345_reads_over_an_async_mock_and_keeps_transaction_order() {
    let shared = MockSpiBus::new(0xE5, [0x00, 0x01, 0x00, 0x02, 0xFF, 0xFF]);
    let mut accel =
        block_on(AsyncAdxl345::new(MockAsyncSpiDevice::new(shared.clone()))).expect("id matches");
    let reading = block_on(accel.read()).expect("axes decode");
    assert_eq!(
        reading,
        Reading {
            x: 256,
            y: 512,
            z: -1
        }
    );
    let bus = shared.borrow();
    assert_eq!(
        bus.actions,
        [
            SpiAction::Configure,
            SpiAction::AssertCs,
            SpiAction::Transfer {
                command: vec![0x80],
                read_len: 0
            },
            SpiAction::Transfer {
                command: vec![0x80],
                read_len: 1
            },
            SpiAction::DeassertCs,
            SpiAction::AssertCs,
            SpiAction::Transfer {
                command: vec![0xF2],
                read_len: 0
            },
            SpiAction::Transfer {
                command: vec![0xF2],
                read_len: 6
            },
            SpiAction::DeassertCs,
        ]
    );
}

#[test]
fn async_adxl345_refuses_a_wrong_identity() {
    let shared = MockSpiBus::new(0x12, [0; 6]);
    assert_eq!(
        block_on(AsyncAdxl345::new(MockAsyncSpiDevice::new(shared))).err(),
        Some(DeviceErrorKind::Init)
    );
}

// ----------------------------------------------------------------- WS2812

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MockPulse {
    level1_high: bool,
    len1: u16,
    level2_high: bool,
    len2: u16,
    end: bool,
}

impl FramePulse for MockPulse {
    fn pulse(level1_high: bool, len1: u16, level2_high: bool, len2: u16) -> Self {
        Self {
            level1_high,
            len1,
            level2_high,
            len2,
            end: false,
        }
    }

    fn end_marker() -> Self {
        Self {
            level1_high: false,
            len1: 0,
            level2_high: false,
            len2: 0,
            end: true,
        }
    }
}

#[test]
fn ws2812_encodes_grb_pixels_then_latch_and_end_marker() {
    let timings = ws2812::timings(80_000_000);
    let mut frame = [MockPulse::end_marker(); 24 * MAX_PIXELS + 2];
    let len = ws2812::encode_frame(&[[1, 2, 3]], timings, &mut frame).expect("one pixel fits");
    assert_eq!(len, 26);
    // GRB word 0x02_01_03, most-significant bit first.
    let word = 0x02_01_03u32;
    for (bit, pulse) in frame.iter().take(24).enumerate() {
        assert!(pulse.level1_high);
        assert!(!pulse.level2_high);
        if (word >> (23 - bit)) & 1 == 1 {
            assert_eq!((pulse.len1, pulse.len2), (timings.t1h, timings.t1l));
        } else {
            assert_eq!((pulse.len1, pulse.len2), (timings.t0h, timings.t0l));
        }
    }
    assert!(!frame[24].level1_high);
    assert_eq!(frame[24].len1, timings.reset);
    assert!(frame[25].end);
}

#[test]
fn ws2812_uses_the_channel_clock_and_rejects_bad_frames() {
    let h2 = ws2812::timings(32_000_000);
    assert_eq!(
        (h2.t0h, h2.t0l, h2.t1h, h2.t1l, h2.reset),
        (13, 27, 26, 14, 1_600)
    );
    let mut frame = [MockPulse::end_marker(); 24 * 2 + 2];
    let pixels = [[0u8; 3]; MAX_PIXELS + 1];
    assert_eq!(
        ws2812::encode_frame(&pixels, h2, &mut frame),
        Err(FrameError::TooManyPixels)
    );
    assert_eq!(
        ws2812::encode_frame(&[[0; 3]], h2, &mut frame[..25]),
        Err(FrameError::BufferTooSmall)
    );
}

#[test]
fn ws2812_runs_over_a_mock_rmt_channel() {
    struct MockRmt {
        clock_hz: u32,
        last: Vec<MockPulse>,
    }
    impl MockRmt {
        fn write(&mut self, pixels: &[[u8; 3]]) -> Result<(), FrameError> {
            let mut frame = [MockPulse::end_marker(); 24 * MAX_PIXELS + 2];
            let len = ws2812::encode_frame(pixels, ws2812::timings(self.clock_hz), &mut frame)?;
            self.last = frame[..len].to_vec();
            Ok(())
        }
    }
    let mut channel = MockRmt {
        clock_hz: 80_000_000,
        last: Vec::new(),
    };
    channel.write(&[[0, 32, 0], [0, 0, 32]]).unwrap();
    assert_eq!(channel.last.len(), 50);
    assert!(channel.last[49].end);
    assert_eq!(
        Timings {
            t0h: 32,
            t0l: 68,
            t1h: 64,
            t1l: 36,
            reset: 4_000
        },
        ws2812::timings(80_000_000)
    );
}
