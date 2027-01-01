//! Mirrors the numeric helpers at the top of Modules/CalcDefence.lua.
#![allow(clippy::manual_clamp)] // clamp propagates NaN, unlike LuaJIT min/max.
// Lua's round is floor(x + 0.5). LuaJIT min/max select the second
// operand on unordered comparisons, including zero-over-zero accuracy.
#[unsafe(no_mangle)]
pub extern "C" fn pob_hit_chance(evasion: f64, accuracy: f64, uncapped: i32) -> f64 {
    if accuracy < 0.0 {
        return 5.0;
    }
    let raw = accuracy * 1.25 / (accuracy + evasion * 0.3) * 100.0;
    let chance = (raw + 0.5).floor();
    if uncapped != 0 {
        chance.max(5.0)
    } else {
        chance.min(100.0).max(5.0)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_monster_hit_chance(evasion: f64, accuracy: f64) -> f64 {
    if accuracy < 0.0 {
        return 5.0;
    }
    let raw = (1.0 - 0.95 * evasion / (evasion + 4.0 * accuracy)) * 100.0;
    (raw + 0.5).floor().min(100.0).max(5.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_deflect_chance(deflection: f64, accuracy: f64, cap: f64) -> f64 {
    if deflection < 1.0 {
        return 0.0;
    }
    let miss = accuracy / (accuracy + deflection * 0.12) * 150.0 - 50.0;
    (100.0 - (miss + 0.5).floor()).min(cap).max(0.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_armour_reduction(armour: f64, raw: f64, ratio: f64) -> f64 {
    if armour == 0.0 && raw == 0.0 {
        return 0.0;
    }
    if armour < 0.0 {
        -(-armour / (-armour + raw * ratio) * 100.0)
    } else {
        armour / (armour + raw * ratio) * 100.0
    }
}
