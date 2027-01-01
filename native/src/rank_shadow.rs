//! What native/audit/shadow_chain.lua calls. Production does not.
use super::*;
use crate::calc::data::{answer, outcome};

fn core(snapshot: &Snapshot) -> Result<&Core, String> {
    Ok(&snapshot.rank.as_ref().ok_or("no ranking attached")?.core)
}

/// Every text that the pack of the ranking has or that Rust added, each behind its length
#[unsafe(no_mangle)]
pub extern "C" fn pob_chain_texts(snapshot: &Snapshot, len: &mut usize) -> *const u8 {
    let mut out = Vec::new();
    if let Ok(core) = core(snapshot) {
        for text in core.chain.texts() {
            out.extend((text.len() as u32).to_le_bytes());
            out.extend(text);
        }
    }
    answer(len, out)
}

/// Compares the base after the part `last` of the chain with another pack and the skillStats of both
/// weapon cfgs. Null if they are equal, otherwise the differences.
///
/// # Safety
/// `pack` has `size` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_chain_compare(
    snapshot: &Snapshot,
    needs: u32,
    last: usize,
    pack: *const u8,
    size: usize,
    main_stats: u32,
    off_stats: u32,
    len: &mut usize,
) -> *const u8 {
    // SAFETY: forwarded from the caller.
    let pack = unsafe { crate::store::bytes(pack, size) };
    outcome(len, || {
        let core = core(snapshot)?;
        let stats = [main_stats, off_stats];
        let list = core
            .chain
            .compare(&core.build, parts(needs), last, pack, stats)?;
        if list.is_empty() {
            return Ok(());
        }
        let shown = list[..list.len().min(12)].join("; ");
        Err(format!("{} differences: {shown}", list.len()))
    })
}
