-- Path of Building
--
-- Module: Native Chain
-- Prepares a build for native/src/rank.rs, which calculates the stats of the
-- player without Lua. The state is that at the entry of calcs.perform in the
-- base pass of a snapshot (NativeSnapshot.lua). NativePerform.lua and
-- NativeSkill.lua collect it.
--
local ffi = require("ffi")
local calcs = require("Modules.CalcBase")
local ipairs, pairs = ipairs, pairs
local t_insert = table.insert
-- Also declares PobData
local attachData = require("Modules.NativeData")
local skills = require("Modules.NativeSkill")
local P = require("Modules.NativePerform")

ffi.cdef[[
typedef struct {
	const char *pack; size_t packLen;
	uint32_t player, modDB, enemyDB, envDB, partyMembers;
	const uint32_t *skills; size_t skillsLen;
	const uint32_t *entry; size_t entryLen;
	const uint32_t *perform; size_t performLen;
	const char *stats; size_t statsLen;
	PobOffenceSkill *skill;
	const uint32_t *attach; size_t attachLen;
} PobRankInput;
int pob_rank_attach(PobSnapshot *, PobData *, const PobRankInput *, char *, size_t);
int pob_rank(PobSnapshot *, const int32_t *, const uint32_t *, size_t, size_t, size_t, uint32_t, size_t, double *, uint32_t *, char *, size_t);
void pob_rank_refusal(const PobSnapshot *, uint32_t, char *, size_t);
]]

local NONE = 0xFFFFFFFF
local TEXT = 512
-- What a stat needs besides calcs.defence
local ESTIMATIONS, OFFENCE = 1, 2
-- The keystones that calcs.initEnv looks for (CS 2326 to 2335 and 2731). It
-- does not read the others.
local KEYSTONES = { ["Hollow Palm Technique"] = true, ["Trarthan Ingenuity"] = true }
-- Codes of pob_rank from here on are refusals of the chain, below are those of
-- the nodes
local CHAIN = 100

local pair = ffi.new("double[2]")
local function same(a, b)
	pair[0], pair[1] = a, b
	return ffi.string(pair, 8) == ffi.string(pair + 1, 8)
end

return function(lib, B)
	local D = attachData(lib)
	local bytes
	local pack = require("Modules.NativeStore")({
		pob_store_load = function(message, size, pointer)
			bytes = ffi.string(message, size)
			pointer[0] = nil
			return 0
		end,
		pob_store_free = function() end,
	}).pack
	local C = { }
	local text = ffi.new("char[?]", TEXT)
	local position, needs, names = { }, { }, { }
	-- isFinal(entry): the stat of an entry of data.powerStatList is final before
	-- calcs.offence. The stats of calcs.offence come last.
	function C.setStats(isFinal)
		for _, offence in ipairs({ false, true }) do
			for _, entry in ipairs(data.powerStatList) do
				-- A build with a minion is refused, so its stats need no Rust
				if entry.stat and entry.stat ~= "FullDPS" and not entry.stat:match("^Minion") and isFinal(entry) ~= offence and not position[entry.stat] then
					t_insert(names, entry.stat)
					position[entry.stat] = #names - 1
					needs[entry.stat] = offence and OFFENCE or entry.requiresEHP and ESTIMATIONS or 0
				end
			end
		end
	end
	C.names, C.position, C.needs, C.OFFENCE = names, position, needs, OFFENCE
	local loaded
	local function capture(env, reads, rows, offence)
		if not loaded then
			local why = D.loadStatic()
			if why then error(why, 0) end
			loaded = true
		end
		if reads.nested or reads.passes ~= 2 then error("nested environment", 0) end
		local broken = reads.counterError or reads.hookError
		if broken then error(broken, 0) end
		local player, main = env.player, env.player.mainSkill
		if main.minion then error("the build has a minion", 0) end
		local finish = P.begin(env)
		-- The estimations are refused where skipEHP makes a difference.
		local ctx = P.context(env)
		P.start(ctx, true, calcs.performPrivate, rows)
		P.buffs(ctx, true)
		P.addStores(ctx)
		t_insert(ctx.stores, env.partyMembers.modDB)
		if offence then
			offence = skills.context(env, player, main, ctx.root, ctx.frames)
			t_insert(ctx.stores, skills.list(offence))
			for _, store in ipairs(offence.stores) do t_insert(ctx.stores, store) end
			for _, name in ipairs({ "weapon1Cfg", "weapon2Cfg" }) do t_insert(ctx.cfgs, main[name]) end
		end
		local counts = { }
		for code = 0, 4 do
			counts[code] = modLib.createMod(B.COUNTERS[code], "BASE", 1)
			ctx.root:AddMod(counts[code])
		end
		P.pack(ctx, pack)
		P.startWords(ctx)
		P.buffWords(ctx)
		local skill, attach, why
		if offence then
			attach, why = skills.attach(offence, ctx.a, ctx.cfgs)
			skill, why = attach and D.captureSkill(env, main), why
			if not skill then error(why, 0) end
		end
		local build
		build, why = D.capture(env)
		if not build then error(why, 0) end
		local sources = { }
		for i, mod in ipairs(ctx.start.rows) do sources[i] = mod.source or false end
		finish()
		return { bytes = bytes, env = env, reads = reads, ctx = ctx, counts = counts, sources = sources, build = build, skill = skill, attach = attach }
	end
	-- Packs env at the entry of calcs.perform, with the main skill if offence is set.
	-- reads: the capture of NativeBoundary.lua. rows: the modifiers of all nodes.
	-- Returns the pack, or nil and why the build has none.
	function C.capture(...)
		local ok, result = pcall(capture, ...)
		if ok then return result end
		return nil, tostring(result)
	end

	-- What Entry::new of rank.rs reads
	local function entryWords(snap, captured)
		local reads, rows = captured.reads, captured.ctx.a.rows.map
		local strings, words = snap.strings, { }
		local function put(word) words[#words + 1] = word end
		for code = 0, 4 do
			local name = B.COUNTERS[code]
			put(strings[name])
			put(rows[captured.counts[code]])
			put(reads.counterRows[code] and 1 or 0)
			put(reads.counterAt[name])
		end
		-- Whether CS 2731 is the only query
		local searched = (reads.keystones or 0) <= 1
		local second, lens, names = { }, { }, { }
		for _, mod in ipairs(reads.pass2) do second[mod.name] = (second[mod.name] or 0) + 1 end
		for name, id in pairs(strings) do
			if reads.pre[name] or second[name] then t_insert(lens, { id, reads.pre[name] or 0, second[name] or 0 }) end
			if reads.first[name] and not (name == "Keystone" and searched) then t_insert(names, { id, reads.sensitive[name] and 0 or 1 }) end
		end
		for _, list in ipairs({ lens, names }) do
			put(#list)
			for _, own in ipairs(list) do
				for _, word in ipairs(own) do put(word) end
			end
		end
		local special, grants = { unpack(B.SPECIAL) }, { }
		for i = 0, #snap.nodeList do
			local node = snap.nodeList[i]
			local own = node.grantedSkills and #node.grantedSkills > 0
			local wanted = node.keystoneMod and KEYSTONES[node.keystoneMod.value]
			for _, mod in ipairs(node.modList) do
				own = own or mod.name == "ExtraSkill"
				wanted = wanted or mod.name == "Keystone" and KEYSTONES[mod.value]
			end
			if wanted then t_insert(special, node.id) end
			if own then t_insert(grants, i) end
		end
		for _, list in ipairs({ special, grants }) do
			put(#list)
			for _, word in ipairs(list) do put(word) end
		end
		return words
	end

	local function array(words) return ffi.new("uint32_t[?]", math.max(#words, 1), words), #words end

	-- Hands the pack to Rust. output: of the pass that was packed, which skips the
	-- estimations, and calcs.offence if captured has no skill. Returns why not.
	function C.attach(snap, captured, output)
		local env, ctx = captured.env, captured.ctx
		local a = ctx.a
		for i, mod in ipairs(ctx.start.rows) do
			if (mod.source or false) ~= captured.sources[i] then return "the base pass changed the source of " .. mod.name end
		end
		for _, skill in ipairs(env.player.activeSkillList) do
			if P.minionBuffs(skill) then return "buffs of a minion" end
		end
		-- The order of pairs belongs to the texts of the keys, which captured keeps
		captured.buffs = { env.buffs, env.debuffs }
		for _, buffs in ipairs(captured.buffs) do
			local keys = { }
			for name in pairs(buffs) do t_insert(keys, name) end
			ctx.put(#keys)
			for _, name in ipairs(keys) do ctx.sym(name) end
		end
		local input = ffi.new("PobRankInput")
		local player = env.player
		input.pack, input.packLen = captured.bytes, #captured.bytes
		input.player, input.partyMembers = a.actors.map[player], a.actors.map[env.partyMembers]
		input.modDB, input.enemyDB, input.envDB = a.stores.map[player.modDB], a.stores.map[env.enemyDB], a.stores.map[env.modDB]
		local lists = { }
		for i, store in ipairs(ctx.lists) do lists[i] = a.stores.map[store] end
		local skillWords, entry, perform, attach
		skillWords, input.skillsLen = array(lists)
		entry, input.entryLen = array(entryWords(snap, captured))
		perform, input.performLen = array(ctx.words)
		input.skills, input.entry, input.perform = skillWords, entry, perform
		local stats = table.concat(names, "\n")
		input.stats, input.statsLen = stats, #stats
		-- Rust owns the data from here on
		local build = ffi.gc(captured.build.pointer, nil)
		captured.build = nil
		local count, needed = #names, 0
		if captured.skill then
			attach, input.attachLen = array(captured.attach)
			input.skill, input.attach = ffi.gc(captured.skill, nil), attach
			captured.skill, needed = nil, OFFENCE
		else
			while needs[names[count]] == OFFENCE do count = count - 1 end
		end
		snap.captured = captured
		if lib.pob_rank_attach(snap.handle, build, input, text, TEXT) ~= 0 then return ffi.string(text) end
		-- Rust must get the same base as Lua
		local values, codes = ffi.new("double[?]", count), ffi.new("uint32_t[1]")
		C.run(snap, nil, nil, 1, 0, count, needed, 1, values, codes)
		if codes[0] ~= 0 then return C.why(snap, codes[0]) end
		for i = 1, count do
			local name = names[i]
			local lua = output[name] or 0
			if needs[name] ~= ESTIMATIONS and not same(values[i - 1], lua) then
				return string.format("base %s: Rust %.17g, Lua %.17g", name, values[i - 1], lua)
			end
		end
	end

	-- Why Rust refused a candidate, for the counts of a ranking
	function C.why(snap, code)
		if code < CHAIN then return B.reason(code) end
		lib.pob_rank_refusal(snap.handle, code, text, TEXT)
		return "chain: " .. ffi.string(text)
	end

	-- width stats from the stat first on (C.position) for count candidates, or
	-- for the base if ends is nil. ends has the ends of their ids.
	-- needed: C.needs of the stats
	function C.run(snap, ids, ends, count, first, width, needed, threads, values, codes)
		if lib.pob_rank(snap.handle, ids, ends, count, first, width, needed, threads, values, codes, text, TEXT) ~= 0 then
			error("NativeChain: " .. ffi.string(text), 0)
		end
	end
	return C
end
