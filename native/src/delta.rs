//! Which modifiers of the player a candidate changes, from the order of its nodes. A name changes if a
//! node with a row of it enters or leaves a pass, and only its order changes if two nodes with rows of
//! it swap places.
use super::{Load, NONE, Scratch, Snapshot, Span};

/// The accepted empty addition. A row is (name, row), both numbered as the user of this module wants.
#[derive(Default)]
pub(super) struct Nodes {
    /// Each entry of Snapshot::node_rows
    rows: Vec<(u32, u32)>,
    /// Per pass, then per node: whether the empty addition visits it. Its rows were checked there.
    pub(super) known: [Vec<bool>; 2],
    position: [Vec<u32>; 2],
    spans: [Vec<Span>; 2],
    order: [Vec<u32>; 2],
}

impl Nodes {
    /// `rows` has (name, row) of each row of the snapshot, `s` the evaluated empty addition.
    pub(super) fn new(snapshot: &Snapshot, s: &Scratch, rows: &[(u32, u32)]) -> Load<Nodes> {
        let n = snapshot.nodes.len();
        let mut nodes = Nodes {
            rows: snapshot
                .node_rows
                .iter()
                .map(|&row| rows[row as usize])
                .collect(),
            ..Nodes::default()
        };
        for pass in 0..2 {
            nodes.known[pass] = vec![false; n];
            nodes.position[pass] = vec![NONE; n];
            nodes.spans[pass] = vec![Span { start: 0, len: 0 }; n];
            for (k, &id) in s.order[pass].iter().enumerate() {
                let node = snapshot.by_id[id as usize];
                nodes.known[pass][node as usize] = true;
                nodes.position[pass][node as usize] = k as u32;
                nodes.order[pass].push(node);
                let span = snapshot.span_for(node, false, pass);
                nodes.spans[pass][node as usize] =
                    span.map_err(|_| "a node of the empty addition has no rows")?;
            }
        }
        Ok(nodes)
    }

    fn rows_of(&self, snapshot: &Snapshot, s: &Scratch, pass: usize, node: u32) -> &[(u32, u32)] {
        let span = if self.known[pass][node as usize] {
            self.spans[pass][node as usize]
        } else {
            match snapshot.span_for(node, s.added.contains(&node), pass) {
                Ok(span) => span,
                Err(_) => return &[],
            }
        };
        &self.rows[span.range()]
    }

    /// Calls `each(name, only its order)` for the changed names of both passes. Those of the second
    /// one, whose rows are in the store of the player, go to `d.changed` too.
    pub(super) fn changes(
        &self,
        snapshot: &Snapshot,
        s: &Scratch,
        d: &mut Delta,
        mut each: impl FnMut(u32, bool),
    ) {
        for pass in 0..2 {
            let stamp = d.next();
            d.touched_list.clear();
            d.reordered_list.clear();
            let position = &self.position[pass];
            for &id in &s.order[pass] {
                let node = snapshot.by_id[id as usize];
                d.seen[node as usize] = stamp;
                let at = position[node as usize];
                for &(name, _) in self.rows_of(snapshot, s, pass, node) {
                    let n = name as usize;
                    if at == NONE {
                        if d.touched[n] != stamp {
                            d.touched[n] = stamp;
                            d.touched_list.push(name);
                        }
                        continue;
                    }
                    let (seen, last) = d.last[n];
                    if seen == stamp && last > at && d.reordered[n] != stamp {
                        d.reordered[n] = stamp;
                        d.reordered_list.push(name);
                    }
                    d.last[n] = (stamp, at);
                }
            }
            for &node in &self.order[pass] {
                if d.seen[node as usize] == stamp {
                    continue;
                }
                for &(name, _) in self.rows_of(snapshot, s, pass, node) {
                    if d.touched[name as usize] != stamp {
                        d.touched[name as usize] = stamp;
                        d.touched_list.push(name);
                    }
                }
            }
            let touched = std::mem::take(&mut d.touched_list);
            let reordered = std::mem::take(&mut d.reordered_list);
            let whole = touched.iter().map(|&name| (name, false));
            let order = reordered.iter().map(|&name| (name, true));
            for (name, order) in whole.chain(order) {
                if order && d.touched[name as usize] == stamp {
                    continue;
                }
                if pass == 1 {
                    d.change(name);
                }
                each(name, order);
            }
            (d.touched_list, d.reordered_list) = (touched, reordered);
        }
    }

    /// Sorts `d.changed` and collects the second-pass rows of each of its names
    pub(super) fn collect(&self, snapshot: &Snapshot, s: &Scratch, d: &mut Delta) {
        d.changed.sort_unstable();
        for (slot, &name) in d.changed.iter().enumerate() {
            d.slot[name as usize].1 = slot as u32;
        }
        if d.rows.len() < d.changed.len() {
            d.rows.resize_with(d.changed.len(), Vec::new);
        }
        for rows in &mut d.rows[..d.changed.len()] {
            rows.clear();
        }
        for &id in &s.order[1] {
            let node = snapshot.by_id[id as usize];
            for &(name, row) in self.rows_of(snapshot, s, 1, node) {
                let (seen, slot) = d.slot[name as usize];
                if seen == d.candidate {
                    d.rows[slot as usize].push(row);
                }
            }
        }
    }
}

/// Stamped marks per name and per node. A mark is set when it equals the current stamp, so nothing is
/// cleared per candidate.
#[derive(Default)]
pub(super) struct Delta {
    stamp: u32,
    /// The stamp of the candidate
    candidate: u32,
    /// Per node: stamp of the pass that visited it
    seen: Vec<u32>,
    /// Per name: stamp of the pass, and the base position of the last node with a row of it in
    /// candidate order
    last: Vec<(u32, u32)>,
    touched: Vec<u32>,
    reordered: Vec<u32>,
    touched_list: Vec<u32>,
    reordered_list: Vec<u32>,
    /// Per name: stamp of the candidate and the position in `changed`
    slot: Vec<(u32, u32)>,
    /// Names whose bucket in the store of the player changes
    pub(super) changed: Vec<u32>,
    /// The second-pass rows of each of them
    pub(super) rows: Vec<Vec<u32>>,
}

impl Delta {
    fn next(&mut self) -> u32 {
        self.stamp += 1;
        self.stamp
    }
    /// Starts a candidate. It uses three stamps.
    pub(super) fn start(&mut self, names: usize, nodes: usize) {
        if self.stamp > u32::MAX - 3 || self.seen.len() != nodes {
            *self = Delta {
                seen: vec![0; nodes],
                last: vec![(0, 0); names],
                touched: vec![0; names],
                reordered: vec![0; names],
                slot: vec![(0, 0); names],
                rows: std::mem::take(&mut self.rows),
                ..Delta::default()
            };
        }
        self.candidate = self.next();
        self.changed.clear();
    }
    pub(super) fn change(&mut self, name: u32) {
        let slot = &mut self.slot[name as usize];
        if slot.0 != self.candidate {
            slot.0 = self.candidate;
            self.changed.push(name);
        }
    }
}
