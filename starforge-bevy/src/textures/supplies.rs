//! Pocket supplies and suit cartridges. Shapes are shared between dropped
//! items, inventory and hotbar; the lower right remains clear for quantities.

use super::{IconBuf, hex, icon_set, laser_icon};

pub(super) fn medkit() -> IconBuf {
    let mut buf = IconBuf::default();
    let shell = hex("#dae7df");
    let mint = hex("#178564");
    icon_set(&mut buf, 10, 4, 12, 6, hex("#617d81"));
    icon_set(&mut buf, 13, 6, 6, 3, [0; 4]);
    icon_set(&mut buf, 5, 8, 22, 19, hex("#7e9d9b"));
    icon_set(&mut buf, 3, 10, 26, 14, shell);
    icon_set(&mut buf, 5, 8, 22, 3, hex("#f6f9ed"));
    icon_set(&mut buf, 3, 16, 26, 2, hex("#9dbeb7"));
    icon_set(&mut buf, 14, 11, 4, 12, mint);
    icon_set(&mut buf, 10, 15, 12, 4, mint);
    buf
}

pub(super) fn battery(hazard: bool) -> IconBuf {
    let mut buf = IconBuf::default();
    let accent = hex(if hazard { "#ffbd49" } else { "#6bdaca" });
    icon_set(&mut buf, 11, 3, 10, 5, hex("#a3b8c1"));
    icon_set(&mut buf, 6, 6, 20, 20, hex("#415466"));
    icon_set(&mut buf, 8, 8, 16, 20, hex("#192d3d"));
    icon_set(&mut buf, 6, 6, 20, 2, hex("#d1dfdc"));
    if hazard {
        for y in 0..6 {
            icon_set(&mut buf, 14 - y, 14 + y, 4, 2, accent);
            icon_set(&mut buf, 14 + y, 14 + y, 4, 2, accent);
        }
        icon_set(&mut buf, 9, 22, 14, 2, accent);
        icon_set(&mut buf, 15, 10, 2, 3, accent);
    } else {
        for y in [11, 16, 21] {
            icon_set(&mut buf, 10, y, 12, 3, accent);
        }
    }
    buf
}

pub(super) fn canister(oxygen: bool) -> IconBuf {
    let mut buf = IconBuf::default();
    let neck = hex("#899faa");
    let body = hex(if oxygen { "#357eb2" } else { "#64898f" });
    let band = hex(if oxygen { "#bdf9ff" } else { "#e1b976" });
    icon_set(&mut buf, 12, 3, 8, 6, neck);
    icon_set(&mut buf, 10, 3, 12, 2, band);
    icon_set(&mut buf, 10, 7, 12, 21, hex("#3a4758"));
    icon_set(&mut buf, 8, 9, 16, 17, body);
    icon_set(&mut buf, 10, 9, 3, 17, neck);
    for y in [10, 23] {
        icon_set(&mut buf, 8, y, 16, 2, band);
    }
    if oxygen {
        icon_set(&mut buf, 13, 14, 7, 7, band);
        icon_set(&mut buf, 15, 16, 3, 3, body);
    }
    buf
}

pub(super) fn equipment(key: &str) -> Option<IconBuf> {
    if key == "laser_mk2" {
        let mut buf = laser_icon();
        icon_set(&mut buf, 9, 8, 12, 4, hex("#8699af"));
        icon_set(&mut buf, 19, 8, 2, 4, hex("#53e3fa"));
        icon_set(&mut buf, 25, 13, 3, 8, hex("#edb55f"));
        return Some(buf);
    }
    // Seven rows of a 7×7 stencil. Readable without hue even after 2×
    // downsampling: flame, flake, filter, trefoil, bolt, shield, twin bottles.
    let (ink, stencil): (&str, [u8; 7]) = match key {
        "thermal_module" => ("#ff9954", [8, 12, 46, 63, 119, 99, 62]),
        "cryo_module" => ("#a3efff", [8, 42, 28, 127, 28, 42, 8]),
        "toxin_module" => ("#aadd76", [62, 65, 85, 65, 42, 28, 20]),
        "rad_module" => ("#f0da54", [0, 99, 119, 8, 28, 62, 62]),
        "storm_module" => ("#c5adff", [6, 12, 24, 126, 12, 24, 48]),
        "shield_module" => ("#58d9e2", [28, 127, 99, 99, 54, 28, 8]),
        "oxygen_tank" => ("#88c8ff", [34, 119, 85, 119, 119, 119, 34]),
        _ => return None,
    };
    let mut buf = IconBuf::default();
    let ink = hex(ink);
    for x in [8, 13, 18, 23] {
        icon_set(&mut buf, x, 3, 2, 25, hex("#cdaf77"));
    }
    icon_set(&mut buf, 4, 6, 24, 19, hex("#627c91"));
    icon_set(&mut buf, 6, 5, 20, 21, hex("#b3c5ca"));
    icon_set(&mut buf, 7, 7, 18, 17, hex("#1d2b37"));
    for (y, row) in stencil.into_iter().enumerate() {
        for x in 0..7 {
            if row & (64u8 >> x) != 0 {
                icon_set(&mut buf, 9 + x * 2, 9 + y as i32 * 2, 2, 2, ink);
            }
        }
    }
    Some(buf)
}
