//! Arcade game classification, BIOS filter, friendly titles, read-only 68000 RAM auto-facing
//! detection, and 60 Hz frame-exact one-key special move macros (KOF / KOV / CPS / Generic).

use anyhow::{Result, bail};

use crate::model::NesButton;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcadeGameFamily {
    Kof,
    Kov,
    BeatEmUp,
    Fighter,
    Generic,
}

/// Known arcade BIOS / device zip stems that must be skipped from the playable game library.
const ARCADE_BIOS_STEMS: &[&str] = &[
    "neogeo",
    "pgm",
    "qsound",
    "qsound_hle",
    "ym2608",
    "namcoc69",
    "namcoc70",
    "namcoc75",
    "skns",
    "decocass",
    "isgsm",
    "midssio",
    "nmk004",
    "bubsys",
    "cchip",
    "cps3",
    "taitofx1",
    "kinst",
    "hiscore",
    "neocdz",
    "neogeo_bios",
    "pgm_bios",
    "uni-bios",
    "unibios",
];

pub fn is_arcade_bios_stem(stem: &str) -> bool {
    let lower = stem.trim().to_ascii_lowercase();
    ARCADE_BIOS_STEMS.iter().any(|&b| lower == b)
}

/// Map well-known FBNeo / MAME arcade romset stems to friendly bilingual display titles.
pub fn friendly_arcade_title(stem: &str) -> String {
    let lower = stem.trim().to_ascii_lowercase();
    let title = match lower.as_str() {
        "kof94" => Some("拳皇 94"),
        "kof95" => Some("拳皇 95"),
        "kof96" => Some("拳皇 96"),
        "kof97" | "kof97h" | "kof97pls" | "kof97oro" => Some("拳皇 97"),
        "kof98" | "kof98h" | "kof98n" | "kof98um" => Some("拳皇 98"),
        "kof99" | "kof99h" => Some("拳皇 99"),
        "kof2000" | "kof2000n" => Some("拳皇 2000"),
        "kof2001" => Some("拳皇 2001"),
        "kof2002" | "kof2002b" | "kof2002mp" | "kf2k2pls" => Some("拳皇 2002"),
        "kov" | "kov115" | "kov100" => Some("三国战纪"),
        "kovplus" | "kovplusa" => Some("三国战纪·风云再起"),
        "kovsh" | "kovshp" => Some("三国战纪·群雄争霸"),
        "kov2" | "kov2p" | "kov2nl" => Some("三国战纪 2"),
        "orlegend" | "orlegnde" | "orlegndc" => Some("西游释厄传"),
        "olds" | "oldsplus" => Some("西游释厄传 Super"),
        "dino" | "dinou" | "dinoj" | "dinoh" => Some("恐龙快打"),
        "wof" | "wofu" | "wofj" | "wofch" => Some("吞食天地2·赤壁之战"),
        "captcomm" | "captcommu" | "captcommj" => Some("名将"),
        "knights" | "knightsu" | "knightsj" => Some("圆桌骑士"),
        "punisher" | "punisheru" | "punisherj" => Some("惩罚者"),
        "mslug" => Some("合金弹头 1"),
        "mslug2" => Some("合金弹头 2"),
        "mslugx" => Some("合金弹头 X"),
        "mslug3" | "mslug3h" => Some("合金弹头 3"),
        "mslug4" => Some("合金弹头 4"),
        "mslug5" => Some("合金弹头 5"),
        "sf2" | "sf2ce" | "sf2hf" | "sf2t" => Some("街头霸王 2"),
        "sfa2" => Some("少年街霸 2"),
        "sfa3" => Some("少年街霸 3"),
        "sfiii3" | "sfiii3n" => Some("街头霸王 3.3"),
        "samsho" => Some("侍魂 1"),
        "samsho2" => Some("侍魂 2"),
        "samsho4" => Some("侍魂 4"),
        "samsh5sp" => Some("侍魂零 特别版"),
        "garou" => Some("饿狼传说·狼之印记"),
        "lastblad" => Some("月华剑士 1"),
        "lastbld2" => Some("月华剑士 2"),
        "sengoku3" => Some("战国传承 3"),
        "ddtod" => Some("龙与地下城 1"),
        "ddsom" => Some("龙与地下城 2"),
        "avsp" => Some("异形大战铁血战士"),
        "1944" => Some("1944 征服世界"),
        "19xx" => Some("19XX 命运之战"),
        "mshvsf" | "mvsc" => Some("漫画英雄对卡普空"),
        "hook" => Some("铁钩船长"),
        "snowbros" | "snowbro2" => Some("雪人兄弟"),
        "sunsetbl" | "ssriders" => Some("落日骑士"),
        _ => None,
    };
    if let Some(cn) = title {
        format!("{cn} ({stem})")
    } else {
        stem.to_owned()
    }
}

pub fn detect_arcade_family(rom_name: &str) -> ArcadeGameFamily {
    let lower = rom_name.to_ascii_lowercase();
    if lower.contains("kof") || lower.contains("kf2k") || rom_name.contains("拳皇") {
        ArcadeGameFamily::Kof
    } else if lower.contains("kov")
        || lower.contains("orleg")
        || lower.contains("olds")
        || rom_name.contains("三国战纪")
        || rom_name.contains("西游释厄传")
        || rom_name.contains("风云再起")
    {
        ArcadeGameFamily::Kov
    } else if lower.contains("dino")
        || lower.contains("wof")
        || lower.contains("captcomm")
        || lower.contains("knights")
        || lower.contains("punisher")
        || lower.contains("sengoku")
        || lower.contains("ddsom")
        || lower.contains("avsp")
        || rom_name.contains("恐龙快打")
        || rom_name.contains("名将")
        || rom_name.contains("吞食天地")
        || rom_name.contains("圆桌骑士")
    {
        ArcadeGameFamily::BeatEmUp
    } else if lower.contains("sf2")
        || lower.contains("sfa")
        || lower.contains("sfiii")
        || lower.contains("samsh")
        || lower.contains("garou")
        || lower.contains("lastbl")
        || lower.contains("mvsc")
        || rom_name.contains("街头霸王")
        || rom_name.contains("侍魂")
        || rom_name.contains("饿狼")
    {
        ArcadeGameFamily::Fighter
    } else {
        ArcadeGameFamily::Generic
    }
}

/// Strictly read-only 68000 System RAM auto-facing detector for KOF 97 / 98 / 2002.
/// Reads P1 & P2 real-time X coordinates (supporting both big-endian and 16-bit byte-swapped
/// FBNeo Neo Geo 68k work RAM layouts) and returns `Some(true)` if P1 faces right,
/// `Some(false)` if P1 faces left, or `None` when not in an active match.
pub fn detect_p1_facing_right_from_ram(rom_name: &str, ram: &[u8]) -> Option<bool> {
    if detect_arcade_family(rom_name) != ArcadeGameFamily::Kof {
        return None;
    }
    // Neo Geo 68000 work RAM is 64 KiB (`0x100000..=0x10FFFF`).
    // In KOF 97 / 98 / 2002: P1 struct sits at offset `0x8100`, P2 struct at `0x8300`,
    // with 16-bit horizontal arena coordinate X at `+0x18` (valid stage range `0x0010..=0x03F0`).
    const P1_X_OFF: usize = 0x8118;
    const P2_X_OFF: usize = 0x8318;
    if ram.len() < P2_X_OFF + 2 {
        return None;
    }

    let read_pair = |big_endian: bool| -> Option<(u16, u16)> {
        let p1 = if big_endian {
            u16::from_be_bytes([ram[P1_X_OFF], ram[P1_X_OFF + 1]])
        } else {
            u16::from_le_bytes([ram[P1_X_OFF], ram[P1_X_OFF + 1]])
        };
        let p2 = if big_endian {
            u16::from_be_bytes([ram[P2_X_OFF], ram[P2_X_OFF + 1]])
        } else {
            u16::from_le_bytes([ram[P2_X_OFF], ram[P2_X_OFF + 1]])
        };
        let valid = (0x0010..=0x03F0).contains(&p1)
            && (0x0010..=0x03F0).contains(&p2)
            && p1.abs_diff(p2) >= 4;
        valid.then_some((p1, p2))
    };

    // Prefer big-endian 68000 word order; fall back to 16-bit host-swapped FBNeo buffer order.
    let (p1_x, p2_x) = read_pair(true).or_else(|| read_pair(false))?;
    Some(p1_x < p2_x)
}

/// Build a 60 Hz frame-exact arcade special-move input sequence `(button_mask, allow_live_dpad)`.
/// Directions automatically mirror left/right according to `facing_right`.
pub fn build_arcade_macro_queue(name: &str, facing_right: bool) -> Result<Vec<(u16, bool)>> {
    let down = NesButton::Down.mask();
    let fwd = if facing_right {
        NesButton::Right.mask()
    } else {
        NesButton::Left.mask()
    };
    let back = if facing_right {
        NesButton::Left.mask()
    } else {
        NesButton::Right.mask()
    };
    let df = down | fwd;
    let db = down | back;

    // FBNeo Arcade button mapping:
    // A = NesButton::B (J / 轻拳 / 攻击)
    // B = NesButton::A (K / 轻脚 / 跳跃)
    // C = NesButton::Y (U / 重拳 / 切道具)
    // D = NesButton::X (I / 重脚 / 用道具)
    let btn_a = NesButton::B.mask();
    let btn_b = NesButton::A.mask();
    let btn_c = NesButton::Y.mask();
    let btn_d = NesButton::X.mask();
    let coin = NesButton::Coin.mask() | NesButton::Select.mask();

    let mut q: Vec<(u16, bool)> = Vec::with_capacity(48);
    let mut push_n = |mask: u16, frames: usize, allow_dpad: bool| {
        for _ in 0..frames {
            q.push((mask, allow_dpad));
        }
    };

    match name {
        // 投币 (Coin)
        "arcade_coin" | "coin" => {
            push_n(coin, 6, true);
        }
        // 《拳皇》一键八稚女: ↓ ↘ → ↘ ↓ ↙ ← + A/C
        "kof_maiden" => {
            push_n(down, 2, false);
            push_n(df, 2, false);
            push_n(fwd, 2, false);
            push_n(df, 2, false);
            push_n(down, 2, false);
            push_n(db, 2, false);
            push_n(back, 2, false);
            push_n(back | btn_a | btn_c, 5, false);
        }
        // 《拳皇》一键大蛇薙: ↓ ↙ ← ↙ ↓ ↘ → + A/C
        "kof_orochinagi" => {
            push_n(down, 2, false);
            push_n(db, 2, false);
            push_n(back, 2, false);
            push_n(db, 2, false);
            push_n(down, 2, false);
            push_n(df, 2, false);
            push_n(fwd, 2, false);
            push_n(fwd | btn_a | btn_c, 5, false);
        }
        // 《拳皇》一键葵花三段: 3x (↓ ↙ ← + A)
        "kof_aoi_hana" => {
            for hit in 0..3 {
                push_n(down, 2, false);
                push_n(db, 2, false);
                push_n(back, 2, false);
                push_n(back | btn_a, 3, false);
                if hit < 2 {
                    push_n(0, 12, false);
                }
            }
        }
        // 《拳皇》ABC 爆气
        "kof_max" => {
            push_n(btn_a | btn_b | btn_c, 6, true);
        }
        // 《拳皇》AB 闪避翻滚
        "kof_dodge" => {
            push_n(btn_a | btn_b, 5, true);
        }
        // 《三国战纪》/ 通用清版过关 A+B 保险爆气
        "kov_burst" => {
            push_n(btn_a | btn_b, 6, true);
        }
        // 《三国战纪》/ 通用清版 →→A 跑攻
        "kov_dash_atk" => {
            push_n(fwd, 3, false);
            push_n(0, 2, false);
            push_n(fwd, 5, false);
            push_n(fwd | btn_a, 5, false);
        }
        // 《三国战纪》快捷切道具 (C)
        "kov_item_next" => {
            push_n(btn_c, 4, true);
        }
        // 《三国战纪》快捷用道具 (D)
        "kov_item_use" => {
            push_n(btn_d, 4, true);
        }
        // 《街头霸王》等通用格斗：↓ ↘ → + 拳 (波动拳)
        "sf_hadouken" => {
            push_n(down, 2, false);
            push_n(df, 2, false);
            push_n(fwd, 2, false);
            push_n(fwd | btn_a, 4, false);
        }
        // 《街头霸王》等通用格斗：→ ↓ ↘ + 拳 (升龙拳)
        "sf_shoryuken" => {
            push_n(fwd, 2, false);
            push_n(down, 2, false);
            push_n(df, 2, false);
            push_n(df | btn_a, 4, false);
        }
        other => bail!("未知的街机出招宏：{other}"),
    }
    Ok(q)
}
