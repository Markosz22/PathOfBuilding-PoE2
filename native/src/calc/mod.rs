//! The part of calcs.perform that is written directly in Rust. Each Lua
//! function or section has one Rust function that keeps its statement order.
//! chain.rs runs them one after the other for the rankings in the app.
pub(crate) mod buffs;
pub(crate) mod cfg;
pub(crate) mod chain;
pub(crate) mod check;
pub(crate) mod data;
pub(crate) mod defence;
pub(crate) mod defence_recovery;
pub(crate) mod ehp;
pub(crate) mod input;
pub(crate) mod names;
pub(crate) mod offence;
pub(crate) mod offence_ailment;
pub(crate) mod offence_crit;
pub(crate) mod offence_damage;
pub(crate) mod offence_dot;
pub(crate) mod offence_exert;
pub(crate) mod offence_head;
pub(crate) mod offence_hit;
pub(crate) mod offence_place;
pub(crate) mod offence_shadow;
pub(crate) mod offence_speed;
pub(crate) mod offence_use;
pub(crate) mod output;
pub(crate) mod perform;
pub(crate) mod primary;
pub(crate) mod query;
pub(crate) mod shadow;
pub(crate) mod start;
pub(crate) mod tools;
pub(crate) mod trigger_rates;
pub(crate) mod triggers;

use crate::store::{Fail, Refused, Value};

/// Why the native calculation gives a candidate back to Lua. It never guesses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Refuse {
    /// Lua would raise: arithmetic on nil
    NilArithmetic,
    /// Lua would raise another error
    Raises(&'static str),
    /// Tabulate reached this row, which has no source
    Source(u32),
    Unsupported(&'static str),
}

impl Refuse {
    pub(crate) fn text(self) -> String {
        match self {
            Refuse::Unsupported(why) | Refuse::Raises(why) => why.into(),
            why => format!("{why:?}"),
        }
    }
}

pub(crate) type Step<T = ()> = Result<T, Refuse>;

impl From<Fail> for Refuse {
    fn from(fail: Fail) -> Refuse {
        match fail {
            Fail::Lua(reason) => Refuse::Raises(reason),
            Fail::Source(row) => Refuse::Source(row),
            Fail::Unsupported(reason) => Refuse::Unsupported(reason),
        }
    }
}

impl From<Refused> for Refuse {
    fn from(refused: Refused) -> Refuse {
        let (Refused::Malformed(reason) | Refused::Unsupported(reason)) = refused;
        Refuse::Unsupported(reason)
    }
}

impl From<f64> for Value {
    fn from(x: f64) -> Value {
        Value::Num(x)
    }
}

impl From<bool> for Value {
    fn from(x: bool) -> Value {
        if x { Value::True } else { Value::False }
    }
}

impl Value {
    /// An operand of arithmetic or of `<`. nil is an error, never 0. Lua's
    /// `x or 0` is `x.or(Value::ZERO)`, which keeps a 0 and replaces false.
    pub(crate) fn num(self) -> Step<f64> {
        match self {
            Value::Num(x) => Ok(x),
            Value::Nil => Err(Refuse::NilArithmetic),
            _ => Err(Refuse::Unsupported(
                "arithmetic on a value that is not a number",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_follow_lua() {
        let (zero, one) = (Value::ZERO, Value::Num(1.0));
        assert!(zero.truthy() && Value::True.truthy());
        assert!(!Value::Nil.truthy() && !Value::False.truthy());
        assert!(zero.or(one).same(zero));
        assert!(Value::Nil.or(one).same(one) && Value::False.or(one).same(one));
        assert!(!Value::Nil.same(Value::False) && !Value::False.same(zero));
        assert_eq!(Value::Nil.num(), Err(Refuse::NilArithmetic));
        assert!(matches!(Value::False.num(), Err(Refuse::Unsupported(_))));
        assert_eq!(zero.num(), Ok(0.0));
    }
}
