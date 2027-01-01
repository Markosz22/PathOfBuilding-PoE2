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

#[repr(C)]
pub struct NumericMod {
    value: f64,
    flags: i64,
    keywords: i64,
}

/// # Safety
/// The caller supplies count initialized rows, live for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_sum_mods(
    rows: *const NumericMod,
    count: usize,
    flags: i64,
    keywords: i64,
    match_all: i64,
    result: f64,
) -> f64 {
    let rows = unsafe { std::slice::from_raw_parts(rows, count) };
    sum_mods(rows, flags, keywords, match_all, result)
}

fn sum_mods(
    rows: &[NumericMod],
    flags: i64,
    keywords: i64,
    match_all: i64,
    mut result: f64,
) -> f64 {
    // Continue the preceding stat's sum. Summing separately changes rounding.
    for row in rows {
        if (row.flags == 0 && row.keywords == 0)
            || pob_match_mod(flags, keywords, row.flags, row.keywords, match_all) != 0
        {
            result += row.value;
        }
    }
    result
}

fn min(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

#[repr(C)]
pub struct Reductions {
    ends: [usize; 16],
    values: [[f64; 3]; 5],
    elemental: [u8; 5],
}

/// # Safety
/// The caller supplies an exclusive initialized batch and disjoint, aligned
/// rows readable through the last exclusive end. Ends must be nondecreasing.
/// Neither pointer is retained. Even empty batches require non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_damage_reductions(
    rows: *const NumericMod,
    batch: &mut Reductions,
    match_all: i64,
    default_cap: f64,
    global_cap: f64,
) {
    let rows = unsafe { std::slice::from_raw_parts(rows, batch.ends[15]) };
    let elemental = &rows[batch.ends[14]..];
    let mut start = 0;
    for (i, out) in batch.values.iter_mut().enumerate() {
        let [max_end, base_end, hit_end] = [
            batch.ends[i * 3],
            batch.ends[i * 3 + 1],
            batch.ends[i * 3 + 2],
        ];
        // ModStore:Max returns nil unless a matching value exceeds zero.
        let mut maximum = 0.0;
        for row in &rows[start..max_end] {
            if row.value > maximum && pob_match_mod(0, 0, row.flags, row.keywords, match_all) != 0 {
                maximum = row.value;
            }
        }
        let cap = min(
            if maximum > 0.0 { maximum } else { default_cap },
            global_cap,
        );
        let mut base = sum_mods(&rows[max_end..base_end], 0, 0, match_all, 0.0);
        if batch.elemental[i] != 0 {
            base = sum_mods(elemental, 0, 0, match_all, base);
        }
        let ordinary = min(min(if 0.0 > base { 0.0 } else { base }, cap), cap);
        let hit = ordinary + sum_mods(&rows[base_end..hit_end], 0, 0, match_all, 0.0);
        *out = [cap, ordinary, min(min(hit, cap), cap)];
        start = hit_end;
    }
}

#[repr(C)]
pub struct DamageShifts {
    ends: [usize; 50],
    enemy: [f64; 5],
    hit: [[f64; 5]; 5],
    dot: [[f64; 5]; 5],
    taken: [f64; 5],
    total: f64,
}

/// # Safety
/// The caller supplies an exclusive initialized batch and disjoint, aligned
/// rows readable through the last exclusive end. Ends must be nondecreasing.
/// Neither pointer is retained. Even empty batches require non-null pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_damage_shifts(
    rows: *const NumericMod,
    batch: &mut DamageShifts,
    match_all: i64,
) {
    let ends = &batch.ends;
    let rows = unsafe { std::slice::from_raw_parts(rows, ends[49]) };
    // Each non-self pair has a general group followed by a hit-only group.
    // The last five pairs are shared Elemental groups indexed by destination.
    let mut group = 0;
    let mut start = 0;
    for (source, &enemy) in batch.enemy.iter().enumerate() {
        let mut dot_total = 0.0;
        let mut hit_total = 0.0;
        for dest in 0..5 {
            if source == dest {
                continue;
            }
            let mid = ends[group];
            let end = ends[group + 1];
            let mut dot = sum_mods(&rows[start..mid], 0, 0, match_all, 0.0);
            let mut hit_only = sum_mods(&rows[mid..end], 0, 0, match_all, 0.0);
            // Physical, Lightning, Cold, Fire, Chaos in CalcDefence order.
            if (1..=3).contains(&source) {
                let elem = 40 + dest * 2;
                let general = &rows[ends[elem - 1]..ends[elem]];
                let hits = &rows[ends[elem]..ends[elem + 1]];
                dot = sum_mods(general, 0, 0, match_all, dot);
                hit_only = sum_mods(hits, 0, 0, match_all, hit_only);
            }
            let hit = dot + hit_only;
            batch.dot[source][dest] = dot;
            batch.hit[source][dest] = hit;
            dot_total += dot;
            hit_total += hit;
            group += 2;
            start = end;
        }
        // LuaJIT max(remainder, 0) chooses positive zero on ties and NaN.
        let dot = 100.0 - dot_total;
        let hit = 100.0 - hit_total;
        batch.dot[source][source] = if dot > 0.0 { dot } else { 0.0 };
        batch.hit[source][source] = if hit > 0.0 { hit } else { 0.0 };
        batch.taken[source] = enemy * batch.hit[source][source] / 100.0;
    }

    // Start with same-type damage, then add conversions in source order.
    for (source, &enemy) in batch.enemy.iter().enumerate() {
        for (dest, taken) in batch.taken.iter_mut().enumerate() {
            if source != dest {
                *taken += enemy * batch.hit[source][dest] / 100.0;
            }
        }
    }
    batch.total = 0.0;
    for &taken in &batch.taken {
        batch.total += taken;
    }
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
