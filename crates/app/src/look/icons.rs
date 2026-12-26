//! Our own icons, drawn for this app. Each is 64 by 64 and names colours by the
//! codes in `CODES`, so that they change with the theme.

use solidcraft_ui_kit::icons::{self, IconData, IconSet};

/// What the kit calls the colours.
const ROLES: &[&str] = &[
    "ink",
    "line",
    "guide",
    "gap",
    "passive-1",
    "passive-2",
    "passive-3",
    "active-1",
    "active-2",
    "active-3",
    "stop",
];
const CODES: &[&str] = &[
    "#101010", "#202020", "#808080", "#ffffff", "#c0c0c0", "#b0b0b0", "#a0a0a0", "#70b0f0",
    "#4090e0", "#2070c0", "#d05050",
];
const LIGHT: &[[u8; 3]] = &[
    [40, 50, 64],
    [52, 62, 78],
    [110, 124, 140],
    [255, 255, 255],
    [196, 204, 214],
    [176, 186, 198],
    [152, 164, 180],
    [110, 170, 235],
    [48, 122, 208],
    [30, 88, 160],
    [204, 62, 58],
];
const DARK: &[[u8; 3]] = &[
    [28, 32, 38],
    [222, 229, 238],
    [128, 144, 162],
    [30, 36, 46],
    [150, 164, 182],
    [124, 138, 158],
    [102, 118, 140],
    [128, 184, 245],
    [72, 146, 232],
    [42, 104, 184],
    [226, 86, 80],
];

/// Name, family and drawing.
const DRAWINGS: &[(&str, &str, &str)] = &[
    (
        "placeholder",
        "app",
        "<svg><path d='M12 12L52 12L52 52L12 52Z' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "chevron",
        "app",
        "<svg><path d='M16 25L32 41L48 25' fill='none' stroke='currentColor' stroke-width='6'/></svg>",
    ),
    (
        "chevron_right",
        "app",
        "<svg><path d='M25 16L41 32L25 48' fill='none' stroke='currentColor' stroke-width='6'/></svg>",
    ),
    (
        "close",
        "app",
        "<svg><path d='M16 16L48 48M48 16L16 48' fill='none' stroke='currentColor' stroke-width='6'/></svg>",
    ),
    (
        "plus",
        "app",
        "<svg><path d='M32 12L32 52M12 32L52 32' fill='none' stroke='currentColor' stroke-width='6'/></svg>",
    ),
    (
        "minus",
        "app",
        "<svg><path d='M12 32L52 32' fill='none' stroke='currentColor' stroke-width='6'/></svg>",
    ),
    (
        "delete",
        "app",
        "<svg><path d='M10 17L54 17M24 17L24 9L40 9L40 17M16 17L19 56L45 56L48 17M27 27L28 46M37 27L36 46' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "copy",
        "app",
        "<svg><path d='M22 22L54 22L54 56L22 56ZM42 22L42 9L10 9L10 43L22 43' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "check",
        "app",
        "<svg><path d='M12 34L26 48L52 18' fill='none' stroke='currentColor' stroke-width='7'/></svg>",
    ),
    (
        "undo",
        "app",
        "<svg><path d='M22 12L10 24L22 36M10 24L38 24C48 24 54 31 54 39C54 47 48 53 40 53L22 53' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "zoom",
        "app",
        "<svg><circle cx='27' cy='27' r='17' fill='none' stroke='currentColor' stroke-width='5'/><path d='M40 40L55 55' fill='none' stroke='currentColor' stroke-width='7'/></svg>",
    ),
    (
        "home",
        "app",
        "<svg><path d='M8 32L32 10L56 32M15 28L15 54L49 54L49 28' fill='none' stroke='currentColor' stroke-width='5'/><path d='M27 54L27 38L37 38L37 54Z' fill='currentColor'/></svg>",
    ),
    (
        "turn_around",
        "app",
        "<svg><path d='M12 32C12 18 22 10 34 10C46 10 54 19 54 31C54 43 45 53 32 53M40 44L31 53L40 61' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "eye",
        "app",
        "<svg><path d='M6 32C14 19 22 14 32 14C42 14 50 19 58 32C50 45 42 50 32 50C22 50 14 45 6 32Z' fill='none' stroke='currentColor' stroke-width='5'/><circle cx='32' cy='32' r='8' fill='currentColor'/></svg>",
    ),
    (
        "suppress",
        "app",
        "<svg><path d='M6 30C14 40 22 45 32 45C42 45 50 40 58 30M18 42L13 51M32 46L32 56M46 42L51 51' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "orbit",
        "app",
        "<svg><path d='M53 22C48 13 40 9 32 9C19 9 9 19 9 32C9 45 19 55 32 55C43 55 52 48 54 38M54 8L54 23L39 23' fill='none' stroke='currentColor' stroke-width='5'/><circle cx='32' cy='32' r='5' fill='currentColor'/></svg>",
    ),
    (
        "pan",
        "app",
        "<svg><path d='M32 6L32 58M6 32L58 32M24 14L32 6L40 14M24 50L32 58L40 50M14 24L6 32L14 40M50 24L58 32L50 40' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "fit",
        "app",
        "<svg><path d='M10 22L10 10L22 10M42 10L54 10L54 22M54 42L54 54L42 54M22 54L10 54L10 42' fill='none' stroke='currentColor' stroke-width='5'/><path d='M23 23L41 23L41 41L23 41Z' fill='currentColor'/></svg>",
    ),
    (
        "scanner",
        "app",
        "<svg><path d='M14 14L50 14L50 34L14 34Z' fill='#a0a0a0'/><path d='M14 14L50 14L50 34L14 34Z' fill='none' stroke='currentColor' stroke-width='3'/><circle cx='23' cy='24' r='5' fill='currentColor'/><circle cx='41' cy='24' r='5' fill='currentColor'/><path d='M32 38L14 58M32 38L50 58' fill='none' stroke='#4090e0' stroke-width='4'/><path d='M27 34L37 34L35 40L29 40Z' fill='currentColor'/></svg>",
    ),
    (
        "play",
        "app",
        "<svg><path d='M16 8L54 32L16 56Z' fill='#4090e0'/></svg>",
    ),
    (
        "pause",
        "app",
        "<svg><path d='M14 10L27 10L27 54L14 54ZM37 10L50 10L50 54L37 54Z' fill='#4090e0'/></svg>",
    ),
    (
        "stop",
        "app",
        "<svg><path d='M12 12L52 12L52 52L12 52Z' fill='#d05050'/></svg>",
    ),
    (
        "save",
        "app",
        "<svg><path d='M10 10L44 10L54 20L54 54L10 54ZM20 10L20 24L40 24L40 10' fill='none' stroke='currentColor' stroke-width='4.5'/><path d='M19 36L45 36L45 54L19 54Z' fill='#4090e0'/></svg>",
    ),
    (
        "settings",
        "app",
        "<svg><path d='M8 18L56 18M8 46L56 46' fill='none' stroke='currentColor' stroke-width='4.5'/><circle cx='22' cy='18' r='8' fill='#4090e0' stroke='currentColor' stroke-width='3'/><circle cx='42' cy='46' r='8' fill='#4090e0' stroke='currentColor' stroke-width='3'/></svg>",
    ),
    (
        "turntable",
        "app",
        "<svg><path d='M6 40C6 32 18 27 32 27C46 27 58 32 58 40C58 48 46 53 32 53C18 53 6 48 6 40Z' fill='#a0a0a0'/><path d='M6 40C6 32 18 27 32 27C46 27 58 32 58 40C58 48 46 53 32 53C18 53 6 48 6 40Z' fill='none' stroke='currentColor' stroke-width='3'/><path d='M16 19C20 13 26 11 32 11C40 11 47 14 50 20M50 9L50 21L38 21' fill='none' stroke='#4090e0' stroke-width='4.5'/></svg>",
    ),
    (
        "refresh",
        "app",
        "<svg><path d='M52 24C48 15 41 10 32 10C20 10 11 19 10 30M12 40C16 49 23 54 32 54C44 54 53 45 54 34M52 10L52 25L37 25M12 54L12 39L27 39' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "update",
        "app",
        "<svg><path d='M32 6L32 40M18 27L32 41L46 27' fill='none' stroke='currentColor' stroke-width='6'/><path d='M8 44L8 56L56 56L56 44' fill='none' stroke='currentColor' stroke-width='6'/></svg>",
    ),
    (
        "remote",
        "app",
        "<svg><path d='M20 6L44 6L44 58L20 58Z' fill='#a0a0a0'/><path d='M20 6L44 6L44 58L20 58Z' fill='none' stroke='currentColor' stroke-width='3'/><circle cx='32' cy='20' r='6' fill='#4090e0'/><circle cx='32' cy='36' r='4' fill='currentColor'/><circle cx='32' cy='48' r='4' fill='currentColor'/></svg>",
    ),
    (
        "folder",
        "app",
        "<svg><path d='M6 14L26 14L32 21L58 21L58 52L6 52Z' fill='#a0a0a0'/><path d='M6 27L58 27' fill='none' stroke='currentColor' stroke-width='3'/></svg>",
    ),
    (
        "point",
        "app",
        "<svg><circle cx='14' cy='42' r='5' fill='#a0a0a0'/><circle cx='24' cy='26' r='5' fill='#4090e0'/><circle cx='32' cy='44' r='5' fill='#4090e0'/><circle cx='40' cy='18' r='5' fill='#4090e0'/><circle cx='46' cy='36' r='5' fill='#a0a0a0'/><circle cx='54' cy='24' r='4' fill='#a0a0a0'/><circle cx='20' cy='54' r='4' fill='#a0a0a0'/><circle cx='44' cy='54' r='4' fill='#4090e0'/></svg>",
    ),
    (
        "merged",
        "app",
        "<svg><path d='M8 44C16 24 26 18 34 20C44 22 50 30 56 44Z' fill='#4090e0'/><circle cx='16' cy='52' r='3.5' fill='currentColor'/><circle cx='28' cy='52' r='3.5' fill='currentColor'/><circle cx='40' cy='52' r='3.5' fill='currentColor'/><circle cx='52' cy='52' r='3.5' fill='currentColor'/><circle cx='10' cy='30' r='3.5' fill='currentColor'/><circle cx='18' cy='18' r='3.5' fill='currentColor'/><circle cx='48' cy='18' r='3.5' fill='currentColor'/></svg>",
    ),
    (
        "component",
        "app",
        "<svg><path d='M32 26L60 40L32 54L4 40Z' fill='#a0a0a0'/><path d='M4 40L32 54L32 62L4 48Z' fill='#4090e0'/><path d='M60 40L32 54L32 62L60 48Z' fill='#2070c0'/><path d='M20 12L20 38C20 44 44 44 44 38L44 12Z' fill='#4090e0'/><path d='M20 12C20 5 44 5 44 12C44 19 20 19 20 12Z' fill='#a0a0a0'/></svg>",
    ),
    (
        "markers",
        "app",
        "<svg><circle cx='16' cy='18' r='8' fill='currentColor'/><circle cx='16' cy='18' r='4' fill='#4090e0'/><circle cx='46' cy='14' r='8' fill='currentColor'/><circle cx='46' cy='14' r='4' fill='#4090e0'/><circle cx='30' cy='36' r='8' fill='currentColor'/><circle cx='30' cy='36' r='4' fill='#4090e0'/><circle cx='52' cy='44' r='8' fill='currentColor'/><circle cx='52' cy='44' r='4' fill='#4090e0'/><circle cx='14' cy='50' r='8' fill='currentColor'/><circle cx='14' cy='50' r='4' fill='#4090e0'/></svg>",
    ),
    (
        "add_scan",
        "app",
        "<svg><circle cx='10' cy='44' r='4.5' fill='#a0a0a0'/><circle cx='18' cy='28' r='4.5' fill='#a0a0a0'/><circle cx='28' cy='44' r='4.5' fill='#a0a0a0'/><circle cx='34' cy='20' r='4.5' fill='#a0a0a0'/><circle cx='14' cy='56' r='4.5' fill='#a0a0a0'/><circle cx='28' cy='57' r='4.5' fill='#a0a0a0'/><path d='M48 28L48 58M33 43L63 43' fill='none' stroke='#4090e0' stroke-width='6'/></svg>",
    ),
    (
        "layers",
        "app",
        "<svg><path d='M32 8L58 22L32 36L6 22Z' fill='#4090e0'/><path d='M8 32L32 45L56 32M8 42L32 55L56 42' fill='none' stroke='currentColor' stroke-width='4.5'/></svg>",
    ),
    (
        "new_scan",
        "app",
        "<svg><path d='M6 10L46 10L46 30L6 30Z' fill='#a0a0a0'/><path d='M6 10L46 10L46 30L6 30Z' fill='none' stroke='currentColor' stroke-width='3'/><circle cx='16' cy='20' r='5' fill='currentColor'/><circle cx='36' cy='20' r='5' fill='currentColor'/><path d='M26 34L10 56M26 34L32 43' fill='none' stroke='currentColor' stroke-width='4'/><path d='M48 34L48 62M34 48L62 48' fill='none' stroke='#4090e0' stroke-width='6'/></svg>",
    ),
    (
        "new",
        "app",
        "<svg><path d='M12 6L40 6L52 18L52 58L12 58Z' fill='#a0a0a0'/><path d='M32 26L32 48M21 37L43 37' fill='none' stroke='#4090e0' stroke-width='6'/></svg>",
    ),
    (
        "open",
        "app",
        "<svg><path d='M6 12L26 12L32 19L54 19L54 28L6 28Z' fill='#a0a0a0'/><path d='M10 30L60 30L52 54L4 54Z' fill='#4090e0'/></svg>",
    ),
    (
        "merge",
        "app",
        "<svg><path d='M10 10L30 30L30 56M54 10L34 30' fill='none' stroke='currentColor' stroke-width='5'/><path d='M20 46L32 58L44 46' fill='none' stroke='#4090e0' stroke-width='6'/></svg>",
    ),
    (
        "origin",
        "app",
        "<svg><path d='M22 8L22 42L56 42M22 42L8 56' fill='none' stroke='currentColor' stroke-width='5'/><path d='M22 32L32 42L22 52L12 42Z' fill='#4090e0'/></svg>",
    ),
    (
        "origin_faces",
        "app",
        "<svg><path d='M22 42L58 42L44 56L8 56Z' fill='#4090e0'/><path d='M22 8L22 42L56 42M22 42L8 56' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "origin_symmetry",
        "app",
        "<svg><path d='M26 16L26 48L6 48Z' fill='#4090e0'/><path d='M38 16L38 48L58 48Z' fill='none' stroke='currentColor' stroke-width='4'/><path d='M32 4L32 14M32 20L32 30M32 36L32 46M32 52L32 62' fill='none' stroke='currentColor' stroke-width='4'/></svg>",
    ),
    (
        "origin_reset",
        "app",
        "<svg><path d='M22 8L22 42L56 42M22 42L8 56' fill='none' stroke='currentColor' stroke-width='5'/><path d='M34 20L54 20L54 32M42 10L32 20L42 30' fill='none' stroke='#4090e0' stroke-width='5'/></svg>",
    ),
    (
        "view_corner",
        "app",
        "<svg><path d='M32 6L55 19L55 45L32 58L9 45L9 19ZM9 19L32 32L55 19M32 32L32 58' fill='none' stroke='currentColor' stroke-width='4'/></svg>",
    ),
    (
        "view_top",
        "app",
        "<svg><path d='M32 6L55 19L32 32L9 19Z' fill='#4090e0'/><path d='M32 6L55 19L55 45L32 58L9 45L9 19ZM9 19L32 32L55 19M32 32L32 58' fill='none' stroke='currentColor' stroke-width='4'/></svg>",
    ),
    (
        "view_front",
        "app",
        "<svg><path d='M9 19L32 32L32 58L9 45Z' fill='#4090e0'/><path d='M32 6L55 19L55 45L32 58L9 45L9 19ZM9 19L32 32L55 19M32 32L32 58' fill='none' stroke='currentColor' stroke-width='4'/></svg>",
    ),
    (
        "view_right",
        "app",
        "<svg><path d='M55 19L32 32L32 58L55 45Z' fill='#4090e0'/><path d='M32 6L55 19L55 45L32 58L9 45L9 19ZM9 19L32 32L55 19M32 32L32 58' fill='none' stroke='currentColor' stroke-width='4'/></svg>",
    ),
    (
        "camera",
        "app",
        "<svg><path d='M6 18L20 18L25 11L39 11L44 18L58 18L58 52L6 52Z' fill='#a0a0a0'/><circle cx='32' cy='34' r='11' fill='#4090e0' stroke='currentColor' stroke-width='3'/></svg>",
    ),
    (
        "grid",
        "app",
        "<svg><path d='M8 20L56 20M8 44L56 44M20 8L20 56M44 8L44 56' fill='none' stroke='currentColor' stroke-width='4'/></svg>",
    ),
    (
        "axes",
        "app",
        "<svg><path d='M24 40L24 8' fill='none' stroke='#4090e0' stroke-width='5'/><path d='M24 40L56 40' fill='none' stroke='#d05050' stroke-width='5'/><path d='M24 40L8 56' fill='none' stroke='currentColor' stroke-width='5'/></svg>",
    ),
    (
        "origin_point",
        "app",
        "<svg><circle cx='32' cy='32' r='14' fill='#4090e0'/><circle cx='32' cy='32' r='6' fill='currentColor'/></svg>",
    ),
    (
        "axis",
        "app",
        "<svg><path d='M10 54L54 10' fill='none' stroke='#4090e0' stroke-width='6'/></svg>",
    ),
    (
        "plane",
        "app",
        "<svg><path d='M20 16L58 16L44 48L6 48Z' fill='#4090e0'/></svg>",
    ),
    (
        "theme",
        "app",
        "<svg><circle cx='32' cy='32' r='22' fill='none' stroke='currentColor' stroke-width='5'/><path d='M32 10C44 10 54 20 54 32C54 44 44 54 32 54Z' fill='currentColor'/></svg>",
    ),
    (
        "table_stop",
        "app",
        "<svg><path d='M6 30C6 22 18 17 32 17C46 17 58 22 58 30C58 38 46 43 32 43C18 43 6 38 6 30Z' fill='#a0a0a0'/><path d='M6 30C6 22 18 17 32 17C46 17 58 22 58 30C58 38 46 43 32 43C18 43 6 38 6 30Z' fill='none' stroke='currentColor' stroke-width='3'/><path d='M36 34L60 34L60 58L36 58Z' fill='#d05050'/></svg>",
    ),
    (
        "connect",
        "app",
        "<svg><path d='M6 32L20 32M44 32L58 32' fill='none' stroke='currentColor' stroke-width='5'/><path d='M20 18L31 18L31 46L20 46Z' fill='#4090e0'/><path d='M33 18L44 18L44 46L33 46Z' fill='#a0a0a0'/></svg>",
    ),
    (
        "disconnect",
        "app",
        "<svg><path d='M4 32L12 32M52 32L60 32' fill='none' stroke='currentColor' stroke-width='5'/><path d='M12 18L23 18L23 46L12 46Z' fill='#4090e0'/><path d='M41 18L52 18L52 46L41 46Z' fill='#a0a0a0'/><path d='M36 14L28 50' fill='none' stroke='#d05050' stroke-width='4'/></svg>",
    ),
    (
        "cloud_edit",
        "app",
        "<svg><circle cx='10' cy='24' r='4.5' fill='#a0a0a0'/><circle cx='22' cy='12' r='4.5' fill='#4090e0'/><circle cx='36' cy='18' r='4.5' fill='#4090e0'/><circle cx='50' cy='10' r='4.5' fill='#a0a0a0'/><circle cx='24' cy='28' r='4.5' fill='#a0a0a0'/><path d='M6 46L58 46' fill='none' stroke='currentColor' stroke-width='4.5'/><circle cx='38' cy='46' r='8' fill='#4090e0' stroke='currentColor' stroke-width='3'/></svg>",
    ),
    (
        "take_out",
        "app",
        "<svg><circle cx='10' cy='44' r='4.5' fill='#a0a0a0'/><circle cx='18' cy='28' r='4.5' fill='#a0a0a0'/><circle cx='28' cy='44' r='4.5' fill='#a0a0a0'/><circle cx='34' cy='20' r='4.5' fill='#a0a0a0'/><circle cx='14' cy='56' r='4.5' fill='#a0a0a0'/><circle cx='28' cy='57' r='4.5' fill='#a0a0a0'/><path d='M35 43L61 43' fill='none' stroke='#d05050' stroke-width='6'/></svg>",
    ),
    (
        "points",
        "app",
        "<svg><path d='M14 48L32 14L52 42Z' fill='none' stroke='currentColor' stroke-width='4'/><circle cx='14' cy='48' r='8' fill='#4090e0'/><circle cx='32' cy='14' r='8' fill='#4090e0'/><circle cx='52' cy='42' r='8' fill='#4090e0'/></svg>",
    ),
];

static ICONS: IconSet = IconSet::new(IconData {
    role_names: ROLES,
    role_source_hex: CODES,
    palette: [LIGHT, DARK],
    accent_names: &["danger"],
    // The three active colours in red, for actions that remove something.
    accents: &[&[
        (7, [232, 120, 112], [240, 132, 124]),
        (8, [204, 62, 58], [226, 86, 80]),
        (9, [160, 40, 38], [178, 58, 54]),
    ]],
    accent_variants: &[],
    masters: DRAWINGS,
    aliases: &[],
    icon_accents: &[],
    danger_accent: "danger",
});

pub fn install() {
    icons::install(&ICONS);
}

#[cfg(test)]
pub fn is_drawn(name: &str) -> bool {
    DRAWINGS.iter().any(|(drawn, ..)| *drawn == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_can_be_drawn() {
        for (name, _, drawing) in DRAWINGS {
            ICONS
                .parse(drawing)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}
