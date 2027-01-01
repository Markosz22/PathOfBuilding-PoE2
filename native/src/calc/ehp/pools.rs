//! Slice E-b, first part: "-- stun" up to the total pools.
use super::{Estimations, elemental};
use crate::calc::names::{Category, Damage, Field, Name, field, name};
use crate::calc::tools::{self, BASE, INC, max, min};
use crate::calc::{Refuse, Step};
use crate::store::{MORE, Value};

/// calcLifeHitPoolWithLossPrevention
fn life_hit_pool(life: f64, max_life: f64, prevented: f64, below_half_prevented: f64) -> f64 {
    let half = max_life * 0.5;
    let above_low = max(life - half, 0.0);
    above_low / (1.0 - prevented / 100.0)
        + min(life, half) / (1.0 - below_half_prevented / 100.0) / (1.0 - prevented / 100.0)
}

/// Energy shield that protects mana, for Mind over Matter
enum ManaProtection {
    None,
    All,
    /// manaProtected and the share of damage that bypasses energy shield
    Part(f64, f64),
}

/// `max(pool - protected, 0) + min(pool, protected) / share`
pub(super) fn behind(pool: f64, protected: f64, share: f64) -> f64 {
    max(pool - protected, 0.0) + min(pool, protected) / share
}

impl Estimations<'_> {
    /// CalcDefence.lua#E-b/main
    pub(crate) fn pools_and_hits(&mut self) -> Step {
        self.pools()?;
        self.hits()
    }

    /// From "-- stun" up to "-- number of damaging hits"
    fn pools(&mut self) -> Step {
        self.stun()?;
        self.life_recoverable()?;
        self.prevented_life_loss()?;
        self.energy_shield_bypass()?;
        self.mind_over_matter()?;
        self.guard()?;
        self.aegis()?;
        self.allies()?;
        self.vaal_arctic_armour()?;
        self.total_pools()
    }

    /// `output.X or 0`
    pub(super) fn num_or_0(&self, field: Field) -> Step<f64> {
        self.out(field)?.or(Value::ZERO).num()
    }
    /// `modDB:Max(nil, name) or 0`
    fn highest(&self, name: Name) -> Step<f64> {
        let value = self.calc.max(self.actor.mod_db, None, &[name])?;
        value.or(Value::ZERO).num()
    }
    /// `modDB:Override(nil, name)`
    fn override_(&self, name: Name) -> Step<Value> {
        self.calc.override_(self.actor.mod_db, None, &[name])
    }

    fn stun(&mut self) -> Step {
        let data = self.data;
        let base = if self.flag(&[name::STUN_THRESHOLD_FROM_ENERGY_SHIELD])? {
            let mult = self.sum(BASE, &[name::STUN_THRESHOLD_ENERGY_SHIELD_PERCENT])?;
            self.num(field::ENERGY_SHIELD)? * mult / 100.0
        } else if self.flag(&[name::STUN_THRESHOLD_FROM_MANA])? {
            let mult = self.sum(BASE, &[name::STUN_THRESHOLD_MANA_PERCENT])?;
            self.num(field::MANA)? * mult / 100.0
        } else if self.out(field::CHAOS_INOCULATION)?.truthy() {
            self.num(field::LIFE_BEFORE_CHAOS_INOCULATION)?
        } else {
            self.num(field::LIFE)?
        };
        let pool = if self.flag(&[name::INDOMITABLE_WILL])? {
            self.num(field::MANA)?
        } else {
            self.num(field::ENERGY_SHIELD)?
        };
        let percent = self.sum(BASE, &[name::STUN_THRESHOLD_ADDED_FROM_ENERGY_SHIELD])?;
        let added = (pool * percent / 100.0).floor();
        let threshold = [name::STUN_THRESHOLD];
        let inc = 1.0 + self.sum(INC, &threshold)? / 100.0;
        let more = self.more(&threshold)?;
        let threshold = (base + self.sum(BASE, &threshold)? + added) * inc * more;
        self.set(field::STUN_THRESHOLD, threshold)?;

        let mut not_avoid = if self.flag(&[name::STUN_IMMUNE])? {
            0.0
        } else {
            100.0 - min(self.sum(BASE, &[name::AVOID_STUN])?, 100.0)
        };
        let total_taken_hit = self.num(field::TOTAL_TAKEN_HIT)?;
        if self.num(field::ENERGY_SHIELD)? > total_taken_hit {
            let protects_mana = [name::ENERGY_SHIELD_PROTECTS_MANA];
            // The player's store, also for a minion
            let env_db = self.actor.env_db;
            if !self.calc.flag(env_db, None, &protects_mana)?.truthy() {
                not_avoid *= 0.5;
            }
        }
        let avoid = 100.0 - not_avoid;
        self.set(field::STUN_AVOID_CHANCE, avoid)?;
        if avoid >= 100.0 {
            self.set(field::STUN_DURATION, 0.0)?;
            self.set(field::BLOCK_DURATION, 0.0)?;
        } else {
            let duration = 1.0 + self.sum(INC, &[name::STUN_DURATION])? / 100.0;
            let base = if self.actor.is_minion {
                let base = Value::Num(data.minion_base_stun_duration);
                self.override_(name::STUN_DURATION)?.or(base).num()?
            } else {
                data.stun_base_duration
            };
            let recovery = 1.0 + self.sum(INC, &[name::STUN_RECOVERY])? / 100.0;
            let block_recovery =
                1.0 + self.sum(INC, &[name::STUN_RECOVERY, name::BLOCK_RECOVERY])? / 100.0;
            let ticks = |recovery: f64| {
                (base * duration / recovery * data.server_tick_rate).ceil() / data.server_tick_rate
            };
            self.set(field::STUN_DURATION, ticks(recovery))?;
            self.set(field::BLOCK_DURATION, ticks(block_recovery))?;
        }
        let avoid_interrupt = min(self.sum(BASE, &[name::AVOID_INTERRUPT_STUN])?, 100.0);
        self.set(field::INTERRUPT_STUN_AVOID_CHANCE, avoid_interrupt)?;
        let physical = self.num(field::TAKEN_HIT[Damage::Physical])?;
        let mut enemy_damage = total_taken_hit + physical * 0.25;
        // Upstream tests `~= "Average"`, then `~= "Melee"`, which is always true
        // there. So Average has no melee part, and Spell has one.
        enemy_damage = if self.category != Category::Average {
            enemy_damage * data.physical_stun_mult * (1.0 + data.melee_stun_mult * 3.0) / 4.0
        } else {
            enemy_damage * data.physical_stun_mult
        };
        let chance = min(data.stun_base_mult * enemy_damage / threshold, 100.0);
        let chance = if chance >= data.min_stun_chance_needed {
            chance
        } else {
            0.0
        };
        self.set(field::SELF_STUN_CHANCE, chance * not_avoid / 100.0)
    }

    fn life_recoverable(&mut self) -> Step {
        let unreserved = self.out(field::LIFE_UNRESERVED)?;
        self.set(field::LIFE_RECOVERABLE, unreserved)?;
        if self.env.condition_low_life.0.truthy() {
            let threshold = Value::Num(self.data.low_pool_threshold);
            let percentage = self.out(field::LOW_LIFE_PERCENTAGE)?.or(threshold).num()?;
            let unreserved = unreserved.num()?;
            let recoverable = min(self.num(field::LIFE)? * percentage / 100.0, unreserved);
            self.set(field::LIFE_RECOVERABLE, recoverable)?;
            if recoverable < unreserved {
                self.set(field::CAPPING_LIFE, true)?;
            }
        }
        // Dissolution of the flesh life pool change
        if self.flag(&[name::DAMAGE_INSTEAD_RESERVES_LIFE])? {
            let cancellable = self.num(field::LIFE_CANCELLABLE_RESERVATION)?;
            let recoverable = cancellable / 100.0 * self.num(field::LIFE)?;
            self.set(field::LIFE_RECOVERABLE, recoverable)?;
        }
        let recoverable = max(self.num(field::LIFE_RECOVERABLE)?, 1.0);
        self.set(field::LIFE_RECOVERABLE, recoverable)
    }

    /// Prevented life loss taken over 4 seconds (and Petrified Blood)
    fn prevented_life_loss(&mut self) -> Step {
        let recoverable = self.num(field::LIFE_RECOVERABLE)?;
        let prevented = min(self.sum(BASE, &[name::LIFE_LOSS_PREVENTED])?, 100.0);
        self.set(field::PREVENTED_LIFE_LOSS, prevented)?;
        let initial_below_half = self.sum(BASE, &[name::LIFE_LOSS_BELOW_HALF_PREVENTED])?;
        let below_half = (1.0 - prevented / 100.0) * initial_below_half;
        self.set(field::PREVENTED_LIFE_LOSS_BELOW_HALF, below_half)?;
        let life = self.num(field::LIFE)?;
        let total = if self.env.condition_low_life.0.truthy() {
            prevented + below_half
        } else {
            // portion of life that is lowlife
            prevented + below_half * min(life * 0.5 / recoverable, 1.0)
        };
        self.set(field::PREVENTED_LIFE_LOSS_TOTAL, total)?;
        let pool = life_hit_pool(recoverable, life, prevented, initial_below_half);
        self.set(field::LIFE_HIT_POOL, pool)
    }

    fn energy_shield_bypass(&mut self) -> Step {
        self.set(field::ANY_BYPASS, false)?;
        let mut minimum = 100.0;
        self.set(field::MINIMUM_BYPASS, minimum)?;
        for damage in Damage::ALL {
            let bypass = field::ENERGY_SHIELD_BYPASS[damage];
            let mut value = 100.0;
            if self.flag(&[name::UNBLOCKED_DAMAGE_DOES_BYPASS_ES])? {
                self.set(bypass, value)?;
                self.set(field::ANY_BYPASS, true)?;
            } else {
                let name = name::ENERGY_SHIELD_BYPASS[damage];
                let own = self.override_(name)?;
                value = if own.truthy() {
                    own.num()?
                } else {
                    self.sum(BASE, &[name])?
                };
                self.set(bypass, value)?;
                if value != 0.0 {
                    self.set(field::ANY_BYPASS, true)?;
                }
            }
            value = max(min(value, 100.0), 0.0);
            self.set(bypass, value)?;
            minimum = min(minimum, value);
            self.set(field::MINIMUM_BYPASS, minimum)?;
        }
        Ok(())
    }

    fn mind_over_matter(&mut self) -> Step {
        self.set(field::EHP_SECTION_ANY_SPECIFIC_TYPES, false)?;
        self.set(field::ONLY_SHARED_MIND_OVER_MATTER, false)?;
        self.set(field::ANY_SPECIFIC_MIND_OVER_MATTER, false)?;
        let shared = self.sum(BASE, &[name::DAMAGE_TAKEN_FROM_MANA_BEFORE_LIFE])?;
        let shared = min(shared, 100.0);
        self.set(field::SHARED_MIND_OVER_MATTER, shared)?;
        let minimum_bypass = self.num(field::MINIMUM_BYPASS)?;
        let (shared_life, shared_hit_pool);
        if shared > 0.0 {
            self.set(field::ONLY_SHARED_MIND_OVER_MATTER, true)?;
            let mana = max(self.num_or_0(field::MANA_UNRESERVED)?, 0.0);
            let bypass = minimum_bypass / 100.0;
            let protects_mana = self.flag(&[name::ENERGY_SHIELD_PROTECTS_MANA])?;
            let protection = if !protects_mana || bypass >= 1.0 {
                ManaProtection::None
            } else if bypass > 0.0 {
                let cap = self.num(field::ENERGY_SHIELD_RECOVERY_CAP)?;
                ManaProtection::Part(min(mana / bypass - mana, cap), bypass)
            } else {
                ManaProtection::All
            };
            (shared_life, shared_hit_pool) = self.life_with_mana(mana, protection, shared)?;
        } else {
            shared_life = self.num(field::LIFE_RECOVERABLE)?;
            shared_hit_pool = self.num(field::LIFE_HIT_POOL)?;
        }
        self.set(field::SHARED_MANA_EFFECTIVE_LIFE, shared_life)?;
        self.set(field::SHARED_MOM_HIT_POOL, shared_hit_pool)?;
        for damage in Damage::ALL {
            let own = self.sum(BASE, &[name::DAMAGE_TAKEN_FROM_MANA_BEFORE_LIFE_OF[damage]])?;
            let own = min(own, 100.0 - shared);
            self.set(field::MIND_OVER_MATTER[damage], own)?;
            let bypass = self.num(field::ENERGY_SHIELD_BYPASS[damage])?;
            let (mut life, mut hit_pool) = (shared_life, shared_hit_pool);
            if own > 0.0 || (bypass > minimum_bypass && shared > 0.0) {
                self.set(field::EHP_SECTION_ANY_SPECIFIC_TYPES, true)?;
                self.set(field::ANY_SPECIFIC_MIND_OVER_MATTER, true)?;
                self.set(field::ONLY_SHARED_MIND_OVER_MATTER, false)?;
                let mana = max(self.num_or_0(field::MANA_UNRESERVED)?, 0.0);
                let protects_mana = self.flag(&[name::ENERGY_SHIELD_PROTECTS_MANA])?;
                let protection = if !protects_mana || bypass >= 100.0 {
                    ManaProtection::None
                } else if bypass > 0.0 {
                    let cap = self.num(field::ENERGY_SHIELD_RECOVERY_CAP)?;
                    let bypass = bypass / 100.0;
                    ManaProtection::Part(cap / (1.0 - bypass) * bypass, bypass)
                } else {
                    ManaProtection::All
                };
                (life, hit_pool) = self.life_with_mana(mana, protection, own + shared)?;
            }
            self.set(field::MANA_EFFECTIVE_LIFE[damage], life)?;
            self.set(field::MOM_HIT_POOL[damage], hit_pool)?;
        }
        Ok(())
    }

    /// ManaEffectiveLife and MoMHitPool, if mana takes `percent` of the damage
    fn life_with_mana(
        &self,
        mana: f64,
        protection: ManaProtection,
        percent: f64,
    ) -> Step<(f64, f64)> {
        let life = self.num(field::LIFE_RECOVERABLE)?;
        let hit_pool = self.num(field::LIFE_HIT_POOL)?;
        let (mut source, mut source_hit) = (mana, mana);
        match protection {
            ManaProtection::None => {}
            ManaProtection::All => {
                source += self.num(field::ENERGY_SHIELD_RECOVERY_CAP)?;
                source_hit = source;
            }
            ManaProtection::Part(protected, bypass) => {
                let with =
                    |life: f64| max(mana - protected, -life) + min(mana + life, protected) / bypass;
                (source, source_hit) = (with(life), with(hit_pool));
            }
        }
        if percent >= 100.0 {
            return Ok((life + source, hit_pool + source_hit));
        }
        let share = percent / 100.0;
        let protected = |source: f64| source / share * (1.0 - share);
        Ok((
            behind(life, protected(source), 1.0 - share),
            behind(hit_pool, protected(source_hit), 1.0 - share),
        ))
    }

    fn guard(&mut self) -> Step {
        self.set(field::ANY_GUARD, false)?;
        let rate = min(self.sum(BASE, &[name::GUARD_ABSORB_RATE])?, 100.0);
        self.set(field::SHARED_GUARD_ABSORB_RATE, rate)?;
        if rate > 0.0 {
            self.set(field::ONLY_SHARED_GUARD, true)?;
            let limit = self.highest(name::GUARD_ABSORB_LIMIT)?;
            let maximum = if self.flag(&[name::GUARD_MAXIMUM_BASED_ON_ENERGY_SHIELD])? {
                self.out(field::ENERGY_SHIELD)?.or(self.out(field::LIFE)?)
            } else {
                self.out(field::LIFE)?
            };
            let absorb = min(limit, 2.0 * maximum.num()?);
            self.set(field::SHARED_GUARD_ABSORB, absorb)?;
        }
        for damage in Damage::ALL {
            let rate = self.sum(BASE, &[name::GUARD_ABSORB_RATE_OF[damage]])?;
            let rate = min(rate, 100.0);
            self.set(field::GUARD_ABSORB_RATE[damage], rate)?;
            if rate > 0.0 {
                self.set(field::EHP_SECTION_ANY_SPECIFIC_TYPES, true)?;
                self.set(field::ANY_GUARD, true)?;
                self.set(field::ONLY_SHARED_GUARD, false)?;
                let limit = name::GUARD_ABSORB_LIMIT_OF[damage];
                let absorb = tools::val(&self.calc, self.actor.mod_db, limit, None)?;
                self.set(field::GUARD_ABSORB[damage], absorb)?;
            }
        }
        Ok(())
    }

    fn aegis(&mut self) -> Step {
        self.set(field::ANY_AEGIS, false)?;
        let shared = self.highest(name::AEGIS_VALUE)?;
        self.set(field::SHARED_AEGIS, shared)?;
        let shared_elemental = self.highest(name::ELEMENTAL_AEGIS_VALUE)?;
        self.set(field::SHARED_ELEMENTAL_AEGIS, shared_elemental)?;
        if shared > 0.0 {
            self.set(field::ANY_AEGIS, true)?;
        }
        if shared_elemental > 0.0 {
            self.set(field::EHP_SECTION_ANY_SPECIFIC_TYPES, true)?;
            self.set(field::ANY_AEGIS, true)?;
        }
        for damage in Damage::ALL {
            let mut value = self.highest(name::AEGIS_VALUE_OF[damage])?;
            if value > 0.0 {
                self.set(field::EHP_SECTION_ANY_SPECIFIC_TYPES, true)?;
                self.set(field::ANY_AEGIS, true)?;
            } else {
                value = 0.0;
            }
            self.set(field::AEGIS[damage], value)?;
            if elemental(damage) {
                self.set(field::AEGIS_DISPLAY[damage], value + shared_elemental)?;
            }
        }
        Ok(())
    }

    /// "taken from allies before you, eg. frost shield"
    fn allies(&mut self) -> Step {
        let life = self.sum(BASE, &[name::FROST_GLOBE_HEALTH])?;
        self.set(field::FROST_SHIELD_LIFE, life)?;
        let mitigation = self.sum(BASE, &[name::FROST_GLOBE_DAMAGE_MITIGATION])?;
        self.set(field::FROST_SHIELD_DAMAGE_MITIGATION, mitigation)?;

        // from spectres
        let mitigation = self.sum(BASE, &[name::TAKEN_FROM_SPECTRES_BEFORE_YOU])?;
        self.set(field::SPECTRE_ALLY_DAMAGE_MITIGATION, mitigation)?;
        if mitigation != 0.0 {
            let mut life = self.override_(name::TOTAL_SPECTRE_LIFE)?;
            if !life.truthy() {
                life = self.sum(BASE, &[name::TOTAL_SPECTRE_LIFE])?.into();
            }
            self.set(field::TOTAL_SPECTRE_LIFE, life)?;
        }

        // from totems
        let totems = self.sum(BASE, &[name::TAKEN_FROM_TOTEMS_BEFORE_YOU])?;
        self.set(field::TOTEM_ALLY_DAMAGE_MITIGATION, totems)?;
        if totems != 0.0 {
            let life = self.sum(BASE, &[name::TOTAL_TOTEM_LIFE])?;
            self.set(field::TOTAL_TOTEM_LIFE, life)?;
        }

        // from VaalRejuveTotem
        let vaal = [name::TAKEN_FROM_VAAL_REJUVENATION_TOTEMS_BEFORE_YOU];
        let vaal = self.sum(BASE, &vaal)? + totems;
        self.set(field::VAAL_REJUVENATION_TOTEM_ALLY_DAMAGE_MITIGATION, vaal)?;
        if vaal != totems {
            let life = self.sum(BASE, &[name::TOTAL_VAAL_REJUVENATION_TOTEM_LIFE])?;
            self.set(field::TOTAL_VAAL_REJUVENATION_TOTEM_LIFE, life)?;
        }

        // from Sentinel of Radiance
        let mitigation = self.sum(BASE, &[name::TAKEN_FROM_RADIANCE_SENTINEL_BEFORE_YOU])?;
        self.set(field::RADIANCE_SENTINEL_ALLY_DAMAGE_MITIGATION, mitigation)?;
        if mitigation != 0.0 {
            let life = self.sum(BASE, &[name::TOTAL_RADIANCE_SENTINEL_LIFE])?;
            self.set(field::TOTAL_RADIANCE_SENTINEL_LIFE, life)?;
        }

        self.companions()?;

        // from Allied Energy Shield
        let mut mitigation = self.sum(BASE, &[name::TAKEN_FROM_PARENT_ES_BEFORE_YOU])?;
        self.set(field::SOUL_LINK_MITIGATION, mitigation)?;
        let mut from = self.actor.parent;
        if mitigation == 0.0 {
            mitigation = self.sum(BASE, &[name::TAKEN_FROM_PARTY_MEMBER_ES_BEFORE_YOU])?;
            self.set(field::SOUL_LINK_MITIGATION, mitigation)?;
            from = self.actor.party_members;
        }
        if mitigation != 0.0 {
            let from = from.ok_or(Refuse::Raises("energy shield of a missing actor"))?;
            let shield = self.calc.out(from, field::ENERGY_SHIELD_RECOVERY_CAP)?;
            self.set(field::ALLIED_ENERGY_SHIELD, shield.or(Value::ZERO))?;
        }
        Ok(())
    }

    fn companions(&mut self) -> Step {
        let mitigation = self.sum(BASE, &[name::TAKEN_FROM_COMPANION_BEFORE_YOU])?;
        let from_deflected = [name::TAKEN_FROM_COMPANION_BEFORE_YOU_FROM_DEFLECTED];
        let from_deflected = self.sum(BASE, &from_deflected)?;
        let mitigation =
            mitigation + from_deflected * self.num_or_0(field::DEFLECT_CHANCE)? / 100.0;
        self.set(field::COMPANION_ALLY_DAMAGE_MITIGATION, mitigation)?;
        if mitigation == 0.0 {
            return Ok(());
        }
        let life_override = self.override_(name::TOTAL_COMPANION_LIFE)?;
        if life_override.truthy() {
            return self.set(field::TOTAL_COMPANION_LIFE, life_override);
        }
        let mut life = self.sum(BASE, &[name::TOTAL_COMPANION_LIFE])?;
        if let Some(companions) = self.actor.companions {
            // Life contribution is weighted according to how much of redirection
            // stat actually applies to each companion
            let (mut supported, mut global_weight) = (0.0, 1.0);
            for companion in companions {
                if let Some(redirect) = companion.loyalty_redirect {
                    supported += companion.life;
                    global_weight = 1.0 - redirect / mitigation;
                }
            }
            life = supported + (life - supported) * global_weight;
        }
        self.set(field::TOTAL_COMPANION_LIFE, life)
    }

    fn vaal_arctic_armour(&mut self) -> Step {
        let hits = self.sum(BASE, &[name::VAAL_ARCTIC_ARMOUR_MAX_HITS])?;
        self.set(field::VAAL_ARCTIC_ARMOUR_LIFE, hits)?;
        let mitigation = self.vaal_arctic_armour_mitigation()?;
        self.set(field::VAAL_ARCTIC_ARMOUR_MITIGATION, mitigation)
    }
    pub(super) fn vaal_arctic_armour_mitigation(&self) -> Step<f64> {
        let more = self.sum(MORE, &[name::VAAL_ARCTIC_ARMOUR_MITIGATION])?;
        Ok(min(-more / 100.0, 1.0))
    }

    /// `modDB:Sum("BASE", nil, "WardBypass") == 0`
    pub(super) fn ward_applies(&self) -> Step<bool> {
        Ok(self.sum(BASE, &[name::WARD_BYPASS])? == 0.0)
    }

    fn total_pools(&mut self) -> Step {
        let ward = if self.ward_applies()? {
            self.num_or_0(field::WARD)?
        } else {
            0.0
        };
        for damage in Damage::ALL {
            let total = [field::TOTAL_POOL[damage], field::TOTAL_HIT_POOL[damage]];
            let mut pools = [
                self.num(field::MANA_EFFECTIVE_LIFE[damage])?,
                self.num(field::MOM_HIT_POOL[damage])?,
            ];
            let set = |this: &mut Self, pools: [f64; 2]| -> Step {
                this.set(total[0], pools[0])?;
                this.set(total[1], pools[1])
            };
            set(self, pools)?;
            let bypass = self.num(field::ENERGY_SHIELD_BYPASS[damage])? / 100.0;
            let doubled =
                damage == Damage::Chaos && !self.flag(&[name::CHAOS_NOT_DOUBLE_ES_DAMAGE])?;
            let es_multiplier = if doubled { 2.0 } else { 1.0 };
            if self.flag(&[name::ETERNAL_LIFE])? {
                let shield = self.num(field::ENERGY_SHIELD_RECOVERY_CAP)?;
                pools = pools.map(|pool| pool + shield / (1.0 - bypass) / es_multiplier);
            } else if bypass < 1.0 {
                let shield = self.num(field::ENERGY_SHIELD_RECOVERY_CAP)?;
                if bypass > 0.0 {
                    let protected = shield / (1.0 - bypass) * bypass / es_multiplier;
                    pools = pools.map(|pool| behind(pool, protected, bypass));
                } else {
                    pools = pools.map(|pool| pool + shield / es_multiplier);
                }
            }
            pools[0] += ward;
            set(self, pools)?;
        }
        Ok(())
    }
}
