//! Stream unions of one or two sorted passive paths without materializing
//! the quadratic candidate list. A diagonal entry represents a single path.
use super::{Lane, lua, pool};
use std::ffi::c_char;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};

#[derive(Default)]
struct Cursor {
    first: usize,
    second: usize,
    ordinal: usize,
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
}

#[derive(Default)]
struct Winner {
    score: f64,
    ordinal: usize,
    ids: Vec<i32>,
}

impl Winner {
    fn improves(&self, score: f64, count: usize, ordinal: usize) -> bool {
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
    budget: usize,
    verify: bool,
    cursor: Mutex<Cursor>,
    progress: Arc<Progress>,
    tx: mpsc::Sender<Result<Update, String>>,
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

    // Only generation is serialized. All workers calculate outside this lock.
    fn next(&self, out: &mut [i32]) -> Option<(usize, usize)> {
        let mut cursor = self.cursor.lock().unwrap();
        let count = self.offsets.len() - 1;
        while cursor.first < count && !self.cancelled() {
            let (i, j) = (cursor.first, cursor.second);
            cursor.second += 1;
            if cursor.second == count {
                cursor.first += 1;
                cursor.second = cursor.first;
            }
            let a = self.path(i);
            let b = self.path(j);
            if let Some(len) = merge(a, b, out) {
                // A subset paired with its superset is already on the diagonal.
                if i == j || len > a.len().max(b.len()) {
                    cursor.ordinal += 1;
                    return Some((cursor.ordinal, len));
                }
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
        while let Some((ordinal, len)) = self.next(&mut ids) {
            let path = &ids[..len];
            let delta = worker.calculate(path, 1)?[0] - self.base;
            let improved = best.improves(delta, len, ordinal);
            if improved {
                best.score = delta;
                best.ordinal = ordinal;
                best.ids.clear();
                best.ids.extend_from_slice(path);
            }
            self.progress.completed.fetch_add(1, Ordering::Relaxed);
            if self.verify || improved {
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
        let _ = self.tx.send(Ok(Update::Finished));
        Ok(())
    }
}

pub struct SearchRequest {
    progress: Arc<Progress>,
    verify: bool,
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
    let workers = pool(threads);
    if workers.is_empty() {
        return std::ptr::null_mut();
    }
    let (tx, rx) = mpsc::channel();
    let progress = Arc::new(Progress::default());
    let search = Arc::new(Search {
        xml: unsafe { std::slice::from_raw_parts(xml, len) }.to_vec(),
        ids: unsafe { std::slice::from_raw_parts(ids, offsets[count] as usize) }.to_vec(),
        offsets,
        stat,
        base,
        budget,
        verify: verify != 0,
        cursor: Mutex::default(),
        progress: progress.clone(),
        tx,
    });
    let request = Box::new(SearchRequest {
        progress,
        verify: search.verify,
        rx,
        remaining: workers.len(),
        best: Winner::default(),
    });
    for worker in workers {
        if worker.send(Lane::Search(search.clone())).is_err() {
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
    while req.remaining > 0 {
        let update = match req.rx.try_recv() {
            Ok(msg) => msg,
            Err(mpsc::TryRecvError::Empty) => {
                write(row, &req.best);
                return 0;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err("Passive search worker stopped".into()),
        };
        match update {
            Ok(Update::Finished) => req.remaining -= 1,
            Ok(Update::Candidate(result)) => {
                if req.verify {
                    write(row, &result);
                }
                if req
                    .best
                    .improves(result.score, result.ids.len(), result.ordinal)
                {
                    req.best = result;
                }
                if req.verify {
                    return 2;
                }
            }
            Err(message) => {
                let len = message.len().min(1023);
                unsafe {
                    std::ptr::copy_nonoverlapping(message.as_ptr(), error.cast(), len);
                    error.add(len).write(0);
                }
                return -1;
            }
        }
    }
    row.completed = req.progress.completed.load(Ordering::Relaxed);
    write(row, &req.best);
    1
}

/// # Safety
/// The pointer must be a live request from pob_search_start, released once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_search_drop(req: *mut SearchRequest) {
    drop(unsafe { Box::from_raw(req) });
}
