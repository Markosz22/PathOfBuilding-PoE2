//! CalcTriggers.lua. Only the gate of calcs.triggers is here: skills that no
//! rule triggers leave it at once, and everything behind it stays in Lua.
use super::data::Env;
use super::{Refuse, Step};

/// `calcs.triggers(env, env.player)`
pub(crate) fn triggers(env: &Env) -> Step {
    if env.disable.0.truthy() {
        return Ok(());
    }
    if env.has_trigger_config.0.truthy() {
        return Err(Refuse::Unsupported("the main skill has a trigger config"));
    }
    if env.energy_per_cast_time_ms.is_none() {
        return Ok(());
    }
    Err(Refuse::Unsupported("a meta gem triggers the main skill"))
}
