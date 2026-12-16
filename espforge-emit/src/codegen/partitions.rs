//! The default `partitions.csv` an `<ota />` project is flashed with.
//!
//! Two app slots (`ota_0`, `ota_1`) with an `otadata` sector between the NVS
//! and PHY partitions and the first slot. The slot size follows
//! [`FlashSize`]: half the flash, minus the 64 KiB the bootloader and the data
//! partitions occupy. A project that wants a different layout drops its own
//! `partitions.csv` beside the `.espf`; the overlay layer replaces this file
//! verbatim.

use espforge_ir::ResolvedOptions;

/// The CSV header, exactly as `espflash` writes its own template.
const HEADER: &str = "# Name,   Type, SubType,  Offset,   Size,     Flags\n";

/// Offset of the first app slot: past the bootloader, partition table and the
/// three data partitions at the start of flash.
const OTA_0_OFFSET: u32 = 0x1_0000;

/// The emitted `partitions.csv` for the resolved `<ota />` flash size.
///
/// A project without `<ota />` never plans this file; an absent option keeps
/// the default 4 MB layout total for a caller that asks anyway.
pub fn build(opts: &ResolvedOptions) -> String {
    let total = opts
        .get("ota_flash_size")
        .and_then(|value| match value {
            espforge_ir::options::OptValue::Str(text) => flash_bytes(text),
            _ => None,
        })
        .unwrap_or(4 * 1024 * 1024);
    // Half the flash, less the 64 KiB before the first slot. Already aligned
    // to 64 KiB for every declared size.
    let slot = total / 2 - OTA_0_OFFSET;
    let ota_1_offset = total / 2;

    let mut out = String::from(HEADER);
    out.push_str("nvs,      data, nvs,      0x9000,   0x4000,\n");
    out.push_str("otadata,  data, ota,      0xd000,   0x2000,\n");
    out.push_str("phy_init, data, phy,      0xf000,   0x1000,\n");
    out.push_str(&format!(
        "ota_0,    app,  ota_0,    0x10000,  0x{slot:X},\n"
    ));
    out.push_str(&format!(
        "ota_1,    app,  ota_1,    0x{ota_1_offset:X}, 0x{slot:X},\n"
    ));
    out
}

/// The byte size of an `ota_flash_size` option token, mapped locally.
fn flash_bytes(token: &str) -> Option<u32> {
    match token {
        "2MB" => Some(2 * 1024 * 1024),
        "4MB" => Some(4 * 1024 * 1024),
        "8MB" => Some(8 * 1024 * 1024),
        "16MB" => Some(16 * 1024 * 1024),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use espforge_ir::options::OptValue;
    use std::collections::BTreeMap;

    fn opts(flash_size: &str) -> ResolvedOptions {
        let mut entries = BTreeMap::new();
        entries.insert("ota".to_string(), OptValue::Bool(true));
        entries.insert(
            "ota_flash_size".to_string(),
            OptValue::Str(flash_size.to_string()),
        );
        ResolvedOptions::from_entries(entries)
    }

    /// The 4 MB layout the spec documents, byte for byte.
    #[test]
    fn the_default_4mb_layout_is_two_1_94_mib_slots() {
        assert_eq!(
            build(&opts("4MB")),
            "# Name,   Type, SubType,  Offset,   Size,     Flags\n\
             nvs,      data, nvs,      0x9000,   0x4000,\n\
             otadata,  data, ota,      0xd000,   0x2000,\n\
             phy_init, data, phy,      0xf000,   0x1000,\n\
             ota_0,    app,  ota_0,    0x10000,  0x1F0000,\n\
             ota_1,    app,  ota_1,    0x200000, 0x1F0000,\n"
        );
    }

    /// Every declared size keeps both slots aligned to 64 KiB and leaves the
    /// second slot inside the flash.
    #[test]
    fn every_flash_size_leaves_room_for_two_aligned_slots() {
        for (flash_size, slot, second) in [
            ("2MB", 0xF0000, 0x100000),
            ("4MB", 0x1F0000, 0x200000),
            ("8MB", 0x3F0000, 0x400000),
            ("16MB", 0x7F0000, 0x800000),
        ] {
            let total = flash_bytes(flash_size).unwrap_or_default();
            assert_eq!(slot % 0x1_0000, 0, "slot of {flash_size} is aligned");
            assert_eq!(
                second + slot,
                total - 0x1_0000,
                "two slots fill flash past the 64 KiB head"
            );
            let csv = build(&opts(flash_size));
            assert!(
                csv.contains(&format!("0x10000,  0x{slot:X},")),
                "{flash_size}: {csv}"
            );
            assert!(
                csv.contains(&format!("0x{second:X}, 0x{slot:X},")),
                "{flash_size}: {csv}"
            );
        }
    }

    /// The data partitions `<ota>` depends on are always present.
    #[test]
    fn the_otadata_sector_is_present() {
        let csv = build(&opts("4MB"));
        assert!(csv.contains("otadata,  data, ota,      0xd000,   0x2000,"));
    }
}
