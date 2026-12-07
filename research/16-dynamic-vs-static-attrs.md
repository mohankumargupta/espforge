In `espforge`, **dynamic attributes (`espforge-elements/src/dynamic_attrs.rs`) are the right mechanism for external/runtime-loaded driver manifests, and a mediocre fit for hand-written Rust elements.** The real problem in the current codebase (`0.9.4`) isn't dynamic attributes themselves—it's having **both** `build.rs` codegen and `dynamic_attrs.rs` side by side, plus three concrete gaps in how `dynamic_attrs` and `espforge-schema` work today.

Here are the concrete disadvantages, divided between **inherent tradeoffs** and **bugs/gaps present in your current implementation**.

---

## 1. Inherent Disadvantages of Dynamic Attributes (vs. `build.rs`-Generated `Attrs`)

### A. Loss of compile-time exhaustiveness for hand-written elements
For hand-written elements (`peripherals/{gpio,i2c,spi,uart,rmt,wifi}.rs`, `devices/rmt.rs`, `services/wifi_station.rs`), `build.rs` generates typed Rust structs and enums (`gpio::Direction`, `uart::Parity`, `rmt_tx::IdleLevel`, `wifi_station::Auth`).
* If you add a choice `"rs485"` to `uart.parity` in `espf.schema.kdl`, `rustc` immediately refuses to compile `peripherals/uart.rs` until you handle `SchemaParity::Rs485`.
* With dynamic attributes, Rust code reads values by string keys (`"parity"`, `"baud_rate"`) and stringly matches `"none" | "even" | "odd"`. A typo in a key name (`"buad_rate"`) or a missing enum arm compiles cleanly and silently breaks or hits a runtime fallback.

### B. Validation-then-discard ("two-pass stringly parsing")
Look at `espforge-elements/src/devices/recipe.rs`:
```rust
match generated::validate(tag, node) {
    Some(Err(issue)) => return Err(...),
    Some(Ok(())) => {}
    None => crate::dynamic_attrs::validate(element, node)...?,
}
```
Notice that **both** `dynamic_attrs::validate` and `generated::validate` return `Result<(), Issue>`—they parse `"0x3C"` as hex, `"9"` as a pin, `"0"` as a choice, **and then throw the parsed values away**. Lowering immediately re-reads raw strings from `ParsedNode`:
* `attrs::opt_hex(node, "address")` re-parses `"0x3C"`.
* `attrs::opt_pin_or_ref(node, "cs")` re-parses `"9"`.
* `bindings.spelling(node, element, "mode").parse::<u8>().unwrap_or(0)` re-parses `"mode"`.

If the validator and the consumer ever disagree on edge cases (whitespace, `0X` prefix, empty string), validation passes and lowering silently misbehaves.

### C. Moving schema errors from compile time to runtime
`build.rs` acts as a compile-time sanity check over `espf.schema.kdl` and bundled manifests:
* `hex_default`, `default.parse::<u32>()`, and `Choice` variant generation panic or fail `rustc` during `cargo build -p espforge-elements` if a bundled manifest has a bad `default` or unsupported `AttrKind`.
* Dynamic attributes shift those checks to runtime (when `espforge` loads a `.kdl` file). Performance isn't a real disadvantage (microseconds per `.espf` file), but delayed feedback is if you don't run schema validation tests.

---

## 2. Specific Disadvantages / Gaps in `0.9.4`'s `dynamic_attrs.rs`

### 1. Manifest `default=` values are never validated on the dynamic path
In `espforge-schema/src/lib.rs`, `parse_attr` reads `default="..."` as a raw `String` without checking it against `kind`, `choices`, or `range` (unlike `parse_option`, which validates option defaults).
* For **bundled** manifests, `build.rs` catches `attr "mode" kind="u32" default="fast"` or `attr "size" kind="choice" default="typo"` at workspace compile time.
* For **external** manifests (`drivers/*.kdl`, `--driver-dir`), `build.rs` never runs, and `dynamic_attrs::validate` skips attributes absent from the `.espf` without checking `attr.default`. That lets a broken default survive manifest load and reach `devices/recipe.rs`, where `.parse::<u8>().unwrap_or(0)` silently coerces `"typo"` to `0`.

### 2. Split validation paths drift silently
Currently, bundled `device_recipe` tags (`ssd1306`, `sht31`, etc.) run through `generated::validate`, while external drivers run through `dynamic_attrs::validate`. Two implementations of the exact same rules already show drift:
* **`AttrKind::List`:** `build.rs` panics on `List` at compile time; `dynamic_attrs.rs` accepts it in the schema and then rejects every element value at runtime with `Issue::Invalid`.
* **`Issue::Unknown` context:** `build.rs` attaches `known: KNOWN`; `dynamic_attrs` attaches `known: &[]`, forcing callers (`devices/recipe.rs::invalid_element`) to special-case empty `known` slices and manually rebuild `declared: Vec<&str>` from `element.attrs` so the error still prints `expected one of: ...`. Any new caller that forgets this loses the hint list.
* **Future attribute kinds:** Adding `AttrKind::Hex64` or `U64` (e.g., for 1-Wire ROMs in `plandriverfixes.md`) requires updating `attrs.rs`, `build.rs`, **and** `dynamic_attrs.rs`.

### 3. Duplicate scalar keys and repeated attributes are ignored
`dynamic_attrs.rs` validates via `node.get_attr(&attr.name)` (`node.attributes.iter().find(...)`), and never calls `node.to_object()` (`espf::value::assemble`).
* If a user writes `<sht31 id="air" bus="$i2c0" address="0x44" address="0x45" />`, `dynamic_attrs` validates `"0x44"`, ignores `"0x45"`, and passes.
* It also validates in `element.attrs` schema order and aborts at the first `?`, so an element with two bad attributes only reports one error at a time.

### 4. Empty `PinOrRef` strings pass validation
In `dynamic_attrs.rs`, `AttrKind::PinOrRef => {}` performs no check at all. Writing `cs=""` passes `dynamic_attrs::validate` and fails later inside lowering as an `"unknown gpio"` referring to `` `` `` instead of an invalid/missing attribute.

---

## 3. Recommendation for This Codebase

The cleanest split is **not** "all dynamic" or "all `build.rs`":

1. **Keep typed `build.rs` `Attrs` (only) for hand-written Rust elements** (`gpio`, `i2c`, `spi`, `uart`, `rmt`, `wifi`, `rmt_tx`, `rmt_rx`, `wifi_station`). Those ~9 elements actually use the typed structs and enums for compile-time safety.
2. **Use `dynamic_attrs` for *all* recipe-driven elements (`device_recipe` and `service_recipe`), bundled and external alike.** Right now `build.rs` generates thousands of lines of `Attrs` structs for `ssd1306`, `sht31`, `http_client`, etc., solely so `generated::validate` can immediately discard the struct with `.map(|_| ())`. Removing recipe tags from `build.rs` eliminates the split truth so bundled and external drivers share one tested path.
3. **Fix the three holes in `dynamic_attrs` + `parse_attr`:**
   * Validate `attr.default` against `kind`, `choices`, and `range` inside `espforge-schema::parse_attr` at manifest load time.
   * Reject duplicate scalar attributes (either via `node.to_object()` or a duplicate-key scan in `dynamic_attrs`) and reject empty `PinOrRef` / `Ref` strings.
   * Return a coerced attribute map (or keep validated values) from `dynamic_attrs::validate` so `lower_recipe` doesn't re-parse strings with `.unwrap_or(0)`.
