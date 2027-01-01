-- Synthetic fixtures only. Node Power rankings through the production
-- route (NativePower.calculate in a coroutine, as CalcsTab:BuildPower runs
-- it, with POB_NATIVE_RANKING=1 set by ranking.py) against rankings with
-- pure Lua calculations: the NativeCalcs adapters swapped back to their Lua
-- functions, calculator and base included. Runs from src/.
-- Modes: check (all six stats), edits (an edit between two rankings for each
-- input), skips (stats ranked without offence against the full calculation),
-- chain (every stat of NativeChain.lua for every candidate), chainmods (with modifiers that no fixture has),
-- stats (rankings by them), dps (rankings by DPS of any build, also one that Rust refuses),
-- selfcheck (a wrong Rust value must disable the route), cancel (while
-- the workers rank), routes (main-state scores of refused keys against the
-- workers'), errors (injected), frame (CalcsTab:BuildPower), steps,
-- measure:main|workers, lifeconv (harness-only row), time.
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
arg = {}
local ffi = require("ffi")
ffi.cdef[[void Sleep(unsigned long);]]
local file, mode = (...):match("^([^\30]+)\30(.*)$")
local lines = { }
local function say(...) lines[#lines + 1] = string.format(...) end
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
dofile("Modules/NativeItems.lua")
dofile("HeadlessWrapper.lua")
-- The headless GetTime returns 0, so no frame budget would ever end
GetTime = function() return os.clock() * 1000 end
local messages = { }
local originalLog = ConPrintf
ConPrintf = function(format, ...)
	local text = string.format(format, ...)
	if text:find("Node Power", 1, true) then messages[#messages + 1] = text end
	return originalLog(format, ...)
end
local input = assert(io.open(file, "rb"))
loadBuildFromXML(input:read("*a"))
input:close()
build.buildFlag = true
runCallback("OnFrame")
assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
local tab = build.calcsTab
local np = require("Modules.NativePower")
local calcs = tab.calcs
local STATS = { "Life", "Mana", "Str", "Dex", "Int", "TotalAttr" }

local function bits(n) return ffi.string(ffi.new("double[1]", n), 8) end
local function rebuild()
	build.buildFlag = true
	runCallback("OnFrame")
	assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
end
local function selectStat(stat)
	for _, entry in ipairs(data.powerStatList) do
		if entry.stat == stat then
			tab.powerStat = entry
			return
		end
	end
	error("no power stat " .. stat)
end
local function powers()
	local out = { }
	for id, node in pairs(build.spec.nodes) do
		if node.power and (node.power.singleStat or node.power.pathPower) then
			out[id] = { node.power.singleStat, node.power.pathPower }
		end
	end
	return out
end

local function rankLua()
	local saved = { }
	for name, f in pairs(np.reference) do saved[name], calcs[name] = calcs[name], f end
	wipeGlobalCache()
	rebuild()
	local ok, result = pcall(function()
		tab.powerMax, tab.pathPowerQueue = nil, nil
		tab:PowerBuilder()
		if tab.pathPowerQueue then tab:PathPowerBuilder() end
		return powers()
	end)
	for name, f in pairs(saved) do calcs[name] = f end
	wipeGlobalCache()
	rebuild()
	assert(ok, result)
	return result
end

-- The production ranking: nodes, then the paths it queues.
-- Every snapshot runs its self-tests and only counts decide where refused keys are scored, unless a mode takes the production settings
local production = false
local function settings(r)
	r.checks, r.limits.loaded = not production, production and 16 or nil
end
-- Also for the first ranking, which creates the module
local createRanking = require("Modules.NativeRanking")
package.loaded["Modules.NativeRanking"] = function(...)
	local r = createRanking(...)
	settings(r)
	return r
end
-- Where refused keys are scored. Without a side, by the counts
local function route(r, side)
	r.limits.minimum, r.limits.fraction = 256, 0.25
	if side == "workers" then r.limits.minimum, r.limits.fraction = -1, 0
	elseif side == "main" then r.limits.minimum = 1e9 end
end
local function rankNative()
	if np.ranking() then settings(np.ranking()) end
	tab.powerMax, tab.pathPowerQueue = nil, nil
	local info = { longest = 0 }
	local co = coroutine.create(function()
		tab:PowerBuilder()
		assert(not tab.nativePowerRequest, "workers still run after the ranking of the nodes")
		local r = np.ranking()
		info.nodes = r and r.last
		if tab.pathPowerQueue then
			info.queue = tab.pathPowerQueue
			if r then r.last = nil end
			tab:PathPowerBuilder()
			info.paths = r and r.last
		end
	end)
	local start = os.clock()
	repeat
		local before = os.clock()
		local ok, err = coroutine.resume(co, tab)
		info.longest = math.max(info.longest, os.clock() - before)
		assert(ok, err)
		if coroutine.status(co) == "dead" then break end
		ffi.C.Sleep(0)
		assert(os.clock() - start < 600, "ranking timeout")
	until false
	return powers(), info, os.clock() - start
end

local function compare(label, want, got)
	local function order(t)
		local ids = { }
		for id, v in pairs(t) do if v[1] then ids[#ids + 1] = id end end
		table.sort(ids, function(a, b)
			if t[a][1] ~= t[b][1] then return t[a][1] > t[b][1] end
			return a < b
		end)
		return table.concat(ids, ",")
	end
	local count = 0
	for id, v in pairs(want) do
		local g = got[id]
		assert(g, string.format("%s: node %d has no native power", label, id))
		for i = 1, 2 do
			local a, b = v[i], g[i]
			assert((a == nil) == (b == nil) and (a == nil or bits(a) == bits(b)),
				string.format("%s: node %d %s Lua %s native %s", label, id, i == 1 and "single" or "path",
					a and ("%.17g"):format(a) or "nil", b and ("%.17g"):format(b) or "nil"))
		end
		count = count + 1
	end
	for id in pairs(got) do assert(want[id], string.format("%s: node %d has no Lua power", label, id)) end
	assert(order(want) == order(got), label .. ": the sorted order differs")
	return count
end

local function describe(last)
	if not last then return "none" end
	local refusals = { }
	for why, n in pairs(last.refusals or { }) do refusals[#refusals + 1] = why .. "=" .. n end
	table.sort(refusals)
	return string.format("%s served=%d refused=%d by=%s built=%s [%s]", last.route or "?", last.served or 0,
		last.refused or 0, last.refusedRoute or "-", tostring(last.built or false), table.concat(refusals, " "))
end

-- What Rust reads of the skills, as text by kind. The chain packs it once per build at the entry of calcs.perform, so a
-- candidate that Rust serves may not change it.
local SKIP = { actor = true, parent = true, modDB = true, socketGroup = true, skillGrantedEffect = true, grantedEffect = true, srcInstance = true,
	gemData = true, skill = true, env = true, breakdown = true, build = true, statSet = true, minion = true }
local function serialize(v, depth, seen)
	if type(v) == "number" then return ("%.17g"):format(v) end
	if type(v) ~= "table" then return (type(v) == "string" or type(v) == "boolean" or v == nil) and tostring(v) or type(v) end
	if seen[v] then return "seen" end
	assert(depth < 8, "serialize: too deep")
	seen[v] = true
	local out = { }
	for k, x in pairs(v) do
		-- skillGem is a table of the game data, so its address tells which one it is.
		if not SKIP[k] and type(k) ~= "table" then
			out[#out + 1] = tostring(k) .. "=" .. (k == "skillGem" and tostring(x) or serialize(x, depth + 1, seen))
		end
	end
	table.sort(out)
	seen[v] = nil
	return "{" .. table.concat(out, ",") .. "}"
end
-- calcs.perform writes these to skillData. Rust calculates them for every candidate (start.rs, chain.rs Chain::reserve).
local RESERVED = { spiritReservationFlat = true, spiritReservationPercent = true, triggered = true, triggerTime = true }
for _, pool in ipairs({ "Life", "Mana", "Spirit" }) do
	for _, name in ipairs({ "ReservationFlatForced", "ReservationPercentForced", "ReservedBase", "ReservedPercent" }) do RESERVED[pool .. name] = true end
end
-- packed: at the entry of calcs.perform, and not at that of calcs.offence, where the modifiers and Decay are results of
-- Rust
local function skillState(env, main, packed)
	local state = { }
	local function put(kind, ...)
		local out = { state[kind] }
		for i = 1, select("#", ...) do out[#out + 1] = serialize((select(i, ...)), 0, { }) end
		state[kind] = table.concat(out, "\n")
	end
	local function rows(kind, list)
		local out = { state[kind] }
		for i, mod in ipairs(list or { }) do out[#out + 1] = serialize(mod, 0, { }) end
		state[kind] = table.concat(out, "\n")
	end
	for _, skill in ipairs(env.player.activeSkillList) do
		local kind = skill == main and "main " or "other "
		rows(kind .. "base rows", skill.baseSkillModList)
		local values = skill.skillData
		if not packed then
			values = { }
			for key, value in pairs(skill.skillData) do if not RESERVED[key] then values[key] = value end end
		end
		put(kind .. "skillData", values)
		put(kind .. "cfgs", skill.skillCfg, skill.weapon1Cfg, skill.weapon2Cfg)
		put(kind .. "flags", skill.skillFlags, skill.skillTypes, skill.activeEffect.statSet and skill.activeEffect.statSet.skillFlags)
		if packed then
			put("self cast", skill.activeEffect.srcInstance and skill.activeEffect.srcInstance.selfCast)
			put("decay", not skill.skillData.decayPerSecond and not skill.skillData.decayRemovedPerSecond
				and calcs.performPrivate.getDecaySkillData(env, skill) or nil)
		end
	end
	put("weapons", env.player.weaponData1, env.player.weaponData2)
	rows("items", env.itemModDB)
	if packed then
		-- The items are those of the build, so their addresses tell which ones they are.
		local worn = { level = env.player.level }
		for slot, item in pairs(env.player.itemList) do worn[slot] = tostring(item) end
		for _, kind in ipairs({ "flasks", "charms", "equippedCharms" }) do
			for item, on in pairs(env[kind] or { }) do worn[kind .. tostring(item)] = on end
		end
		for item, index in pairs(env.itemSlotIndex or { }) do worn["index" .. tostring(item)] = index end
		put("worn", worn, env.itemModDB.multipliers, env.talismanModList)
		rows("weapon rows", env.weaponModList1)
		for _, need in ipairs(env.requirementsTable or { }) do put("requirements", need.source, need.Str, need.Dex, need.Int) end
	end
	for name, list in pairs(env.itemModDB.mods or { }) do state["items " .. name] = serialize(list, 0, { }) end
	return state
end

-- Every stat of the chain (NativeChain.lua) against the full Lua calculation, for all node and path candidates. planted:
-- nodes that a control changed, by its name, which Rust has to refuse although it serves the node without the change
local function checkChain(label, planted)
	selectStat("TotalEHP")
	local _, info = rankNative()
	local r = np.ranking()
	local snap = r.current()
	local off = not snap and "no snapshot" or snap.chainOff
	if off then
		say("%s off | %s", label, off)
		return
	end
	local chain = r.chain
	local lib = ffi.load("../native/target/release/pob_power.dll")
	local D = require("Modules.NativeData")(lib)
	assert(not D.loadStatic())
	-- As NativeRanking.lua builds it for a stat of calcs.offence
	local misc = calcs.getMiscCalculator(build, true, require("Modules.NativeSlots")(lib, build), true)
	local offenceSnap = r.snapshots.buildChain(function(override, full) return misc(override, false, nil, true, not full) end, build,
		function() end, true, chain, true)
	local offenceOff = offenceSnap.chainOff
	misc = tab:GetMiscCalculator()
	local list, encoded, overrides, defences = { }, { }, { }, 0
	for _, entry in ipairs(data.powerStatList) do
		if chain.position[entry.stat] then
			list[chain.position[entry.stat] + 1] = entry
			if chain.needs[entry.stat] ~= chain.OFFENCE then defences = defences + 1 end
		end
	end
	local ids = { }
	for id, node in pairs(build.spec.nodes) do
		if node.modKey ~= "" and (node.alloc or node.path) then ids[#ids + 1] = id end
	end
	table.sort(ids)
	local function add(nodes, remove)
		local set, code = { }, #nodes > 1 and { 0, remove and -1 or 1 } or { }
		for _, node in ipairs(nodes) do
			set[node] = true
			code[#code + 1] = node.alloc and -node.id or node.id
		end
		encoded[#encoded + 1], overrides[#overrides + 1] = code, remove and { removeNodes = set } or { addNodes = set }
	end
	for _, id in ipairs(ids) do
		local node = build.spec.nodes[id]
		add({ node }, node.alloc)
		local path = node.alloc and node.depends or node.path
		if path and #path > 1 then add(path, node.alloc) end
	end
	local count, size = #encoded, 0
	for _, code in ipairs(encoded) do size = size + #code end
	local flat, ends, n = ffi.new("int32_t[?]", size), ffi.new("uint32_t[?]", count), 0
	for i, code in ipairs(encoded) do
		for _, id in ipairs(code) do flat[n], n = id, n + 1 end
		ends[i - 1] = n
	end
	-- What a run calculates besides calcs.defence, as in C.needs
	local ESTIMATIONS, OFFENCE = 1, chain.OFFENCE
	local function run(snap, width, needed, threads)
		local values, codes = ffi.new("double[?]", count * width), ffi.new("uint32_t[?]", count)
		local t0 = os.clock()
		chain.run(snap, flat, ends, count, 0, width, needed, threads, values, codes)
		return { snap = snap, width = width, needed = needed, values = values, codes = codes, ms = (os.clock() - t0) * 1000 }
	end
	local runs = { run(snap, defences, ESTIMATIONS, 1), run(snap, defences, ESTIMATIONS, 4), run(snap, defences, 0, 1) }
	if not offenceOff then
		runs[4], runs[5] = run(offenceSnap, #list, OFFENCE, 1), run(offenceSnap, #list, OFFENCE, 4)
	end
	for i, first in pairs({ [2] = runs[1], [5] = runs[4] }) do
		for k = 0, count - 1 do
			assert((runs[i].codes[k] == 0) == (first.codes[k] == 0) and
				(first.codes[k] == 0 or chain.why(first.snap, first.codes[k]) == chain.why(runs[i].snap, runs[i].codes[k])), "chain: other codes with threads")
		end
	end
	local served = { }
	for i, each in ipairs(runs) do
		served[i] = 0
		for k = 0, count - 1 do if each.codes[k] == 0 then served[i] = served[i] + 1 end end
	end

	-- The skills at the entries of calcs.perform and calcs.offence, and what Lua exports of the main one
	local perform, offence, entry, state, exported, same = calcs.perform, calcs.offence, nil, nil, nil, nil
	calcs.perform = function(env, ...)
		local skill = env.player.mainSkill
		local finish = require("Modules.NativePerform").begin(env)
		entry = skillState(env, skill, true)
		if exported then same = D.compare(exported, env, skill) else exported = assert(D.captureSkill(env, skill)) end
		finish()
		return perform(env, ...)
	end
	calcs.offence = function(env, actor, skill)
		if actor == env.player and skill == actor.mainSkill then
			state = skillState(env, skill)
			for kind, text in pairs(entry) do state["packed " .. kind] = text end
		end
		return offence(env, actor, skill)
	end
	local function full(override)
		entry, state, same = nil, nil, nil
		local out = misc(override, false, nil, false, false)
		return out, state, same
	end
	local compared, wrong, first, skills, changed = 0, 0, nil, 0, { }
	local _, base
	if not offenceOff then
		_, base = full({ addNodes = { } })
		assert(base, "chain: no calcs.offence")
	end
	local function skillsDiffer(state)
		local kinds = { }
		for kind, text in pairs(base) do if state[kind] ~= text then kinds[#kinds + 1] = kind end end
		for kind in pairs(state) do if base[kind] == nil then kinds[#kinds + 1] = kind end end
		table.sort(kinds)
		return table.concat(kinds, ", ")
	end
	-- At most 1200 candidates in Lua, spread over the tree, or all
	local step = os.getenv("POB_CHAIN_ALL") and 1 or math.max(1, math.ceil(count / 1200))
	for i = 0, count - 1, step do
		local any
		for _, each in ipairs(runs) do any = any or each.codes[i] == 0 end
		if any then
			local out, own, why = full(overrides[i + 1])
			for number, each in ipairs(runs) do
				if each.codes[i] == 0 then
					for k = 1, each.width do
						local need = chain.needs[list[k].stat]
						if need == 0 or need == each.needed then
							local want, got = out[list[k].stat] or 0, each.values[i * each.width + k - 1]
							compared = compared + 1
							if bits(got) ~= bits(want) then
								wrong = wrong + 1
								first = first or string.format("candidate %d (%s) %s run %d: Rust %.17g, Lua %.17g", i, table.concat(encoded[i + 1], ","), list[k].stat, number, got, want)
							end
						end
					end
				end
			end
			if runs[4] and runs[4].codes[i] == 0 then
				skills = skills + 1
				local kinds = skillsDiffer(own) .. (why and " Rust: " .. why or "")
				if kinds ~= "" then changed[#changed + 1] = string.format("candidate %d (%s): %s", i, table.concat(encoded[i + 1], ","), kinds) end
			end
		end
	end
	assert(wrong == 0, string.format("chain: %d of %d values differ, first %s", wrong, compared, tostring(first)))
	assert(#changed == 0, string.format("chain: %d of %d candidates change a skill, first %s", #changed, skills, tostring(changed[1])))
	local function reasons(run)
		local why, out = { }, { }
		for i = 0, count - 1 do
			if run.codes[i] ~= 0 then
				local text = chain.why(run.snap, run.codes[i])
				why[text] = (why[text] or 0) + 1
			end
		end
		for text, n in pairs(why) do out[#out + 1] = text .. "=" .. n end
		table.sort(out)
		return table.concat(out, ", ")
	end
	-- So that equal values are not only those of the base
	local moved = 0
	if runs[4] then
		local of = ffi.new("double[?]", #list)
		chain.run(offenceSnap, nil, nil, 1, 0, #list, OFFENCE, 1, of, ffi.new("uint32_t[1]"))
		for i = 0, count - 1 do
			local other = false
			for k = defences, #list - 1 do other = other or runs[4].values[i * #list + k] ~= of[k] end
			if runs[4].codes[i] == 0 and other then moved = moved + 1 end
		end
	end
	say("%s exact | %d candidates | %d served | %d without estimations | %d with offence | %d values | %d skills equal | %d change a stat of offence | refused %s | offence refused %s", label, count,
		served[1], served[3], served[4] or 0, compared, skills, moved, reasons(runs[1]), offenceOff or reasons(runs[4]))
	local at, free = { }, { }
	for i, code in ipairs(encoded) do
		local node = #code == 1 and code[1] > 0 and build.spec.nodes[code[1]]
		if node then
			at[node.id] = i
			if node.type == "Normal" and runs[4] and runs[4].codes[i - 1] == 0 then free[#free + 1] = node end
		end
	end
	for _, plant in ipairs(planted or { }) do
		local i = at[plant.node.id]
		local _, own = full(overrides[i])
		local code, kinds = runs[4].codes[i - 1], skillsDiffer(own)
		say("control %s | Rust %s | Lua changes %s", plant.name, code == 0 and "serves it" or chain.why(offenceSnap, code), kinds == "" and "nothing" or kinds)
	end
	calcs.perform, calcs.offence = perform, offence
	if os.getenv("POB_CHAIN_REASONS") and not offenceOff then
		-- With the modifiers of the nodes that calcs.initEnv reads
		local first, why = offenceSnap.captured.reads.first, { }
		for i, code in ipairs(encoded) do
			if runs[4].codes[i - 1] ~= 0 then
				local names, text = { }, chain.why(offenceSnap, runs[4].codes[i - 1])
				for _, id in ipairs(code) do
					for _, mod in ipairs(build.spec.nodes[math.abs(id)] and build.spec.nodes[math.abs(id)].modList or { }) do if first[mod.name] then names[mod.name] = true end end
				end
				local list = { }
				for name in pairs(names) do list[#list + 1] = name .. (offenceSnap.captured.reads.sensitive[name] and "!" or "") end
				table.sort(list)
				text = text .. " " .. table.concat(list, " ")
				why[text] = (why[text] or 0) + 1
			end
		end
		for text, n in pairs(why) do say("reason | %d | %s", n, text) end
	end
	if os.getenv("POB_CHAIN_TIME") then
		local ms = { }
		for i, each in ipairs(runs) do ms[i] = string.format("%.1f", each.ms) end
		say("ms for estimations 1 and 4 threads, defence alone, offence 1 and 4 threads: %s", table.concat(ms, ", "))
		-- One stat as in a ranking, one thread: Rust, then Lua for the same candidates
		for _, stat in ipairs(offenceOff and { } or { "Armour", "CombinedDPS" }) do
			local values, codes, best = ffi.new("double[?]", count), ffi.new("uint32_t[?]", count), { }
			for i = 1, 15 do
				local t0 = os.clock()
				chain.run(offenceSnap, flat, ends, count, chain.position[stat], 1, chain.needs[stat], 1, values, codes)
				best[i] = (os.clock() - t0) * 1e6 / count
			end
			table.sort(best)
			local lua, n = { }, 0
			local calc = calcs.getMiscCalculator(build, true, require("Modules.NativeSlots")(lib, build), true)
			for i = 0, count - 1, math.max(1, math.ceil(count / 400)) do
				local t0 = os.clock()
				for _ = 1, 3 do calc(overrides[i + 1], false, nil, true, stat == "Armour") end
				n = n + 1
				lua[n] = (os.clock() - t0) * 1e6 / 3
			end
			table.sort(lua)
			local sum = 0
			for _, us in ipairs(lua) do sum = sum + us end
			say("%s in microseconds per candidate: Rust median of 15 runs %.1f, best %.1f | Lua mean %.0f, median %.0f of %d", stat, best[8], best[1], sum / n, lua[math.ceil(n / 2)], n)
		end
	end
	return free
end

if mode == "check" then
	for i, stat in ipairs(STATS) do
		selectStat(stat)
		production = i % 2 == 0
		local want = rankLua()
		local got, info = rankNative()
		local count = compare(stat, want, got)
		local r = np.ranking()
		assert(not r.current() or r.current().checks == (i % 2 == 1), stat .. ": the self-tests were not switched")
		say("%s exact%s | %d nodes | nodes %s | paths %s", stat, production and " as in production" or "", count, describe(info.nodes), describe(info.paths))
	end
elseif mode:match("^edits") then
	local only = mode:match("^edits:(.+)$")
	local itemsTab = build.itemsTab
	local edits = {
		{ "tree", function()
			-- An unallocated neighbour with a Strength or Life row
			local pick
			for id, node in pairs(build.spec.nodes) do
				if not node.alloc and node.pathDist == 1 and not node.ascendancyName and node.modKey ~= "" then
					for _, mod in ipairs(node.modList) do
						if (mod.name == "Str" or mod.name == "Life") and mod[1] == nil and (not pick or id < pick.id) then pick = node end
					end
				end
			end
			assert(pick, "no neighbour with Str or Life")
			build.spec:AllocNode(pick)
			build.spec:AddUndoState()
			return "allocated " .. pick.id
		end },
		{ "items", function()
			itemsTab:CreateDisplayItemFromRaw("Rarity: RARE\nTest Band\nIron Ring\n+30 to maximum Life\n+12 to Strength\n+9 to maximum Mana\n20% increased Damage")
			local item = itemsTab.displayItem
			itemsTab:AddDisplayItem(true)
			itemsTab.slots["Ring 1"]:SetSelItemId(item.id)
			itemsTab:PopulateSlots()
			itemsTab:AddUndoState()
			return "Ring 1 holds item " .. item.id
		end },
		{ "skills", function()
			-- The main group decides the weapon set (SkillsTab:GetSocketGroupWeaponSet)
			for i, group in ipairs(build.skillsTab.socketGroupList) do
				if group.set1 == false and group.set2 ~= false then
					build.mainSocketGroup = i
					return "main socket group " .. i
				end
			end
			error("no socket group outside weapon set 1")
		end },
		{ "config", function()
			local configTab = build.configTab
			configTab.configSets[configTab.activeConfigSetId].customModsList = {
				{ title = "Default", enabled = true, text = "+25 to maximum Life\n+10 to Strength\n+7 to maximum Mana\n10% more Damage" } }
			configTab:BuildModList()
			return "custom modifiers"
		end },
		{ "weaponset", function()
			itemsTab.activeItemSet.weaponSet = itemsTab.activeItemSet.weaponSet == 1 and 2 or 1
			return "weapon set " .. itemsTab.activeItemSet.weaponSet
		end },
		{ "level", function()
			build.characterLevelAutoMode = false
			build.characterLevel = build.characterLevel == 30 and 31 or 30
			return "level " .. build.characterLevel
		end },
	}
	for _, edit in ipairs(edits) do if not only or only == edit[1] then
		-- Each edit on a fresh load of the fixture
		local f = assert(io.open(file, "rb"))
		loadBuildFromXML(f:read("*a"))
		f:close()
		rebuild()
		tab, itemsTab = build.calcsTab, build.itemsTab
		calcs = tab.calcs
		local r = np.ranking()
		if r then r.reset() end
		local lifetime
		for _, stat in ipairs({ "Life", "Str", "Mana", "CombinedDPS" }) do
			selectStat(stat)
			local _, first = rankNative()
			assert(first.nodes and first.nodes.route == "rust" and first.nodes.built, stat .. " " .. edit[1] .. ": first ranking " .. describe(first.nodes))
			-- Unchanged inputs reuse the snapshot
			local _, again = rankNative()
			assert(again.nodes.route == "rust" and not again.nodes.built, stat .. " " .. edit[1] .. ": unchanged inputs rebuilt the snapshot")
			local baseBefore = tab.mainOutput[stat]
			local what = edit[2]()
			rebuild()
			local baseAfter = tab.mainOutput[stat]
			local got, after = rankNative()
			local want = rankLua()
			local count = compare(stat .. " after " .. edit[1], want, got)
			-- A new snapshot, which may refuse the edited build as a whole, and
			-- the route still on unless the edit refuses the build
			-- the route still on unless the edit refuses the build. Checked
			-- after all stats, so that a value difference shows first.
			if not (after.nodes.built and not after.nodes.disabled) then
				lifetime = lifetime or (stat .. " " .. edit[1] .. ": the ranking after the edit did not use a new snapshot: "
					.. describe(after.nodes) .. " " .. tostring(messages[#messages]))
			end
			say("%s %s exact | %s | base %s %.17g to %.17g | %d nodes | after %s", edit[1], stat, what, stat, baseBefore,
				baseAfter, count, describe(after.nodes))
			-- Back to the fixture for the next stat
			local g = assert(io.open(file, "rb"))
			loadBuildFromXML(g:read("*a"))
			g:close()
			rebuild()
			tab, itemsTab = build.calcsTab, build.itemsTab
			calcs = tab.calcs
		end
		assert(not lifetime, lifetime)
	end end
elseif mode == "selfcheck" then
	selectStat("Life")
	local want = rankLua()
	local _, first = rankNative()
	assert(first.nodes.route == "rust", "selfcheck: no Rust ranking " .. describe(first.nodes))
	-- Every served Life one higher than Rust computes
	local r = np.ranking()
	local B = r.snapshots.boundary
	local final = B.final
	local wrong = ffi.new("double[6]")
	B.final = function(...)
		local out, why = final(...)
		if not out then return out, why end
		ffi.copy(wrong, out, ffi.sizeof(wrong))
		wrong[0] = wrong[0] + 1
		return wrong
	end
	r.reset()
	messages = { }
	local got, info = rankNative()
	assert(info.nodes.disabled and info.nodes.route == "workers", "selfcheck: the wrong value was not caught " .. describe(info.nodes))
	local disabledMessages = 0
	for _, text in ipairs(messages) do
		if text:find("disabled for this session", 1, true) then disabledMessages = disabledMessages + 1 end
	end
	assert(disabledMessages == 1, "selfcheck: expected one console message, got " .. disabledMessages)
	local count = compare("selfcheck", want, got)
	-- The session stays on today's route
	local again, second = rankNative()
	assert(second.nodes.route == "workers", "selfcheck: the route came back")
	compare("selfcheck again", want, again)
	B.final = final
	say("selfcheck caught | %d nodes exact | %s", count, messages[1])
elseif mode == "lifeconv" then
	-- No game data converts a resource to Life (ModParser has Energy Shield
	-- to Mana only), so the Life rows of CD 1547 add zero in real builds.
	-- Harness only: an EnergyShieldGainAsLife row in this process's
	-- configuration list. Workers refuse the build (their baseline differs),
	-- so the ranking ends on Lua; the values Rust served for single nodes
	-- are compared with the pure Lua ranking.
	local before = tab.mainOutput.Life
	build.configTab.modList:NewMod("EnergyShieldGainAsLife", "BASE", 20, "Test")
	rebuild()
	local after = tab.mainOutput.Life
	assert(after ~= before, "lifeconv: the row did not change Life")
	selectStat("Life")
	local want = rankLua()
	-- Load the ranking module, then record what Rust serves
	rankNative()
	local r = np.ranking()
	r.reset()
	local B = r.snapshots.boundary
	local final = B.final
	local rust = { }
	B.final = function(snap, buf, n)
		local out, why = final(snap, buf, n)
		if out and n == 1 then rust[buf[0]] = out[0] end
		return out, why
	end
	local _, info = rankNative()
	B.final = final
	assert(info.nodes.built and not info.nodes.disabled and info.nodes.served > 0, "lifeconv: " .. describe(info.nodes))
	local base = select(2, tab:GetMiscCalculator()).Life
	local compared = 0
	for id, value in pairs(rust) do
		local node = build.spec.nodes[math.abs(id)]
		local w = want[math.abs(id)]
		assert(w and w[1], "lifeconv: no Lua power for node " .. id)
		assert(bits(value - base) == bits(w[1]), string.format("lifeconv: node %d Lua %.17g Rust %.17g", id, w[1], value - base))
		compared = compared + 1
	end
	assert(compared > 0, "lifeconv: nothing compared")
	say("lifeconv exact (harness-only row, no game data converts to Life) | Life %.17g with the row, %.17g without | %d served nodes | self-check of %s passed", after, before,
		compared, tostring(info.nodes.checked))
elseif mode == "cancel" then
	-- Cancelling a ranking of the workers, as CalcsTab:BuildPower does. Resuming the cancelled coroutine anyway must
	-- not poll a dropped request nor return scores.
	tab.powerStat = nil
	local calculate, returned = np.calculate, "nothing"
	np.calculate = function(...)
		local scores = calculate(...)
		returned = scores == nil and "nil" or "scores"
		return scores
	end
	tab.powerMax, tab.pathPowerQueue = nil, nil
	local co = coroutine.create(function() tab:PowerBuilder() end)
	assert(coroutine.resume(co, tab))
	assert(coroutine.status(co) ~= "dead" and tab.nativePowerRequest, "cancel: the workers do not run")
	local polls, stale = np.stats.polls, np.stats.staleResumes
	np.cancel(tab)
	assert(not tab.nativePowerRequest, "cancel: the workers remain")
	assert(coroutine.resume(co, tab))
	np.calculate = calculate
	assert(returned == "nil" and np.stats.polls == polls and np.stats.staleResumes == stale + 1, "cancel: the cancelled ranking went on")
	selectStat("Life")
	local want = rankLua()
	local got, info = rankNative()
	assert(info.nodes.built and info.nodes.route == "rust", "cancel: the next ranking " .. describe(info.nodes))
	say("cancel during workers: no scores, no poll after the drop | next ranking exact, %d nodes | %s", compare("cancel", want, got), describe(info.nodes))
elseif mode == "routes" then
	-- Refused keys scored in the main state equal the workers' scores bitwise
	local r
	local total, multi = 0, 0
	for _, stat in ipairs({ "Life", "TotalAttr" }) do
		selectStat(stat)
		local runs = { }
		for _, side in ipairs({ "workers", "main" }) do
			rankNative()
			r = np.ranking()
			route(r, side)
			local _, info = rankNative()
			route(r)
			runs[side] = info
		end
		for _, part in ipairs({ "nodes", "paths" }) do
			local a, b = runs.workers[part], runs.main[part]
			assert((a and a.refused or 0) == (b and b.refused or 0), stat .. " " .. part .. ": refusals differ")
			if a and a.refused > 0 then
				assert(a.refusedRoute == "workers" and b.refusedRoute == "main", stat .. " " .. part .. ": routes not forced")
				for key, score in pairs(a.refusedScores) do
					local other = b.refusedScores[key]
					assert(other and bits(other) == bits(score),
						string.format("%s %s key %s: workers %.17g main %s", stat, part, tostring(key), score, tostring(other)))
					total = total + 1
					if part == "paths" then
						local entry = runs.main.queue.list[key]
						local n = 0
						for _ in pairs(entry.override.addNodes or entry.override.removeNodes) do n = n + 1 end
						if n > 1 then multi = multi + 1 end
					end
				end
				for key in pairs(b.refusedScores) do assert(a.refusedScores[key], "main scored an extra key " .. tostring(key)) end
			end
		end
	end
	assert(total > 0, "routes: nothing refused")
	say("routes exact | %d refused keys, main state equals workers bitwise | %d multi-node paths", total, multi)
elseif mode == "errors" then
	-- An error inside the route turns it off for the session, with a console
	-- message, and the ranking is recomputed the old way.
	selectStat("Life")
	local want = rankLua()
	rankNative()
	local r = np.ranking()
	local B = r.snapshots.boundary
	local cases = {
		{ "Rust return code", function()
			-- One candidate with a node ID outside the snapshot: Rust answers MALFORMED
			local final, calls = B.final, 0
			B.final = function(snap, buf, n)
				calls = calls + 1
				if calls == 3 then buf[n - 1] = 2147480000 end
				return final(snap, buf, n)
			end
			return function() B.final = final end
		end },
		{ "scoring step", function()
			-- The rank's calculator fails on its second call, the first refused key
			local get, made = tab.GetPowerCalculator, 0
			tab.GetPowerCalculator = function(self)
				local calc, b, f = get(self)
				made = made + 1
				if made ~= 2 then return calc, b, f end
				local calls = 0
				return function(o)
					calls = calls + 1
					if calls == 2 then error("injected scoring error") end
					return calc(o)
				end, b, f
			end
			return function() tab.GetPowerCalculator = get end
		end },
		{ "snapshot step", function()
			local attach = B.attach
			B.attach = function() error("injected step error") end
			return function() B.attach = attach end
		end },
	}
	-- The scoring step fails in the main state
	route(r, "main")
	for _, case in ipairs(cases) do
		r.reset()
		messages = { }
		local undo = case[2]()
		local got, info = rankNative()
		undo()
		local n = info.nodes
		local found = 0
		for _, text in ipairs(messages) do
			if text:find("disabled for this session, error:", 1, true) then found = found + 1 end
		end
		assert(n.disabled and n.route == "workers" and found == 1 and not tab.nativePowerRequest,
			case[1] .. ": " .. describe(n) .. " messages " .. found)
		local count = compare(case[1], want, got)
		local _, again = rankNative()
		assert(again.nodes.route == "workers", case[1] .. ": the route came back in the session")
		say("error in %s caught | %s | ranking exact, %d nodes", case[1], messages[1], count)
	end
elseif mode == "frame" then
	-- CalcsTab:BuildPower: a ranking that Rust serves is done, paths included, when the frame of the change is drawn
	selectStat("Life")
	-- An automatic level follows a change only at the next one, and rankLua recalculates the build
	build.characterLevelAutoMode = false
	local finished, finish = 0, build.powerBuilderCallback
	build.powerBuilderCallback = function()
		finished = finished + 1
		return finish()
	end
	local function frame(label, change, paths, callbacks)
		wipeTable(main.toastMessages)
		finished = 0
		if change then change() rebuild() end
		tab.pathPowerWanted = paths
		tab:BuildPower()
		assert(not tab.powerBuildFlag and not tab.powerBuilder and (tab.pathPowerQueue == nil) == paths, "frame " .. label .. ": not done")
		assert(finished == callbacks and not main.toastMessages[1], "frame " .. label .. ": reports " .. finished .. ", messages " .. #main.toastMessages)
		assert(np.ranking().last.route == "rust", "frame " .. label .. ": " .. describe(np.ranking().last))
	end
	local ids = { }
	for id, node in pairs(build.spec.nodes) do
		if not node.alloc and node.pathDist == 1 and node.type == "Normal" and node.path and not node.ascendancyName then ids[#ids + 1] = id end
	end
	table.sort(ids)
	local function alloc() build.spec:AllocNode(build.spec.nodes[ids[1]]) end
	local function dealloc() build.spec:DeallocNode(build.spec.nodes[ids[1]]) end
	frame("with paths", alloc, true, 1)
	local got = powers()
	say("nodes and paths in one frame | exact, %d nodes", compare("frame", rankLua(), got))
	-- Selecting a stat ranks once, after the build has been recalculated
	local rankings = np.ranking().stats.rankings
	build.treeTab:SetPowerCalc(tab.powerStat)
	build.treeTab.viewer.showHeatMap = false -- Only this harness calls BuildPower
	tab:BuildPower()
	assert(tab.powerBuildFlag and np.ranking().stats.rankings == rankings, "frame: a ranking before the build")
	frame("after selecting the stat", function() end, true, 1)
	frame("without paths", dealloc, false, 1)
	frame("paths later", nil, true, 1)
	got = powers()
	say("paths when the report is shown | exact, %d nodes", compare("frame", rankLua(), got))
	-- The workers take several frames: the report shows the nodes before the paths are ready
	local paths = { }
	build.powerBuilderCallback = function()
		paths[#paths + 1] = tab.pathPowerQueue ~= nil
		return finish()
	end
	np.ranking().snapshots.boundary.rawList.ok = false
	rebuild()
	tab.pathPowerWanted = true
	repeat
		tab:BuildPower()
		ffi.C.Sleep(1)
	until not tab.powerBuildFlag and not tab.powerBuilder
	assert(#paths == 2 and paths[1] and not paths[2] and np.ranking().last.route == "workers", "frame workers: reports " .. #paths)
	got = powers()
	say("nodes before the paths of the workers | exact, %d nodes", compare("frame", rankLua(), got))
elseif mode == "steps" then
	-- Steps of a snapshot build, and the Lua calculations it runs
	selectStat("Life")
	rankNative()
	local r = np.ranking()
	r.reset()
	local counts = { initEnv = 0, perform = 0, calcFullDPS = 0 }
	local saved, make, building = { }, r.snapshots.build, false
	r.snapshots.build = function(...)
		building = true
		local snap = make(...)
		building = false
		return snap
	end
	for name in pairs(counts) do
		saved[name] = calcs[name]
		calcs[name] = function(...)
			if building then counts[name] = counts[name] + 1 end
			return saved[name](...)
		end
	end
	local _, info = rankNative()
	for name, f in pairs(saved) do calcs[name] = f end
	r.snapshots.build = make
	local parts, longest = { }, 0
	for _, s in ipairs(info.nodes.steps) do
		parts[#parts + 1] = string.format("%s %.1f", s[1], s[2])
		longest = math.max(longest, s[2])
	end
	say("steps | %s | longest step %.1f ms | longest resume %.1f ms | initEnv %d perform %d calcFullDPS %d | rust %.1f selfcheck %.1f refused %.1f",
		table.concat(parts, ", "), longest, info.longest * 1000, counts.initEnv, counts.perform, counts.calcFullDPS,
		info.nodes.rustMs or 0, info.nodes.selfCheckMs or 0, info.nodes.refusedMs or 0)
elseif mode == "skips" then
	-- Every stat ranked without offence equals the one of the full calculation, for all node candidates
	local misc = tab:GetMiscCalculator()
	local function read(entry, out) return data.powerStatList.GetFromOutput(out, entry) end
	local list, other = { }, nil
	for _, entry in ipairs(data.powerStatList) do
		tab.powerStat = entry
		if entry.stat and tab:PowerSkipsOffence() then list[#list + 1] = entry
		elseif entry.stat == "AverageDamage" then other = entry end
	end
	assert(#list > 0 and other, "skips: no stats")
	local ids = { }
	for id, node in pairs(build.spec.nodes) do
		if node.modKey ~= "" and (node.alloc or node.path) and not node.ascendancyName then ids[#ids + 1] = id end
	end
	table.sort(ids)
	-- At most 200 candidates, spread over the tree
	local step = math.max(1, math.ceil(#ids / 200))
	local candidates, values, caught = 0, 0, 0
	for i = 1, #ids, step do
		local node = build.spec.nodes[ids[i]]
		local function override() return node.alloc and { removeNodes = { [node] = true } } or { addNodes = { [node] = true } } end
		local full = misc(override(), false, nil, false, false)
		local ehp, plain = misc(override(), false, nil, false, true), misc(override(), false, nil, true, true)
		for _, entry in ipairs(list) do
			local want, got = read(entry, full), read(entry, entry.requiresEHP and ehp or plain)
			assert(bits(want) == bits(got), string.format("skips: node %d %s full %.17g without offence %.17g", node.id, entry.stat, want, got))
			values = values + 1
		end
		-- A stat of offence must differ, or this comparison sees nothing
		if bits(read(other, full)) ~= bits(read(other, plain)) then caught = caught + 1 end
		candidates = candidates + 1
	end
	assert(caught > 0 or read(other, (misc({ }, false))) == 0, "skips: offence was not skipped")
	say("skips exact | %d stats | %d candidates | %d values | offence missing in %d", #list, candidates, values, caught)
elseif mode == "chain" then
	checkChain("chain")
elseif mode == "chainmods" then
	-- What no fixture has. The numbers of the counters change with every notable. With Exposure on the enemy, a
	-- modifier that asks for it needs the part of calcs.perform between calcs.defence and the estimations.
	local configTab = build.configTab
	local function custom(text)
		configTab.configSets[configTab.activeConfigSetId].customModsList = { { title = "Default", enabled = true, text = text } }
		configTab:BuildModList()
		rebuild()
	end
	custom("+500 to Armour\n10% increased Armour per allocated notable passive skill")
	local plain = tab.mainOutput.Armour
	assert(plain > 0, "chainmods: no Armour")
	local free = checkChain("counters")
	custom("+500 to Armour\nNearby Enemies have Fire Exposure\n10% reduced Damage taken if you've inflicted Exposure Recently")
	checkChain("exposure")
	-- Decay that one skill inflicts and the main one removes, and nodes that change it or the main skill
	custom("")
	build.skillsTab:PasteSocketGroup("Contagion 5/0  1")
	build.skillsTab:PasteSocketGroup("Soul Extraction 20/0  1")
	build.mainSocketGroup = #build.skillsTab.socketGroupList
	rebuild()
	local uptime = tab.mainOutput.DecayUptimeRatio
	assert(uptime and uptime > 0 and uptime < 100 and tab.mainOutput.DecayBonusUptime and (tab.mainOutput.TotalDot or 0) > 0,
		string.format("chainmods: Decay %s, bonus %s, DoT %s", tostring(uptime), tostring(tab.mainOutput.DecayBonusUptime), tostring(tab.mainOutput.TotalDot)))
	local planted = { }
	for i, row in ipairs({ { "Damage", "INC", 7 }, { "DecayInflicted", "INC", 40 }, { "DecayInflictedPerSecond", "BASE", 50 }, { "EnemyAlwaysDecayed", "FLAG", true },
		{ "GemProperty", "LIST", { keyword = "all", key = "level", value = 1 } }, { "ExtraSkillMod", "LIST", { mod = modLib.createMod("Damage", "INC", 7, "Tree:1") } },
		{ "SkillData", "LIST", { key = "control", value = 5 } } }) do
		local node = assert(free[i], "chainmods: too few nodes")
		planted[i] = { name = row[1], node = node }
		node.modList:AddMod(modLib.createMod(row[1], row[2], row[3], "Tree:" .. node.id))
	end
	checkChain("decay", planted)
	for _, plant in ipairs(planted) do table.remove(plant.node.modList) end
elseif mode == "dps" then
	-- The scores must be those of Lua whoever calculates them
	for i, stat in ipairs({ "CombinedDPS", "FullDPS" }) do
		selectStat(stat)
		production = i % 2 == 0
		local want = rankLua()
		local got, info = rankNative()
		local count = compare(stat, want, got)
		-- The workers calculate a Full DPS of skills. Without one the ranking takes the Combined DPS.
		local other = stat == "FullDPS" and tab.miscCalculator[2].FullDPS ~= nil
		say("%s%s exact%s | %d nodes | nodes %s | paths %s", stat, other and " of skills" or "", production and " as in production" or "", count, describe(info.nodes), describe(info.paths))
	end
	production = false
	-- A stat before offence takes the snapshot of a DPS ranking, unless Rust refused the main skill
	messages = { }
	selectStat("CombinedDPS")
	local _, dps = rankNative()
	local reason = messages[1] or "none"
	selectStat("Armour")
	local want = rankLua()
	selectStat("CombinedDPS")
	rankNative()
	selectStat("Armour")
	local got, armour = rankNative()
	say("Armour exact after DPS by %s | %d nodes | nodes %s | refusal %s", dps.nodes.route, compare("Armour after DPS", want, got), describe(armour.nodes), reason)
	messages = { }
elseif mode == "stats" then
	-- Rankings by stats of the chain through the production route, each after a click on another node. The scores
	-- must be those of Lua, and a wrong value must turn the route off.
	local spec = build.spec
	local nodes = { }
	for id, n in pairs(spec.nodes) do
		if not n.alloc and n.pathDist == 1 and n.type == "Normal" and n.path and not n.ascendancyName then nodes[#nodes + 1] = id end
	end
	table.sort(nodes)
	for i, stat in ipairs({ "Armour", "TotalEHP", "CombinedDPS", "FullDPS", "FireTakenHit", "LifeRegen", "AverageDamage", "Speed" }) do
		local node = spec.nodes[nodes[math.floor((i - 1) / 2) + 1]]
		if node.alloc then spec:DeallocNode(node) else spec:AllocNode(node) end
		rebuild()
		selectStat(stat)
		production = i % 2 == 0
		local want = rankLua()
		local got, info = rankNative()
		local count = compare(stat, want, got)
		-- The workers calculate a Full DPS of skills. Without one the ranking takes the Combined DPS.
		local other = stat == "FullDPS" and tab.miscCalculator[2].FullDPS ~= nil
		assert(info.nodes.route == (other and "workers" or "rust") and info.nodes.served > 0 == not other, stat .. ": unexpected route " .. describe(info.nodes))
		say("%s exact%s | %d nodes | nodes %s | paths %s", stat, production and " as in production" or "", count, describe(info.nodes), describe(info.paths))
	end
	production = false
	-- Life and the stats of the chain have a snapshot each, which the next ranking uses again
	np.ranking().reset()
	for i, stat in ipairs({ "Life", "Armour", "Life", "Armour" }) do
		selectStat(stat)
		local _, info = rankNative()
		assert(info.nodes.route == "rust" and (info.nodes.built == true) == (i < 3), "stats: the wrong snapshot for " .. stat .. " " .. describe(info.nodes))
	end
	local want = rankLua()
	local chain = np.ranking().chain
	local run = chain.run
	chain.run = function(snap, ids, ends, count, first, width, ehp, threads, values, codes)
		run(snap, ids, ends, count, first, width, ehp, threads, values, codes)
		if ends then for k = 0, count - 1 do values[k] = values[k] + 1 end end
	end
	messages = { }
	local got, info = rankNative()
	chain.run = run
	assert(info.nodes.disabled and info.nodes.route == "workers", "stats: the wrong value was not caught " .. describe(info.nodes))
	say("wrong value caught | %d nodes exact | %s", compare("stats wrong", want, got), table.concat(messages, " | "))
	np.ranking().reset()
	-- A wrong base must keep the chain from being used
	chain.run = function(snap, ids, ends, count, first, width, ehp, threads, values, codes)
		run(snap, ids, ends, count, first, width, ehp, threads, values, codes)
		if not ends and width > 1 then values[0] = values[0] + 1 end
	end
	messages = { }
	got, info = rankNative()
	chain.run = run
	assert(info.nodes.route == "workers" and not info.nodes.disabled, "stats: the wrong base was not caught " .. describe(info.nodes))
	say("wrong base caught | %d nodes exact | %s", compare("stats base", want, got), table.concat(messages, " | "))
elseif mode:match("^measure") then
	-- Cost of the refused keys on one side
	local side = mode:match("^measure:(%a+)$")
	selectStat("Life")
	local r
	local function force()
		r = np.ranking()
		route(r, side)
	end
	-- After one ranking, so that both sides find the snapshot and calculator warm
	rankNative()
	force()
	local _, info = rankNative()
	for _, part in ipairs({ "nodes", "paths" }) do
		local n = info[part]
		if n then
			say("measure %s %s | jobs %d refused %d | refused %.1f ms | %.2f ms per refused key", side, part, n.keys,
				n.refused, n.refusedMs or 0, (n.refusedMs or 0) / math.max(n.refused, 1))
		end
	end
elseif mode == "names" then
	-- The names behind read_name refusals of the node ranking: the reported
	-- (first) name per refused node, and every blocking name
	selectStat("Life")
	rankNative()
	local r = np.ranking()
	r.reset()
	local B = r.snapshots.boundary
	local lib = ffi.load("../native/target/release/pob_power.dll")
	local first, all, refusedNodes = { }, { }, 0
	local final = B.final
	local buf = ffi.new("uint32_t[256]")
	B.final = function(snap, ids, n)
		local out, why = final(snap, ids, n)
		if why == "read_name" and n == 1 then
			refusedNodes = refusedNodes + 1
			local bound = snap.boundary
			local name = bound.stringList[bound.result.name]
			first[name] = (first[name] or 0) + 1
			local count = tonumber(lib.pob_boundary_blockers(snap.handle, buf, 256))
			for i = 0, math.min(count, 256) - 1 do
				local blocker = bound.stringList[buf[i]]
				all[blocker] = (all[blocker] or 0) + 1
			end
		end
		return out, why
	end
	tab.powerMax, tab.pathPowerQueue = nil, nil
	local co = coroutine.create(function() tab:PowerBuilder() end)
	repeat assert(coroutine.resume(co, tab)) until coroutine.status(co) == "dead"
	B.final = final
	local function list(t)
		local names = { }
		for name in pairs(t) do names[#names + 1] = name end
		table.sort(names, function(a, b)
			if t[a] ~= t[b] then return t[a] > t[b] end
			return a < b
		end)
		for i, name in ipairs(names) do names[i] = name .. "=" .. t[name] end
		return table.concat(names, " ")
	end
	say("names | %d nodes refused at read_name | first: %s | blocking: %s", refusedNodes, list(first), list(all))
	-- Every recorded read of the blocking names: method|name|step@site
	local bound = r.current().boundary
	local sites = { }
	for _, entry in ipairs(bound.reads) do
		local method, name, step = entry:match("^(.-)|(.-)|(.*)$")
		if all[name] then sites[name .. " " .. method .. " " .. step] = true end
	end
	local siteList = { }
	for k in pairs(sites) do siteList[#siteList + 1] = k end
	table.sort(siteList)
	say("sites | %s", table.concat(siteList, " ; "))
elseif mode == "time" then
	selectStat("Life")
	local _, info, seconds = rankNative()
	local n = info.nodes or { }
	local p = info.paths or { }
	say("time %.1f ms | nodes %s | paths %s | capture %.1f rust %.1f selfcheck %.1f refused %.1f | longest resume %.1f ms",
		seconds * 1000, describe(info.nodes), describe(info.paths), n.captureMs or 0, n.rustMs or 0, n.selfCheckMs or 0,
		(n.refusedMs or 0) + (p.refusedMs or 0), info.longest * 1000)
else
	error("unknown mode " .. tostring(mode))
end
for _, text in ipairs(messages) do say("console: %s", text) end
return table.concat(lines, "\n")
