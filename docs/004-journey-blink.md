The important thing about ESPForge is that it is not simply converting `espf.txt` into Rust source code. It has a sequence of intermediate stages that turn a declarative hardware description plus handwritten application logic into a complete, buildable `no_std` ESP32 project.

I would trace the blink example as two separate inputs travelling through a shared generation pipeline:

1. **Hardware/configuration input:** `espf.txt` describes the project, chip, peripherals and components.
2. **Application input:** `src/app.rs` contains the user's actual application logic.

The key is understanding where those two inputs meet, and what intermediate representations exist before Rust files are written.

The published ESPForge documentation describes this workflow and its `check` and `build` commands.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://docs.rs\&sz=32)

Docs.rs+1



## **1. The actual blink inputs**

I inspected the current `main` branch of your repository, rather than relying on the older crates.io README.

examples/01.Basics/blink/example.espf.txt

```
====================
BLINK EXAMPLE
====================

# espforge
  <project name="blink" />
  <chip type="esp32c3" />
  <runtime type="blocking" />

# peripherals

# devices
  <led id="red_led" pin="18" />

# services
```

And the application:

examples/01.Basics/blink/app/rust/app.rs

```
use crate::Context;

pub fn setup(ctx: &mut Context) {
    ctx.logger.info("blink example");
}

pub fn forever(ctx: &mut Context) {
    let led = device!(ctx, red_led);
    led.toggle();
    ctx.delay.delay_ms(1000);
}
```

Notice something important: the blink example doesn't explicitly declare a GPIO peripheral. The LED device declares its pin directly. ESPForge resolves that into the hardware representation.

## **2. The complete generation journey**

This is the architecture I found in the current source.

Input

**ESPF specification**

example.espf.txt

**1. Source resolution**

`l3/source.rs`

Finds the ESPF file and its directory. `app_logic` reads the application file from the same place.

**2. Parsing**

`l1/espf/parse.rs`

Produces an `Ast` containing sections, nodes, attributes and source positions.

**3. Validation and configuration resolution**

`l3/prepare.rs`

Substitutions, core settings, options, overrides and typed project configuration.

**4. Hardware lowering**

`l2/dispatch.rs`

Builds hardware resources, devices, bindings and services in the lowering context.

**5. Board assembly**

`l2/board/assemble.rs`

Seals the lowering records into the final `ResolvedBoard` representation as lowering finishes.

**6. Code generation**

`l2/emit/`

Generates Rust, Cargo manifests, build scripts and target configuration.

**7. Overlay and project assembly**

`l3/project.rs`, `l3/overlays.rs`

Combines generated files with user-provided files and app logic.

Output

**Complete Rust project**

`build/` (or selected output directory)

**8. Cargo compilation**

`cargo build`

Compiles the generated project for the ESP32-C3 target.

The most important intermediate representation is `ResolvedBoard`. It is the boundary between understanding the hardware description and emitting code.

## **3. What happens at each important intermediate step?**

### **Step 1 — Source resolution**

File: [`l3/source.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l3/source.rs?utm_source=chatgpt.com)

ESPForge first creates a `Source` abstraction.

It brings together:

- ESPF document contents.
- Source directory.
- Example metadata, if using a bundled example.

Application logic is read separately by `app_logic`, which finds `src/app.rs` first and `app/rust/app.rs` second. For the blink example, the source resolver finds:

```
examples/01.Basics/blink/
├── example.espf.txt
├── example.toml
├── app/
│   └── rust/
│       └── app.rs
└── diagram.json
```

An important distinction: `app.rs` is not part of the ESPF parser. It is a separate input.

### **Step 2 — Parsing: text becomes an AST**

File: [`l1/espf/parse.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l1/espf/parse.rs?utm_source=chatgpt.com)

The parser produces:

```
pub struct Ast<'a> {
    pub sections: HashMap<String, Vec<ParsedNode<'a>>>,
    pub junk: Vec<JunkSpan>,
    pub header_offsets: HashMap<String, usize>,
    pub structure_errors: Vec<Diagnostic>,
}
```

Conceptually, the blink input becomes:

```
Ast
│
├── espforge
│   ├── project
│   │   └── name = blink
│   ├── chip
│   │   └── type = esp32c3
│   └── runtime
│       └── type = blocking
│
├── peripherals
│   └── (empty)
│
├── devices
│   └── led
│       ├── id = red_led
│       └── pin = 18
│
└── services
    └── (empty)
```

This is still a representation of the user's syntax. It is not yet a hardware model.

The parser also preserves source offsets and attribute spans for useful diagnostics.

### **Step 3 — Validation and configuration resolution**

File: [`l3/prepare.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l3/prepare.rs?utm_source=chatgpt.com)

This is a particularly important stage.

The pipeline performs:

1. Syntax and structural validation.
2. Environment variable substitutions.
3. Extraction of project settings.
4. Option processing.
5. Command-line overrides.
6. Resolution into a typed `ProjectConfig`.
7. Hardware lowering.

The intermediate types include:

| Type            | Responsibility                 |
| --------------- | ------------------------------ |
| `CoreSettings`  | Project name, chip and runtime |
| `Answers`       | Option answers                 |
| `ProjectConfig` | Resolved project configuration |
| `Options`       | Fixed, resolved build options  |
| `Session`       | Composed schema and catalogue  |

The `Session` is particularly interesting because it combines the built-in schema with project driver manifests.

For blink, the resolved core settings are approximately:

```
CoreSettings {
    name: "blink",
    chip: "esp32c3",
    runtime: Blocking,
    // Other fields omitted
}
```

This is where ESPForge moves from interpreting text to working with typed configuration.

### **Step 4 — Hardware lowering**

File: [`l2/dispatch.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l2/dispatch.rs?utm_source=chatgpt.com)

This is arguably the most interesting part of the architecture.

The function:

```
lower_with_config(...)
```

takes:

- Typed project configuration.
- Peripheral AST nodes.
- Device AST nodes.
- Service AST nodes.
- The active schema session.

It converts those declarative descriptions into internal hardware records.

For the blink example, the LED declaration:

```
<led id="red_led" pin="18" />
```

must be understood in terms of:

- The LED device type.
- Its implementation recipe.
- Its pin requirements.
- Its runtime implementation.
- Its initialization requirements.

Lowering builds hardware resources, devices, bindings and services in the `LowerCx` context. When lowering finishes, `into_board_with_config` calls `assemble_board` to seal those records into a `ResolvedBoard`. `lower_with_config` returns `Lowered { board: ResolvedBoard, warnings }`.

This is not simply replacing XML tags with Rust statements. It is resolving relationships and hardware requirements.

### **Step 5 — Board assembly: the important intermediate representation**

File: [`l2/board/assemble.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l2/board/assemble.rs?utm_source=chatgpt.com)

This is called while lowering finishes. It converts the lowering records into one `ResolvedBoard`.

The assembly process creates a representation containing things such as:

- Interned strings.
- Nodes and bindings.
- Resolved pin lines.
- Parameters.
- Slots.
- Resource information.

For blink, the resulting board needs to know that:

```
Project: blink
Chip: ESP32-C3
Runtime: Blocking

Device:
  ID: red_led
  Type: led
  Pin: GPIO18
```

The important architectural decision is that the emitters consume `ResolvedBoard`, rather than having to understand the original ESPF document.

That separation makes it possible to change the ESPF syntax without rewriting all the Rust emitters.

### **Step 6 — Rust and project-file generation**

Directory: [`l2/emit`](https://github.com/mohankumargupta/espforge/tree/main/crates/espforge-core/src/l2/emit?utm_source=chatgpt.com)

The main entry point is:

```
pub fn generate(
    board: &ResolvedBoard,
    runtime_path: Option<&str>,
    source_dir: Option<&str>,
) -> Result<GeneratedBase, EmitError>
```

It invokes several emitters:

| File           | Responsibility               |
| -------------- | ---------------------------- |
| `rust.rs`      | Rust source generation       |
| `manifest.rs`  | Cargo.toml                   |
| `config.rs`    | Cargo and chip configuration |
| `diagram.rs`   | Wokwi configuration          |
| `deps.rs`      | Manifest-relative dependency paths |
| `templates.rs` | Rust generation helpers      |
| `writer.rs`    | Text formatting and escaping |

The Rust emitter generates four important pieces:

```
RustOutput
├── generated
├── lib
├── main
└── build
```

These become:

```
src/generated.rs
src/lib.rs
src/bin/main.rs
build.rs
```

The generator also creates:

```
Cargo.toml
rust-toolchain.toml
.cargo/config.toml
.cargo/esp-config.toml
```

This is where the `ResolvedBoard` becomes actual Rust source and project configuration.

### **Step 7 — Application logic and overlay assembly**

Files:

- [`l3/source.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l3/source.rs?utm_source=chatgpt.com)
- [`l3/project.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l3/project.rs?utm_source=chatgpt.com)
- [`l3/overlays.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l3/overlays.rs?utm_source=chatgpt.com)
- [`l3/write.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l3/write.rs?utm_source=chatgpt.com)

This is where the two input paths meet.

The generated hardware project is combined with the user's application.

One particularly important implementation detail in `l3/source.rs`:

```
pub fn app_logic(src: &Source) -> Result<Vec<u8>, String>
```

The application file is copied verbatim.

ESPForge does not translate the body of `app.rs` into another intermediate representation.

The writer then produces the final project, including:

```
build/
├── Cargo.toml
├── build.rs
├── rust-toolchain.toml
├── README.txt
│
├── .cargo/
│   ├── config.toml
│   └── esp-config.toml
│
├── .espforge/
│   ├── source.espf.txt
│   ├── generated-files
│   └── ...
│
└── src/
    ├── lib.rs
    ├── generated.rs
    ├── app.rs
    └── bin/
        └── main.rs
```

The writer also tracks generated files and removes stale generated outputs on subsequent generations, without deleting Cargo's `target/` cache.

### **Step 8 — Cargo compilation**

File: [`l3/build.rs`](https://github.com/mohankumargupta/espforge/blob/main/crates/espforge-core/src/l3/build.rs?utm_source=chatgpt.com)

Finally, ESPForge runs Cargo in the generated project directory.

```
cargo build
```

Cargo compiles the generated Rust application and its dependencies, including the ESPForge runtime and ESP HAL dependencies.

This is a separate stage from ESPForge's own code generation.

## **4. The intermediate types I would pay particular attention to**

If you're trying to understand how the whole system works, I wouldn't start by reading every file in the repository.

I'd concentrate on these types:

| Order | Intermediate type | Why it matters                            |
| ----- | ----------------- | ----------------------------------------- |
| 1     | `Source`          | Establishes all source inputs             |
| 2     | `Ast`             | Represents parsed ESPF syntax             |
| 3     | `CoreSettings`    | Extracts project identity and target      |
| 4     | `ProjectConfig`   | Represents resolved configuration         |
| 5     | `Session`         | Provides the schema and catalogue         |
| 6     | `LowerCx`         | Builds lowering records while lowering    |
| 7     | `ResolvedBoard`   | Final assembled hardware representation   |
| 8     | `Lowered`         | `ResolvedBoard` plus lowering warnings    |
| 9     | `GeneratedBase`   | Collection of generated project artifacts |
| 10    | `Rendered`        | Generated artifacts plus overlays         |
| 11    | `Written`         | Report of files actually written          |

One particularly useful distinction:

- `Ast` represents what the user wrote.
- `LowerCx` holds the hardware records while lowering runs.
- `ResolvedBoard` represents the assembled hardware.
- `Lowered` wraps `ResolvedBoard` with any lowering warnings.
- `GeneratedBase` represents the files that can be emitted from that hardware.

## **5. How I would explore the repository**

Here is the reading order I'd recommend. It follows the actual execution path rather than the directory structure.

## **ESPForge source-code reading checklist**

0 of 11 completed

0%

**Source discovery**

l3/source.rs

**ESPF parser**

l1/espf/parse.rs

**Pipeline orchestration**

l3/prepare.rs

**Typed core configuration**

l2/core.rs

**Schema and options**

l2/session.rs, l2/options.rs and l0/options.rs

**Hardware lowering**

l2/dispatch.rs

**Board assembly**

l2/board/assemble.rs

**Rust emitter**

l2/emit/rust.rs

**Artifact generation**

l2/emit/mod.rs

**Project assembly and writing**

l3/project.rs and l3/write.rs

**Cargo build**

l3/build.rs

**My main observation:** `l3/prepare.rs` and `l2/dispatch.rs` are the heart of the transformation. `ResolvedBoard` is the critical boundary between hardware semantics and code generation. `l2/emit/rust.rs` is where the actual hardware-specific Rust is produced.

I would investigate one further detail next: exactly how `device!(ctx, red_led)` in `app.rs` connects to the generated device fields, initialization code and runtime `Context`. That is the final missing link between the generated hardware and the handwritten application.
