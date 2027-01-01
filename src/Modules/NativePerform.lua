-- Path of Building
--
-- Module: Native Perform
-- The inputs of native/src/calc/start.rs and buffs.rs, which calculate
-- calcs.perform up to calcs.defence. P.context, then P.start and P.buffs
-- collect them from env at the entry of calcs.perform, P.pack makes the pack,
-- and P.startWords and P.buffWords write what start/inputs.rs and
-- buffs/inputs.rs read. An error says why the build has no pack.
--
local ffi = require("ffi")
local ipairs, pairs, type, next = ipairs, pairs, type, next
local t_insert = table.insert
local t_concat = table.concat

local NONE = 0xFFFFFFFF
local ATTRIBUTES = { "Str", "Dex", "Int" }
local DAMAGES = { "Physical", "Lightning", "Cold", "Fire", "Chaos" }
local WEAPONS = { }
for i, name in ipairs({ "Axe", "Bow", "Claw", "Crossbow", "Dagger", "Fishing", "Flail", "Mace", "Quarterstaff", "Spear", "Staff",
	"Sword", "Talisman", "Trap", "Unarmed", "Wand" }) do WEAPONS[name] = i - 1 end
local SPECIAL = { ["Vaal Lightning Trap"] = 1, ["Shock Ground"] = 1, ["Summon Skitterbots"] = 2, ["Infernal Cry"] = 3, Reflection = 4 }
local OFF_HANDS = { Targe = 1, Buckler = 1, ["Crest Shield"] = 1, ["Tower Shield"] = 1, Focus = 2 }
local BUFFS = { Buff = 1, Guard = 2, Warcry = 3, Aura = 4, AuraDebuff = 5, Debuff = 6, Curse = 7, CurseBuff = 8, Link = 9 }
local GIVEN = { otherEffects = 1, Aura = 2, VaalAura = 3, AuraDebuff = 4, VaalAuraDebuff = 5, Warcry = 6, Link = 7, Curse = 8, Mark = 9,
	extraAura = 10 }
local STAGED = { Blight = true, ["Blight of Contagion"] = true, ["Blight of Atrophy"] = true, ["Penance Brand of Dissipation"] = true,
	["Earthquake of Amplification"] = true }

local P = { }

local number = ffi.new("union { double number; uint32_t words[2]; }")
-- A text that is equal for equal contents
local function signature(v)
	if type(v) == "table" then
		local fields = { }
		for k, x in pairs(v) do t_insert(fields, signature(k) .. signature(x)) end
		table.sort(fields)
		return "{" .. t_concat(fields) .. "}"
	elseif type(v) == "number" then
		number.number = v
		return "n" .. ffi.string(number, 8)
	elseif type(v) == "string" then
		return #v .. ":" .. v
	end
	return tostring(v)
end
P.signature = signature

-- What ScaleAddMod multiplies, its value, the payload without it and the
-- modifier that has the value
local function payload(mod)
	local v = mod.value
	if type(v) ~= "table" then return 0, v, "", mod end
	local copy = copyTable(v, true)
	if v.mod then
		copy.mod = copyTable(v.mod, true)
		copy.mod.value = nil
		return 1, v.mod.value, copy, v.mod
	elseif v.keyOfScaledMod then
		copy[v.keyOfScaledMod] = nil
		return v.key == "level" and 3 or 2, v[v.keyOfScaledMod], copy, mod
	end
	return 4, nil, copy, mod
end
P.payload = payload

-- What compareModParams compares
local function params(mod)
	local t = { mod.name, mod.type, tostring(mod.flags), tostring(mod.keywordFlags), #mod }
	for _, tag in ipairs(mod) do
		t_insert(t, tag.type)
		t_insert(t, modLib.formatTag(tag))
	end
	for i, s in ipairs(t) do t[i] = #tostring(s) .. ":" .. s end
	return t_concat(t)
end
-- Its tags alone. The bonus in the first one has a place of its own, because
-- calcs.perform changes it.
function P.tagParams(mod)
	local t = { }
	for i, tag in ipairs(mod) do
		if i == 1 and tag.warcryPowerBonus ~= nil then
			tag = copyTable(tag, true)
			tag.warcryPowerBonus = nil
		end
		local s = modLib.formatTag(tag)
		t[i] = #tag.type .. ":" .. tag.type .. #s .. ":" .. s
	end
	return t_concat(t)
end
-- compareModParams compares displayed texts. This shows every difference.
function P.shape(mod, rest)
	local t = copyTable(mod, true)
	t.name, t.value = nil, nil
	if t[1] and t[1].warcryPowerBonus ~= nil then
		t[1] = copyTable(t[1], true)
		t[1].warcryPowerBonus = nil
	end
	return signature(t) .. signature(rest)
end
-- The tags of party members hold texts. compareModParams compares them as texts.
function P.powerBonus(tag)
	local bonus = tag.warcryPowerBonus
	if type(bonus) == "string" and bonus ~= tostring(tonumber(bonus)) then error("warcry power with other digits", 0) end
	return tonumber(bonus)
end
local function unscalable(mod)
	for _, tag in ipairs(mod) do
		if tag.unscalable then return true end
	end
end

-- The order of pairs over a new table that got these keys in this order
function P.pairsOver(keys)
	local t, order = { }, { }
	for _, key in ipairs(keys) do t[key] = true end
	for key in pairs(t) do t_insert(order, key) end
	return order
end

local function statSet(env, skill)
	local effect = skill.activeEffect
	return env.mode == "CALCS" and effect.statSetCalcs or effect.statSet
end

---------------------------------------------------------------------------

-- What calcs.perform sets before anything that is collected here. Returns a
-- function that gives the outputs of the calculation before back, which the
-- first mergeKeystones of calcs.perform can still read.
function P.begin(env)
	local player, enemy = env.player, env.enemy
	local own, other = player.output, enemy.output
	player.output, enemy.output, env.keystonesAdded = { }, { }, { }
	env.partyMembers = env.build.partyTab.actor
	player.partyMembers = env.partyMembers
	env.minion = player.mainSkill.minion
	for _, skill in ipairs(player.activeSkillList) do skill.skillModList = new("ModList"):ModList(skill.baseSkillModList) end
	return function() player.output, enemy.output = own, other end
end

-- root: the list to pack first. texts: every text that no modifier has
function P.context(env)
	local ctx = { env = env, root = new("ModList"):ModList(), texts = { }, stores = { }, cfgs = { }, frames = { }, known = { }, lists = { } }
	ctx.root.actor = { output = ctx.texts, player = env and env.player }
	return ctx
end
local function text(ctx, s)
	if s then ctx.texts[s] = true end
	return s
end
local function add(ctx, mod)
	if not ctx.known[mod] then
		ctx.known[mod] = true
		ctx.root:AddMod(mod)
	end
end

-- Every skillData is the output of an actor. The skills are the first cfgs.
local function minionLimit(skill)
	return skill.minion and skill.minion.minionData and skill.minion.minionData.limit
end

-- If a skill of the minion has buffs. calcs.perform makes these skills.
function P.minionBuffs(skill)
	for _, own in ipairs(skill.minion and skill.minion.activeSkillList or { }) do
		if #own.buffList > 0 then return true end
	end
	return false
end

local function addSkills(ctx)
	local player = ctx.env.player
	local actor = ctx.root.actor
	for _, skill in ipairs(player.activeSkillList) do
		local granted = skill.activeEffect.grantedEffect
		text(ctx, granted.name)
		text(ctx, granted.id)
		text(ctx, minionLimit(skill))
		t_insert(ctx.lists, skill.skillModList)
		t_insert(ctx.stores, skill.skillModList)
		t_insert(ctx.stores, skill.baseSkillModList)
		t_insert(ctx.cfgs, skill.skillCfg)
		if not ctx.frames[skill.skillData] then
			actor.enemy = { output = skill.skillData }
			actor = actor.enemy
			ctx.frames[skill.skillData] = actor
		end
	end
	ctx.skillSource, ctx.playerCfg = #ctx.cfgs, #ctx.cfgs + 1
	t_insert(ctx.cfgs, { source = "Skill" })
	t_insert(ctx.cfgs, { actor = "player" })
end
function P.addStores(ctx)
	local env = ctx.env
	for _, db in ipairs({ env.modDB, env.player.modDB, env.enemyDB }) do t_insert(ctx.stores, db) end
	addSkills(ctx)
end

-- After everything is collected. pack: of NativeStore.lua. ctx.a is the arena.
function P.pack(ctx, pack)
	t_insert(ctx.root, 1, modLib.createMod("NativeTexts", "LIST", true))
	local handle = pack(ctx.root, ctx.stores, ctx.cfgs)
	assert(not handle.broken, handle.broken)
	P.writer(ctx, handle.arena)
end

-- ctx.words and what writes to them
function P.writer(ctx, a)
	local w, classes, count = { }, { }, 0
	ctx.a, ctx.words = a, w
	local function put(x) w[#w + 1] = x or error("a number is missing", 0) end
	local function sym(s) put(s and (ctx.a.strings.map[s] or error("text without a symbol: " .. s, 0)) or NONE) end
	local function num(n)
		number.number = n
		put(number.words[0])
		put(number.words[1])
	end
	ctx.put, ctx.sym, ctx.num = put, sym, num
	function ctx.bool(x) put(x and 1 or 0) end
	function ctx.value(v, from)
		if v == nil then put(0)
		elseif v == false then put(1)
		elseif v == true then put(2)
		elseif type(v) == "number" then
			put(3)
			num(v)
		elseif type(v) == "string" then
			put(4)
			put((from or a).strings.map[v] or error("text without a symbol: " .. v, 0))
		else
			put(5)
			put((from or a).refs.map[v])
		end
	end
	-- Equal texts get the same number
	function ctx.class(s)
		if not classes[s] then
			count = count + 1
			classes[s] = count
		end
		put(classes[s])
	end
	function ctx.precision(name, kind)
		local digits = data.highPrecisionMods[name] and data.highPrecisionMods[name][kind]
		ctx.bool(digits)
		if digits then num(10 ^ digits) end
		num(10 ^ data.defaultHighPrecision)
	end
end

---------------------------------------------------------------------------
-- calc/start.rs

-- The modifiers with tags that closing.rs adds, in the order of its enum Made
local function tagged()
	local mod = modLib.createMod
	local function when(var) return { type = "Condition", var = var } end
	local function times(var, limit) return { type = "Multiplier", var = var, limit = limit } end
	return {
		mod("Life", "INC", 0, "Satiated", times("SatiatedStack", 1)),
		mod("DamageGainAsPhysical", "BASE", 0, "Satiated", times("SatiatedStack", 1)),
		mod("DamageGainAsChaos", "BASE", 0, "Unholy Might", times("UnholyMightMagnitude")),
		mod("DamageTakenOverTime", "INC", 0, "Withered", times("WitheredStack", 10)),
		mod("ChaosDamageTaken", "INC", 0, "Withered", ModFlag.Hit, times("WitheredStack", 1)),
		mod("FireDamageTaken", "INC", 0, "Withered", ModFlag.Hit, times("WitheredStack", 1)),
		mod("SelfBleedChance", "BASE", 0, "Incision", times("IncisionStack", 10)),
		mod("ChaosCanFreeze", "FLAG", true, when("ColdUnravel")),
		mod("ChaosCanIgnite", "FLAG", true, when("FireUnravel")),
		mod("ChaosCanShock", "FLAG", true, when("LightningUnravel")),
		mod("Multiplier:SoulEater", "BASE", 1, "Base", times("SoulEaterStack", 1)),
		mod("ActionSpeed", "INC", 0, "Chill", when("Chilled")),
		mod("ColdDamageTaken", "INC", 0, "Bonechill", when("Chilled")),
		mod("DamageTaken", "INC", 0, "Asphyxia's Wrath", when("Chilled")),
		mod("DamageTaken", "INC", 0, "Shock", when("Shocked")),
		mod("DamageTaken", "INC", 0, "Shock", when("Shocked"), times("ShockStacks", 1)),
		mod("Condition:AlreadyChilled", "FLAG", true, when("Chilled")),
		mod("Condition:AlreadyShocked", "FLAG", true, when("Shocked")),
	}
end

local function eachNamed(db, name, fn)
	while db do
		for _, mod in ipairs(db.mods and db.mods[name] or db) do
			if mod.name == name then fn(mod) end
		end
		db = db.parent
	end
end

-- The worn items in the order of pairs
local function wornItems(ctx, template)
	local env, player = ctx.env, ctx.env.player
	ctx.prefix = text(ctx, "Many Sources:" .. colorCodes.SOURCE)
	local list = { }
	for slot, item in pairs(player.itemList) do
		if item.name:match("Kalandra's Touch") then
			if slot == "Ring 2" then item = player.itemList["Ring 1"]
			elseif slot == "Ring 1" then item = player.itemList["Ring 2"] end
		end
		local worn = { slot = text(ctx, slot), effect = text(ctx, "EffectOfBonusesFrom" .. slot), mods = { } }
		for _, mod in ipairs(item and (item.modList or item.slotModList[2]) or { }) do
			local socketed = false
			for _, tag in ipairs(mod) do socketed = socketed or tag.type == "SocketedIn" end
			if not socketed then
				local scaled = type(mod.value) == "number" and (mod.type == "BASE" or mod.type == "INC")
				t_insert(worn.mods, { template(mod), scaled and modLib.formatModParams(mod) })
			end
		end
		local effect = env.modDB:Sum("INC", nil, worn.effect) / 100
		if effect > 0 then
			worn.percent = effect * 100
			worn.source = text(ctx, ctx.prefix .. tostring(worn.percent) .. "% " .. slot .. " Bonus Effect")
		end
		t_insert(list, worn)
	end
	return list
end

-- Flasks or charms in the order of mergeFlasks, and if two have the same place
local function ordered(env, set)
	local slots, list, tied = env.itemSlotIndex or { }, { }, false
	for item in pairs(set) do t_insert(list, item) end
	local function key(item) return slots[item] or 0, item.id or 0 end
	table.sort(list, function(a, b)
		local x, i = key(a)
		local y, j = key(b)
		if x ~= y then return x < y end
		return i < j
	end)
	for i = 2, #list do
		local x, a = key(list[i - 1])
		local y, b = key(list[i])
		tied = tied or x == y and a == b
	end
	return list, tied
end
local function flaskEffect(ctx, item, stats, template)
	local effect = { inc = stats.effectInc, magic = item.rarity == "MAGIC", lists = { } }
	local function put(key, mods)
		if not mods[1] then return end
		local rows = { }
		for i, mod in ipairs(mods) do rows[i] = template(mod) end
		t_insert(effect.lists, { text(ctx, key), rows })
	end
	put(item.baseName, item.buffModList)
	local key = item.title
	if item.rarity ~= "UNIQUE" and item.rarity ~= "RELIC" then
		key = ""
		for _, mod in ipairs(item.modList) do key = key .. modLib.formatModParams(mod) .. "&" end
	end
	put(key, item.modList)
	return effect
end
-- The names of the first count effects, in the order in which Lua adds them
local function effectKeys(list, count)
	local keys, seen = { }, { }
	for i = 1, count do
		for _, own in ipairs(list[i].effect.lists) do
			if not seen[own[1]] then
				seen[own[1]] = true
				t_insert(keys, own[1])
			end
		end
	end
	return keys
end

-- skipEHP: of calcs.perform. private: calcs.performPrivate of CalcPerform.lua.
-- more: modifiers that a candidate can add
function P.start(ctx, skipEHP, private, more)
	local env = ctx.env
	local player, enemy = env.player, env.enemy
	local own = { skipEHP = skipEHP, rows = { }, payloads = { }, templates = { }, decays = { } }
	ctx.start = own
	local seen = { }
	local function row(mod)
		if seen[mod] then return end
		seen[mod] = true
		t_insert(own.rows, mod)
		add(ctx, mod)
		if type(mod.value) == "table" then
			t_insert(own.payloads, mod.value)
			if mod.value.mod then row(mod.value.mod) end
		end
	end
	local at = { }
	local function template(mod)
		if not at[mod] then
			row(mod)
			at[mod] = #own.templates
			t_insert(own.templates, mod)
		end
		return at[mod]
	end
	for i, skill in ipairs(player.activeSkillList) do
		local set = skill.skillData
		own.decays[i] = not (set.decayPerSecond or set.decayRemovedPerSecond) and private.getDecaySkillData(env, skill)
	end

	for _, db in ipairs({ player.enemy.modDB, enemy.modDB, enemy.enemy.modDB }) do t_insert(ctx.stores, db) end

	-- Rows that only tables lead to
	for name, node in pairs(env.spec.tree.keystoneMap) do
		text(ctx, name)
		for _, mod in ipairs(node.modList or { }) do row(mod) end
	end
	for _, db in ipairs({ env.modDB, player.modDB, enemy.modDB }) do eachNamed(db, "EnemyModifier", row) end
	for _, mod in ipairs(more or { }) do row(mod) end
	own.wasting, own.granted = { }, { }
	local function implied(mod)
		if type(mod.value) == "table" and mod.name == "AbyssalWastingImpliesCondition" then
			own.wasting[mod.value] = true
			text(ctx, mod.value.condition)
			text(ctx, "Condition:" .. mod.value.condition)
		end
	end
	eachNamed(env.modDB, "AbyssalWastingImpliesCondition", implied)
	for _, mod in ipairs(own.rows) do implied(mod) end
	own.shocked = modLib.createMod("ShockOverride", "BASE", 0, "Shocked Ground", { type = "ActorCondition", actor = "enemy", var = "OnShockedGround" })
	own.summoned = { }
	for i, name in ipairs({ "Multiplier:SummonedMinion", "Multiplier:MinionPresenceCount" }) do
		own.summoned[i] = modLib.createMod(name, "BASE", 0, "Config", { type = "Condition", var = "Combat" })
		row(own.summoned[i])
	end
	own.bear = modLib.createMod("Armour", "BASE", 10, "Bear Form", { type = "Multiplier", var = "Level", base = 10 })
	own.made = tagged()
	row(own.shocked)
	row(own.bear)
	for _, mod in ipairs(own.made) do row(mod) end
	for _, mod in ipairs(env.weaponModList1 or { }) do row(mod) end
	eachNamed(env.modDB, "AbyssalWastingAlsoGrants", row)
	for _, mod in ipairs(own.rows) do
		if type(mod.value) == "table" and mod.name == "AbyssalWastingAlsoGrants" then own.granted[mod.value] = true end
	end

	own.worn = wornItems(ctx, template)
	own.legacies = { }
	local stacked = { }
	for name, def in pairs(private.legacies) do
		t_insert(own.legacies, { text(ctx, name), def.effects })
		for _, entry in ipairs(def.effects) do text(ctx, entry.stat) end
		if env.modDB:Sum("BASE", nil, name) > 0 then t_insert(stacked, name) end
	end

	local function using(item) return text(ctx, "Using" .. item.baseName:gsub("%s+", "")) end
	local flasks, tiedFlasks = ordered(env, env.flasks)
	local charms, tiedCharms = ordered(env, env.charms)
	own.tied = tiedFlasks or tiedCharms
	own.flasks, own.charms = { }, { }
	for i, item in ipairs(flasks) do
		local kind = item.base.flask
		local flask = { name = text(ctx, item.name), using = using(item), kind = kind, stats = item.flaskData,
			effect = flaskEffect(ctx, item, item.flaskData, template) }
		if kind.life or kind.mana then flask.effect.magic = false end
		own.flasks[i] = flask
		own.silver = own.silver or item.baseName:match("Silver Flask")
	end
	for i, item in ipairs(charms) do own.charms[i] = { using = using(item), effect = flaskEffect(ctx, item, item.charmData, template) } end
	text(ctx, "LifeFlask")
	text(ctx, "ManaFlask")

	-- The keys of tables that Lua fills, and the order in which pairs gives them
	local function order(keys) return { keys, P.pairsOver(keys) } end
	own.orders = { flasks = { order(effectKeys(own.flasks, #own.flasks)) }, charms = { }, legacies = { order(stacked) },
		recovery = { order({ "LifeFlask", "ManaFlask" }), order({ "ManaFlask", "LifeFlask" }) } }
	for n = 1, #own.charms do own.orders.charms[n] = order(effectKeys(own.charms, n)) end
	own.chillFirst = next({ ["Chill"] = { }, ["Shock"] = { } }) == "Chill"

	for _, need in ipairs(env.requirementsTable) do
		if need.source == "Item" then
			for _, attr in ipairs(ATTRIBUTES) do text(ctx, attr .. "RequirementsOn" .. need.sourceSlot) end
		end
	end
	for i = 1, 2 do
		local weapon = player["weaponData" .. i]
		local info = env.data.weaponTypeInfo[weapon.type]
		if info then text(ctx, info.label or weapon.type) end
	end
end

local function putHands(ctx)
	local env = ctx.env
	local player, items = env.player, env.player.itemList
	local put, bool, sym, num, value = ctx.put, ctx.bool, ctx.sym, ctx.num, ctx.value
	local off = items["Weapon 2"]
	put(off and (OFF_HANDS[off.type] or 3) or 0)
	for _, slot in ipairs({ "Helmet", "Body Armour", "Gloves", "Boots" }) do bool(items[slot]) end
	for i = 1, 2 do
		local weapon = player["weaponData" .. i]
		bool(weapon.type)
		if weapon.type then
			local info = env.data.weaponTypeInfo[weapon.type]
			bool(weapon.type == "None")
			put(WEAPONS[info.flag])
			bool(info.melee)
			bool(info.oneHand)
			sym(info.label or weapon.type)
			bool(weapon.type == "Claw")
			bool(weapon.type == "Dagger")
			bool(weapon.countsAsAll1H)
			bool(weapon.countsAsAll1H and weapon.name:match("Varunastra"))
			for _, name in ipairs({ "Axe", "Sword", "Dagger", "Mace", "Claw", "Spear" }) do
				local added = weapon["AddedUsing" .. name]
				value(added and true or added)
			end
		end
	end
	for i = 1, 2 do
		local item, weapon = items["Weapon " .. i], player["weaponData" .. i]
		local martial = item and item.base and item.base.weapon
		bool(martial)
		if martial then
			for _, which in ipairs({ "Min", "Max" }) do
				for _, damage in ipairs(DAMAGES) do value(weapon[damage .. which]) end
			end
			num(item.baseModList:Sum("BASE", nil, "Accuracy"))
		end
	end
end

function P.startWords(ctx)
	local env, own, a = ctx.env, ctx.start, ctx.a
	local player, enemy = env.player, env.enemy
	local put, bool, sym, num, value, class = ctx.put, ctx.bool, ctx.sym, ctx.num, ctx.value, ctx.class
	local function store(db) put(a.stores.map[db]) end
	local function id(mod) put(a.rows.map[mod]) end
	local function ids(list)
		put(#list)
		for _, mod in ipairs(list) do id(mod) end
	end
	local function types(skill, ...)
		for _, name in ipairs({ ... }) do bool(skill.skillTypes[SkillType[name] or error("no skill type " .. name, 0)]) end
	end

	for _, db in ipairs({ env.modDB, player.modDB, env.enemyDB, player.modDB, player.enemy.modDB, enemy.modDB, enemy.enemy.modDB }) do store(db) end
	put(a.actors.map[player])
	put(ctx.skillSource)
	put(ctx.playerCfg)
	bool(env.mode_combat)
	bool(env.mode_effective)
	bool(env.mode_buffs)
	bool(env.buildBreakdown)
	bool(player.mainSkill.minion)
	local party = env.partyMembers
	value(party.modDB:Flag(nil, "PartyMemberFortifyEqualToYours") and party.output.FortificationStacks or nil)
	value(party.modDB:Flag(nil, "PartyMemberMaximumEnduranceChargesEqualToYours") and party.output.EnduranceChargesMax or nil)
	bool(env.talismanModList and player.itemList["Amulet"])
	bool(own.tied)
	local keystones = { }
	for name in pairs(env.spec.tree.keystoneMap) do t_insert(keystones, name) end
	put(#keystones)
	for _, name in ipairs(keystones) do
		sym(name)
		ids(env.spec.tree.keystoneMap[name].modList)
	end
	put(#own.payloads)
	for _, each in ipairs(own.payloads) do
		put(a.refs.map[each])
		if each.mod then id(each.mod) else put(NONE) end
	end
	-- Those that a modifier of the pack has
	local function packed(set)
		local list = { }
		for each in pairs(set) do
			if a.refs.map[each] then t_insert(list, each) end
		end
		put(#list)
		return ipairs(list)
	end
	for _, each in packed(own.wasting) do
		put(a.refs.map[each])
		sym(each.condition)
		sym("Condition:" .. each.condition)
		bool(each.applyToEnemy)
	end
	id(own.shocked)
	for _, mod in ipairs(own.summoned) do id(mod) end
	id(own.bear)
	put(#player.activeSkillList)
	local main
	for i, skill in ipairs(player.activeSkillList) do
		local flags = statSet(env, skill).skillFlags
		local granted = skill.activeEffect.grantedEffect
		if skill == player.mainSkill then main = i - 1 end
		store(skill.skillModList)
		store(skill.baseSkillModList)
		put(i - 1)
		put(a.actors.map[ctx.frames[skill.skillData]])
		sym(granted.name)
		sym(granted.id)
		put(SPECIAL[granted.name] or 0)
		bool(skill.minion)
		if skill.minion then
			local limit = minionLimit(skill)
			bool(limit)
			if limit then sym(limit) sym(limit) end
			bool(skill.skillData.loyaltyRedirect)
		end
		for _, name in ipairs({ "minion", "brand", "totem", "hex", "warcry" }) do bool(flags[name]) end
		types(skill, "TotemCastsWhenNotDetached", "ChillingArea", "NonHitChill", "Minion", "Persistent", "CreatesUndeadMinion",
			"CrossbowAmmoSkill", "Grenade", "CreatesCompanion")
	end
	put(main)
	put(#own.templates)
	for _, mod in ipairs(own.templates) do
		local target, v, _, sub = payload(mod)
		id(mod)
		class(params(mod))
		put(target)
		value(v)
		bool(target == 1 or (target == 2 or target == 3) and mod.value.keyOfScaledMod == "value")
		bool(unscalable(mod))
		bool(mod.type == "LIST")
		ctx.precision(sub.name, sub.type)
	end
	local function putEffect(effect)
		num(effect.inc)
		bool(effect.magic)
		put(#effect.lists)
		for _, list in ipairs(effect.lists) do
			sym(list[1])
			put(#list[2])
			for _, at in ipairs(list[2]) do put(at) end
		end
	end
	put(#own.flasks)
	for _, flask in ipairs(own.flasks) do
		local stats = flask.stats
		sym(flask.name)
		sym(flask.using)
		for _, kind in ipairs({ "life", "mana" }) do
			bool(flask.kind[kind])
			if flask.kind[kind] then
				value(stats[kind .. "Base"])
				value(stats[kind .. "Total"])
				bool(stats[kind .. "EffectNotRemoved"])
			end
		end
		bool(stats.manaTotal ~= 0)
		value(stats.duration)
		value(stats.instantPerc)
		putEffect(flask.effect)
	end
	for _, name in ipairs({ "Life", "Mana", "EnergyShield", "Ward" }) do ctx.precision(name .. "Recovery", "BASE") end
	sym("LifeFlask")
	sym("ManaFlask")
	put(#own.charms)
	for _, charm in ipairs(own.charms) do
		sym(charm.using)
		putEffect(charm.effect)
	end
	local equipped = 0
	for _ in pairs(env.equippedCharms or { }) do equipped = equipped + 1 end
	num(equipped)

	putHands(ctx)
	local flags = statSet(env, player.mainSkill).skillFlags
	for _, name in ipairs({ "trap", "mine", "totem", "attack", "spell", "minion", "duration", "hit", "fakeHit" }) do bool(flags[name]) end
	types(player.mainSkill, "Movement", "Vaal", "CanGainGlory", "Channel", "Bear", "Wolf", "Wyvern")

	put(#env.requirementsTable)
	for _, need in ipairs(env.requirementsTable) do
		local base = need.source == "Item" and need.sourceItem.base
		put(base and (base.weapon and 1 or 0) or need.source == "Gem" and 2 or need.source == "Support Gems" and 3 or 4)
		for _, attr in ipairs(ATTRIBUTES) do num(need[attr] or 0) end
		for _, attr in ipairs(ATTRIBUTES) do sym(base and attr .. "RequirementsOn" .. need.sourceSlot) end
		bool(need.sourceSlot == "Weapon 1")
		bool(base and base.weapon and env.data.weaponTypeInfo[base.type].melee or need.source == "Gem" and need.sourceGem.gemData.tags.melee)
	end

	for _, slot in ipairs({ "Helmet", "Gloves", "Boots", "Body Armour", "Weapon 2", "Weapon 3" }) do
		local item = player.itemList[slot]
		bool(item and item.armourData)
		if item and item.armourData then
			for _, name in ipairs({ "EnergyShield", "Evasion", "Armour" }) do num(item:GetArmourDataValue(name, player.level)) end
		end
	end
	put(#own.worn)
	for _, worn in ipairs(own.worn) do
		sym(worn.slot)
		sym(worn.effect)
		bool(worn.slot == "Amulet")
		put(#worn.mods)
		for _, mod in ipairs(worn.mods) do
			put(mod[1])
			if mod[2] then class("group" .. mod[2]) else put(NONE) end
		end
		bool(worn.source)
		if worn.source then
			num(worn.percent)
			sym(worn.source)
		end
	end
	sym(ctx.prefix)
	put(#own.legacies)
	for _, legacy in ipairs(own.legacies) do
		sym(legacy[1])
		put(#legacy[2])
		for _, entry in ipairs(legacy[2]) do
			sym(entry.stat)
			sym(entry.type)
			num(entry.value)
		end
	end

	-- closing.rs
	put(a.actors.map[enemy])
	ids(own.made)
	ids(env.weaponModList1 or { })
	for _, each in packed(own.granted) do
		put(a.refs.map[each])
		id(each.mod)
		bool(each.unscalable)
		bool(each.applyToEnemy)
	end
	put(#player.activeSkillList)
	for i in ipairs(player.activeSkillList) do
		local decay = own.decays[i]
		bool(decay)
		if decay then
			value(decay.decayPerSecond)
			value(decay.decayRemovedPerSecond)
		end
	end
	bool(own.chillFirst)
	bool(own.silver)
	local source = player.mainSkill.activeEffect.srcInstance
	bool(not source or source.selfCast)
	num(env.itemModDB.multipliers["ManaFlask2MaxCharges"] or 0)
	num(env.configInput.multiplierManaBurnStacks or 0)
	for _, ailment in ipairs({ "Chill", "Shock" }) do
		-- closing.rs rounds them down to whole numbers
		if data.nonDamagingAilment[ailment].precision ~= 0 then error(ailment .. " has digits now", 0) end
	end
	bool(own.skipEHP)

	for _, kind in ipairs({ "flasks", "charms", "recovery", "legacies" }) do
		put(#own.orders[kind])
		for _, order in ipairs(own.orders[kind]) do
			for _, list in ipairs(order) do
				put(#list)
				for _, key in ipairs(list) do sym(key) end
			end
		end
	end
end

---------------------------------------------------------------------------
-- calc/buffs.rs

-- The name of a buff's modifier for totems
local function totemName(name)
	if name == "Speed" or name == "CritMultiplier" or name == "CritChance" then return end
	local s, n = name:gsub("Condition:", "Condition:Totem")
	return n > 0 and s or "Totem" .. name
end

-- A buff as an input. row: adds a modifier to the pack and returns its place
local function buffInput(ctx, row, buff, skill)
	local name = text(ctx, buff.name)
	local compact = name:gsub(" ", "")
	local cry = name:gsub(" Cry", ""):gsub("'s", ""):gsub(" ", "")
	local own = { buff = buff, name = name, rows = { }, stackRow = NONE, socket = 1 }
	if buff.type == "Debuff" or buff.type == "AuraDebuff" then
		own.stackRow = row(modLib.createMod("Multiplier:" .. name .. "Stack", "BASE", 0, name))
	end
	own.keys = { "AffectedBy" .. (buff.type == "Warcry" and cry or compact), "SelfCast" .. compact, compact .. "Effect", compact .. "Magnitude",
		cry .. "EmpoweredAttacks", "Num" .. cry .. "Empowers" }
	for _, key in ipairs(own.keys) do text(ctx, key) end
	own.vaal = text(ctx, name:sub(1, 4) == "Vaal" and "AffectedBy" .. name:sub(6):gsub(" ", "") or nil)
	own.totem = text(ctx, "Totem " .. name)
	own.stack = text(ctx, buff.stackVar and "Multiplier:" .. buff.stackVar)
	own.limit = text(ctx, buff.stackLimitVar and "Multiplier:" .. buff.stackLimitVar)
	for _, var in pairs({ buff.cond, buff.enemyCond }) do
		text(ctx, var)
		text(ctx, "Condition:" .. var)
	end
	for i, mod in ipairs(buff.modList) do own.rows[i] = row(mod) end
	local group = skill.socketGroup or { }
	own.slot = baseWeaponSlotName(group.slot or "")
	own.equipment = (group.source or "") ~= ""
	for i, gem in ipairs(group.gemList or { }) do
		if gem.gemData and gem.gemData.name == name then
			own.socket = i
			break
		end
	end
	return own
end

-- What party members give, in the order of the loops of calcs.perform
local function partyInput(ctx, row)
	local party, out = ctx.env.partyMembers, { }
	local function give(kind, list)
		for name, each in pairs(list or { }) do
			if kind ~= "Aura" and kind ~= "AuraDebuff" or name ~= "Vaal" then
				local ally = { kind = each.isMark and "Mark" or kind, name = text(ctx, name), rows = { } }
				ally.effect = tonumber(each.effectMult or (kind == "Warcry" or kind == "Link") and 100) or error("party buff without an effect", 0)
				ally.affected = text(ctx, "AffectedBy" .. name:gsub(" ", ""))
				ally.vaal = text(ctx, kind == "VaalAura" and "AffectedBy" .. name:sub(6):gsub(" ", "") or nil)
				for i, mod in ipairs(each.modList) do ally.rows[i] = row(mod) end
				t_insert(out, ally)
			end
		end
	end
	local auras = party.Aura
	give("otherEffects", auras.otherEffects)
	for _, kind in ipairs({ "Aura", "AuraDebuff" }) do
		give(kind, auras[kind])
		give("Vaal" .. kind, auras[kind] and auras[kind].Vaal)
	end
	for _, kind in ipairs({ "Warcry", "Link", "Curse" }) do give(kind, party[kind] and party[kind][kind]) end
	give("extraAura", auras.extraAura)
	return out
end

-- lists: with the buffs of the skills, which the first part of the port does
-- not need
function P.buffs(ctx, lists)
	local env = ctx.env
	local own = { rows = { }, ids = { }, skills = { }, extras = { } }
	ctx.buffs = own
	local function row(mod) return P.buffRow(ctx, mod) end
	for i, skill in ipairs(env.player.activeSkillList) do
		local effect = skill.activeEffect
		local name = text(ctx, effect.grantedEffect.name)
		text(ctx, skill.skillCfg.skillName)
		local each = { list = { } }
		for j, buff in ipairs(lists and skill.buffList or { }) do each.list[j] = buffInput(ctx, row, buff, skill) end
		-- What getSkillBuffs adds
		if skill.skillTypes[SkillType.GeneratesRemnants] then
			local mod = modLib.createMod("DamageGainAsChaos", "BASE", 0, effect.grantedEffect.modSource,
				{ type = "GlobalEffect", effectType = "Buff", effectName = name, remnant = true, unscalable = true })
			each.flame = buffInput(ctx, row, { type = "Buff", name = name, modList = { mod } }, skill)
		end
		local uuid = env.limitedSkills and cacheSkillUUID(skill, env)
		local stage = not statSet(env, skill).skillFlags.disable and skill.skillPart == 2 and not (uuid and env.limitedSkills[uuid])
		each.cached = stage and STAGED[name]
		if stage and (name == "Scorching Ray" or name == "Scorching Ray of Immolation") then
			local prefix = "Multiplier:" .. name:gsub("%s+", "")
			each.stages = { text(ctx, prefix .. "MaxStages"), text(ctx, prefix .. "StageAfterFirst") }
		end
		for _, support in ipairs(skill.supportList or { }) do
			each.combustion = each.combustion or support.grantedEffect.name == "Combustion"
		end
		own.skills[i] = each
	end
	own.party = lists and partyInput(ctx, row) or { }
	local known = { }
	local function extra(mod)
		if type(mod.value) == "table" and mod.value.mod and not known[mod.value] then
			known[mod.value] = true
			row(mod.value.mod)
			t_insert(own.extras, mod.value)
		end
	end
	for _, name in ipairs({ "ExtraAuraEffect", "ExtraAuraDebuffEffect", "ExtraAura", "AffectedByAuraMod" }) do
		eachNamed(env.modDB, name, extra)
		for _, mod in ipairs(ctx.start and ctx.start.rows or { }) do
			if mod.name == name then extra(mod) end
		end
	end
	-- An aura asks the list of its skill
	for _, skill in ipairs(env.player.activeSkillList) do eachNamed(skill.skillModList, "ExtraAuraEffect", extra) end
	own.combustion = row(modLib.createMod("FireResist", "BASE", 0, "Combustion",
		{ type = "GlobalEffect", effectType = "Debuff", effectName = "Combustion" }, { type = "Condition", var = "Ignited" }))
	own.impale = row(modLib.createMod("Multiplier:ImpaleStacks", "BASE", 0, "Config", { type = "Condition", var = "Combat" }))
	for _, mod in ipairs(own.rows) do
		text(ctx, totemName(mod.name))
		text(ctx, "Totem" .. mod.name)
	end
end
-- The place of a modifier in the templates of the buffs
function P.buffRow(ctx, mod)
	local own = ctx.buffs
	if not own.ids[mod] then
		own.ids[mod] = #own.rows
		t_insert(own.rows, mod)
		add(ctx, mod)
	end
	return own.ids[mod]
end

function P.buffTemplates(ctx, totems)
	local own, a = ctx.buffs, ctx.a
	local put, bool, sym, value, class = ctx.put, ctx.bool, ctx.sym, ctx.value, ctx.class
	local places
	own.tags, places = { false }, { }
	put(#own.rows)
	for _, mod in ipairs(own.rows) do
		local target, v, rest, sub = payload(mod)
		put(a.rows.map[mod])
		put(target)
		class(P.tagParams(mod))
		class(P.shape(mod, rest))
		if target ~= 0 then value(v) end
		bool(target == 1 or (target == 2 or target == 3) and mod.value.keyOfScaledMod == "value")
		bool(unscalable(mod))
		ctx.precision(sub.name, sub.type)
		local tag = mod[1]
		if tag and not places[tag] then
			places[tag] = #own.tags
			t_insert(own.tags, tag)
		end
		put(places[tag] or 0)
		value(tag and tag.effectType == "Warcry" and tonumber(tag.div) or nil)
		value(tag and tonumber(tag.limit) or nil)
		local totem = totemName(mod.name)
		sym(totems and totem)
		bool(not totem)
		local defence = mod.name == "EnergyShield" or mod.name == "Armour" or mod.name == "Evasion" or mod.name:match("Resist?M?a?x?$")
		bool(defence)
		sym(totems and defence and "Totem" .. mod.name)
	end
	put(#own.tags)
	for _, tag in ipairs(own.tags) do value(tag and P.powerBonus(tag) or nil) end
end

function P.buffWords(ctx)
	local env, own, a = ctx.env, ctx.buffs, ctx.a
	local player = env.player
	local put, bool, sym, num, value = ctx.put, ctx.bool, ctx.sym, ctx.num, ctx.value
	local function types(skill, ...)
		for _, name in ipairs({ ... }) do bool(skill.skillTypes[SkillType[name]]) end
	end
	local function var(name)
		sym(name)
		if name then sym("Condition:" .. name) end
	end
	local function putBuff(each)
		local buff = each.buff
		put(BUFFS[buff.type])
		sym(each.name)
		put(#each.rows)
		for _, at in ipairs(each.rows) do put(at) end
		var(buff.cond)
		var(buff.enemyCond)
		bool(buff.allowTotemBuff)
		bool(buff.activeSkillBuff)
		bool(buff.applyNotPlayer)
		bool(buff.remnantsAffectAllies)
		sym(each.stack)
		value(buff.stackLimit)
		sym(each.limit)
		put(each.stackRow)
		for _, key in ipairs(each.keys) do sym(key) end
		sym(each.vaal)
		bool(each.name == "Vaal Molten Shell")
		sym(each.totem)
		num(data.cursePriority[each.name] or 0)
		num(data.cursePriority[each.slot] or 0)
		put(each.socket)
		bool(each.equipment)
	end
	P.buffTemplates(ctx, true)
	put(a.stores.map[env.modDB])
	put(a.stores.map[player.modDB])
	put(a.stores.map[env.enemyDB])
	put(a.actors.map[player])
	bool(env.mode_buffs)
	put(#own.skills)
	local main
	for i, skill in ipairs(player.activeSkillList) do
		local each, effect = own.skills[i], skill.activeEffect
		local flags = statSet(env, skill).skillFlags
		if skill == player.mainSkill then main = i - 1 end
		put(a.stores.map[skill.skillModList])
		put(i - 1)
		put(a.actors.map[ctx.frames[skill.skillData]])
		sym(effect.grantedEffect.name)
		sym(skill.skillCfg.skillName)
		bool(flags.disable)
		types(skill, "Herald", "Aura", "AuraAffectsEnemies", "GeneratesRemnants")
		bool(flags.totem)
		value(skill.skillTypes[SkillType.Mark])
		types(skill, "Triggered", "Attack", "Damage")
		bool(each.combustion)
		bool(skill.minion)
		bool(P.minionBuffs(skill))
		bool(effect.grantedEffect.id and effect.grantedEffect.id:match("^SummonSpectre"))
		bool(each.cached)
		bool(each.stages)
		if each.stages then
			sym(each.stages[1])
			sym(each.stages[2])
		end
		value(skill.buffSkill)
		value(skill.debuffSkill)
		value(skill.totemBuffSkill)
		put(#each.list)
		for _, buff in ipairs(each.list) do putBuff(buff) end
		bool(each.flame)
		if each.flame then putBuff(each.flame) end
	end
	put(main)
	bool(env.mode_effective)
	bool(env.mode_combat)
	bool(env.minion)
	put(#own.party)
	for _, ally in ipairs(own.party) do
		put(GIVEN[ally.kind])
		sym(ally.name)
		put(#ally.rows)
		for _, at in ipairs(ally.rows) do put(at) end
		num(ally.effect)
		sym(ally.affected)
		sym(ally.vaal)
	end
	bool(env.build and env.build.partyTab.enableExportBuffs and env.mode ~= "CALCULATOR")
	put(#own.extras)
	for _, each in ipairs(own.extras) do
		put(a.refs.map[each])
		put(own.ids[each.mod])
		bool(each.onlyAllies)
		bool(each.notBuff)
	end
	for i = 1, 3 do num(data.cursePriority["Ring " .. i]) end
	put(own.combustion)
	put(own.impale)
	-- A global that CalcPerform.lua reads
	local affected = rawget(_G, "affectedByAura")
	bool(affected)
	if affected then
		local stores = { }
		for actor in pairs(affected) do t_insert(stores, a.stores.map[actor.modDB]) end
		put(#stores)
		for _, store in ipairs(stores) do put(store) end
	end
end

return P
