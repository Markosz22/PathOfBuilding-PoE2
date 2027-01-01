-- Compares a section of CalcOffence.lua with Rust: O-f, the ailments, with native/src/calc/offence_ailment.rs, or
-- O-g, the damage over time of the skill and the combined damage up to the end, with offence_dot.rs. Lua calculates
-- everything before, and its state at the start of the section is packed for Rust. A copy of CalcOffence.lua's text
-- has a probe at the start and one at the end, which can jump back to the start, so Lua runs the section again on
-- states that no candidate has.
-- Argument: fixture, "plain" or "shadow" (plain only prints the digest of every result), the number of made
-- states, the first of them, the number of repeats for the timings and the section, separated by \30.
local ffi = require("ffi")
local file, mode, states, firstState, timing, section = (...):match("^([^\30]+)\30(%a+)\30(%d+)\30(%d+)\30(%d+)\30(O%-[fg])$")
states, firstState, timing = tonumber(states), tonumber(firstState), tonumber(timing)
local input = assert(io.open(file, "rb"))
local xml = input:read("*a")
input:close()
local folder = debug.getinfo(1, "S").source:match("^@(.*[\\/])")

-- `dots` are the cfgs that the section makes, with their numbers in offence_shadow/ailment.rs, and `other` a cfg
-- that Rust does not make, because only the interface reads it.
local SECTION = section == "O-f" and {
	start = "\tlocal ailmentData = data.nonDamagingAilment", stop = "\t-- Calculate skill DOT components", cases = "shadow_ailment_cases.lua",
	dots = { bleedCfg = 0, poisonCfg = 1, igniteCfg = 2, OHbleedCfg = 6, OHpoisonCfg = 7, OHigniteCfg = 8, decayCfg = 9 },
} or {
	start = "\t-- Calculate skill DOT components", stop = "\toutput.CombinedDPS = output.CombinedDPS * bestCull * output.ReservationDpsMultiplier", last = true, cases = "shadow_dot_cases.lua",
	dots = { dotPhysicalCfg = 10, dotLightningCfg = 11, dotColdCfg = 12, dotFireCfg = 13, dotChaosCfg = 14 }, other = "dotCfg",
}
local ENTER = "::of_again:: canDealDamageOverTime, debuffDurationMult, quantityMultiplier, monsterLife = __of.enter(env, actor, activeSkill, passList, canDeal, canDealDamageOverTime, debuffDurationMult, quantityMultiplier, monsterLife) "
local LEAVE = "if __of.leave() then goto of_again end "
local source, start, stop = {}, nil, nil
for line in io.lines("src/Modules/CalcOffence.lua") do
	line = line:gsub("\r$", "")
	source[#source + 1] = line
	if line == SECTION.start then
		assert(not start, "the start of the section is not unique")
		start, source[#source] = #source, ENTER .. line
	elseif line == SECTION.stop then
		assert(not stop and start, "the end of the section is not unique")
		stop, source[#source] = #source, SECTION.last and line .. " " .. LEAVE or LEAVE .. line
	end
end
assert(stop, "the end of the section moved")
-- The packs of shadow_offence.lua
local shared
do
	local input = assert(io.open(folder .. "shadow_offence.lua", "rb"))
	local all = input:read("*a"):gsub("\r\n", "\n")
	input:close()
	local from, to = all:find("\nlocal packed\n", 1, true), all:find("\nlocal reply = ffi.new", 1, true)
	assert(from and to and from < to, "the packs of shadow_offence.lua moved")
	shared = all:sub(from, to)
end

package.preload["Modules.NativeSnapshot"] = function() return { attach = function() end } end
local init = assert(loadfile("native/src/worker.lua"))("profile")
dofile(folder .. "link_order.lua")
local calcs = require("Modules.CalcBase")
-- shadow_ailment.py names the library with the planted faults.
local lib = ffi.load(os.getenv("POB_AILMENT_DLL") or "../native/target/release/pob_power.dll")
local D = require("Modules.NativeData")(lib)
ffi.cdef[[
typedef struct PobAilmentShadow PobAilmentShadow;
typedef struct { uint32_t canDeal, passes[2], section; double debuffDuration, quantityMultiplier, monsterLife; } PobAilmentEntry;
const char *pob_offence_texts(uint32_t, size_t *);
const char *pob_ailment_load(const char *, size_t, const uint32_t *, size_t, const PobOffenceSkill *, const PobAilmentEntry *, PobAilmentShadow **, size_t *);
const char *pob_ailment_run(PobAilmentShadow *, const PobOffenceSkill *, uint32_t, double *, size_t *);
const char *pob_ailment_compare(const PobAilmentShadow *, const char *, size_t, const uint32_t *, size_t, size_t *);
void pob_ailment_free(PobAilmentShadow *);
// Only in the library of mutate_ailment.py
void pob_ailment_faults(const char *, size_t, const uint32_t *, size_t, const PobOffenceSkill *, const PobAilmentEntry *, uint32_t, uint8_t *);
]]
local length, nanoseconds = ffi.new("size_t[1]"), ffi.new("double[1]")
local function text(pointer)
	return pointer ~= nil and ffi.string(pointer, tonumber(length[0])) or nil
end
local TEXTS = {}
-- One of the texts is empty.
for line in (text(lib.pob_offence_texts(1, length)):gsub("\n$", "") .. "\n"):gmatch("([^\n]*)\n") do TEXTS[#TEXTS + 1] = line end
local P = assert(loadstring("local ffi, TEXTS, NONE = ...\n" .. shared
	.. "\nreturn { context = context, packEntry = packEntry, packAfter = packAfter, attach = attach, shallow = shallow, watched = watched, chain = chain }"))(ffi, TEXTS, 0xFFFFFFFF)
local shallow = P.shallow

local out = {}
local stats = { candidates = 0, calls = 0, served = 0, made = 0, planted = 0, differences = 0 }
local refused, times, shownDifferences, label = {}, {}, {}, nil
local function differs(why)
	stats.differences = stats.differences + 1
	if #shownDifferences < 40 then shownDifferences[#shownDifferences + 1] = "difference\t" .. (label .. ": " .. why):gsub("[\t\r\n]", " "):sub(1, 700) end
end
local function count(why) refused[why] = (refused[why] or 0) + 1 end

---------------------------------------------------------------------------
-- One state: packed, run and compared

local DOTS = {}
for name in pairs(SECTION.dots) do DOTS[#DOTS + 1] = name end
table.sort(DOTS, function(a, b) return SECTION.dots[a] < SECTION.dots[b] end)
local current
local function begin(ctx, passList, canDeal, overTime, debuff, quantity, life)
	local actor, skill, output = ctx.actor, ctx.skill, ctx.actor.output
	for _, name in ipairs(DOTS) do skill[name] = nil end
	if ctx.flags.attack then ctx.hands[1].output, ctx.hands[2].output = output.MainHand, output.OffHand end
	local entry = ffi.new("PobAilmentEntry")
	for i, kind in ipairs(calcs.damageQueries.types) do if canDeal[kind] then entry.canDeal = entry.canDeal + 2 ^ (i - 1) end end
	if overTime then entry.canDeal = entry.canDeal + 32 end
	entry.section, entry.debuffDuration, entry.quantityMultiplier, entry.monsterLife = section == "O-g" and 1 or 0, debuff, quantity, life
	for i, pass in ipairs(passList) do
		local code = pass.cfg == skill.skillCfg and 3 or pass.cfg == skill.weapon1Cfg and 1 or pass.cfg == skill.weapon2Cfg and 2
		entry.passes[i - 1] = assert(code, "another cfg of a pass")
		assert(pass.output == (code == 3 and output or output[code == 1 and "MainHand" or "OffHand"]) and (code == 3 or pass.cfg.skillStats == pass.output))
		if code < 3 then ctx.hands[code + 2].output = pass.source end
	end
	ctx.passed, ctx.passes, ctx.refused = true, passList, nil
	ctx.handle, ctx.pack = P.packEntry(ctx)
	if ctx.handle.broken then return "pack: " .. ctx.handle.broken end
	local why = D.loadStatic()
	assert(not why, why)
	ctx.data, why = D.captureSkill(ctx.env, skill)
	if not ctx.data then return "data: " .. why end
	ctx.words, why = P.attach(ctx)
	if not ctx.words then return why end
	ctx.entry = entry
	local message, shadow = ffi.new("uint32_t[?]", #ctx.words, ctx.words), ffi.new("PobAilmentShadow *[1]")
	why = text(lib.pob_ailment_load(ctx.pack, #ctx.pack, message, #ctx.words, ctx.data, entry, shadow, length))
	if why then error(label .. ": " .. why, 0) end
	ctx.shadow = ffi.gc(shadow[0], lib.pob_ailment_free)
	ctx.watched, ctx.before = P.watched(ctx), {}
	for name, t in pairs(ctx.watched) do ctx.before[name] = shallow(t) end
	ctx.outputs = {}
	for _, t in ipairs({ output, output.MainHand or {}, output.OffHand or {} }) do ctx.outputs[#ctx.outputs + 1] = { now = t, entry = shallow(t) } end
end
-- The conditions of a cfg as a query sees them. The metatable of an ailment's cfg has a function, which looks at the
-- skill's cfg and then at that of the pass, so their names are all there are.
local function visible(ctx, cond)
	local all = {}
	local function collect(t)
		while type(t) == "table" do
			for name in pairs(t) do all[name] = cond[name] end
			t = (getmetatable(t) or {}).__index
		end
	end
	collect(cond)
	collect(ctx.skill.skillCfg.skillCond)
	for _, pass in ipairs(ctx.passes) do collect(pass.cfg.skillCond) end
	return all
end
-- The pack of Lua's state at the end, with the cfgs of the ailments, which stay readable for the next section
local function finish(ctx)
	local skill, kept, dots = ctx.skill, #ctx.cfgs, {}
	local none = not (ctx.passes[1] or {}).hand
	for _, name in ipairs(DOTS) do
		local cfg = skill[name]
		if cfg then
			cfg = shallow(cfg)
			cfg.skillCond = cfg.skillCond and visible(ctx, cfg.skillCond)
			ctx.cfgs[#ctx.cfgs + 1] = cfg
			local number = SECTION.dots[name]
			-- The first cfgs of the ailments are those of the main hand or of a skill without weapons.
			dots[#dots + 1] = number < 3 and ctx.flags.attack and number + 3 or number
		end
	end
	local pack, broken = P.packAfter(ctx)
	for i = kept + 1, #ctx.cfgs do ctx.cfgs[i] = nil end
	assert(pack, broken)
	return pack, ffi.new("uint32_t[?]", #dots + 1, dots), #dots
end
-- What the section wrote outside the pack
local function written(ctx)
	for name, t in pairs(ctx.watched) do
		local before = ctx.before[name]
		for key, value in pairs(t) do
			local own = name == "skill"
			own = not own or not SECTION.dots[key] and key ~= SECTION.other
			if own and not rawequal(before[key], value) then return ("%s.%s was written"):format(name, tostring(key)) end
		end
		for key in pairs(before) do if t[key] == nil then return ("%s.%s was removed"):format(name, tostring(key)) end end
	end
end
-- The outputs that the late states know
local known = {}
local function unknown(ctx)
	for name, before in pairs(ctx.outputs) do
		for key, value in pairs(ctx.outputs[name].now) do
			if before.entry[key] ~= value and type(value) == "number" and not known[key] then return key end
		end
	end
end
-- Runs Rust on the entry state and compares it. Returns why Rust refuses, or false and the differences.
local function compare(ctx, pack, dots, size)
	local why = text(lib.pob_ailment_run(ctx.shadow, ctx.data, 0, nanoseconds, length))
	if why then return why end
	return false, text(lib.pob_ailment_compare(ctx.shadow, pack, #pack, dots, size, length))
end

local made
-- Wrong states of Lua, each of which the comparison has to report: { what, table, key, value }
local function plantsOfAilments(ctx)
	local skill, output = ctx.skill, ctx.passes[1].output
	local first, last = skill.bleedCfg or skill.OHbleedCfg, skill.OHigniteCfg or skill.igniteCfg
	local function beyond(x) return x + math.abs(x) * 2.3e-16 end
	return {
		{ "cfg ", first, "flags", bit.bxor(first.flags, ModFlag.Area) }, { "cfg ", last, "flags", last.flags + ModFlag.Weapon1H },
		{ "cfg ", last, "keywordFlags", 0 }, { "cfg ", first, "skillName", "Another skill" }, { "cfg ", first, "overrideCond", { BleedAggravated = true } },
		{ "cfg ", first, "skillCond", setmetatable({ CriticalStrike = false }, { __index = first.skillCond }) }, { "cfg ", first, "skillCond", nil }, { "cfg ", first, "skillDist", 987 },
		{ "cfg 9", skill.decayCfg, "keywordFlags", KeywordFlag.FireDot }, { "no cfg", skill, "decayCfg", nil }, { "skill.shadowCfg was written", skill, "shadowCfg", {} },
		{ "PoisonDPS", output, "PoisonDPS", beyond(output.PoisonDPS) }, { "BleedDuration", ctx.actor.output, "BleedDuration", beyond(ctx.actor.output.BleedDuration) },
		{ "ignite", ctx.flags, "ignite", false }, { "of the other pack: Nil / Num(0.0)", output, "NewShadowOutput", 0 }, { "CriticalStrike", ctx.passes[1].cfg.skillCond, "CriticalStrike", true },
	}
end
local function plant(ctx)
	for i, entry in ipairs((made.plants or plantsOfAilments)(ctx)) do
		local what, t, key, value = unpack(entry, 1, 4)
		local saved = rawget(t, key)
		t[key] = value
		local pack, dots, size = finish(ctx)
		local difference = select(2, compare(ctx, pack, dots, size)) or written(ctx) or what == "no cfg" and size < #DOTS and "no cfg" or "nothing"
		t[key] = saved
		if difference:find(what, 1, true) then stats.planted = stats.planted + 1 else differs(("planted %d, %s of %s: %s"):format(i, tostring(key), what, difference)) end
	end
end

---------------------------------------------------------------------------
-- Lines of the section that ran

-- Compiled code runs no line hook, so the copy is interpreted while states are made.
local covered = {}
local function cover(on)
	if not on then return debug.sethook() end
	debug.sethook(function(_, line)
		if line > start and (line < stop or line == stop and SECTION.last) and not covered[line] and debug.getinfo(2, "S").source == "=CalcOffence.lua" then covered[line] = true end
	end, "l")
end

---------------------------------------------------------------------------
-- States that no candidate has

made = assert(loadfile(folder .. SECTION.cases))(calcs, P.chain, shallow, folder)
for _, list in ipairs({ made.written, made.pairs or {} }) do for _, name in ipairs(list) do known[name] = true end end
-- Planted faults of the library, each of which a made state has to show
local faults = tonumber(os.getenv("POB_AILMENT_FAULTS") or "0")
local shown, found = {}, ffi.new("uint8_t[?]", faults + 1)

local making, handed, restore, restored
local function enter(env, actor, skill, passList, canDeal, overTime, debuff, quantity, life)
	if mode == "plain" then return overTime, debuff, quantity, life end
	if not making then
		handed = { overTime, debuff, quantity, life }
		current = P.context(env, actor, skill)
		stats.calls = stats.calls + 1
		restore = states > 0 and not restored and actor == (env.minion or env.player) and made.save(current, passList, canDeal)
	elseif making.case then
		local ctx = current
		making.restore()
		overTime, debuff, quantity, life = making.case.apply(ctx, passList, canDeal, unpack(handed))
		-- A made state may add a type to the skill, whose table the first pack knows.
	else
		-- The state of the candidate again, for the rest of the calculation
		making.restore()
		return unpack(handed)
	end
	current.refused = begin(current, passList, canDeal, overTime, debuff, quantity, life)
	if making then cover(true) end
	return overTime, debuff, quantity, life
end
local function leave()
	if mode == "plain" then return false end
	cover(false)
	if making and not making.case then
		making = nil
		return false
	end
	local ctx = current
	local pack, dots, size, why, difference
	if not ctx.refused then
		pack, dots, size = finish(ctx)
		why, difference = compare(ctx, pack, dots, size)
	else
		why = ctx.refused
	end
	local outer = label
	if making then label = label .. ", state " .. making.case.name end
	if why then
		count(why)
		if why:find("^SHADOW") then differs(why) end
		if making and making.case.refused ~= why and not making.case.random then differs("Rust refuses: " .. why) end
	else
		if making and making.case.refused then differs("Rust does not refuse") end
		difference = difference or written(ctx)
		local new = making and not making.case.random and unknown(ctx)
		if new then
			known[new] = true
			differs("no late state for " .. new)
		end
		if difference then differs(difference) else
			local name = making and "made" or "served"
			stats[name] = stats[name] + 1
			if timing > 0 and not making then
				lib.pob_ailment_run(ctx.shadow, ctx.data, 20, nanoseconds, length)
				assert(not text(lib.pob_ailment_run(ctx.shadow, ctx.data, timing, nanoseconds, length)))
				times[#times + 1] = nanoseconds[0] / 1000
			end
		end
	end
	if making and making.at == 1 and not why and not difference then plant(ctx) end
	-- Rust answers as it has to here, so a fault shows when its answer changes.
	if faults > 0 and not difference and (not why or making and making.case.refused == why) then
		local words = ffi.new("uint32_t[?]", #ctx.words, ctx.words)
		lib.pob_ailment_faults(ctx.pack, #ctx.pack, words, #ctx.words, ctx.data, ctx.entry, faults, found)
		for fault = 1, faults do
			if found[fault] > 0 and not shown[fault] then shown[fault] = making and making.case.name or "a candidate" end
		end
	end
	label = outer
	-- The made states follow the first call that Rust serves, that for the minion if there is one.
	if not making and restore and not why and not difference then
		making, restored = { restore = restore, at = firstState - 1 }, true
		states = states + making.at
	end
	if not making then return false end
	making.at = making.at + 1
	making.case = making.at <= states and made.case(making.at, ctx) or nil
	return true
end

local own = setmetatable({}, { __index = calcs })
local chunk = assert(loadstring(table.concat(source, "\n"), "=CalcOffence.lua"))
setfenv(chunk, setmetatable({
	require = function(name) return name == "Modules.CalcBase" and own or require(name) end,
	__of = { enter = enter, leave = leave },
}, { __index = _G }))
if states > 0 then jit.off(chunk, true) end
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
label = "init"
local calc = init(xml, -assert(index))
local hash, offences = 7, 0
local perform = calcs.perform
calcs.perform = function(env, ...)
	local result = perform(env, ...)
	for _, actor in ipairs({ env.player, env.minion or {}, env.enemy }) do
		for _, t in ipairs({ actor.output or {}, actor.output and actor.output.MainHand or {}, actor.output and actor.output.OffHand or {} }) do hash = digest(hash, t) end
	end
	return result
end
calcs.offence = function(...)
	offences = offences + 1
	return own.offence(...)
end

local add, remove = {}, {}
for id, node in pairs(build.spec.nodes) do
	if id > 0 and node.modKey ~= "" then
		if node.alloc then remove[#remove + 1] = id elseif node.path and node.pathDist < 9 then add[#add + 1] = id end
	end
end
for _, list in ipairs({ add, remove }) do table.sort(list) end
local function each(name, list, limit)
	for i = 1, math.min(limit, #list) do
		label = name .. " " .. list[i]
		stats.candidates = stats.candidates + 1
		calc(build.spec.nodes[list[i]].alloc and -list[i] or list[i])
	end
end
local few = tonumber(os.getenv("POB_AILMENT_CANDIDATES")) or 60
each("add", add, few)
each("remove", remove, few)
out[#out + 1] = ("digest\t%s\t%d"):format(bit.tohex(hash), offences)
if mode == "plain" then return table.concat(out, "\n") end

table.sort(times)
out[#out + 1] = "named\t" .. made.named
for _, line in ipairs({ start, stop }) do out[#out + 1] = "line\t" .. line end
for line in pairs(covered) do out[#out + 1] = "covered\t" .. line end
for why, n in pairs(refused) do out[#out + 1] = ("refused\t%d\t%s"):format(n, (why:gsub("[\t\r\n]", " "))) end
for fault = 1, faults do out[#out + 1] = ("fault\t%d\t%s"):format(fault, (shown[fault] or ""):gsub("[\t\r\n]", " "):sub(1, 300)) end
if times[1] then out[#out + 1] = ("time\t%.2f\t%.2f\t%d"):format(times[math.ceil(#times / 2)], times[#times], #times) end
for _, line in ipairs(shownDifferences) do out[#out + 1] = line end
local total = {}
for key, value in pairs(stats) do total[#total + 1] = key .. "=" .. value end
table.sort(total)
out[#out + 1] = "total\t" .. table.concat(total, "\t")
return table.concat(out, "\n")
