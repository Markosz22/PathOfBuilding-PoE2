//! PassiveSpec:GetAllocationPath and BuildNodePathsToRootNodes.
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

#[derive(Clone, Copy)]
#[repr(C)]
pub struct PathState {
    distance: u32,
    root: u32,
    step: u32,
}

#[repr(C)]
pub struct PathStep {
    node: u32,
    previous: u32,
}

fn tree_paths(
    nodes: &[Node],
    links: &[u32],
    roots: &[u32],
    states: &mut [PathState],
    steps: &mut [PathStep],
) -> bool {
    let mut queue = VecDeque::with_capacity(nodes.len());
    for &root in roots {
        states[root as usize] = PathState {
            distance: 0,
            root,
            step: 0,
        };
        queue.push_back(root);
    }

    let mut used = 0u32;
    while let Some(index) = queue.pop_front() {
        let node = &nodes[index as usize];
        if node.locked != 0 || node.mastery != 0 {
            continue;
        }
        // A node may be queued more than once. Read its latest path on pop.
        let current = states[index as usize];
        let normal = nodes[current.root as usize].mode == 0;
        for &next in &links[node.start as usize..node.end as usize] {
            let i = next as usize;
            let other = &nodes[i];
            let distance = current.distance + u32::from(other.allocated == 0);
            let prior = states[i];
            let prefer_normal = distance == prior.distance
                && normal
                && prior.root != 0
                && nodes[prior.root as usize].mode != 0;
            if (distance >= prior.distance && !prefer_normal)
                || other.class_start != 0
                || other.locked != 0
                || other.hidden != 0
                || (other.allocated != 0 && !other.compatible(node.mode))
                || (node.ascendancy != other.ascendancy
                    && !(current.distance == 0 && other.ascendancy == 0))
            {
                continue;
            }

            // Lua copies the entire path here. Keep a persistent chain so a
            // later improvement to this node cannot rewrite earlier paths.
            used += 1;
            if used == u32::MAX || used as usize >= steps.len() {
                return false;
            }
            steps[used as usize] = PathStep {
                node: next,
                previous: current.step,
            };
            states[i] = PathState {
                distance,
                root: current.root,
                step: used,
            };
            if other.allocated != 0 {
                queue.push_front(next);
            } else {
                queue.push_back(next);
            }
        }
    }
    true
}

/// Return 1 on success. On 0 discard both outputs and restore the original
/// input states before retrying with a larger step buffer.
///
/// # Safety
/// Supply non-null, aligned, initialized arrays of the specified lengths for
/// this call, with exclusive states and steps. Node indices are one-based
/// and link ranges valid. Count and capacity include slot zero. Each input
/// state has a valid prior distance, root index or zero, and step u32::MAX
/// (unchanged). Step zero denotes the empty path. No pointers are retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_tree_paths(
    nodes: *const Node,
    count: usize,
    links: *const u32,
    link_count: usize,
    roots: *const u32,
    root_count: usize,
    states: *mut PathState,
    steps: *mut PathStep,
    capacity: usize,
) -> i32 {
    unsafe {
        i32::from(tree_paths(
            std::slice::from_raw_parts(nodes, count),
            std::slice::from_raw_parts(links, link_count),
            std::slice::from_raw_parts(roots, root_count),
            std::slice::from_raw_parts_mut(states, count),
            std::slice::from_raw_parts_mut(steps, capacity),
        ))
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
