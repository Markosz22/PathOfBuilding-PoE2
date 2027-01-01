//! Common.lua and CalcTools.lua.
//!
//! Powers. LuaJIT's interpreter and compiler and Rust's `powf` all call the C
//! runtime's `pow`, with one exception: the compiler turns an exponent that it
//! knows to be 2 into `x * x`. native/audit/calc_math.py compares the three bit
//! for bit and fails on a power in the Calc modules that is not listed here.
//!
//! | Exponent | Where | Call |
//! |---|---|---|
//! | `2` | CalcDefence, CalcOffence | [`square`] |
//! | `0.4`, `2.5` | CalcOffence, shock | [`pow`] with [`Exponent::Fixed`] |
//! | `0.55`, `0.57` | data.misc.PvpElemental1 and PvpNonElemental1 | `Fixed` |
//! | `0.9` | getGemStatRequirement | `Fixed` |
//! | `actorLevel - 1`, `rerolls` | CalcTools, CalcOffence | [`Exponent::Computed`] |
//! | `hitRate`, instances, StackPotential | CalcOffence | `Computed` |
//! | `precision`, `dec` with base 10 | CalcOffence, CalcPerform, Common | [`power_of_ten`] |
use super::cfg::CfgId;
use super::names::Name;
use super::query::{Calc, Db};
use super::{Refuse, Step};
pub(crate) use crate::store::{BASE, INC, max, min};

/// `10 ^ dec`, which is exact for every decimal count in use.
pub(crate) fn power_of_ten(dec: u32) -> f64 {
    debug_assert!(dec <= 22);
    (0..dec).fold(1.0, |power, _| power * 10.0)
}

/// Common.lua `round(val)`
#[inline]
pub(crate) fn round(val: f64) -> f64 {
    (val + 0.5).floor()
}

/// Common.lua `roundSymmetric(val)`
#[inline]
pub(crate) fn round_symmetric(val: f64) -> f64 {
    if val >= 0.0 {
        (val + 0.5).floor()
    } else {
        (val - 0.5).ceil()
    }
}

/// Common.lua `round(val, dec)`, also with dec 0
pub(crate) fn round_to(val: f64, dec: u32) -> f64 {
    let power = power_of_ten(dec);
    (val * power + 0.5).floor() / power
}

/// Common.lua `floor(val, dec)`. Without dec it is m_floor, so `f64::floor`.
pub(crate) fn floor_to(val: f64, dec: u32) -> f64 {
    let mult = power_of_ten(dec);
    (val * mult + 0.0001).floor() / mult
}

/// An exponent as the source has it
#[derive(Clone, Copy, Debug)]
pub(crate) enum Exponent {
    /// A number in the source or in data.misc
    Fixed(f64),
    /// Calculated by Lua
    Computed(f64),
}
/// The fixed exponents and the largest computed one that were compared
const FIXED: [f64; 5] = [0.4, 0.55, 0.57, 0.9, 2.5];
const MAX_COMPUTED: f64 = 1000.0;

/// `x ^ y` and `math.pow(x, y)`. Refuses exponents that were never compared.
pub(crate) fn pow(x: f64, y: Exponent) -> Step<f64> {
    match y {
        // The compiler also knows a loop counter that it unrolled.
        Exponent::Computed(2.0) => square(x),
        Exponent::Fixed(y) if FIXED.contains(&y) => Ok(c_pow(x, y)),
        Exponent::Computed(y) if (0.0..=MAX_COMPUTED).contains(&y) => Ok(c_pow(x, y)),
        _ => Err(Refuse::Unsupported("exponent was never compared with Lua")),
    }
}

/// LLVM would replace constant exponents, as LuaJIT's compiler does with 2.
pub(super) fn c_pow(x: f64, y: f64) -> f64 {
    x.powf(std::hint::black_box(y))
}

/// `x ^ 2`. LuaJIT's interpreter calls pow and its compiler multiplies. They
/// differ in the last bit for one value in 2,000, and then Lua has to answer.
pub(crate) fn square(x: f64) -> Step<f64> {
    let product = x * x;
    if product.to_bits() == c_pow(x, 2.0).to_bits() || product.is_nan() {
        Ok(product)
    } else {
        Err(Refuse::Unsupported("x ^ 2 depends on LuaJIT's compiler"))
    }
}

/// calcLib.mod
pub(crate) fn mod_(calc: &Calc, db: Db, cfg: Option<CfgId>, names: &[Name]) -> Step<f64> {
    let (inc, more) = mods(calc, db, cfg, names)?;
    Ok(inc * more)
}

/// calcLib.mods
pub(crate) fn mods(calc: &Calc, db: Db, cfg: Option<CfgId>, names: &[Name]) -> Step<(f64, f64)> {
    let inc = 1.0 + calc.sum(db, INC, cfg, names)? / 100.0;
    Ok((inc, calc.more(db, cfg, names)?))
}

/// calcLib.val
pub(crate) fn val(calc: &Calc, db: Db, name: Name, cfg: Option<CfgId>) -> Step<f64> {
    let base = calc.sum(db, BASE, cfg, &[name])?;
    if base != 0.0 {
        Ok(base * mod_(calc, db, cfg, &[name])?)
    } else {
        Ok(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A base whose square the C runtime rounds differently than `x * x`. Which
    /// bases do depends on the computer.
    fn split() -> Option<f64> {
        let mut bases = (2..1_000_000).map(|n| 1.0 / f64::from(n));
        bases.find(|&x| c_pow(x, 2.0) != x * x)
    }

    #[test]
    fn square_refuses_what_luajit_leaves_open() {
        assert_eq!(square(0.75), Ok(0.5625));
        assert_eq!(square(-0.0).map(f64::to_bits), Ok(0));
        if let Some(split) = split() {
            assert!(square(split).is_err());
        }
    }

    #[test]
    fn pow_refuses_what_was_not_compared() {
        assert_eq!(pow(0.25, Exponent::Computed(0.5)), Ok(0.5));
        assert_eq!(pow(0.5, Exponent::Computed(2.0)), Ok(0.25));
        if let Some(split) = split() {
            assert!(pow(split, Exponent::Computed(2.0)).is_err());
        }
        assert!(pow(4.0, Exponent::Fixed(2.5)).is_ok());
        for y in [0.5, 2.0, 3.0, f64::NAN] {
            assert!(pow(4.0, Exponent::Fixed(y)).is_err(), "{y}");
        }
        for y in [-1.0, 1000.5, f64::NAN, f64::INFINITY] {
            assert!(pow(4.0, Exponent::Computed(y)).is_err(), "{y}");
        }
    }

    /// The second operand wins a tie and any comparison with NaN.
    #[test]
    fn min_and_max_choose_like_luajit() {
        for choose in [min, max] {
            assert_eq!(choose(0.0, -0.0).to_bits(), (-0.0f64).to_bits());
            assert_eq!(choose(-0.0, 0.0).to_bits(), 0);
            assert_eq!(choose(f64::NAN, 1.0), 1.0);
            assert!(choose(1.0, f64::NAN).is_nan());
        }
    }

    #[test]
    fn rounds_like_common_lua() {
        assert_eq!((round(2.5), round(-2.5), round(-0.5)), (3.0, -2.0, 0.0));
        assert_eq!(round(0.499_999_999_999_999_94), 1.0);
        assert_eq!((round_symmetric(2.5), round_symmetric(-2.5)), (3.0, -3.0));
        assert_eq!((round_to(2.675, 2), round_to(7.6, 0)), (2.68, 8.0));
        assert_eq!((floor_to(1.499_95, 4), floor_to(-0.1, 0)), (1.499_9, -1.0));
    }
}
