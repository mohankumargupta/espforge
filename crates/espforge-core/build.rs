//! Build-time catalogue: validates the chip catalogue against
//! `esp-metadata-generated`, parses the bundled KDL schema and scans examples.
#![allow(dead_code, unused_imports, unused_variables)]

#[allow(dead_code)]
#[path = "src/chips_model.rs"]
mod chips_model;
#[allow(dead_code)]
#[path = "src/deps.rs"]
mod deps;
#[allow(dead_code)]
#[path = "src/driver_parse.rs"]
mod driver_parse;
#[allow(dead_code)]
#[path = "src/error.rs"]
mod error;
#[allow(dead_code)]
#[path = "src/examples_scan.rs"]
mod examples_scan;
#[allow(dead_code)]
#[path = "src/kdl_read.rs"]
mod kdl_read;
#[allow(dead_code)]
#[path = "src/ids.rs"]
mod ids;
#[path = "src/diag.rs"]
mod diag;
#[allow(dead_code)]
#[path = "src/schema.rs"]
mod schema;
#[allow(dead_code)]
#[path = "src/template.rs"]
mod template;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use deps::Dependency;
use driver_parse::{
    AddressNeed, AsyncMode, CtorArg, DeviceArg, DriverRecipe, PoolBus, RecipePart, RmtBusConfig,
    RmtBusDirection, RmtBusIdle, Runtimes, Step,
};
use examples_scan::{FORMAT_REFERENCE, extract_title, is_banner, parse_manifest};
use schema::{
    AttrDef, AttrKind, BindingContract, BindingStyle, Codegen, CodegenMode, CodegenRuntime, Compat,
    CsPolarity, DeviceValue, DeviceValueKind, Direction, Element, EndpointTemplate, Example,
    IdLimit, IdRule, Kind, OptValue, OptionDef, ParamKind, PartAttr, PartSource, PeripheralDecl,
    PeripheralKind, PeripheralName, PeripheralParam, PeripheralPin, PeripheralSlot, PinDirection,
    PinUsage, Recipe, Requires, Schema, Section, ServiceField, ServiceRecipe, TlsPolicy,
    UniqueParam,
};

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=data");
    println!("cargo:rerun-if-changed=../../examples");
    for f in ["src/chips_model.rs","src/deps.rs","src/driver_parse.rs","src/error.rs","src/examples_scan.rs","src/kdl_read.rs","src/schema.rs","src/template.rs","src/ids.rs","src/diag.rs"] {
        println!("cargo:rerun-if-changed={f}");
    }

    let chips_src = std::fs::read_to_string(manifest_dir.join("data/chips.kdl")).unwrap();
    let chips = chips_model::load(&chips_src).expect("chips.kdl must load");
    validate_chips_against_metadata(&chips);

    let data = manifest_dir.join("data");
    let read = |name: &str| std::fs::read_to_string(data.join(name)).unwrap();
    let core = read("espf.schema.kdl");
    let services = read("services.schema.kdl");
    let peripherals = read("peripherals.kdl");
    let manifests: Vec<(String, String)> = espforge_drivers_manifest::MANIFESTS
        .iter()
        .map(|(tag, text)| ((*tag).to_string(), (*text).to_string()))
        .collect();
    let driver_tags: Vec<String> = manifests.iter().map(|(tag, _)| tag.clone()).collect();
    let mut sources: Vec<&str> = vec![&core, &services, &peripherals];
    for (_, text) in &manifests {
        sources.push(text.as_str());
    }
    let loaded_schema = schema::load_all(&sources).expect("bundled schema must compose");

    let examples_root = manifest_dir.join("../../examples");
    let examples = scan_examples(&examples_root);

    let mut out = String::new();
    emit_bundled_driver_tags(&mut out, &driver_tags);
    emit_chips(&mut out, &chips);
    emit_schema(&mut out, &loaded_schema);
    emit_examples(&mut out, &examples, &examples_root);
    std::fs::write(out_dir.join("bundled.rs"), out).unwrap();

    let mut rodata = String::new();
    emit_rodata_chips(&mut rodata, &chips);
    std::fs::write(out_dir.join("chips.rs"), rodata).unwrap();
}

fn emit_bundled_driver_tags(out: &mut String, tags: &[String]) {
    let items = tags
        .iter()
        .map(|tag| format!("\"{tag}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(out, "pub const BUNDLED_DRIVER_TAGS: &[&str] = &[{items}];");
}

// ------------------------------------------------------------------ metadata

fn metadata_chip(name: &str) -> Option<esp_metadata_generated::Chip> {
    esp_metadata_generated::Chip::iter().find(|chip| chip.name() == name)
}

fn metadata_pins(chip: esp_metadata_generated::Chip, words: &[&str]) -> Vec<u8> {
    let mut pins: Vec<u8> = chip
        .pins()
        .iter()
        .filter(|info| {
            info.limitations
                .iter()
                .any(|limitation| words.contains(limitation))
        })
        .map(|info| info.pin as u8)
        .collect();
    pins.sort_unstable();
    pins
}

fn metadata_value(chip: esp_metadata_generated::Chip, name: &str) -> Option<u8> {
    let prefix = format!("{name}=\"");
    chip.all_symbols()
        .iter()
        .find_map(|symbol| symbol.strip_prefix(&prefix))
        .and_then(|rest| rest.strip_suffix('"'))
        .and_then(|value| value.parse().ok())
}

fn validate_chips_against_metadata(chips: &[chips_model::ChipInfo]) {
    let mut errors = Vec::new();
    for metadata in esp_metadata_generated::Chip::iter() {
        if !chips.iter().any(|chip| chip.name == metadata.name()) {
            errors.push(format!(
                "metadata chip `{}` has no catalogue block",
                metadata.name()
            ));
        }
    }
    for chip in chips {
        let Some(metadata) = metadata_chip(&chip.name) else {
            errors.push(format!("chip `{}` is not in esp-metadata", chip.name));
            continue;
        };
        let total = metadata
            .pins()
            .iter()
            .map(|info| info.pin as u8 + 1)
            .max()
            .unwrap_or(0);
        if chip.pins.pins != total {
            errors.push(format!(
                "chip `{}`: pins total {} != metadata {}",
                chip.name, chip.pins.pins, total
            ));
        }
        for (word, expected, actual) in [
            (
                "input_only",
                metadata_pins(metadata, &["input_only"]),
                &chip.pins.input_only,
            ),
            (
                "strapping",
                metadata_pins(metadata, &["strapping"]),
                &chip.pins.strapping,
            ),
            (
                "flash",
                metadata_pins(
                    metadata,
                    &["spi_flash", "spi_psram", "octal_flash", "octal_psram"],
                ),
                &chip.pins.flash,
            ),
        ] {
            if expected != *actual {
                errors.push(format!(
                    "chip `{}`: {word} pins {actual:?} != metadata {expected:?}",
                    chip.name
                ));
            }
        }
        if let Some(adc) = &chip.adc {
            for (unit, symbol, pins) in [
                ("adc1", "soc_has_adc1", &adc.adc1),
                ("adc2", "soc_has_adc2", &adc.adc2),
            ] {
                let has = metadata_has(&metadata, &[symbol]) > 0;
                if has && pins.is_empty() {
                    errors.push(format!(
                        "chip `{}`: metadata has {symbol} but the catalogue has no {unit} pin list",
                        chip.name
                    ));
                }
                if !has && !pins.is_empty() {
                    errors.push(format!(
                        "chip `{}`: catalogue lists {unit} pins but metadata has no {symbol}",
                        chip.name
                    ));
                }
            }
            for (unit, pins) in [("adc1", &adc.adc1), ("adc2", &adc.adc2)] {
                if let Some(pin) = pins.iter().find(|pin| **pin >= chip.pins.pins) {
                    errors.push(format!(
                        "chip `{}`: {unit} pin {pin} is outside 0..{}",
                        chip.name, chip.pins.pins
                    ));
                }
                if pins.windows(2).any(|pair| pair[0] == pair[1]) {
                    errors.push(format!(
                        "chip `{}`: {unit} pin list repeats a pin",
                        chip.name
                    ));
                }
            }
        }
        if let Some(count) = metadata_value(metadata, "ledc_channel_count")
            && let Some(ledc) = chip.ledc
            && ledc.channels != count
        {
            errors.push(format!(
                "chip `{}`: ledc channels {} != metadata {}",
                chip.name, ledc.channels, count
            ));
        }
    }
    if !errors.is_empty() {
        panic!(
            "chip catalogue disagrees with esp-metadata:\n{}",
            errors.join("\n")
        );
    }
}

fn mask(pins: &[u8]) -> u64 {
    pins.iter().fold(0u64, |mask, pin| mask | (1u64 << pin))
}

fn emit_chips(out: &mut String, chips: &[chips_model::ChipInfo]) {
    let mut defs = String::new();
    for chip in chips {
        let metadata = metadata_chip(&chip.name).expect("validated above");
        let target = metadata.target();
        let desc_id = 0u32;
        let board_id = 0u32;
        let target_id = 0u32;
        let pins = &chip.pins;
        let rmt_tx = chip.rmt.as_ref().map(|r| mask(&r.tx_channels)).unwrap_or(0);
        let rmt_rx = chip.rmt.as_ref().map(|r| mask(&r.rx_channels)).unwrap_or(0);
        let rmt_base = chip.rmt.as_ref().map(|r| r.base_mhz).unwrap_or(0);
        let adc1 = chip.adc.as_ref().map(|a| mask(&a.adc1)).unwrap_or(0);
        let adc2 = chip.adc.as_ref().map(|a| mask(&a.adc2)).unwrap_or(0);
        let ledc = chip.ledc.unwrap_or(chips_model::LedcCaps {
            timers: 0,
            channels: 0,
            max_duty_bits: 0,
        });
        let _ = writeln!(
            defs,
            "    ChipDef {{ input_only: {}u64, flash: {}u64, strapping: {}u64, rmt_tx: {}u64, rmt_rx: {}u64, adc1: {}u64, adc2: {}u64, description: StrId({}u32), wokwi_board: StrId({}u32), target: StrId({}u32), rmt_base_mhz: {}u16, is_xtensa: {}, pin_count: {}u8, i2c_count: {}u8, spi_count: {}u8, uart_count: {}u8, ledc_timers: {}u8, ledc_channels: {}u8, ledc_max_duty_bits: {}u8, pcnt_units: {}u8 }},",
            mask(&pins.input_only),
            mask(&pins.flash),
            mask(&pins.strapping),
            rmt_tx,
            rmt_rx,
            adc1,
            adc2,
            desc_id,
            board_id,
            target_id,
            rmt_base,
            metadata.is_xtensa(),
            pins.pins,
            metadata_has(&metadata, &["soc_has_i2c0", "soc_has_i2c1"]) as u8,
            metadata_has(&metadata, &["soc_has_spi2", "soc_has_spi3"]) as u8,
            metadata_has(
                &metadata,
                &["soc_has_uart0", "soc_has_uart1", "soc_has_uart2"]
            ) as u8,
            ledc.timers,
            ledc.channels,
            ledc.max_duty_bits,
            chip.pcnt_units.unwrap_or(0),
        );
    }

    let _ = writeln!(out, "pub static CHIP_NAMES: &[&str] = &[");
    for chip in chips {
        let _ = writeln!(out, "    {:?},", chip.name);
    }
    let _ = writeln!(out, "];");
    let _ = writeln!(out, "pub static CHIP_DEFS: &[ChipDef] = &[\n{}];", defs);
    let _ = writeln!(
        out,
        "pub static CHIP_DESCRIPTIONS: &[&str] = &[{}];",
        chips
            .iter()
            .map(|c| format!("{:?}", c.description))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(
        out,
        "pub static CHIP_WOKWI_BOARDS: &[&str] = &[{}];",
        chips
            .iter()
            .map(|c| format!("{:?}", c.wokwi_board))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(
        out,
        "pub static CHIP_TARGETS: &[&str] = &[{}];",
        chips
            .iter()
            .map(|c| {
                let target = metadata_chip(&c.name).unwrap().target();
                format!("{:?}", target)
            })
            .collect::<Vec<_>>()
            .join(", ")
    );
    let flags = |pred: &dyn Fn(esp_metadata_generated::Chip) -> bool| {
        chips
            .iter()
            .map(|c| metadata_chip(&c.name).is_some_and(pred).to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = writeln!(
        out,
        "pub static CHIP_HAS_WIFI: &[bool] = &[{}];",
        flags(&|m| m.contains("soc_has_wifi"))
    );
    let _ = writeln!(
        out,
        "pub static CHIP_HAS_RMT: &[bool] = &[{}];",
        flags(&|m| m.contains("soc_has_rmt"))
    );
    let _ = writeln!(
        out,
        "pub static CHIP_HAS_LEDC: &[bool] = &[{}];",
        flags(&|m| m.contains("soc_has_ledc"))
    );
    let _ = writeln!(
        out,
        "pub static CHIP_HAS_USB_JTAG: &[bool] = &[{}];",
        flags(&|m| m.contains("usb_serial_jtag_driver_supported"))
    );
    let _ = writeln!(out, "pub static CHIP_PERIPHERALS: &[&[&str]] = &[");
    for chip in chips {
        let metadata = metadata_chip(&chip.name).unwrap();
        let list: Vec<String> = metadata
            .all_symbols()
            .iter()
            .filter_map(|s| s.strip_prefix("soc_has_"))
            .map(|s| format!("{:?}", s))
            .collect();
        let _ = writeln!(out, "    &[{}],", list.join(", "));
    }
    let _ = writeln!(out, "];");
    let _ = writeln!(
        out,
        "pub static SUPPORTED_CHIPS: &[&str] = &[{}];",
        esp_metadata_generated::Chip::iter()
            .map(|c| format!("{:?}", c.name()))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

fn metadata_has(chip: &esp_metadata_generated::Chip, symbols: &[&str]) -> usize {
    symbols
        .iter()
        .filter(|symbol| chip.contains(symbol))
        .count()
}

// -------------------------------------------------------------------- schema

fn s(text: &str) -> String {
    format!("{:?}.to_string()", text)
}
fn os(text: &Option<String>) -> String {
    match text {
        Some(text) => format!("Some({})", s(text)),
        None => "None".to_string(),
    }
}
fn ov(text: &Option<String>) -> String {
    match text {
        Some(text) => format!("Some({})", s(text)),
        None => "None".to_string(),
    }
}
fn sv(items: &[String]) -> String {
    format!(
        "vec![{}]",
        items.iter().map(|x| s(x)).collect::<Vec<_>>().join(", ")
    )
}
fn osv(items: &Option<Vec<String>>) -> String {
    match items {
        Some(items) => format!("Some({})", sv(items)),
        None => "None".to_string(),
    }
}
fn sa(items: &[String]) -> String {
    format!(
        "vec![{}]",
        items
            .iter()
            .map(|x| format!("{:?}.to_string()", x))
            .collect::<Vec<_>>()
            .join(", ")
    )
}
fn diag(code: crate::diag::DiagCode) -> String {
    format!("DiagCode::new({:?})", code.as_str())
}

fn emit_attr_kind(kind: &AttrKind) -> String {
    match kind {
        AttrKind::Ident => "AttrKind::Ident".into(),
        AttrKind::Str => "AttrKind::Str".into(),
        AttrKind::Pin => "AttrKind::Pin".into(),
        AttrKind::Freq => "AttrKind::Freq".into(),
        AttrKind::Hex => "AttrKind::Hex".into(),
        AttrKind::U32 => "AttrKind::U32".into(),
        AttrKind::Bool => "AttrKind::Bool".into(),
        AttrKind::Choice(items) => format!("AttrKind::Choice({})", sv(items)),
        AttrKind::Ref { to } => format!("AttrKind::Ref {{ to: {} }}", sv(to)),
        AttrKind::PinOrRef => "AttrKind::PinOrRef".into(),
        AttrKind::List(inner) => format!("AttrKind::List(Box::new({}))", emit_attr_kind(inner)),
    }
}

fn range_expr() -> &'static str {
    "0..0"
}

fn emit_attr(def: &AttrDef) -> String {
    format!(
        "AttrDef {{ name: {}, kind: {}, required: {}, default: {}, range: {}, help: {}, span: {} }}",
        s(&def.name),
        emit_attr_kind(&def.kind),
        def.required,
        os(&def.default),
        def.range
            .map_or("None".into(), |(a, b)| format!("Some(({a}, {b}))")),
        os(&def.help),
        range_expr()
    )
}

fn emit_example(def: &Example) -> String {
    format!(
        "Example {{ title: {}, fragment: {} }}",
        s(&def.title),
        s(&def.fragment)
    )
}

fn emit_dep(def: &Dependency) -> String {
    format!(
        "Dependency {{ package: {}, version: {}, path: {}, git: {}, rev: {}, features: {}, async_features: {}, async_default_features: {}, default_features: {}, modes_are_exclusive: {} }}",
        s(&def.package),
        os(&def.version),
        os(&def.path),
        os(&def.git),
        os(&def.rev),
        sv(&def.features),
        sv(&def.async_features),
        def.async_default_features
            .map_or("None".into(), |b| format!("Some({b})")),
        def.default_features,
        def.modes_are_exclusive
    )
}

fn emit_recipe(r: &Recipe) -> String {
    format!(
        "Recipe {{ pin: {}, direction: {}, runtime: {}, invalid: {}, span: {} }}",
        s(&r.pin),
        match r.direction {
            Direction::Input => "Direction::Input",
            Direction::Output => "Direction::Output",
        },
        s(&r.runtime),
        diag(r.invalid),
        range_expr()
    )
}

fn emit_service(r: &ServiceRecipe) -> String {
    let fields = r.fields.iter().map(|f| format!(
        "ServiceField {{ name: {}, expr: {}, min: {}, range: {}, non_empty: {}, is_const: {}, span: {} }}",
        s(&f.name), os(&f.expr), f.min.map_or("None".into(), |m| format!("Some({m})")),
        f.range.map_or("None".into(), |(a,b)| format!("Some(({a}, {b}))")), f.non_empty, f.is_const, range_expr()
    )).collect::<Vec<_>>().join(", ");
    format!(
        "ServiceRecipe {{ network: {}, feature: {}, ty: {}, new: {}, storage: {}, config: {}, heap_bytes: {}, requires_embassy: {}, tls_policy: {}, fields: vec![{}], args: {}, span: {} }}",
        s(&r.network),
        s(&r.feature),
        s(&r.ty),
        s(&r.new),
        os(&r.storage),
        os(&r.config),
        r.heap_bytes.map_or("None".into(), |h| format!("Some({h})")),
        r.requires_embassy,
        match r.tls_policy {
            Some(TlsPolicy::UnverifiedOnly) => "Some(TlsPolicy::UnverifiedOnly)",
            None => "None",
        },
        fields,
        sv(&r.args),
        range_expr()
    )
}

fn emit_driver(d: &DriverRecipe) -> String {
    let args = d.args.iter().map(|a| match a {
        CtorArg::Bus => "CtorArg::Bus".to_string(),
        CtorArg::Address => "CtorArg::Address".to_string(),
        CtorArg::Slot(device) => format!(
            "CtorArg::Slot(DeviceArg {{ name: {}, map: {}, pin: {}, direction: {}, open_drain: {}, irq: {}, level: {}, pull: {}, span: {} }})",
            s(&device.name),
            device.map.as_ref().map_or("None".into(), |m| {
                let items = m.iter().map(|(k,v)| format!("({}, {})", s(k), s(v))).collect::<Vec<_>>().join(", ");
                format!("Some(vec![{items}])")
            }),
            os(&device.pin),
            match device.direction { PinDirection::Input => "PinDirection::Input", PinDirection::Output => "PinDirection::Output", PinDirection::Bidirectional => "PinDirection::Bidirectional", PinDirection::OpenDrain => "PinDirection::OpenDrain" },
            device.open_drain,
            device.irq,
            device.level.map_or("None".into(), |x| format!("Some({:?})", x)),
            device.pull.map_or("None".into(), |x| format!("Some({:?})", x)),
            range_expr()
        ),
        CtorArg::Fixed { text, .. } => format!(
            "CtorArg::Fixed {{ text: {}, span: {} }}",
            s(text), range_expr()
        ),
    }).collect::<Vec<_>>().join(", ");
    let steps = d.steps.iter().map(emit_step).collect::<Vec<_>>().join(", ");
    let parts = d
        .parts
        .iter()
        .map(|p| {
            let attrs = p
                .attrs
                .iter()
                .map(|a| {
                    format!(
                        "PartAttr {{ name: {}, source: {}, span: {} }}",
                        s(&a.name),
                        match &a.source {
                            PartSource::From(x) => format!("PartSource::From({})", s(x)),
                            PartSource::Value(x) => format!("PartSource::Value({})", s(x)),
                        },
                        range_expr()
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "RecipePart {{ tag: {}, attrs: vec![{}], span: {} }}",
                s(&p.tag),
                attrs,
                range_expr()
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let rmt = d.rmt.map_or("None".into(), |r| format!(
        "Some(RmtBusConfig {{ direction: {}, clk_divider: {}, idle_level: {}, carrier_hz: {}, duty: {} }})",
        match r.direction { RmtBusDirection::Tx => "RmtBusDirection::Tx", RmtBusDirection::Rx => "RmtBusDirection::Rx" },
        r.clk_divider,
        match r.idle_level { RmtBusIdle::Low => "RmtBusIdle::Low", RmtBusIdle::High => "RmtBusIdle::High" },
        r.carrier_hz.map_or("None".into(), |c| format!("Some({c})")), r.duty
    ));
    let pool = d.pool.as_ref().map_or("None".into(), |p| {
        format!(
            "Some(PoolBus {{ slot: {}, pin: {}, pin_direction: {}, values: {} }})",
            s(&p.slot),
            os(&p.pin),
            match p.pin_direction {
                PinDirection::Input => "PinDirection::Input",
                PinDirection::Output => "PinDirection::Output",
                PinDirection::Bidirectional => "PinDirection::Bidirectional",
                PinDirection::OpenDrain => "PinDirection::OpenDrain",
            },
            sv(&p.values)
        )
    });
    let async_mode = emit_async_mode(&d.async_mode);
    let transports = d
        .transports
        .iter()
        .map(emit_driver)
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "DriverRecipe {{ bus: {}, rmt: {}, pool: {}, feature: {}, kind: {}, ty: {}, new: {}, literal: {}, fallible: {}, deps: {}, args: vec![{}], steps: vec![{}], runtimes: Runtimes {{ blocking: {}, asynchronous: {} }}, async_mode: {}, endpoint: {}, spi_config: {}, cs_less: {}, cs_polarity: {}, address: {}, address_default: {}, address_allowed: {}, address_map: {}, parts: vec![{}], dependencies: vec![{}], transports: vec![{}], passthrough: {}, span: {} }}",
        s(&d.bus),
        rmt,
        pool,
        s(&d.feature),
        s(&d.kind),
        s(&d.ty),
        s(&d.new),
        d.literal,
        d.fallible,
        sv(&d.deps),
        args,
        steps,
        d.runtimes.blocking,
        d.runtimes.asynchronous,
        async_mode,
        os(&d.endpoint),
        d.spi_config,
        d.cs_less,
        match d.cs_polarity {
            CsPolarity::ActiveLow => "CsPolarity::ActiveLow",
            CsPolarity::ActiveHigh => "CsPolarity::ActiveHigh",
        },
        match d.address {
            AddressNeed::None => "AddressNeed::None".to_string(),
            AddressNeed::Any => "AddressNeed::Any".to_string(),
            AddressNeed::Fixed(x) => format!("AddressNeed::Fixed({x})"),
        },
        d.address_default
            .map_or("None".into(), |x| format!("Some({x})")),
        d.address_allowed
            .map_or("None".into(), |(a, b)| format!("Some(({a}, {b}))")),
        d.address_map.as_ref().map_or("None".into(), |m| {
            let items = m
                .iter()
                .map(|(a, b)| format!("({a}, {})", s(b)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("Some(vec![{items}])")
        }),
        parts,
        d.dependencies
            .iter()
            .map(emit_dep)
            .collect::<Vec<_>>()
            .join(", "),
        transports,
        d.passthrough,
        range_expr()
    )
}

fn emit_step(st: &Step) -> String {
    format!(
        "Step {{ text: {}, awaits: {}, rebind: {}, fallible: {}, span: {} }}",
        s(&st.text),
        st.awaits,
        st.rebind,
        st.fallible,
        range_expr()
    )
}

fn emit_async_mode(a: &AsyncMode) -> String {
    format!(
        "AsyncMode {{ ty: {}, new: {}, literal: {}, feature: {}, endpoint: {}, steps: vec![{}], awaits: {} }}",
        os(&a.ty),
        os(&a.new),
        a.literal,
        os(&a.feature),
        os(&a.endpoint),
        a.steps.iter().map(emit_step).collect::<Vec<_>>().join(", "),
        a.awaits
    )
}

fn emit_peripheral_decl(p: &PeripheralDecl) -> String {
    let attrs = p.attrs.iter().map(emit_attr).collect::<Vec<_>>().join(", ");
    let examples = p
        .examples
        .iter()
        .map(emit_example)
        .collect::<Vec<_>>()
        .join(", ");
    let deps = p
        .dependencies
        .iter()
        .map(emit_dep)
        .collect::<Vec<_>>()
        .join(", ");
    let ids = format!(
        "IdRule {{ prefix: {}, family: {}, fixed: {}, instances: {}, any: {}, limit: {} }}",
        s(&p.ids.prefix),
        p.ids
            .family
            .map_or("None".into(), |(a, b)| format!("Some(({a}, {b}))")),
        os(&p.ids.fixed),
        os(&p.ids.instances),
        p.ids.any,
        match p.ids.limit {
            IdLimit::Chip => "IdLimit::Chip",
            IdLimit::Offered => "IdLimit::Offered",
        }
    );
    let pname = match &p.peripheral {
        PeripheralName::Id => "PeripheralName::Id".into(),
        PeripheralName::Attr(x) => format!("PeripheralName::Attr({})", s(x)),
        PeripheralName::Fixed(x) => format!("PeripheralName::Fixed({})", s(x)),
    };
    let pins = p
        .pins
        .iter()
        .map(|pin| {
            format!(
                "PeripheralPin {{ name: {}, attr: {}, usage: {}, optional: {} }}",
                s(&pin.name),
                s(&pin.attr),
                match pin.usage {
                    PinUsage::Bidirectional => "PinUsage::Bidirectional",
                    PinUsage::Unspecified => "PinUsage::Unspecified",
                },
                pin.optional
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let params = p.params.iter().map(|param| format!(
        "PeripheralParam {{ name: {}, attr: {}, kind: {}, default: {}, default_from: {}, code: {} }}",
        s(&param.name), s(&param.attr),
        match param.kind { ParamKind::Khz => "ParamKind::Khz", ParamKind::Hz => "ParamKind::Hz", ParamKind::Number => "ParamKind::Number", ParamKind::Bits => "ParamKind::Bits" },
        param.default.map_or("None".into(), |x| format!("Some({x})")), os(&param.default_from),
        param.code.map_or("None".into(), |c| format!("Some({})", diag(c)))
    )).collect::<Vec<_>>().join(", ");
    let slots = p
        .slots
        .iter()
        .map(|slot| {
            format!(
                "PeripheralSlot {{ name: {}, capability: {}, table: {}, unit: {} }}",
                s(&slot.name),
                s(&slot.capability),
                s(&slot.table),
                slot.unit
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let codegen = p.codegen.as_ref().map_or("None".into(), |c| {
        format!(
            "Some(Codegen {{ runtimes: vec![{}], device: vec![{}] }})",
            c.runtimes
                .iter()
                .map(emit_codegen_runtime)
                .collect::<Vec<_>>()
                .join(", "),
            c.device
                .iter()
                .map(|v| format!(
                    "DeviceValue {{ name: {}, kind: {}, from: {}, direction: {}, choices: {} }}",
                    s(&v.name),
                    match v.kind {
                        DeviceValueKind::Slot => "DeviceValueKind::Slot",
                        DeviceValueKind::Param => "DeviceValueKind::Param",
                        DeviceValueKind::Pin => "DeviceValueKind::Pin",
                        DeviceValueKind::Text => "DeviceValueKind::Text",
                        DeviceValueKind::Flag => "DeviceValueKind::Flag",
                    },
                    os(&v.from),
                    v.direction.map_or("None".into(), |d| format!(
                        "Some({})",
                        match d {
                            PinDirection::Input => "PinDirection::Input",
                            PinDirection::Output => "PinDirection::Output",
                            PinDirection::Bidirectional => "PinDirection::Bidirectional",
                            PinDirection::OpenDrain => "PinDirection::OpenDrain",
                        }
                    )),
                    sv(&v.choices)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        )
    });
    let binding = format!(
        "BindingContract {{ style: {}, unique_param: {}, single_peer: {}, match_project_runtime: {}, whole_block_mode: {} }}",
        match p.binding.style {
            BindingStyle::None => "BindingStyle::None",
            BindingStyle::Address => "BindingStyle::Address",
            BindingStyle::SpiConfig => "BindingStyle::SpiConfig",
            BindingStyle::Pool => "BindingStyle::Pool",
            BindingStyle::Rmt => "BindingStyle::Rmt",
        },
        p.binding
            .unique_param
            .as_ref()
            .map_or("None".into(), |u| format!(
                "Some(UniqueParam {{ name: {}, code: {}, noun: {} }})",
                s(&u.name),
                diag(u.code),
                s(&u.noun)
            )),
        p.binding.single_peer,
        p.binding.match_project_runtime,
        p.binding.whole_block_mode
    );
    format!(
        "PeripheralDecl {{ tag: {}, provides: {}, summary: {}, description: {}, attrs: vec![{}], examples: vec![{}], see_also: {}, dependencies: vec![{}], kind: {}, exclusive: {}, ids: {}, peripheral: {}, pins: vec![{}], params: vec![{}], slots: vec![{}], codegen: {}, chip_gate: {}, runtime_feature: {}, binding: {}, invalid_id: {}, invalid_pin: {}, invalid_frequency: {}, unsupported: {}, table_noun: {}, noun: {}, source: {}, span: {} }}",
        s(&p.tag),
        s(&p.provides),
        os(&p.summary),
        os(&p.description),
        attrs,
        examples,
        sv(&p.see_also),
        deps,
        match p.kind {
            PeripheralKind::Singleton => "PeripheralKind::Singleton",
            PeripheralKind::Pool => "PeripheralKind::Pool",
        },
        p.exclusive,
        ids,
        pname,
        pins,
        params,
        slots,
        codegen,
        os(&p.chip_gate),
        os(&p.runtime_feature),
        binding,
        diag(p.invalid_id),
        diag(p.invalid_pin),
        diag(p.invalid_frequency),
        p.unsupported
            .map_or("None".into(), |c| format!("Some({})", diag(c))),
        os(&p.table_noun),
        s(&p.noun),
        os(&p.source),
        range_expr()
    )
}

fn emit_codegen_runtime(c: &CodegenRuntime) -> String {
    let constructors = sv(&c.constructors);
    let endpoints = c
        .endpoints
        .iter()
        .map(|e| {
            format!(
                "EndpointTemplate {{ when: {}, template: {} }}",
                e.when.as_ref().map_or("None".into(), |(a, b)| format!(
                    "Some(({}, {}))",
                    s(a),
                    s(b)
                )),
                s(&e.template)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "CodegenRuntime {{ mode: {}, constructors: {}, storage: {}, shared_storage: {}, shared_prelude: {}, endpoints: vec![{}], raw_type: {}, raw: {} }}",
        match c.mode {
            CodegenMode::Blocking => "CodegenMode::Blocking",
            CodegenMode::Async => "CodegenMode::Async",
        },
        constructors,
        os(&c.storage),
        os(&c.shared_storage),
        os(&c.shared_prelude),
        endpoints,
        os(&c.raw_type),
        os(&c.raw)
    )
}

fn emit_element(e: &Element) -> String {
    let attrs = e.attrs.iter().map(emit_attr).collect::<Vec<_>>().join(", ");
    let examples = e
        .examples
        .iter()
        .map(emit_example)
        .collect::<Vec<_>>()
        .join(", ");
    let deps = e
        .dependencies
        .iter()
        .map(emit_dep)
        .collect::<Vec<_>>()
        .join(", ");
    let recipe = e
        .recipe
        .as_ref()
        .map_or("None".into(), |r| format!("Some({})", emit_recipe(r)));
    let driver = e
        .driver
        .as_ref()
        .map_or("None".into(), |d| format!("Some({})", emit_driver(d)));
    let peripheral = e.peripheral.as_ref().map_or("None".into(), |p| {
        format!("Some({})", emit_peripheral_decl(p))
    });
    let service = e
        .service_recipe
        .as_ref()
        .map_or("None".into(), |r| format!("Some({})", emit_service(r)));
    let implementation = e
        .implementation
        .as_ref()
        .map_or("None".into(), |d| format!("Some({})", emit_dep(d)));
    format!(
        "Element {{ tag: {}, section: {}, summary: {}, description: {}, attrs: vec![{}], examples: vec![{}], see_also: {}, provides: {}, runtime_feature: {}, recipe: {}, driver: {}, peripheral: {}, service_recipe: {}, implementation: {}, dependencies: vec![{}], source: {}, span: {} }}",
        s(&e.tag),
        s(&e.section),
        s(&e.summary),
        os(&e.description),
        attrs,
        examples,
        sv(&e.see_also),
        os(&e.provides),
        os(&e.runtime_feature),
        recipe,
        driver,
        peripheral,
        service,
        implementation,
        deps,
        os(&e.source),
        range_expr()
    )
}

fn emit_option(o: &OptionDef) -> String {
    let kind = match &o.kind {
        Kind::Bool => "Kind::Bool".into(),
        Kind::String => "Kind::String".into(),
        Kind::Choice(c) => format!("Kind::Choice({})", sv(c)),
        Kind::List => "Kind::List".into(),
    };
    let default = match &o.default {
        None => "None".into(),
        Some(OptValue::Bool(b)) => format!("Some(OptValue::Bool({b}))"),
        Some(OptValue::Str(x)) => format!("Some(OptValue::Str({}))", s(x)),
        Some(OptValue::List(x)) => format!("Some(OptValue::List({}))", sv(x)),
    };
    format!(
        "OptionDef {{ name: {}, display_name: {}, help: {}, kind: {}, default: {}, requires: Requires {{ options: {}, tools: {}, nightly: {} }}, compat: Compat {{ chips: {} }}, selection_group: {}, derived: {}, span: {} }}",
        s(&o.name),
        os(&o.display_name),
        os(&o.help),
        kind,
        default,
        sv(&o.requires.options),
        sv(&o.requires.tools),
        o.requires.nightly,
        osv(&o.compat.chips),
        os(&o.selection_group),
        o.derived,
        range_expr()
    )
}

fn emit_schema(out: &mut String, schema: &Schema) {
    let sections = schema
        .sections
        .iter()
        .map(|sec| {
            format!(
                "Section {{ name: {}, summary: {}, description: {}, span: {} }}",
                s(&sec.name),
                s(&sec.summary),
                s(&sec.description),
                range_expr()
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let elements = schema
        .elements
        .iter()
        .map(emit_element)
        .collect::<Vec<_>>()
        .join(", ");
    let options = schema
        .options
        .iter()
        .map(emit_option)
        .collect::<Vec<_>>()
        .join(", ");
    let peripherals = schema
        .peripherals
        .iter()
        .map(emit_peripheral_decl)
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(
        out,
        "fn build_bundled_schema() -> Schema {{\n    Schema {{ sections: vec![{sections}], elements: vec![{elements}], options: vec![{options}], peripherals: vec![{peripherals}] }}\n}}\npub static BUNDLED_SCHEMA: LazyLock<Schema> = LazyLock::new(build_bundled_schema);"
    );
}

// ------------------------------------------------------------------ examples

struct ScannedFile {
    rel: String,
    abs: PathBuf,
}
struct ScannedExample {
    name: String,
    title: Option<String>,
    chips: Vec<String>,
    runtimes: Vec<String>,
    content: String,
    files: Vec<ScannedFile>,
}
struct ScannedCategory {
    name: String,
    examples: Vec<ScannedExample>,
}

fn scan_examples(root: &Path) -> Vec<ScannedCategory> {
    let mut categories = Vec::new();
    let mut cats: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    cats.sort();
    for cat in cats {
        let mut examples = Vec::new();
        let mut ex_dirs: Vec<PathBuf> = std::fs::read_dir(&cat)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        ex_dirs.sort();
        for ex_dir in ex_dirs {
            let espf_path = ex_dir.join("example.espf.txt");
            if !espf_path.is_file() {
                continue;
            }
            let content = std::fs::read_to_string(&espf_path).unwrap();
            let title = extract_title(&content);
            let manifest_path = ex_dir.join("example.toml");
            let manifest = if manifest_path.is_file() {
                let text = std::fs::read_to_string(&manifest_path).unwrap();
                parse_manifest(&text)
            } else {
                Default::default()
            };
            let mut files = Vec::new();
            collect_example_files(&ex_dir, "", &mut files);
            examples.push(ScannedExample {
                name: ex_dir.file_name().unwrap().to_string_lossy().to_string(),
                title,
                chips: manifest.chips,
                runtimes: manifest.runtimes,
                content,
                files,
            });
        }
        if !examples.is_empty() {
            categories.push(ScannedCategory {
                name: cat.file_name().unwrap().to_string_lossy().to_string(),
                examples,
            });
        }
    }
    categories
}

fn collect_example_files(dir: &Path, prefix: &str, out: &mut Vec<ScannedFile>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();
    // Files first, then subdirectories (matching the old collection order).
    for path in entries.iter().filter(|p| p.is_file()) {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        out.push(ScannedFile {
            rel,
            abs: path.clone(),
        });
    }
    for path in entries.iter().filter(|p| p.is_dir()) {
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        collect_example_files(path, &rel, out);
    }
}

fn emit_examples(out: &mut String, categories: &[ScannedCategory], root: &Path) {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut code =
        String::from("pub static CATEGORIES_STATIC: &[crate::examples::Category] = &[\n");
    for cat in categories {
        let _ = writeln!(
            code,
            "    crate::examples::Category {{ name: {:?}, examples: &[",
            cat.name
        );
        for ex in &cat.examples {
            let chips = ex
                .chips
                .iter()
                .map(|c| format!("{:?}", c))
                .collect::<Vec<_>>()
                .join(", ");
            let runtimes = ex
                .runtimes
                .iter()
                .map(|r| format!("{:?}", r))
                .collect::<Vec<_>>()
                .join(", ");
            let title = match &ex.title {
                Some(t) => format!("Some({:?})", t),
                None => "None".into(),
            };
            let _ = writeln!(
                code,
                "        crate::examples::Example {{ name: {:?}, title: {}, chips: &[{}], runtimes: &[{}], content: include_str!({}), files: &[",
                ex.name,
                title,
                chips,
                runtimes,
                quote_path(
                    &root,
                    &root.join(&cat.name).join(&ex.name).join("example.espf.txt")
                )
            );
            for file in &ex.files {
                let abs = root.join(&cat.name).join(&ex.name).join(&file.rel);
                let _ = writeln!(
                    code,
                    "            crate::examples::ExampleFile {{ path: {:?}, contents: include_bytes!({}) }},",
                    file.rel,
                    quote_path(&root, &abs)
                );
            }
            code.push_str("        ] },\n");
        }
        code.push_str("    ] },\n");
    }
    code.push_str("];\n");
    // Keep the unused constant names referenced from examples.rs out of the
    // generated file; they are not needed when categories are fully nested.
    let _ = FORMAT_REFERENCE;
    let _ = is_banner;
    let _ = BTreeMap::<u8, u8>::new();
    out.push_str(&code);
}

fn quote_path(root: &Path, path: &Path) -> String {
    // Generated code resolves relative to CARGO_MANIFEST_DIR, which is more
    // reproducible than an absolute path from the build machine.
    let rel = path.strip_prefix(root).unwrap_or(path);
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    format!(
        "concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../examples/{}\")",
        rel_str
    )
}

// ------------------------------------------------------- static Chip table

fn emit_rodata_chips(out: &mut String, chips: &[chips_model::ChipInfo]) {
    let _ = writeln!(out, "pub static CHIPS: &[Chip] = &[");
    for chip in chips {
        let metadata = metadata_chip(&chip.name).expect("validated above");
        let pins = &chip.pins;
        let rmt_tx = chip.rmt.as_ref().map(|r| mask(&r.tx_channels)).unwrap_or(0);
        let rmt_rx = chip.rmt.as_ref().map(|r| mask(&r.rx_channels)).unwrap_or(0);
        let rmt_base_mhz = chip.rmt.as_ref().map(|r| r.base_mhz).unwrap_or(0);
        let adc1 = chip.adc.as_ref().map(|a| mask(&a.adc1)).unwrap_or(0);
        let adc2 = chip.adc.as_ref().map(|a| mask(&a.adc2)).unwrap_or(0);
        let ledc = chip.ledc.unwrap_or(chips_model::LedcCaps {
            timers: 0,
            channels: 0,
            max_duty_bits: 0,
        });
        let _ = writeln!(
            out,
            "    Chip {{ name: {:?}, description: {:?}, target: {:?}, wokwi_board: {:?}, is_xtensa: {}, has_usb_jtag: {}, has_wifi: {}, pins: {}u8, input_only: {}u64, flash: {}u64, strapping: {}u64, i2c_count: {}u8, spi_count: {}u8, uart_count: {}u8, ledc_timers: {}u8, ledc_channels: {}u8, ledc_max_duty_bits: {}u8, pcnt_units: {}u8, rmt_tx: {}u64, rmt_rx: {}u64, rmt_base_mhz: {}u16, adc1: {}u64, adc2: {}u64 }},",
            chip.name,
            chip.description,
            metadata.target(),
            chip.wokwi_board,
            metadata.is_xtensa(),
            metadata.contains("usb_serial_jtag_driver_supported"),
            metadata.contains("soc_has_wifi"),
            pins.pins,
            mask(&pins.input_only),
            mask(&pins.flash),
            mask(&pins.strapping),
            metadata_has(&metadata, &["soc_has_i2c0", "soc_has_i2c1"]) as u8,
            metadata_has(&metadata, &["soc_has_spi2", "soc_has_spi3"]) as u8,
            metadata_has(&metadata, &["soc_has_uart0", "soc_has_uart1", "soc_has_uart2"]) as u8,
            ledc.timers,
            ledc.channels,
            ledc.max_duty_bits,
            chip.pcnt_units.unwrap_or(0),
            rmt_tx,
            rmt_rx,
            rmt_base_mhz,
            adc1,
            adc2,
        );
    }
    let _ = writeln!(out, "];");
    let supported = esp_metadata_generated::Chip::iter()
        .map(|chip| format!("{:?}", chip.name()))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = writeln!(out, "pub static SUPPORTED_CHIPS: &[&str] = &[{supported}];");
    let _ = writeln!(out, "pub static NOT_YET_SUPPORTED: &[&str] = &[\"esp32p4\"];");
}
