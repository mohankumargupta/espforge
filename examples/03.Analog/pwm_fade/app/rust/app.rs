use crate::Context;

pub fn setup(ctx: &mut Context) {
    let logger = ctx.logger;
    logger.info("PWM fade example");
}

pub fn forever(ctx: &mut Context) {
    let delay = ctx.delay;
    let logger = ctx.logger;
    let status = device!(ctx, status);
    let servo = device!(ctx, servo);

    // The LED timer runs at 24kHz; the servo timer at 50Hz. Both channels are
    // set as percentages, so the period each one shares with its timer is the
    // only thing that differs.
    status.set_duty_pct(25).ok();
    servo.set_duty_pct(7).ok();

    logger.info("pwm: 25% on the LED, 7% on the servo");
    delay.delay_ms(500);
}
