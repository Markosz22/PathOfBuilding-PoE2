//! doActorCharges, CalcPerform 1098-1252 at the pin, for env.player and env.enemy.
use super::*;

impl Own<'_, '_> {
    /// `modDB:Override(nil, name) or output.field`
    fn override_or(&self, name: Name, field: Field) -> Step<Value> {
        Ok(self.fixed(name)?.or(self.calc.out(self.output, field)?))
    }
    /// `m_max(modDB:Sum("BASE", nil, name), 0)`
    fn count(&mut self, field: Field, name: Name) -> Step {
        let value = max(self.base(&[name])?, 0.0);
        self.set(field, value)
    }
    fn duration(&mut self, field: Field, name: Name) -> Step {
        let base = self.base(&[n::CHARGE_DURATION])?;
        let value = (base * self.mod_(&[name, n::CHARGE_DURATION])?).floor();
        self.set(field, value)
    }
    /// The modifier that gives one maximum the value of another, with the source
    /// of the flag that asks for it
    fn linked(&mut self, link: Name, name: Name, from: Field) -> Step {
        if !self.flag(link)? {
            return Ok(());
        }
        let view = self.calc.view();
        let first = view.rows(self.db.0, self.calc.binding.name(link)).first();
        let &first = first.ok_or(Refuse::Raises("modDB.mods without the flag"))?;
        let source = view.row(first).source.as_ref();
        let source = source.ok_or(Refuse::Raises("flag without a source"))?;
        let prefix = source.prefix(&view.text(source.full).bytes);
        let prefix = prefix.ok_or(Refuse::Unsupported("source without a prefix"))?;
        let prefix = prefix.to_vec();
        let source = Value::Str(self.calc.intern(&prefix));
        let cfg = self.calc.over.cfgs.add(store::Cfg {
            source,
            ..store::Cfg::default()
        });
        if !self.calc.has_mod(self.db, OVERRIDE, Some(cfg), &[name])? {
            let most = self.calc.out(self.output, from)?;
            self.add(Mod::new(name, OVERRIDE, most, From::Row(first)))?;
        }
        Ok(())
    }
    /// `m_max(modDB:Flag(nil, link) and value or 0, 0)`
    fn counterpart(&mut self, field: Field, link: Name, from: Field) -> Step {
        let value = if self.flag(link)? {
            max(self.out(from)?, 0.0)
        } else {
            0.0
        };
        self.set(field, value)
    }
    /// The same for a minimum, which a flag can raise to the maximum
    fn least(&mut self, field: Field, link: Name, raised: Name, from: [Field; 2]) -> Step {
        let value = if self.flag(link)? {
            let from = from[usize::from(self.flag(raised)?)];
            max(self.out(from)?, 0.0)
        } else {
            0.0
        };
        self.set(field, value)
    }
    /// The charges themselves, or those that they turn into
    fn convert(&mut self, link: Name, own: [Field; 3], other: [Field; 3]) -> Step {
        let [field, least, most] = if self.flag(link)? { other } else { own };
        let value = max(self.out(own[0])?, min(self.out(most)?, self.out(least)?));
        self.set(field, value)?;
        if field != own[0] {
            self.set(own[0], 0.0)?;
        }
        Ok(())
    }
}

pub(super) fn do_actor_charges(own: &mut Own, env: &Inputs, side: usize) -> Step {
    // Calculate current and maximum charges
    own.count(f::POWER_CHARGES_MIN, n::POWER_CHARGES_MIN)?;
    let mut most = own.fixed(n::POWER_CHARGES_MAX)?;
    if !most.truthy() {
        most = max(own.base(&[n::POWER_CHARGES_MAX])?, 0.0).into();
    }
    own.set(f::POWER_CHARGES_MAX, most)?;
    own.duration(f::POWER_CHARGES_DURATION, n::POWER_CHARGES_DURATION)?;
    let power = n::MAXIMUM_FRENZY_CHARGES_IS_MAXIMUM_POWER_CHARGES;
    own.linked(power, n::FRENZY_CHARGES_MAX, f::POWER_CHARGES_MAX)?;
    own.count(f::FRENZY_CHARGES_MIN, n::FRENZY_CHARGES_MIN)?;
    let mut most = own.fixed(n::FRENZY_CHARGES_MAX)?;
    if !most.truthy() {
        most = max(
            if own.flag(power)? {
                own.out(f::POWER_CHARGES_MAX)?
            } else {
                own.base(&[n::FRENZY_CHARGES_MAX])?
            },
            0.0,
        )
        .into();
    }
    own.set(f::FRENZY_CHARGES_MAX, most)?;
    own.duration(f::FRENZY_CHARGES_DURATION, n::FRENZY_CHARGES_DURATION)?;
    let frenzy = n::MAXIMUM_ENDURANCE_CHARGES_IS_MAXIMUM_FRENZY_CHARGES;
    own.linked(frenzy, n::ENDURANCE_CHARGES_MAX, f::FRENZY_CHARGES_MAX)?;
    own.count(f::ENDURANCE_CHARGES_MIN, n::ENDURANCE_CHARGES_MIN)?;
    let most = own.fixed(n::ENDURANCE_CHARGES_MAX)?;
    let most = most.or(env.party_endurance);
    let most = if most.truthy() {
        most.num()?
    } else if own.flag(frenzy)? {
        own.out(f::FRENZY_CHARGES_MAX)?
    } else {
        own.base(&[n::ENDURANCE_CHARGES_MAX])?
    };
    own.set(f::ENDURANCE_CHARGES_MAX, max(most, 0.0))?;
    own.duration(f::ENDURANCE_CHARGES_DURATION, n::ENDURANCE_CHARGES_DURATION)?;
    own.count(f::SIPHONING_CHARGES_MAX, n::SIPHONING_CHARGES_MAX)?;
    own.count(f::CHALLENGER_CHARGES_MAX, n::CHALLENGER_CHARGES_MAX)?;
    own.count(f::BLITZ_CHARGES_MAX, n::BLITZ_CHARGES_MAX)?;
    own.count(f::INSPIRATION_CHARGES_MAX, n::INSPIRATION_CHARGES_MAX)?;
    own.count(f::CRAB_BARRIERS_MAX, n::CRAB_BARRIERS_MAX)?;
    own.least(
        f::BRUTAL_CHARGES_MIN,
        n::MINIMUM_ENDURANCE_CHARGES_EQUALS_MINIMUM_BRUTAL_CHARGES,
        n::MINIMUM_ENDURANCE_CHARGES_IS_MAXIMUM_ENDURANCE_CHARGES,
        [f::ENDURANCE_CHARGES_MIN, f::ENDURANCE_CHARGES_MAX],
    )?;
    let link = n::MAXIMUM_ENDURANCE_CHARGES_EQUALS_MAXIMUM_BRUTAL_CHARGES;
    own.counterpart(f::BRUTAL_CHARGES_MAX, link, f::ENDURANCE_CHARGES_MAX)?;
    own.least(
        f::ABSORPTION_CHARGES_MIN,
        n::MINIMUM_POWER_CHARGES_EQUALS_MINIMUM_ABSORPTION_CHARGES,
        n::MINIMUM_POWER_CHARGES_IS_MAXIMUM_POWER_CHARGES,
        [f::POWER_CHARGES_MIN, f::POWER_CHARGES_MAX],
    )?;
    let link = n::MAXIMUM_POWER_CHARGES_EQUALS_MAXIMUM_ABSORPTION_CHARGES;
    own.counterpart(f::ABSORPTION_CHARGES_MAX, link, f::POWER_CHARGES_MAX)?;
    own.least(
        f::AFFLICTION_CHARGES_MIN,
        n::MINIMUM_FRENZY_CHARGES_EQUALS_MINIMUM_AFFLICTION_CHARGES,
        n::MINIMUM_FRENZY_CHARGES_IS_MAXIMUM_FRENZY_CHARGES,
        [f::FRENZY_CHARGES_MIN, f::FRENZY_CHARGES_MAX],
    )?;
    let link = n::MAXIMUM_FRENZY_CHARGES_EQUALS_MAXIMUM_AFFLICTION_CHARGES;
    own.counterpart(f::AFFLICTION_CHARGES_MAX, link, f::FRENZY_CHARGES_MAX)?;
    own.count(f::BLOOD_CHARGES_MAX, n::BLOOD_CHARGES_MAX)?;
    own.count(f::SPIRIT_CHARGES_MAX, n::SPIRIT_CHARGES_MAX)?;

    // Initialize Charges
    for field in [
        f::POWER_CHARGES,
        f::FRENZY_CHARGES,
        f::ENDURANCE_CHARGES,
        f::SIPHONING_CHARGES,
        f::CHALLENGER_CHARGES,
        f::BLITZ_CHARGES,
        f::INSPIRATION_CHARGES,
        f::GHOST_SHROUDS,
        f::BRUTAL_CHARGES,
        f::ABSORPTION_CHARGES,
        f::AFFLICTION_CHARGES,
        f::BLOOD_CHARGES,
        f::SPIRIT_CHARGES,
    ] {
        own.set(field, 0.0)?;
    }

    // Conditionally over-write Charge values
    for (link, least, most) in [
        (
            n::MINIMUM_FRENZY_CHARGES_IS_MAXIMUM_FRENZY_CHARGES,
            f::FRENZY_CHARGES_MIN,
            f::FRENZY_CHARGES_MAX,
        ),
        (
            n::MINIMUM_ENDURANCE_CHARGES_IS_MAXIMUM_ENDURANCE_CHARGES,
            f::ENDURANCE_CHARGES_MIN,
            f::ENDURANCE_CHARGES_MAX,
        ),
        (
            n::MINIMUM_POWER_CHARGES_IS_MAXIMUM_POWER_CHARGES,
            f::POWER_CHARGES_MIN,
            f::POWER_CHARGES_MAX,
        ),
    ] {
        if own.flag(link)? {
            let most = own.calc.out(own.output, most)?;
            own.set(least, most)?;
        }
    }
    if own.flag(n::CONDITION_USE_POWER_CHARGES)? {
        let value = own.override_or(n::POWER_CHARGES, f::POWER_CHARGES_MAX)?;
        own.set(f::POWER_CHARGES, value)?;
    }
    own.convert(
        n::POWER_CHARGES_CONVERT_TO_ABSORPTION_CHARGES,
        [f::POWER_CHARGES, f::POWER_CHARGES_MIN, f::POWER_CHARGES_MAX],
        [
            f::ABSORPTION_CHARGES,
            f::ABSORPTION_CHARGES_MIN,
            f::ABSORPTION_CHARGES_MAX,
        ],
    )?;
    let removable = max(
        own.out(f::POWER_CHARGES)? - own.out(f::POWER_CHARGES_MIN)?,
        0.0,
    );
    let extra = if removable > 0.0 {
        if side != 0 {
            return Err(Refuse::Raises("actor.mainSkill is nil"));
        }
        let cfg = Some(env.skills.main().cfg);
        let name = n::MULTIPLIER_EXTRA_CONSUMABLE_POWER_CHARGES;
        own.calc.sum(own.db, BASE, cfg, &[name])?
    } else {
        0.0
    };
    own.set(f::REMOVABLE_POWER_CHARGES, removable + extra)?;
    if own.flag(n::CONDITION_USE_FRENZY_CHARGES)? {
        let value = own.override_or(n::FRENZY_CHARGES, f::FRENZY_CHARGES_MAX)?;
        own.set(f::FRENZY_CHARGES, value)?;
    }
    own.convert(
        n::FRENZY_CHARGES_CONVERT_TO_AFFLICTION_CHARGES,
        [
            f::FRENZY_CHARGES,
            f::FRENZY_CHARGES_MIN,
            f::FRENZY_CHARGES_MAX,
        ],
        [
            f::AFFLICTION_CHARGES,
            f::AFFLICTION_CHARGES_MIN,
            f::AFFLICTION_CHARGES_MAX,
        ],
    )?;
    let removable = own.out(f::FRENZY_CHARGES)? - own.out(f::FRENZY_CHARGES_MIN)?;
    own.set(f::REMOVABLE_FRENZY_CHARGES, max(removable, 0.0))?;
    if own.flag(n::CONDITION_USE_ENDURANCE_CHARGES)? {
        let value = own.override_or(n::ENDURANCE_CHARGES, f::ENDURANCE_CHARGES_MAX)?;
        own.set(f::ENDURANCE_CHARGES, value)?;
    }
    own.convert(
        n::ENDURANCE_CHARGES_CONVERT_TO_BRUTAL_CHARGES,
        [
            f::ENDURANCE_CHARGES,
            f::ENDURANCE_CHARGES_MIN,
            f::ENDURANCE_CHARGES_MAX,
        ],
        [
            f::BRUTAL_CHARGES,
            f::BRUTAL_CHARGES_MIN,
            f::BRUTAL_CHARGES_MAX,
        ],
    )?;
    let removable = own.out(f::ENDURANCE_CHARGES)? - own.out(f::ENDURANCE_CHARGES_MIN)?;
    own.set(f::REMOVABLE_ENDURANCE_CHARGES, max(removable, 0.0))?;
    if own.flag(n::USE_SIPHONING_CHARGES)? {
        let value = own.override_or(n::SIPHONING_CHARGES, f::SIPHONING_CHARGES_MAX)?;
        own.set(f::SIPHONING_CHARGES, value)?;
    }
    if own.flag(n::USE_CHALLENGER_CHARGES)? {
        let value = own.override_or(n::CHALLENGER_CHARGES, f::CHALLENGER_CHARGES_MAX)?;
        own.set(f::CHALLENGER_CHARGES, value)?;
    }
    if own.flag(n::USE_BLITZ_CHARGES)? {
        let value = own.override_or(n::BLITZ_CHARGES, f::BLITZ_CHARGES_MAX)?;
        own.set(f::BLITZ_CHARGES, value)?;
    }
    if side == 0 {
        let value = own.override_or(n::INSPIRATION_CHARGES, f::INSPIRATION_CHARGES_MAX)?;
        own.set(f::INSPIRATION_CHARGES, value)?;
    }
    if own.flag(n::USE_GHOST_SHROUDS)? {
        let value = own.fixed(n::GHOST_SHROUDS)?.or(3.0.into());
        own.set(f::GHOST_SHROUDS, value)?;
    }
    let value = own.override_or(n::BLOOD_CHARGES, f::BLOOD_CHARGES_MAX)?;
    let value = min(value.num()?, own.out(f::BLOOD_CHARGES_MAX)?);
    own.set(f::BLOOD_CHARGES, value)?;
    let value = or_zero(own.fixed(n::SPIRIT_CHARGES)?)?;
    let value = min(value, own.out(f::SPIRIT_CHARGES_MAX)?);
    own.set(f::SPIRIT_CHARGES, value)?;

    let value = own.override_or(n::CRAB_BARRIERS, f::CRAB_BARRIERS_MAX)?;
    let value = min(value.num()?, own.out(f::CRAB_BARRIERS_MAX)?);
    own.set(f::CRAB_BARRIERS, value)?;
    for (link, field, most) in [
        (
            n::HAVE_MAXIMUM_POWER_CHARGES,
            f::POWER_CHARGES,
            f::POWER_CHARGES_MAX,
        ),
        (
            n::HAVE_MAXIMUM_FRENZY_CHARGES,
            f::FRENZY_CHARGES,
            f::FRENZY_CHARGES_MAX,
        ),
        (
            n::HAVE_MAXIMUM_ENDURANCE_CHARGES,
            f::ENDURANCE_CHARGES,
            f::ENDURANCE_CHARGES_MAX,
        ),
    ] {
        if own.flag(link)? {
            let most = own.calc.out(own.output, most)?;
            own.set(field, most)?;
        }
    }
    let total =
        own.out(f::POWER_CHARGES)? + own.out(f::FRENZY_CHARGES)? + own.out(f::ENDURANCE_CHARGES)?;
    own.set(f::TOTAL_CHARGES, total)?;
    let total = own.out(f::REMOVABLE_ENDURANCE_CHARGES)?
        + own.out(f::REMOVABLE_FRENZY_CHARGES)?
        + own.out(f::REMOVABLE_POWER_CHARGES)?;
    own.set(f::REMOVABLE_TOTAL_CHARGES, total)?;
    for (multiplier, field) in [
        (m::POWER_CHARGE, f::POWER_CHARGES),
        (m::POWER_CHARGE_MAX, f::POWER_CHARGES_MAX),
        (m::REMOVABLE_POWER_CHARGE, f::REMOVABLE_POWER_CHARGES),
        (m::FRENZY_CHARGE, f::FRENZY_CHARGES),
        (m::REMOVABLE_FRENZY_CHARGE, f::REMOVABLE_FRENZY_CHARGES),
        (m::ENDURANCE_CHARGE, f::ENDURANCE_CHARGES),
        (
            m::REMOVABLE_ENDURANCE_CHARGE,
            f::REMOVABLE_ENDURANCE_CHARGES,
        ),
        (m::TOTAL_CHARGES, f::TOTAL_CHARGES),
        (m::REMOVABLE_TOTAL_CHARGES, f::REMOVABLE_TOTAL_CHARGES),
        (m::SIPHONING_CHARGE, f::SIPHONING_CHARGES),
        (m::CHALLENGER_CHARGE, f::CHALLENGER_CHARGES),
        (m::BLITZ_CHARGE, f::BLITZ_CHARGES),
        (m::INSPIRATION_CHARGE, f::INSPIRATION_CHARGES),
        (m::GHOST_SHROUD, f::GHOST_SHROUDS),
        (m::CRAB_BARRIER, f::CRAB_BARRIERS),
        (m::BRUTAL_CHARGE, f::BRUTAL_CHARGES),
        (m::ABSORPTION_CHARGE, f::ABSORPTION_CHARGES),
        (m::AFFLICTION_CHARGE, f::AFFLICTION_CHARGES),
        (m::BLOOD_CHARGE, f::BLOOD_CHARGES),
        (m::SPIRIT_CHARGE, f::SPIRIT_CHARGES),
    ] {
        let value = own.calc.out(own.output, field)?;
        own.calc.set_multiplier(own.db, multiplier, value)?;
    }
    Ok(())
}
