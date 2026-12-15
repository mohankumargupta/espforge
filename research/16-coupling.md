
1. Code Generation Leaks HAL Types (espforge-emit vs. espforge-runtime)

• The Flaw: If espforge-emit directly emits Rust code for build/src/generated.rs and build/src/bin/main.rs containing esp_hal::peripherals::Peripherals, esp_hal::gpio::Output, or #[esp_hal::main], then espforge-emit knows about the target HAL—making espforge-runtime a thin helper rather than a true abstraction boundary.
• The Fix: espforge-emit should emit declarative wiring that calls into espforge-runtime constructors (e.g., espforge_runtime::led::OutputLed::new(...)), keeping all esp_hal::* and esp_idf_svc::* types strictly inside espforge-runtime.

2. Data-Driven KDL Drivers Hardcode esp-hal (espforge-drivers)

• The Flaw: Your bundled KDL manifests (espforge-drivers/manifests/*.kdl) likely embed esp-hal crate names, Rust import paths, or initialization snippets directly inside the manifest definitions. If a KDL manifest assumes esp_hal::i2c::master::I2c or embedded_hal, swapping espforge-runtime won't swap the driver glue.
• The Fix: KDL manifests must bind to abstract espforge-runtime capabilities/traits (or embedded-hal v1.0 traits, which both esp-hal and esp-idf-hal implement) rather than concrete esp-hal types.

3. Execution Model & HAL Substrate Are Merged (espforge-schema & espforge-core)

• The Flaw: Currently, <runtime type="blocking" | "async" /> conflates how tasks run (blocking loop vs. async executor) with what provides the executor (bare-metal busy-wait vs. Embassy vs. FreeRTOS/std async). Under esp-idf, "blocking" uses FreeRTOS thread sleep (FreeRtos::delay_ms), and "async" uses esp-idf-svc's std executor—not embassy-executor.
• The Fix: Separate ExecutionModel (Blocking | Async) from RuntimeBackend (EspHal | EspIdf) in espforge-schema and espforge-core so lowering produces a two-dimensional configuration rather than assuming Async == Embassy.

4. no_std Target & Toolchain Assumptions in espforge-emit

• The Flaw: espforge-emit currently generates build/Cargo.toml, build/build.rs, build/rust-toolchain.toml, and build/.cargo/config.toml tailored to bare-metal no_std targets (riscv32imc-unknown-none-elf, -Z build-std=core, esp-println, esp-backtrace).
• The Fix: Split project-scaffolding emission into a BackendEmitter strategy:
	• EspHalEmitter: Emits no_std target triples, esp-backtrace, and build-std=core.
	• EspIdfEmitter: Emits espidf target triples (riscv32imc-esp-espidf), embuild in build.rs, esp-idf-svc with binstart/std, and opt-level = "s" dev profiles.

5. Context and device!() Ownership & Lifetime Coupling (espforge-runtime & espforge-elements)

• The Flaw: In esp-hal (especially recent versions), peripheral singletons and GPIO pins carry explicit lifetimes ('d / 'static) and are passed directly into Context. In esp-idf-hal, PinDriver<'d, Gpio18, Output> also has a lifetime parameter tied to Peripherals::take(), whereas FreeRtos delay and EspLogger are zero-sized or global. If Context exposes backend-specific lifetimes or generic parameters to src/app.rs, setup(ctx: &mut Context) breaks when switching backends.
• The Fix: Erase backend-specific peripheral lifetimes behind espforge-runtime's Context struct (using 'static peripheral ownership via Peripherals::take()), ensuring pub fn setup(ctx: &mut Context) has an identical signature across both backends.

How to Use OpenCode to Audit These 5 Flaws

Before writing code, run OpenCode in Plan mode (Tab) with this targeted audit prompt so it inspects your actual source files against these five points:
Prompt:
"Use @explore to inspect espforge-schema, espforge-core, espforge-elements, espforge-drivers, espforge-runtime, and espforge-emit. Audit our codebase against these 5 architectural coupling points: (1) esp_hal paths emitted directly by espforge-emit, (2) esp-hal references inside .kdl manifests, (3) Async hardcoded to Embassy, (4) no_std toolchain flags hardcoded in espforge-emit, and (5) Context lifetime signatures. Write the concrete file-by-file findings into idf.md."
If you'd like to drill into one of these layers right away, share the contents of:
• espforge-runtime/src/lib.rs
• espforge-emit/src/lib.rs (or the main emitter file)
I can map out the exact Rust trait and module refactor to make espforge-runtime swappable.
