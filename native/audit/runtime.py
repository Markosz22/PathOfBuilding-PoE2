"""Use the project's Windows LuaJIT for parsing its Lua dialect and sampling."""
import ctypes as c
from pathlib import Path


def run(script, argument, library="runtime/lua51.dll"):
    lua = c.CDLL(str(Path(library).resolve()))
    lua.luaL_newstate.restype = c.c_void_p
    lua.lua_tolstring.restype = c.c_char_p
    state = c.c_void_p(lua.luaL_newstate())
    if not state:
        raise MemoryError()
    try:
        lua.luaL_openlibs(state)
        if lua.luaL_loadfile(state, str(Path(__file__).with_name(script)).encode()):
            raise ValueError(lua.lua_tolstring(state, -1, None))
        lua.lua_pushstring(state, argument.encode())
        if lua.lua_pcall(state, 1, 1, 0):
            raise RuntimeError(lua.lua_tolstring(state, -1, None))
        return lua.lua_tolstring(state, -1, None).decode(errors="replace")
    finally:
        lua.lua_close(state)
