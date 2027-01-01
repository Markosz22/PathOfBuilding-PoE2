//! Stream unions of one or two sorted passive paths without materializing
//! the quadratic candidate list. A diagonal entry represents a single path.
use super::{Lane, lua, pool, unique};
use std::ffi::c_char;
use std::sync::{
    Arc, Mutex, TryLockError,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc,
};

// Each lane owns its cursor. Claim short runs of pairs so a row with many
// expensive evaluations can be shared, even at the end of the search.
const CHUNK: u64 = 16;
const VERIFY_QUEUE_SIZE: usize = 256;

#[derive(Default)]
struct Cursor {
    first: usize,
    second: usize,
    ordinal: u64,
    end: u64,
    over_budget: u64,
    subsets: u64,
    duplicates: u64,
}

fn merge(a: &[i32], b: &[i32], out: &mut [i32]) -> Option<usize> {
    let (mut i, mut j, mut used) = (0, 0, 0);
    while i < a.len() || j < b.len() {
        let next = match (a.get(i), b.get(j)) {
            (Some(x), Some(y)) => *x.min(y),
            (Some(&x), None) | (None, Some(&x)) => x,
            _ => break,
        };
        *out.get_mut(used)? = next;
        used += 1;
        i += usize::from(a.get(i) == Some(&next));
        j += usize::from(b.get(j) == Some(&next));
    }
    Some(used)
}

#[derive(Default)]
struct Progress {
    cancelled: AtomicBool,
    completed: AtomicUsize,
    best: Mutex<Winner>,
    over_budget: AtomicU64,
    subsets: AtomicU64,
    duplicates: AtomicU64,
}

#[derive(Clone, Default)]
struct Winner {
    score: f64,
    ordinal: u64,
    ids: Vec<i32>,
}

impl Winner {
    fn improves(&self, score: f64, count: usize, ordinal: u64) -> bool {
        score > self.score
            || (score == self.score && (count, ordinal) < (self.ids.len(), self.ordinal))
    }
}

enum Update {
    Candidate(Winner),
    Finished,
}

pub(super) struct Search {
    xml: Vec<u8>,
    stat: i32,
    base: f64,
    ids: Vec<i32>,
    offsets: Vec<u32>,
    unions: unique::Unions,
    budget: usize,
    verify: bool,
    row_starts: Vec<u64>,
    next_pair: AtomicU64,
    progress: Arc<Progress>,
    tx: mpsc::SyncSender<Result<Update, String>>,
}

impl Search {
    pub fn cancelled(&self) -> bool {
        self.progress.cancelled.load(Ordering::Relaxed)
    }

    pub fn fail(&self, error: String) {
        self.progress.cancelled.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Err(error));
    }

    fn path(&self, index: usize) -> &[i32] {
        &self.ids[self.offsets[index] as usize..self.offsets[index + 1] as usize]
    }

    fn next(&self, cursor: &mut Cursor, out: &mut [i32]) -> Option<(u64, usize)> {
        let count = self.offsets.len() - 1;
        while !self.cancelled() {
            if cursor.ordinal == cursor.end {
                let start = self.next_pair.fetch_add(CHUNK, Ordering::Relaxed);
                let total = self.row_starts[count];
                if start >= total {
                    return None;
                }
                let row = self.row_starts.partition_point(|&offset| offset <= start) - 1;
                cursor.first = row;
                cursor.second = row + (start - self.row_starts[row]) as usize;
                cursor.ordinal = start;
                cursor.end = (start + CHUNK).min(total);
            }
            let (i, j) = (cursor.first, cursor.second);
            // Count rejected pairs too. Gaps preserve Lua's lexicographic tie order.
            cursor.ordinal += 1;
            cursor.second += 1;
            if cursor.second == count {
                cursor.first += 1;
                cursor.second = cursor.first;
            }
            let a = self.path(i);
            let b = self.path(j);
            if let Some(len) = merge(a, b, out) {
                // A subset paired with its superset is already on the diagonal.
                if i != j && len <= a.len().max(b.len()) {
                    cursor.subsets += 1;
                } else if self
                    .unions
                    .canonical(&self.ids, &self.offsets, i, j, &out[..len])
                {
                    return Some((cursor.ordinal, len));
                } else {
                    cursor.duplicates += 1;
                }
            } else {
                cursor.over_budget += 1;
            }
        }
        None
    }

    pub fn run(&self, worker: &lua::Worker) -> Result<(), String> {
        let mut base = [0.; 8];
        base[0] = self.base;
        worker.load(&self.xml, -self.stat, 1, base)?;
        let mut ids = vec![0; self.budget];
        let mut best = Winner::default();
        let mut cursor = Cursor::default();
        while let Some((ordinal, len)) = self.next(&mut cursor, &mut ids) {
            let path = &ids[..len];
            let delta = worker.calculate(path, 1)?[0] - self.base;
            self.progress.completed.fetch_add(1, Ordering::Relaxed);
            if best.improves(delta, len, ordinal) {
                best.score = delta;
                best.ordinal = ordinal;
                best.ids.clear();
                best.ids.extend_from_slice(path);
                // Publish only lane improvements. A paused UI never has to
                // drain intermediate winners to let workers finish.
                let mut shared = self
                    .progress
                    .best
                    .lock()
                    .map_err(|_| "Search winner unavailable")?;
                if shared.improves(delta, len, ordinal) {
                    shared.clone_from(&best);
                }
            }
            if self.verify {
                let row = Winner {
                    score: delta,
                    ordinal,
                    ids: path.to_vec(),
                };
                if self.tx.send(Ok(Update::Candidate(row))).is_err() {
                    return Ok(());
                }
            }
        }
        self.progress
            .over_budget
            .fetch_add(cursor.over_budget, Ordering::Relaxed);
        self.progress
            .subsets
            .fetch_add(cursor.subsets, Ordering::Relaxed);
        self.progress
            .duplicates
            .fetch_add(cursor.duplicates, Ordering::Relaxed);
        let _ = self.tx.send(Ok(Update::Finished));
        Ok(())
    }
}

pub struct SearchRequest {
    progress: Arc<Progress>,
    rx: mpsc::Receiver<Result<Update, String>>,
    remaining: usize,
    best: Winner,
}

impl Drop for SearchRequest {
    fn drop(&mut self) {
        self.progress.cancelled.store(true, Ordering::Relaxed);
    }
}

/// # Safety
/// Caller supplies readable XML, count+1 offsets into the sorted path IDs,
/// and the IDs through offsets[count]. Release once using pob_search_drop.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_search_start(
    xml: *const u8,
    len: usize,
    stat: i32,
    base: f64,
    ids: *const i32,
    offsets: *const u32,
    count: usize,
    budget: usize,
    threads: usize,
    verify: i32,
) -> *mut SearchRequest {
    if stat <= 0 || count == 0 || !(1..=123).contains(&budget) || threads == 0 {
        return std::ptr::null_mut();
    }
    let offsets = unsafe { std::slice::from_raw_parts(offsets, count + 1) }.to_vec();
    if offsets[0] != 0
        || offsets
            .windows(2)
            .any(|p| p[0] >= p[1] || (p[1] - p[0]) as usize > budget)
    {
        return std::ptr::null_mut();
    }
    let ids = unsafe { std::slice::from_raw_parts(ids, offsets[count] as usize) }.to_vec();
    let Some(unions) = unique::Unions::new(&ids, &offsets) else {
        return std::ptr::null_mut();
    };
    let workers = pool(threads);
    if workers.is_empty() {
        return std::ptr::null_mut();
    }
    // Strictly increasing u32 offsets bound count by u32::MAX. The upper
    // triangle including its diagonal therefore fits in u64.
    let mut row_starts = Vec::with_capacity(count + 1);
    row_starts.push(0);
    for i in 0..count {
        row_starts.push(row_starts[i] + (count - i) as u64);
    }
    // At most one terminal message per worker, even on failure. Only the
    // verification stream needs backpressure. Dropping its receiver releases
    // waiting workers, including on partial startup.
    let capacity = if verify != 0 {
        VERIFY_QUEUE_SIZE
    } else {
        workers.len()
    };
    let (tx, rx) = mpsc::sync_channel(capacity);
    let progress = Arc::new(Progress::default());
    let search = Arc::new(Search {
        xml: unsafe { std::slice::from_raw_parts(xml, len) }.to_vec(),
        ids,
        unions,
        offsets,
        stat,
        base,
        budget,
        verify: verify != 0,
        row_starts,
        next_pair: AtomicU64::new(0),
        progress: progress.clone(),
        tx,
    });
    let request = Box::new(SearchRequest {
        progress,
        rx,
        remaining: workers.len(),
        best: Winner::default(),
    });
    for worker in workers {
        if worker.try_send(Lane::Search(search.clone())).is_err() {
            return std::ptr::null_mut();
        }
    }
    Box::into_raw(request)
}

#[repr(C)]
pub struct ResultRow {
    completed: usize,
    count: usize,
    score: f64,
}

/// Return 0 with the best so far, 1 for the final winner, 2 for a verification row, -1 on error.
///
/// # Safety
/// Supply a live exclusive request, one row, budget writable IDs, and a
/// writable 1024-byte error buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_search_poll(
    req: &mut SearchRequest,
    row: &mut ResultRow,
    ids: *mut i32,
    error: *mut c_char,
) -> i32 {
    row.completed = req.progress.completed.load(Ordering::Relaxed);
    let write = |row: &mut ResultRow, result: &Winner| {
        row.count = result.ids.len();
        row.score = result.score;
        unsafe {
            std::ptr::copy_nonoverlapping(result.ids.as_ptr(), ids, row.count);
        }
    };
    let fail = |message: &str| {
        let len = message.len().min(1023);
        unsafe {
            std::ptr::copy_nonoverlapping(message.as_ptr(), error.cast(), len);
            error.add(len).write(0);
        }
        -1
    };
    while req.remaining > 0 {
        let update = match req.rx.try_recv() {
            Ok(msg) => msg,
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => return fail("Passive search worker stopped"),
        };
        match update {
            Ok(Update::Finished) => req.remaining -= 1,
            Ok(Update::Candidate(result)) => {
                write(row, &result);
                return 2;
            }
            Err(message) => return fail(&message),
        }
    }
    // During publication return the previous snapshot without waiting.
    // All workers release this lock before sending their terminal messages.
    match req.progress.best.try_lock() {
        Ok(best) if best.ordinal != req.best.ordinal => req.best.clone_from(&best),
        Err(TryLockError::Poisoned(_)) => return fail("Search winner unavailable"),
        _ => {}
    }
    row.completed = req.progress.completed.load(Ordering::Relaxed);
    write(row, &req.best);
    i32::from(req.remaining == 0)
}

/// Read final rejection counts after all worker messages have been received.
///
/// # Safety
/// Provide a live, exclusively owned search and three writable u64 slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_search_rejections(req: &SearchRequest, out: &mut [u64; 3]) {
    let progress = &req.progress;
    *out = [
        progress.over_budget.load(Ordering::Relaxed),
        progress.subsets.load(Ordering::Relaxed),
        progress.duplicates.load(Ordering::Relaxed),
    ];
}

/// # Safety
/// The pointer must be a live request from pob_search_start, released once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_search_drop(req: *mut SearchRequest) {
    drop(unsafe { Box::from_raw(req) });
}
#[cfg(test)]
mod tests {
    use super::{merge, unique::Unions};
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn distinct_unions_keep_the_earliest_eligible_pair() {
        // Every ordered quadruple of nonempty paths over four nodes, including
        // identical paths, nested paths and conflicting historical branches.
        for code in 0..15usize.pow(4) {
            let paths = [1, 15, 225, 3375].map(|place| {
                let mask = code / place % 15 + 1;
                (1..=4)
                    .filter(|id| mask & (1 << (id - 1)) != 0)
                    .collect::<BTreeSet<i32>>()
            });
            let mut ids = Vec::new();
            let mut offsets = vec![0];
            for path in &paths {
                ids.extend(path.iter().copied());
                offsets.push(ids.len() as u32);
            }
            let unions = Unions::new(&ids, &offsets).unwrap();
            let mut expected = BTreeMap::new();
            let mut actual = BTreeMap::new();
            for (i, a) in paths.iter().enumerate() {
                for (j, b) in paths.iter().enumerate().skip(i) {
                    if i != j && (a.is_subset(b) || b.is_subset(a)) {
                        continue;
                    }
                    let union: Vec<i32> = a.union(b).copied().collect();
                    expected.entry(union).or_insert((i, j));
                    let row =
                        |index: usize| &ids[offsets[index] as usize..offsets[index + 1] as usize];
                    let mut out = [0; 4];
                    let len = merge(row(i), row(j), &mut out).unwrap();
                    if unions.canonical(&ids, &offsets, i, j, &out[..len]) {
                        assert!(
                            actual.insert(out[..len].to_vec(), (i, j)).is_none(),
                            "{paths:?}"
                        );
                    }
                }
            }
            assert_eq!(actual, expected, "{paths:?}");
        }
    }
}
