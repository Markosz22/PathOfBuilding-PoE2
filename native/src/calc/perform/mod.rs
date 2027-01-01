//! Steps of calcs.perform before calcs.defence (CalcPerform.lua), each
//! recomputed on a candidate's buckets and compared with Lua at every attach.
pub(crate) mod charges;
pub(crate) mod enemy;
pub(crate) mod exposure;
mod exposure_shadow;
pub(crate) mod inputs;
pub(crate) mod misc;
