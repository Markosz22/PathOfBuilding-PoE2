"""Use the project's Windows LuaJIT for parsing its Lua dialect and sampling."""
import atexit
import ctypes as c
from pathlib import Path
import os
import sys


def report_crash():
    """A crash in code that LuaJIT compiled ends the program without a word, because Windows finds no way
    through its stack frames. This handler runs before that search and writes the place to stderr. With
    POB_CRASH_DUMPS, a folder, it also keeps the memory of the first two crashes there, about 1 GB each."""
    if hasattr(report_crash, "handler"):
        return
    kernel = c.WinDLL("kernel32")

    @c.WINFUNCTYPE(c.c_long, c.POINTER(c.POINTER(c.c_uint64)))
    def crashed(pointers):
        # EXCEPTION_RECORD: code and flags, nested record, address, count of parameters, parameters
        record, context = pointers[0], pointers[1]
        address, count = record[2], record[3] & 0xFFFFFFFF
        module, name = c.c_void_p(), c.create_unicode_buffer(260)
        # By an address in it, without a reference
        kernel.GetModuleHandleExW(6, c.c_void_p(address), c.byref(module))
        kernel.GetModuleFileNameW(module, name, 260)
        place = f"{Path(name.value).name}+{address - module.value:#x}" if module else f"{address:#x}, in no module"
        # CONTEXT: rax to r15 from byte 0x78, then rip
        registers = " ".join(f"{context[15 + i]:x}" for i in range(17))
        details = ", ".join(f"{record[4 + i]:#x}" for i in range(min(count, 4)))
        # The machine code around the place shows whether one bit of it is wrong. Reading it cannot crash.
        code = (c.c_ubyte * 64)()
        read = kernel.ReadProcessMemory(c.c_void_p(-1), c.c_void_p(address - 32), code, c.c_size_t(64), None)
        code = f"{bytes(code[:32]).hex()} | {bytes(code[32:]).hex()}" if read else "unreadable"
        print(f"native crash {record[0] & 0xFFFFFFFF:#x} at {place}, details {details}, registers {registers}, code {code}", file=sys.stderr, flush=True)
        folder = os.environ.get("POB_CRASH_DUMPS")
        if folder and len(list(Path(folder).glob("*.dmp"))) < 2:
            import msvcrt

            # The thread, the pointers and whether they belong to another process, without padding
            information = (c.c_uint32 * 4)(kernel.GetCurrentThreadId(), *(c.cast(pointers, c.c_void_p).value >> shift & 0xFFFFFFFF for shift in (0, 32)), 0)
            with open(Path(folder, f"{os.getpid()}.dmp"), "wb") as file:
                c.WinDLL("dbghelp").MiniDumpWriteDump(c.c_void_p(-1), os.getpid(), c.c_void_p(msvcrt.get_osfhandle(file.fileno())), 2, information, None, None)
        return 0

    # Only errors of the system (0xC...) may reach Python. LuaJIT raises its own errors as exceptions too, thousands
    # per program and in every thread, and one that arrives after Python has ended would crash in Python.
    #   mov rax, [rcx]; mov eax, [rax]; shr eax, 28; cmp eax, 12; jne end; mov rax, crashed; jmp rax; end: xor eax, eax; ret
    code = bytes.fromhex("488b01 8b00 c1e81c 83f80c 750c 48b8") + c.cast(crashed, c.c_void_p).value.to_bytes(8, "little")
    code += bytes.fromhex("ffe0 31c0 c3")
    kernel.VirtualAlloc.restype = kernel.AddVectoredExceptionHandler.restype = c.c_void_p
    filtered = kernel.VirtualAlloc(None, c.c_size_t(len(code)), 0x3000, 0x40)
    c.memmove(filtered, code, len(code))
    handler = kernel.AddVectoredExceptionHandler(c.c_ulong(1), c.c_void_p(filtered))
    # Runs before Python ends. The callback lives as long as the process.
    atexit.register(kernel.RemoveVectoredExceptionHandler, c.c_void_p(handler))
    report_crash.handler = crashed


def run(script, argument, library="runtime/lua51.dll"):
    report_crash()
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
