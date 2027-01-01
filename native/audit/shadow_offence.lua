-- Compares native/src/calc/offence.rs with CalcOffence.lua, section by section. A candidate's calls of
-- calcs.offence run a copy of CalcOffence.lua's text with a probe at the end of each section. The entry
-- state is packed before the call, Rust runs on it, and at the probe Rust compares its state with a pack
-- of Lua's. The copy keeps its functions to itself, so no adapter reaches it.
-- Argument: fixture, "plain" or "shadow" (plain only prints the digest of every result), and the
-- number of repeats for the timings, separated by \30. A program for the late states also gets the lines
-- "writer" of the program that made the other states.
local ffi = require("ffi")
local file, mode, timing, writerLines = (...):match("^([^\30]+)\30(%a+)\30(%d+)\30?(.*)$")
timing = tonumber(timing)
local input = assert(io.open(file, "rb"))
local xml = input:read("*a")
input:close()

-- { name, a line, locals that Rust returns, before }. The probe goes on the same line, so line numbers
-- stay, behind the last line of the section or before the comment that starts the next one. O-d/exerts
-- is a part of each damage pass. A candidate is compared there in its first pass. A made state for it jumps
-- over the rest and is compared after all passes. O-e/passes ends behind the passes.
-- The functions of the head have no state of their own and run after O-d/exerts.
local SECTIONS = {
	{ "O-a", '\trunSkillFunc("preSkillTypeFunc")', "" },
	{ "O-b", '\trunSkillFunc("preDamageFunc")', "" },
	{ "O-c/main", "\tlocal storedSustainedTraumaBreakdown = { }", ", passList, canDeal, canDealDamageOverTime, monsterLife" },
	{ "O-d/speed", "\t--Calculate damage (exerts, crits, ruthless, DPS, etc)", ", passList, canDeal, canDealDamageOverTime, monsterLife, quantityMultiplier", true },
	{ "O-d/exerts", "\t\t-- Calculate crit chance, crit multiplier, and their combined effect", ", passList, canDeal, canDealDamageOverTime, monsterLife, quantityMultiplier", true },
	{ "O-e/passes", false, ", passList, canDeal, canDealDamageOverTime, monsterLife, quantityMultiplier" },
	{ "O-e/combine", "\t-- Leech (combined) end", ", passList, canDeal, canDealDamageOverTime, monsterLife, quantityMultiplier", true },
}
local PASS_END = "\tend"
local EXERTS, PASSES, HEAD = 5, 6, #SECTIONS + 1
local HEAD_LINE = "-- Performs all offensive calculations"
local HEAD_NAMES = { "calcAreaMod", "calcRadius", "calcMoltenStrikeTertiaryRadius", "calcSkillCooldown", "calcSkillDuration", "calcWarcryCastTime",
	"calcBuffExpirationMult", "calcDamage", "getEffectiveRoll", "calcEffectiveInstanceRoll", "getDmgTypeLeechPercent", "hasLeechSource",
	"calcHandEffectiveLeech", "calcPooledDualWieldLeech" }
local source, found = {}, {}
for line in io.lines("src/Modules/CalcOffence.lua") do
	line = line:gsub("\r$", "")
	for i, section in ipairs(SECTIONS) do
		if line == section[2] then
			assert(not found[i], "the end of a section is not unique")
			found[i] = true
			local call = ("__oa.probe(%d%s)"):format(i, section[3])
			if i == EXERTS then
				line = ("if __oa.pass(%d%s) then goto oa_next end "):format(i, section[3]) .. line
				found.pass = call
			else
				line = section[4] and call .. " " .. line or line .. " " .. call
			end
		end
	end
	if line == PASS_END and found.pass then
		line = ("::oa_next:: end %s __oa.probe(%d%s)"):format(found.pass, PASSES, SECTIONS[PASSES][3])
		found.pass, found[PASSES] = false, true
	end
	if line == HEAD_LINE then
		assert(not found.head, "the end of the head is not unique")
		found.head, line = true, "__oa.head(" .. table.concat(HEAD_NAMES, ", ") .. ")"
	end
	source[#source + 1] = line
end
for i, section in ipairs(SECTIONS) do assert(found[i], "the end of " .. section[1] .. " moved") end
assert(found.head and found.pass == false, "the end of the head or of the damage passes moved")

package.preload["Modules.NativeSnapshot"] = function() return { attach = function() end } end
local init = assert(loadfile("native/src/worker.lua"))("profile")
dofile(debug.getinfo(1, "S").source:match("^@(.*[\\/])") .. "link_order.lua")
local calcs = require("Modules.CalcBase")
-- mutate_offence.py names the library with the planted mutations.
local lib = ffi.load(os.getenv("POB_OFFENCE_DLL") or "../native/target/release/pob_power.dll")
local D = require("Modules.NativeData")(lib)
ffi.cdef[[
typedef struct PobOffenceShadow PobOffenceShadow;
typedef struct {
	uint64_t reached[8];
	double nanoseconds;
	uint32_t done, ammoCost;
	double weaponRange[2], monsterLife;
	uint32_t canDeal, passes[2], skillStats[2];
	double conversion[5][5], remaining[5], quantityMultiplier;
} PobOffenceReply;
const char *pob_offence_load(const char *, size_t, const uint32_t *, size_t, const PobOffenceSkill *, PobOffenceShadow **, size_t *);
const char *pob_offence_head(PobOffenceShadow *, const PobOffenceSkill *, const double *, double *, size_t, size_t *, size_t *);
void pob_offence_pure(uint32_t, const double *, double *);
const char *pob_offence_run(PobOffenceShadow *, const PobOffenceSkill *, size_t, size_t, uint32_t, PobOffenceReply *, size_t *);
const char *pob_offence_compare(const PobOffenceShadow *, const char *, size_t, size_t *);
double pob_offence_query(PobOffenceShadow *, uint32_t, bool, uint32_t);
const char *pob_offence_texts(uint32_t, size_t *);
void pob_offence_free(PobOffenceShadow *);
]]
local NONE = 0xFFFFFFFF
local length = ffi.new("size_t[1]")
local function text(pointer)
	return pointer ~= nil and ffi.string(pointer, tonumber(length[0])) or nil
end
local function split(list)
	local result = {}
	for line in (list:gsub("\n$", "") .. "\n"):gmatch("([^\n]*)\n") do result[#result + 1] = line end
	return result
end
local BRANCHES, TEXTS = split(text(lib.pob_offence_texts(0, length))), split(text(lib.pob_offence_texts(1, length)))

local out = {}
local stats = { candidates = 0, calls = 0, compared = 0, differences = 0, entries = 0, faults = 0, plantedFaults = 0, made = 0, pure = 0 }
for part = 1, HEAD do stats["served" .. part] = 0 end
local refused, madeRefused, reached, madeReached = {}, {}, {}, {}
local first, label
-- What the comparisons report while a fault is planted
local sink
local function differs(why)
	if sink then
		sink[#sink + 1] = why
		return
	end
	stats.differences = stats.differences + 1
	first = first or (label .. ": " .. why):gsub("[\t\r\n]", " ")
end
local function count(map, key) map[key] = (map[key] or 0) + 1 end

---------------------------------------------------------------------------
-- Packs. The words come from NativeStore.lua, this library only keeps them.

local packed
local api = require("Modules.NativeStore")({
	pob_store_load = function(pack, size)
		packed = ffi.string(pack, size)
		return 0
	end,
	pob_store_free = function() end,
})

-- The state of one call. What Rust reads as an output table hangs on an actor of a store that no
-- modifier belongs to: skillData, skillFlags and the weapons.
local S = require("Modules.NativeSkill")
local chain, context = S.chain, S.context
local function pack(ctx, listed)
	local store = new("ModList"):ModList()
	store.actor = ctx.fake
	for _, mod in ipairs(listed) do store:AddMod(mod) end
	-- The hands are actors of their own, see context.
	local output, stats = ctx.actor.output, {}
	local main, off = output.MainHand, output.OffHand
	output.MainHand, output.OffHand = nil, nil
	for i, cfg in ipairs(ctx.passed and ctx.cfgs or {}) do stats[i], cfg.skillStats = cfg.skillStats, nil end
	local handle = api.pack(store, ctx.stores, ctx.cfgs)
	output.MainHand, output.OffHand = main, off
	for i, cfg in ipairs(ctx.cfgs) do cfg.skillStats = stats[i] or cfg.skillStats end
	return handle, packed
end

local function packEntry(ctx)
	local texts = { type = "MonsterTag", monsterTagList = TEXTS }
	return pack(ctx, { modLib.createMod("ShadowTexts", "LIST", true, nil, 0, 0, texts), unpack(S.list(ctx)) })
end

-- Lists everything that the first pack numbered, so that the second one numbers it alike.
local SPACES = { "strings", "refs", "rows", "stores", "actors", "items", "links", "conditions", "stats", "skillTypes", "gemTags", "baseFlags", "searches" }
local function packAfter(ctx)
	local known, lists = ctx.handle.arena, {}
	for i, name in ipairs({ "strings", "refs" }) do
		lists[i] = { type = "MonsterTag", monsterTagList = {} }
		for id = 0, known[name].n - 1 do lists[i].monsterTagList[id + 1] = known[name].list[id] end
	end
	local list = { modLib.createMod("ShadowTexts", "LIST", true, nil, 0, 0, unpack(lists)) }
	for id = 1, known.rows.n - 1 do list[id + 1] = known.rows.list[id] end
	local handle, bytes = pack(ctx, list)
	if handle.broken then return nil, "the state after the section cannot be packed: " .. handle.broken end
	for _, name in ipairs(SPACES) do
		local before, after = known[name], handle.arena[name]
		-- The first row and the store that lists the rows are made for each pack.
		for id = (name == "rows" or name == "stores") and 1 or 0, before.n - 1 do
			if before.list[id] ~= after.list[id] then return nil, ("the packs number %s %d differently"):format(name, id) end
		end
	end
	return bytes
end

local function attach(ctx) return S.attach(ctx, ctx.handle.arena, ctx.cfgs) end

-- Tables that the pack does not cover. calcs.offence may write only what the port models.
local function shallow(t)
	local copy = {}
	for key, value in pairs(t) do copy[key] = value end
	return copy
end
local function watched(ctx)
	local env, skill = ctx.env, ctx.skill
	local effect = skill.activeEffect
	return { env = env, ["env.player"] = env.player, actor = ctx.actor, skill = skill, activeEffect = effect, statSet = effect.statSet,
		grantedEffect = effect.grantedEffect, grantedEffectLevel = effect.grantedEffectLevel, skillTypes = skill.skillTypes,
		itemList = ctx.actor.itemList, configInput = env.configInput }
end

---------------------------------------------------------------------------

local reply = ffi.new("PobOffenceReply")
-- passes is the number of damage passes that the last section does.
local function run(ctx, parts, repeats, passes)
	return text(lib.pob_offence_run(ctx.shadow, ctx.data, parts, passes or 2, repeats, reply, length))
end

local compare, known
local function enter(env, actor, skill)
	local ctx = context(env, actor, skill)
	ctx.handle, ctx.pack = packEntry(ctx)
	ctx.refused = ctx.handle.broken and "pack: " .. ctx.handle.broken
	if ctx.refused then return ctx end
	local why = D.loadStatic()
	assert(not why, why)
	ctx.data, why = D.captureSkill(env, skill)
	ctx.refused = not ctx.data and "data: " .. why
	if ctx.refused then return ctx end
	local words
	words, ctx.refused = attach(ctx)
	if not words then return ctx end
	local message, shadow = ffi.new("uint32_t[?]", #words, words), ffi.new("PobOffenceShadow *[1]")
	why = text(lib.pob_offence_load(ctx.pack, #ctx.pack, message, #words, ctx.data, shadow, length))
	if why then error(label .. ": " .. why, 0) end
	ctx.shadow = ffi.gc(shadow[0], lib.pob_offence_free)
	ctx.watched = watched(ctx)
	ctx.before = {}
	for name, t in pairs(ctx.watched) do ctx.before[name] = shallow(t) end
	ctx.cost = ctx.ammo and ctx.ammo.activeEffect.grantedEffectLevel.cost
	ctx.main, ctx.off = actor.output.MainHand, actor.output.OffHand
	-- The state before the call, to see that both packs agree when nothing ran
	why = run(ctx, 0, 0)
	if why then error(label .. ": " .. why, 0) end
	compare(ctx, { part = 0, name = "entry", locals = {}, serves = { "entries" } })
	-- One wrong state that counts as a difference, so shadow_offence.py sees that differences are counted
	if not known then
		local output, key, before = actor.output, "ShadowKnown", first
		known, output[key] = true, 1
		compare(ctx, { part = 0, name = "known", locals = {}, serves = {} })
		output[key], first = nil, before
	end
	return ctx
end

local function same(a, b) return a == b and (a ~= 0 or 1 / a == 1 / b) or a ~= a and b ~= b end
-- What the sections hand on in locals and in tables outside the pack
local function handedOn(ctx, report, part, passList, canDeal, overTime, monsterLife, quantity)
	local actor, skill = ctx.actor, ctx.skill
	for name, t in pairs(ctx.watched) do
		for hand = 1, t == actor and 2 or 0 do
			local range = reply.weaponRange[hand - 1]
			ctx.before[name]["weaponRange" .. hand] = range == range and range or nil
		end
	end
	if not passList then return end
	local function check(what, ours, theirs)
		if not (rawequal(ours, theirs) or type(ours) == "number" and type(theirs) == "number" and same(ours, theirs)) then
			report(("%s: %s / %s"):format(what, tostring(ours), tostring(theirs)))
		end
	end
	local types = calcs.damageQueries.types
	check("monsterLife", reply.monsterLife, monsterLife)
	if (part or 0) > 3 then check("quantityMultiplier", reply.quantityMultiplier, quantity) end
	for i = 0, 5 do
		local own = overTime
		if i < 5 then own = canDeal[types[i + 1]] end
		check("canDeal " .. i, bit.band(reply.canDeal, bit.lshift(1, i)) ~= 0, own)
	end
	for i, from in ipairs(types) do
		check("mult of " .. from, reply.remaining[i - 1], skill.conversionTable[from].mult)
		for j, to in ipairs(types) do check(from .. " to " .. to, reply.conversion[i - 1][j - 1], skill.conversionTable[from][to]) end
		-- The passes fill it for themselves, and the results of the head have what they fill in.
		if (part or 0) <= EXERTS then check("gainTable of " .. from, next(skill.gainTable[from]), nil) end
	end
	ctx.before.skill.conversionTable, ctx.before.skill.gainTable = skill.conversionTable, skill.gainTable
	local output = actor.output
	local count = (reply.passes[0] ~= 0 and 1 or 0) + (reply.passes[1] ~= 0 and 1 or 0)
	if #passList ~= count then return report(("number of passes: %d / %d"):format(count, #passList)) end
	for i, pass in ipairs(passList) do
		local code = reply.passes[i - 1]
		if code > 3 then return report("a pass of Rust has the tables of another pass") end
		if code == 3 then
			check("source", pass.source, skill.skillData)
			check("cfg", pass.cfg, skill.skillCfg)
			check("output", pass.output, output)
		else
			local cfg = skill[("weapon%dCfg"):format(code)]
			check("cfg", pass.cfg, cfg)
			check("output", pass.output, output[code == 1 and "MainHand" or "OffHand"])
			check("copy", pass.source == actor["weaponData" .. code], false)
			ctx.hands[code + 2].output = pass.source
		end
	end
	for hand = 1, 2 do
		local stats = (skill[("weapon%dCfg"):format(hand)] or {}).skillStats
		check("skillStats " .. hand, tonumber(reply.skillStats[hand - 1]), not stats and 0 or stats == output.MainHand and 1 or stats == output.OffHand and 2 or 3)
	end
	if ctx.flags.attack then
		ctx.hands[1].output, ctx.hands[2].output = output.MainHand, output.OffHand
	else
		check("MainHand", output.MainHand, ctx.main)
		check("OffHand", output.OffHand, ctx.off)
	end
	ctx.passed = true
end

local HEADS
-- Made numbers: what later sections write to the output of a pass, warcry and lucky, and the leech of a hand
local GIVEN = { 1.25, 1.1, 0.9, 1.35, 1.07, 2.3, 37.5, 1.4, 0.3, 0.4, 5.5, 3.25, 11.5, 7.75, 31.25 }
local GIVEN_OUTPUT = { "ScaledDamageEffect", "FistOfWarDamageEffect", "AncestralCallDamageEffect", "AncestralEmpowermentDamageEffect",
	"AncestralEmpowermentCombinedDamageEffect", "CritMultiplier", "CritChance" }
local GIVEN_LEECH = { "LeechDuration", "LeechInstances", "LeechAmountHitMin", "LeechAmountHitMax", "LeechAmountCritMin", "LeechAmountCritMax" }
local given, numbers, amount = ffi.new("double[?]", #GIVEN, GIVEN), ffi.new("double[4096]"), ffi.new("size_t[1]")
-- The originals of offence_head.rs on the state after the last section, in the order of check_head
local function head(ctx, passList)
	local actor, skill, env = ctx.actor, ctx.skill, ctx.env
	local mods, cfg, skillData, enemy = skill.skillModList, skill.skillCfg, skill.skillData, actor.enemy.modDB
	local types, list = calcs.damageQueries.types, {}
	local function put(...) for i = 1, select("#", ...) do list[#list + 1] = (select(i, ...)) end end
	local cooldown, _, _, chance, unrounded = HEADS.calcSkillCooldown(mods, cfg, skillData)
	put(cooldown, chance, unrounded)
	put(HEADS.calcSkillDuration(mods, cfg, skillData, env, enemy))
	put(HEADS.calcBuffExpirationMult(enemy, cfg))
	put(HEADS.calcWarcryCastTime(mods, cfg, skillData, actor))
	put(HEADS.hasLeechSource(mods) and 1 or 0, HEADS.hasLeechSource(enemy) and 1 or 0)
	for _, pass in ipairs(passList) do
		HEADS.calcs.buildDamageGain(skill, mods, pass.cfg)
		for _, from in ipairs(types) do
			for _, to in ipairs(types) do put(skill.gainTable[from][to] or 0) end
		end
		HEADS.calcs.baseHit(mods, enemy, pass.source, pass.output, skill, skillData, pass.cfg)
		local ranges = HEADS.calcs.damageRanges(skill, pass.output, pass.cfg)
		for i, kind in ipairs(types) do
			local range = ranges[i - 1]
			put(range.convertedMin, range.convertedMax, range.gainedMin, range.gainedMax)
			pass.output[kind .. "SummedMinBase"], pass.output[kind .. "SummedMaxBase"] = range.summedMin, range.summedMax
		end
		for i, name in ipairs(GIVEN_OUTPUT) do pass.output[name] = GIVEN[i] end
		for i, kind in ipairs(types) do
			local low, high = HEADS.calcDamage(skill, pass.output, pass.cfg, nil, kind, ({ 0, 0x1F, 0x01, 0x10, 0x06 })[i])
			put(low, high)
			for _, how in ipairs({ { false, false }, { true, false }, { true, true } }) do
				put(HEADS.calcs.rollHit(low, high, pass.output, GIVEN[8], how[1], GIVEN[9], how[2]))
			end
		end
		for _, res in ipairs({ "Life", "Mana", "EnergyShield" }) do
			for _, kind in ipairs(types) do put((HEADS.getDmgTypeLeechPercent(res, kind, mods, pass.cfg, enemy))) end
			for i, name in ipairs(GIVEN_LEECH) do pass.output[res .. name] = GIVEN[9 + i] end
			put(HEADS.calcHandEffectiveLeech(pass.output, res))
		end
	end
	for _, res in ipairs({ "Life", "Mana", "EnergyShield" }) do
		put(HEADS.calcHandEffectiveLeech(nil, res))
		put(HEADS.calcPooledDualWieldLeech(ctx.hands[1].output, ctx.hands[2].output, res, GIVEN[1], GIVEN[2]))
	end
	return list
end
-- Remembers everything that the head writes. The calculation goes on without it.
local function remember(ctx)
	local tables, buckets = {}, {}
	local function keep(t) if t and not tables[t] then tables[t] = shallow(t) end end
	local skill, output = ctx.skill, ctx.actor.output
	keep(output)
	keep(output.MainHand)
	keep(output.OffHand)
	keep(skill.gainTable)
	for _, store in ipairs(chain(skill.skillModList)) do
		if store.mods then
			for _, res in ipairs({ "Life", "Mana", "EnergyShield" }) do
				for _, name in ipairs({ "Elemental", unpack(calcs.damageQueries.types) }) do
					name = name .. "Damage" .. res .. "Leech"
					buckets[#buckets + 1] = { store.mods, name, store.mods[name] and shallow(store.mods[name]) }
				end
			end
		else
			keep(store)
		end
	end
	return function()
		for t, before in pairs(tables) do
			for key in pairs(t) do if before[key] == nil then t[key] = nil end end
			for key, value in pairs(before) do t[key] = value end
		end
		-- The store may have replaced a shared list by its own, which stays.
		for _, entry in ipairs(buckets) do
			local mods, name, before = unpack(entry, 1, 3)
			if not before then
				mods[name] = nil
			else
				for i = math.max(#before, #mods[name]), 1, -1 do mods[name][i] = before[i] end
			end
		end
	end
end

local faults
local calls, making = {}, false
for part = 1, #SECTIONS do calls[part] = {} end
local current
local function refuse(ctx, why)
	ctx.probed = true
	if why:find("^SHADOW") then differs(why) end
	count(making and madeRefused or refused, why)
	if making then making.refused = why end
end
-- calcs.offence may write only what the port models.
local function written(ctx, report)
	for name, t in pairs(ctx.watched) do
		local before = ctx.before[name]
		for key, value in pairs(t) do
			if not rawequal(before[key], value) then report(("%s.%s was written"):format(name, tostring(key))) end
		end
		for key in pairs(before) do
			if t[key] == nil then report(("%s.%s was removed"):format(name, tostring(key))) end
		end
	end
end
-- The only comparison of a state of Lua with that of Rust, for candidates, made states and planted
-- faults. at has the part that ended (nil when calcs.offence returned) and its locals, or the results
-- of the functions of the head. Only an equal state counts for what it serves, so without a comparison
-- the counts are too low. Returns whether the states are equal.
function compare(ctx, at)
	local list = {}
	local function report(why) list[#list + 1] = why end
	if at.results then
		if tonumber(amount[0]) ~= #at.results then report("another number of results") end
		for i, x in ipairs(at.results) do
			if not same(numbers[i - 1], x) then report(("result %d is %.17g / %.17g"):format(i, numbers[i - 1], x)) end
		end
	else
		if (reply.done ~= 0) ~= (at.part == nil) then report("Rust and Lua do not both return early") end
		handedOn(ctx, report, at.part, unpack(at.locals, 1, 5))
	end
	written(ctx, report)
	stats.compared = stats.compared + 1
	if not list[1] then
		local pack, broken = packAfter(ctx)
		list[1] = broken or text(lib.pob_offence_compare(ctx.shadow, pack, #pack, length))
	end
	if list[1] then
		differs(at.name .. ": " .. table.concat(list, "; "))
		return false
	end
	for _, name in ipairs(at.serves) do stats[name] = stats[name] + 1 end
	return true
end
-- The section at whose end a made state stops
local function lastPart() return making.part == HEAD and EXERTS or making.part end
-- Compares the state at the end of a section. part is nil when calcs.offence returned.
local function probe(part, ...)
	local ctx = current
	-- A candidate has its comparison of the exerts behind it when the passes end.
	if ctx.probed or making and part and part < lastPart() or part == EXERTS and ctx.exerts then return end
	ctx.exerts = part == EXERTS
	local parts = part or #SECTIONS
	local passes = not making and 1 or 2
	if not ctx.counted then stats.calls, ctx.counted = stats.calls + 1, true end
	local why = ctx.refused or run(ctx, parts, 1, passes)
	if why then return refuse(ctx, why) end
	for i, name in ipairs(BRANCHES) do
		if bit.band(reply.reached[math.floor((i - 1) / 64)], bit.lshift(1ULL, (i - 1) % 64)) ~= 0 then count(making and madeReached or reached, name) end
	end
	if reply.ammoCost ~= 0 then ctx.before.grantedEffectLevel.cost = ctx.cost end
	local at = { part = part, name = part and SECTIONS[part][1] or "return", locals = { ... }, serves = {} }
	if not making then
		-- A call that returns early is served by every section.
		for each = part or 1, part or HEAD do at.serves[#at.serves + 1] = "served" .. each end
	elseif making.part ~= HEAD then
		at.serves[1] = "made"
	end
	local planted = making and making.planted or not making and stats.faults == 0
	if compare(ctx, at) and part == EXERTS and planted then faults(ctx, at) end
	if timing > 0 and part and not making then
		run(ctx, parts, 20)
		assert(not run(ctx, parts, timing))
		calls[part][#calls[part] + 1] = reply.nanoseconds / 1000
		ctx.last = part == #SECTIONS
		run(ctx, parts, 1, passes)
	end
	ctx.probed = not part or part == #SECTIONS
	if part ~= EXERTS or timing > 0 or making and making.part ~= HEAD then return end
	-- The functions of the head
	why = text(lib.pob_offence_head(ctx.shadow, ctx.data, given, numbers, 4096, amount, length))
	if why then return refuse(ctx, why) end
	local undo, passList = remember(ctx), ...
	local list = head(ctx, passList)
	at = { part = part, name = "O-c/head", results = list, serves = { making and "made" or "served" .. HEAD } }
	if compare(ctx, at) and planted then faults(ctx, at) end
	undo()
	if stats["served" .. HEAD] == 1 then
		run(ctx, parts, 1, passes)
		compare(ctx, { part = part, name = "the head was not undone", locals = { ... }, serves = { "entries" } })
	end
end

-- Wrong states of Lua, one for each thing that `compare` compares. Each names the text that has to
-- report it, so another comparison that notices it too does not hide a missing one.
local noRoom, caughtFaults = {}, {}
function faults(ctx, at)
	local actor, skill, ids = ctx.actor, ctx.skill, ctx.handle.arena
	local known, output, cfg = ids.rows.map, actor.output, skill.skillCfg
	local list, wrong = {}, nil
	local function fault(name, expect, plant) list[#list + 1] = { name, expect, plant } end
	local function set(t, key, value)
		local old = t[key]
		assert(not rawequal(old, value) or value == 0, "the fault changes nothing")
		t[key] = value
		return function() t[key] = old end
	end
	-- The next number after x, which no tolerance may let pass
	local function next_(x) return x == 0 and 2 ^ -1074 or x * (1 + 2 ^ -52) end
	local function field(name, expect, t, key, value) fault(name, expect, t and function() return set(t, key, value) end) end
	-- The first key whose value passes the test, so that every run plants the same
	local function pick(t, test, last)
		local found
		for key, x in pairs(t or {}) do
			if test(x, key) and (found == nil or (tostring(key) < tostring(found)) ~= (last or false)) then found = key end
		end
		return found
	end
	-- This one has to count as missed.
	fault("nothing", "differences", function() end)
	-- What the sections hand on
	if at.locals then
		-- Another value for one of the locals
		local function handed(name, expect, i, change)
			fault(name, expect, at.locals and change and function() wrong = { part = at.part, locals = { unpack(at.locals, 1, 5) } } wrong.locals[i] = change(wrong.locals[i]) end)
		end
		fault("early return", "return early", function() wrong = { locals = at.locals } end)
		local passList = at.locals[1]
		handed("monster life", "monsterLife: ", 4, next_)
		handed("quantity multiplier", "quantityMultiplier: ", 5, next_)
		for i = 1, 5 do
			local kind = calcs.damageQueries.types[i]
			handed("can deal " .. kind, ("canDeal %d: "):format(i - 1), 2, function(x)
				local copy = shallow(x)
				copy[kind] = not x[kind]
				return copy
			end)
			local own = skill.conversionTable[kind]
			field("mult of " .. kind, ("mult of %s: "):format(kind), own, "mult", next_(own.mult))
			for _, to in ipairs(calcs.damageQueries.types) do
				field(kind .. " to " .. to, ("%s to %s: "):format(kind, to), own, to, next_(own[to] or 0))
			end
			field("gain of " .. kind, ("gainTable of %s: "):format(kind), skill.gainTable[kind], "Fire", 1)
		end
		handed("can deal over time", "canDeal 5: ", 3, function(x) return not x end)
		handed("a pass less", "number of passes: ", 1, function(x) return { unpack(x, 1, #x - 1) } end)
		handed("a pass more", "number of passes: ", 1, function(x) return { x[1], x[2] or x[1], x[2] } end)
		for i = 1, 2 do
			local pass = passList[i]
			local hand = pass and pass.cfg ~= cfg
			local name = ("%s pass %d"):format(hand and "hand" or "skill", i)
			if pass or i == 1 then
				field(name .. " output", "output: ", pass, "output", {})
				field(name .. " cfg", "cfg: ", pass, "cfg", {})
				if hand then
					local index = pass.cfg == skill.weapon1Cfg and 1 or 2
					field(name .. " source", "copy: ", pass, "source", actor["weaponData" .. index])
					field(name .. " skillStats", ("skillStats %d: "):format(index), pass.cfg, "skillStats", output)
				else
					field(name .. " source", "source: ", pass, "source", {})
				end
			end
		end
		for _, name in ipairs({ "MainHand", "OffHand" }) do
			field("output." .. name .. " of a skill", name .. ": ", not ctx.flags.attack and output, name, {})
		end
	-- The results of the functions of the head
	else
		local results = at.results
		for name, i in pairs({ first = 1, middle = math.ceil(#results / 2), last = #results }) do
			fault("result " .. name, ("result %d is"):format(i), results[i] and function()
				wrong = { part = at.part, results = shallow(results) }
				wrong.results[i] = next_(results[i])
			end)
		end
		local zero = pick(results, function(x) return x == 0 and 1 / x > 0 end)
		fault("result of negative zero", zero and ("result %d is"):format(zero), zero and function()
			wrong = { part = at.part, results = shallow(results) }
			wrong.results[zero] = -results[zero]
		end)
		fault("results", "another number of results", function()
			wrong = { part = at.part, results = shallow(results) }
			wrong.results[#results] = nil
		end)
	end
	-- Tables outside the packs
	for hand = 1, 2 do
		local name = "weaponRange" .. hand
		if at.locals then field(name, "actor." .. name .. " was ", actor, name, (actor[name] or 0) + 1) end
	end
	for name, t in pairs(ctx.watched) do
		field(name .. " written", name .. ".ShadowKey was written", t, "ShadowKey", 1)
		local key = pick(t, function(x) return type(x) ~= "table" end)
		if key ~= nil then field(name .. " removed", ("%s.%s was removed"):format(name, tostring(key)), t, key, nil) end
	end

	local function absent(t)
		for _, key in ipairs({ "CombinedDPS", "cooldown", "focused", "PvpDamage", "Chained" }) do if t[key] == nil then return key end end
		return "ShadowKey"
	end
	local function frame(owner) return ("frame %d "):format(ids.actors.map[owner]) end
	local fake, hands = ctx.fake, ctx.hands
	-- Every frame of outputs but the first, which lists texts
	local names = { [actor] = "player", [fake.enemy] = "skillData", [fake.parent] = "skillFlags", [fake.player] = "weaponData1",
		[fake.minion] = "weaponData2", [hands[1]] = "MainHand", [hands[2]] = "OffHand", [hands[3]] = "main source", [hands[4]] = "off source" }
	for id = 1, ids.actors.n - 1 do
		local owner = ids.actors.list[id]
		local name, t = names[owner] or "frame " .. id, owner.output
		if t then
			field(name .. " added", frame(owner), t, absent(t), 1)
			field(name .. " false", frame(owner), t, absent(t), false)
		else
			field(name .. " made", frame(owner) .. "exists", owner, "output", { CombinedDPS = 1 })
		end
		-- The flag attack says what the comparison takes for the hands.
		local function plain(x) return type(x) == "number" and x ~= 0 and x == x and math.abs(x) < 1e15 end
		local some = pick(t, plain) or pick(t, function(x, key) return type(x) == "boolean" and key ~= "attack" end)
		local late = pick(t, plain, true)
		if late then field(name .. " changed late", frame(owner), t, late, next_(t[late])) end
		local other = some and (type(t[some]) == "number" and t[some] * (1 + 2 ^ -52) or t[some] == false)
		-- The hands are empty before the head, and flags have no numbers.
		if some then
			field(name .. " changed", frame(owner), t, some, other)
			field(name .. " removed", frame(owner), t, some, nil)
		end
	end
	local zero = pick(output, function(x) return x == 0 and 1 / x > 0 end)
	local word = pick(actor.weaponData1, function(x) return type(x) == "string" end)
	fault("negative zero", frame(actor), zero and function()
		output[zero] = -output[zero]
		return function() output[zero] = 0 end
	end)
	field("text", frame(fake.player), word and actor.weaponData1, word, "Life")

	-- Conditions and multipliers of every store, and all cfgs
	for i, store in pairs(ctx.stores) do
		local name = ("store %d "):format(ids.stores.map[store])
		fault(i .. " rows", name, function()
			local key = store.mods and next(store.mods) or "Life"
			local new = modLib.createMod(key, "INC", 1, "Shadow")
			if not store.mods then return set(store, #store + 1, new) end
			return set(store.mods, key, { new, unpack(store.mods[key] or {}) })
		end)
		field(i .. " conditions", name .. "conditions ", store.conditions, "Combat", 7)
		field(i .. " multipliers", name .. "multipliers ", store.multipliers, "LifeFlaskRecovery", -7)
	end
	for i, each in ipairs(ctx.cfgs) do
		local name = ("cfg %d"):format(i - 1)
		field(name .. " flags", name .. ": ", each, "flags", each.flags + 1)
		field(name .. " skillCond", name .. " skillCond ", each.skillCond, "Combat", 7)
		field(name .. " overrideCond", name .. " overrideCond exists", each, "overrideCond", { Combat = true })
	end

	-- Rows of the entry state
	local function modifier(test)
		for _, store in ipairs(chain(skill.skillModList)) do
			for _, bucket in pairs(store.mods or { store }) do
				for i, mod in ipairs(bucket) do
					if known[mod] and test(mod, bucket, i) then return mod, bucket, i end
				end
			end
		end
	end
	local function number(mod) return type(mod.value) == "number" end
	local mod = modifier(function(m) return number(m) and m.type == "INC" and m.flags == 0 and m.source end)
	local row = "row changed: "
	field("row value", row, mod, "value", mod and next_(mod.value))
	-- Row 0 is the list of the pack.
	for name, at in pairs({ ["first row"] = 1, ["last row"] = ids.rows.n - 1 }) do
		local own = ids.rows.list[at]
		field(name, row, own, "flags", (own.flags or 0) + 1)
	end
	field("row name", row, mod, "name", "ShadowName")
	field("row type", row, mod, "type", "BASE")
	field("row without flags", row, mod, "flags", nil)
	field("row flags", row, mod, "flags", 1)
	field("row keywords", row, mod, "keywordFlags", mod and (mod.keywordFlags or 0) + 1)
	field("row source", row, mod, "source", "Shadow")
	field("row with a tag more", row, modifier(function(m) return not m[1] end), 1, { type = "Condition", var = "Combat" })
	local tagged = modifier(function(m) return m[1] and m[1].type == "Condition" and m[1].var end)
	field("row tag", row, tagged and tagged[1], "neg", tagged and not tagged[1].neg)
	-- A tag has the number of a skill type, which depends on the order, so the packs have to number them alike.
	local typed = modifier(function(m) return m[1] and m[1].type == "SkillType" and m[1].skillType == 9997 end)
	field("row skill type", "number skillTypes ", typed and typed[1], "skillType", 9998)
	local double = modifier(function(m) return #m > 1 and m[#m].type == "Condition" and m[#m].var end)
	field("last tag of a row", row, double and double[#double], "neg", double and not double[#double].neg)
	local inner = modifier(function(m)
		return type(m.value) == "table" and type(m.value.value) == "number" and not m.value.mod and m[1] and m[1].type == "Multiplier"
	end)
	field("row inner value", row, inner and inner.value, "value", inner and inner.value.value + 1)
	local more = modifier(function(m) return number(m) and m.type == "MORE" end)
	field("row digits", row, more and data.highPrecisionMods, more and more.name, { MORE = 7 })
	-- Lists of rows
	local function swap(name, expect, _, bucket, i)
		fault(name, expect, bucket and function()
			bucket[i], bucket[i - 1] = bucket[i - 1], bucket[i]
			return function() bucket[i], bucket[i - 1] = bucket[i - 1], bucket[i] end
		end)
	end
	local function two(m, bucket, i) return i > 1 and known[bucket[i - 1]] and m ~= bucket[i - 1] end
	-- A ModList is its own bucket and has a comparison of its own.
	local function shared(m, bucket, i) return not bucket.AddMod and two(m, bucket, i) end
	swap("row order", " order: ", modifier(shared))
	swap("row order late", " order: ", modifier(function(m, bucket, i) return i > 3 and i == #bucket and shared(m, bucket, i) end))
	swap("row order of a list", ("store %d order: "):format(ids.stores.map[skill.skillModList]),
		modifier(function(m, bucket, i) return bucket == skill.skillModList and two(m, bucket, i) and m.name ~= bucket[i - 1].name end))
	local _, bucket, last = modifier(function() return true end)
	fault("row removed", " rows, last ", bucket and function()
		local old = table.remove(bucket, last)
		return function() table.insert(bucket, last, old) end
	end)
	fault("row added", " rows, last ", bucket and function()
		table.insert(bucket, (modLib.createMod(bucket[last].name, "INC", 1, "Shadow")))
		return function() table.remove(bucket) end
	end)
	field("row copied", " order: ", bucket, last, bucket and copyTable(bucket[last]))
	-- Rows that the sections made
	local made = {}
	for i, m in ipairs(skill.skillModList) do if not known[m] and number(m) then made[#made + 1] = i end end
	local a, b = made[1], made[2]
	local new = skill.skillModList[a]
	field("new row", ("row store %d "):format(ids.stores.map[skill.skillModList]), new, "value", new and new.value + 1)
	field("new row twice", "a new row stands for two", b and skill.skillModList, b, new)
	field("other modDB", "actor ", actor.enemy, "modDB", actor.modDB)
	fault("other skills", "actor ", function()
		local old = table.remove(actor.activeSkillList)
		return function() table.insert(actor.activeSkillList, old) end
	end)

	for _, entry in ipairs(list) do
		local name, expect, plant = unpack(entry, 1, 3)
		if at.results then name = "head " .. name end
		if not plant then
			noRoom[name] = true
		else
			wrong, sink = nil, {}
			local undo = plant()
			local state = wrong or at
			state.name, state.serves = "fault", {}
			compare(ctx, state)
			local why = table.concat(sink, "; ")
			sink = nil
			if undo then undo() end
			local found = why:find(expect, 1, true)
			if entry[1] == "nothing" then
				if found or why ~= "" then differs("an unchanged state counts as a fault: " .. why) end
				caughtFaults[name] = true
			elseif found then
				caughtFaults[name], stats.faults = true, stats.faults + 1
				if making then stats.plantedFaults = stats.plantedFaults + 1 end
			else
				differs(("the comparison misses the fault %s, it reports %s"):format(name, why))
			end
		end
	end
	at.name = "a fault was not undone"
	compare(ctx, at)
end

-- A copy of CalcOffence.lua. Its calcs reads the live functions and keeps its own.
local own = setmetatable({}, { __index = calcs })
local chunk = assert(loadstring(table.concat(source, "\n"), "=CalcOffence.lua"))
setfenv(chunk, setmetatable({
	require = function(name) return name == "Modules.CalcBase" and own or require(name) end,
	__oa = { probe = function(part, ...)
		probe(part, ...)
		if making and part >= lastPart() then error("SHADOW STOP", 0) end
	end, pass = function(part, ...)
		if making and lastPart() == EXERTS then return true end
		probe(part, ...)
	end, head = function(...)
		HEADS = { calcs = own }
		for i, name in ipairs(HEAD_NAMES) do HEADS[name] = assert((select(i, ...)), name) end
	end },
}, { __index = _G }))
chunk()

local function digest(hash, t)
	local keys = {}
	for key, value in pairs(t) do
		local kind = type(value)
		if kind == "number" then value = ("%.17g"):format(value) end
		keys[#keys + 1] = tostring(key) .. "=" .. (kind == "table" and "table" or tostring(value))
	end
	table.sort(keys)
	local all = table.concat(keys, "\n")
	for i = 1, #all do hash = bit.tobit(bit.bxor(hash, all:byte(i)) * 403) end
	return hash
end

local index
for i, stat in ipairs(data.powerStatList) do if stat.stat == "CombinedDPS" then index = i end end
local calc = init(xml, -assert(index))

-- calcs.perform of a candidate. The digest covers every output of the player, minion and enemy.
local hash, offences = 7, 0
local perform, offence = calcs.perform, calcs.offence
calcs.perform = function(env, ...)
	local result = perform(env, ...)
	if not making then
		for _, actor in ipairs({ env.player, env.minion or {}, env.enemy }) do
			for _, t in ipairs({ actor.output or {}, actor.output and actor.output.MainHand or {}, actor.output and actor.output.OffHand or {} }) do hash = digest(hash, t) end
		end
	end
	return result
end
-- One typed query on skillModList, whose parents are part of the query
local queries
local function timeQueries(ctx)
	if queries then return end
	queries = {}
	for kind, name in ipairs({ "Sum", "Flag", "More", "Sum of nothing", "Flag of nothing", "More of nothing" }) do
		for _, with in ipairs({ true, false }) do
			lib.pob_offence_query(ctx.shadow, kind - 1, with, 1000)
			queries[#queries + 1] = ("%s %s cfg %.0f ns"):format(name, with and "with" or "without", lib.pob_offence_query(ctx.shadow, kind - 1, with, 200000))
		end
	end
end
calcs.offence = function(env, actor, skill, ...)
	offences = offences + 1
	if mode == "plain" then return offence(env, actor, skill, ...) end
	-- A made state changes the first call and ends with it.
	if making then making.apply(env, actor, skill) end
	local outer = current
	current = enter(env, actor, skill)
	local result = own.offence(env, actor, skill, ...)
	if not current.probed then probe() end
	if current.last then timeQueries(current) end
	current = outer
	if making then error("SHADOW STOP", 0) end
	return result
end

local add, remove, paths, granted = {}, {}, {}, {}
for id, node in pairs(build.spec.nodes) do
	if id > 0 and node.modKey ~= "" then
		if node.alloc then
			remove[#remove + 1] = id
		elseif node.path and node.pathDist < 9 then
			add[#add + 1] = id
			if node.pathDist > 1 and not node.ascendancyName then paths[#paths + 1] = id end
		end
	end
end
for id in pairs(build.calcsTab.mainEnv.grantedPassives) do granted[#granted + 1] = id end
for _, list in ipairs({ add, remove, paths, granted }) do table.sort(list) end
-- While a mutation is planted, only a few candidates, up to the first difference
local few = tonumber(os.getenv("POB_OFFENCE_CANDIDATES"))
local function caught() return few and stats.differences > 1 end
local function each(name, list, limit, encode)
	for i = 1, math.min(limit, few or limit, #list) do
		if caught() then break end
		label = name .. " " .. list[i]
		stats.candidates = stats.candidates + 1
		calc(encode(list[i]))
	end
end
local function plainId(id) return build.spec.nodes[id].alloc and -id or id end
each("add", add, 60, plainId)
each("remove", remove, 60, plainId)
each("granted", granted, 20, function(id) return build.spec.nodes[id] and plainId(id) or id end)
each("path", paths, 40, function(id)
	local ids, seen = {}, {}
	for _, node in pairs(build.spec.nodes[id].path) do
		if not seen[node] then
			seen[node] = true
			ids[#ids + 1] = plainId(node.id)
		end
	end
	table.sort(ids)
	return ffi.string(ffi.new("int[?]", #ids + 2, 0, 1, unpack(ids)), 4 * (#ids + 2))
end)
out[#out + 1] = ("digest\t%s\t%d"):format(bit.tohex(hash), offences)
if mode == "plain" then return table.concat(out, "\n") end

---------------------------------------------------------------------------
-- The functions of the head without a state, on grids

if timing == 0 then
	local x, y = ffi.new("double[7]"), ffi.new("double[3]")
	local function comparePure(kind, name, args, ...)
		for i = 1, 7 do x[i - 1] = args[i] or 0 end
		lib.pob_offence_pure(kind, x, y)
		stats.pure = stats.pure + 1
		for i = 1, select("#", ...) do
			local theirs = select(i, ...)
			if not same(y[i - 1], theirs) then
				label = name .. "(" .. table.concat(args, ", ") .. ")"
				differs(("result %d is %.17g / %.17g"):format(i, y[i - 1], theirs))
			end
		end
	end
	-- A wrong result of Lua has to be reported.
	sink = {}
	comparePure(0, "calcAreaMod", { 40.25, 1.115 }, HEADS.calcAreaMod(40.25, 1.115) + 1)
	local why = sink[1]
	sink = nil
	if not why then differs("the comparison misses a wrong result") end
	local some = { -2.5, -1, -0.125, 0, 0.005, 0.335, 0.995, 1, 1.005, 1.115, 2.675, 40.25 }
	for _, inc in ipairs(some) do
		for _, more in ipairs(some) do comparePure(0, "calcAreaMod", { inc, more }, HEADS.calcAreaMod(inc, more)) end
	end
	for _, base in ipairs({ 0, 1, 7, 20, 23.5, 61, 999 }) do
		for _, area in ipairs({ 0, 0.01, 0.25, 0.8464, 1, 1.21, 1.44, 2.89, 7.3 }) do
			for _, last in ipairs({ 0, 0.5, 1, 1.29 }) do
				comparePure(1, "calcRadius", { base, area, last }, HEADS.calcRadius(base, area, last ~= 0 and last or nil))
				comparePure(2, "calcMoltenStrikeTertiaryRadius", { base, 2 + last, area, last }, HEADS.calcMoltenStrikeTertiaryRadius(base, 2 + last, area, last))
			end
		end
	end
	local counts = { -1, 0, 0.3, 1, 1.7, 3, 12.5 }
	for _, high in ipairs({ -3, 0, 9.5 }) do
		for _, count in ipairs(counts) do
			for _, cap in ipairs(counts) do
				comparePure(3, "getEffectiveRoll", { 2.25, high, count, cap }, (HEADS.getEffectiveRoll(2.25, high, count, cap)))
				for _, crit in ipairs({ 0, 31.5 }) do
					for _, chance in ipairs({ 0, 0.05, 0.6, 1 }) do
						local args = { 2.25, high, 4.5, crit, chance, count, cap }
						comparePure(4, "calcEffectiveInstanceRoll", args, HEADS.calcEffectiveInstanceRoll(unpack(args)))
					end
				end
			end
		end
	end
end

---------------------------------------------------------------------------
-- States that no candidate has: the first call of a candidate, changed before it is packed

-- An output that is written behind a query must not show it the old value. Such a state repeats one that
-- writes the output, with modifiers of the next names that CalcOffence.lua asks for. They count only
-- while the old value stands: a planted one, or none, as in the new tables of the hands. Some of the last
-- names before the write are there too, for an output that is written too early.
-- "0/6" is the program that makes all other states and finds what each one writes, "2/6" the second of the
-- six that share the writes and make only the late states.
local latePart, lateParts = (os.getenv("POB_OFFENCE_LATE") or ""):match("^(%d+)/(%d+)$")
latePart = tonumber(latePart)
local gather, late = latePart == 0, latePart and latePart > 0
local function ownWrite(i) return i % lateParts == latePart - 1 end
local LATE_NAMES, EARLY_NAMES, LATE_CASES, OLD = 80, 8, 3, -98765.5
local notLate = {}
stats.late, stats.lateStates, stats.lateWrites = 0, 0, 0
-- The first program repeats the states up to the end of the last section, the others share the old skillData.
stats.repeats, stats.oldData, stats.oldDataTried = 0, 0, 0
local KINDS = { More = "MORE", Flag = "FLAG", Override = "OVERRIDE", Max = "MAX", List = "LIST", mod = "INC", mods = "INC", val = "BASE" }
local WORDS = { BASE = true, INC = true, MORE = true, FLAG = true, OVERRIDE = true, MAX = true, LIST = true }
-- Writes to output[...], by a text of their line
local LATE_FIELDS = {
	["output[pool .. \"ReservedMod\"] ="] = { "SpiritReservedMod" },
	["output[durationType..\"Uptime\"] ="] = { "DurationUptime", "DurationSecondaryUptime", "AuraDurationUptime", "reserveDurationUptime" },
	["output[resource..\"HasCost\"] ="] = { "ManaHasCost", "LifeHasCost", "ESHasCost", "RageHasCost", "ManaPercentHasCost" },
	["output[costName] ="] = { "ManaCost", "LifeCost", "ESCost", "RageCost", "ManaPercentCost", "LifePercentCost", "ManaPerSecondCost", "LifePerSecondCost" },
	["output[costNameRaw] ="] = { "ManaCostRaw" },
	["globalOutput[skillNameVar .. \"DamageMultiplier\"] ="] = { "FistOfWarDamageMultiplier", "AncestralCallDamageMultiplier", "AncestralEmpowermentDamageMultiplier" },
	["globalOutput[skillNameVar .. \"UptimeRatio\"] ="] = { "FistOfWarUptimeRatio", "AncestralCallUptimeRatio", "AncestralEmpowermentUptimeRatio" },
	["globalOutput[\"Avg\" .. skillNameVar .. \"Damage\"] ="] = { "AvgFistOfWarDamage", "AvgAncestralCallDamage", "AvgAncestralEmpowermentDamage" },
	["globalOutput[\"Avg\" .. skillNameVar .. \"DamageEffect\"] ="] = { "AvgFistOfWarDamageEffect", "AvgAncestralCallDamageEffect", "AvgAncestralEmpowermentDamageEffect" },
	["globalOutput[\"Max\" .. skillNameVar .. \"DamageEffect\"] ="] = { "MaxFistOfWarDamageEffect", "MaxAncestralCallDamageEffect", "MaxAncestralEmpowermentDamageEffect" },
	["output[skillNameVar .. \"DamageEffect\"] ="] = { "FistOfWarDamageEffect", "AncestralCallDamageEffect", "AncestralEmpowermentDamageEffect" },
}
-- The names that a line asks modifiers for, as { name, kind, enemy, config }
local COSTS = { "Mana", "Life", "ES" }
local function asked(line)
	local list = {}
	for receiver, method, rest in line:gmatch("([%w.]*)[:.](%a+)(%b())") do
		local kind = KINDS[method] or rest:match('^%("(%u+)"')
		if (KINDS[method] or method == "Sum" or method == "Tabulate") and WORDS[kind] then
			local own = { receiver:find("^enemy") or rest:find("^%(enemy"), rest:find('source = "Config"', 1, true) }
			local names = {}
			for name in rest:gmatch('"([%w:]+)"') do if not WORDS[name] and name ~= "Config" then names[#names + 1] = name end end
			for _, by in ipairs({ "resource", "val%.type" }) do
				for name in rest:gmatch(by .. '%s*%.%.%s*"(%w+)"') do for _, cost in ipairs(COSTS) do names[#names + 1] = cost .. name end end
			end
			for _, name in ipairs(names) do
				list[#list + 1] = { name, kind, unpack(own, 1, 2) }
				if method == "mod" or method == "mods" then list[#list + 1] = { name, "MORE", unpack(own, 1, 2) } end
			end
		end
	end
	return list
end
-- { name, rows } of each output that the ported lines write. rows are the names of the next queries.
-- early are those before the write, tail those behind the last line that writes the output.
local function lateWrites()
	local list, open, inside, bodies, body, last = {}, {}, false, {}, nil, {}
	-- A function writes where it is called. body holds its rows, and in writes its fields.
	local function keyOf(row) return table.concat({ row[1], row[2], row[3] and "enemy" or "", row[4] and "config" or "" }, " ") end
	local function add(field, condition)
		if body then table.insert(body.writes, field) end
		local write = list[field]
		if not write then
			write = { name = field, condition = condition, rows = {}, known = {}, early = {} }
			list[field], list[#list + 1] = write, write
		end
		write.tail, write.inTail = {}, {}
		for i = math.max(1, #last - EARLY_NAMES + 1), #last do
			write.early[#write.early + 1] = last[i]
		end
		write.left = LATE_NAMES
		open[write] = true
	end
	local function ask(rows)
		for _, row in ipairs(rows) do
			local key = keyOf(row)
			last[#last + 1] = row
			for write in pairs(open) do
				if not write.inTail[key] then write.inTail[key], write.tail[#write.tail + 1] = true, row end
				if not write.known[key] then
					write.known[key], write.left = true, write.left - 1
					write.rows[#write.rows + 1] = row
					if write.left == 0 then open[write] = nil end
				end
			end
		end
	end
	for _, line in ipairs(source) do
		if line:find("__oa.head", 1, true) then inside = true end
		local indent, name = line:match("^(\t*)local function (%w+)%(")
		if name then body = { indent = indent, writes = {} } bodies[name] = body end
		local rows = asked(line)
		if body then for _, row in ipairs(rows) do body[#body + 1] = row end end
		if body and line:match("^(\t*)end") == body.indent then body = nil end
		if inside then
			ask(rows)
			if not name then
				for called in line:gmatch("(%w+)%(") do
					local own = bodies[called]
					if own and own ~= body then
						ask(own)
						for i = 1, #own.writes do add(own.writes[i]) end
					end
				end
			end
		end
		-- calcAreaOfEffect and others write to the output that they get.
		if inside or body then
			local left = line:match("^(.-[^=~<>])=[^=]")
			for field in (left or ""):gmatch("utput%.(%w+)") do add(field) end
			for field in line:gmatch('combineStat%("(%w+)"') do add(field) end
			for name in (left or ""):gmatch('skillCond%["(%w+)"%]') do add("cond " .. name, name) end
			for text, fields in pairs(LATE_FIELDS) do
				if line:find(text, 1, true) then for _, field in ipairs(fields) do add(field) end end
			end
			if not inside then
				ask(rows)
				if not body then open = {} end
			end
		end
		if line:find("__oa.pass", 1, true) then break end
	end
	return list
end
-- The tables that a state wrote to, or their copy at the entry
local function tablesOf(skill, output, copy)
	copy = copy and shallow or function(t) return t end
	local rows = {}
	for _, store in ipairs(chain(skill.skillModList)) do
		for _, bucket in pairs(store.mods or { store }) do for _, mod in ipairs(bucket) do rows[mod] = mod.name end end
	end
	return { [""] = copy(output), ["data "] = copy(skill.skillData), ["flag "] = copy(skill.activeEffect.statSet.skillFlags),
		["cond "] = copy(skill.skillCfg.skillCond), rows = rows }
end
-- What a state wrote: outputs, and with a word before the name skillData, skillFlags, skillCond and new modifiers
local function writes(live, entry)
	local names = {}
	for word, t in pairs(live) do
		for name, value in pairs(t) do
			if entry[word][name] ~= value and type(value) ~= "table" then names[word == "rows" and "mod " .. value or word .. name] = true end
		end
	end
	for _, hand in ipairs({ "MainHand", "OffHand" }) do
		if live[""][hand] ~= entry[""][hand] then for name in pairs(live[""][hand] or {}) do names[name] = true end end
	end
	return names
end
local function branchesOf()
	local found, words = {}, ffi.cast("uint32_t *", reply.reached)
	for i = 0, #BRANCHES - 1 do
		if bit.band(words[bit.rshift(i, 5)], bit.lshift(1, bit.band(i, 31))) ~= 0 then found[#found + 1] = i end
	end
	return found
end
-- The states that show the most branches, latest section first
local function choose(states, most)
	local seen, chosen = {}, {}
	while #chosen < most do
		local best, highest
		for _, state in ipairs(states) do
			local fresh = 0
			for _, branch in ipairs(state.branches) do if not seen[branch] then fresh = fresh + 1 end end
			local rank = fresh + (#chosen == 0 and 1000 * (state.case.part or 1) or 0)
			if fresh > 0 and (not highest or rank > highest) then best, highest = state, rank end
		end
		if not best then break end
		for _, branch in ipairs(best.branches) do seen[branch] = true end
		chosen[#chosen + 1] = best
	end
	return chosen
end
-- { old value, value of the modifiers, more }. A high value shows behind a rounding, a low one below a limit and
-- the lowest one below zero. With room, a skill without a duration or a cooldown gets one. With early, the names
-- before the write have modifiers too, and with tail only those behind its last line. last is for an output that is
-- written more than once: the modifiers count while it is above or below the last value.
local LATE_VALUES = {
	{ OLD, 3 }, { 0, 37 }, { OLD, -37, room = true }, { OLD, -250, early = true }, { OLD, 3, tail = true }, { OLD, -37, tail = true },
	{ 0, 3, last = "above" }, { 0, 37, last = "below" }, { 0, 37, last = "above", early = true }, { 0, 37, last = "below", early = true },
	{ 0, 37, last = "below", tail = true },
}
local function lateCases(write, states)
	local list = {}
	for _, state in ipairs(states) do
		local case, final = state.case, state.final
		for i, variant in ipairs(LATE_VALUES) do
			local old, value = unpack(variant, 1, 2)
			local tag = write.condition and { type = "Condition", var = write.condition, neg = true }
				or { type = "StatThreshold", stat = write.name, threshold = old, upper = true }
			if variant.last and type(final) == "number" and final == final and math.abs(final) < 1e15 then
				local step = math.max(math.abs(final), 1) * 2 ^ -40
				tag.threshold, tag.upper = variant.last == "above" and final + step or final - step, variant.last == "below" or nil
			end
			list[#list + 1] = { name = ("%s with an old %s, variant %d"):format(case.name, write.name, i), part = case.part, change = function(c)
				case.change(c)
				if variant.room then
					c.data.duration, c.data.cooldown = c.data.duration or 3.1, c.data.cooldown or 2.7
				end
				-- One of the names is a flag whose branch reads this.
				c.output.ElusiveEffectMod = c.output.ElusiveEffectMod or 40
				if old ~= 0 and not write.condition then c.output[write.name] = old end
				local function plant(rows)
					for _, row in ipairs(rows) do
						local name, kind, enemy, config = unpack(row, 1, 4)
						local db = enemy and c.actor.enemy.modDB or c.actor.modDB
						if kind ~= "LIST" or name == "SkillData" then
							db:NewMod(name, kind, kind == "LIST" and { key = "shadowLate", value = value } or value, config and "Config" or "Tree:1",
								0, 0, copyTable(tag))
						end
					end
				end
				plant(variant.tail and write.tail or write.rows)
				if variant.early then plant(write.early) end
			end }
		end
	end
	return list
end
-- A number that skillData had before the state writes another one
local function oldData(name, states)
	local list = {}
	for _, state in ipairs(states) do
		local case = state.case
		list[#list + 1] = { name = ("%s with an old skillData.%s"):format(case.name, name), part = case.part, change = function(c)
			case.change(c)
			c.set(c.data, name, OLD)
		end }
	end
	return list
end

-- A state that also runs the sections behind its own
local function toTheEnd(case) return { name = case.name .. " to the end", part = HEAD, change = case.change, late = case.late, of = case } end
-- The states that show the late writes of an output, as one line with the last value of the output in each
local function writerLine(name, states)
	local chosen, line = choose(states, LATE_CASES), { "writer", name }
	-- A state that names the output
	for _, state in ipairs(states) do
		if not name:find("^data ") and state.case.late and isValueInArray(state.case.late, name) then chosen[#chosen + 1] = state end
	end
	for _, state in ipairs(chosen) do
		local case, final = state.case, state.live[name]
		line[#line + 1] = table.concat({ (case.of or case).name, (case.of or case).part or 1, case.of and "to the end" or "", type(final) == "number" and ("%.17g"):format(final) or "" }, "\31")
	end
	return table.concat(line, "\t")
end
-- The states of these lines by output
local function readWriters(cases)
	local writers, known = {}, {}
	for _, case in ipairs(cases) do
		local key = case.name .. "\31" .. (case.part or 1)
		assert(not known[key], "two states have one name")
		known[key] = case
	end
	for name, rest in writerLines:gmatch("writer\t([^\t\n]+)([^\n]*)") do
		local states = {}
		for own, whole, final in rest:gmatch("\t([^\31]*\31%d+)\31([^\31]*)\31([^\t]*)") do
			local case = assert(known[own], own)
			states[#states + 1] = { case = whole ~= "" and toTheEnd(case) or case, final = tonumber(final) }
		end
		assert(states[1] and not writers[name], name)
		writers[name] = states
	end
	assert(next(writers), "no program found what the states write")
	return writers
end

local cases = {}
local caseFile = debug.getinfo(1, "S").source:match("^@(.*[\\/])") .. "shadow_offence_cases.lua"
local ran, wrongCases = {}, {}
if timing == 0 and #add > 0 then
	cases = dofile(caseFile)
	local function results()
		hash = 7
		calc(plainId(add[1]))
		return hash
	end
	label = "before the made states"
	local before = results()
	-- Only the cases that this text names, while working on them
	local wanted = os.getenv("POB_OFFENCE_CASE")
	-- For mutate_offence.py: only the states of the sections from this one on, without those of the head
	local from = tonumber(os.getenv("POB_OFFENCE_FROM"))
	for i = #cases, 1, -1 do
		-- The states of O-d and O-e need not run in every fixture.
		local part = cases[i].part or 1
		if wanted and not cases[i].name:find(wanted, 1, true) or from and (part < from or part == HEAD) or os.getenv("POB_OFFENCE_FEW") and part > 3 and part < HEAD then table.remove(cases, i) end
	end
	-- Returns the tables of the state at the end and at the entry.
	local function attempt(case)
		label = "made " .. case.name
		local undo, wrong = {}, stats.differences
		local live, entry
		-- order_offence.py has the late writes of O-e.
		making = { part = case.part or 1, gather = gather and case.part ~= PASSES and case.part ~= #SECTIONS, planted = case.planted, apply = function(env, actor, skill)
			making.applied = true
			-- The function of the skill would end the comparison before these sections.
			if making.part > 2 then
				local effect = skill.activeEffect.grantedEffect
				undo[#undo + 1] = { effect, "preDamageFunc", effect.preDamageFunc }
				effect.preDamageFunc = nil
			end
			case.change({ env = env, actor = actor, skill = skill, output = actor.output, data = skill.skillData, mods = skill.skillModList,
				flags = skill.activeEffect.statSet.skillFlags,
				-- Tables that outlive the calculation get their value back.
				set = function(t, key, value)
					undo[#undo + 1] = { t, key, t[key] }
					t[key] = value
				end })
			if making.gather then live, entry = skill, tablesOf(skill, actor.output, true) entry.output = actor.output end
		end }
		-- The checks below have to miss something in a few cases.
		if case.misses then sink = {} end
		local ok, err = pcall(calc, plainId(add[1]))
		for i = #undo, 1, -1 do undo[i][1][undo[i][2]] = undo[i][3] end
		if ok or err ~= "SHADOW STOP" then
			-- Lua raises: Rust has to refuse, which the probe cannot see. A state may also raise in a fixture
			-- that lacks what it needs. Another fixture has to compare it then.
			local why = not ok and current and (current.refused or run(current, lastPart(), 0))
			if case.raises and not ok and tostring(err):find(case.raises, 1, true) then
				if why then count(madeRefused, why) else differs("Lua raises and Rust does not refuse") end
			elseif why and not case.raises then
				ran[#ran + 1] = case.name .. ": Lua raises, Rust gives " .. why
			else
				differs("the made state ended with " .. tostring(err))
				wrongCases[#wrongCases + 1] = tostring(err)
			end
		elseif case.refuses and (not making.refused or not making.refused:find(case.refuses, 1, true)) then
			differs("no refusal, but " .. tostring(making.refused))
		elseif not case.refuses and making.refused then
			ran[#ran + 1] = case.name .. ": " .. making.refused
		end
		if case.misses then
			local why = table.concat(sink, "; ")
			sink = nil
			if why ~= case.misses then differs("the checks of made states give " .. why) end
		end
		if stats.differences > wrong then wrongCases[#wrongCases + 1] = case.name end
		current = nil
		if live then
			live = tablesOf(live, entry.output)
			entry.output = nil
		end
		return live, entry
	end
	-- Counts the state on its own, apart from those of the cases.
	local function attemptLate(case, kind)
		kind = kind or "lateStates"
		local counted, refused = stats.made, #ran
		local live, entry = attempt(case)
		stats[kind] = stats[kind] + stats.made - counted
		local fine = #ran == refused
		-- Rows of all names may refuse where the state alone does not.
		while #ran > refused do table.remove(ran) end
		return fine, live, entry
	end
	local writers = late and readWriters(cases) or {}
	for _, case in ipairs(late and {} or cases) do
		if caught() then break end
		local live, entry = attempt(case)
		if gather and live and not (case.refuses or case.raises or case.misses or case.planted or making.refused) then
			-- A later section can hold the first reader of a write.
			if (case.part or 1) < HEAD then
				local whole = toTheEnd(case)
				local fine, allLive, allEntry = attemptLate(whole, "repeats")
				if fine then case, live, entry = whole, allLive, allEntry end
			end
			local states, found = writes(live, entry), branchesOf()
			for name in pairs(states) do
				writers[name] = writers[name] or {}
				table.insert(writers[name], { case = case, branches = found, live = live[""] })
			end
		end
	end
	if gather then
		local names = {}
		for name in pairs(writers) do names[#names + 1] = name end
		table.sort(names)
		for _, name in ipairs(names) do out[#out + 1] = writerLine(name, writers[name]) end
	end
	if late and not wanted then
		local all, names = lateWrites(), {}
		stats.lateWrites = #all
		for i, write in ipairs(all) do
			if ownWrite(i) then
				local shown
				for _, case in ipairs(lateCases(write, writers[write.name] or {})) do
					if caught() then break end
					shown = attemptLate(case) or shown
				end
				if shown then stats.late = stats.late + 1 else notLate[#notLate + 1] = write.name end
			end
		end
		for name in pairs(writers) do if name:find("^data ") then names[#names + 1] = name end end
		table.sort(names)
		stats.oldData = #names
		for i, name in ipairs(names) do
			local cases = ownWrite(i) and oldData(name:sub(6), writers[name]) or {}
			if cases[1] then stats.oldDataTried = stats.oldDataTried + 1 end
			for _, case in ipairs(cases) do
				if caught() then break end
				attemptLate(case)
			end
		end
	end
	making = false
	-- Every fault was planted in one of the states.
	label = "after the made states"
	for name in pairs(noRoom) do
		if not caughtFaults[name] and not wanted and not from and not late and not caught() then differs("no state has room for the fault " .. name) end
	end
	-- The made states left nothing behind.
	label = "after the made states"
	if results() ~= before then differs("a made state left something behind") end
end

local function histogram(map)
	local list = {}
	for key, n in pairs(map) do list[#list + 1] = (key:gsub("[|\t\n]", " ")) .. "=" .. n end
	table.sort(list)
	return table.concat(list, "|")
end
stats.part = tonumber(latePart) or 0
local total = {}
for key, n in pairs(stats) do total[#total + 1] = key .. "=" .. n end
out[#out + 1] = "total\t" .. table.concat(total, "\t")
out[#out + 1] = "refused\t" .. histogram(refused)
out[#out + 1] = "madeRefused\t" .. histogram(madeRefused)
out[#out + 1] = "reached\t" .. histogram(reached)
out[#out + 1] = "madeReached\t" .. histogram(madeReached)
out[#out + 1] = "branches\t" .. table.concat(BRANCHES, "|")
out[#out + 1] = "notMade\t" .. table.concat(ran, "|"):gsub("[\t\n]", " ")
table.sort(notLate)
out[#out + 1] = "notLate\t" .. table.concat(notLate, "|")
out[#out + 1] = "wrong\t" .. table.concat(wrongCases, "|")
if first then out[#out + 1] = "first\t" .. first end
if queries then out[#out + 1] = "query\t" .. table.concat(queries, ", ") end
for part, list in ipairs(calls) do
	if #list > 0 then
		table.sort(list)
		out[#out + 1] = ("time%d\tup to %s: %d calls, median %.2f us, lowest %.2f, highest %.2f"):format(part, SECTIONS[part][1], #list,
			list[math.ceil(#list / 2)], list[1], list[#list])
	end
end
return table.concat(out, "\n")
