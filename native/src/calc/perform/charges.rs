//! CalcPerform.lua#doActorCharges (CP 1105-1259) for the player, which
//! calcs.perform calls twice before calcs.defence: CP 3242, before the
//! buffs, and CP 3559. Statements keep the order of the Lua function.

use super::inputs::{Buckets, Changed, Inputs, Kind, texts};
use crate::calc::Step;
use crate::store::{max, min};

/// The calls: CP 3242, then CP 3559
pub(crate) const CALLS: usize = 2;

texts! {
    /// Modifier names that doActorCharges queries on the player store
    Name {
        PowerChargesMin,
        PowerChargesMax,
        ChargeDuration,
        PowerChargesDuration,
        MaximumFrenzyChargesIsMaximumPowerCharges,
        FrenzyChargesMin,
        FrenzyChargesMax,
        FrenzyChargesDuration,
        MaximumEnduranceChargesIsMaximumFrenzyCharges,
        EnduranceChargesMin,
        EnduranceChargesMax,
        EnduranceChargesDuration,
        SiphoningChargesMax,
        ChallengerChargesMax,
        BlitzChargesMax,
        InspirationChargesMax,
        CrabBarriersMax,
        MinimumEnduranceChargesEqualsMinimumBrutalCharges,
        MinimumEnduranceChargesIsMaximumEnduranceCharges,
        MaximumEnduranceChargesEqualsMaximumBrutalCharges,
        MinimumPowerChargesEqualsMinimumAbsorptionCharges,
        MinimumPowerChargesIsMaximumPowerCharges,
        MaximumPowerChargesEqualsMaximumAbsorptionCharges,
        MinimumFrenzyChargesEqualsMinimumAfflictionCharges,
        MinimumFrenzyChargesIsMaximumFrenzyCharges,
        MaximumFrenzyChargesEqualsMaximumAfflictionCharges,
        BloodChargesMax,
        SpiritChargesMax,
        UsePowerCharges = "Condition:UsePowerCharges",
        PowerCharges,
        PowerChargesConvertToAbsorptionCharges,
        ExtraConsumablePowerCharges = "Multiplier:ExtraConsumablePowerCharges",
        UseFrenzyCharges = "Condition:UseFrenzyCharges",
        FrenzyCharges,
        FrenzyChargesConvertToAfflictionCharges,
        UseEnduranceCharges = "Condition:UseEnduranceCharges",
        EnduranceCharges,
        EnduranceChargesConvertToBrutalCharges,
        UseSiphoningCharges,
        SiphoningCharges,
        UseChallengerCharges,
        ChallengerCharges,
        UseBlitzCharges,
        BlitzCharges,
        InspirationCharges,
        UseGhostShrouds,
        GhostShrouds,
        BloodCharges,
        SpiritCharges,
        CrabBarriers,
        HaveMaximumPowerCharges,
        HaveMaximumFrenzyCharges,
        HaveMaximumEnduranceCharges,
    }
}

texts! {
    /// Outputs that doActorCharges writes
    Out {
        PowerChargesMin,
        PowerChargesMax,
        PowerChargesDuration,
        FrenzyChargesMin,
        FrenzyChargesMax,
        FrenzyChargesDuration,
        EnduranceChargesMin,
        EnduranceChargesMax,
        EnduranceChargesDuration,
        SiphoningChargesMax,
        ChallengerChargesMax,
        BlitzChargesMax,
        InspirationChargesMax,
        CrabBarriersMax,
        BrutalChargesMin,
        BrutalChargesMax,
        AbsorptionChargesMin,
        AbsorptionChargesMax,
        AfflictionChargesMin,
        AfflictionChargesMax,
        BloodChargesMax,
        SpiritChargesMax,
        PowerCharges,
        FrenzyCharges,
        EnduranceCharges,
        SiphoningCharges,
        ChallengerCharges,
        BlitzCharges,
        InspirationCharges,
        GhostShrouds,
        BrutalCharges,
        AbsorptionCharges,
        AfflictionCharges,
        BloodCharges,
        SpiritCharges,
        RemovablePowerCharges,
        RemovableFrenzyCharges,
        RemovableEnduranceCharges,
        CrabBarriers,
        TotalCharges,
        RemovableTotalCharges,
    }
}

/// modDB.multipliers that CP 1233-1252 set, each with the output it copies
pub(crate) const MULTIPLIERS: [(&str, Out); 20] = [
    ("PowerCharge", Out::PowerCharges),
    ("PowerChargeMax", Out::PowerChargesMax),
    ("RemovablePowerCharge", Out::RemovablePowerCharges),
    ("FrenzyCharge", Out::FrenzyCharges),
    ("RemovableFrenzyCharge", Out::RemovableFrenzyCharges),
    ("EnduranceCharge", Out::EnduranceCharges),
    ("RemovableEnduranceCharge", Out::RemovableEnduranceCharges),
    ("TotalCharges", Out::TotalCharges),
    ("RemovableTotalCharges", Out::RemovableTotalCharges),
    ("SiphoningCharge", Out::SiphoningCharges),
    ("ChallengerCharge", Out::ChallengerCharges),
    ("BlitzCharge", Out::BlitzCharges),
    ("InspirationCharge", Out::InspirationCharges),
    ("GhostShroud", Out::GhostShrouds),
    ("CrabBarrier", Out::CrabBarriers),
    ("BrutalCharge", Out::BrutalCharges),
    ("AbsorptionCharge", Out::AbsorptionCharges),
    ("AfflictionCharge", Out::AfflictionCharges),
    ("BloodCharge", Out::BloodCharges),
    ("SpiritCharge", Out::SpiritCharges),
];

pub(crate) const OUTPUTS: usize = Out::TEXTS.len();
/// Written values: the outputs, then the multipliers
pub(crate) const VALUES: usize = OUTPUTS + MULTIPLIERS.len();

/// What one call wrote, and the branches it took
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Charges {
    out: [f64; OUTPUTS],
    path: (u128, u32),
}

impl Charges {
    pub(crate) fn values(&self) -> impl Iterator<Item = f64> + '_ {
        let multipliers = MULTIPLIERS.iter().map(|&(_, from)| self.out[from as usize]);
        self.out.iter().copied().chain(multipliers)
    }
}

/// `env.partyMembers` has no PartyMemberMaximumEnduranceChargesEqualToYours
/// rows (the packer switches the step off otherwise), so that query of CP 1130
/// is nil.
fn do_actor_charges(db: &mut Buckets) -> Step<Charges> {
    use Kind::Base;
    use Name as N;
    use Out as O;
    let mut output = [0.0; OUTPUTS];
    macro_rules! get {
        ($field:ident) => {
            output[O::$field as usize]
        };
    }
    macro_rules! base {
        ($name:ident) => {
            db.sum(Base, &[N::$name as usize])
        };
    }
    macro_rules! flag {
        ($name:ident) => {
            db.flag(N::$name as usize)
        };
    }
    macro_rules! over {
        ($name:ident) => {
            db.override_(N::$name as usize)
        };
    }
    let duration = |db: &Buckets, name: Name| {
        let names = [name as usize, N::ChargeDuration as usize];
        (db.sum(Base, &[N::ChargeDuration as usize]) * db.mod_(&names)).floor()
    };

    // Calculate current and maximum charges
    get!(PowerChargesMin) = max(base!(PowerChargesMin), 0.0);
    get!(PowerChargesMax) = match over!(PowerChargesMax) {
        Some(value) => value,
        None => max(base!(PowerChargesMax), 0.0),
    };
    get!(PowerChargesDuration) = duration(db, N::PowerChargesDuration);
    // CP 1114-1119 and 1123-1128 read a row's source and append a row.
    db.empty(
        N::MaximumFrenzyChargesIsMaximumPowerCharges as usize,
        "frenzy maximum is power maximum",
    )?;
    get!(FrenzyChargesMin) = max(base!(FrenzyChargesMin), 0.0);
    get!(FrenzyChargesMax) = match over!(FrenzyChargesMax) {
        Some(value) => value,
        None => max(base!(FrenzyChargesMax), 0.0),
    };
    get!(FrenzyChargesDuration) = duration(db, N::FrenzyChargesDuration);
    db.empty(
        N::MaximumEnduranceChargesIsMaximumFrenzyCharges as usize,
        "endurance maximum is frenzy maximum",
    )?;
    get!(EnduranceChargesMin) = max(base!(EnduranceChargesMin), 0.0);
    let endurance = match over!(EnduranceChargesMax) {
        Some(value) => value,
        None => base!(EnduranceChargesMax),
    };
    get!(EnduranceChargesMax) = max(endurance, 0.0);
    get!(EnduranceChargesDuration) = duration(db, N::EnduranceChargesDuration);
    get!(SiphoningChargesMax) = max(base!(SiphoningChargesMax), 0.0);
    get!(ChallengerChargesMax) = max(base!(ChallengerChargesMax), 0.0);
    get!(BlitzChargesMax) = max(base!(BlitzChargesMax), 0.0);
    get!(InspirationChargesMax) = max(base!(InspirationChargesMax), 0.0);
    get!(CrabBarriersMax) = max(base!(CrabBarriersMax), 0.0);
    // `flag and (other and maximum or minimum) or 0`. Every number is true.
    macro_rules! copied {
        ($to:ident = $flag:ident ? $is_max:ident ? $max:ident : $min:ident) => {
            let value = if !flag!($flag) {
                0.0
            } else if flag!($is_max) {
                get!($max)
            } else {
                get!($min)
            };
            get!($to) = max(value, 0.0);
        };
        ($to:ident = $flag:ident ? $max:ident) => {
            let value = if flag!($flag) { get!($max) } else { 0.0 };
            get!($to) = max(value, 0.0);
        };
    }
    copied!(BrutalChargesMin = MinimumEnduranceChargesEqualsMinimumBrutalCharges
        ? MinimumEnduranceChargesIsMaximumEnduranceCharges ? EnduranceChargesMax : EnduranceChargesMin);
    copied!(BrutalChargesMax = MaximumEnduranceChargesEqualsMaximumBrutalCharges ? EnduranceChargesMax);
    copied!(AbsorptionChargesMin = MinimumPowerChargesEqualsMinimumAbsorptionCharges
        ? MinimumPowerChargesIsMaximumPowerCharges ? PowerChargesMax : PowerChargesMin);
    copied!(AbsorptionChargesMax = MaximumPowerChargesEqualsMaximumAbsorptionCharges ? PowerChargesMax);
    copied!(AfflictionChargesMin = MinimumFrenzyChargesEqualsMinimumAfflictionCharges
        ? MinimumFrenzyChargesIsMaximumFrenzyCharges ? FrenzyChargesMax : FrenzyChargesMin);
    copied!(AfflictionChargesMax = MaximumFrenzyChargesEqualsMaximumAfflictionCharges ? FrenzyChargesMax);
    get!(BloodChargesMax) = max(base!(BloodChargesMax), 0.0);
    get!(SpiritChargesMax) = max(base!(SpiritChargesMax), 0.0);

    // Initialize Charges: `output` starts with zeros.

    // Conditionally over-write Charge values
    if flag!(MinimumFrenzyChargesIsMaximumFrenzyCharges) {
        get!(FrenzyChargesMin) = get!(FrenzyChargesMax);
    }
    if flag!(MinimumEnduranceChargesIsMaximumEnduranceCharges) {
        get!(EnduranceChargesMin) = get!(EnduranceChargesMax);
    }
    if flag!(MinimumPowerChargesIsMaximumPowerCharges) {
        get!(PowerChargesMin) = get!(PowerChargesMax);
    }
    if flag!(UsePowerCharges) {
        get!(PowerCharges) = over!(PowerCharges).unwrap_or(get!(PowerChargesMax));
    }
    if flag!(PowerChargesConvertToAbsorptionCharges) {
        get!(AbsorptionCharges) = max(
            get!(PowerCharges),
            min(get!(AbsorptionChargesMax), get!(AbsorptionChargesMin)),
        );
        get!(PowerCharges) = 0.0;
    } else {
        get!(PowerCharges) = max(
            get!(PowerCharges),
            min(get!(PowerChargesMax), get!(PowerChargesMin)),
        );
    }
    let removable = max(get!(PowerCharges) - get!(PowerChargesMin), 0.0);
    if db.branch(removable > 0.0) {
        // Queried with the main skill's cfg
        db.empty(
            N::ExtraConsumablePowerCharges as usize,
            "extra consumable power charges",
        )?;
    }
    get!(RemovablePowerCharges) = removable + 0.0;
    if flag!(UseFrenzyCharges) {
        get!(FrenzyCharges) = over!(FrenzyCharges).unwrap_or(get!(FrenzyChargesMax));
    }
    if flag!(FrenzyChargesConvertToAfflictionCharges) {
        get!(AfflictionCharges) = max(
            get!(FrenzyCharges),
            min(get!(AfflictionChargesMax), get!(AfflictionChargesMin)),
        );
        get!(FrenzyCharges) = 0.0;
    } else {
        get!(FrenzyCharges) = max(
            get!(FrenzyCharges),
            min(get!(FrenzyChargesMax), get!(FrenzyChargesMin)),
        );
    }
    get!(RemovableFrenzyCharges) = max(get!(FrenzyCharges) - get!(FrenzyChargesMin), 0.0);
    if flag!(UseEnduranceCharges) {
        get!(EnduranceCharges) = over!(EnduranceCharges).unwrap_or(get!(EnduranceChargesMax));
    }
    if flag!(EnduranceChargesConvertToBrutalCharges) {
        get!(BrutalCharges) = max(
            get!(EnduranceCharges),
            min(get!(BrutalChargesMax), get!(BrutalChargesMin)),
        );
        get!(EnduranceCharges) = 0.0;
    } else {
        get!(EnduranceCharges) = max(
            get!(EnduranceCharges),
            min(get!(EnduranceChargesMax), get!(EnduranceChargesMin)),
        );
    }
    get!(RemovableEnduranceCharges) = max(get!(EnduranceCharges) - get!(EnduranceChargesMin), 0.0);
    if flag!(UseSiphoningCharges) {
        get!(SiphoningCharges) = over!(SiphoningCharges).unwrap_or(get!(SiphoningChargesMax));
    }
    if flag!(UseChallengerCharges) {
        get!(ChallengerCharges) = over!(ChallengerCharges).unwrap_or(get!(ChallengerChargesMax));
    }
    if flag!(UseBlitzCharges) {
        get!(BlitzCharges) = over!(BlitzCharges).unwrap_or(get!(BlitzChargesMax));
    }
    get!(InspirationCharges) = over!(InspirationCharges).unwrap_or(get!(InspirationChargesMax));
    if flag!(UseGhostShrouds) {
        get!(GhostShrouds) = over!(GhostShrouds).unwrap_or(3.0);
    }
    get!(BloodCharges) = min(
        over!(BloodCharges).unwrap_or(get!(BloodChargesMax)),
        get!(BloodChargesMax),
    );
    get!(SpiritCharges) = min(over!(SpiritCharges).unwrap_or(0.0), get!(SpiritChargesMax));
    get!(CrabBarriers) = min(
        over!(CrabBarriers).unwrap_or(get!(CrabBarriersMax)),
        get!(CrabBarriersMax),
    );
    if flag!(HaveMaximumPowerCharges) {
        get!(PowerCharges) = get!(PowerChargesMax);
    }
    if flag!(HaveMaximumFrenzyCharges) {
        get!(FrenzyCharges) = get!(FrenzyChargesMax);
    }
    if flag!(HaveMaximumEnduranceCharges) {
        get!(EnduranceCharges) = get!(EnduranceChargesMax);
    }
    get!(TotalCharges) = get!(PowerCharges) + get!(FrenzyCharges) + get!(EnduranceCharges);
    get!(RemovableTotalCharges) = get!(RemovableEnduranceCharges)
        + get!(RemovableFrenzyCharges)
        + get!(RemovablePowerCharges);
    Ok(Charges {
        out: output,
        path: db.path(),
    })
}

/// Why a candidate that changes an input of the step is refused
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Refusal {
    /// A row of this name that the port does not model
    Row(u32),
    /// A branch that the port does not model, or not the base's branches:
    /// Lua would then make other queries than in the base
    Branch,
}

pub(crate) struct ChargeStep {
    pub(crate) inputs: Inputs<CALLS>,
    base: Option<[Charges; CALLS]>,
}

impl ChargeStep {
    pub(crate) fn new(inputs: Inputs<CALLS>) -> ChargeStep {
        ChargeStep { inputs, base: None }
    }

    /// The base results of both calls
    pub(crate) fn compute_base(
        &mut self,
        cut: impl Fn(u32, u32, &mut Vec<u32>),
    ) -> Result<[Charges; CALLS], Refusal> {
        self.inputs.load_base(cut).map_err(Refusal::Row)?;
        let call = |call| do_actor_charges(&mut self.inputs.base(call));
        let first = call(0).map_err(|_| Refusal::Branch)?;
        let second = call(1).map_err(|_| Refusal::Branch)?;
        self.base = Some([first, second]);
        Ok([first, second])
    }

    /// Both calls for a candidate that changes the names `changed`. `value`
    /// receives each value that a call wrote and that differs from the base,
    /// as (call, index, new).
    pub(crate) fn candidate(
        &self,
        changed: &[u32],
        cut: impl Fn(u32, u32, &mut Vec<u32>),
        scratch: &mut Changed,
        mut value: impl FnMut(usize, usize, f64),
    ) -> Result<(), Refusal> {
        let base = self.base.as_ref().ok_or(Refusal::Branch)?;
        for (call, base) in base.iter().enumerate() {
            let mut db = self
                .inputs
                .candidate(call, changed, &cut, scratch)
                .map_err(Refusal::Row)?;
            let new = do_actor_charges(&mut db).map_err(|_| Refusal::Branch)?;
            if new.path != base.path {
                return Err(Refusal::Branch);
            }
            for (i, (new, old)) in new.values().zip(base.values()).enumerate() {
                if new.to_bits() != old.to_bits() {
                    value(call, i, new);
                }
            }
        }
        Ok(())
    }
}
