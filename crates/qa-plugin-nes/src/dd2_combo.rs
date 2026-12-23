//! Pure read-only 6502 RAM state-driven combo engine for Double Dragon II
//! and 60 Hz FC macro sequences (zero ROM edits, zero WRAM writes).

use anyhow::{Result, bail};

use crate::model::NesButton;

/// Pure read-only 6502 RAM state-driven combo engine for Double Dragon II (zero ROM edits,
/// zero WRAM writes — watches Billy's real Z-height & crouch-rise state instead of blind frame counts).
#[derive(Debug, Clone, Copy)]
pub enum Dd2SmartCombo {
    Hurricane {
        /// 0 = wait idle & jump, 1 = watch Z-height apex, 2 = hold trigger A+B
        phase: u8,
        timer: u8,
    },
    RiseMove {
        knee: bool,
        facing_right: bool,
        /// 0 = wait idle & jump (skipped if already crouching!), 1 = watch real crouch-rise in RAM, 2 = hold trigger
        phase: u8,
        timer: u8,
    },
}

pub fn is_double_dragon_ii_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.contains("双截龙2")
        || name.contains("双截龙Ⅱ")
        || lower.contains("double dragon 2")
        || lower.contains("double dragon ii")
}

/// Evaluate and optionally advance the read-only 6502 RAM state-driven combo for Double Dragon II.
/// Returns `Some((mask, allow_live_dpad))` while active, or `None` once finished/cancelled.
pub fn poll_dd2_smart_combo(
    slot: &mut Option<Dd2SmartCombo>,
    ram: &[u8],
    advance: bool,
) -> Option<(u16, bool)> {
    let mut combo = (*slot)?;
    if ram.len() <= 0x045C {
        if advance {
            *slot = None;
        }
        return None;
    }
    let c7 = ram[0x00C7]; // 0x82=stand/walk, 0x85=jump, 0x86=crouch, 0x87/8B=knee, 0x88=uppercut, 0x9F/A0=hurricane
    let c9 = ram[0x00C9]; // 0x0E=crouch-ready, 0x0F=rising
    let t55 = ram[0x0055]; // crouch sub-timer (>= 0x05 is sweet spot)
    let z_height = ram[0x045C]; // vertical height above floor (apex >= 0x24)
    let ab = NesButton::A.mask() | NesButton::B.mask();

    let (out_mask, allow_dpad, done) = match &mut combo {
        Dd2SmartCombo::Hurricane { phase, timer } => match *phase {
            0 => {
                // Wait until idle/walk (or already airborne); never chain punches if mid-attack.
                if z_height > 0 || c7 == 0x85 {
                    *phase = 1;
                    *timer = 0;
                    (0, true, false)
                } else if *timer >= 20 {
                    (0, true, true)
                } else if c7 == 0x82 || c7 == 0x83 || *timer >= 6 {
                    // Tap clean A+B for 3 frames to initiate jump
                    let m = if (*timer % 5) < 3 { ab } else { 0 };
                    if advance {
                        *timer += 1;
                    }
                    (m, true, false)
                } else {
                    if advance {
                        *timer += 1;
                    }
                    (0, true, false)
                }
            }
            1 => {
                if z_height >= 0x24 {
                    *phase = 2;
                    *timer = 0;
                    (ab, true, false)
                } else if *timer >= 36 || (z_height == 0 && *timer > 4) {
                    (0, true, true)
                } else {
                    if advance {
                        *timer += 1;
                    }
                    (0, true, false)
                }
            }
            _ => {
                if advance {
                    *timer += 1;
                }
                (ab, true, *timer >= 5)
            }
        },
        Dd2SmartCombo::RiseMove {
            knee,
            facing_right,
            phase,
            timer,
        } => {
            let fwd = if *facing_right {
                NesButton::Right.mask()
            } else {
                NesButton::Left.mask()
            };
            let fire_mask = if *knee { fwd | ab } else { ab };
            match *phase {
                0 => {
                    // If already landing/crouching (e.g. after jump or knockdown), fire immediately!
                    if c7 == 0x86 {
                        *phase = 1;
                        *timer = 0;
                        if c9 == 0x0E && t55 >= 0x05 {
                            *phase = 2;
                            (fire_mask, false, false)
                        } else {
                            (0, false, false)
                        }
                    } else if z_height > 0 || c7 == 0x85 {
                        // Airborne! Move to crouch-watch phase.
                        *phase = 1;
                        *timer = 0;
                        (0, false, false)
                    } else if *timer >= 22 {
                        (0, false, true)
                    } else if c7 == 0x82 || c7 == 0x83 || *timer >= 8 {
                        // Neutralize 1 frame before clean standing jump so walking velocity doesn't interfere
                        let m = if *timer == 0 {
                            0
                        } else if (*timer % 5) < 3 {
                            ab
                        } else {
                            0
                        };
                        if advance {
                            *timer += 1;
                        }
                        (m, false, false)
                    } else {
                        if advance {
                            *timer += 1;
                        }
                        (0, false, false)
                    }
                }
                1 => {
                    // Watch Billy's REAL 6502 crouch-rise state in WRAM!
                    if c7 == 0x86 && c9 == 0x0E && t55 >= 0x05 {
                        *phase = 2;
                        *timer = 0;
                        (fire_mask, false, false)
                    } else if *timer >= 90 {
                        // Safety timeout (e.g., hit/grabbed by enemy mid-jump)
                        (0, false, true)
                    } else {
                        if advance {
                            *timer += 1;
                        }
                        (0, false, false)
                    }
                }
                _ => {
                    if advance {
                        *timer += 1;
                    }
                    (fire_mask, false, *timer >= 6)
                }
            }
        }
    };

    if advance {
        *slot = if done { None } else { Some(combo) };
    }
    Some((out_mask, allow_dpad))
}

pub enum FcMacroPlan {
    Smart(Dd2SmartCombo),
    Queue(Vec<(u16, bool)>),
}

pub fn build_fc_macro_plan(
    name: &str,
    use_dd2_ram: bool,
    facing_right: bool,
) -> Result<FcMacroPlan> {
    let ab = NesButton::A.mask() | NesButton::B.mask();
    let fwd = if facing_right {
        NesButton::Right.mask()
    } else {
        NesButton::Left.mask()
    };
    match name {
        "jump" => Ok(FcMacroPlan::Queue(vec![(ab, true); 4])),
        "hurricane" => {
            if use_dd2_ram {
                Ok(FcMacroPlan::Smart(Dd2SmartCombo::Hurricane {
                    phase: 0,
                    timer: 0,
                }))
            } else {
                let mut q = Vec::with_capacity(21);
                q.extend(std::iter::repeat_n((ab, true), 4));
                q.extend(std::iter::repeat_n((0, true), 12));
                q.extend(std::iter::repeat_n((ab, true), 5));
                Ok(FcMacroPlan::Queue(q))
            }
        }
        "hyper_knee" => {
            if use_dd2_ram {
                Ok(FcMacroPlan::Smart(Dd2SmartCombo::RiseMove {
                    knee: true,
                    facing_right,
                    phase: 0,
                    timer: 0,
                }))
            } else {
                let mut q = Vec::with_capacity(59);
                q.extend(std::iter::repeat_n((ab, false), 4));
                q.extend(std::iter::repeat_n((0, false), 49));
                q.extend(std::iter::repeat_n((fwd | ab, false), 6));
                Ok(FcMacroPlan::Queue(q))
            }
        }
        "hyper_uppercut" => {
            if use_dd2_ram {
                Ok(FcMacroPlan::Smart(Dd2SmartCombo::RiseMove {
                    knee: false,
                    facing_right,
                    phase: 0,
                    timer: 0,
                }))
            } else {
                let mut q = Vec::with_capacity(59);
                q.extend(std::iter::repeat_n((ab, false), 4));
                q.extend(std::iter::repeat_n((0, false), 49));
                q.extend(std::iter::repeat_n((ab, false), 6));
                Ok(FcMacroPlan::Queue(q))
            }
        }
        other => bail!("未知的出招宏：{other}"),
    }
}
