//! Hit and leech passes from CalcOffence. Keep operation order for LuaJIT parity.
#[unsafe(no_mangle)]
pub extern "C" fn pob_roll_hit(
    low: f64,
    high: f64,
    scaled: f64,
    fist: f64,
    call: f64,
    empowerment: f64,
    combined: f64,
    warcry: f64,
    crit: f64,
    lucky: f64,
    unscalable: i32,
    out: &mut [f64; 4],
) {
    let mult = scaled * fist * call * empowerment * combined * warcry;
    let scale = if unscalable != 0 { 1.0 } else { mult * crit };
    let low = low * scale;
    let high = high * scale;
    let normal_avg = low / 2.0 + high / 2.0;
    let lucky_avg = low / 3.0 + 2.0 * high / 3.0;
    *out = [
        low,
        high,
        normal_avg * (1.0 - lucky) + lucky_avg * lucky,
        mult,
    ];
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_mitigate_hit(
    low: f64,
    high: f64,
    avg: f64,
    taken_inc: f64,
    taken_more: f64,
    resist: f64,
    min_pen: f64,
    pen: f64,
    cannot_ignore: i32,
    ignore_non_negative: i32,
    uses_resistance: i32,
    invert: f64,
    out: &mut [f64; 7],
) {
    let after_pen = |res: f64| {
        if cannot_ignore != 0 {
            res
        } else if ignore_non_negative != 0 && res >= 0.0 {
            0.0
        } else if res > min_pen {
            let reduced = res - pen;
            if reduced > min_pen { reduced } else { min_pen }
        } else {
            res
        }
    };
    let normal = after_pen(resist);
    let inverted = after_pen(-resist);
    let mut effective = resist;
    let mut factor = (1.0 + taken_inc / 100.0) * taken_more;
    if uses_resistance != 0 {
        effective = if invert > 0.0 {
            normal * (1.0 - invert) + inverted * invert
        } else {
            normal
        };
        factor *= 1.0 - effective / 100.0;
    }
    *out = [
        low * factor,
        high * factor,
        avg * factor,
        factor,
        effective,
        normal,
        inverted,
    ];
}

#[repr(C)]
#[derive(Default)]
pub struct Leech {
    low: f64,
    high: f64,
    low_share: f64,
    high_share: f64,
    amounts: [[f64; 3]; 3],
}

impl Leech {
    /// Average, minimum and maximum of Life, Mana and EnergyShield
    pub(crate) fn amounts(&self) -> &[[f64; 3]; 3] {
        &self.amounts
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pob_add_leech(
    total: f64,
    avg: f64,
    low: f64,
    high: f64,
    cap: f64,
    life: f64,
    mana: f64,
    shield: f64,
    out: &mut Leech,
) {
    // Vary one damage type while holding the others at their average.
    let low_total = total - (avg - low);
    let high_total = total + (high - avg);
    out.low_share = if low_total > 0.0 {
        low / low_total
    } else {
        0.0
    };
    out.high_share = high / high_total;
    let capped = |value: f64| if cap < value { cap } else { value };
    let mean = capped(total) * (avg / total);
    out.low = capped(low_total) * out.low_share;
    out.high = capped(high_total) * out.high_share;
    for (amount, pct) in out.amounts.iter_mut().zip([life, mana, shield]) {
        let fraction = pct / 100.0;
        if fraction > 0.0 {
            amount[0] += mean * fraction;
            amount[1] += out.low * fraction;
            amount[2] += out.high * fraction;
        }
    }
}
