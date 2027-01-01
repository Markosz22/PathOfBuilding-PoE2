-- Path of Building
--
-- Module: Native Data
-- Exports what native/src/calc/data.rs reads from tables other than modifier
-- stores. The keys come from data.rs and are Lua expressions. They are compiled
-- here, so there is no second list. data.rs refuses every value that is not of
-- the expected type and names its key.
--
-- Capture a build at the entry of calcs.defence. The calculation writes to
-- skillData later.
--
local ffi = require("ffi")
local calcs = require("Modules.CalcBase")
local ipairs, pairs, type = ipairs, pairs, type

ffi.cdef[[
typedef struct PobData PobData;
const char *pob_data_schema(uint32_t, size_t *);
const char *pob_data_static(const char *, size_t, size_t *);
const char *pob_data_build(const char *, size_t, PobData **, size_t *);
const char *pob_data_values(PobData *, size_t *);
void pob_data_free(PobData *);
typedef struct PobOffenceSkill PobOffenceSkill;
const char *pob_data_skill(const char *, size_t, PobOffenceSkill **, size_t *);
const char *pob_data_skill_values(PobOffenceSkill *, size_t *);
void pob_data_skill_free(PobOffenceSkill *);
typedef union { double number; uint32_t words[2]; } PobDataNumber;
]]

local VERSION = 1

---------------------------------------------------------------------------
-- Values, as data.rs reads them. at counts them, offsets[n] is where the nth
-- starts.

local words, n, at, offsets = ffi.new("uint32_t[?]", 4096), 0, 0, { }
local capacity = 4096
local number = ffi.new("PobDataNumber")

local function reserve(count)
	if n + count <= capacity then return end
	repeat capacity = capacity * 2 until n + count <= capacity
	local grown = ffi.new("uint32_t[?]", capacity)
	ffi.copy(grown, words, n * 4)
	words = grown
end
local function put(word)
	reserve(1)
	words[n] = word
	n = n + 1
end
local function putNumber(value)
	number.number = value
	put(number.words[0])
	put(number.words[1])
end
local function putText(text)
	put(#text)
	local count = math.ceil(#text / 4)
	if count > 0 then
		reserve(count)
		words[n + count - 1] = 0
		ffi.copy(words + n, text, #text)
		n = n + count
	end
end
local function start()
	at = at + 1
	offsets[at] = n
end
local function other(value)
	put(7)
	putText(type(value))
end

local writers = {
	s = function(value)
		start()
		local kind = type(value)
		if value == nil then put(0)
		elseif kind == "boolean" then put(value and 2 or 1)
		elseif kind == "number" then
			put(3)
			putNumber(value)
		elseif kind == "string" then
			put(4)
			putText(value)
		else other(value) end
	end,
	-- A list of strings, nothing else in the table
	l = function(value)
		start()
		if type(value) ~= "table" then return other(value) end
		for key, text in pairs(value) do
			if type(key) ~= "number" or key < 1 or key > #value or type(text) ~= "string" then return other(value) end
		end
		put(5)
		put(#value)
		for _, text in ipairs(value) do putText(text) end
	end,
	-- A list of numbers, nothing else in the table
	d = function(value)
		start()
		if type(value) ~= "table" then return other(value) end
		for key, number in pairs(value) do
			if type(key) ~= "number" or key < 1 or key > #value or type(number) ~= "number" then return other(value) end
		end
		put(8)
		put(#value)
		for _, number in ipairs(value) do putNumber(number) end
	end,
	-- Digits by name and type, sorted
	p = function(value)
		start()
		if type(value) ~= "table" then return other(value) end
		local list = { }
		for name, types in pairs(value) do
			if type(name) ~= "string" or type(types) ~= "table" then return other(value) end
			for kind, digits in pairs(types) do
				if type(kind) ~= "string" or type(digits) ~= "number" then return other(value) end
				list[#list + 1] = { name, kind, digits }
			end
		end
		table.sort(list, function(a, b) return a[1] < b[1] or a[1] == b[1] and a[2] < b[2] end)
		put(6)
		put(#list)
		for _, entry in ipairs(list) do
			putText(entry[1])
			putText(entry[2])
			putNumber(entry[3])
		end
	end,
}
-- Number of entries that pass the test, or nil without the table
local function count(t, test)
	if not t then return end
	local size = 0
	for _, value in pairs(t) do
		if not test or test(value) then size = size + 1 end
	end
	return size
end

---------------------------------------------------------------------------

return function(lib)
	local D = { }
	local length = ffi.new("size_t[1]")
	local function text(pointer)
		if pointer ~= nil then return ffi.string(pointer, length[0]) end
	end

	-- 0 static, 1 env, 2 armour slot, 3 skill, 4 the skill of calcs.offence
	local parts = { }
	for part = 0, 4 do
		local schema = text(lib.pob_data_schema(part, length))
		local keys, code = { }, { "local s, l, d, p, count, calcs = ... return function(env, slot, item, skill)" }
		for kind, key in schema:gmatch("(.)([^\n]*)\n") do
			keys[#keys + 1] = key
			-- The brackets keep the first result only.
			code[#code + 1] = kind .. "((" .. key .. "))"
		end
		code[#code + 1] = "end"
		local chunk = assert(loadstring(table.concat(code, "\n"), "=NativeData"))
		parts[part] = { schema = schema, keys = keys, read = chunk(writers.s, writers.l, writers.d, writers.p, count, calcs) }
	end
	local buildSchema = parts[1].schema .. parts[2].schema .. parts[3].schema
	D.parts = parts

	-- Key of the nth value of a message, for a reason
	local function keyOf(which, build, skill)
		if not build then return parts[0].keys[which] end
		if skill then return parts[4].keys[which] end
		for _, part in ipairs({ 1, 2, 2, 2, 2, 2, 2 }) do
			local keys = parts[part].keys
			if which <= #keys then return keys[which] end
			which = which - #keys
		end
		local keys = parts[3].keys
		return ("skill %d %s"):format((which - 1) / #keys + 1, keys[(which - 1) % #keys + 1])
	end

	-- Writes the values of a build, of one skill, or the static ones without env.
	local function values(env, skill)
		at = 0
		local ok, err = pcall(function()
			if not env then return parts[0].read() end
			if skill then return parts[4].read(env, nil, nil, skill) end
			parts[1].read(env)
			for _, slot in ipairs(calcs.resourceSlots) do
				parts[2].read(env, slot, env.player.itemList[slot])
			end
			put(#env.player.activeSkillList)
			for _, skill in ipairs(env.player.activeSkillList) do parts[3].read(env, nil, nil, skill) end
		end)
		if not ok then return (keyOf(at + 1, env, skill) or "?") .. ": raised " .. tostring(err) end
	end

	-- Returns why the values that Rust holds are not the live ones, or nil.
	local function compare(pointer, env, skill)
		n = 0
		local why = values(env, skill)
		if why then return why end
		local held = skill and lib.pob_data_skill_values(pointer, length) or lib.pob_data_values(pointer, length)
		local size = tonumber(length[0])
		if size == n * 4 and ffi.string(held, size) == ffi.string(words, size) then return end
		held = ffi.cast("const uint32_t *", held)
		local first = 0
		while first < n and first < size / 4 and held[first] == words[first] do first = first + 1 end
		local which = 1
		while offsets[which + 1] and which < at and offsets[which + 1] <= first do which = which + 1 end
		return (keyOf(which, env, skill) or "?") .. ": Rust holds another value"
	end

	-- Sends a message and returns why it was refused, or nil.
	local function send(magic, schema, env, call, skill)
		n = 0
		put(tonumber(ffi.cast("const uint32_t *", magic)[0]))
		put(VERSION)
		put(0)
		putText(schema)
		local why = values(env, skill)
		if why then return why end
		words[2] = n * 4
		return text(call(ffi.cast("const char *", words), n * 4))
	end

	-- Once per Lua state. Returns why the data was refused, or nil.
	function D.loadStatic()
		return send("PBDS", parts[0].schema, nil, function(data, size) return lib.pob_data_static(data, size, length) end)
			or compare(nil)
	end
	function D.checkStatic()
		return compare(nil)
	end

	-- The env that a capture belongs to
	local owner = setmetatable({ }, { __mode = "k" })
	-- Returns the build's data, or nil and why it was refused.
	function D.capture(env)
		local out = ffi.new("PobData *[1]")
		local why = send("PBDB", buildSchema, env, function(data, size) return lib.pob_data_build(data, size, out, length) end)
		if why then return nil, why end
		local build = { pointer = ffi.gc(out[0], lib.pob_data_free) }
		why = compare(build.pointer, env)
		if why then return nil, why end
		owner[build] = setmetatable({ env = env }, { __mode = "v" })
		return build
	end
	-- What calcs.offence reads from the skill, or nil and why it was refused. Capture
	-- it at the entry of calcs.offence.
	function D.captureSkill(env, skill)
		local out = ffi.new("PobOffenceSkill *[1]")
		local why = send("PBDK", parts[4].schema, env, function(data, size) return lib.pob_data_skill(data, size, out, length) end, skill)
		if why then return nil, why end
		local pointer = ffi.gc(out[0], lib.pob_data_skill_free)
		why = compare(pointer, env, skill)
		if why then return nil, why end
		return pointer
	end
	-- Why a capture cannot be used with env, or nil. It is for its own env only.
	function D.check(build, env)
		if owner[build].env ~= env then return "the data was captured from another environment" end
		return compare(build.pointer, env)
	end
	-- The values alone, for the comparison in native/audit/calc_data.lua
	D.compare = compare
	return D
end
