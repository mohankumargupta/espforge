#![allow(unused_variables)]

use crate::{device, Context};
use embassy_executor::Spawner;

pub async fn setup(ctx: &'static Context, _spawner: Spawner) {
    ctx.logger.info("PCNT example: a pulse counter and a rotary encoder");
}

pub async fn forever(ctx: &'static Context) {
    // PCNT is poll-only, but `Devices::new` runs before the executor, so the
    // counters are built here on the first tick. A later `init()` reuses the
    // slot, so this loop never re-claims a unit or a pin.
    let mut flow = device!(ctx, flow);
    let mut knob = device!(ctx, knob);
    let flow = match flow.init().await {
        Ok(device) => device,
        Err(error) => {
            ctx.logger.error(format_args!("pulse counter: {error}"));
            ctx.delay.delay_ms(1_000).await;
            return;
        }
    };
    let knob = match knob.init().await {
        Ok(device) => device,
        Err(error) => {
            ctx.logger.error(format_args!("rotary encoder: {error}"));
            ctx.delay.delay_ms(1_000).await;
            return;
        }
    };

    let pulses = flow.count();
    let detents = knob.steps();

    ctx.logger
        .info(format_args!("pulses: {}, detents: {}", pulses, detents));
    ctx.delay.delay_ms(1_000).await;
}
