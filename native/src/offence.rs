//! Damage conversion and gain in CalcOffence's damage type order.
const N: usize = 5;
type Row = [f64; N];
type Matrix = [Row; N];

#[derive(Clone, Debug, Default)]
#[repr(C)]
pub struct Conversion {
    pub(crate) skill: Matrix,
    pub(crate) global: Matrix,
    pub(crate) remaining: Row,
    global_total: Row,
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
pub extern "C" fn pob_convert_v2(c: &mut Conversion) {
    for i in 0..N {
        c.remaining[i] = 1.0 - normalize(&mut c.skill[i]);
        c.global_total[i] = normalize(&mut c.global[i]);
    }
    for i in 0..N {
        let skill = c.skill[i];
        let row = &mut c.skill[i];
        let share = |j: usize| {
            if i == j && skill[j] == 0.0 {
                c.remaining[i]
            } else {
                skill[j]
            }
        };
        let converts = |j: &usize| share(*j) > 0.0 && c.global_total[*j] > 0.0;
        // Set what each type keeps before adding converted damage, so a chain
        // cannot overwrite an amount already added.
        for j in (0..N).filter(converts).filter(|&j| i != j) {
            row[j] = share(j) * (1.0 - c.global_total[j]);
        }
        for j in (0..N).filter(converts) {
            for (dst, fraction) in row.iter_mut().zip(c.global[j]) {
                *dst += share(j) * fraction;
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

#[repr(C)]
pub struct BaseHit {
    source: [[f64; 4]; N],
    added: [[f64; 4]; N],
    mult: Row,
    base_multiplier: f64,
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_base_hit(
    batch: &BaseHit,
    c: &Conversion,
    d: &mut Hand,
    out: &mut [Range; N],
) {
    for i in 0..N {
        let [min, bonus_min, max, bonus_max] = batch.source[i];
        let [skill_min, enemy_min, skill_max, enemy_max] = batch.added[i];
        let added_min = skill_min + enemy_min;
        let added_max = skill_max + enemy_max;
        d.min[i] = (min + bonus_min + added_min * batch.mult[i]) * batch.base_multiplier;
        d.max[i] = (max + bonus_max + added_max * batch.mult[i]) * batch.base_multiplier;
    }
    pob_ranges_v2(c, d, out);
}

#[derive(Default)]
#[repr(C)]
pub struct Hand {
    pub(crate) skill: Matrix,
    pub(crate) gain: Matrix,
    pub(crate) min: Row,
    pub(crate) max: Row,
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_gain_v2(d: &mut Hand, cold_only: i32) {
    for (row, skill_row) in d.gain.iter_mut().zip(&d.skill) {
        let mut total = 0.0;
        for (x, y) in row.iter_mut().zip(skill_row) {
            *x = (x.max(0.0) + y.max(0.0)) / 100.0;
            total += *x;
        }
        if cold_only != 0 {
            // Lua publishes only Cold. Other entries must also be absent from ranges.
            row.fill(0.0);
            row[2] = total;
        }
    }
}

#[derive(Default, Clone, Copy)]
#[repr(C)]
pub struct Range {
    pub(crate) converted_min: f64,
    pub(crate) converted_max: f64,
    pub(crate) gained_min: f64,
    pub(crate) gained_max: f64,
    pub(crate) summed_min: f64,
    pub(crate) summed_max: f64,
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_ranges_v2(c: &Conversion, d: &Hand, out: &mut [Range; N]) {
    // All gains use the same post-conversion bases. Gains never feed other gains.
    for (i, dst) in out.iter_mut().enumerate() {
        *dst = Range::default();
        for j in 0..N {
            let fraction = c.skill[j][i];
            if fraction > 0.0 {
                dst.converted_min += d.min[j] * fraction;
                dst.converted_max += d.max[j] * fraction;
            }
        }
        dst.summed_min = d.min[i] * c.remaining[i] + dst.converted_min;
        dst.summed_max = d.max[i] * c.remaining[i] + dst.converted_max;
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
