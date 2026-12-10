//! RiverMind Poker's Node addon (P9.3a): serving-bundle files mapped into the
//! web server instead of read into memory of its own, and (P5.8) the
//! searching heads-up bot, the Rust core's own, for the server to play.
//!
//! `map(path)` returns an `ArrayBuffer` over the file, mapped copy-on-write
//! (`MAP_PRIVATE`). Its pages are the page cache's, so the live server, a
//! release candidate beside it and the next restart share one copy, and the
//! kernel may drop them under memory pressure and read them back, as it cannot
//! with private memory. A write through the buffer would copy only the page it
//! touches and never reach the file; the bots never write. The caller hashes
//! every byte before trusting it (`loadBundle` in `web/src/lib/server/bots/bundle.ts`).
//!
//! `searchOpen(bundle, settings)` makes one table's searching bot
//! (`rivermind_core::serve`), `searchAct(bot, request)` decides on a bounded
//! worker pool capped well below systemd `TasksMax=128` (`P12.3`) and settles a
//! promise with the answer, so a search of a second or more never holds up the
//! server's event loop, and `searchNewHand(bot)` starts a hand. Requests and
//! answers are JSON (`serve.rs`); a panic in the core rejects the promise and
//! never reaches Node.
//!
//! The binding is Node-API's C interface, written out by hand: a few functions
//! need no framework, and Node-API's ABI is stable across Node versions.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use memmap2::{MmapMut, MmapOptions};
use rivermind_core::coach_solver;
use rivermind_core::serve::{ServedBot, ServedCoach, ServedLifelike, ServedMultiwaySearch, ServedSearch};

/// Default upper cap on worker threads in the addon pool, kept well below
/// systemd's `TasksMax=128` (`deploy/rivermind-poker-web.service`) even with
/// Node's V8/libuv threads and any per-solve helper threads (`P12.3`).
pub const DEFAULT_MAX_WORKERS: usize = 8;
/// Hard ceiling even when overridden via `RIVERMIND_NATIVE_WORKERS`.
pub const HARD_MAX_WORKERS: usize = 16;
/// Maximum queued async bot decisions before failing fast without blocking Node.
pub const DEFAULT_MAX_PENDING: usize = 512;

type Job = Box<dyn FnOnce() + Send + 'static>;

/// Why an async bot decision could not be queued onto the bounded worker pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitError {
    Full,
    Closed,
}

impl SubmitError {
    pub fn message(self) -> &'static str {
        match self {
            SubmitError::Full => "bot worker queue is full",
            SubmitError::Closed => "bot worker pool is closed",
        }
    }
}

struct QueueState {
    jobs: VecDeque<Job>,
    closed: bool,
    max_pending: usize,
}

/// Bounded OS-thread worker pool for off-event-loop bot decisions (`P12.3`).
/// Never spawns a thread per turn and never blocks the Node.js event loop.
pub struct WorkerPool {
    shared: Arc<(Mutex<QueueState>, Condvar)>,
    workers: Vec<JoinHandle<()>>,
}

impl WorkerPool {
    /// Start a bounded pool with `workers` threads (clamped to `1..=HARD_MAX_WORKERS`)
    /// and a bounded queue of `max_pending` waiting jobs.
    pub fn new(workers: usize, max_pending: usize) -> io::Result<WorkerPool> {
        let count = workers.clamp(1, HARD_MAX_WORKERS);
        let shared = Arc::new((
            Mutex::new(QueueState { jobs: VecDeque::new(), closed: false, max_pending: max_pending.max(1) }),
            Condvar::new(),
        ));
        let mut handles = Vec::with_capacity(count);
        let mut last_err = None;
        for idx in 0..count {
            let worker_shared = Arc::clone(&shared);
            match std::thread::Builder::new().name(format!("rivermind-worker-{idx}")).spawn(move || {
                loop {
                    let job = {
                        let (lock, cond) = &*worker_shared;
                        let mut state = lock.lock().unwrap_or_else(|p| p.into_inner());
                        while state.jobs.is_empty() && !state.closed {
                            state = cond.wait(state).unwrap_or_else(|p| p.into_inner());
                        }
                        match state.jobs.pop_front() {
                            Some(job) => job,
                            None => break,
                        }
                    };
                    // Keep the worker alive even if a job panics unexpectedly.
                    let _ = catch_unwind(AssertUnwindSafe(job));
                }
            }) {
                Ok(handle) => handles.push(handle),
                Err(err) => {
                    last_err = Some(err);
                    break;
                }
            }
        }
        if handles.is_empty() {
            return Err(last_err.unwrap_or_else(|| io::Error::other("cannot start bot worker threads")));
        }
        Ok(WorkerPool { shared, workers: handles })
    }

    /// Number of OS threads owned by this pool.
    pub fn worker_count(&self) -> usize {
        self.workers.len()
    }

    /// Enqueue a job without blocking. If the queue is full or closed, `job` is
    /// dropped immediately (releasing any attached RAII guards) and an error is returned.
    pub fn try_submit<F>(&self, job: F) -> Result<(), SubmitError>
    where
        F: FnOnce() + Send + 'static,
    {
        let (lock, cond) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|p| p.into_inner());
        if state.closed {
            return Err(SubmitError::Closed);
        }
        if state.jobs.len() >= state.max_pending {
            return Err(SubmitError::Full);
        }
        state.jobs.push_back(Box::new(job));
        cond.notify_one();
        Ok(())
    }
}

impl Drop for WorkerPool {
    fn drop(&mut self) {
        {
            let (lock, cond) = &*self.shared;
            let mut state = lock.lock().unwrap_or_else(|p| p.into_inner());
            state.closed = true;
            cond.notify_all();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

/// Choose the process worker-pool size from `RIVERMIND_NATIVE_WORKERS` or CPU
/// parallelism, always clamped strictly below systemd `TasksMax=128`.
pub fn default_worker_count() -> usize {
    if let Ok(raw) = std::env::var("RIVERMIND_NATIVE_WORKERS")
        && let Ok(n) = raw.trim().parse::<usize>()
    {
        return n.clamp(1, HARD_MAX_WORKERS);
    }
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, DEFAULT_MAX_WORKERS)
}

#[cfg(not(test))]
fn shared_worker_pool() -> Result<Arc<WorkerPool>, String> {
    static POOL: Mutex<Option<Arc<WorkerPool>>> = Mutex::new(None);
    let mut slot = POOL.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(pool) = slot.as_ref() {
        return Ok(Arc::clone(pool));
    }
    let pool = Arc::new(
        WorkerPool::new(default_worker_count(), DEFAULT_MAX_PENDING)
            .map_err(|e| format!("cannot start bot worker pool: {e}"))?,
    );
    *slot = Some(Arc::clone(&pool));
    Ok(pool)
}

/// Map a whole file copy-on-write. An empty file has no mapping (`None`).
pub fn map_file(path: &Path) -> io::Result<Option<MmapMut>> {
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Ok(None);
    }
    // Never `populate` (MAP_POPULATE): on a private writable mapping Linux
    // pre-faults with writes, which copies every page and shares none.
    // SAFETY: the bundles are root-owned files nobody changes while they are
    // served; a truncated file would fault, never be read wrong. Every byte is
    // hashed against the manifest before it is used.
    let map = unsafe { MmapOptions::new().map_copy(&file)? };
    Ok(Some(map))
}

/// One decision of a table's searching bot: its answer, or why there is none.
/// A bot decides one request at a time; a panic is an error, and the bot it
/// left behind starts afresh at its next hand.
pub fn decide(bot: &Mutex<ServedSearch>, request: &str) -> Result<String, String> {
    let mut bot = bot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match catch_unwind(AssertUnwindSafe(|| bot.act_json(request))) {
        Ok(answer) => answer,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(format!("the search failed: {what}"))
        }
    }
}

/// One decision of a table's `RiverMind Lifelike` (`piKL`) bot (P10.4): its
/// answer, or why there is none, with panics isolated from Node.
pub fn decide_lifelike(bot: &Mutex<ServedLifelike>, request: &str) -> Result<String, String> {
    let mut bot = bot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match catch_unwind(AssertUnwindSafe(|| bot.act_json(request))) {
        Ok(answer) => answer,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(format!("lifelike failed: {what}"))
        }
    }
}

/// One decision of a table's multiway searching bot (P9.14): its answer, or
/// why there is none, with panics isolated from Node.
pub fn decide_multiway_search(bot: &Mutex<ServedMultiwaySearch>, request: &str) -> Result<String, String> {
    let mut bot = bot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match catch_unwind(AssertUnwindSafe(|| bot.act_json(request))) {
        Ok(answer) => answer,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(format!("multiway search failed: {what}"))
        }
    }
}

/// One decision of a unified `ServedBot` (P17.1: `random`, `calling_station`,
/// `heuristic`/`easy`, `heuristic_v1`, `medium`, `hard`, `lifelike`), with
/// panics isolated from Node.
pub fn decide_bot(bot: &Mutex<ServedBot>, request: &str) -> Result<String, String> {
    let mut bot = bot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match catch_unwind(AssertUnwindSafe(|| bot.act_json(request))) {
        Ok(answer) => answer,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(format!("bot decision failed: {what}"))
        }
    }
}

/// Blueprint & solver-backed single-decision coaching via `ServedCoach` (P17.1),
/// with panics isolated from Node.
pub fn coach_analyze_decision(coach: &ServedCoach, request: &str) -> Result<String, String> {
    match catch_unwind(AssertUnwindSafe(|| coach.analyze_decision_json(request))) {
        Ok(answer) => answer,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(format!("coach decision failed: {what}"))
        }
    }
}

/// Full hand coaching replay via `ServedCoach` (P17.1), with panics isolated from Node.
pub fn coach_analyze_hand(coach: &ServedCoach, request: &str) -> Result<String, String> {
    match catch_unwind(AssertUnwindSafe(|| coach.analyze_hand_json(request))) {
        Ok(answer) => answer,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(format!("coach hand analysis failed: {what}"))
        }
    }
}

/// Bounded exact post-hand postflop coaching solve via `rivermind-solver` (P15.3),
/// with panics isolated from Node.
pub fn coach_solve_postflop(request: &str) -> Result<String, String> {
    match catch_unwind(AssertUnwindSafe(|| coach_solver::solve_postflop_json(request))) {
        Ok(answer) => answer,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(format!("postflop coach solve failed: {what}"))
        }
    }
}

/// PHH / PokerStars hand history parser via `rivermind-solver` (P15.3),
/// with panics isolated from Node.
pub fn parse_hand_history(input: &str) -> Result<String, String> {
    match catch_unwind(AssertUnwindSafe(|| coach_solver::parse_hand_history_json(input))) {
        Ok(answer) => answer,
        Err(panic) => {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(format!("hand history parse failed: {what}"))
        }
    }
}

// The Node-API binding. Left out of the test build, which has no Node to link against.
#[cfg(not(test))]
mod node {
    use super::{
        ServedBot, ServedCoach, ServedLifelike, ServedMultiwaySearch, ServedSearch, coach_analyze_decision,
        coach_analyze_hand, coach_solve_postflop, decide, decide_bot, decide_lifelike, decide_multiway_search,
        map_file, parse_hand_history, shared_worker_pool,
    };
    use memmap2::MmapMut;
    use std::ffi::{CString, c_char, c_void};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::Path;
    use std::ptr;
    use std::sync::{Arc, Mutex};

    type Env = *mut c_void;
    type Value = *mut c_void;
    type CallbackInfo = *mut c_void;
    type Deferred = *mut c_void;
    type ThreadsafeFunction = *mut c_void;
    type Status = i32;
    type Finalize = unsafe extern "C" fn(env: Env, data: *mut c_void, hint: *mut c_void);
    type Callback = unsafe extern "C" fn(env: Env, info: CallbackInfo) -> Value;
    type CallJs = unsafe extern "C" fn(env: Env, js_callback: Value, context: *mut c_void, data: *mut c_void);

    const OK: Status = 0;
    /// `napi_tsfn_blocking`, and `napi_tsfn_release`.
    const TSFN_BLOCKING: i32 = 1;
    const TSFN_RELEASE: i32 = 0;

    // Node's own symbols (node_api.h), resolved when Node loads the addon.
    unsafe extern "C" {
        fn napi_get_cb_info(
            env: Env,
            info: CallbackInfo,
            argc: *mut usize,
            argv: *mut Value,
            this: *mut Value,
            data: *mut *mut c_void,
        ) -> Status;
        fn napi_get_value_string_utf8(
            env: Env,
            value: Value,
            buf: *mut c_char,
            size: usize,
            result: *mut usize,
        ) -> Status;
        fn napi_create_string_utf8(env: Env, string: *const c_char, length: usize, result: *mut Value) -> Status;
        fn napi_create_external_arraybuffer(
            env: Env,
            data: *mut c_void,
            length: usize,
            finalize: Option<Finalize>,
            hint: *mut c_void,
            result: *mut Value,
        ) -> Status;
        fn napi_create_arraybuffer(env: Env, length: usize, data: *mut *mut c_void, result: *mut Value) -> Status;
        fn napi_create_external(
            env: Env,
            data: *mut c_void,
            finalize: Option<Finalize>,
            hint: *mut c_void,
            result: *mut Value,
        ) -> Status;
        fn napi_get_value_external(env: Env, value: Value, result: *mut *mut c_void) -> Status;
        fn napi_get_undefined(env: Env, result: *mut Value) -> Status;
        fn napi_create_promise(env: Env, deferred: *mut Deferred, promise: *mut Value) -> Status;
        fn napi_resolve_deferred(env: Env, deferred: Deferred, resolution: Value) -> Status;
        fn napi_reject_deferred(env: Env, deferred: Deferred, rejection: Value) -> Status;
        fn napi_create_error(env: Env, code: Value, message: Value, result: *mut Value) -> Status;
        fn napi_create_threadsafe_function(
            env: Env,
            func: Value,
            async_resource: Value,
            async_resource_name: Value,
            max_queue_size: usize,
            initial_thread_count: usize,
            thread_finalize_data: *mut c_void,
            thread_finalize_cb: Option<Finalize>,
            context: *mut c_void,
            call_js_cb: Option<CallJs>,
            result: *mut ThreadsafeFunction,
        ) -> Status;
        fn napi_call_threadsafe_function(function: ThreadsafeFunction, data: *mut c_void, mode: i32) -> Status;
        fn napi_release_threadsafe_function(function: ThreadsafeFunction, mode: i32) -> Status;
        fn napi_create_function(
            env: Env,
            name: *const c_char,
            length: usize,
            callback: Callback,
            data: *mut c_void,
            result: *mut Value,
        ) -> Status;
        fn napi_set_named_property(env: Env, object: Value, name: *const c_char, value: Value) -> Status;
        fn napi_throw_error(env: Env, code: *const c_char, message: *const c_char) -> Status;
    }

    /// Throw a JavaScript `Error` and return no value.
    unsafe fn throw(env: Env, message: &str) -> Value {
        let message = CString::new(message.replace('\0', " ")).unwrap_or_default();
        // SAFETY: env is the live environment of this call; both strings are C strings.
        unsafe { napi_throw_error(env, ptr::null(), message.as_ptr()) };
        ptr::null_mut()
    }

    /// A JavaScript string of `text`.
    unsafe fn string(env: Env, text: &str) -> Result<Value, &'static str> {
        let mut out: Value = ptr::null_mut();
        // SAFETY: the bytes are valid UTF-8 for their length.
        if unsafe { napi_create_string_utf8(env, text.as_ptr().cast(), text.len(), &mut out) } != OK {
            return Err("cannot make a string");
        }
        Ok(out)
    }

    /// The call's first `N` arguments.
    unsafe fn arguments<const N: usize>(env: Env, info: CallbackInfo) -> Result<[Value; N], &'static str> {
        let mut argc = N;
        let mut argv: [Value; N] = [ptr::null_mut(); N];
        // SAFETY: argv has room for argc values.
        let status =
            unsafe { napi_get_cb_info(env, info, &mut argc, argv.as_mut_ptr(), ptr::null_mut(), ptr::null_mut()) };
        if status != OK || argc < N {
            return Err("too few arguments");
        }
        Ok(argv)
    }

    /// A string argument, as UTF-8.
    unsafe fn string_value(env: Env, value: Value) -> Result<String, &'static str> {
        let mut length = 0usize;
        // SAFETY: a null buffer asks only for the length.
        if unsafe { napi_get_value_string_utf8(env, value, ptr::null_mut(), 0, &mut length) } != OK {
            return Err("an argument must be a string");
        }
        let mut bytes = vec![0u8; length + 1];
        let mut written = 0usize;
        // SAFETY: bytes has length + 1 bytes, room for the string and its NUL.
        let status =
            unsafe { napi_get_value_string_utf8(env, value, bytes.as_mut_ptr().cast(), bytes.len(), &mut written) };
        if status != OK {
            return Err("cannot read a string argument");
        }
        bytes.truncate(written);
        String::from_utf8(bytes).map_err(|_| "a string argument must be UTF-8")
    }

    /// Unmap a file once JavaScript holds no view of its buffer.
    unsafe extern "C" fn release(_env: Env, _data: *mut c_void, hint: *mut c_void) {
        // SAFETY: hint is the Box made in `map` and is released once, here.
        drop(unsafe { Box::from_raw(hint.cast::<MmapMut>()) });
    }

    /// `map(path: string): ArrayBuffer`.
    unsafe extern "C" fn map(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let path = match unsafe { arguments::<1>(env, info) }.and_then(|[path]| unsafe { string_value(env, path) }) {
            Ok(path) => path,
            Err(message) => return unsafe { throw(env, &format!("map(path): {message}")) },
        };
        let mut result: Value = ptr::null_mut();
        match map_file(Path::new(&path)) {
            Err(error) => unsafe { throw(env, &format!("cannot map {path}: {error}")) },
            Ok(None) => {
                let mut data: *mut c_void = ptr::null_mut();
                // SAFETY: a fresh, empty buffer.
                if unsafe { napi_create_arraybuffer(env, 0, &mut data, &mut result) } != OK {
                    return unsafe { throw(env, "cannot make an empty buffer") };
                }
                result
            }
            Ok(Some(mut map)) => {
                let data = map.as_mut_ptr().cast::<c_void>();
                let length = map.len();
                let hint = Box::into_raw(Box::new(map));
                // SAFETY: the mapping lives in the Box until `release` drops it, after
                // the buffer is collected; moving the Box does not move the pages.
                let status = unsafe {
                    napi_create_external_arraybuffer(env, data, length, Some(release), hint.cast(), &mut result)
                };
                if status != OK {
                    // SAFETY: Node did not take the Box, so it is still ours.
                    drop(unsafe { Box::from_raw(hint) });
                    return unsafe { throw(env, "this Node cannot hold an external buffer") };
                }
                result
            }
        }
    }

    /// A table's bot, shared by JavaScript's handle and the threads deciding for it.
    type SearchBot = Arc<Mutex<ServedSearch>>;
    type LifelikeBot = Arc<Mutex<ServedLifelike>>;
    type MultiwaySearchBot = Arc<Mutex<ServedMultiwaySearch>>;
    type UnifiedBot = Arc<Mutex<ServedBot>>;
    type CoachHandle = Arc<ServedCoach>;

    /// Tagged wrapper for every external handle this addon creates, preventing
    /// any type confusion between bot, search, multiway-search, lifelike and coach handles.
    enum ExternalHandle {
        Search(SearchBot),
        Lifelike(LifelikeBot),
        MultiwaySearch(MultiwaySearchBot),
        Bot(UnifiedBot),
        Coach(CoachHandle),
    }

    /// Drop JavaScript's share of a handle once it is collected.
    unsafe extern "C" fn release_handle(_env: Env, data: *mut c_void, _hint: *mut c_void) {
        // SAFETY: data is the Box made in `search_open`, `lifelike_open` or `multiway_search_open`, released once, here.
        drop(unsafe { Box::from_raw(data.cast::<ExternalHandle>()) });
    }

    /// The searching bot a handle holds.
    unsafe fn bot_value(env: Env, value: Value) -> Result<SearchBot, &'static str> {
        let mut data: *mut c_void = ptr::null_mut();
        // SAFETY: a value that is not an external fails the call.
        if unsafe { napi_get_value_external(env, value, &mut data) } != OK || data.is_null() {
            return Err("not a searching bot");
        }
        // SAFETY: every external this addon makes holds an `ExternalHandle`.
        match unsafe { &*data.cast::<ExternalHandle>() } {
            ExternalHandle::Search(bot) => Ok(Arc::clone(bot)),
            _ => Err("not a searching bot"),
        }
    }

    /// The lifelike bot a handle holds.
    unsafe fn lifelike_value(env: Env, value: Value) -> Result<LifelikeBot, &'static str> {
        let mut data: *mut c_void = ptr::null_mut();
        // SAFETY: a value that is not an external fails the call.
        if unsafe { napi_get_value_external(env, value, &mut data) } != OK || data.is_null() {
            return Err("not a lifelike bot");
        }
        // SAFETY: every external this addon makes holds an `ExternalHandle`.
        match unsafe { &*data.cast::<ExternalHandle>() } {
            ExternalHandle::Lifelike(bot) => Ok(Arc::clone(bot)),
            _ => Err("not a lifelike bot"),
        }
    }

    /// The multiway searching bot a handle holds.
    unsafe fn multiway_search_value(env: Env, value: Value) -> Result<MultiwaySearchBot, &'static str> {
        let mut data: *mut c_void = ptr::null_mut();
        // SAFETY: a value that is not an external fails the call.
        if unsafe { napi_get_value_external(env, value, &mut data) } != OK || data.is_null() {
            return Err("not a multiway searching bot");
        }
        // SAFETY: every external this addon makes holds an `ExternalHandle`.
        match unsafe { &*data.cast::<ExternalHandle>() } {
            ExternalHandle::MultiwaySearch(bot) => Ok(Arc::clone(bot)),
            _ => Err("not a multiway searching bot"),
        }
    }

    /// The unified bot a handle holds (`P17.1`).
    unsafe fn unified_bot_value(env: Env, value: Value) -> Result<UnifiedBot, &'static str> {
        let mut data: *mut c_void = ptr::null_mut();
        // SAFETY: a value that is not an external fails the call.
        if unsafe { napi_get_value_external(env, value, &mut data) } != OK || data.is_null() {
            return Err("not a unified bot");
        }
        // SAFETY: every external this addon makes holds an `ExternalHandle`.
        match unsafe { &*data.cast::<ExternalHandle>() } {
            ExternalHandle::Bot(bot) => Ok(Arc::clone(bot)),
            _ => Err("not a unified bot"),
        }
    }

    /// The coach a handle holds (`P17.1`).
    unsafe fn coach_value(env: Env, value: Value) -> Result<CoachHandle, &'static str> {
        let mut data: *mut c_void = ptr::null_mut();
        // SAFETY: a value that is not an external fails the call.
        if unsafe { napi_get_value_external(env, value, &mut data) } != OK || data.is_null() {
            return Err("not a coach");
        }
        // SAFETY: every external this addon makes holds an `ExternalHandle`.
        match unsafe { &*data.cast::<ExternalHandle>() } {
            ExternalHandle::Coach(coach) => Ok(Arc::clone(coach)),
            _ => Err("not a coach"),
        }
    }

    /// `searchOpen(bundle: string, settings: string): object`, a handle on one table's bot.
    unsafe extern "C" fn search_open(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let args = unsafe { arguments::<2>(env, info) }
            .and_then(|[b, s]| Ok((unsafe { string_value(env, b) }?, unsafe { string_value(env, s) }?)));
        let (bundle, settings) = match args {
            Ok(args) => args,
            Err(message) => return unsafe { throw(env, &format!("searchOpen(bundle, settings): {message}")) },
        };
        let bot = match ServedSearch::open(Path::new(&bundle), &settings) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &message) },
        };
        let data = Box::into_raw(Box::new(ExternalHandle::Search(Arc::new(Mutex::new(bot)))));
        let mut result: Value = ptr::null_mut();
        // SAFETY: Node holds the Box until it calls `release_handle`.
        if unsafe { napi_create_external(env, data.cast(), Some(release_handle), ptr::null_mut(), &mut result) } != OK {
            // SAFETY: Node did not take the Box.
            drop(unsafe { Box::from_raw(data) });
            return unsafe { throw(env, "cannot make a handle") };
        }
        result
    }

    /// `searchDescribe(bot): string`, the bot's settings as JSON.
    unsafe extern "C" fn search_describe(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let bot = match unsafe { arguments::<1>(env, info) }.and_then(|[b]| unsafe { bot_value(env, b) }) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &format!("searchDescribe(bot): {message}")) },
        };
        let text = bot.lock().unwrap_or_else(|p| p.into_inner()).describe().to_string();
        // SAFETY: env is this call's.
        unsafe { string(env, &text) }.unwrap_or_else(|message| unsafe { throw(env, message) })
    }

    /// `searchNewHand(bot): undefined`.
    unsafe extern "C" fn search_new_hand(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let bot = match unsafe { arguments::<1>(env, info) }.and_then(|[b]| unsafe { bot_value(env, b) }) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &format!("searchNewHand(bot): {message}")) },
        };
        bot.lock().unwrap_or_else(|p| p.into_inner()).new_hand();
        let mut undefined: Value = ptr::null_mut();
        // SAFETY: env is this call's.
        unsafe { napi_get_undefined(env, &mut undefined) };
        undefined
    }

    /// What a deciding thread hands back to the event loop.
    struct Settled {
        deferred: Deferred,
        answer: Result<String, String>,
    }

    /// The pointers a worker carries. Node-API lets any thread call or release
    /// a threadsafe function; the deferred is only touched again on the loop.
    /// Dropping `Pending` without calling `finish` always releases the TSFN so
    /// no error path or panic can leak it or keep Node's event loop alive.
    struct Pending {
        function: ThreadsafeFunction,
        deferred: Deferred,
    }
    // SAFETY: see above; `deferred` is never dereferenced off the event loop.
    unsafe impl Send for Pending {}

    impl Pending {
        /// Deliver `answer` to the event loop and release the threadsafe function.
        fn finish(self, answer: Result<String, String>) {
            let function = self.function;
            let deferred = self.deferred;
            // Suppress `Drop` so `napi_release_threadsafe_function` runs exactly once.
            std::mem::forget(self);
            let settled = Box::into_raw(Box::new(Settled { deferred, answer }));
            // SAFETY: `function` is live with refcount 1 until released just after.
            let status = unsafe { napi_call_threadsafe_function(function, settled.cast(), TSFN_BLOCKING) };
            if status != OK {
                // `settle` will not run (e.g., Node is shutting down); reclaim `settled`.
                // SAFETY: Node did not accept `settled`.
                drop(unsafe { Box::from_raw(settled) });
            }
            // SAFETY: release our single thread reference regardless of `status`.
            unsafe {
                napi_release_threadsafe_function(function, TSFN_RELEASE);
            }
        }
    }

    impl Drop for Pending {
        fn drop(&mut self) {
            // SAFETY: `function` was created with initial_thread_count = 1 and
            // `finish` did not consume it.
            unsafe {
                napi_release_threadsafe_function(self.function, TSFN_RELEASE);
            }
        }
    }

    /// Run `work` on the bounded worker pool and settle a Promise on the event loop.
    /// Every error path releases the `napi_threadsafe_function` cleanly.
    unsafe fn dispatch_async<F>(env: Env, resource_name: &str, work: F) -> Value
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        let mut deferred: Deferred = ptr::null_mut();
        let mut promise: Value = ptr::null_mut();
        let mut function: ThreadsafeFunction = ptr::null_mut();
        // SAFETY: env is this call's; the name is a JavaScript string.
        unsafe {
            if napi_create_promise(env, &mut deferred, &mut promise) != OK {
                return throw(env, "cannot make a promise");
            }
            let Ok(name) = string(env, resource_name) else {
                return throw(env, "cannot name the async decision");
            };
            let status = napi_create_threadsafe_function(
                env,
                ptr::null_mut(),
                ptr::null_mut(),
                name,
                0,
                1,
                ptr::null_mut(),
                None,
                ptr::null_mut(),
                Some(settle),
                &mut function,
            );
            if status != OK {
                return throw(env, "cannot reach the event loop from a thread");
            }
        }
        let pending = Pending { function, deferred };
        let pool = match shared_worker_pool() {
            Ok(pool) => pool,
            Err(message) => {
                drop(pending);
                return unsafe { throw(env, &message) };
            }
        };
        let submitted = pool.try_submit(move || {
            let pending = pending;
            let answer = match catch_unwind(AssertUnwindSafe(work)) {
                Ok(answer) => answer,
                Err(_) => Err("the bot worker panicked".into()),
            };
            pending.finish(answer);
        });
        if let Err(err) = submitted {
            // The closure (and its `pending` guard) was dropped before running,
            // releasing the threadsafe function automatically.
            return unsafe { throw(env, err.message()) };
        }
        promise
    }

    /// On the event loop: settle a decision's promise.
    unsafe extern "C" fn settle(env: Env, _js_callback: Value, _context: *mut c_void, data: *mut c_void) {
        // SAFETY: data is the Box a deciding thread made, settled once, here.
        let settled = unsafe { Box::from_raw(data.cast::<Settled>()) };
        if env.is_null() {
            return; // Node is shutting down; nobody waits for the answer.
        }
        // SAFETY: env is the loop's, live during this call.
        unsafe {
            match settled.answer {
                Ok(text) => {
                    if let Ok(value) = string(env, &text) {
                        napi_resolve_deferred(env, settled.deferred, value);
                    }
                }
                Err(text) => {
                    let mut error: Value = ptr::null_mut();
                    if let Ok(message) = string(env, &text)
                        && napi_create_error(env, ptr::null_mut(), message, &mut error) == OK
                    {
                        napi_reject_deferred(env, settled.deferred, error);
                    }
                }
            }
        }
    }

    /// `searchAct(bot, request: string): Promise<string>`, decided on the bounded worker pool.
    unsafe extern "C" fn search_act(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let args = unsafe { arguments::<2>(env, info) }
            .and_then(|[b, r]| Ok((unsafe { bot_value(env, b) }?, unsafe { string_value(env, r) }?)));
        let (bot, request) = match args {
            Ok(args) => args,
            Err(message) => return unsafe { throw(env, &format!("searchAct(bot, request): {message}")) },
        };
        // SAFETY: env is this call's.
        unsafe { dispatch_async(env, "rivermind-search", move || decide(&bot, &request)) }
    }

    /// `lifelikeOpen(config: string): object`, a handle on one table's `RiverMind Lifelike` bot.
    unsafe extern "C" fn lifelike_open(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let config = match unsafe { arguments::<1>(env, info) }.and_then(|[c]| unsafe { string_value(env, c) }) {
            Ok(config) => config,
            Err(message) => return unsafe { throw(env, &format!("lifelikeOpen(config): {message}")) },
        };
        let bot = match ServedLifelike::open(&config) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &message) },
        };
        let data = Box::into_raw(Box::new(ExternalHandle::Lifelike(Arc::new(Mutex::new(bot)))));
        let mut result: Value = ptr::null_mut();
        // SAFETY: Node holds the Box until it calls `release_handle`.
        if unsafe { napi_create_external(env, data.cast(), Some(release_handle), ptr::null_mut(), &mut result) } != OK {
            // SAFETY: Node did not take the Box.
            drop(unsafe { Box::from_raw(data) });
            return unsafe { throw(env, "cannot make a handle") };
        }
        result
    }

    /// `lifelikeDescribe(bot): string`, the bot's settings and seat sizes as JSON.
    unsafe extern "C" fn lifelike_describe(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let bot = match unsafe { arguments::<1>(env, info) }.and_then(|[b]| unsafe { lifelike_value(env, b) }) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &format!("lifelikeDescribe(bot): {message}")) },
        };
        let text = bot.lock().unwrap_or_else(|p| p.into_inner()).describe().to_string();
        // SAFETY: env is this call's.
        unsafe { string(env, &text) }.unwrap_or_else(|message| unsafe { throw(env, message) })
    }

    /// `lifelikeNewHand(bot): undefined`.
    unsafe extern "C" fn lifelike_new_hand(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let bot = match unsafe { arguments::<1>(env, info) }.and_then(|[b]| unsafe { lifelike_value(env, b) }) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &format!("lifelikeNewHand(bot): {message}")) },
        };
        bot.lock().unwrap_or_else(|p| p.into_inner()).new_hand();
        let mut undefined: Value = ptr::null_mut();
        // SAFETY: env is this call's.
        unsafe { napi_get_undefined(env, &mut undefined) };
        undefined
    }

    /// `lifelikeAct(bot, request: string): Promise<string>`, decided on the bounded worker pool.
    unsafe extern "C" fn lifelike_act(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let args = unsafe { arguments::<2>(env, info) }
            .and_then(|[b, r]| Ok((unsafe { lifelike_value(env, b) }?, unsafe { string_value(env, r) }?)));
        let (bot, request) = match args {
            Ok(args) => args,
            Err(message) => return unsafe { throw(env, &format!("lifelikeAct(bot, request): {message}")) },
        };
        // SAFETY: env is this call's.
        unsafe { dispatch_async(env, "rivermind-lifelike", move || decide_lifelike(&bot, &request)) }
    }

    /// `multiwaySearchOpen(configJson: string): object`, a handle on one table's multiway searching bot.
    unsafe extern "C" fn multiway_search_open(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let cfg = match unsafe { arguments::<1>(env, info) }.and_then(|[c]| unsafe { string_value(env, c) }) {
            Ok(cfg) => cfg,
            Err(message) => return unsafe { throw(env, &format!("multiwaySearchOpen(config): {message}")) },
        };
        let bot = match ServedMultiwaySearch::open(&cfg) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &message) },
        };
        let data = Box::into_raw(Box::new(ExternalHandle::MultiwaySearch(Arc::new(Mutex::new(bot)))));
        let mut result: Value = ptr::null_mut();
        // SAFETY: Node holds the Box until it calls `release_handle`.
        if unsafe { napi_create_external(env, data.cast(), Some(release_handle), ptr::null_mut(), &mut result) } != OK {
            // SAFETY: Node did not take the Box.
            drop(unsafe { Box::from_raw(data) });
            return unsafe { throw(env, "cannot make a handle") };
        }
        result
    }

    /// `multiwaySearchDescribe(bot): string`, the bot's settings and table size as JSON.
    unsafe extern "C" fn multiway_search_describe(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let bot = match unsafe { arguments::<1>(env, info) }.and_then(|[b]| unsafe { multiway_search_value(env, b) }) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &format!("multiwaySearchDescribe(bot): {message}")) },
        };
        let text = bot.lock().unwrap_or_else(|p| p.into_inner()).describe().to_string();
        // SAFETY: env is this call's.
        unsafe { string(env, &text) }.unwrap_or_else(|message| unsafe { throw(env, message) })
    }

    /// `multiwaySearchNewHand(bot): undefined`.
    unsafe extern "C" fn multiway_search_new_hand(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let bot = match unsafe { arguments::<1>(env, info) }.and_then(|[b]| unsafe { multiway_search_value(env, b) }) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &format!("multiwaySearchNewHand(bot): {message}")) },
        };
        bot.lock().unwrap_or_else(|p| p.into_inner()).new_hand();
        let mut undefined: Value = ptr::null_mut();
        // SAFETY: env is this call's.
        unsafe { napi_get_undefined(env, &mut undefined) };
        undefined
    }

    /// `multiwaySearchAct(bot, request: string): Promise<string>`, decided on the bounded worker pool.
    unsafe extern "C" fn multiway_search_act(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let args = unsafe { arguments::<2>(env, info) }
            .and_then(|[b, r]| Ok((unsafe { multiway_search_value(env, b) }?, unsafe { string_value(env, r) }?)));
        let (bot, request) = match args {
            Ok(args) => args,
            Err(message) => return unsafe { throw(env, &format!("multiwaySearchAct(bot, request): {message}")) },
        };
        // SAFETY: env is this call's.
        unsafe { dispatch_async(env, "rivermind-multiway-search", move || decide_multiway_search(&bot, &request)) }
    }

    /// `botOpen(configJson: string): object`, a handle on any unified RiverMind bot (`P17.1`).
    unsafe extern "C" fn bot_open(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let cfg = match unsafe { arguments::<1>(env, info) }.and_then(|[c]| unsafe { string_value(env, c) }) {
            Ok(cfg) => cfg,
            Err(message) => return unsafe { throw(env, &format!("botOpen(config): {message}")) },
        };
        let bot = match ServedBot::open(&cfg) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &message) },
        };
        let data = Box::into_raw(Box::new(ExternalHandle::Bot(Arc::new(Mutex::new(bot)))));
        let mut result: Value = ptr::null_mut();
        // SAFETY: Node holds the Box until it calls `release_handle`.
        if unsafe { napi_create_external(env, data.cast(), Some(release_handle), ptr::null_mut(), &mut result) } != OK {
            // SAFETY: Node did not take the Box.
            drop(unsafe { Box::from_raw(data) });
            return unsafe { throw(env, "cannot make a handle") };
        }
        result
    }

    /// `botDescribe(bot): string`, the bot's kind, seat sizes and settings as JSON (`P17.1`).
    unsafe extern "C" fn bot_describe(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let bot = match unsafe { arguments::<1>(env, info) }.and_then(|[b]| unsafe { unified_bot_value(env, b) }) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &format!("botDescribe(bot): {message}")) },
        };
        let text = bot.lock().unwrap_or_else(|p| p.into_inner()).describe().to_string();
        // SAFETY: env is this call's.
        unsafe { string(env, &text) }.unwrap_or_else(|message| unsafe { throw(env, message) })
    }

    /// `botNewHand(bot): undefined` (`P17.1`).
    unsafe extern "C" fn bot_new_hand(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let bot = match unsafe { arguments::<1>(env, info) }.and_then(|[b]| unsafe { unified_bot_value(env, b) }) {
            Ok(bot) => bot,
            Err(message) => return unsafe { throw(env, &format!("botNewHand(bot): {message}")) },
        };
        bot.lock().unwrap_or_else(|p| p.into_inner()).new_hand();
        let mut undefined: Value = ptr::null_mut();
        // SAFETY: env is this call's.
        unsafe { napi_get_undefined(env, &mut undefined) };
        undefined
    }

    /// `botAct(bot, requestJson: string): Promise<string>`, decided on the bounded worker pool (`P17.1`).
    unsafe extern "C" fn bot_act(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let args = unsafe { arguments::<2>(env, info) }
            .and_then(|[b, r]| Ok((unsafe { unified_bot_value(env, b) }?, unsafe { string_value(env, r) }?)));
        let (bot, request) = match args {
            Ok(args) => args,
            Err(message) => return unsafe { throw(env, &format!("botAct(bot, request): {message}")) },
        };
        // SAFETY: env is this call's.
        unsafe { dispatch_async(env, "rivermind-bot", move || decide_bot(&bot, &request)) }
    }

    /// `coachOpen(configJson: string): object`, a handle on the unified strategy coach (`P17.1`).
    unsafe extern "C" fn coach_open(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let cfg = match unsafe { arguments::<1>(env, info) }.and_then(|[c]| unsafe { string_value(env, c) }) {
            Ok(cfg) => cfg,
            Err(message) => return unsafe { throw(env, &format!("coachOpen(config): {message}")) },
        };
        let coach = match ServedCoach::open(&cfg) {
            Ok(coach) => coach,
            Err(message) => return unsafe { throw(env, &message) },
        };
        let data = Box::into_raw(Box::new(ExternalHandle::Coach(Arc::new(coach))));
        let mut result: Value = ptr::null_mut();
        // SAFETY: Node holds the Box until it calls `release_handle`.
        if unsafe { napi_create_external(env, data.cast(), Some(release_handle), ptr::null_mut(), &mut result) } != OK {
            // SAFETY: Node did not take the Box.
            drop(unsafe { Box::from_raw(data) });
            return unsafe { throw(env, "cannot make a handle") };
        }
        result
    }

    /// `coachDescribe(coach): string`, the coach's loaded champions as JSON (`P17.1`).
    unsafe extern "C" fn coach_describe(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let coach = match unsafe { arguments::<1>(env, info) }.and_then(|[c]| unsafe { coach_value(env, c) }) {
            Ok(coach) => coach,
            Err(message) => return unsafe { throw(env, &format!("coachDescribe(coach): {message}")) },
        };
        let text = coach.describe().to_string();
        // SAFETY: env is this call's.
        unsafe { string(env, &text) }.unwrap_or_else(|message| unsafe { throw(env, message) })
    }

    /// `coachAnalyzeDecision(coach, requestJson: string): Promise<string>`, on the bounded worker pool (`P17.1`).
    unsafe extern "C" fn coach_analyze_decision_js(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let args = unsafe { arguments::<2>(env, info) }
            .and_then(|[c, r]| Ok((unsafe { coach_value(env, c) }?, unsafe { string_value(env, r) }?)));
        let (coach, request) = match args {
            Ok(args) => args,
            Err(message) => return unsafe { throw(env, &format!("coachAnalyzeDecision(coach, request): {message}")) },
        };
        // SAFETY: env is this call's.
        unsafe { dispatch_async(env, "rivermind-coach-decision", move || coach_analyze_decision(&coach, &request)) }
    }

    /// `coachAnalyzeHand(coach, requestJson: string): Promise<string>`, on the bounded worker pool (`P17.1`).
    unsafe extern "C" fn coach_analyze_hand_js(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let args = unsafe { arguments::<2>(env, info) }
            .and_then(|[c, r]| Ok((unsafe { coach_value(env, c) }?, unsafe { string_value(env, r) }?)));
        let (coach, request) = match args {
            Ok(args) => args,
            Err(message) => return unsafe { throw(env, &format!("coachAnalyzeHand(coach, request): {message}")) },
        };
        // SAFETY: env is this call's.
        unsafe { dispatch_async(env, "rivermind-coach-hand", move || coach_analyze_hand(&coach, &request)) }
    }

    /// `coachSolvePostflop(requestJson: string): Promise<string>`, solved on the bounded worker pool (P15.3).
    unsafe extern "C" fn coach_solve_postflop_js(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let request = match unsafe { arguments::<1>(env, info) }.and_then(|[r]| unsafe { string_value(env, r) }) {
            Ok(request) => request,
            Err(message) => return unsafe { throw(env, &format!("coachSolvePostflop(request): {message}")) },
        };
        // SAFETY: env is this call's.
        unsafe { dispatch_async(env, "rivermind-coach-solve", move || coach_solve_postflop(&request)) }
    }

    /// `parseHandHistory(input: string): Promise<string>`, parsed on the bounded worker pool (P15.3).
    unsafe extern "C" fn parse_hand_history_js(env: Env, info: CallbackInfo) -> Value {
        // SAFETY: env and info are this call's.
        let input = match unsafe { arguments::<1>(env, info) }.and_then(|[r]| unsafe { string_value(env, r) }) {
            Ok(input) => input,
            Err(message) => return unsafe { throw(env, &format!("parseHandHistory(input): {message}")) },
        };
        // SAFETY: env is this call's.
        unsafe { dispatch_async(env, "rivermind-parse-hh", move || parse_hand_history(&input)) }
    }

    /// Node-API's entry point: the module's exports get the functions.
    ///
    /// # Safety
    ///
    /// Called by Node alone, once per environment, with that environment and its
    /// exports object.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn napi_register_module_v1(env: Env, exports: Value) -> Value {
        let functions: [(&std::ffi::CStr, Callback); 23] = [
            (c"map", map),
            (c"searchOpen", search_open),
            (c"searchDescribe", search_describe),
            (c"searchNewHand", search_new_hand),
            (c"searchAct", search_act),
            (c"lifelikeOpen", lifelike_open),
            (c"lifelikeDescribe", lifelike_describe),
            (c"lifelikeNewHand", lifelike_new_hand),
            (c"lifelikeAct", lifelike_act),
            (c"multiwaySearchOpen", multiway_search_open),
            (c"multiwaySearchDescribe", multiway_search_describe),
            (c"multiwaySearchNewHand", multiway_search_new_hand),
            (c"multiwaySearchAct", multiway_search_act),
            (c"coachSolvePostflop", coach_solve_postflop_js),
            (c"parseHandHistory", parse_hand_history_js),
            (c"botOpen", bot_open),
            (c"botDescribe", bot_describe),
            (c"botNewHand", bot_new_hand),
            (c"botAct", bot_act),
            (c"coachOpen", coach_open),
            (c"coachDescribe", coach_describe),
            (c"coachAnalyzeDecision", coach_analyze_decision_js),
            (c"coachAnalyzeHand", coach_analyze_hand_js),
        ];
        for (name, callback) in functions {
            let mut function: Value = ptr::null_mut();
            // SAFETY: env and exports are Node's; the name is a C string.
            unsafe {
                if napi_create_function(
                    env,
                    name.as_ptr(),
                    name.count_bytes(),
                    callback,
                    ptr::null_mut(),
                    &mut function,
                ) != OK
                    || napi_set_named_property(env, exports, name.as_ptr(), function) != OK
                {
                    return throw(env, "cannot register the addon's functions");
                }
            }
        }
        exports
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_mapped_file_reads_as_its_bytes_and_writes_never_reach_it() {
        let dir = std::env::temp_dir().join(format!("rivermind-node-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("strategy.u8");
        let bytes: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
        fs::write(&path, &bytes).unwrap();
        let mut map = map_file(&path).unwrap().unwrap();
        assert_eq!(&map[..], &bytes[..]);
        map[0] ^= 0xff;
        map[99_999] ^= 0xff;
        drop(map);
        assert_eq!(fs::read(&path).unwrap(), bytes);

        let empty = dir.join("empty");
        fs::write(&empty, []).unwrap();
        assert!(map_file(&empty).unwrap().is_none());
        assert!(map_file(&dir.join("missing")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_decision_answers_or_says_why_not() {
        let dir = std::env::temp_dir().join(format!("rivermind-node-search-{}", std::process::id()));
        let bundle = dir.join("bundle");
        rivermind_core::reference::synthetic_bundle(&bundle, 0, "hu-m1", &[50, 100]).unwrap();
        let bot = Mutex::new(ServedSearch::open(&bundle, "{}").unwrap());
        assert!(decide(&bot, "not json").unwrap_err().contains("a decision"));
        let view = r#"{"seat":1,"config":{"smallBlind":50,"bigBlind":100,"ante":0},"holeCards":[0,1],
            "board":[],"street":0,"button":1,"smallBlindSeat":1,"bigBlindSeat":0,"seatOrder":[0,1],
            "stacks":[9900,9950],"streetBets":[100,50],"contributions":[100,50],"folded":[false,false],
            "pot":150,"currentBet":100,"toAct":1,"legal":{"seat":1,"canFold":true,"canCheck":false,
            "call":50,"raiseKind":"raise","minTo":200,"maxTo":10000},
            "posts":[{"seat":1,"kind":"small_blind","amount":50,"allIn":false},
                     {"seat":0,"kind":"big_blind","amount":100,"allIn":false}],
            "actions":[],"revealed":[],"isOver":false}"#;
        let rng = rivermind_core::pyrandom::PythonRandom::new(4).state();
        let request = format!(r#"{{"view":{view},"rng":{}}}"#, serde_json_words(&rng));
        let answer = decide(&bot, &request).unwrap();
        assert!(answer.contains("\"action\""), "{answer}");
        assert!(answer.contains("\"searched\":false"), "{answer}");
        // Optional session snapshot (P9.15) is accepted cleanly.
        let session = r#"{"seat_count":2,"seats":[{"seat":0,"hands_observed":0,"vpip":0.5,"vpip_confidence":0.0,"pfr":0.35,"pfr_confidence":0.0,"three_bet":0.14,"three_bet_confidence":0.0,"fold_to_cbet":0.45,"fold_to_cbet_confidence":0.0,"open_shove_rate":0.002,"open_shove_confidence":0.0,"consecutive_open_shoves":0,"rolling_open_shoves":0,"rolling_open_shove_opps":0,"recent_preflop_all_ins":0,"recent_shown_bluffs":0.0},{"seat":1,"hands_observed":0,"vpip":0.5,"vpip_confidence":0.0,"pfr":0.35,"pfr_confidence":0.0,"three_bet":0.14,"three_bet_confidence":0.0,"fold_to_cbet":0.45,"fold_to_cbet_confidence":0.0,"open_shove_rate":0.002,"open_shove_confidence":0.0,"consecutive_open_shoves":0,"rolling_open_shoves":0,"rolling_open_shove_opps":0,"recent_preflop_all_ins":0,"recent_shown_bluffs":0.0}]}"#;
        let with_session = format!(r#"{{"view":{view},"rng":{},"session":{session}}}"#, serde_json_words(&rng));
        assert!(decide(&bot, &with_session).unwrap().contains("\"action\""));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lifelike_decision_answers_with_probabilities_and_entropy() {
        let dir = std::env::temp_dir().join(format!("rivermind-node-lifelike-{}", std::process::id()));
        let bundle = dir.join("bundle");
        rivermind_core::reference::synthetic_bundle(&bundle, 0, "hu-m1", &[50, 100]).unwrap();
        let cfg = format!(r#"{{"heads":{}}}"#, serde_json_str(bundle.to_str().unwrap()));
        let bot = Mutex::new(ServedLifelike::open(&cfg).unwrap());
        assert!(decide_lifelike(&bot, "not json").unwrap_err().contains("lifelike decision"));
        let view = r#"{"seat":1,"config":{"smallBlind":50,"bigBlind":100,"ante":0},"holeCards":[0,1],
            "board":[],"street":0,"button":1,"smallBlindSeat":1,"bigBlindSeat":0,"seatOrder":[0,1],
            "stacks":[9900,9950],"streetBets":[100,50],"contributions":[100,50],"folded":[false,false],
            "pot":150,"currentBet":100,"toAct":1,"legal":{"seat":1,"canFold":true,"canCheck":false,
            "call":50,"raiseKind":"raise","minTo":200,"maxTo":10000},
            "posts":[{"seat":1,"kind":"small_blind","amount":50,"allIn":false},
                     {"seat":0,"kind":"big_blind","amount":100,"allIn":false}],
            "actions":[],"revealed":[],"isOver":false}"#;
        let rng = rivermind_core::pyrandom::PythonRandom::new(4).state();
        let request = format!(r#"{{"view":{view},"rng":{},"archetype":1}}"#, serde_json_words(&rng));
        let answer = decide_lifelike(&bot, &request).unwrap();
        assert!(answer.contains("\"action\""), "{answer}");
        assert!(answer.contains("\"probabilities\""), "{answer}");
        assert!(answer.contains("\"entropy\""), "{answer}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn multiway_search_decision_answers_or_says_why_not() {
        let dir = std::env::temp_dir().join(format!("rivermind-node-mw-search-{}", std::process::id()));
        let bundle = dir.join("6max");
        rivermind_core::reference::synthetic_bundle(&bundle, 0, "6max-s1", &[50, 100]).unwrap();
        let cfg = format!(r#"{{"bundle":{}}}"#, serde_json_str(bundle.to_str().unwrap()));
        let bot = Mutex::new(ServedMultiwaySearch::open(&cfg).unwrap());
        assert!(decide_multiway_search(&bot, "not json").unwrap_err().contains("multiway search decision"));
        let view = r#"{"seat":3,"config":{"smallBlind":50,"bigBlind":100,"ante":0},"holeCards":[48,49],
            "board":[],"street":0,"button":0,"smallBlindSeat":1,"bigBlindSeat":2,"seatOrder":[1,2,3,4,5,0],
            "stacks":[10000,9950,9900,10000,10000,10000],"streetBets":[0,50,100,0,0,0],
            "contributions":[0,50,100,0,0,0],"folded":[false,false,false,false,false,false],
            "pot":150,"currentBet":100,"toAct":3,"legal":{"seat":3,"canFold":true,"canCheck":false,
            "call":100,"raiseKind":"raise","minTo":200,"maxTo":10000},
            "posts":[{"seat":1,"kind":"small_blind","amount":50,"allIn":false},
                     {"seat":2,"kind":"big_blind","amount":100,"allIn":false}],
            "actions":[],"revealed":[],"isOver":false}"#;
        let rng = rivermind_core::pyrandom::PythonRandom::new(4).state();
        let request = format!(r#"{{"view":{view},"rng":{}}}"#, serde_json_words(&rng));
        let answer = decide_multiway_search(&bot, &request).unwrap();
        assert!(answer.contains("\"action\""), "{answer}");
        assert!(answer.contains("\"searched\":false"), "{answer}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn worker_pool_caps_threads_survives_panics_and_enforces_queue_bound() {
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::mpsc;

        // Hard ceiling stays well below systemd TasksMax=128.
        let capped = WorkerPool::new(100, 64).unwrap();
        assert_eq!(capped.worker_count(), HARD_MAX_WORKERS);
        assert!(capped.worker_count() <= 16);
        drop(capped);

        let pool = WorkerPool::new(3, 128).unwrap();
        assert_eq!(pool.worker_count(), 3);

        // 1. Burst of 60 jobs runs on at most 3 distinct OS threads.
        let threads = Arc::new(Mutex::new(HashSet::new()));
        let (tx, rx) = mpsc::channel();
        for i in 0..60usize {
            let threads = Arc::clone(&threads);
            let tx = tx.clone();
            pool.try_submit(move || {
                threads.lock().unwrap().insert(std::thread::current().id());
                let _ = tx.send(i);
            })
            .unwrap();
        }
        drop(tx);
        let completed: Vec<usize> = rx.iter().collect();
        assert_eq!(completed.len(), 60);
        assert!(threads.lock().unwrap().len() <= 3);

        // 2. Panicking jobs do not kill worker threads.
        for _ in 0..6 {
            pool.try_submit(|| panic!("simulated worker panic")).unwrap();
        }
        let ran = Arc::new(AtomicUsize::new(0));
        let (tx2, rx2) = mpsc::channel();
        for _ in 0..6 {
            let ran = Arc::clone(&ran);
            let tx2 = tx2.clone();
            pool.try_submit(move || {
                ran.fetch_add(1, Ordering::SeqCst);
                let _ = tx2.send(());
            })
            .unwrap();
        }
        drop(tx2);
        assert_eq!(rx2.iter().count(), 6);
        assert_eq!(ran.load(Ordering::SeqCst), 6);
        drop(pool);

        // 3. Full queue fails fast and drops the rejected job (releasing RAII guards).
        let tiny = WorkerPool::new(1, 1).unwrap();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (started_tx, started_rx) = mpsc::channel();
        let gate_worker = Arc::clone(&gate);
        tiny.try_submit(move || {
            let _ = started_tx.send(());
            let (lock, cond) = &*gate_worker;
            let mut go = lock.lock().unwrap();
            while !*go {
                go = cond.wait(go).unwrap();
            }
        })
        .unwrap();
        started_rx.recv().unwrap();
        // One job fits in the pending queue of size 1.
        tiny.try_submit(|| {}).unwrap();
        // Second pending job is rejected immediately and its RAII guard is dropped.
        struct DropFlag(Arc<AtomicBool>);
        impl Drop for DropFlag {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicBool::new(false));
        let guard = DropFlag(Arc::clone(&dropped));
        let err = tiny.try_submit(move || {
            let _guard = guard;
        });
        let dropped_now = dropped.load(Ordering::SeqCst);
        {
            let (lock, cond) = &*gate;
            *lock.lock().unwrap() = true;
            cond.notify_all();
        }
        drop(tiny);
        assert_eq!(err, Err(SubmitError::Full));
        assert!(dropped_now, "rejected job must drop its guard immediately");
    }

    #[test]
    fn coach_solve_and_hand_history_parse_work_or_report_errors() {
        assert!(coach_solve_postflop("not json").unwrap_err().contains("invalid postflop coach request"));
        let req = r#"{"board":"Ks 7d 2c 8h 3d","oop_range":"KK,A4s,A5s","ip_range":"TT,JJ","starting_pot":100,"effective_stack":100,"big_blind":10,"hero_cards":"KhKc","hero_action":"allin","bet_sizes":[100],"raise_cap":0,"max_iterations":120}"#;
        let solved = coach_solve_postflop(req).unwrap();
        assert!(solved.contains("\"range_matrix\""), "{solved}");
        assert!(solved.contains("\"hero_ev_loss_bb\""), "{solved}");
        assert!(solved.contains("\"range_equity\""), "{solved}");

        assert!(parse_hand_history("").is_err());
        let phh = "variant = \"NT\"\nblinds_or_straddles = [0.5, 1.0]\nstarting_stacks = [100.0, 100.0]\nplayers = [\"A\", \"B\"]\nactions = [\"d dh p1 AsKs\", \"d dh p2 QdQc\", \"p2 cbr 2.5\", \"p1 cc\", \"d db Jh7d2c\", \"p1 cc\", \"p2 cc\"]\n";
        let parsed = parse_hand_history(phh).unwrap();
        assert!(parsed.contains("\"format\":\"phh\""), "{parsed}");
        assert!(parsed.contains("\"spots\""), "{parsed}");
        assert!(parsed.contains("\"actions\""), "{parsed}");
    }

    #[test]
    fn unified_bot_and_coach_wrappers_decide_and_analyze_or_report_errors() {
        let dir = std::env::temp_dir().join(format!("rivermind-node-unified-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let hu = dir.join("hu");
        rivermind_core::reference::synthetic_bundle(&hu, 0, "hu-m1", &[50, 100]).unwrap();

        let view = r#"{"seat":1,"config":{"smallBlind":50,"bigBlind":100,"ante":0},"holeCards":[48,49],
            "board":[],"street":0,"button":1,"smallBlindSeat":1,"bigBlindSeat":0,"seatOrder":[0,1],
            "stacks":[9900,9950],"streetBets":[100,50],"contributions":[100,50],"folded":[false,false],
            "pot":150,"currentBet":100,"toAct":1,"legal":{"seat":1,"canFold":true,"canCheck":false,
            "call":50,"raiseKind":"raise","minTo":200,"maxTo":10000},
            "posts":[{"seat":1,"kind":"small_blind","amount":50,"allIn":false},
                     {"seat":0,"kind":"big_blind","amount":100,"allIn":false}],
            "actions":[],"revealed":[],"isOver":false}"#;
        let rng = rivermind_core::pyrandom::PythonRandom::new(9).state();
        let req = format!(r#"{{"view":{view},"rng":{}}}"#, serde_json_words(&rng));

        for cfg in [
            r#"{"kind":"heuristic"}"#.to_string(),
            format!(r#"{{"kind":"medium","heads":{}}}"#, serde_json_str(hu.to_str().unwrap())),
            format!(r#"{{"kind":"hard","heads":{}}}"#, serde_json_str(hu.to_str().unwrap())),
            format!(r#"{{"kind":"lifelike","heads":{}}}"#, serde_json_str(hu.to_str().unwrap())),
        ] {
            let bot = Mutex::new(ServedBot::open(&cfg).unwrap());
            assert!(decide_bot(&bot, "not json").is_err());
            let ans = decide_bot(&bot, &req).unwrap();
            assert!(ans.contains("\"action\""), "{ans}");
            assert!(ans.contains("\"rng\""), "{ans}");
        }

        // Optional `tournament` context works on `botAct` for Hard/Medium/Lifelike without breaking cash parity.
        let short_view = r#"{"seat":1,"config":{"smallBlind":50,"bigBlind":100,"ante":12},"holeCards":[48,49],
            "board":[],"street":0,"button":1,"smallBlindSeat":1,"bigBlindSeat":0,"seatOrder":[0,1],
            "stacks":[988,1038],"streetBets":[100,50],"contributions":[112,62],"folded":[false,false],
            "pot":174,"currentBet":100,"toAct":1,"legal":{"seat":1,"canFold":true,"canCheck":false,
            "call":50,"raiseKind":"raise","minTo":200,"maxTo":1088},
            "posts":[{"seat":0,"kind":"ante","amount":12,"allIn":false},
                     {"seat":1,"kind":"ante","amount":12,"allIn":false},
                     {"seat":1,"kind":"small_blind","amount":50,"allIn":false},
                     {"seat":0,"kind":"big_blind","amount":100,"allIn":false}],
            "actions":[],"revealed":[],"isOver":false}"#;
        let tourn_req = format!(
            r#"{{"view":{short_view},"rng":{},"tournament":{{"payouts":[65,35],"tableStacks":[1100,1100],"averageStack":1100,"ante":12}}}}"#,
            serde_json_words(&rng)
        );
        let hard_bot = Mutex::new(
            ServedBot::open(&format!(r#"{{"kind":"hard","heads":{}}}"#, serde_json_str(hu.to_str().unwrap()))).unwrap(),
        );
        let tourn_ans = decide_bot(&hard_bot, &tourn_req).unwrap();
        assert!(tourn_ans.contains("\"icm\""), "{tourn_ans}");
        assert!(tourn_ans.contains("\"applied\":true"), "{tourn_ans}");

        let coach_cfg = format!(
            r#"{{"heads":{{"bundle":{},"champion":"hu-syn","hasSearch":true}}}}"#,
            serde_json_str(hu.to_str().unwrap())
        );
        let coach = ServedCoach::open(&coach_cfg).unwrap();
        assert!(coach_analyze_decision(&coach, "not json").is_err());
        let decision_req = format!(r#"{{"view":{view},"actionIndex":0,"chosen":{{"action":"call","amount":null}}}}"#);
        let advice = coach_analyze_decision(&coach, &decision_req).unwrap();
        assert!(advice.contains("\"position\":\"Button (SB)\""), "{advice}");
        assert!(advice.contains("\"hand_label\":\"AA\""), "{advice}");
        assert!(advice.contains("\"verdict\""), "{advice}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multiway_search_worker_pool_concurrent_tables_and_blueprint_fallback() {
        use rivermind_core::bundle::ServingBundle;
        use rivermind_core::duplicate::deck_for;
        use rivermind_core::multiway::MultiwayPolicy;
        use rivermind_core::pyrandom::PythonRandom;
        use rivermind_core::serve::view_document;
        use rivermind_core::state::{Action, ActionKind, HandConfig, apply, start_hand};
        use rivermind_core::view::seat_view;
        use std::collections::HashSet;
        use std::sync::mpsc;

        let dir = std::env::temp_dir().join(format!("rivermind-node-mw-pool-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bundle_path = dir.join("6max");
        rivermind_core::reference::synthetic_bundle(&bundle_path, 0, "6max-s1", &[50, 100]).unwrap();

        // 1. Concurrent 4-table burst on a bounded 4-worker pool: 0 errors, bounded thread count.
        let pool = WorkerPool::new(4, DEFAULT_MAX_PENDING).unwrap();
        assert_eq!(pool.worker_count(), 4);
        let cfg = format!(
            r#"{{"bundle":{},"settings":{{"timeLimitMs":1500}}}}"#,
            serde_json_str(bundle_path.to_str().unwrap())
        );
        let bots: Vec<Arc<Mutex<ServedMultiwaySearch>>> =
            (0..4).map(|_| Arc::new(Mutex::new(ServedMultiwaySearch::open(&cfg).unwrap()))).collect();

        let worker_threads = Arc::new(Mutex::new(HashSet::new()));
        let hand_cfg = HandConfig::new(50, 100, 0).unwrap();
        let (done_tx, done_rx) = mpsc::channel::<Result<(usize, usize), String>>();
        std::thread::scope(|scope| {
            for (table_idx, bot) in bots.iter().enumerate() {
                let pool = &pool;
                let worker_threads = Arc::clone(&worker_threads);
                let done_tx = done_tx.clone();
                let bot = Arc::clone(bot);
                scope.spawn(move || {
                    let mut total_decisions = 0usize;
                    let mut searched = 0usize;
                    for h in 0..8u64 {
                        let deck = deck_for(91_400 + table_idx as u64, h);
                        let mut stacks = vec![Some(10_000i64); 6];
                        if h % 2 == 0 {
                            stacks[0] = Some(3_500);
                            for s in stacks.iter_mut().skip(1) {
                                *s = Some(15_000);
                            }
                        }
                        let mut st = start_hand(hand_cfg, &stacks, (h as usize) % 6, &deck).unwrap();
                        let mut words = PythonRandom::new(7_000 + table_idx as u64 * 100 + h).state();
                        bot.lock().unwrap().new_hand();
                        while let Some(seat) = st.to_act {
                            let view = seat_view(&st, seat);
                            let req =
                                format!(r#"{{"view":{},"rng":{}}}"#, view_document(&view), serde_json_words(&words));
                            let (tx, rx) = mpsc::channel();
                            let bot_clone = Arc::clone(&bot);
                            let wt = Arc::clone(&worker_threads);
                            if let Err(e) = pool.try_submit(move || {
                                wt.lock().unwrap().insert(std::thread::current().id());
                                let _ = tx.send(decide_multiway_search(&bot_clone, &req));
                            }) {
                                let _ = done_tx.send(Err(format!("submit failed: {e:?}")));
                                return;
                            }
                            let ans_str = match rx.recv().unwrap() {
                                Ok(s) => s,
                                Err(e) => {
                                    let _ = done_tx.send(Err(e));
                                    return;
                                }
                            };
                            total_decisions += 1;
                            if ans_str.contains("\"searched\":true") {
                                searched += 1;
                            }
                            let (action, next_words) = parse_action_and_rng(&ans_str);
                            words = next_words;
                            st = apply(&st, action).unwrap();
                        }
                    }
                    let _ = done_tx.send(Ok((total_decisions, searched)));
                });
            }
            drop(done_tx);
        });
        let mut sum_decisions = 0usize;
        for res in done_rx {
            let (d, _) = res.expect("concurrent worker-pool table must not fail");
            sum_decisions += d;
        }
        assert!(sum_decisions > 80, "expected full multi-table decisions, got {sum_decisions}");
        assert!(worker_threads.lock().unwrap().len() <= 4, "bounded worker pool must stay <= 4 threads");

        // 2. Tight time limit (`timeLimitMs: 0`): draw-for-draw exact parity with blueprint.
        let tight_cfg =
            format!(r#"{{"bundle":{},"settings":{{"timeLimitMs":0}}}}"#, serde_json_str(bundle_path.to_str().unwrap()));
        let tight_bot = Arc::new(Mutex::new(ServedMultiwaySearch::open(&tight_cfg).unwrap()));
        let ref_bundle = ServingBundle::open(&bundle_path, false).unwrap();
        let mut ref_bp = MultiwayPolicy::new(&ref_bundle, None).unwrap();
        let mut timed_out_seen = false;
        for h in 0..20u64 {
            let deck = deck_for(91_500, h);
            let mut stacks = vec![Some(10_000i64); 6];
            if h % 2 == 0 {
                stacks[0] = Some(3_500);
                for s in stacks.iter_mut().skip(1) {
                    *s = Some(15_000);
                }
            }
            let mut st = start_hand(hand_cfg, &stacks, (h as usize) % 6, &deck).unwrap();
            let mut bp_rng = PythonRandom::new(9_000 + h);
            let mut words = bp_rng.state();
            tight_bot.lock().unwrap().new_hand();
            ref_bp.new_hand();
            while let Some(seat) = st.to_act {
                let view = seat_view(&st, seat);
                let expected_action = ref_bp.act(&view, &mut bp_rng).unwrap();
                let expected_words = bp_rng.state();

                let req = format!(r#"{{"view":{},"rng":{}}}"#, view_document(&view), serde_json_words(&words));
                let (tx, rx) = mpsc::channel();
                let tb = Arc::clone(&tight_bot);
                pool.try_submit(move || {
                    let _ = tx.send(decide_multiway_search(&tb, &req));
                })
                .unwrap();
                let ans_str = rx.recv().unwrap().unwrap();
                if ans_str.contains("\"timed_out\":") && !ans_str.contains("\"timed_out\":0") {
                    timed_out_seen = true;
                }
                let (got_action, got_words) = parse_action_and_rng(&ans_str);
                assert_eq!(
                    got_action, expected_action,
                    "hand {h} seat {seat}: tight timeout must match blueprint action"
                );
                assert_eq!(
                    got_words, expected_words,
                    "hand {h} seat {seat}: tight timeout must match blueprint RNG draws"
                );
                words = got_words;
                st = apply(&st, got_action).unwrap();
            }
        }
        assert!(timed_out_seen, "expected tight timeLimitMs=0 to trigger timed_out blueprint fallbacks");
        drop(pool);
        let _ = fs::remove_dir_all(&dir);

        fn parse_action_and_rng(json_str: &str) -> (Action, Vec<u32>) {
            let kind_pos = json_str.find("\"kind\":\"").expect("kind") + 8;
            let kind_end = json_str[kind_pos..].find('"').unwrap() + kind_pos;
            let kind = match &json_str[kind_pos..kind_end] {
                "fold" => ActionKind::Fold,
                "check" => ActionKind::Check,
                "call" => ActionKind::Call,
                "bet" => ActionKind::Bet,
                "raise" => ActionKind::Raise,
                other => panic!("unexpected action kind {other}"),
            };
            let amt_pos = json_str.find("\"amount\":").expect("amount") + 9;
            let amt_end = json_str[amt_pos..].find([',', '}']).unwrap() + amt_pos;
            let amt_raw = json_str[amt_pos..amt_end].trim();
            let amount = if amt_raw == "null" { None } else { Some(amt_raw.parse::<i64>().unwrap()) };
            let rng_pos = json_str.find("\"rng\":[").expect("rng") + 7;
            let rng_end = json_str[rng_pos..].find(']').unwrap() + rng_pos;
            let words: Vec<u32> = json_str[rng_pos..rng_end].split(',').map(|w| w.trim().parse().unwrap()).collect();
            (Action { kind, amount }, words)
        }
    }

    #[test]
    fn nine_max_real_bundle_worker_pool_stress_when_configured() {
        use rivermind_core::bundle::ServingBundle;
        use rivermind_core::duplicate::deck_for;
        use rivermind_core::multiway::MultiwayPolicy;
        use rivermind_core::pyrandom::PythonRandom;
        use rivermind_core::serve::view_document;
        use rivermind_core::state::{Action, ActionKind, HandConfig, apply, start_hand};
        use rivermind_core::view::seat_view;
        use std::sync::mpsc;
        use std::time::Instant;

        let Ok(nine_path) = std::env::var("RIVERMIND_TEST_NINE_BUNDLE") else {
            return;
        };
        let pool = WorkerPool::new(4, DEFAULT_MAX_PENDING).unwrap();
        let cfg = format!(r#"{{"nine":{},"settings":{{"timeLimitMs":1500}}}}"#, serde_json_str(&nine_path));
        let bots: Vec<Arc<Mutex<ServedMultiwaySearch>>> =
            (0..8).map(|_| Arc::new(Mutex::new(ServedMultiwaySearch::open(&cfg).unwrap()))).collect();
        let hand_cfg = HandConfig::new(50, 100, 0).unwrap();
        let (done_tx, done_rx) = mpsc::channel::<Result<Vec<f64>, String>>();
        std::thread::scope(|scope| {
            for (table_idx, bot) in bots.iter().enumerate() {
                let pool = &pool;
                let done_tx = done_tx.clone();
                let bot = Arc::clone(bot);
                scope.spawn(move || {
                    let mut searched_ms = Vec::new();
                    for h in 0..20u64 {
                        let deck = deck_for(914_900 + table_idx as u64, h);
                        let mut stacks = vec![Some(10_000i64); 9];
                        if h % 4 == 0 {
                            stacks[0] = Some(3_500);
                            for s in stacks.iter_mut().skip(1) {
                                *s = Some(15_000);
                            }
                        }
                        let mut st = start_hand(hand_cfg, &stacks, (h as usize) % 9, &deck).unwrap();
                        let mut words = PythonRandom::new(50_000 + table_idx as u64 * 100 + h).state();
                        bot.lock().unwrap().new_hand();
                        while let Some(seat) = st.to_act {
                            let view = seat_view(&st, seat);
                            let req =
                                format!(r#"{{"view":{},"rng":{}}}"#, view_document(&view), serde_json_words(&words));
                            let (tx, rx) = mpsc::channel();
                            let b = Arc::clone(&bot);
                            let t0 = Instant::now();
                            pool.try_submit(move || {
                                let _ = tx.send(decide_multiway_search(&b, &req));
                            })
                            .unwrap();
                            let ans_str = match rx.recv().unwrap() {
                                Ok(s) => s,
                                Err(e) => {
                                    let _ = done_tx.send(Err(e));
                                    return;
                                }
                            };
                            let ms = t0.elapsed().as_secs_f64() * 1000.0;
                            if ans_str.contains("\"searched\":true") {
                                searched_ms.push(ms);
                            }
                            let kind_pos = ans_str.find("\"kind\":\"").unwrap() + 8;
                            let kind_end = ans_str[kind_pos..].find('"').unwrap() + kind_pos;
                            let kind = match &ans_str[kind_pos..kind_end] {
                                "fold" => ActionKind::Fold,
                                "check" => ActionKind::Check,
                                "call" => ActionKind::Call,
                                "bet" => ActionKind::Bet,
                                "raise" => ActionKind::Raise,
                                other => panic!("bad kind {other}"),
                            };
                            let amt_pos = ans_str.find("\"amount\":").unwrap() + 9;
                            let amt_end = ans_str[amt_pos..].find([',', '}']).unwrap() + amt_pos;
                            let amt_raw = ans_str[amt_pos..amt_end].trim();
                            let amount = if amt_raw == "null" { None } else { Some(amt_raw.parse::<i64>().unwrap()) };
                            let rng_pos = ans_str.find("\"rng\":[").unwrap() + 7;
                            let rng_end = ans_str[rng_pos..].find(']').unwrap() + rng_pos;
                            words = ans_str[rng_pos..rng_end].split(',').map(|w| w.trim().parse().unwrap()).collect();
                            st = apply(&st, Action { kind, amount }).unwrap();
                        }
                    }
                    let _ = done_tx.send(Ok(searched_ms));
                });
            }
            drop(done_tx);
        });
        let mut all_searched = Vec::new();
        for res in done_rx {
            all_searched.extend(res.unwrap());
        }
        all_searched.sort_by(|a, b| a.total_cmp(b));
        assert!(!all_searched.is_empty());
        let p95 = all_searched[((all_searched.len() - 1) as f64 * 0.95).round() as usize];
        assert!(p95 <= 2000.0, "8-table 9-max WorkerPool p95 {p95:.2} ms exceeded 2000 ms");

        // Verify draw-for-draw blueprint fallback under timeLimitMs = 0 on the real 9-max bundle.
        let tight_cfg = format!(r#"{{"nine":{},"settings":{{"timeLimitMs":0}}}}"#, serde_json_str(&nine_path));
        let tight_bot = Mutex::new(ServedMultiwaySearch::open(&tight_cfg).unwrap());
        let ref_bundle = ServingBundle::open(Path::new(&nine_path), false).unwrap();
        let mut ref_bp = MultiwayPolicy::new(&ref_bundle, None).unwrap();
        for h in 0..10u64 {
            let deck = deck_for(914_999, h);
            let stacks = vec![Some(10_000i64); 9];
            let mut st = start_hand(hand_cfg, &stacks, (h as usize) % 9, &deck).unwrap();
            let mut bp_rng = PythonRandom::new(60_000 + h);
            let mut words = bp_rng.state();
            tight_bot.lock().unwrap().new_hand();
            ref_bp.new_hand();
            while let Some(seat) = st.to_act {
                let view = seat_view(&st, seat);
                let want_a = ref_bp.act(&view, &mut bp_rng).unwrap();
                let want_w = bp_rng.state();
                let req = format!(r#"{{"view":{},"rng":{}}}"#, view_document(&view), serde_json_words(&words));
                let ans = decide_multiway_search(&tight_bot, &req).unwrap();
                let kind_pos = ans.find("\"kind\":\"").unwrap() + 8;
                let kind_end = ans[kind_pos..].find('"').unwrap() + kind_pos;
                let kind = match &ans[kind_pos..kind_end] {
                    "fold" => ActionKind::Fold,
                    "check" => ActionKind::Check,
                    "call" => ActionKind::Call,
                    "bet" => ActionKind::Bet,
                    "raise" => ActionKind::Raise,
                    other => panic!("bad kind {other}"),
                };
                let amt_pos = ans.find("\"amount\":").unwrap() + 9;
                let amt_end = ans[amt_pos..].find([',', '}']).unwrap() + amt_pos;
                let amt_raw = ans[amt_pos..amt_end].trim();
                let amount = if amt_raw == "null" { None } else { Some(amt_raw.parse::<i64>().unwrap()) };
                let rng_pos = ans.find("\"rng\":[").unwrap() + 7;
                let rng_end = ans[rng_pos..].find(']').unwrap() + rng_pos;
                let got_w: Vec<u32> = ans[rng_pos..rng_end].split(',').map(|w| w.trim().parse().unwrap()).collect();
                assert_eq!(Action { kind, amount }, want_a);
                assert_eq!(got_w, want_w);
                words = got_w;
                st = apply(&st, want_a).unwrap();
            }
        }
    }

    fn serde_json_str(s: &str) -> String {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    }

    fn serde_json_words(words: &[u32]) -> String {
        format!("[{}]", words.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(","))
    }
}
