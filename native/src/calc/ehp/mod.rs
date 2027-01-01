//! calcs.buildDefenceEstimations, one file per slice. Breakdowns are not ported:
//! a build that shows them is calculated by Lua.
mod damage;

mod hits;
mod max_hits;
mod pools;
mod recovery;
mod shadow;
pub(crate) mod taken;

use super::Step;
use super::cfg::CfgId;
use super::data::{Env, Static};
use super::names::{Category, Damage, Field, Name};
use super::query::{Calc, Db, FrameId};
use crate::store::{Cfg, Sym, Value};

/// One entry of actor.companionLifeList
pub(crate) struct Companion {
    pub(crate) life: f64,
    pub(crate) loyalty_redirect: Option<f64>,
}

/// The actor whose estimations run
#[derive(Clone, Copy)]
pub(crate) struct Actor<'a> {
    pub(crate) mod_db: Db,
    /// actor.enemy.modDB
    pub(crate) enemy_db: Db,
    /// env.modDB
    pub(crate) env_db: Db,
    pub(crate) output: FrameId,
    /// actor.parent.output and actor.partyMembers.output, None without such an
    /// actor. An actor that is not in the snapshot has to be refused before.
    pub(crate) parent: Option<FrameId>,
    pub(crate) party_members: Option<FrameId>,
    /// actor == env.minion
    pub(crate) is_minion: bool,
    pub(crate) companions: Option<&'a [Companion]>,
}

/// The cfgs that the Lua code writes down as tables
pub(crate) struct Cfgs {
    /// `enemyCfg`: { keywordFlags = NOT64(KeywordFlag.MatchAll) }
    enemy: CfgId,
    /// { flags = ModFlag.Hit }
    hit: CfgId,
    /// { flags = ModFlag.Attack, keywordFlags = 0 }, and with flags = 0
    impale_attack: CfgId,
    impale_other: CfgId,
}

impl Cfgs {
    /// Before `Cfgs::keep`, so that they stay for every candidate.
    pub(crate) fn add(cfgs: &mut super::cfg::Cfgs, data: &Static) -> Cfgs {
        let mut add = |flags, keywords| {
            cfgs.add(Cfg {
                flags,
                keywords,
                ..Cfg::default()
            })
        };
        Cfgs {
            enemy: add(None, Some(not64(data.match_all))),
            hit: add(Some(data.hit), None),
            impale_attack: add(Some(data.attack), Some(0)),
            impale_other: add(Some(0), Some(0)),
        }
    }
}

/// NOT64 of Global.lua for a value below 2^53
fn not64(a: i64) -> i64 {
    let (high, low) = (a.div_euclid(1 << 32), a.rem_euclid(1 << 32));
    let high = i64::from(!(high as u32)) & 0x1F_FFFF;
    (high << 32) + i64::from(!(low as u32))
}

/// actor.damageShiftTable and actor.damageOverTimeShiftTable, by source and
/// destination
#[derive(Clone, Copy, Default)]
pub(crate) struct Shifts {
    pub(crate) hit: [[f64; 5]; 5],
    pub(crate) dot: [[f64; 5]; 5],
}

/// One call of calcs.buildDefenceEstimations with the locals that live across
/// its sections
pub(crate) struct Estimations<'a> {
    pub(crate) calc: Calc<'a>,
    data: &'static Static,
    env: &'a Env,
    actor: Actor<'a>,
    cfgs: &'a Cfgs,
    /// damageCategoryConfig
    category: Category,
    pub(crate) shifts: Shifts,
}

impl<'a> Estimations<'a> {
    pub(crate) fn new(
        calc: Calc<'a>,
        data: &'static Static,
        env: &'a Env,
        actor: Actor<'a>,
        cfgs: &'a Cfgs,
    ) -> Estimations<'a> {
        Estimations {
            calc,
            data,
            env,
            actor,
            cfgs,
            category: env.enemy_damage_type.unwrap_or(Category::Average),
            shifts: Shifts::default(),
        }
    }

    // `output.X`, `modDB:Sum(type, nil, ...)`, `modDB:More(nil, ...)` and
    // `modDB:Flag(nil, ...)`

    #[inline]
    fn out(&self, field: Field) -> Step<Value> {
        self.calc.out(self.actor.output, field)
    }
    #[inline]
    fn num(&self, field: Field) -> Step<f64> {
        self.calc.num(self.actor.output, field)
    }
    #[inline]
    fn set(&mut self, field: Field, value: impl Into<Value>) -> Step {
        self.calc.set_out(self.actor.output, field, value)
    }
    #[inline]
    fn sum(&self, kind: Sym, names: &[Name]) -> Step<f64> {
        self.calc.sum(self.actor.mod_db, kind, None, names)
    }
    #[inline]
    fn more(&self, names: &[Name]) -> Step<f64> {
        self.calc.more(self.actor.mod_db, None, names)
    }
    #[inline]
    fn flag(&self, names: &[Name]) -> Step<bool> {
        Ok(self.calc.flag(self.actor.mod_db, None, names)?.truthy())
    }
}

/// isElemental[damageType]
fn elemental(damage: Damage) -> bool {
    matches!(damage, Damage::Fire | Damage::Cold | Damage::Lightning)
}
/// `isElemental[damageType] and name or nil`
fn if_elemental(damage: Damage, name: Name) -> Name {
    if elemental(damage) { name } else { Name::NIL }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not64_matches_global_lua() {
        // NOT64(KeywordFlag.MatchAll) as Lua prints it
        assert_eq!(not64(0x4000_0000), 0x1F_FFFF_BFFF_FFFF);
        assert_eq!(not64(0), 0x1F_FFFF_FFFF_FFFF);
    }
}
