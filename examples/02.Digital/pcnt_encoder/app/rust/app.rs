use crate::Context;

pub fn setup(ctx: &mut Context) {
    ctx.logger.info("PCNT example: a pulse counter and a rotary encoder");
}

pub fn forever(ctx: &mut Context) {
    let flow = device!(ctx, flow);
    let knob = device!(ctx, knob);

    // Both counters run in silicon: this loop never misses an edge, however
    // long the delay between reads. `steps` is the raw quadrature count
    // divided by four, so one detent of the knob is one step.
    let pulses = flow.count();
    let detents = knob.steps();

    ctx.logger
        .info(format_args!("pulses: {}, detents: {}", pulses, detents));
    ctx.delay.delay_ms(1_000);
}
