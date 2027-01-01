//! CalcPerform.lua#doActorMisc (CP 794-1093) for the player at CP 3560: the
//! Chill (CP 999-1013), Freeze (CP 1014-1017) and Rage (CP 1031-1051) blocks.
//! The other blocks read names that this step does not model, so a candidate
//! that changes one of those names is refused.

use super::inputs::{Buckets, Changed, Inputs, Kind, texts};
use crate::store::{max, min};

texts! {
    /// Modifier names that the blocks query on the player store, also through
    /// a Condition tag
    Name {
        Chill,
        Chilled = "Condition:Chilled",
        ChillVal,
        ChilledSelf = "Condition:ChilledSelf",
        EnemyChillMagnitude,
        SelfChillEffect,
        ChillMax,
        SelfChillEffectIsReversed,
        SlowEffectOnSelf,
        Freeze,
        Frozen = "Condition:Frozen",
        CanGainRage = "Condition:CanGainRage",
        RageRegen,
        MaximumRage,
        MinimumRage,
        RageStack = "Multiplier:RageStack",
        RageEffect,
        RageSpellDamage = "Condition:RageSpellDamage",
        InherentRageLossDelay,
        InherentRageLossIsPrevented,
        InherentRageLoss,
    }
}

texts! {
    /// Outputs that the Rage block writes
    Out {
        RageEffect,
        Rage,
        MaximumRage,
        InherentRageLossDelay,
        InherentRageLoss,
    }
}
pub(crate) const OUTPUTS: usize = Out::TEXTS.len();

texts! {
    /// Rows that the blocks append with NewMod, by source and bucket. A
    /// `Flag` row holds true.
    Row {
        ChillActionSpeed = "ActionSpeed",
        FreezeActionSpeed = "ActionSpeed",
        RageEffect = "Multiplier:RageEffect",
        Rage = "Multiplier:Rage",
        RageSpellDamage = "Damage",
        RageAttackDamage = "Damage",
        HaveMaximumRage = "Condition:HaveMaximumRage",
    }
}
pub(crate) const ROWS: usize = Row::TEXTS.len();

/// The blocks, each with the append sequence at its start
pub(crate) const BLOCKS: usize = 3;
pub(crate) const BLOCK: [usize; ROWS] = [0, 1, 2, 2, 2, 2, 2];

/// `data.nonDamagingAilment.Chill`
#[derive(Clone, Copy)]
pub(crate) struct Chill {
    pub(crate) default: f64,
    pub(crate) max: f64,
}

/// `data.gameConstants.BaseRageLossDelayMs` and `BaseRageLossPerMinute`
#[derive(Clone, Copy)]
pub(crate) struct RageLoss {
    pub(crate) delay_ms: f64,
    pub(crate) per_minute: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Misc {
    /// None: Lua leaves the output nil
    pub(crate) out: [Option<f64>; OUTPUTS],
    /// None: the row is not appended
    pub(crate) rows: [Option<f64>; ROWS],
    path: (u128, u32),
}

fn do_actor_misc(db: &mut Buckets, chill: Chill, rage_loss: RageLoss) -> Misc {
    use Kind::{Base, Inc};
    use Name as N;
    let mut out = [None; OUTPUTS];
    let mut rows = [None; ROWS];

    // Chill
    if db.flag(N::Chill as usize) {
        let value = db.override_(N::ChillVal as usize);
        let value = value.unwrap_or(chill.default);
        let chill_self = if db.flag(N::ChilledSelf as usize) {
            db.sum(Inc, &[N::EnemyChillMagnitude as usize]) / 100.0
        } else {
            0.0
        };
        let total = db.mod_(&[N::SelfChillEffect as usize]) + chill_self;
        let limit = db.override_(N::ChillMax as usize);
        let effect = min(
            max((value * total).floor(), 0.0),
            limit.unwrap_or(chill.max),
        );
        let speed = if db.flag(N::SelfChillEffectIsReversed as usize) {
            effect
        } else {
            -effect * db.mod_(&[N::SlowEffectOnSelf as usize])
        };
        rows[Row::ChillActionSpeed as usize] = Some(speed);
    }
    if db.flag(N::Freeze as usize) {
        let effect = max(
            (70.0 * db.mod_(&[N::SelfChillEffect as usize])).floor(),
            0.0,
        );
        rows[Row::FreezeActionSpeed as usize] = Some(-effect);
    }

    // Rage. `skillCfg` is an undefined global in Lua, so every cfg is nil.
    let gains = db.flag(N::CanGainRage as usize) || {
        let regen = db.sum(Base, &[N::RageRegen as usize]);
        db.branch(regen > 0.0)
    };
    if gains {
        let maximum =
            db.sum(Base, &[N::MaximumRage as usize]) * db.mod_(&[N::MaximumRage as usize]);
        let minimum = min(db.sum(Base, &[N::MinimumRage as usize]), maximum);
        let config = db.sum(Base, &[N::RageStack as usize]);
        let stacks = max(
            min(config, maximum),
            if minimum > 0.0 { minimum } else { 0.0 },
        );
        let effect = match db.override_(N::RageEffect as usize) {
            Some(value) => value,
            None => (stacks * db.mod_(&[N::RageEffect as usize])).floor(),
        };
        rows[Row::RageEffect as usize] = Some(effect);
        rows[Row::Rage as usize] = Some(stacks);
        let damage = if db.flag(N::RageSpellDamage as usize) {
            Row::RageSpellDamage
        } else {
            Row::RageAttackDamage
        };
        rows[damage as usize] = Some(effect);
        if stacks == maximum {
            rows[Row::HaveMaximumRage as usize] = Some(1.0);
        }
        let delay =
            rage_loss.delay_ms / 1000.0 + db.sum(Base, &[N::InherentRageLossDelay as usize]);
        let loss = if db.flag(N::InherentRageLossIsPrevented as usize) {
            0.0
        } else {
            rage_loss.per_minute / 60.0
                * (1.0 + db.sum(Inc, &[N::InherentRageLoss as usize]) / 100.0)
        };
        out = [effect, stacks, maximum, delay, loss].map(Some);
    }
    Misc {
        out,
        rows,
        path: db.path(),
    }
}

pub(crate) struct MiscStep {
    pub(crate) inputs: Inputs<1>,
    /// Append sequence at the start of each block
    pub(crate) starts: [u32; BLOCKS],
    /// Boundary strings of the rows' buckets
    pub(crate) buckets: [u32; ROWS],
    /// Arena rows that the base appended, NONE where it did not
    pub(crate) written: [u32; ROWS],
    chill: Chill,
    rage_loss: RageLoss,
    base: Option<Misc>,
}

impl MiscStep {
    pub(crate) fn new(
        inputs: Inputs<1>,
        starts: [u32; BLOCKS],
        buckets: [u32; ROWS],
        written: [u32; ROWS],
        chill: Chill,
        rage_loss: RageLoss,
    ) -> MiscStep {
        MiscStep {
            inputs,
            starts,
            buckets,
            written,
            chill,
            rage_loss,
            base: None,
        }
    }

    /// The base result. Err is a name with a row that the port does not model.
    pub(crate) fn compute_base(
        &mut self,
        cut: impl Fn(u32, u32, &mut Vec<u32>),
    ) -> Result<Misc, u32> {
        self.inputs.load_base(cut)?;
        let base = do_actor_misc(&mut self.inputs.base(0), self.chill, self.rage_loss);
        self.base = Some(base);
        Ok(base)
    }

    /// The base and the candidate's result, and whether the candidate takes
    /// other branches. None without a base.
    pub(crate) fn candidate(
        &self,
        changed: &[u32],
        cut: impl Fn(u32, u32, &mut Vec<u32>),
        scratch: &mut Changed,
    ) -> Result<Option<(Misc, Misc, bool)>, u32> {
        let mut db = self.inputs.candidate(0, changed, cut, scratch)?;
        let new = do_actor_misc(&mut db, self.chill, self.rage_loss);
        Ok(self.base.map(|base| (base, new, base.path != new.path)))
    }
}
