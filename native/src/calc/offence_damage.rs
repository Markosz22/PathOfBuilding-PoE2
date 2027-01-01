//! What the damage passes start from (section O-c/main of calcs.offence):
//! explosions, disabled damage, conversion and one pass per hand.
use super::cfg::Stats;
use super::names::{Damage, Field, Key, field, name};
use super::offence::{Branch, Offence};
use super::offence_head::{Pass, damage_conversion};
use super::query::FrameId;
use super::{Refuse, Step};
use crate::store::Value;

impl Offence<'_> {
    /// Section O-c/main
    pub(crate) fn start_damage(&mut self) -> Step {
        self.explosions()?;
        self.state.can_deal_over_time = !self.flag_with(name::DEAL_NO_DAMAGE_OVER_TIME)?;
        for kind in Damage::ALL {
            let names = [name::DEAL_NO[kind], name::DEAL_NO_DAMAGE];
            let cfg = Some(self.place.cfg);
            let none = self.calc.flag(self.place.mods, cfg, &names)?;
            self.state.can_deal[kind.at()] = !none.truthy();
        }
        self.state.conversion = damage_conversion(&self.calc, self.place.mods, self.place.cfg)?;
        self.state.passes = [None; 2];
        // Lua takes isAttack at the end of O-a. The flag is the same here only because nothing in O-b writes
        // it, and because preSkillTypeFunc and preDamageFunc, which might, are refused.
        if self.skill_flag(field::SKILL_ATTACK)? {
            self.attack_passes()
        } else {
            self.at(Branch::SkillPass);
            self.state.passes[0] = Some(Pass {
                hand: None,
                source: self.place.data,
                cfg: self.place.cfg,
                output: self.place.output,
            });
            Ok(())
        }
    }

    /// Explosions of a corpse and of monsters add damage by their life.
    fn explosions(&mut self) -> Step {
        let corpse = self.skill_data(field::SKILL_CORPSE_LIFE)?;
        let enemy = self.skill.enemy_level;
        let life = if corpse.truthy() {
            self.at(Branch::CorpseLife);
            corpse.num()?
        } else {
            let level = enemy.filter(|level| level.fract() == 0.0 && *level >= 1.0);
            let table = &self.data.monster_life_table;
            let own = level.and_then(|level| table.get(level as usize - 1).copied());
            own.unwrap_or(100.0)
        };
        self.state.monster_life = life;
        if self.skill_data(field::SKILL_EXPLODE_CORPSE)?.truthy()
            && (corpse.truthy() || enemy.is_some())
        {
            self.at(Branch::ExplodeCorpse);
            let kind = self.skill_data(field::SKILL_CORPSE_EXPLOSION_DAMAGE_TYPE)?;
            let kind = if kind.truthy() {
                Damage::ALL
                    .into_iter()
                    .find(|known| self.is_text(kind, Damage::TEXTS[known.at()].as_bytes()))
                    .ok_or(Refuse::Unsupported("explosion of an unknown damage type"))?
            } else {
                Damage::Physical
            };
            let own = self.skill_data(field::SKILL_CORPSE_EXPLOSION_LIFE_MULTIPLIER)?;
            let fire = self.skill_data(field::SKILL_SELF_FIRE_EXPLOSION_LIFE_MULTIPLIER)?;
            let bonus = life * own.or(fire).num()?;
            self.set_data(field::BONUS_MIN[kind], bonus)?;
            self.set_data(field::BONUS_MAX[kind], bonus)?;
        }
        if self.skill_flag(field::SKILL_MONSTER_EXPLODE)? {
            self.at(Branch::MonsterExplode);
            for kind in Damage::ALL {
                let part = self.skill_data(field::EFFECTIVE_EXPLODE_PERCENTAGE[kind])?;
                let base = part.or(Value::ZERO).num()? * life / 100.0;
                self.set_data(field::MIN_OF[kind], base)?;
                self.set_data(field::MAX_OF[kind], base)?;
            }
        }
        Ok(())
    }

    fn attack_passes(&mut self) -> Step {
        self.at(Branch::AttackPasses);
        for hand in self.place.hands {
            self.calc.over.frames.clear(hand.0);
        }
        let precise = self.state.precise_technique;
        let precise = if precise { Value::True } else { Value::Nil };
        self.set(field::PRECISE_TECHNIQUE, precise)?;
        let cfg = Some(self.place.cfg);
        let names = [name::WEAPON_BASE_CRIT_CHANCE];
        let crit = self.calc.override_(self.place.mods, cfg, &names)?;
        let mut count = 0;
        for (hand, flag) in [field::SKILL_WEAPON1_ATTACK, field::SKILL_WEAPON2_ATTACK]
            .into_iter()
            .enumerate()
        {
            if self.skill_flag(flag)? {
                self.state.passes[count] = Some(self.attack_pass(hand, crit)?);
                count += 1;
            }
        }
        Ok(())
    }

    fn attack_pass(&mut self, hand: usize, crit: Value) -> Step<Pass> {
        self.at([Branch::MainPass, Branch::OffPass][hand]);
        let (output, source) = (self.place.hands[hand], self.place.sources[hand]);
        let cfg = self.place.weapon_cfgs[hand];
        let cfg = cfg.ok_or(Refuse::Raises("attempt to index field 'weaponCfg'"))?;
        self.calc.over.cfgs.edit(cfg).skill_stats = Some(Stats::Frame(output.0));
        self.calc.over.frames.clear(source.0);
        if hand == 0 && self.skill_flag(field::SKILL_REPLACE_UNARMED)? {
            self.at(Branch::ReplacedUnarmed);
            let rate = 1000.0 / self.skill_data(field::SKILL_ATTACK_TIME)?.num()?;
            self.calc.set_out(source, field::ATTACK_RATE, rate)?;
        } else if self.skill_flag(field::SKILL_UNARMED)? {
            self.at(Branch::UnarmedPass);
            self.calc.over.frames.copy(self.place.unarmed.0, source.0);
        } else {
            let weapon = self.place.weapons[hand];
            self.calc.over.frames.copy(weapon.0, source.0);
        }
        let own = |offence: &Self, field| offence.calc.out(source, field);
        if hand == 0
            && own(self, field::FACEBREAKER_ITEM_DAMAGE)?.truthy()
            && self.skill.one_hand_mace.0.truthy()
        {
            self.at(Branch::Facebreaker);
            for kind in Damage::ALL {
                for (from, to) in [
                    (field::FACEBREAKER_MIN[kind], field::MIN_OF[kind]),
                    (field::FACEBREAKER_MAX[kind], field::MAX_OF[kind]),
                ] {
                    let value = own(self, from)?.or(Value::ZERO);
                    self.calc.set_out(source, to, value)?;
                }
            }
        }
        let kind = own(self, field::SKILL_TYPE)?;
        if crit.truthy() && kind.truthy() && !self.is_text(kind, b"None") {
            self.at(Branch::CritFixed);
            self.calc.set_out(source, field::CRIT_CHANCE, crit)?;
        }
        let chance = self.skill_data(field::CRIT_CHANCE)?;
        if chance.truthy() {
            self.at(Branch::CritOfSkill);
            self.calc.set_out(source, field::CRIT_CHANCE, chance)?;
        }
        if hand == 1 {
            self.off_hand_values(source)?;
        }
        Ok(Pass {
            hand: Some(hand),
            source,
            cfg,
            output,
        })
    }
    fn off_hand_values(&mut self, source: FrameId) -> Step {
        let pairs: [([Field; 2], Damage); 3] = [
            (
                [
                    field::SKILL_SET_OFF_HAND_PHYSICAL_MIN,
                    field::SKILL_SET_OFF_HAND_PHYSICAL_MAX,
                ],
                Damage::Physical,
            ),
            (
                [
                    field::SKILL_SET_OFF_HAND_FIRE_MIN,
                    field::SKILL_SET_OFF_HAND_FIRE_MAX,
                ],
                Damage::Fire,
            ),
            (
                [
                    field::SKILL_SET_OFF_HAND_COLD_MIN,
                    field::SKILL_SET_OFF_HAND_COLD_MAX,
                ],
                Damage::Cold,
            ),
        ];
        for ([from_min, from_max], kind) in pairs {
            let (low, high) = (self.skill_data(from_min)?, self.skill_data(from_max)?);
            if low.truthy() && high.truthy() {
                self.at(Branch::OffHandDamage);
                self.calc.set_out(source, field::MIN_OF[kind], low)?;
                self.calc.set_out(source, field::MAX_OF[kind], high)?;
            }
        }
        let time = self.skill_data(field::SKILL_ATTACK_TIME)?;
        if time.truthy() {
            self.at(Branch::OffHandAttackTime);
            let rate = 1000.0 / time.num()?;
            self.calc.set_out(source, field::ATTACK_RATE, rate)?;
        }
        Ok(())
    }
}
