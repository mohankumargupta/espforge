Preventing drift in `espforge` requires two steps: **eliminate redundant translators** so there is less surface that *can* drift, and **tie the remaining boundary together with both executable proofs (differential `proptest` + Kani) and structural formal verification (Alloy)**.

Right now, drift is possible across four seams in `0.9.4`:
1. `espforge-schema::parse_attr` vs `espforge-elements/build.rs` vs `dynamic_attrs.rs` (e.g., `build.rs` validates `default=` values and panics on `AttrKind::List`, whereas `parse_attr` and `dynamic_attrs` do neither).
2. `generated::validate` vs `dynamic_attrs::validate` (bundled recipes go through `build.rs`; external drivers go through `dynamic_attrs`).
3. `devices/recipe.rs` & `services/recipe.rs` calling `validate(...)`, throwing away the result, and re-parsing raw strings via `node.get_attr(...)` / `spelling(...)`.
4. `espforge-elements/src/core.rs` (`KNOWN_ATTRS`, `FlashSize::parse`, `LogLevel::parse`) vs `espf.schema.kdl`.

---

## 1. Make Drift Structurally Harder First

Before writing proofs, close the architectural loopholes where the compiler allows drift:

### A. Return `ValidatedAttrs<'a>` instead of `Result<(), Issue>`
Today `dynamic_attrs::validate` (and `generated::validate`) returns `Ok(())` and forces `lower_recipe` to re-parse strings (`attrs::opt_hex`, `.parse::<u8>().unwrap_or(0)`). Instead, make `dynamic_attrs::coerce` return a typed map of **every** declared attribute (explicit + defaulted):

```rust
// espforge-elements/src/dynamic_attrs.rs
pub enum CoercedValue<'a> {
    Str(&'a str),
    Bool(bool),
    U32(u32),
    Hex(u8),
    Pin(u8),
    Ref(Ref<'a>),
    PinOrRef(PinOrRef<'a>),
}

pub struct ValidatedAttrs<'a> {
    // Only contains keys declared by `Element::attrs`, already coerced + defaulted.
    values: BTreeMap<&'a str, Spanned<CoercedValue<'a>>>,
}
```

Then `lower_recipe` and `ServiceRecipeElement::lower` **take `&ValidatedAttrs<'_>` instead of `&ParsedNode<'_>`** (keeping `ParsedNode` only for source spans). It becomes impossible at the Rust type level for lowering to read an unvalidated attribute, invent a `.unwrap_or(0)` fallback, or parse `"0x3C"` differently than the validator.

### B. Move schema default validation into `espforge-schema::parse_attr`
`parse_option` in `espforge-schema/src/lib.rs` already validates `default=` against `Kind` and `choices`. `parse_attr` currently stores `default: Option<String>` verbatim. Add the same check to `parse_attr`:
* `AttrKind::Bool` → `default` must be `"true"` or `"false"`.
* `AttrKind::U32` → `default` must parse as `u32` and fall inside `range` (if `range` is set).
* `AttrKind::Hex` → `default` must parse as a `u8` (`0x..` or decimal).
* `AttrKind::Choice(cs)` → `default` must be in `cs`.
* `AttrKind::Pin` → `default` must parse as `u8`.

This guarantees every `Schema` (bundled or external) obeys the invariant that defaults are valid values before `build.rs` or `dynamic_attrs` ever sees them.

### C. Route all recipe elements through one path and guard duplicate scalar keys
1. Stop generating `build.rs` `Attrs` for `device_recipe` / `service_recipe` elements; keep `build.rs` strictly for the 9 hand-written elements (`gpio`, `i2c`, `spi`, `uart`, `rmt`, `wifi`, `rmt_tx`, `rmt_rx`, `wifi_station`).
2. Inside `dynamic_attrs::coerce` (and `attrs.rs`), scan `node.attributes` for duplicate scalar keys (or call `node.to_object()?` first, as `Answers::from_node` already does in `options.rs`) so `<sht31 ... address="0x44" address="0x45" />` fails loudly instead of silently taking `"0x44"`.

---

## 2. Executable No-Drift Tests (`proptest` Differential Oracle)

Wherever two paths *must* coexist (`build.rs` + `attrs.rs` for hand-written elements vs `dynamic_attrs` for recipes, and `core.rs` vs `espf.schema.kdl`), turn equivalence into a property test over the live schema.

### Differential Oracle: `generated::validate` ≡ `dynamic_attrs::validate`
Keep `generated::validate` for the elements `build.rs` emits, and assert equivalence on arbitrary `ParsedNode`s for every tag:

```rust
// espforge-elements/tests/no_drift.rs
use espf::context::{AttrOp, ParsedNode, TagAttribute};
use espforge_elements::{dynamic_attrs, generated, schema::schema};
use proptest::prelude::*;
use std::borrow::Cow;

fn issue_shape<'a>(r: Result<(), espforge_elements::attrs::Issue<'a>>) -> Option<(u8, String)> {
    use espforge_elements::attrs::Issue;
    match r {
        Ok(()) => None,
        Err(Issue::Missing { attr }) => Some((0, attr.to_string())),
        Err(Issue::Invalid { attr, .. }) => Some((1, attr.to_string())),
        Err(Issue::Unknown { attr, .. }) => Some((2, attr.to_string())),
    }
}

proptest! {
    #[test]
    fn generated_and_dynamic_validators_never_drift(
        tag_idx in 0usize..100,
        vals in prop::collection::vec(("[a-z_]{1,8}", "(|0|9|18|255|256|0x3C|0xZZ|true|false|yes|\\$gpio1|output|bad)"), 0..6),
    ) {
        let s = schema();
        // Every element that `build.rs` generates a validator for:
        let bundled: Vec<_> = s.elements.iter()
            .filter(|e| generated::validate(&e.tag, &ParsedNode {
                tag_name: &e.tag, id: Cow::Borrowed(""), attributes: vec![], offset: 0
            }).is_some())
            .collect();
        let elem = bundled[tag_idx % bundled.len()];

        // Mix real schema attr names with typos so Missing/Invalid/Unknown all fire.
        let mut attrs = Vec::new();
        for (i, (k_noise, v)) in vals.iter().enumerate() {
            let key: &str = if i < elem.attrs.len() && !k_noise.starts_with("bad") {
                &elem.attrs[i].name
            } else {
                k_noise.as_str()
            };
            attrs.push(TagAttribute {
                key, op: AttrOp::Set, key_offset: 0,
                val: Cow::Borrowed(v.as_str()), val_offset: 0,
            });
        }
        let node = ParsedNode { tag_name: &elem.tag, id: Cow::Borrowed(""), attributes: attrs, offset: 0 };

        let static_res = generated::validate(&elem.tag, &node).unwrap();
        let dynamic_res = dynamic_attrs::validate(elem, &node);

        // Once both check duplicate keys & empty PinOrRef identically, these must match:
        prop_assert_eq!(issue_shape(static_res), issue_shape(dynamic_res), "tag `{}` drifted", elem.tag);
    }
}
```

### Contract Test: `core.rs` ≡ `espf.schema.kdl`
Pin `espforge-elements/src/core.rs` (`KNOWN_ATTRS`, `FlashSize`, `LogLevel`, `INHERIT_CHOICES`) directly to `espf_schema::schema()`:

```rust
#[test]
fn core_reader_matches_espf_schema_kdl() {
    let schema = espforge_schema::schema();
    for (tag, known) in KNOWN_ATTRS {
        let element = schema.element(tag).unwrap();
        let schema_attrs: Vec<&str> = element.attrs.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(*known, schema_attrs.as_slice(), "core.rs drifted from schema for <{tag}>");
    }
    let flash_choices = match &schema.element("ota").unwrap().attrs.iter().find(|a| a.name == "flash_size").unwrap().kind {
        espforge_schema::AttrKind::Choice(c) => c,
        _ => unreachable!(),
    };
    for c in flash_choices {
        assert!(FlashSize::parse(c).is_some(), "FlashSize missing schema choice `{c}`");
    }
    let log_choices = match &schema.element("logger").unwrap().attrs.iter().find(|a| a.name == "level").unwrap().kind {
        espforge_schema::AttrKind::Choice(c) => c,
        _ => unreachable!(),
    };
    assert_eq!(LogLevel::CHOICES, log_choices.as_slice());
}
```

*(Note: this same pattern applies to `devices/pin.rs` if kept: assert `PinRecipeElement` reads every `AttrDef` of `led`/`button`.)*

---

## 3. Formal Verification

To formally verify "no drift", use **two complementary tools** targeting two different failure modes:
1. **Kani (`#[kani::proof]`)** proves equivalence and panic-freedom **directly on the actual Rust functions** (`attrs.rs` vs `dynamic_attrs.rs`), so the formal proof cannot drift from the implementation.
2. **Alloy 6** proves the **pipeline-wide design invariants** across schema loading, static `build.rs` generation, dynamic validation, and lowering consumption.

### A. Kani Bounded Model Checking (In-Code Proof of `attrs.rs` ≡ `dynamic_attrs.rs`)

Because Kani symbolically executes the real Rust MIR over all possible inputs up to a bound, it catches subtle corner cases (`+10`, `0X`, `u32::MAX`, `low > high`, empty strings) that random fuzzing can miss.

Add a Kani harness module in `espforge-elements`:

```rust
// espforge-elements/src/kani_proofs.rs (compiled under `cfg(kani)`)
#[cfg(kani)]
mod proofs {
    use crate::attrs::{self, Issue};
    use crate::dynamic_attrs;
    use espf::context::{AttrOp, ParsedNode, TagAttribute};
    use espforge_schema::{AttrDef, AttrKind};
    use std::borrow::Cow;

    fn any_ascii_str<const N: usize>(buf: &[u8; N]) -> &str {
        let len: usize = kani::any();
        kani::assume(len <= N);
        for i in 0..len {
            kani::assume(buf[i].is_ascii() && buf[i] != 0);
        }
        core::str::from_utf8(&buf[..len]).unwrap()
    }

    fn node_with<'a>(key: &'a str, val: &'a str) -> ParsedNode<'a> {
        ParsedNode {
            tag_name: "test",
            id: Cow::Borrowed("id0"),
            attributes: vec![TagAttribute {
                key,
                op: AttrOp::Set,
                key_offset: 0,
                val: Cow::Borrowed(val),
                val_offset: 0,
            }],
            offset: 0,
        }
    }

    /// Proves `attrs::hex` (used by `build.rs`) and `dynamic_attrs::check(Hex)`
    /// accept/reject the exact same inputs for every ASCII string up to 6 bytes.
    #[kani::proof]
    #[kani::unwind(8)]
    fn hex_coercion_has_no_drift() {
        let buf: [u8; 6] = kani::any();
        let val = any_ascii_str(&buf);
        let node = node_with("address", val);
        let attr = AttrDef {
            name: "address".into(),
            kind: AttrKind::Hex,
            required: true,
            default: None,
            range: None,
            help: None,
            span: 0..0,
        };

        let static_ok = attrs::hex(&node, "address").is_ok();
        let dynamic_ok = dynamic_attrs::check("address", &attr, val).is_ok();
        assert_eq!(static_ok, dynamic_ok);
    }

    /// Proves `attrs::number_in` and `dynamic_attrs::check(U32)` agree for any
    /// arbitrary bounds `(low, high)` and any ASCII input up to 6 bytes.
    #[kani::proof]
    #[kani::unwind(8)]
    fn ranged_u32_coercion_has_no_drift() {
        let buf: [u8; 6] = kani::any();
        let val = any_ascii_str(&buf);
        let low: u32 = kani::any();
        let high: u32 = kani::any();
        kani::assume(low <= high);

        let node = node_with("mode", val);
        let attr = AttrDef {
            name: "mode".into(),
            kind: AttrKind::U32,
            required: true,
            default: None,
            range: Some((low, high)),
            help: None,
            span: 0..0,
        };

        let static_ok = attrs::number_in(&node, "mode", low, high).is_ok();
        let dynamic_ok = dynamic_attrs::check("mode", &attr, val).is_ok();
        assert_eq!(static_ok, dynamic_ok);
    }

    /// Proves `attrs::flag` and `dynamic_attrs::check(Bool)` are identical and panic-free.
    #[kani::proof]
    #[kani::unwind(8)]
    fn bool_coercion_has_no_drift() {
        let buf: [u8; 6] = kani::any();
        let val = any_ascii_str(&buf);
        let node = node_with("active", val);
        let attr = AttrDef {
            name: "active".into(),
            kind: AttrKind::Bool,
            required: true,
            default: None,
            range: None,
            help: None,
            span: 0..0,
        };

        assert_eq!(
            attrs::flag(&node, "active").is_ok(),
            dynamic_attrs::check("active", &attr, val).is_ok()
        );
    }
}
```

Run it with `cargo kani -p espforge-elements` (note `dynamic_attrs::check` is currently private—make it `pub(crate)` for the proof module).

---

### B. Alloy 6 Specification (Pipeline-Wide No-Drift Model)

This Alloy model formalizes the relationship between `Schema` (`AttrDef`), `StaticGen` (`build.rs`), `DynamicVal` (`dynamic_attrs.rs`), and `Lowering` (`devices/recipe.rs`). Crucially, it **exposes the exact two bugs in `0.9.4`** (`AttrKind::List` divergence and unvalidated `default`s) and proves that adding the fixes in §1 eliminates every counterexample.

```alloy
module EspforgeAttrNoDrift

enum AttrKind { Ident, Str, Pin, Hex, U32, Bool, Choice, Ref, PinOrRef, List }
enum Presence { Required, OptDefault, OptNone }
enum Input { Absent, Empty, ValidVal, BadVal, ListAppend }
enum Outcome { Accept, ErrMissing, ErrInvalid, ErrUnknown, SchemaPanic }

sig AttrDef {
    kind: one AttrKind,
    presence: one Presence,
    defaultValid: one Bool
}

// Well-formedness enforced by schema loader (`parse_attr`).
// In 0.9.4, `defaultValid` is NOT enforced by `parse_attr`!
pred validSchemaAttr[a: AttrDef] {
    (a.presence = OptDefault) implies (a.defaultValid = True)
}

// Static path: `espforge-elements/build.rs` + `attrs.rs`
fun staticValidate[a: AttrDef, inp: Input]: Outcome {
    // `build.rs` panics on `List`, optional `Ident`, optional default on `Pin`/`Ref`/`PinOrRef`
    (a.kind = List) => SchemaPanic else
    (a.kind = Ident and a.presence != Required) => SchemaPanic else
    (a.presence = OptDefault and a.kind in (Pin + Ref + PinOrRef)) => SchemaPanic else
    (a.presence = OptDefault and a.defaultValid = False) => SchemaPanic else
    (inp = Absent) => (
        (a.presence = Required) => ErrMissing else Accept
    ) else
    (inp = Empty) => (
        (a.kind = Ident and a.presence = Required) => ErrMissing else
        (a.kind in (Str + Ref + PinOrRef)) => Accept else ErrInvalid
    ) else
    (inp = BadVal) => (
        // `attrs.rs` does not validate `Str`, `Ref`, or `PinOrRef` syntax
        (a.kind in (Str + Ref + PinOrRef)) => Accept else ErrInvalid
    ) else
    (inp = ListAppend) => ErrInvalid else
    Accept
}

// Dynamic path: `espforge-elements/src/dynamic_attrs.rs` (post-fix)
fun dynamicValidate[a: AttrDef, inp: Input]: Outcome {
    (a.kind = List) => SchemaPanic else
    (inp = Absent) => (
        (a.presence = Required) => ErrMissing else Accept
    ) else
    (inp = Empty) => (
        (a.kind = Ident and a.presence = Required) => ErrMissing else
        (a.kind in (Str + Ref + PinOrRef)) => Accept else ErrInvalid
    ) else
    (inp = BadVal) => (
        (a.kind in (Str + Ref + PinOrRef)) => Accept else ErrInvalid
    ) else
    (inp = ListAppend) => ErrInvalid else
    Accept
}

// Lowering consumer: `devices/recipe.rs` reading the validated result
pred loweringSafe[a: AttrDef, inp: Input] {
    let out = dynamicValidate[a, inp] |
    out = Accept implies (
        // Either an explicit valid value was supplied, or the schema default is valid
        (inp = ValidVal) or
        (inp in (Empty + BadVal) and a.kind in (Str + Ref + PinOrRef)) or
        (inp = Absent and a.presence = OptNone) or
        (inp = Absent and a.presence = OptDefault and a.defaultValid = True)
    )
}

// 1. Static and dynamic paths agree on every schema-valid AttrDef supported by `build.rs`
assert StaticMatchesDynamic {
    all a: AttrDef, inp: Input |
        (validSchemaAttr[a] and staticValidate[a, inp] != SchemaPanic)
            implies staticValidate[a, inp] = dynamicValidate[a, inp]
}

// 2. No unvalidated default or malformed value can reach `lower_recipe`
assert LoweringNeverReceivesInvalidDefault {
    all a: AttrDef, inp: Input |
        validSchemaAttr[a] implies loweringSafe[a, inp]
}

check StaticMatchesDynamic for 6
check LoweringNeverReceivesInvalidDefault for 6
```

* If you comment out `validSchemaAttr[a]` (representing `0.9.4` before fixing `parse_attr`), Alloy immediately produces the counterexample `{ a.presence = OptDefault, a.defaultValid = False, inp = Absent }`: `dynamicValidate` returns `Accept` and `loweringSafe` fails (`LowerRecipe` silently consumes an invalid default).
* If you remove `(a.kind = List) => SchemaPanic` from `dynamicValidate`, Alloy produces the `0.9.4` counterexample `{ a.kind = List }` between `StaticGen` (`SchemaPanic`) and `DynamicVal` (`ErrInvalid`).

---

## 4. Keep the Proofs Connected in CI

A formal spec or property test only stops drift if it runs on every schema/attribute edit:

1. **Gate `cargo test --workspace`** on both the differential `proptest` (`generated_and_dynamic_validators_never_drift`) and `core_reader_matches_espf_schema_kdl`. Both run on the host in milliseconds with no ESP toolchain or network needed.
2. **Add a CI step for Kani & Alloy** (using `model-checking/kani-github-action` and an Alloy CLI check in `.github/workflows/ci.yml`), so any edit to `attrs.rs`, `dynamic_attrs.rs`, or `espf.schema.kdl` re-verifies equivalence automatically.
