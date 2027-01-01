// The slices of the port are the first users outside of the checks.
#[allow(dead_code)]
mod calc;
mod defence;
mod ehp;
mod hit;
mod lua;
mod modifiers;
mod offence;
mod resistances;
pub mod resources;
mod routes;
mod search;
mod slots;
mod snapshot;
mod store;
mod unique;
use std::ffi::c_char;
use std::sync::{
    Arc, Condvar, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Score {
    primary: f64,
    defence: f64,
}

fn score(x: [f64; 8], b: [f64; 8], width: usize) -> Score {
    if width == 1 {
        return Score {
            primary: x[0] - b[0],
            defence: 0.,
        };
    }
    // Keep operation order identical to CalcsTab:CalculateCombinedOffDefStat.
    Score {
        primary: (x[0] - b[0]) / b[0],
        defence: (x[1] - b[1]) / 3000f64.max(b[7])
            + (x[2] - b[2]) / 10000f64.max(b[2])
            + (x[3] - b[3]) / 3000f64.max(b[3])
            + (x[4] - b[4]) / 10000f64.max(b[4])
            + (x[5] - b[5]) / 500.
            + (x[6] - b[6]) / 1000.,
    }
}

type Reply = Result<(usize, Score), String>;
struct Batch {
    xml: Vec<u8>,
    stat: i32,
    base: [f64; 8],
    width: usize,
    ids: Vec<i32>,
    offsets: Vec<u32>,
    // Whether a worker has taken the candidate
    taken: Vec<AtomicBool>,
    // Workers that have loaded the build
    loaded: AtomicUsize,
    cancelled: Arc<AtomicBool>,
    tx: mpsc::Sender<Reply>,
}
impl Batch {
    /// The candidates of the worker's own lane, then what is left of the others from their ends, so
    /// that nobody waits for a worker that loads or runs slower.
    fn order(&self, lane: usize, stride: usize) -> impl Iterator<Item = usize> + '_ {
        let count = self.taken.len();
        let others =
            (1..stride).flat_map(move |step| ((lane + step) % stride..count).step_by(stride).rev());
        (lane..count)
            .step_by(stride)
            .chain(others)
            .filter(|&i| !self.taken[i].swap(true, Ordering::Relaxed))
    }

    fn run(&self, worker: &lua::Worker, lane: usize, stride: usize) -> Result<(), String> {
        worker.load(&self.xml, self.stat, self.width, self.base)?;
        self.loaded.fetch_add(1, Ordering::Relaxed);
        // With the strict checks nobody takes over the work of a worker that may still fail to load, which
        // would hide the failure.
        while lua::strict()
            && self.loaded.load(Ordering::Relaxed) < stride.min(self.taken.len())
            && !self.cancelled.load(Ordering::Relaxed)
        {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // Keep each node on its original worker when only the ranking stat changes.
        for i in self.order(lane, stride) {
            if self.cancelled.load(Ordering::Relaxed) {
                break;
            }
            let range = self.offsets[i] as usize..self.offsets[i + 1] as usize;
            let x = worker.calculate(&self.ids[range], self.width)?;
            if self
                .tx
                .send(Ok((i, score(x, self.base, self.width))))
                .is_err()
            {
                break;
            }
        }
        Ok(())
    }
}

enum Lane {
    Power(Arc<Batch>, usize, usize),
    Search(Arc<search::Search>),
}

impl Lane {
    fn cancelled(&self) -> bool {
        match self {
            Self::Power(batch, ..) => batch.cancelled.load(Ordering::Relaxed),
            Self::Search(search) => search.cancelled(),
        }
    }

    fn run(&self, worker: &lua::Worker) -> Result<(), String> {
        match self {
            Self::Power(batch, lane, stride) => batch.run(worker, *lane, *stride),
            Self::Search(search) => search.run(worker),
        }
    }

    fn fail(self, error: String) {
        match self {
            Self::Power(batch, ..) => {
                let _ = batch.tx.send(Err(error));
            }
            Self::Search(search) => search.fail(error),
        }
    }
}

// Keep room for a ranking and a search while the current calculation drains.
// Repeated edits replace cancelled work even during a slow XML reload.
#[derive(Default)]
struct Pending {
    jobs: Mutex<std::collections::VecDeque<Lane>>,
    ready: Condvar,
}

// Only the receiving thread keeps the queue alive between submissions.
// If it exits, queued lanes drop their reply senders and polling sees EOF.
struct Submit(std::sync::Weak<Pending>);

impl Submit {
    fn try_send(&self, job: Lane) -> Result<(), ()> {
        let queue = self.0.upgrade().ok_or(())?;
        let mut jobs = queue.jobs.lock().map_err(|_| ())?;
        jobs.retain(|pending| !pending.cancelled());
        if jobs.len() >= 2 {
            return Err(());
        }
        jobs.push_back(job);
        queue.ready.notify_one();
        Ok(())
    }
}

impl Pending {
    /// The next job. Until there is one, idle does a little work at a time and returns whether more is left.
    fn next(&self, mut idle: impl FnMut() -> bool) -> Option<Lane> {
        loop {
            if let Some(job) = self.jobs.lock().ok()?.pop_front() {
                return Some(job);
            }
            if !idle() {
                break;
            }
        }
        let jobs = self.jobs.lock().ok()?;
        self.ready
            .wait_while(jobs, |queue| queue.is_empty())
            .ok()?
            .pop_front()
    }
}

fn pool(count: usize) -> &'static [Submit] {
    static POOL: OnceLock<Vec<Submit>> = OnceLock::new();
    POOL.get_or_init(|| {
        // LuaJIT can unload FFI libraries on GC or F5. Keep worker code mapped
        // for the process lifetime, even between independent UI states.
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleHandleExW(flags: u32, address: *const u16, module: *mut usize) -> i32;
        }
        let mut handle = 0;
        if unsafe { GetModuleHandleExW(0x5, pob_start as *const u16, &mut handle) } == 0 {
            return vec![];
        }
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        (0..count.min(cores))
            .filter_map(|_| {
                let rx = Arc::new(Pending::default());
                let tx = Submit(Arc::downgrade(&rx));
                std::thread::Builder::new()
                    .stack_size(8 << 20)
                    .spawn(move || {
                        let mut worker = Some(lua::Worker::new());
                        while let Some(job) = rx
                            .next(|| matches!(&mut worker, Some(Ok(state)) if state.collect_some()))
                        {
                            if job.cancelled() {
                                continue;
                            }
                            let result = match worker.get_or_insert_with(lua::Worker::new) {
                                Ok(state) => job.run(state),
                                Err(e) => Err(e.clone()),
                            };
                            if let Err(e) = result {
                                worker = None;
                                job.fail(e);
                            }
                        }
                    })
                    .ok()?;
                Some(tx)
            })
            .collect()
    })
}

pub struct Request {
    cancelled: Arc<AtomicBool>,
    rx: mpsc::Receiver<Reply>,
    completed: usize,
    count: usize,
}

// Begin loading game data on the worker threads while the user edits the build.
#[unsafe(no_mangle)]
pub extern "C" fn pob_prepare_v1(threads: usize) {
    pool(threads);
}

/// # Safety
/// Caller supplies readable XML, eight doubles, signed node IDs and count+1
/// offsets into those IDs. A null offsets pointer denotes single-node jobs.
/// Release the returned handle once with pob_drop.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_start(
    xml: *const u8,
    len: usize,
    stat: i32,
    base: *const f64,
    width: usize,
    ids: *const i32,
    offsets: *const u32,
    count: usize,
    threads: usize,
) -> *mut Request {
    if !matches!(width, 1 | 8) || count == 0 || count > i32::MAX as usize {
        return std::ptr::null_mut();
    }
    let offsets: Vec<u32> = if offsets.is_null() {
        (0..=count as u32).collect()
    } else {
        unsafe { std::slice::from_raw_parts(offsets, count + 1) }.to_vec()
    };
    if offsets[0] != 0 || offsets.windows(2).any(|pair| pair[0] >= pair[1]) {
        return std::ptr::null_mut();
    }
    // One reply per input and one per failed lane. The other lanes finish what a failed one has not
    // started, so a poll that has all scores may never see its error.
    // Never block a worker waiting for the UI to poll another request.
    let (tx, rx) = mpsc::channel();
    let batch = Arc::new(Batch {
        xml: unsafe { std::slice::from_raw_parts(xml, len) }.to_vec(),
        stat,
        base: unsafe { base.cast::<[f64; 8]>().read() },
        width,
        ids: unsafe { std::slice::from_raw_parts(ids, offsets[count] as usize) }.to_vec(),
        offsets,
        taken: (0..count).map(|_| AtomicBool::new(false)).collect(),
        loaded: AtomicUsize::new(0),
        cancelled: Arc::new(AtomicBool::new(false)),
        tx,
    });
    let workers = pool(threads);
    if workers.is_empty() {
        return std::ptr::null_mut();
    }
    for (lane, worker) in workers.iter().take(count).enumerate() {
        if worker
            .try_send(Lane::Power(batch.clone(), lane, workers.len()))
            .is_err()
        {
            batch.cancelled.store(true, Ordering::Relaxed);
            return std::ptr::null_mut();
        }
    }
    Box::into_raw(Box::new(Request {
        cancelled: batch.cancelled.clone(),
        rx,
        completed: 0,
        count,
    }))
}

/// # Safety
/// Use a live exclusive request, the same count-sized output on each poll,
/// and a writable 1024-byte error buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_poll(req: *mut Request, out: *mut Score, error: *mut c_char) -> i32 {
    let req = unsafe { &mut *req };
    while req.completed < req.count {
        let reply = match req.rx.try_recv() {
            Ok(reply) => reply,
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("A Node Power worker stopped before completing the request".into())
            }
        };
        match reply {
            Ok((i, value)) => {
                unsafe { out.add(i).write(value) };
                req.completed += 1;
            }
            Err(e) => {
                let n = e.len().min(1023);
                unsafe {
                    std::ptr::copy_nonoverlapping(e.as_ptr(), error.cast(), n);
                    error.add(n).write(0);
                }
                return -1;
            }
        }
    }
    req.completed as i32
}

/// # Safety
/// Handle must come from pob_start and cannot be reused.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pob_drop(req: *mut Request) {
    let req = unsafe { Box::from_raw(req) };
    req.cancelled.store(true, Ordering::Relaxed);
}
