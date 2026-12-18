//! Each worker owns a separate state of the game's bundled LuaJIT.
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
    fn lua_pushlstring(l: State, s: *const u8, len: usize);
    fn lua_tolstring(l: State, index: c_int, len: *mut usize) -> *const c_char;
    fn lua_tonumber(l: State, index: c_int) -> f64;
    fn lua_type(l: State, index: c_int) -> c_int;
    fn lua_settop(l: State, index: c_int);
}

pub struct Worker(State);
impl Drop for Worker {
    fn drop(&mut self) {
        unsafe { lua_close(self.0) }
    }
}

impl Worker {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let l = luaL_newstate();
            if l.is_null() {
                return Err("Lua state allocation failed".into());
            }
            let worker = Self(l);
            luaL_openlibs(l);
            let code = concat!(include_str!("worker.lua"), "\0");
            if luaL_loadstring(l, code.as_ptr().cast()) != 0 || lua_pcall(l, 0, 1, 0) != 0 {
                return Err(worker.error());
            }
            Ok(worker)
        }
    }

    fn error(&self) -> String {
        unsafe {
            let message = lua_tolstring(self.0, -1, std::ptr::null_mut());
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
        unsafe {
            lua_settop(self.0, 1);
            lua_pushvalue(self.0, 1);
            lua_pushlstring(self.0, xml.as_ptr(), xml.len());
            lua_pushnumber(self.0, stat.into());
            if lua_pcall(self.0, 2, 1 + width as i32, 0) != 0 {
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
            lua_pushvalue(self.0, 2);
            if ids.len() == 1 {
                lua_pushnumber(self.0, ids[0].into());
            } else {
                lua_pushlstring(self.0, ids.as_ptr().cast(), std::mem::size_of_val(ids));
            }
            if lua_pcall(self.0, 1, width as i32, 0) != 0 {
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
                if lua_type(self.0, slot) != 3 {
                    return Err(format!("Expected numeric power field {i}"));
                }
                *v = lua_tonumber(self.0, slot);
            }
            lua_settop(self.0, 2);
        }
        Ok(values)
    }
}
