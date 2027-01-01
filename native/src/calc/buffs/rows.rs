//! ModStore 93-139 and CalcPerform 42-64. Lua aliases the original row
//! until it has to scale it. ModStore's copy is recursive.
use super::*;
use crate::calc::tools::round_to;
use crate::modifiers::pob_scale_effect;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Direct,
    Nested,
    Key { level: bool },
    Opaque,
}

/// Bound once per modifier. params identifies the types and formatTag
/// strings of its ordered tags, apart from the mutable first-tag bonus.
/// shape identifies the other payload fields, including nested mod params.
pub struct Template {
    pub row: u32,
    pub name: Sym,
    pub kind: Sym,
    pub flags: i64,
    pub keywords: i64,
    pub masks: u32,
    pub source: Option<Sym>,
    pub params: u32,
    pub shape: u32,
    pub target: Target,
    pub value: Value,
    pub scales_inner: bool,
    pub unscalable: bool,
    pub precision: Option<f64>,
    pub fractional: f64,
    pub first: usize,
    pub div: Value,
    pub limit: Value,
    pub totem: Option<Sym>,
    /// Never copied for a totem
    pub no_totem: bool,
    pub defence: bool,
    pub defence_name: Option<Sym>,
}

#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub template: usize,
    pub name: Sym,
    pub value: Value,
    // None means read the live first tag. A copied tag can itself have nil bonus.
    pub copied: Option<Value>,
    pub shallow: bool,
}

impl Item {
    pub fn new(rows: &[Template], template: usize) -> Self {
        let t = &rows[template];
        Self {
            template,
            name: t.name,
            value: t.value,
            copied: None,
            shallow: false,
        }
    }

    pub fn bonus(self, rows: &[Template], tags: &[Value]) -> Value {
        self.copied
            .unwrap_or_else(|| tags[rows[self.template].first])
    }

    pub fn scaled(
        mut self,
        rows: &[Template],
        tags: &[Value],
        scale: f64,
        nearest: bool,
    ) -> Step<Self> {
        let t = &rows[self.template];
        if scale == 1.0 || t.unscalable {
            return Ok(self);
        }
        self.copied = Some(self.bonus(rows, tags));
        if let Target::Key { level } = t.target {
            let v = self.value.num()? * scale;
            self.value = Value::Num(if level { v.floor() } else { round_to(v, 2) });
        } else if let Value::Num(v) = self.value {
            let power = t
                .precision
                .unwrap_or(if v.floor() != v { t.fractional } else { 0.0 });
            self.value = Value::Num(pob_scale_effect(v, scale, power, i32::from(nearest)));
        }
        Ok(self)
    }

    pub fn matches(self, other: Self, rows: &[Template], tags: &[Value]) -> bool {
        let (a, b) = (&rows[self.template], &rows[other.template]);
        self.name == other.name
            && a.kind == b.kind
            && a.flags == b.flags
            && a.keywords == b.keywords
            && a.masks == b.masks
            && a.params == b.params
            && self.bonus(rows, tags).same(other.bonus(rows, tags))
    }
}

pub fn merge(src: &[Item], dest: &mut Vec<Item>, rows: &[Template], tags: &[Value]) -> Step {
    for &item in src {
        if rows[item.template].kind != LIST
            && let Some(old) = dest.iter_mut().find(|old| item.matches(**old, rows, tags))
        {
            if rows[old.template].target == Target::Direct
                && let Value::Num(before) = old.value
            {
                if rows[item.template].target != Target::Direct {
                    return Err(Refuse::Raises("non-numeric buff compared to number"));
                }
                let Value::Num(after) = item.value else {
                    return Err(Refuse::Raises("non-numeric buff compared to number"));
                };
                if after > before {
                    *old = item;
                }
            }
        } else {
            dest.push(item);
        }
    }
    Ok(())
}
