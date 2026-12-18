#![no_std]

pub mod generated;

pub use espforge_runtime::Delay;
pub use espforge_runtime::embedded_hal;

#[doc = " Access a device from the `Context`. Usage: `device!(ctx, my_screen)`"]
#[macro_export]
macro_rules! device {
    ($ctx:expr, $name:ident) => {
        &mut $ctx.devices.$name
    };
}

#[doc = " Access a service from the `Context`. Usage: `service!(ctx, wifi)`"]
#[macro_export]
macro_rules! service {
    ($ctx:expr, $name:ident) => {
        &$ctx.services.$name
    };
}

pub mod app;

pub use generated::{Devices, Services};

#[doc = " The whole context the app receives."]
pub struct Context {
    pub logger: espforge_runtime::Logger,
    pub delay: espforge_runtime::Delay,
    pub devices: Devices,
    pub services: Services,
}

#[doc = " Set by the entry point once wiring is complete."]
pub static CTX: static_cell::StaticCell<Context> = static_cell::StaticCell::new();
