-- Path of Building
--
-- Module: Native Skill
-- What native/src/calc/offence.rs needs of a skill in a pack of
-- NativeStore.lua. Its tables that are neither stores nor cfgs, such as
-- skillData, become outputs of actors that no modifier belongs to.
-- native/src/calc/offence_place.rs reads what S.attach lists.
--
local ffi = require("ffi")
local ipairs, pairs, type = ipairs, pairs, type
local t_insert = table.insert

local NONE = 0xFFFFFFFF
local CRIES = { ["Ancestral Cry"] = 1, ["Infernal Cry"] = 2, ["Seismic Cry"] = 3, ["Intimidating Cry"] = 4, ["Rallying Cry"] = 4,
	["Battlemage's Cry"] = 4 }

-- Rows whose tags Rust takes for the modifiers that it makes
local function condition(var, ...)
	return modLib.createMod("SkillCondition", "FLAG", true, "Skill", { type = "Condition", var = var }, ...)
end
local COMBAT, MAIN_HAND, OFF_HAND = condition("Combat"), condition("MainHandAttack"), condition("OffHandAttack")
local ARMOUR_BREAK = condition("ArmourBrokenBelowZeroMax", { type = "GlobalEffect", effectType = "Debuff", effectName = "ArmourBreak" })

local S = { }

-- Every store that a query on this one can reach
function S.chain(store)
	local stores = { }
	while store do
		stores[#stores + 1] = store
		store = store.parent
	end
	return stores
end

-- The modifiers of a name that a query on the store can reach
function S.modsNamed(store, ...)
	local result = { }
	for _, each in ipairs(S.chain(store)) do
		for i = 1, select("#", ...) do
			local name = select(i, ...)
			if each.mods then
				for _, mod in ipairs(each.mods[name] or { }) do result[#result + 1] = mod end
			else
				for _, mod in ipairs(each) do
					if mod.name == name then result[#result + 1] = mod end
				end
			end
		end
	end
	return result
end

-- The first ammo skill with the same gem
local function ammoSkill(actor, skill)
	for _, other in ipairs(actor.activeSkillList) do
		if other.skillTypes[SkillType.CrossbowAmmoSkill] and other.skillCfg.skillGem == skill.skillCfg.skillGem then return other end
	end
end

-- The stores and cfgs that a pack for calcs.offence(env, actor, skill) needs, and
-- fake, the actor that the others hang on. extra: a store with the modifiers that
-- a candidate may add, or nil. frames: the actors that have a skillData as output
-- already, or nil
function S.context(env, actor, skill, extra, frames)
	frames = frames or { }
	-- CalcOffence.lua asks for these types too, but the game data has none of them.
	assert(not SkillType.NeverExertable and not SkillType.OtherThingUsesSkill, "Port these skill types")
	local ctx = { env = env, actor = actor, skill = skill, extra = extra }
	ctx.flags = (env.mode == "CALCS" and skill.activeEffect.statSetCalcs or skill.activeEffect.statSet).skillFlags
	ctx.fake = { output = { }, enemy = frames[skill.skillData] or { output = skill.skillData }, parent = { output = ctx.flags },
		player = { output = actor.weaponData1 }, minion = { output = actor.weaponData2 } }
	-- output.MainHand, output.OffHand and the sources of both passes, which the call makes
	ctx.hands = { { output = { } }, { output = { } }, { output = { } }, { output = { } } }
	local link = ctx.fake.player
	link.enemy, link.parent, link.player, link.minion = unpack(ctx.hands)
	ctx.fake.parent.enemy = { output = data.unarmedWeaponData[env.classId] }
	ctx.ammo = ammoSkill(actor, skill)
	ctx.stores = { actor.modDB, actor.enemy.modDB, env.itemModDB, env.modDB, skill.skillModList }
	if ctx.ammo then t_insert(ctx.stores, ctx.ammo.baseSkillModList) end
	ctx.cfgs = { skill.skillCfg }
	for _, name in ipairs({ "weapon1Cfg", "weapon2Cfg" }) do t_insert(ctx.cfgs, skill[name]) end
	-- The warcries, whose skillData are a chain of actors
	ctx.fake.parent.player, ctx.cries = env.player, { }
	local owner, way = ctx.fake.parent, "parent"
	for _, other in ipairs(actor.activeSkillList) do
		local kind = CRIES[other.activeEffect.grantedEffect.name]
		if kind then
			local cry = { kind = kind, skill = other, data = ctx.fake.enemy }
			if other ~= skill then
				cry.data = frames[other.skillData]
				if not cry.data then
					cry.data = { output = other.skillData }
					owner[way], owner, way = cry.data, cry.data, "enemy"
				end
				t_insert(ctx.stores, other.skillModList)
				t_insert(ctx.cfgs, other.skillCfg)
			end
			t_insert(ctx.cries, cry)
		end
	end
	return ctx
end

-- The modifiers of the names that the skill or a candidate has
local function reachable(ctx, ...)
	local result = S.modsNamed(ctx.skill.skillModList, ...)
	for _, mod in ipairs(S.modsNamed(ctx.extra, ...)) do t_insert(result, mod) end
	return result
end

-- The list to pack first: rows that only tables lead to, and texts that no row
-- has, as outputs of ctx.fake
function S.list(ctx)
	local texts, skill = ctx.fake.output, ctx.skill
	texts[skill.activeEffect.grantedEffect.name or ""] = true
	local minion = skill.minion
	if minion then
		texts[minion.type .. "PermanentDuration"] = true
		if minion.minionData.limit then texts[minion.minionData.limit] = true end
	end
	local list = new("ModList"):ModList()
	list.actor = ctx.fake
	for _, mod in ipairs({ COMBAT, MAIN_HAND, OFF_HAND, ARMOUR_BREAK }) do list:AddMod(mod) end
	for _, mod in ipairs(reachable(ctx, "MinionModifier")) do
		if type(mod.value) == "table" and mod.value.mod then list:AddMod(mod.value.mod) end
	end
	for _, mod in ipairs(S.modsNamed(skill.skillModList, "SkillData")) do
		if type(mod.value) == "table" then
			if type(mod.value.key) == "string" then texts[mod.value.key] = true end
			if type(mod.value.value) == "string" then texts[mod.value.value] = true end
		end
	end
	for _, name in ipairs({ "weapon1Cfg", "weapon2Cfg" }) do
		for key in pairs((skill[name] or { }).skillCond or { }) do texts[key] = true end
	end
	-- getSkillNameFromFlag
	ctx.seals = reachable(ctx, "DamageSeal", "AreaSeal")
	for i, mod in ipairs(ctx.seals) do
		local known = mod.source and data.skills[(mod.source:gsub("Skill:", ""))]
		ctx.seals[i] = { mod = mod, name = known and known.name }
		if known and known.name then texts[known.name] = true end
	end
	return list
end

local number = ffi.new("union { double number; uint32_t words[2]; }")
local function plain(x) return type(x) == "number" or type(x) == "string" or type(x) == "boolean" end

-- The words for offence_place.rs, or nil and why the skill has none. a: the arena
-- of the pack, cfgs: all of its cfgs
function S.attach(ctx, a, cfgs)
	local words, positions = { }, { }
	for i, cfg in ipairs(cfgs) do positions[cfg] = i - 1 end
	local function put(word) words[#words + 1] = word end
	local function sym(value) return assert(a.strings.map[value], "text without a symbol") end
	local function value(x)
		local kind = type(x)
		number.number = 0
		if kind == "number" then number.number = x
		elseif kind == "string" then number.words[0] = sym(x) end
		put(x == nil and 0 or x == false and 1 or x == true and 2 or kind == "number" and 3 or 4)
		put(number.words[0])
		put(number.words[1])
	end
	for i = 1, 5 do put(a.stores.map[ctx.stores[i]]) end
	put(ctx.ammo and a.stores.map[ctx.ammo.baseSkillModList] or NONE)
	local fake = ctx.fake
	for _, actor in ipairs({ ctx.actor, fake.enemy, fake.parent, fake.player, fake.minion }) do put(a.actors.map[actor]) end
	for _, actor in ipairs(ctx.hands) do put(a.actors.map[actor]) end
	put(a.actors.map[fake.parent.enemy])
	put(a.actors.map[ctx.env.player])
	local skill = ctx.skill
	if getmetatable(skill.skillCfg.skillCond) then return nil, "skillCond has a metatable" end
	put(positions[skill.skillCfg])
	for _, name in ipairs({ "weapon1Cfg", "weapon2Cfg" }) do
		local cfg = skill[name]
		put(cfg and positions[cfg] or NONE)
		if cfg then
			local meta = getmetatable(cfg.skillCond)
			if not meta or meta.__index ~= skill.skillCfg.skillCond then return nil, "a weapon cfg has another parent" end
			local own = { }
			for key, x in pairs(cfg.skillCond) do own[#own + 1] = { key, x } end
			put(#own)
			for _, entry in ipairs(own) do
				put(sym(entry[1]))
				value(entry[2])
			end
		end
	end
	put(#ctx.cries)
	for _, cry in ipairs(ctx.cries) do
		put(cry.kind)
		put(a.stores.map[cry.skill.skillModList])
		put(a.actors.map[cry.data])
		put(positions[cry.skill.skillCfg])
	end
	put(a.skillTypes.map[SkillType.CreatesCompanion] or NONE)
	for _, mod in ipairs({ COMBAT, MAIN_HAND, OFF_HAND, ARMOUR_BREAK }) do put(a.rows.map[mod]) end
	local payload = { }
	for _, mod in ipairs(S.modsNamed(skill.skillModList, "SkillData")) do
		local x = mod.value
		if type(x) == "table" and type(x.key) == "string" and x.key ~= "ManaReservedBase" and not x.mod and plain(x.value) then payload[x] = "data" end
	end
	for _, mod in ipairs(reachable(ctx, "MinionModifier")) do
		if type(mod.value) == "table" and mod.value.mod then payload[mod.value] = "mod" end
	end
	put(a.refs.n)
	for id = 0, a.refs.n - 1 do
		local x = a.refs.list[id]
		if payload[x] == "data" then
			put(1)
			put(sym(x.key))
			value(x.value)
			put(x.merge == "MAX" and 1 or 0)
		elseif payload[x] == "mod" then
			put(2)
			put(a.rows.map[x.mod])
		else
			put(0)
		end
	end
	put(#ctx.seals)
	for _, seal in ipairs(ctx.seals) do
		put(a.rows.map[seal.mod])
		put(seal.name and sym(seal.name) or NONE)
	end
	return words
end

return S
