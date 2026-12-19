//! Phase 2 gate tests for the baked catalogue, examples, ESPF parser and
//! human diagnostic renderer.

use espforge_core::l0::diag::{Diagnostic, Span, codes};
use espforge_core::l1::catalogue;
use espforge_core::l1::chips;
use espforge_core::l1::diag_render::{to_human, to_human_with};
use espforge_core::l1::espf;
use espforge_core::l1::examples;

#[test]
fn baked_schema_matches_the_source_load() {
    let schema = catalogue::schema();
    assert!(schema.elements_in("peripherals").count() >= 1);
    assert!(schema.elements_in("devices").count() >= 2);
    assert!(schema.elements_in("services").count() >= 1);
    assert_eq!(schema.elements_in("espforge").count(), 7);
    // Every manifest file in `data/manifests/` is baked into the schema.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/manifests");
    let mut saw_any = false;
    for entry in std::fs::read_dir(&dir).expect("data/manifests is readable") {
        let path = entry.expect("a directory entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("kdl") {
            continue;
        }
        saw_any = true;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("a manifest file stem");
        assert!(
            schema.element(stem).is_some(),
            "manifest `{stem}` is missing from the baked schema"
        );
    }
    assert!(saw_any, "data/manifests/ has at least one manifest");
    assert!(schema.element("ssd1306").is_some());
    assert!(schema.element("i2c").is_some());
}

#[test]
fn chips_catalogue_matches_esp_metadata_facts() {
    assert_eq!(chips::names().len(), 11);
    assert_eq!(chips::supported_chips().len(), 11);
    assert!(chips::offered_chips().iter().all(|chip| *chip != "esp32p4"));
    assert_eq!(chips::i2c_instances("esp32c3"), 1);
    assert_eq!(chips::uart_instances("esp32c61"), 3);
    assert_eq!(chips::spi_instances("esp32s3"), 2);
    assert!(chips::has_usb_serial_jtag("esp32c61"));
    assert!(!chips::has_wifi("esp32h2"));
    assert!(!chips::has_rmt("esp32c2"));
    assert!(!chips::has_ledc("esp32c5"));
    assert!(chips::has_peripheral("esp32c3", "I2C0"));
    assert!(!chips::has_peripheral("esp32h2", "WIFI"));
    assert_eq!(
        chips::target("esp32c3"),
        Some("riscv32imc-unknown-none-elf")
    );
    assert!(chips::is_xtensa("esp32s3"));
    assert!(!chips::is_xtensa("esp32c3"));
}

#[test]
fn chip_tables_are_self_consistent_and_refuse_bad_input() {
    for name in chips::names() {
        let def = chips::def(name).expect("catalogued");
        assert!(def.pin_count > 0, "{name}");
        assert!(
            chips::description(name).is_some_and(|d| !d.is_empty()),
            "{name}"
        );
        assert!(
            chips::wokwi_board(name).is_some_and(|b| !b.is_empty()),
            "{name}"
        );
        let caps = chips::caps(name).expect("caps");
        assert!(caps.input_only.iter().all(|p| *p < caps.pins));
        assert!(caps.flash.iter().all(|p| *p < caps.pins));
        assert!(caps.strapping.iter().all(|p| *p < caps.pins));
        if let Some(rmt) = chips::rmt_caps(name) {
            assert!(rmt.tx_channels.iter().all(|c| *c < 8), "{name}");
            assert!(rmt.rx_channels.iter().all(|c| *c < 8), "{name}");
        }
    }
    assert_eq!(chips::rmt_caps("esp32h2").unwrap().base_mhz, 32);
    assert_eq!(chips::rmt_caps("esp32c3").unwrap().base_mhz, 80);
    assert!(chips::ledc_caps("esp32c5").is_none());
    assert!(chips::rmt_caps("esp32s31").is_none());
    assert_eq!(
        chips::carrier_ticks(80_000, 1, 38_000, 50),
        Some((1052, 1053))
    );
    assert_eq!(chips::carrier_ticks(0, 0, 1, 50), None);
    assert_eq!(
        chips::slot_table("esp32c3", "ledc_channels"),
        Some((0..6).collect())
    );
    assert_eq!(chips::slot_table("esp32c3", "nope"), None);
    assert!(
        chips::check_chip("esp32p4")
            .unwrap_err()
            .contains("not supported by espforge yet")
    );
    assert!(
        chips::check_chip("nope")
            .unwrap_err()
            .contains("unknown chip")
    );
    assert!(chips::check_chip("esp32c3").is_ok());
    assert!(chips::def("nope").is_none());
    assert!(chips::caps("nope").is_none());
    assert!(!chips::has_wifi("nope"));
}

#[test]
fn examples_catalog_and_resolution_match_the_old_semantics() {
    let all = examples::list();
    assert!(!all.is_empty(), "at least one embedded example");
    let mut sorted = all.clone();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(all, sorted, "categories and examples are sorted by name");
    let blink = examples::find("01.Basics/blink").expect("blink exists");
    assert_eq!(blink.name, "blink");
    assert_eq!(blink.title, Some("BLINK EXAMPLE"));
    assert_eq!(blink.chips, ["esp32c3", "esp32s3"]);
    assert_eq!(blink.runtimes, ["blocking"]);
    assert!(blink.files.iter().any(|f| f.path == "example.espf.txt"));
    assert!(blink.files.iter().any(|f| f.path == "diagram.json"));
    assert!(!blink.content.is_empty());

    let blink_async = examples::find("01.Basics/blink_async").expect("blink_async exists");
    assert_eq!(blink_async.runtimes, ["embassy"]);

    assert_eq!(
        examples::resolve_name("01.Basics/blink").unwrap().1.name,
        "blink"
    );
    assert_eq!(
        examples::resolve_name("blink_async").unwrap().0,
        "01.Basics"
    );
    let missing = examples::resolve_name("blinkk").unwrap_err();
    assert!(missing.contains("no example named 'blinkk'"), "{missing}");
    assert!(
        missing.contains("Did you mean `01.Basics/blink`?"),
        "{missing}"
    );
    assert!(missing.contains("Run `espforge examples`"), "{missing}");
    assert!(examples::resolve_name("01.Basics/nope").is_err());
}

#[test]
fn project_spec_keeps_banner_and_drops_format_reference() {
    let blink = examples::find("01.Basics/blink").unwrap();
    let spec = examples::project_spec(blink);
    assert!(spec.starts_with("===="), "{spec}");
    assert!(!spec.contains("ESPF FILE FORMAT"), "{spec}");
    assert!(spec.ends_with('\n'));
    assert!(!spec.ends_with("\n\n"));

    let with_appendix =
        "====\nTITLE\n====\n# espforge\n====\nESPF FILE FORMAT\nsome reference text\n";
    let projected = espforge_core::l1::examples_scan::project_spec_from(with_appendix);
    assert!(!projected.contains("ESPF FILE FORMAT"));
    assert!(projected.contains("# espforge"));
}

#[test]
fn diag_render_golden_transcript() {
    let src = "# peripherals\n  <gpio id=\"gpio18\" pin=\"18\" />\n# devices\n  <led id=\"red\" gpio=\"$gpio18\" />\n";
    let start = src.find("<led").unwrap();
    let d = Diagnostic::error(
        codes::CORE_UNKNOWN_ELEMENT,
        Span::new(start as u32, start as u32 + 4),
        "unknown element",
        "no such device",
    )
    .with_help("use a known device");
    let out = to_human_with("blink.espf", src, &[d], false);
    assert_eq!(out.matches("error:").count(), 1, "{out}");
    assert!(out.contains("unknown element"), "{out}");
    assert!(out.contains("blink.espf:4"), "{out}");
    assert!(out.contains("no such device"), "{out}");
    assert!(out.contains("help: use a known device"), "{out}");
    assert!(!out.contains("E0201"), "codes are not printed: {out}");
    assert!(
        !out.contains('\u{1b}'),
        "plain output has no ANSI color: {out}"
    );
}

#[test]
fn diag_render_merges_labels_and_handles_multibyte_spans() {
    let src = "# peripherals\n  <gpio id=\"gpio18\" pin=\"18\" />\n# devices\n  <led id=\"other\" gpio=\"$gpio18\" />\n";
    let first = src.find("<gpio").unwrap();
    let second = src.find("<led").unwrap();
    let d = Diagnostic::error(
        codes::CORE_UNKNOWN_ELEMENT,
        Span::new(first as u32, first as u32 + 5),
        "pin conflict",
        "declared here",
    )
    .with_label(Span::new(second as u32, second as u32 + 4), "claimed here");
    let out = to_human_with("blink.espf", src, &[d], false);
    assert_eq!(out.matches("error:").count(), 1, "{out}");
    assert!(out.contains("declared here"), "{out}");
    assert!(out.contains("claimed here"), "{out}");

    let src = "\u{2074}\u{2075}\n";
    let d = Diagnostic::error(
        codes::SYNTAX_NODE_LINE,
        Span::new(0, 0),
        "junk",
        "not a node",
    );
    let out = to_human("x.espf", src, &[d]);
    assert!(out.contains("not a node"), "{out}");
}

#[test]
fn espf_parser_preserves_old_acceptance_and_junk_rules() {
    let input = "\
==============
= ESPF runtime file format instance
==============

# espforge
# peripherals
  <gpio id=\"gpio4\" pin=\"4\" />
  <i2c  id=\"i2c0\" sda=\"8\" scl=\"9\" frequency=\"400kHz\" />
  <spi  id=\"spi2\" sclk=\"6\" mosi=\"7\" /> // inline
# devices
  <tmp102         id=\"outdoor_temp\" bus=\"$i2c0\" address=\"0x48\" />
# services
";
    let ast = espf::parse_espf(input);
    assert!(
        ast.structure_errors.is_empty(),
        "{:?}",
        ast.structure_errors
    );
    assert!(ast.junk.is_empty(), "{:?}", ast.junk);
    assert_eq!(ast.sections["peripherals"].len(), 3);
    assert_eq!(ast.sections["devices"][0].tag_name, "tmp102");
    assert_eq!(ast.sections["devices"][0].id, "outdoor_temp");
    assert_eq!(ast.sections["peripherals"][0].get_attr("pin"), Some("4"));

    let bad = "# peripherals\n  <gpio id=\"gpio4\" pin=\"4 />\n  <spi id=\"spi2\" sclk=\"6\" mosi=\"7\" />\n";
    let ast = espf::parse_espf(bad);
    assert_eq!(ast.sections["peripherals"].len(), 1);
    assert_eq!(ast.junk.len(), 1);
    assert_eq!(ast.junk[0].line, 2);
    assert_eq!(&bad[ast.junk[0].offset..ast.junk[0].offset + 5], "<gpio");
    let diags = espf::junk_diagnostics(&ast.junk);
    assert_eq!(diags[0].code, codes::SYNTAX_NODE_LINE);

    let trailing = "# peripherals\n  <spi id=\"s\" /> --- note\n";
    let ast = espf::parse_espf(trailing);
    assert!(ast.sections["peripherals"].is_empty());
    assert_eq!(ast.junk.len(), 1);

    let comment_only = "# peripherals\n  // standalone\n  <gpio id=\"g\" pin=\"1\" />\n";
    let ast = espf::parse_espf(comment_only);
    assert_eq!(ast.junk.len(), 1);
    assert_eq!(ast.sections["peripherals"].len(), 1);

    let heading_note = "# peripherals --- note\n  <gpio id=\"g\" pin=\"1\" />\n";
    let ast = espf::parse_espf(heading_note);
    assert_eq!(ast.junk.len(), 1);
    assert_eq!(ast.junk[0].line, 1);
    assert_eq!(ast.sections["peripherals"].len(), 1);
}

#[test]
fn espf_dotted_keys_append_and_structure_errors() {
    let input = "# services\n  <wifi id=\"w\" a.b.c=\"x\" network1.ssid=\"home\" />\n  <ntp id=\"n\" servers+=\"a.org\" servers+=\"b.org\" />\n";
    let ast = espf::parse_espf(input);
    assert!(ast.junk.is_empty(), "{:?}", ast.junk);
    let wifi = &ast.sections["services"][0];
    assert_eq!(wifi.attributes[1].key, "a.b.c");
    assert_eq!(wifi.attributes[1].val, "x");
    assert_eq!(wifi.attributes[1].op, espf::AttrOp::Set);
    let ntp = &ast.sections["services"][1];
    assert_eq!(ntp.attributes[1].op, espf::AttrOp::Append);
    assert_eq!(ntp.id, "n");

    for bad in ["a.=\"x\"", ".a=\"x\"", "a..b=\"x\""] {
        let input = format!("# services\n  <t {bad} />\n");
        let ast = espf::parse_espf(&input);
        assert_eq!(ast.junk.len(), 1, "{bad}");
        assert!(ast.sections["services"].is_empty());
    }

    let empty = espf::parse_espf("");
    assert_eq!(empty.structure_errors.len(), 4);
    assert!(
        empty
            .structure_errors
            .iter()
            .all(|e| e.code == codes::STRUCTURE_MISSING_SECTION)
    );

    let src = "# espforge\n# peripherals\n  <gpio id=\"a\" pin=\"1\" />\n# devices\n# services\n# peripherals\n  <gpio id=\"b\" pin=\"2\" />\n";
    let ast = espf::parse_espf(src);
    assert_eq!(ast.structure_errors.len(), 1);
    assert_eq!(
        ast.structure_errors[0].code,
        codes::STRUCTURE_DUPLICATE_SECTION
    );
    assert_eq!(ast.sections["peripherals"][0].id, "a");

    let src = "# espforge\n# peripherals\n# components\n  <led id=\"l\" pin=\"1\" />\n# devices\n# services\n";
    let ast = espf::parse_espf(src);
    assert_eq!(ast.structure_errors.len(), 1);
    assert_eq!(
        ast.structure_errors[0].code,
        codes::STRUCTURE_UNKNOWN_SECTION
    );
    assert!(!ast.sections.contains_key("components"));

    let src = "# espforge\n# peripherals\n";
    let ast = espf::parse_espf(src);
    let titles: Vec<&str> = ast
        .structure_errors
        .iter()
        .map(|e| e.message.as_str())
        .collect();
    assert_eq!(
        titles,
        [
            "missing section `# devices`",
            "missing section `# services`"
        ]
    );
}

#[test]
fn espf_substitution_resolves_values_and_reports_errors() {
    let src = "\
# espforge
  <project name=\"env:NAME\" />
# peripherals
  <gpio id=\"g\" pin=\"env:LED_PIN\" direction=\"output\" />
# devices
  <led id=\"env:LED_ID\" gpio=\"$g\" />
# services
";
    let mut ast = espf::parse_espf(src);
    let table = espf::Table::parse("LED_ID=from-file\nDUP=first\nDUP=last\n").unwrap();
    assert_eq!(table.get("LED_ID"), Some("from-file"));
    assert_eq!(table.get("DUP"), Some("last"));
    let errors = espf::resolve(&mut ast, &table, &|name| match name {
        "NAME" => Some("blink".to_string()),
        "LED_PIN" => Some("18".to_string()),
        _ => None,
    });
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(ast.sections["espforge"][0].get_attr("name"), Some("blink"));
    assert_eq!(ast.sections["peripherals"][0].get_attr("pin"), Some("18"));
    assert_eq!(ast.sections["devices"][0].id, "from-file");

    let bad_src =
        "# espforge\n# peripherals\n  <gpio id=\"g\" pin=\"env:\" />\n# devices\n# services\n";
    let mut ast = espf::parse_espf(bad_src);
    let errors = espf::resolve(&mut ast, &espf::Table::default(), &|_| None);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, codes::SUBSTITUTION_INVALID_NAME);
    assert_eq!(&bad_src[errors[0].primary.range()], "env:");

    let bad_table = espf::Table::parse("# c\nnot a pair\n").unwrap_err();
    assert_eq!(bad_table.0, 2);
    assert!(bad_table.1.contains("expected KEY=VALUE"));
}

#[test]
fn every_schema_example_fragment_parses_with_the_espf_parser() {
    let schema = catalogue::schema();
    let mut checked = 0;
    for element in &schema.elements {
        let section = match element.section.as_str() {
            "espforge" => "# espforge",
            "peripherals" => "# peripherals",
            "devices" => "# devices",
            "services" => "# services",
            _ => continue,
        };
        for example in &element.examples {
            let is_full = example
                .fragment
                .lines()
                .any(|line| line.trim_start().starts_with("# "));
            let src = if is_full {
                example.fragment.clone()
            } else {
                let line = format!("  {}\n", example.fragment);
                match section {
                    "# espforge" => {
                        format!("# espforge\n{line}# peripherals\n# devices\n# services\n")
                    }
                    "# peripherals" => {
                        format!("# espforge\n# peripherals\n{line}# devices\n# services\n")
                    }
                    "# devices" => {
                        format!("# espforge\n# peripherals\n# devices\n{line}# services\n")
                    }
                    _ => format!("# espforge\n# peripherals\n# devices\n# services\n{line}"),
                }
            };
            let ast = espf::parse_espf(&src);
            assert!(
                is_full || ast.structure_errors.is_empty(),
                "{} example `{}`: {:?}",
                element.tag,
                example.title,
                ast.structure_errors
            );
            assert!(
                ast.junk.is_empty(),
                "{} example `{}` left junk: {:?}\n{}",
                element.tag,
                example.title,
                ast.junk,
                example.fragment
            );
            checked += 1;
        }
    }
    assert!(checked > 20, "checked {checked} examples");
}
