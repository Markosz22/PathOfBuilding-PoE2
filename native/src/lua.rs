//! Each worker owns a separate state of the game's bundled LuaJIT.
use std::cell::Cell;
use std::ffi::{CStr, c_char, c_int, c_void};

type State = *mut c_void;
#[link(name = "lua51", kind = "raw-dylib")]
unsafe extern "C" {
    fn luaL_newstate() -> State;
    fn luaL_openlibs(l: State);
    fn lua_close(l: State);
    fn luaL_loadstring(l: State, text: *const c_char) -> c_int;
    fn lua_pcall(l: State, args: c_int, results: c_int, err: c_int) -> c_int;
    fn lua_pushvalue(l: State, index: c_int);
    fn lua_pushnumber(l: State, n: f64);
    fn lua_pushboolean(l: State, b: c_int);
    fn lua_pushlstring(l: State, s: *const u8, len: usize);
    fn lua_tolstring(l: State, index: c_int, len: *mut usize) -> *const c_char;
    fn lua_tonumber(l: State, index: c_int) -> f64;
    fn lua_type(l: State, index: c_int) -> c_int;
    fn lua_settop(l: State, index: c_int);
    fn lua_gc(l: State, what: c_int, data: c_int) -> c_int;
}
const GC_COUNT: c_int = 3;
const GC_STEP: c_int = 5;
/// Garbage in KB that a worker collects as soon as it has nothing to do
const TIDY: c_int = 128 << 10;

/// The state and its memory in KB after the last collection. A collection of a whole build takes about
/// 0.2 s. The usual one still runs in the middle of a job if there was no time between the jobs.
pub struct Worker {
    state: State,
    live: Cell<c_int>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        unsafe { lua_close(self.state) }
    }
}

/// Whether the checks want every failure reported
pub fn strict() -> bool {
    std::env::var_os("POB_STRICT_RELOAD").is_some_and(|v| v == "1")
}

impl Worker {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let l = luaL_newstate();
            if l.is_null() {
                return Err("Lua state allocation failed".into());
            }
            let worker = Self {
                state: l,
                live: Cell::new(0),
            };
            luaL_openlibs(l);
            let code = concat!("--[[pob_power]]", include_str!("worker.lua"), "\0");
            if luaL_loadstring(l, code.as_ptr().cast()) != 0 || lua_pcall(l, 0, 1, 0) != 0 {
                return Err(worker.error());
            }
            Ok(worker)
        }
    }

    fn garbage(&self) -> c_int {
        unsafe { lua_gc(self.state, GC_COUNT, 0) - self.live.get() }
    }

    /// A few milliseconds of collection. False if nothing is left to do.
    pub fn collect_some(&self) -> bool {
        if self.garbage() < TIDY {
            return false;
        }
        unsafe {
            if lua_gc(self.state, GC_STEP, 1024) != 0 {
                self.live.set(lua_gc(self.state, GC_COUNT, 0));
            }
        }
        true
    }

    fn error(&self) -> String {
        unsafe {
            let message = lua_tolstring(self.state, -1, std::ptr::null_mut());
            if message.is_null() {
                return "Unknown Lua worker error".into();
            }
            CStr::from_ptr(message).to_string_lossy().into_owned()
        }
    }

    // Stack slots 1 and 2 hold the build loader and current calculator.
    pub fn load(
        &self,
        xml: &[u8],
        stat: i32,
        width: usize,
        expected: [f64; 8],
    ) -> Result<(), String> {
        // The loader keeps the parts of the last build that did not change. If
        // that fails or gives another base, load everything before giving up.
        // Checks set POB_STRICT_RELOAD=1, because this would hide the mistake.
        let result = self.load_build(xml, stat, width, expected, false);
        if result.is_ok() || strict() {
            return result;
        }
        self.load_build(xml, stat, width, expected, true)
    }

    fn load_build(
        &self,
        xml: &[u8],
        stat: i32,
        width: usize,
        expected: [f64; 8],
        full: bool,
    ) -> Result<(), String> {
        unsafe {
            lua_settop(self.state, 1);
            lua_pushvalue(self.state, 1);
            lua_pushlstring(self.state, xml.as_ptr(), xml.len());
            lua_pushnumber(self.state, stat.into());
            lua_pushboolean(self.state, full.into());
            if lua_pcall(self.state, 3, 1 + width as i32, 0) != 0 {
                return Err(self.error());
            }
        }
        let base = self.read(width)?;
        if base.map(f64::to_bits) != expected.map(f64::to_bits) {
            return Err(format!(
                "Power baseline changed on XML reload: {base:?} vs {expected:?}"
            ));
        }
        Ok(())
    }

    pub fn calculate(&self, ids: &[i32], width: usize) -> Result<[f64; 8], String> {
        unsafe {
            lua_pushvalue(self.state, 2);
            if ids.len() == 1 {
                lua_pushnumber(self.state, ids[0].into());
            } else {
                lua_pushlstring(self.state, ids.as_ptr().cast(), std::mem::size_of_val(ids));
            }
            if lua_pcall(self.state, 1, width as i32, 0) != 0 {
                return Err(self.error());
            }
        }
        self.read(width)
    }

    fn read(&self, width: usize) -> Result<[f64; 8], String> {
        let mut values = [0.; 8];
        unsafe {
            for (i, v) in values[..width].iter_mut().enumerate() {
                let slot = 3 + i as i32;
                if lua_type(self.state, slot) != 3 {
                    return Err(format!("Expected numeric power field {i}"));
                }
                *v = lua_tonumber(self.state, slot);
            }
            lua_settop(self.state, 2);
        }
        Ok(values)
    }
}
