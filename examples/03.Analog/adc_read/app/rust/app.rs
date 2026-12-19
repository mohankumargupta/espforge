use crate::Context;

pub fn setup(ctx: &mut Context) {
    let logger = ctx.logger;
    logger.info("ADC read example: ADC1 on GPIO4");
}

pub fn forever(ctx: &mut Context) {
    let delay = ctx.delay;
    let logger = ctx.logger;
    let adc = device!(ctx, adc1);
    match adc.read() {
        Ok(value) => logger.info(format_args!("adc1: {}", value)),
        Err(error) => logger.error(format_args!("adc1: {}", error)),
    }
    delay.delay_ms(500);
}
