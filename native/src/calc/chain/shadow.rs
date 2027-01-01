//! Compares the base after each part of the chain with Lua (native/audit/shadow_chain.lua).
//! Production does not call it.
use super::super::cfg::Stats;
use super::super::offence_shadow::differences;
use super::*;

impl Chain {
    /// The texts of the pack and those that Rust added, by symbol
    pub(crate) fn texts(&self) -> impl Iterator<Item = &[u8]> {
        self.base.arena.strings.iter().map(|text| &*text.bytes)
    }

    /// What differs between the base after the part `last` and the state in another pack, which
    /// numbers everything of the first pack alike. A pack cannot hold cfg.skillStats: `stats` says
    /// for each weapon cfg whether they are nil (0), output.MainHand (1) or output.OffHand (2).
    pub(crate) fn compare(
        &self,
        build: &Build,
        parts: Parts,
        last: usize,
        pack: &[u8],
        stats: [u32; 2],
    ) -> Result<Vec<String>, String> {
        let mut lane = self.lane(build)?;
        let weapons = lane.offence.iter().flat_map(|place| place.weapon_cfgs);
        // Behind those of the skills come skill_source and player_cfg of start.rs.
        let cfgs = self.actors.skills.len() + 2 + weapons.flatten().count();
        self.reset(&mut lane, build);
        let last = last.min(END);
        let done = self.run_to(&mut lane, build, parts, last);
        done.map_err(|why| format!("refused: {why:?}"))?;
        let view = View {
            base: &self.base,
            over: &lane.over,
        };
        let mut list = differences(view, cfgs, 0, pack)?;
        if let Some(place) = &lane.offence {
            let ours = place.weapon_cfgs.map(|cfg| {
                let stats = cfg.and_then(|cfg| lane.over.cfgs.get(cfg).skill_stats.as_ref());
                stats.map_or(0, |stats| match stats {
                    Stats::Frame(frame) if *frame == place.hands[0].0 => 1,
                    Stats::Frame(frame) if *frame == place.hands[1].0 => 2,
                    _ => 3,
                })
            });
            if ours != stats {
                list.push(format!("skillStats: {ours:?} / {stats:?}"));
            }
        }
        Ok(list)
    }
}
