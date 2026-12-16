#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    clippy::disallowed_macros
)]

//! Deterministic simulation tests for the target-free runtime pieces.
//!
//! Everything here polls futures by hand: there is no executor, no sleeping
//! and no real socket. A mock byte stream injects read/write faults and the
//! clock uses explicit monotonic readings, so every outcome is reproducible.

use core::cell::Cell;
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};
use std::rc::Rc;

use embedded_io_async::{ErrorType, Read, Write};
use espforge_runtime::{
    Anchor, AsyncDeferred, AsyncDeferredInit, Clock, ClockError, Deferred, DeferredInit,
    DeviceError, DeviceErrorKind, FilterRule, FilteredLogger, HttpClientStorage, MessageType,
    NotReady, SECONDS_PER_ERA, UnixTime, WsError, WsSession, era_for, era_start_unix, ws_proto,
};
use log::{Level, LevelFilter, Log, Metadata, Record};

// ---------------------------------------------------------------- helpers

fn poll_once<F: Future>(future: core::pin::Pin<&mut F>) -> Poll<F::Output> {
    let waker = Waker::noop();
    let mut cx = Context::from_waker(waker);
    future.poll(&mut cx)
}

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

/// A byte stream that records writes and can fail on demand.
struct MockStream {
    input: Vec<u8>,
    output: Vec<u8>,
    fail_read: bool,
    fail_write: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MockIoError;

impl core::fmt::Display for MockIoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("injected mock IO fault")
    }
}

impl std::error::Error for MockIoError {}

impl embedded_io_async::Error for MockIoError {
    fn kind(&self) -> embedded_io_async::ErrorKind {
        embedded_io_async::ErrorKind::Other
    }
}

impl ErrorType for MockStream {
    type Error = MockIoError;
}

impl Read for MockStream {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        if self.fail_read {
            return Err(MockIoError);
        }
        let count = self.input.len().min(buf.len());
        buf[..count].copy_from_slice(&self.input[..count]);
        self.input.drain(..count);
        Ok(count)
    }
}

impl Write for MockStream {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        if self.fail_write {
            return Err(MockIoError);
        }
        self.output.extend_from_slice(buf);
        Ok(buf.len())
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        if self.fail_write {
            return Err(MockIoError);
        }
        Ok(())
    }
}

fn server_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x80 | opcode];
    assert!(payload.len() < 126, "test frame fits the short length form");
    frame.push(payload.len() as u8);
    frame.extend_from_slice(payload);
    frame
}

// ------------------------------------------------------- HttpClientStorage

#[test]
fn slot_storage_takes_free_slots_and_queues_when_all_are_busy() {
    let storage = HttpClientStorage::<2>::new();
    let mut first = pin!(storage.acquire_slot());
    let Poll::Ready(first_guard) = poll_once(first.as_mut()) else {
        panic!("the first free slot is acquired at once");
    };
    let mut second = pin!(storage.acquire_slot());
    let Poll::Ready(second_guard) = poll_once(second.as_mut()) else {
        panic!("the second free slot is acquired at once");
    };

    let mut third = pin!(storage.acquire_slot());
    assert!(
        poll_once(third.as_mut()).is_pending(),
        "a request queues while every slot is busy"
    );
    drop(first_guard);
    assert!(
        poll_once(third.as_mut()).is_ready(),
        "freeing a slot wakes the queued request"
    );
    drop(second_guard);
}

#[test]
fn slot_storage_repeated_polling_is_idempotent() {
    let storage = HttpClientStorage::<1>::new();
    let mut first = pin!(storage.acquire_slot());
    let Poll::Ready(first_guard) = poll_once(first.as_mut()) else {
        panic!("the only slot is free");
    };
    let mut waiter = pin!(storage.acquire_slot());
    assert!(poll_once(waiter.as_mut()).is_pending());
    assert!(
        poll_once(waiter.as_mut()).is_pending(),
        "polling a contended slot again does not hand out the same slot"
    );
    drop(first_guard);
    for _ in 0..2 {
        if poll_once(waiter.as_mut()).is_ready() {
            return;
        }
    }
    panic!("slot was never released after its guard was dropped");
}

// ------------------------------------------------------------ ws_proto/session

#[test]
fn ws_proto_parses_urls_headers_and_status_lines() {
    assert_eq!(
        ws_proto::parse_ws_url("ws://echo.local:8080/ws", 80, false),
        Ok(("echo.local", 8080, "/ws"))
    );
    assert_eq!(
        ws_proto::parse_ws_url("ws://echo.local/ws", 80, false),
        Ok(("echo.local", 80, "/ws"))
    );
    assert_eq!(
        ws_proto::parse_ws_url("wss://example.com", 443, true),
        Ok(("example.com", 443, "/"))
    );
    assert_eq!(
        ws_proto::parse_ws_url("http://example.com/", 80, false),
        Err(WsError::BadUrl)
    );
    assert_eq!(
        ws_proto::status_code("HTTP/1.1 101 Switching Protocols\r\n"),
        Some(101)
    );
    let mut host_buf = [0u8; 96];
    assert_eq!(
        ws_proto::host_header("example.com", 8080, 80, &mut host_buf),
        "example.com:8080"
    );
    let headers: Vec<(&str, &str)> =
        ws_proto::Headers::new("HTTP/1.1 101 OK\r\nUpgrade: websocket\r\n\r\n").collect();
    assert_eq!(headers, [("Upgrade", "websocket")]);
}

#[test]
fn a_session_frames_text_and_receives_server_frames_over_a_mock_stream() {
    let stream = MockStream {
        input: server_frame(0x1, b"pong"),
        output: Vec::new(),
        fail_read: false,
        fail_write: false,
    };
    let mut session = WsSession::over_stream(stream, 32);
    block_on(session.send_text("hi")).expect("text frame is written");
    let mut rx = [0u8; 32];
    let message = block_on(session.recv(&mut rx)).expect("server frame is read");
    assert_eq!(message.message_type, MessageType::Text);
    assert_eq!(message.payload, b"pong");
}

#[test]
fn session_fault_injection_reports_socket_and_frame_errors() {
    let mut failing_write = WsSession::over_stream(
        MockStream {
            input: Vec::new(),
            output: Vec::new(),
            fail_read: false,
            fail_write: true,
        },
        16,
    );
    assert_eq!(
        block_on(failing_write.send_text("hi")),
        Err(WsError::Socket)
    );

    let mut failing_read = WsSession::over_stream(
        MockStream {
            input: Vec::new(),
            output: Vec::new(),
            fail_read: true,
            fail_write: false,
        },
        16,
    );
    assert_eq!(
        block_on(failing_read.recv(&mut [0u8; 16])),
        Err(WsError::FrameError)
    );
}

#[test]
fn a_frame_larger_than_the_declared_tx_buffer_is_refused_without_io() {
    let stream = MockStream {
        input: Vec::new(),
        output: Vec::new(),
        fail_read: false,
        fail_write: true,
    };
    let mut session = WsSession::over_stream(stream, 2);
    assert_eq!(
        block_on(session.send_text("three")),
        Err(WsError::PayloadTooLarge),
        "size is checked before the socket write, so the write fault is not reached"
    );
    assert_eq!(
        block_on(session.send_binary(&[1, 2, 3])),
        Err(WsError::PayloadTooLarge)
    );
}

// ------------------------------------------------------------------- Clock

#[test]
fn the_clock_and_era_helpers_cross_the_2036_ntp_rollover() {
    assert_eq!(era_for(2_085_978_495), 0);
    assert_eq!(era_for(2_085_978_496), 1);
    assert_eq!(era_start_unix(1), 2_085_978_496);
    assert_eq!(
        era_for(2_085_978_496 + SECONDS_PER_ERA),
        2,
        "2172 starts the next era"
    );

    let anchor = Anchor::new(UnixTime::new(2_085_978_490, 0), 10_000);
    let after = anchor
        .advance(10_000 + 10_000_000)
        .expect("ten seconds advance");
    assert_eq!(after, UnixTime::new(2_085_978_500, 0));
    assert_eq!(era_for(after.seconds), 1);
    assert_eq!(anchor.advance(9_999), Err(ClockError::Overflow));
}

#[test]
fn the_clock_keeps_u64_seconds_across_the_2038_signed_overflow() {
    let overflow = 2_147_483_648u64;
    let clock = Clock::new();
    assert_eq!(clock.now_at(0), Err(ClockError::NotSynced));
    assert!(!clock.is_synced());

    clock.set_at(UnixTime::new(overflow - 5, 500_000), 1_000);
    assert!(clock.is_synced());
    let after = clock.now_at(1_000 + 10_000_000).expect("ten seconds later");
    assert_eq!(after, UnixTime::new(overflow + 5, 500_000));
    assert_eq!(era_for(after.seconds), 1);
}

// -------------------------------------------------------- deferred devices

struct DeferredFactory {
    calls: Rc<Cell<u32>>,
    result: Result<u32, DeviceErrorKind>,
    pending_once: bool,
}

struct YieldOnce(bool);

impl Future for YieldOnce {
    type Output = ();

    fn poll(mut self: core::pin::Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            Poll::Pending
        }
    }
}

impl DeferredInit for DeferredFactory {
    type Device = u32;

    fn init(self) -> Result<u32, DeviceError> {
        self.calls.set(self.calls.get() + 1);
        self.result.map_err(|kind| DeviceError {
            device: "air",
            kind,
        })
    }
}

impl AsyncDeferredInit for DeferredFactory {
    type Device = u32;

    async fn init(self) -> Result<u32, DeviceError> {
        self.calls.set(self.calls.get() + 1);
        if self.pending_once {
            YieldOnce(false).await;
        }
        self.result.map_err(|kind| DeviceError {
            device: "air",
            kind,
        })
    }
}

#[test]
fn deferred_keeps_the_first_failure_and_runs_its_factory_once() {
    let calls = Rc::new(Cell::new(0));
    let mut slot = Deferred::new(DeferredFactory {
        calls: calls.clone(),
        result: Err(DeviceErrorKind::Bus),
        pending_once: false,
    });
    assert_eq!(slot.get_mut(), Err(NotReady));
    let first = slot.init().unwrap_err();
    assert_eq!(first.device, "air");
    assert_eq!(first.kind, DeviceErrorKind::Bus);
    let again = slot.init().unwrap_err();
    assert_eq!(again, first);
    assert_eq!(calls.get(), 1);
}

#[test]
fn async_deferred_suspends_once_then_becomes_ready_and_reuses_the_value() {
    let calls = Rc::new(Cell::new(0));
    let mut slot = AsyncDeferred::new(DeferredFactory {
        calls: calls.clone(),
        result: Ok(7),
        pending_once: true,
    });
    let value = {
        let mut init = pin!(slot.init());
        assert!(
            poll_once(init.as_mut()).is_pending(),
            "the first poll suspends on the factory future"
        );
        assert_eq!(calls.get(), 1);
        match poll_once(init.as_mut()) {
            Poll::Ready(Ok(value)) => *value,
            _ => panic!("the second poll finishes the factory"),
        }
    };
    assert_eq!(value, 7);
    assert_eq!(calls.get(), 1);
    assert_eq!(*slot.get_mut().expect("the slot is ready"), 7);
    assert_eq!(block_on(slot.init()).map(|value| *value), Ok(7));
}

#[test]
fn async_deferred_retains_an_injected_failure() {
    let calls = Rc::new(Cell::new(0));
    let mut slot = AsyncDeferred::new(DeferredFactory {
        calls: calls.clone(),
        result: Err(DeviceErrorKind::Init),
        pending_once: true,
    });
    let first = block_on(slot.init()).unwrap_err();
    assert_eq!(first.device, "air");
    assert_eq!(first.kind, DeviceErrorKind::Init);
    let again = block_on(slot.init()).unwrap_err();
    assert_eq!(again, first);
    assert_eq!(calls.get(), 1);
    assert_eq!(slot.get_mut(), Err(NotReady));
}

// ------------------------------------------------------------ FilteredLogger

const RULES: &[FilterRule] = &[
    FilterRule {
        prefix: "esp_radio",
        level: LevelFilter::Error,
    },
    FilterRule {
        prefix: "espforge_runtime::hw::wifi",
        level: LevelFilter::Off,
    },
];

fn metadata(level: Level, target: &'static str) -> Metadata<'static> {
    let mut builder = log::MetadataBuilder::new();
    builder.level(level).target(target);
    builder.build()
}

#[test]
fn filtered_logger_matches_rules_and_drops_disallowed_records() {
    let logger = FilteredLogger::new(LevelFilter::Warn, RULES);
    assert_eq!(logger.level_for("app::module"), LevelFilter::Warn);
    assert_eq!(logger.level_for("esp_radio::wifi"), LevelFilter::Error);
    assert_eq!(logger.level_for("esp_radio_x"), LevelFilter::Warn);
    assert_eq!(logger.max_level(), LevelFilter::Warn);
    assert!(logger.enabled(&metadata(Level::Error, "esp_radio::wifi")));
    assert!(!logger.enabled(&metadata(Level::Warn, "esp_radio::wifi")));
    assert!(!logger.enabled(&metadata(Level::Error, "espforge_runtime::hw::wifi")));
    let record = Record::builder()
        .args(format_args!("dropped"))
        .level(Level::Info)
        .target("app::module")
        .build();
    logger.log(&record);
}
