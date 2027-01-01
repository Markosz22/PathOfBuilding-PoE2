//! Equipment passes for a fixed worker snapshot. Allocation, weapon-set
//! selection and slot conditions are still evaluated for each candidate.

#[repr(C)]
pub struct PobSlot {
    selected: u8,
    grant_item: u8,
    weapon: u8,
    conditional: u8,
}

const GRANTS: u8 = 1;
const COLLECT: u8 = 2;
const APPLY: u8 = 4;

/// Write one pass mask per slot in the original traversal order.
///
/// # Safety
/// Supply count initialized, readable slots and count disjoint writable
/// bytes for this call. Neither pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_plan_slots(slots: *const PobSlot, count: usize, masks: *mut u8) {
    for i in 0..count {
        let slot = unsafe { &*slots.add(i) };
        let mut mask = 0;
        // The grant scan resolves socket items separately and may see a
        // newly granted socket on a later iteration.
        if slot.grant_item != 0 || slot.conditional != 0 {
            mask |= GRANTS;
        }
        if slot.conditional != 0 {
            mask |= COLLECT;
        }
        // A swap item can populate an otherwise empty base weapon slot.
        if slot.selected != 0 || slot.weapon != 0 {
            mask |= COLLECT | APPLY;
        }
        unsafe { masks.add(i).write(mask) };
    }
}
