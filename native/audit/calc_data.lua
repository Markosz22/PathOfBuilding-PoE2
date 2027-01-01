-- Compares what native/src/calc/data.rs holds with the live tables, value by value, and the cfgs of
-- the store pack with the live cfgs. Argument: fixtures, separated by "|". One Lua state runs them
-- all, so that each build can be checked against the data of the one before.
-- Every mutation below must be refused with its key.
local ffi = require("ffi")
local files = {}
-- Read before the worker redirects io.open.
for file in (...):gmatch("[^|]+") do
	local input = assert(io.open(file, "rb"))
	files[#files + 1] = { label = file:match("([^/]+)%.xml$"), xml = input:read("*a") }
	input:close()
end
local init = assert(loadfile("native/src/worker.lua"))("profile")
local calcs = require("Modules.CalcBase")
local lib = ffi.load("../native/target/release/pob_power.dll")
local wrapData, wrapStore = require("Modules.NativeData"), require("Modules.NativeStore")
ffi.cdef[[
int pob_calc_compare_cfg(PobStore *, const uint8_t *, size_t, size_t);
int pob_calc_cfg_condition(const PobStore *, size_t, bool, const char *, size_t);
]]
local D = wrapData(lib)
local out, failures, used, counts = {}, {}, {}, { values = 0, conditions = 0, cfgs = 0 }
local function log(...) out[#out + 1] = string.format(...) end
local function fail(...) failures[#failures + 1] = string.format(...) end

-- Reads the values of a message or of Rust. Independent of the writer in NativeData.lua.
local function reader(bytes, from)
	local at = from or 0
	local r = {}
	function r.word()
		assert(at + 4 <= #bytes, "values end early")
		at = at + 4
		return tonumber(ffi.cast("const uint32_t *", ffi.cast("const char *", bytes) + at - 4)[0])
	end
	function r.double()
		at = at + 8
		return bytes:sub(at - 7, at)
	end
	function r.text()
		local size = r.word()
		local text = bytes:sub(at + 1, at + size)
		at = at + math.ceil(size / 4) * 4
		return text
	end
	-- As text, numbers as their eight bytes
	function r.value()
		local kind = r.word()
		if kind < 3 then return ({ [0] = "nil", "false", "true" })[kind] end
		if kind == 3 then return "number " .. r.double() end
		if kind == 4 then return "string " .. r.text() end
		if kind == 8 then
			local numbers = {}
			for i = 1, r.word() do numbers[i] = r.double() end
			return "table " .. table.concat(numbers, ",")
		end
		local parts = {}
		for i = 1, r.word() do
			parts[i] = kind == 5 and r.text() or r.text() .. "/" .. r.text() .. "/" .. r.double()
		end
		return "table " .. table.concat(parts, ",")
	end
	function r.at() return at end
	return r
end
local function double(x) return ffi.string(ffi.new("double[1]", x), 8) end
local function live(value)
	local kind = type(value)
	if kind == "number" then return "number " .. double(value) end
	if kind == "string" then return "string " .. value end
	if kind ~= "table" then return tostring(value) end
	local parts = {}
	if type(value[1]) == "number" then
		for i, x in ipairs(value) do parts[i] = double(x) end
		return "table " .. table.concat(parts, ",")
	end
	if value[1] then return "table " .. table.concat(value, ",") end
	for name, types in pairs(value) do
		for type, digits in pairs(types) do parts[#parts + 1] = { name .. "/" .. type .. "/" .. double(digits), name, type } end
	end
	table.sort(parts, function(a, b) return a[2] < b[2] or a[2] == b[2] and a[3] < b[3] end)
	for i, part in ipairs(parts) do parts[i] = part[1] end
	return "table " .. table.concat(parts, ",")
end

local function show(text)
	local number = text:match("^number (.*)$")
	return number and ("%.17g"):format(ffi.cast("const double *", number)[0]) or text:gsub("[^\32-\126]", "?")
end

local compiled = {}
local function evaluate(key, env, slot, item, skill)
	local function size(t, wanted)
		if not t then return end
		local n = 0
		for _, each in pairs(t) do if not wanted or wanted(each) then n = n + 1 end end
		return n
	end
	compiled[key] = compiled[key] or assert(loadstring("local env, slot, item, skill, calcs, count = ... local value = " .. key .. " return value"))
	return compiled[key](env, slot, item, skill, calcs, size)
end
local length = ffi.new("size_t[1]")
local function held(pointer)
	local bytes = lib.pob_data_values(pointer, length)
	return ffi.string(bytes, length[0])
end
local function compareAll(r, part, label, env, slot, item, skill)
	for _, key in ipairs(D.parts[part].keys) do
		local got, value = r.value(), evaluate(key, env, slot, item, skill)
		counts.values = counts.values + 1
		if value ~= nil and value ~= 0 then used[key] = true end
		if got ~= live(value) then fail("%s %s: Rust holds %s, Lua %s", label, key, show(got), show(live(value))) end
	end
end
local function compareBuild(label, build, env)
	local bytes = held(build.pointer)
	local r = reader(bytes)
	compareAll(r, 1, label, env)
	for _, slot in ipairs(calcs.resourceSlots) do compareAll(r, 2, label .. " " .. slot, env, slot, env.player.itemList[slot]) end
	local skills = env.player.activeSkillList
	if r.word() ~= #skills then return fail("%s: another number of skills", label) end
	for i, skill in ipairs(skills) do compareAll(r, 3, label .. " skill " .. i, env, nil, nil, skill) end
	if r.at() ~= #bytes then fail("%s: extra values", label) end
end

-- What calcs.offence reads from one skill
local function compareSkill(label, env, skill)
	local pointer, why = D.captureSkill(env, skill)
	if not pointer then return fail("%s: %s", label, why) end
	local bytes = ffi.string(lib.pob_data_skill_values(pointer, length), length[0])
	local r = reader(bytes)
	compareAll(r, 4, label, env, nil, nil, skill)
	if r.at() ~= #bytes then fail("%s: extra values", label) end
end

-- Mutations. A mutation passes only if the reason names its key.
local caught = {}
local function expect(name, key, why)
	if why and why:find(key, 1, true) then caught[name] = (caught[name] or 0) + 1
	else fail("mutation %s of %s not caught: %s", name, key, tostring(why)) end
end
-- Runs body with the key's field set to value. Plain paths only.
local function with(key, value, args, body)
	local path, field = key:match("^(.*)%.([%w_]+)$")
	local owner = evaluate(path, unpack(args, 1, 4))
	local saved = rawget(owner, field)
	owner[field] = value
	local ok, err = pcall(body)
	owner[field] = saved
	if not ok then error(err, 0) end
end
local plain = "^[%a][%w_]*%.[%w_.]+$"
local bad = { string = "5", NaN = 0 / 0, infinite = math.huge, table = { {} } }
local function types(key, args, capture)
	for name, value in pairs(bad) do
		-- skillName and enemyDamageType are the strings
		if not (name == "string" and (key:find("skillName", 1, true) or key:find("enemyDamageType", 1, true))) then
			with(key, value, args, function() expect("type " .. name, key, capture()) end)
		end
	end
end
local function mutateStatic()
	for _, key in ipairs(D.parts[0].keys) do
		-- Not the comparisons of a type, which have no field to set. A missing type of damage is nil already.
		if not key:find(" == ", 1, true) then
			types(key, {}, D.loadStatic)
			local value = evaluate(key)
			if type(value) == "boolean" then
				with(key, nil, {}, function() expect("removed flag", key, D.checkStatic()) end)
			elseif value ~= nil then
				with(key, nil, {}, function() expect("removed key", key, D.loadStatic()) end)
			end
		end
	end
	for _, change in ipairs({ { "defaultAilmentDamageTypes.Ignite.DamageType", 'data.defaultAilmentDamageTypes.Ignite.DamageType == "Fire"' },
		{ "nonDamagingAilment.Shock.associatedType", 'data.defaultAilmentDamageTypes.Shock.ScalesFrom.Cold or data.nonDamagingAilment.Shock.associatedType == "Cold"' } }) do
		with("data." .. change[1], "Cold", {}, function() expect("another damage type", change[2], D.checkStatic()) end)
	end
	with("data.misc.MaxResistCap", 91, {}, function()
		expect("changed value", "differs from the first export", D.loadStatic())
		expect("changed value", "data.misc.MaxResistCap", D.checkStatic())
	end)
	local a, b = data.misc.LowPoolThreshold, data.misc.MaxResistCap
	with("data.misc.LowPoolThreshold", b, {}, function()
		with("data.misc.MaxResistCap", a, {}, function() expect("swapped keys", "data.misc.LowPoolThreshold", D.checkStatic()) end)
	end)
	with("data.ailmentTypeList", { "Bleed", "Scorch" }, {}, function() expect("unknown ailment", "data.ailmentTypeList", D.loadStatic()) end)
	assert(not D.loadStatic() and not D.checkStatic(), "the static data was not restored")
end
local function mutateBuild(env)
	local function capture() return select(2, D.capture(env)) end
	for _, key in ipairs(D.parts[1].keys) do
		if key:match(plain) then types(key, { env }, capture) end
	end
	with("env.player.level", nil, { env }, function() expect("removed key", "env.player.level", capture()) end)
	for i, skill in ipairs(env.player.activeSkillList) do
		with("skill.skillCfg", nil, { env, nil, nil, skill }, function()
			expect("raised error", ("skill %d skill.skillCfg.skillName: raised"):format(i), capture())
		end)
		for _, key in ipairs(D.parts[3].keys) do
			if key:match(plain) then types(key, { env, nil, nil, skill }, capture) end
		end
		local function captureSkill() return select(2, D.captureSkill(env, skill)) end
		for _, key in ipairs(D.parts[4].keys) do
			if key:match(plain) then
				local texts = { ["env.configInput.repeatMode"] = true, ["env.configInput.physMode"] = true, ["env.configInput.cooldownMode"] = true,
					["env.configInput.ruthlessSupportMode"] = true, ["env.configInput.ailmentMode"] = true, ["skill.fakeHitAilment"] = true, ["env.configInput.ChanceToIgnoreEnemyPhysicalDamageReductionMode"] = true,
					["skill.activeEffect.grantedEffect.name"] = true }
				for name, value in pairs(bad) do
					if not (name == "string" and texts[key]) then
						with(key, value, { env, nil, nil, skill }, function() expect("skill type " .. name, key, captureSkill()) end)
					end
				end
			end
		end
	end
	for slot, item in pairs(env.player.itemList) do
		if (slot == "Weapon 2" or slot == "Weapon 3") and item.armourData then
			with("item.armourData.BlockChance", "5", { env, slot, item }, function() expect("type string", "BlockChance", capture()) end)
		end
	end
	-- A capture that no longer matches the live build
	local build = assert(D.capture(env))
	local input = env.configInput
	local worstOf, speed = input.EHPUnluckyWorstOf, input.enemySpeed
	with("env.configInput.enemySpeed", worstOf or 2, { env }, function()
		with("env.configInput.EHPUnluckyWorstOf", speed or 800, { env }, function()
			expect("swapped keys", "env.configInput.EHPUnluckyWorstOf", D.check(build, env))
		end)
	end)
	-- Values that change places on the way to Rust, and a schema that is not Rust's
	local function altered(fields)
		return wrapData(setmetatable(fields, { __index = lib }))
	end
	local swapping = altered({ pob_data_build = function(data, size, ...)
		local bytes = ffi.string(data, size)
		local r = reader(bytes, 12)
		r.text()
		local at = {}
		for _ = 1, #D.parts[1].keys do
			local from = r.at()
			if r.value():match("^number") then at[#at + 1] = from end
		end
		assert(#at >= 2, "no two numbers to swap")
		local a, b = at[1], at[#at]
		-- Initializing the array from the string would write its final zero past the end.
		local copy = ffi.new("char[?]", size)
		ffi.copy(copy, bytes, size)
		ffi.copy(copy + a, bytes:sub(b + 1, b + 12), 12)
		ffi.copy(copy + b, bytes:sub(a + 1, a + 12), 12)
		return lib.pob_data_build(ffi.cast("const char *", copy), size, ...)
	end })
	with("env.configInput.EHPUnluckyWorstOf", 2, { env }, function()
		expect("values swapped in transit", "env.configInput.EHPUnluckyWorstOf: Rust holds another value", select(2, swapping.capture(env)))
	end)
	local keep = {}
	local function schema(edit)
		return altered({ pob_data_schema = function(part, size)
			local text = ffi.string(lib.pob_data_schema(part, size), size[0])
			keep[#keep + 1] = part == 1 and edit(text) or text
			size[0] = #keep[#keep]
			return ffi.cast("const char *", keep[#keep])
		end })
	end
	local without = schema(function(text) return (text:gsub("[^\n]*player%.level\n", "")) end)
	expect("missing key", "env.player.level: missing key", select(2, without.capture(env)))
	local swapped = schema(function(text) return (text:gsub("([^\n]*configInput%.enemySpeed\n)([^\n]*\n)", "%2%1")) end)
	expect("swapped keys", "env.configInput.enemySpeed: missing key", select(2, swapped.capture(env)))
	local extra = schema(function(text) return text .. "senv.mode\n" end)
	expect("extra key", "slot: missing key", select(2, extra.capture(env)))
end

-- Gives every key of the first skill, the first armour item and the configuration its own value and
-- compares again, because no fixture has them all.
local filled = {}
local function compareFilled(label, env)
	local undo, n = {}, 1000
	local function set(t, field, value)
		if value == nil then
			n = n + 1
			value = n + 0.25
		end
		undo[#undo + 1] = { t, field, rawget(t, field) }
		t[field] = value
	end
	local skill, item = env.player.activeSkillList[1], nil
	for _, slot in ipairs(calcs.resourceSlots) do
		local found = env.player.itemList[slot]
		if not item and found and found.armourData then item = found end
	end
	local ok, err = pcall(function()
		for _, name in ipairs({ "EHPUnluckyWorstOf", "enemySpeed" }) do set(env.configInput, name) end
		set(env.configInput, "conditionLowEnergyShield", false)
		set(env.configInput, "conditionLowLife", true)
		set(env.configInput, "DisableEHPGainOnBlock", true)
		set(env.configInput, "PvpScaling", true)
		set(env.configInput, "enemyMultiplierPvpDamage")
		set(env.configInput, "enemyDamageType", "Melee")
		set(env.configInput, "EEIgnoreHitDamage", true)
		set(env.partyMembers.modDB, "Flag", function(_, _, name) return name:find("^Enemy%a+ResistEqualToYours$") ~= nil end)
		for _, kind in ipairs({ "Physical", "Lightning", "Cold", "Fire", "Chaos" }) do set(env.configInput, "enemy" .. kind .. "Resist") end
		for _, name in ipairs({ "enemyCritChance", "enemyCritDamage" }) do
			set(env.configInput, name)
			set(env.configPlaceholder, name)
		end
		for _, damageType in ipairs(calcs.damageShiftTypes) do
			for _, kind in ipairs({ "Damage", "Pen", "Overwhelm" }) do set(env.configInput, "enemy" .. damageType .. kind) end
			-- Upstream's spelling of the Overwhelm placeholder, see data.rs
			for _, kind in ipairs({ "Damage", "Pen", "enemyOverwhelm" }) do set(env.configPlaceholder, "enemy" .. damageType .. kind) end
		end
		-- X: what calcs.triggers asks of the main skill
		local main = env.player.mainSkill
		set((env.mode == "CALCS" and main.activeEffect.statSetCalcs or main.activeEffect.statSet).skillFlags, "disable", true)
		set(main, "triggeredBy", {})
		set(main.skillData, "energyPerCastTimeMs")
		if item then
			local values = {}
			for _, resource in ipairs(calcs.resourceTypes) do set(values, resource.name) end
			set(values, "BlockChance")
			set(item, "armourData", values)
		end
		if skill then
			for _, name in ipairs({ "HasReservation", "IsBlasphemy", "MultipleReservation", "ReservationBecomesCost", "SummonsTotem" }) do
				set(skill.skillTypes, SkillType[name], name ~= "HasReservation")
			end
			set(skill.skillData, "SupportedByAutoexertion", true)
			set(skill.skillData, "reservesInAllWeaponSets", true)
			for name in pairs(SkillType) do if type(name) == "string" then set(skill.skillTypes, SkillType[name], true) end end
			set(skill, "activeMineCount")
			set(skill, "activeStageCount")
			set(skill, "decayInflicted")
			set(skill, "fakeHitAilment", "Shock")
			set(skill, "minion", { type = "Shadow", minionData = { companionReservation = 21.5, spectreReservation = 22.5, limit = "ActiveShadowLimit" } })
			for _, name in ipairs({ "repeatMode", "physMode", "cooldownMode", "ruthlessSupportMode", "ailmentMode",
				"ChanceToIgnoreEnemyPhysicalDamageReductionMode" }) do set(env.configInput, name, name) end
			for hand = 1, 2 do
				set(skill.actor, "weaponRange" .. hand)
				set(skill.actor["weaponData" .. hand] or {}, "type", "One Hand Mace")
			end
			set(skill.actor, "parent", skill.actor)
			set(skill.actor, "weaponData2", skill.actor.weaponData2 or { type = "One Hand Mace" })
			set(skill.actor.itemList, "Weapon 1", skill.actor.itemList["Weapon 1"] or { weaponData = { {} } })
			set(skill, "skillTotemId", (next(env.data.totemLifeMult)))
			set(env, "enemyLevel", (next(env.data.mapLevelLifeMult)))
			set(env, "keystonesAdded", { ["Precise Technique"] = true })
			local effect = skill.activeEffect.grantedEffect
			for _, name in ipairs({ "initialFunc", "preSkillTypeFunc", "preDamageFunc", "preDotFunc" }) do set(effect, name, function() end) end
			set(effect, "weaponTypes", { ["One Hand Mace"] = true })
			local supports = {}
			for i, colour in ipairs({ 1, 2, 2, 3, 3, 3 }) do supports[i] = { gemData = { grantedEffect = { color = colour } } } end
			set(skill, "supportList", supports)
			set(skill, "socketGroup", { groupCount = 23 })
			local level = {}
			for _, pool in ipairs({ "Life", "Mana", "Spirit" }) do
				local lower = pool:lower()
				for _, kind in ipairs({ "Flat", "Percent" }) do
					set(skill.skillData, lower .. "Reservation" .. kind)
					set(level, lower .. "Reservation" .. kind)
					set(skill.skillData, pool .. "Reservation" .. kind .. "Forced")
				end
				set(skill.skillData, "blasphemyReservationFlat" .. pool)
				set(skill.skillData, "enduringLegacyReservationFlat" .. pool)
				set(skill.skillData, pool .. "ReservedBase")
				set(skill.skillData, pool .. "ReservedPercent")
			end
			level.baseMultiplier, level.cost = 1.75, {}
			for i, name in ipairs({ "Life", "Mana", "ES", "Ward", "Soul", "Rage", "ManaPercent", "ESPercent", "LifePercent", "WardPercent", "ManaPerMinute",
				"ESPerMinute", "LifePerMinute", "WardPerMinute", "ManaPercentPerMinute", "ESPercentPerMinute", "LifePercentPerMinute" }) do level.cost[name] = 30 + i end
			set(skill.activeEffect, "grantedEffectLevel", level)
			-- It supports itself, which stands for a Banner of the skill list.
			local source = { displayEffect = {}, nameSpec = "Enduring Legacy", supportEffect = { isSupporting = { a = true, b = true } } }
			source.supportEffect.isSupporting[source] = true
			set(skill.activeEffect, "srcInstance", source)
		end
		local saved = used
		used = filled
		local build, why = D.capture(env)
		if build then compareBuild(label .. " filled", build, env) else fail("%s filled: %s", label, why) end
		if skill then
			compareSkill(label .. " filled skill", env, skill)
			-- The first skill is the ammo of the second one, and supports that have no gem count apart.
			local cfg = setmetatable({ supportList = { {}, {} }, skillTypes = {} }, { __index = skill })
			compareSkill(label .. " filled bolts", env, cfg)
		end
		used = saved
	end)
	for i = #undo, 1, -1 do undo[i][1][undo[i][2]] = undo[i][3] end
	if not ok then error(err, 0) end
end

-- The cfgs of all skills in one pack, and one with every kind of condition
local function compareCfgs(label, env)
	local stores, cfgs = {}, {}
	for i, skill in ipairs(env.player.activeSkillList) do stores[i], cfgs[i] = skill.skillModList, skill.skillCfg end
	cfgs[#cfgs + 1] = { skillName = "Test", flags = 5, skillDist = 12.5, overrideCond = { TestA = false, TestB = true },
		skillCond = setmetatable({ TestB = false, TestC = true }, { __index = { TestB = true, TestD = true } }) }
	local index, differs
	local api = wrapStore(setmetatable({ pob_store_query = function(pointer, data, size, reply)
		differs = lib.pob_calc_compare_cfg(pointer, data, size, index)
		return lib.pob_store_query(pointer, data, size, reply)
	end }, { __index = lib }))
	local handle = api.pack(env.modDB, stores, cfgs)
	if handle.broken then return fail("%s: the pack was refused: %s", label, handle.broken) end
	local function compare(at, cfg)
		index = at - 1
		handle:query("Sum", "BASE", cfg, "NoSuchStat")
		return differs
	end
	local function condition(at, overrides, name)
		return lib.pob_calc_cfg_condition(handle.pointer, at - 1, overrides, name, #name)
	end
	for i, cfg in ipairs(cfgs) do
		counts.cfgs = counts.cfgs + 1
		if compare(i, cfg) ~= 0 then fail("%s cfg %d differs", label, i) end
		for field, overrides in pairs({ skillCond = false, overrideCond = true }) do
			local t = cfg[field]
			if not t then
				if condition(i, overrides, "Any") ~= -1 then fail("%s cfg %d has a %s", label, i, field) end
			end
			local names = {}
			while t do
				for name in pairs(t) do names[name] = true end
				t = (getmetatable(t) or {}).__index
			end
			for name in pairs(names) do
				local value = cfg[field][name]
				counts.conditions = counts.conditions + 1
				if condition(i, overrides, name) ~= (value == true and 2 or value == false and 1 or value == nil and 0 or 3) then
					fail("%s cfg %d %s.%s differs", label, i, field, name)
				end
			end
			if cfg[field] and condition(i, overrides, "NoSuchCondition") ~= 0 then fail("%s cfg %d has an unknown condition", label, i) end
		end
	end
	local function mutated(name, cfg, field, value)
		local saved = rawget(cfg, field)
		cfg[field] = value
		local result = compare(1, cfg)
		cfg[field] = saved
		expect(name, name, result == 1 and name or "no difference")
	end
	if cfgs[1] then
		mutated("cfg skillName", cfgs[1], "skillName", "Another skill")
		mutated("cfg flags", cfgs[1], "flags", (cfgs[1].flags or 0) + 1)
		mutated("cfg slotName", cfgs[1], "slotName", "Another slot")
		mutated("cfg skillCond", cfgs[1], "skillCond", false)
		-- The condition of a packed tag
		local name = handle.arena.conditions.list[0]
		if name and cfgs[1].skillCond then
			local cond = cfgs[1].skillCond
			local saved = rawget(cond, name)
			cond[name] = not cond[name]
			expect("cfg condition", "cfg condition", compare(1, cfgs[1]) == 1 and "cfg condition" or "no difference")
			cond[name] = saved
		end
	end
	for i = 2, #cfgs do
		if cfgs[i].skillName ~= cfgs[i - 1].skillName then
			expect("cfg of another skill", "cfg", compare(i, cfgs[i - 1]) == 1 and "cfg" or "no difference")
		end
	end
	handle:free()
	local kept = cfgs[#cfgs]
	for name, cfg in pairs({ skillStats = { skillStats = {} }, ["__index function"] = { skillCond = setmetatable({}, { __index = function() end }) } }) do
		cfgs[#cfgs] = cfg
		local refused = api.pack(env.modDB, stores, cfgs)
		expect("cfg refusal", name, refused.broken)
	end
	cfgs[#cfgs] = kept
end

local index
for i, stat in ipairs(data.powerStatList) do if stat.stat == "CombinedDPS" then index = i end end
local before, same, slowest, times = nil, {}, 0, {}
for _, file in ipairs(files) do
	local label = file.label
	local calculate = init(file.xml, -index)
	local defence, seen = calcs.defence, nil
	calcs.defence = function(env, actor, ...)
		if actor == env.player and not seen then
			seen = env
			local why = D.loadStatic()
			if why then error(label .. ": " .. why, 0) end
			local build, refused = D.capture(env)
			if not build then error(label .. ": " .. refused, 0) end
			if not before then compareAll(reader(held(nil)), 0, label) end
			compareBuild(label, build, env)
			compareCfgs(label, env)
			for i, skill in ipairs(env.player.activeSkillList) do compareSkill(label .. " offence of skill " .. i, env, skill) end
			compareFilled(label, env)
			local start = os.clock()
			for _ = 1, 100 do D.capture(env) end
			times[#times + 1] = (os.clock() - start) * 1e4
			if not before then mutateStatic() end
			mutateBuild(env)
			if D.check(build, env) then fail("%s: a mutation was not undone", label) end
			if before then
				expect("previous build", "captured from another environment", D.check(before, env))
				-- By value: builds that differ in no exported value would be interchangeable.
				if D.compare(before.pointer, env) then caught["previous build by value"] = (caught["previous build by value"] or 0) + 1
				else same[#same + 1] = label end
			end
			before = build
		end
		return defence(env, actor, ...)
	end
	for id, node in pairs(build.spec.nodes) do
		if id > 0 and node.modKey ~= "" and not node.alloc and node.path then calculate(id) break end
	end
	calcs.defence = defence
	if not seen then fail("%s: calcs.defence did not run", label) end
end
table.sort(times)
local unused, unfilled = {}, {}
for part = 0, 4 do
	for _, key in ipairs(D.parts[part].keys) do
		if not used[key] then unused[#unused + 1] = key end
		-- An ailment does not scale with every type of damage: nil, which is what these compare.
		local ailment, kind = key:match("^data%.(.-)%.ScalesFrom%.(%a+)")
		if ailment then used[key] = used[key] or not evaluate("data." .. ailment).ScalesFrom[kind] end
		if not used[key] and not filled[key] then unfilled[#unfilled + 1] = key end
	end
end
if #unfilled > 0 then fail("never compared with a value: %s", table.concat(unfilled, "; ")) end
for _, name in ipairs({ "cfg condition", "cfg flags", "cfg of another skill", "cfg refusal", "cfg skillCond", "cfg skillName",
	"cfg slotName", "changed value", "extra key", "missing key", "previous build", "previous build by value", "raised error", "removed key",
	"swapped keys", "type NaN", "type infinite", "type string", "type table", "skill type NaN", "skill type infinite", "skill type string", "skill type table", "unknown ailment", "values swapped in transit" }) do
	if not caught[name] then fail("mutation %s did not run", name) end
end
local names = {}
for name, count in pairs(caught) do names[#names + 1] = name .. " " .. count end
table.sort(names)
log("fixtures %d, values %d, cfgs %d, cfg conditions %d", #files, counts.values, counts.cfgs, counts.conditions)
log("mutations caught: %s", table.concat(names, ", "))
log("same values as the previous build: %s", #same > 0 and table.concat(same, ", ") or "none")
log("capture with its check: median %.0f us, longest %.0f us", times[math.ceil(#times / 2)], times[#times])
log("%d keys are nil or 0 in every fixture: %s", #unused, table.concat(unused, "; "))
for i = 1, math.min(#failures, 20) do log("FAILED %s", failures[i]) end
log("%d failures", #failures)
return table.concat(out, "\n")
