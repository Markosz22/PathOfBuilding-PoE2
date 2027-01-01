//! ModStore 82-119 and 127-135 and CalcPerform 42-64 for the rows of items.
//! buffs/rows.rs has the same rules for skills, whose first tag can change.
use super::*;
use crate::modifiers::pob_scale_effect;

/// What ScaleAddMod multiplies
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Target {
    /// `mod.value`
    Direct,
    /// `mod.value.mod.value`
    Nested,
    /// `mod.value[mod.value.keyOfScaledMod]`, a whole number for a level
    Key { level: bool },
    /// A table without either
    Opaque,
}

/// A modifier of an item
pub(super) struct Template {
    pub(super) row: u32,
    /// Equal for two modifiers that compareModParams calls equal
    pub(super) params: u32,
    pub(super) target: Target,
    /// The number of the target, or whatever is in its place
    pub(super) value: Value,
    /// Whether a scaling tag replaces the same number of the payload
    pub(super) scales_inner: bool,
    pub(super) unscalable: bool,
    /// `mod.type == "LIST"`, which mergeBuff never merges
    pub(super) list: bool,
    /// `10 ^ precision` for the target and for numbers with a fraction
    pub(super) power: Option<f64>,
    pub(super) fractional: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Item {
    pub(super) template: usize,
    pub(super) value: Value,
    pub(super) copied: bool,
}

fn scale_number(value: f64, scale: f64, power: Option<f64>, fractional: f64) -> f64 {
    let whole = value.floor() == value;
    let power = power.unwrap_or(if whole { 0.0 } else { fractional });
    pob_scale_effect(value, scale, power, 0)
}

impl Template {
    pub(super) fn scaled(&self, template: usize, value: Value, scale: f64) -> Step<Item> {
        let (mut value, copied) = (value, scale != 1.0 && !self.unscalable);
        if copied {
            if let Target::Key { level } = self.target {
                let x = value.num()? * scale;
                value = if level { x.floor() } else { round_to(x, 2) }.into();
            } else if let Value::Num(x) = value {
                value = scale_number(x, scale, self.power, self.fractional).into();
            }
        }
        Ok(Item {
            template,
            value,
            copied,
        })
    }
    /// The row of a modifier with this value
    pub(super) fn row(&self, calc: &Calc, item: Item) -> store::Row {
        let mut row = calc.row(self.row).clone();
        if self.target == Target::Direct {
            row.value = item.value;
        } else if item.copied
            && let (Value::Ref(id), Value::Num(x)) = (row.value, item.value)
        {
            row.value = Value::Scaled(id, x);
            if self.scales_inner {
                row.inner = item.value;
            }
        }
        row
    }
}

/// `mergeBuff`
pub(super) fn merge(rows: &[Template], dest: &mut Vec<Item>, item: Item, list: bool) -> Step {
    let new = &rows[item.template];
    let same = |old: &&mut Item| rows[old.template].params == new.params;
    let Some(old) = dest.iter_mut().find(same).filter(|_| !list) else {
        dest.push(item);
        return Ok(());
    };
    if rows[old.template].target == Target::Direct
        && let Value::Num(before) = old.value
    {
        let (Target::Direct, Value::Num(after)) = (new.target, item.value) else {
            return Err(Refuse::Raises("item modifier compared to a number"));
        };
        if after > before {
            *old = item;
        }
    }
    Ok(())
}

/// The number of a modifier that the calculation made itself, scaled
pub(super) fn scaled_number(value: f64, scale: f64, power: Option<f64>, fractional: f64) -> f64 {
    if scale == 1.0 {
        value
    } else {
        scale_number(value, scale, power, fractional)
    }
}
