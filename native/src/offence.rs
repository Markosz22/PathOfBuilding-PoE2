//! Damage conversion and gain in CalcOffence's damage type order.
const N: usize = 5;
type Row = [f64; N];
type Matrix = [Row; N];

#[repr(C)]
pub struct Conversion {
    skill: Matrix,
    global: Matrix,
    remaining: Row,
    global_total: Row,
    order: [[u8; N]; N],
}

fn normalize(row: &mut Row) -> f64 {
    let mut total = 0.0;
    for x in &mut *row {
        let value = x.max(0.0);
        total += value;
        *x = value / 100.0;
    }
    if total > 100.0 {
        let factor = 100.0 / total;
        for x in row {
            *x *= factor;
        }
        total = 100.0;
    }
    total / 100.0
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_normalize(c: &mut Conversion) {
    for i in 0..N {
        c.remaining[i] = 1.0 - normalize(&mut c.skill[i]);
        c.global_total[i] = normalize(&mut c.global[i]);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_convert(c: &mut Conversion) {
    for i in 0..N {
        let skill = c.skill[i];
        let row = &mut c.skill[i];
        // Lua assigns the retained part before adding each global row. Overlapping
        // destinations therefore require the original pairs() order.
        for &index in &c.order[i] {
            if index == 0 {
                break;
            }
            let j = index as usize - 1;
            let share = if i == j && skill[j] == 0.0 {
                c.remaining[i]
            } else {
                skill[j]
            };
            if i != j {
                row[j] = share * (1.0 - c.global_total[j]);
            }
            for (dst, fraction) in row.iter_mut().zip(c.global[j]) {
                *dst += share * fraction;
            }
        }
        let mut total = 0.0;
        for x in row {
            let percent = (*x * 100.0 + 0.5).floor();
            *x = percent / 100.0;
            total += percent;
        }
        c.remaining[i] = 1.0 - (total / 100.0).min(1.0);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_gain(skill: &Matrix, global: &mut Matrix, cold_only: i32) {
    for (row, skill_row) in global.iter_mut().zip(skill) {
        let mut total = 0.0;
        for (x, y) in row.iter_mut().zip(skill_row) {
            *x = (x.max(0.0) + y.max(0.0)) / 100.0;
            total += *x;
        }
        if cold_only != 0 {
            row[2] = total;
        }
    }
}

#[derive(Default, Clone, Copy)]
#[repr(C)]
pub struct Range {
    converted_min: f64,
    converted_max: f64,
    gained_min: f64,
    gained_max: f64,
    summed_min: f64,
    summed_max: f64,
}

#[repr(C)]
pub struct Damage {
    conversion: Matrix,
    gain: Matrix,
    remaining: Row,
    min: Row,
    max: Row,
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_ranges(d: &Damage, out: &mut [Range; N]) {
    // All gains use the same post-conversion bases. Gains never feed other gains.
    for (i, dst) in out.iter_mut().enumerate() {
        *dst = Range::default();
        for j in 0..N {
            let fraction = d.conversion[j][i];
            if fraction > 0.0 {
                dst.converted_min += d.min[j] * fraction;
                dst.converted_max += d.max[j] * fraction;
            }
        }
        dst.summed_min = d.min[i] * d.remaining[i] + dst.converted_min;
        dst.summed_max = d.max[i] * d.remaining[i] + dst.converted_max;
    }
    let bases = *out;
    for (i, dst) in out.iter_mut().enumerate() {
        for (j, base) in bases.iter().enumerate() {
            let fraction = d.gain[j][i];
            if fraction > 0.0 {
                dst.gained_min += base.summed_min * fraction;
                dst.gained_max += base.summed_max * fraction;
            }
        }
        dst.summed_min += dst.gained_min;
        dst.summed_max += dst.gained_max;
    }
}
