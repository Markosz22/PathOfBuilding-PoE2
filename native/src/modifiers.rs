//! Arithmetic for ModStore:EvalMod after Lua resolves the actor and inputs.
//! LuaJIT min/max choose operand two on ties and unordered comparisons.

// Global.lua AND64 combines the high 21 bits and a signed bit.band low word.
// Preserve the sign even when the result feeds another keyword mask.
fn and53(a: i64, b: i64) -> i64 {
    let bits = a & b;
    (bits & 0x001f_ffff_0000_0000) + i64::from(bits as i32)
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_match_mod(
    flags: i64,
    keywords: i64,
    required: i64,
    filter: i64,
    match_all: i64,
) -> i32 {
    if and53(flags, required) != required {
        return 0;
    }
    if filter == 0 {
        return 1;
    }
    let mask = !match_all;
    let wanted = and53(filter, mask);
    let matched = and53(and53(keywords, mask), wanted);
    i32::from(if and53(filter, match_all) != 0 {
        matched == wanted
    } else {
        wanted == 0 || matched != 0
    })
}

fn min(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

// ScaleAddMod uses a different rounding rule from EvalMod. The precision
// factor comes from Lua's data tables, including the default for fractions.
#[unsafe(no_mangle)]
pub extern "C" fn pob_scale_effect(value: f64, scale: f64, power: f64, nearest: i32) -> f64 {
    let scaled = value * scale;
    if power != 0.0 {
        (scaled * power).floor() / power
    } else if nearest != 0 {
        if scaled >= 0.0 {
            (scaled + 0.5).floor()
        } else {
            (scaled - 0.5).ceil()
        }
    } else {
        (((scaled * 100.0 + 0.5).floor()) / 100.0).trunc()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_scale_mod(
    value: f64,
    base: f64,
    factor: f64,
    offset: f64,
    limit: f64,
    limit_kind: i32,
    percent: i32,
    floor: i32,
    invert: i32,
) -> f64 {
    let mut mult = if percent != 0 {
        let scale = base * (factor / 100.0);
        if floor != 0 { scale.floor() } else { scale }
    } else {
        (base / factor + 0.0001).floor()
    };
    if limit_kind == 1 {
        mult = min(mult, limit);
    }
    if invert != 0 && mult != 0.0 {
        mult = 1.0 / mult;
    }
    let raw = value * mult + offset;
    let scaled = if percent != 0 { raw.ceil() } else { raw };
    match limit_kind {
        2 => min(scaled, limit),
        3 => {
            if scaled > limit {
                scaled
            } else {
                limit
            }
        }
        _ => scaled,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_mod_threshold(
    value: f64,
    threshold: f64,
    upper: i32,
    equals: i32,
    percent: f64,
) -> i32 {
    let threshold = threshold * (percent / 100.0);
    i32::from(
        !((upper != 0 && value > threshold)
            || (equals != 0 && value != threshold)
            || (upper == 0 && value < threshold)),
    )
}
