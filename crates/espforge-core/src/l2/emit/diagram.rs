//! Base `diagram.json`, `wokwi.toml` and `partitions.csv`.

use crate::l0::consts::FlashSize;
use crate::l1::chips;
use crate::l2::board::ResolvedBoard;

use super::config::{chip_name, target};
use super::templates::{EmitResult, board_text, bug, crate_name};
use super::writer::{json_string, toml_string};

/// The emitted `diagram.json`.
pub fn diagram(board: &ResolvedBoard) -> EmitResult<String> {
    let chip = chip_name(board)?;
    let board_id =
        chips::wokwi_board(chip).ok_or_else(|| bug(format!("`{chip}` has no Wokwi board")))?;
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"version\": 1,\n");
    out.push_str("  \"editor\": \"wokwi\",\n");
    out.push_str("  \"parts\": [\n");
    out.push_str("    {\n");
    out.push_str(&format!("      \"type\": {},\n", json_string(board_id)));
    out.push_str("      \"id\": \"esp\",\n");
    out.push_str("      \"top\": 0.59,\n");
    out.push_str("      \"left\": 0.67,\n");
    out.push_str("      \"attrs\": {\n");
    out.push_str("        \"flashSize\": \"16\"\n");
    out.push_str("      }\n");
    out.push_str("    }\n");
    out.push_str("  ],\n");
    out.push_str("  \"connections\": [\n");
    out.push_str("    [\"esp:TX\", \"$serialMonitor:RX\", \"\", []],\n");
    out.push_str("    [\"esp:RX\", \"$serialMonitor:TX\", \"\", []]\n");
    out.push_str("  ],\n");
    out.push_str("  \"serialMonitor\": {\n");
    out.push_str("    \"display\": \"terminal\",\n");
    out.push_str("    \"convertEol\": true\n");
    out.push_str("  }\n");
    out.push_str("}\n");
    Ok(out)
}

/// The emitted `wokwi.toml`.
pub fn wokwi(board: &ResolvedBoard) -> EmitResult<String> {
    let name = crate_name(board_text(board, board.meta.name));
    let firmware = format!("target/{}/debug/{}", target(board)?, name);
    Ok(format!(
        "[wokwi]\nversion = 1\ngdbServerPort = 3333\nelf = {firmware}\nfirmware = {firmware}\n",
        firmware = toml_string(&firmware)
    ))
}

/// The emitted `partitions.csv`.
pub fn partitions(board: &ResolvedBoard) -> String {
    let total = match board.options.flash_size_kind() {
        FlashSize::Mb2 => 2 * 1024 * 1024,
        FlashSize::Mb4 => 4 * 1024 * 1024,
        FlashSize::Mb8 => 8 * 1024 * 1024,
        FlashSize::Mb16 => 16 * 1024 * 1024,
    };
    let slot = total / 2 - 0x1_0000;
    let ota_1 = total / 2;
    let mut out = String::new();
    out.push_str("# Name,   Type, SubType,  Offset,   Size,     Flags\n");
    out.push_str("nvs,      data, nvs,      0x9000,   0x4000,\n");
    out.push_str("otadata,  data, ota,      0xd000,   0x2000,\n");
    out.push_str("phy_init, data, phy,      0xf000,   0x1000,\n");
    out.push_str(&format!(
        "ota_0,    app,  ota_0,    0x10000,  0x{slot:X},\n"
    ));
    out.push_str(&format!(
        "ota_1,    app,  ota_1,    0x{ota_1:X}, 0x{slot:X},\n"
    ));
    out
}
