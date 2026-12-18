//! Weapon-set paths for PassiveSpec:GetAllocationPath.
//! Preserve Lua's root and linked-node order when several shortest paths tie.
use std::collections::VecDeque;

#[repr(C)]
pub struct Node {
    start: u32,
    end: u32,
    ascendancy: u32,
    mode: u32,
    allocated: u8,
    locked: u8,
    hidden: u8,
    mastery: u8,
    class_start: u8,
    global: u8,
}

impl Node {
    fn compatible(&self, mode: u32) -> bool {
        self.mode == 0 || self.mode == mode
    }
}

fn routes(
    nodes: &[Node],
    links: &[u32],
    roots: &[u32],
    mode: u32,
    allocated_only: bool,
    skip: u32,
    prev: &mut [u32],
) {
    // Slot zero means unreachable. A root points at itself.
    prev.fill(0);
    let mut queue = VecDeque::with_capacity(nodes.len());
    let root_mode = if allocated_only { 0 } else { mode };
    for &root in roots {
        if root != skip && nodes[root as usize].compatible(root_mode) {
            prev[root as usize] = root;
            queue.push_back(root);
        }
    }
    while let Some(index) = queue.pop_front() {
        let node = &nodes[index as usize];
        if node.locked != 0 || node.mastery != 0 {
            continue;
        }
        let is_root = prev[index as usize] == index;
        for &next in &links[node.start as usize..node.end as usize] {
            let i = next as usize;
            if prev[i] != 0 {
                continue;
            }
            let other = &nodes[i];
            if other.locked != 0 || other.hidden != 0 || other.class_start != 0 {
                continue;
            }
            if node.ascendancy != other.ascendancy && !(is_root && other.ascendancy == 0) {
                continue;
            }
            if other.allocated != 0 {
                if !other.compatible(mode) {
                    continue;
                }
            } else if allocated_only || (mode != 0 && other.global != 0) {
                continue;
            }
            prev[i] = index;
            queue.push_back(next);
        }
    }
}

/// # Safety
/// Supply count nodes including the sentinel, their links and root indices,
/// and count exclusive output slots. All indices must belong to this graph.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_routes(
    nodes: *const Node,
    count: usize,
    links: *const u32,
    link_count: usize,
    roots: *const u32,
    root_count: usize,
    mode: u32,
    allocated_only: i32,
    skip: u32,
    prev: *mut u32,
) {
    unsafe {
        routes(
            std::slice::from_raw_parts(nodes, count),
            std::slice::from_raw_parts(links, link_count),
            std::slice::from_raw_parts(roots, root_count),
            mode,
            allocated_only != 0,
            skip,
            std::slice::from_raw_parts_mut(prev, count),
        );
    }
}
