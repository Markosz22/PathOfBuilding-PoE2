-- Entry states for native/audit/shadow_offence.lua that no candidate of the fixtures has. change gets the
-- env, actor and skill at the entry of calcs.offence and may change them. The calculation ends after the
-- comparison. refuses is a text of the reason that Rust must give, raises one of Lua's error. late names
-- writes that this state shows late: outputs, "data" or "mod" with a name, or "source" for one of the source of a pass.
local cases = {}
local function case(name, change, more)
	local entry = more or {}
	entry.name, entry.change = name, change
	cases[#cases + 1] = entry
end

local F, K = ModFlag, KeywordFlag
local COMBAT = { type = "Condition", var = "Combat" }
local STRENGTH = { type = "PerStat", stat = "Str", div = 10 }
local LIMITED = { type = "Multiplier", var = "ShadowCharge", limit = 25, limitTotal = true }
local ATTACK = { type = "SkillType", skillType = SkillType.Attack }
-- A modifier of the skill, and one of its actor
local function mod(c, name, kind, value, ...) c.mods:NewMod(name, kind, value, ...) end
local function global(c, ...) c.actor.modDB:NewMod(...) end
local function flag(c, ...)
	for _, name in ipairs({ ... }) do mod(c, name, "FLAG", true, "Tree:1") end
end
local function types(c, wanted)
	local list = copyTable(c.skill.skillTypes, true)
	for name, value in pairs(wanted) do list[assert(SkillType[name], name)] = value or nil end
	c.set(c.skill, "skillTypes", list)
	c.set(c.skill.skillCfg, "skillTypes", list)
	for _, cfg in ipairs({ "weapon1Cfg", "weapon2Cfg" }) do
		if c.skill[cfg] then c.set(c.skill[cfg], "skillTypes", list) end
	end
end
-- Rows of one name with every kind of mask and tag that the copies change
local function rows(c, name, kind, flags, keywords)
	global(c, name, kind, 13, "Tree:1", flags, keywords)
	mod(c, name, kind, 17.5, "Item:2:Some, Ring", flags, keywords, COMBAT)
	mod(c, name, kind, -9, "Strength", flags, keywords)
	mod(c, name, kind, 3, "Tree:3", flags, keywords, STRENGTH, COMBAT)
	mod(c, name, kind, 7, "Skill:4", flags, keywords, LIMITED)
	mod(c, name, kind, 31, "Tree:5")
	mod(c, name, kind, 11, "Tree:6", F.Projectile, 0, ATTACK)
	c.actor.modDB.multipliers.ShadowCharge = 6
end
local function weapon(c, hand, kind)
	local data = copyTable(c.actor["weaponData" .. hand] or {}, true)
	data.type = kind
	for i, name in ipairs({ "Physical", "Lightning", "Cold", "Fire" }) do data[name .. "Min"], data[name .. "Max"] = 3 * i + hand + 0.5, 11 * i + hand end
	c.set(c.actor, "weaponData" .. hand, data)
	return data
end
local function held(c)
	local items = copyTable(c.actor.itemList, true)
	items["Weapon 1"] = items["Weapon 1"] or { name = "Shadow", type = "Wand", rarity = "RARE", weaponData = { {} },
		FindModifierSubstring = function() return false end }
	if not items["Weapon 1"].weaponData then
		items["Weapon 1"] = setmetatable({ weaponData = { {} } }, { __index = items["Weapon 1"] })
	end
	c.set(c.actor, "itemList", items)
end

case("show average", function(c) c.data.showAverage = true end)
case("disabled", function(c) c.set(c.flags, "disable", true) end)
case("armour break", function(c)
	mod(c, "ArmourBreakPerHit", "BASE", 100, "Tree:1")
	mod(c, "ArmourBreakPerHit", "INC", 33, "Tree:1", 0, 0, COMBAT)
	mod(c, "ArmourBreakPerHit", "MORE", 7, "Tree:1")
end)
-- The first query behind the condition reads it.
local function dataIf(c, var) mod(c, "SkillData", "LIST", { key = "duration", value = 9.5 }, "Skill:1", 0, 0, { type = "Condition", var = var }) end
case("triggered", function(c)
	c.data.triggered = true
	dataIf(c, "SkillIsTriggered")
end)
case("not triggered", function(c) c.data.triggered = false end)
case("focused", function(c)
	c.data.chanceToTriggerOnFocus = 20
	dataIf(c, "SkillIsFocused")
end)
case("skill data", function(c)
	c.data.shadowMax, c.data.cooldown = 5, 4
	for _, entry in ipairs({ { "shadowMax", 3, "MAX" }, { "cooldown", 9.5, "MAX" }, { "shadowNew", 2, "MAX" }, { "radius", 12 }, { "radius", 14 },
		{ "showAverage", false }, { "label", "Text" }, { "shadowText", true } }) do
		mod(c, "SkillData", "LIST", { key = entry[1], value = entry[2], merge = entry[3] }, "Skill:1", 0, 0, _ % 2 == 0 and COMBAT or nil)
	end
	mod(c, "SkillData", "LIST", { key = "shadowScaled", value = 2 }, "Skill:1", 0, 0, LIMITED)
	c.actor.modDB.multipliers.ShadowCharge = 6
end)
case("trigger cooldown read later", function(c)
	mod(c, "SkillData", "LIST", { key = "triggered", value = true }, "Skill:1")
end)
case("skill data without a table", function(c) mod(c, "SkillData", "LIST", 5, "Skill:1") end, { raises = "attempt to index" })
case("skill data reservation", function(c) mod(c, "SkillData", "LIST", { key = "ManaReservedBase", value = 3 }, "Skill:1") end,
	{ refuses = "SkillData without a packed value" })
case("skill data table", function(c) mod(c, "SkillData", "LIST", { key = "shadowTable", value = {} }, "Skill:1") end,
	{ refuses = "SkillData without a packed value" })
for _, name in ipairs({ "Body", "Mind", "Soul" }) do
	case("transfiguration of " .. name, function(c)
		flag(c, "TransfigurationOf" .. name)
		for i, stat in ipairs({ "Life", "Mana", "EnergyShield" }) do mod(c, stat, "INC", 17 * i, "Tree:1") end
	end)
	-- The sum has no cfg.
	case("transfiguration of " .. name .. " and modifiers of the skill", function(c)
		flag(c, "TransfigurationOf" .. name)
		for i, stat in ipairs({ "Life", "Mana", "EnergyShield" }) do
			mod(c, stat, "INC", 100 * i, "Tree:1")
			mod(c, stat, "INC", 300 * i, "Tree:2", F.Attack)
			mod(c, stat, "INC", 700 * i, "Tree:3", F.Spell)
			mod(c, stat, "INC", 900 * i, "Tree:4", 0, 0, { type = "SkillName", skillName = c.skill.skillCfg.skillName })
		end
	end)
end
case("nightblade", function(c)
	global(c, "Elusive", "FLAG", true, "Tree:1")
	flag(c, "SupportedByNightblade")
	mod(c, "NightbladeElusiveCritMultiplier", "BASE", 33, "Tree:1")
	c.output.ElusiveEffectMod = 137.5
end)
case("nightblade without effect", function(c)
	global(c, "Elusive", "FLAG", true, "Tree:1")
	flag(c, "SupportedByNightblade")
	c.output.ElusiveEffectMod = nil
end, { raises = "arithmetic on field 'ElusiveEffectMod'" })
case("flasks and limits", function(c)
	local from = c.env.itemModDB.multipliers
	for i, name in ipairs({ "LifeFlaskRecovery", "LifeFlask1MaxCharges", "LifeFlask2MaxCharges", "ManaFlask1MaxCharges", "ManaFlask2MaxCharges" }) do
		c.set(from, name, 7 * i + 0.5)
	end
	mod(c, "ActiveTrapLimit", "BASE", 5, "Tree:1", 0, 0, COMBAT)
	mod(c, "ActiveMineLimit", "BASE", 6, "Tree:1")
end)
case("energy blade", function(c) c.actor.modDB.conditions.AffectedByEnergyBlade = true end, { refuses = "Energy Blade" })
case("battlemage", function(c)
	held(c)
	weapon(c, 1, "Wand")
	flag(c, "Battlemage")
end)
case("battlemage part", function(c)
	held(c)
	weapon(c, 1, "Wand")
	flag(c, "Battlemage")
	mod(c, "MainHandWeaponDamageAppliesToSpells", "MAX", 65, "Tree:1")
	mod(c, "MainHandWeaponDamageAppliesToSpells", "MAX", 40, "Tree:2")
end)
case("spellblade", function(c)
	held(c)
	weapon(c, 1, "One Hand Sword")
	c.set(c.actor, "weaponData2", {})
	mod(c, "OneHandWeaponDamageAppliesToSpells", "MAX", 130, "Tree:1")
end)
case("spellblade with two weapons", function(c)
	held(c)
	weapon(c, 1, "One Hand Sword")
	weapon(c, 2, "One Hand Sword")
	mod(c, "OneHandWeaponDamageAppliesToSpells", "MAX", 130, "Tree:1")
end)
case("spellblade with a bow", function(c)
	held(c)
	weapon(c, 1, "Bow")
	mod(c, "OneHandWeaponDamageAppliesToSpells", "MAX", 130, "Tree:1")
end)
case("spellblade with an unknown weapon", function(c)
	held(c)
	weapon(c, 1, "Shadow")
	mod(c, "OneHandWeaponDamageAppliesToSpells", "MAX", 130, "Tree:1")
end, { raises = "attempt to index local 'weapon1info'" })
case("damage of the parent", function(c)
	c.set(c.actor, "parent", c.env.player)
	c.actor.modDB:NewMod("GainMainHandDmgFromParent", "FLAG", true, "Tree:1")
end, { refuses = "main hand damage from the parent" })
local colours = { "SkillDamageIncreasedPerRedSupport", "SkillSpeedIncreasedPerGreenSupport", "SkillCritChanceIncreasedPerBlueSupport" }
local function supports(c)
	local list = {}
	for i, colour in ipairs({ 1, 2, 2, 3, 3, 3, 4 }) do list[i] = { gemData = { grantedEffect = { color = colour } } } end
	c.set(c.skill, "supportList", list)
end
for i = 1, 3 do
	case(colours[i], function(c)
		supports(c)
		global(c, colours[i], "FLAG", 3.5, "Tree:" .. i, 0, 0, COMBAT)
		global(c, colours[i], "FLAG", 9, "Tree:9")
	end)
end
case("gem colours without gem", function(c)
	c.set(c.skill, "supportList", { {} })
	global(c, colours[1], "FLAG", 3.5, "Tree:1")
end, { raises = "field 'gemData'" })
case("gem colour of the skill only", function(c)
	supports(c)
	mod(c, colours[1], "FLAG", 3, "Tree:1")
end, { raises = "attempt to index a nil value" })

local function minion(c, name, kind, value, ...)
	mod(c, "MinionModifier", "LIST", { mod = modLib.createMod(name, kind, value, ...) }, "Tree:1")
end
local function minions(c)
	for _, name in ipairs({ "Damage", "Speed", "Life" }) do
		minion(c, name, "INC", 12.5, "Tree:1")
		minion(c, name, "INC", 10, "Tree:2", F.Attack, K.Warcry, COMBAT)
		minion(c, name, "INC", 8, "Tree:3", F.Cast, 0, { type = "Multiplier", var = "ShadowCharge", actor = "parent", limit = 20, limitTotal = true })
		minion(c, name, "INC", 6, "Tree:4", 0, 0, LIMITED)
		minion(c, name, "MORE", 5, "Tree:5")
	end
	mod(c, "MinionModifier", "LIST", { mod = modLib.createMod("Damage", "INC", 4, "Tree:6") }, "Tree:6", 0, 0, LIMITED)
	mod(c, "MinionModifier", "LIST", { mod = modLib.createMod("Damage", "INC", 21, "Tree:7") }, "Tree:7", 0, 0,
		{ type = "SkillType", skillType = SkillType.CreatesCompanion })
	mod(c, "MinionModifier", "LIST", { mod = modLib.createMod("Damage", "INC", 22, "Tree:8", F.Attack, 0, COMBAT) }, "Tree:8", 0, 0,
		{ type = "SkillType", skillTypeList = { SkillType.Minion, SkillType.CreatesCompanion } })
	c.actor.modDB.multipliers.ShadowCharge = 6
end
for name, improved in pairs({ MinionDamageAppliesToPlayer = "ImprovedMinionDamageAppliesToPlayer", CompanionDamageAppliesToPlayer = "Companion",
	MinionAttackSpeedAppliesToPlayer = "ImprovedMinionAttackSpeedAppliesToPlayer" }) do
	case(name, function(c)
		minions(c)
		flag(c, name)
	end)
	case(name .. " improved", function(c)
		minions(c)
		flag(c, name)
		mod(c, improved, "MAX", 45, "Tree:1")
		mod(c, improved, "MAX", 85, "Tree:1")
	end)
end
-- Only a modifier of minions gets a condition of its parent as its own.
local PARENT = { type = "ActorCondition", actor = "parent", var = "Combat" }
-- Active for a player, who has no parent
local NO_PARENT = { type = "ActorCondition", actor = "parent", var = "Combat", neg = true }
for _, name in ipairs({ "MinionDamageAppliesToPlayer", "MinionAttackSpeedAppliesToPlayer", "SpellDamageAppliesToAttacks", "CastSpeedAppliesToAttacks",
	"CastSpeedAppliesToProjectileSpeed" }) do
	case(name .. " with a condition of the parent", function(c)
		flag(c, name)
		for _, to in ipairs({ "Damage", "Speed" }) do
			mod(c, "MinionModifier", "LIST", { mod = modLib.createMod(to, "INC", 13, "Tree:1", F.Attack, 0, PARENT) }, "Tree:1")
			mod(c, to, "INC", 17, "Tree:2", F.Spell, 0, PARENT)
			mod(c, to, "INC", 19, "Tree:3", F.Cast, 0, PARENT)
			mod(c, to, "INC", 23, "Tree:4", F.Spell, 0, NO_PARENT)
			mod(c, to, "INC", 29, "Tree:5", F.Cast, 0, NO_PARENT)
		end
	end)
end
case("minion damage for a cfg", function(c)
	minions(c)
	mod(c, "MinionDamageAppliesToPlayer", "FLAG", true, "Tree:1", c.skill.skillCfg.flags)
end)
case("minion modifier without masks", function(c)
	flag(c, "MinionDamageAppliesToPlayer")
	mod(c, "MinionModifier", "LIST", { mod = { name = "Damage", type = "INC", value = 3, source = "Tree:1" } }, "Tree:1")
end, { refuses = "modifier the packer cannot represent" })
case("minion modifier without a modifier", function(c)
	flag(c, "MinionDamageAppliesToPlayer")
	mod(c, "MinionModifier", "LIST", { value = 3 }, "Tree:1")
end, { raises = "field 'mod'" })

-- { flag, name, types, flags, keywords, improving modifier }
for _, entry in ipairs({
	{ "SpellDamageAppliesToAttacks", "Damage", "INC", F.Spell, 0, "ImprovedSpellDamageAppliesToAttacks" },
	{ "ThornsDamageApplyToAttackDamage", "Damage", "INC", F.Thorns, 0 },
	{ "CastSpeedAppliesToAttacks", "Speed", "INC", F.Cast, 0, "ImprovedCastSpeedAppliesToAttacks" },
	{ "CastSpeedAppliesToProjectileSpeed", "Speed", "INC", F.Cast, 0, "ImprovedCastSpeedAppliesToProjectileSpeed" },
	{ "ProjectileSpeedAppliesToBowDamage", "ProjectileSpeed", "INC", F.Bow, 0 },
	{ "WarcryDamageAppliesToSkill", "Damage", "BOTH", 0, K.Warcry },
	{ "PinBuildupInsteadOfHeavyStunBuildup", "EnemyHeavyStunBuildup", "BOTH", 0, 0 },
	{ "FreezeBuildupInsteadOfStunBuildup", "EnemyHeavyStunBuildup", "BOTH", 0, 0 },
	{ "ProjectileSpeedAppliesToProjectileDamage", "ProjectileSpeed", "INC", 0, K.Warcry },
	{ "ClawDamageAppliesToUnarmed", "Damage", "INC", F.Claw, 0 },
	{ "ClawAttackSpeedAppliesToUnarmed", "Speed", "INC", bit.bor(F.Claw, F.Attack), 0 },
	{ "ClawCritChanceAppliesToUnarmed", "CritChance", "INC", F.Claw, 0 },
	{ "LightRadiusAppliesToAccuracy", "LightRadius", "INC", 0, 0 },
	{ "LightRadiusAppliesToDamage", "LightRadius", "INC", 0, 0 },
	{ "CastSpeedAppliesToTrapThrowingSpeed", "Speed", "INC", F.Cast, 0 },
}) do
	local function plant(c)
		for _, kind in ipairs(entry[3] == "BOTH" and { "INC", "MORE" } or { entry[3] }) do rows(c, entry[2], kind, entry[4], entry[5]) end
		-- The masks of the queries
		if entry[4] ~= 0 then mod(c, entry[2], "INC", 2, "Tree:7", OR64(entry[4], F.Hit)) end
		if entry[1]:find("^Claw") then
			mod(c, entry[2], "INC", 5, "Tree:8", F.Claw)
			mod(c, entry[2], "INC", 6, "Tree:9", OR64(entry[4], F.Hit), K.Hit)
		end
	end
	case(entry[1], function(c)
		flag(c, entry[1])
		plant(c)
	end)
	if entry[6] then
		case(entry[1] .. " improved", function(c)
			flag(c, entry[1])
			plant(c)
			mod(c, entry[6], "MAX", 45, "Tree:1")
			mod(c, entry[6], "MAX", 65, "Tree:1", 0, 0, COMBAT)
		end)
	end
end
-- A percentage of each row for the area, and all of it for the magnitude of Ignite
for name, own in pairs({ area = { 50 }, ["area and ignite"] = { 37, true }, ignite = { nil, true }, ["area twice"] = { 25, false, 25 }, ["no area"] = { 0 } }) do
	case("light radius: " .. name, function(c)
		if own[1] then mod(c, "LightRadiusAppliesToAreaOfEffect", "BASE", own[1], "Tree:1") end
		if own[3] then mod(c, "LightRadiusAppliesToAreaOfEffect", "BASE", own[3], "Tree:2") end
		if own[2] then flag(c, "LightRadiusAppliesToIgniteMagnitude") end
		rows(c, "LightRadius", "INC", 0, 0)
		mod(c, "LightRadius", "INC", 7, "Tree:8", 0, K.Hit)
		mod(c, "LightRadius", "INC", -9, "Tree:9", F.Hit)
	end)
end
-- A copy that a later query reads
case("cast speed twice", function(c)
	flag(c, "CastSpeedAppliesToAttacks", "CastSpeedAppliesToProjectileSpeed", "ProjectileSpeedAppliesToBowDamage",
		"ProjectileSpeedAppliesToProjectileDamage", "SpellDamageAppliesToAttacks", "CastSpeedAppliesToTrapThrowingSpeed")
	rows(c, "Speed", "INC", F.Cast, 0)
	rows(c, "Damage", "INC", F.Spell, 0)
	c.data.arrowSpeedAppliesToAreaOfEffect = true
end)
case("arrow speed", function(c)
	c.data.arrowSpeedAppliesToAreaOfEffect = true
	rows(c, "ProjectileSpeed", "INC", F.Bow, 0)
end)
-- Tabulate passes over it.
case("copy without masks", function(c)
	flag(c, "LightRadiusAppliesToDamage")
	c.mods:AddMod({ name = "LightRadius", type = "INC", value = 3, source = "Tree:1" })
end)
for name, more in pairs({ ClawCritChanceAppliesToMinions = "CritChance", ClawCritMultiplierAppliesToMinions = "CritMultiplier" }) do
	case(name, function(c)
		flag(c, name)
		mod(c, more, more == "CritChance" and "INC" or "BASE", 5, "Tree:1", F.Claw)
		c.set(c.env, "minion", c.env.minion or { modDB = new("ModDB"):ModDB() })
	end, { refuses = "claw modifiers for minions" })
	case(name .. " without rows", function(c)
		flag(c, name)
		mod(c, more, more == "CritChance" and "INC" or "BASE", 5, "Tree:1")
	end)
end
for name, stat in pairs({ CritChanceIncreasedByUncappedLightningRes = "LightningResistTotal", CritChanceIncreasedByLightningRes = "LightningResist",
	CritChanceIncreasedByOvercappedLightningRes = "LightningResistOverCap", CritChanceIncreasedBySpellSuppressChance = "SpellSuppressionChance" }) do
	case(name, function(c)
		global(c, name, "FLAG", true, "Tree:1")
		global(c, name, "FLAG", true, "Tree:2")
		c.output[stat] = 71.5
	end)
	case(name .. " of the skill", function(c) flag(c, name) end)
end

local function barrage(c)
	types(c, { Barrageable = true })
	flag(c, "SequentialProjectiles")
	mod(c, "ProjectileCount", "BASE", 3, "Tree:1")
	mod(c, "ProjectileCount", "MORE", 50, "Tree:1")
	mod(c, "TwoAdditionalProjectilesChance", "BASE", 30, "Tree:1")
	mod(c, "SurpassingProjectileChance", "BASE", 45, "Tree:1")
end
case("barrage", barrage)
case("barrage penalty", function(c)
	barrage(c)
	mod(c, "BarrageAttackTimePenalty", "BASE", 35, "Tree:1")
	-- ReplaceMod finds its own row, also in the parent.
	mod(c, "SkillAttackTime", "MORE", 1, c.skill.activeEffect.grantedEffect.name .. ": 35% attack time per add. projectile")
end)
case("barrage fraction", function(c)
	barrage(c)
	mod(c, "BarrageAttackTimePenalty", "BASE", 35.5, "Tree:1")
end, { refuses = "%d of a fraction" })
case("barrage without a name", function(c)
	barrage(c)
	mod(c, "BarrageAttackTimePenalty", "BASE", 35, "Tree:1")
	c.set(c.skill.activeEffect.grantedEffect, "name", nil)
end, { raises = "attempt to concatenate" })
case("barrage repeats", function(c)
	barrage(c)
	mod(c, "BarrageRepeats", "BASE", 2, "Tree:1")
	mod(c, "BarrageRepeatDamage", "MORE", -35, "Tree:1")
	mod(c, "BarrageRepeatDamage", "INC", 5, "Tree:1")
end)
case("barrage of one", function(c)
	types(c, { Barrageable = true })
	flag(c, "SequentialProjectiles")
end)
for _, name in ipairs({ "OneShotProj", "NoAdditionalProjectiles", "TriggeredBySnipe" }) do
	case("barrage with " .. name, function(c)
		barrage(c)
		flag(c, name)
	end)
end

local repeated = { Spell = true, Instant = false, Channel = false, Triggered = false, Retaliation = false, NonRepeatable = false }
local function repeats(c, count, repeatMode)
	types(c, repeated)
	mod(c, "RepeatCount", "BASE", count - 1, "Tree:1")
	c.set(c.env.configInput, "repeatMode", repeatMode)
end
for _, repeatMode in ipairs({ "NONE", "AVERAGE", "FINAL" }) do
	for count = 2, 5 do
		case(("repeats %s %d"):format(repeatMode, count), function(c)
			repeats(c, count, repeatMode)
			for i, entry in ipairs({ { "RepeatAreaOfEffect", "INC" }, { "RepeatFinalAreaOfEffect", "INC" }, { "RepeatPerRepeatAreaOfEffect", "INC" },
				{ "RepeatFinalDoubleDamageChance", "BASE" }, { "RepeatFinalDamage", "MORE" }, { "RepeatPerRepeatDamage", "MORE" },
				{ "RepeatOneDamage", "MORE" }, { "RepeatTwoDamage", "MORE" }, { "RepeatThreeDamage", "MORE" } }) do
				if not (count == 3 and entry[1] == "RepeatFinalDamage") then
					mod(c, entry[1], entry[2], 11 * i, "Tree:1", c.skill.skillCfg.flags, 0, COMBAT)
					mod(c, entry[1], entry[2], 3.5 * i, "Tree:2")
				end
			end
			if count > 3 then flag(c, "FinalRepeatSumsDamage") end
			if count == 4 then c.set(c.flags, "trap", true) end
			if count == 5 then
				c.set(c.flags, "mine", true)
				flag(c, "OnlyFinalRepeat")
			end
		end)
	end
end
case("no repeats", function(c)
	repeats(c, 3, "AVERAGE")
	flag(c, "CannotRepeat")
end)
for name in pairs(repeated) do
	if name ~= "Spell" then
		case("no repeats for " .. name, function(c)
			repeats(c, 3, "AVERAGE")
			types(c, { [name] = true })
		end)
	end
end
case("no repeats for another type", function(c)
	repeats(c, 3, "AVERAGE")
	types(c, { Spell = false, Attack = false })
end)

for key, kind in pairsSortByKey({ gainPercentBaseWandDamageToSpells = "Wand", gainPercentBaseDaggerDamageToSpells = "Dagger" }) do
	for i, hands in ipairs({ { true, true }, { true, false }, { false, true }, { false, false } }) do
		case(("%s %d"):format(key, i), function(c)
			c.data[key] = 150
			for hand = 1, 2 do weapon(c, hand, hands[hand] and kind or "One Hand Sword") end
		end)
	end
end

local function crossbow(c, gem)
	types(c, { CrossbowSkill = true, Grenade = false, CrossbowAmmoSkill = false })
	weapon(c, 1, "Crossbow").ReloadTime = 0.85
	mod(c, "ReloadSpeed", "INC", 25, "Tree:1")
	mod(c, "Speed", "MORE", 10, "Tree:1", 0, 0, COMBAT)
	mod(c, "CrossbowBoltCount", "BASE", 2, "Tree:1")
	c.set(c.skill.skillCfg, "skillGem", gem)
	for _, name in ipairs({ "weapon1Cfg", "weapon2Cfg" }) do
		if c.skill[name] then c.set(c.skill[name], "skillGem", gem) end
	end
end
local function ammo(c, gem, cost)
	local base = new("ModList"):ModList()
	base.actor = c.actor
	base:NewMod("CrossbowBoltCount", "BASE", 6, "Skill:Ammo")
	base:NewMod("ReloadSpeed", "MORE", 12, "Skill:Ammo", 0, 0, COMBAT)
	base:NewMod("Damage", "MORE", 12, "Skill:Ammo")
	base:NewMod("ReloadSpeed", "INC", 45, "Tree:1")
	return { skillTypes = { [SkillType.CrossbowAmmoSkill] = true }, skillCfg = { skillGem = gem }, baseSkillModList = base, skillFlags = {},
		skillData = {}, activeEffect = { statSet = { skillFlags = {} }, grantedEffect = {}, grantedEffectLevel = { cost = cost or { Mana = 7 } } } }
end
local function crossbowWithAmmo(c, cost)
	local gem = { tags = {}, name = "Shadow", grantedEffect = {} }
	crossbow(c, gem)
	local list = { ammo(c, {}), ammo(c, gem, cost), ammo(c, gem) }
	for _, skill in ipairs(c.actor.activeSkillList) do list[#list + 1] = skill end
	c.set(c.actor, "activeSkillList", list)
	c.set(c.skill.activeEffect.grantedEffectLevel, "cost", c.skill.activeEffect.grantedEffectLevel.cost)
end
case("crossbow", function(c) crossbowWithAmmo(c) end)
case("crossbow whose ammo has no cost of its own", function(c)
	crossbowWithAmmo(c)
	c.actor.activeSkillList[2].activeEffect.grantedEffectLevel.cost = nil
end)
case("crossbow with a database of its ammo", function(c)
	crossbowWithAmmo(c)
	c.actor.activeSkillList[2].baseSkillModList = new("ModDB"):ModDB()
end, { refuses = "baseSkillModList is not a ModList" })
case("crossbow without ammo", function(c)
	crossbow(c, { tags = {}, name = "Shadow", grantedEffect = {} })
	mod(c, "CrossbowBoltCount", "BASE", -9, "Tree:2")
	c.actor.weaponData1.ReloadTime = nil
end)
case("crossbow without ammo and with more bolts", function(c)
	crossbow(c, { tags = {}, name = "Shadow", grantedEffect = {} })
	mod(c, "CrossbowBoltCount", "BASE", 3, "Tree:2")
end, { late = { "mod CrossbowBoltCount" } })
case("grenade", function(c)
	types(c, { Grenade = true, CrossbowSkill = true })
	mod(c, "GrenadeActivateTwice", "BASE", 60, "Tree:1")
end)
case("grenade over the cap", function(c)
	types(c, { Grenade = true })
	mod(c, "GrenadeActivateTwice", "BASE", 160, "Tree:1")
end)
case("double hits", function(c)
	c.set(c.flags, "bothWeaponAttack", true)
	c.data.doubleHitsWhenDualWielding = true
end)

local function seals(c, ...)
	c.set(c.env.player, "mainSkill", c.skill)
	c.set(c.skill.activeEffect.grantedEffect, "castTime", 0.85)
	flag(c, "HasSeals")
	for _, name in ipairs({ ... }) do mod(c, name, "FLAG", true, "Skill:FireballPlayer") end
	mod(c, "SealGainFrequency", "BASE", 230, "Tree:1")
	mod(c, "SealGainFrequency", "INC", 35, "Tree:1")
	mod(c, "SealCount", "BASE", 3, "Tree:1")
	mod(c, "SealRepeatPenalty", "MORE", -37, "Tree:1")
	mod(c, "Speed", "INC", 21, "Tree:1")
end
case("seals", seals)
case("damage seals", function(c) seals(c, "DamageSeal") end)
case("damage seals at most", function(c)
	seals(c, "DamageSeal", "UseMaxUnleash")
	mod(c, "MaxSealCrit", "INC", 45, "Tree:1", F.Spell)
	mod(c, "MaxSealCrit", "INC", 40, "Tree:2", 0, 0, COMBAT)
end)
case("damage seals with a hit time", function(c)
	seals(c, "DamageSeal", "UseMaxUnleash")
	c.data.hitTimeOverride = 1
end)
case("one damage seal at once", function(c)
	seals(c, "DamageSeal", "UseMaxUnleash")
	mod(c, "SealGainFrequency", "BASE", -225, "Tree:2")
	mod(c, "SealCount", "BASE", -2, "Tree:2")
end)
case("one area seal at once", function(c)
	seals(c, "AreaSeal", "UseMaxUnleash")
	mod(c, "SealGainFrequency", "BASE", -225, "Tree:2")
	mod(c, "SealCount", "BASE", -2, "Tree:2")
end)
case("area seals", function(c) seals(c, "AreaSeal") end)
case("area seals at most", function(c) seals(c, "AreaSeal", "UseMaxUnleash") end)
case("both seals", function(c) seals(c, "AreaSeal", "DamageSeal") end)
case("seals of an unknown skill", function(c)
	seals(c)
	mod(c, "DamageSeal", "FLAG", true, "Skill:ShadowSkill")
	mod(c, "DamageSeal", "FLAG", true, "Skill:FireballPlayer")
end)
case("seals without a source", function(c)
	seals(c)
	mod(c, "DamageSeal", "FLAG", true)
end, { raises = "attempt to index" })
case("seals without repeats", function(c)
	seals(c, "DamageSeal")
	flag(c, "NoRepeatBonuses")
end)
case("seals of another skill", function(c)
	seals(c, "DamageSeal")
	c.set(c.env.player, "mainSkill", setmetatable({}, { __index = c.skill }))
end, { refuses = "seals of a skill that is not the main one" })
case("seals without a cast time", function(c)
	seals(c, "DamageSeal")
	c.set(c.skill.activeEffect.grantedEffect, "castTime", nil)
end, { raises = "arithmetic on a nil value" })

for _, physMode in ipairs({ "AVERAGE", "FIRE", "COLD", "LIGHTNING", "OTHER", false }) do
	case("random damage " .. tostring(physMode), function(c)
		c.set(c.env.configInput, "physMode", physMode or nil)
		for i, name in ipairs({ "PhysicalDamageGainAsRandom", "PhysicalDamageConvertToRandom", "PhysicalDamageGainAsColdOrLightning", "DamageGainAsRandom" }) do
			mod(c, name, "BASE", 7 * i, "Tree:1", c.skill.skillCfg.flags, 0, COMBAT)
			mod(c, name, "BASE", 5 * i, "Tree:2", 0, 0, LIMITED)
		end
	end)
end

local function momentum(c, most, stacks)
	flag(c, "SupportedByMomentum")
	mod(c, "MomentumStacksMax", "BASE", most, "Tree:1")
	mod(c, "MomentumStacksExtra", "BASE", 3, "Tree:1")
	if stacks then global(c, "Multiplier:MomentumStacks", "BASE", stacks, "Config") end
	for _, name in ipairs({ "ProjectileCount", "ProjectileSpeed", "AreaOfEffect", "CooldownRecovery" }) do
		mod(c, name, "BASE", 7, "Tree:2", 0, 0, { type = "Multiplier", var = "MomentumStacks" })
		mod(c, name, "INC", 7, "Tree:2", 0, 0, { type = "Multiplier", var = "MomentumStacks" })
	end
end
case("momentum", function(c) momentum(c, 10) end)
case("momentum at the cap", function(c) momentum(c, 2) end)
case("momentum above the cap", function(c) momentum(c, 10, 12) end)
case("momentum below the cap", function(c) momentum(c, 10, 8) end)
case("momentum without stacks", function(c) momentum(c, 0, 8) end)
case("no momentum", function(c) momentum(c, 0) end)

case("initialFunc", function(c) c.set(c.skill.activeEffect.grantedEffect, "initialFunc", function() end) end, { refuses = "initialFunc" })
case("preSkillTypeFunc", function(c) c.set(c.skill.activeEffect.grantedEffect, "preSkillTypeFunc", function() end) end,
	{ refuses = "preSkillTypeFunc" })
case("copy of a modifier with a table", function(c)
	flag(c, "ProjectileSpeedAppliesToProjectileDamage")
	mod(c, "ProjectileSpeed", "INC", { value = 3 }, "Tree:1")
end, { refuses = "new modifier with a table value" })
-- Lua takes the text for a number.
case("number as text", function(c)
	flag(c, "SupportedByNightblade")
	global(c, "Elusive", "FLAG", true, "Tree:1")
	c.output.ElusiveEffectMod = "137.5"
end, { refuses = "arithmetic on a value that is not a number" })
case("breakdown", function(c)
	c.set(c.actor, "breakdown", {})
end, { refuses = "breakdown" })
---------------------------------------------------------------------------
-- Section O-b. The state is compared after the part, a position in SECTIONS of shadow_offence.lua. The
-- last part is that of the functions of the head.

local function part(number)
	return function(name, change, more)
		more = more or {}
		more.part = number
		case(name, change, more)
	end
end
local use, main, speed, exert, passes, combine, heads = part(2), part(3), part(4), part(5), part(6), part(7), part(8)
-- Modifiers of every value that a branch reads, each with its own numbers and with the masks and the
-- condition of the skill. A query of another name, type or cfg gives another result.
local function values(c, names, store)
	store = store or c.mods
	for i, name in ipairs(names) do
		local flags, keywords = c.skill.skillCfg.flags, c.skill.skillCfg.keywordFlags or 0
		store:NewMod(name, "BASE", (i * 7) % 23 + 1.3, "Tree:1", flags, 0, COMBAT)
		store:NewMod(name, "BASE", (i * 3) % 11 + 0.25, "Tree:2")
		store:NewMod(name, "INC", (i * 11) % 37 + 3, "Tree:3", flags, keywords, COMBAT)
		store:NewMod(name, "MORE", (i * 5) % 19 - 6, "Tree:4", flags)
		for hand, var in ipairs({ "MainHandAttack", "OffHandAttack" }) do
			store:NewMod(name, "BASE", hand * 1.5 + i % 4, "Tree:6", 0, 0, { type = "Condition", var = var })
			store:NewMod(name, "INC", hand * 7 + i % 4, "Tree:6", 0, 0, { type = "Condition", var = var })
		end
		-- Only a query with a cfg passes over it.
		store:NewMod(name, "BASE", 1000, "Tree:5", 0, 0, { type = "SkillType", skillType = 9999 })
	end
end
-- A flag that needs the cfg of the skill
local function own(c, ...)
	for _, name in ipairs({ ... }) do mod(c, name, "FLAG", true, "Tree:1", c.skill.skillCfg.flags, 0, { type = "SkillName", skillName = c.skill.skillCfg.skillName }) end
end
local function flags(c, wanted) for name, value in pairs(wanted) do c.set(c.flags, name, value or nil) end end

local function minionSkill(c, limit)
	flags(c, { minion = true })
	c.set(c.skill, "minion", { type = "Shadow", minionData = { limit = limit } })
	values(c, { "ActiveShadowLimit", "ActiveMinionLimit" })
end
use("minion limit", function(c)
	minionSkill(c, "ActiveShadowLimit")
	values(c, { "MinionPerCastCount" })
end)
use("minion limit fixed", function(c)
	minionSkill(c, "ActiveShadowLimit")
	c.env.modDB:NewMod("ActiveShadowLimit", "OVERRIDE", 7.5, "Config")
end)
use("minions without a limit", function(c)
	minionSkill(c)
	mod(c, "MinionPerCastCount", "BASE", 0.5, "Tree:1")
end)
use("flag of minions without a minion", function(c)
	flags(c, { minion = true })
	c.set(c.skill, "minion", nil)
end)
for _, permanent in ipairs({ true, false }) do
	use("minion duration " .. tostring(permanent), function(c)
		minionSkill(c)
		c.data.duration = 6
		if permanent then own(c, "ShadowPermanentDuration") else mod(c, "ShadowPermanentDuration", "FLAG", true, "Tree:1", 0, 0, { type = "SkillType", skillType = 9999 }) end
	end)
end

local CHAINS = { "ChainCountMax", "BeamChainCountMax", "ChainChance", "TerrainChainChance", "ProjectileCount", "TwoAdditionalProjectilesChance",
	"SurpassingProjectileChance", "ChainCount" }
for _, projectile in ipairs({ true, false }) do
	for _, name in ipairs({ "CannotChain", "NoAdditionalChains", "AdditionalProjectilesAddChainsInstead", "ShadowFlag" }) do
		use(("chains %s %s"):format(name, tostring(projectile)), function(c)
			flags(c, { chaining = true, projectile = projectile })
			values(c, CHAINS)
			own(c, name)
		end, { late = { "TerrainChain", "ChainMax" } })
	end
end
use("chains from many projectiles", function(c)
	flags(c, { chaining = true, projectile = true })
	own(c, "AdditionalProjectilesAddChainsInstead")
	mod(c, "ProjectileCount", "BASE", 5000, "Tree:1")
end, { late = { "ChainMax" } })
use("terrain chains at the cap", function(c)
	flags(c, { chaining = true })
	mod(c, "TerrainChainChance", "BASE", 230, "Tree:1")
	mod(c, "ChainCount", "BASE", 90, "Tree:1")
end)

local PROJECTILES = { "ProjectileCount", "TwoAdditionalProjectilesChance", "SurpassingProjectileChance", "BounceCount", "SplitCount", "ChainCountMax",
	"ForkCountMax", "ForkedCount", "PierceCount", "PierceChance", "PiercedCount", "ProjectileSpeed" }
local function projectile(c, ...)
	flags(c, { projectile = true })
	values(c, PROJECTILES)
	values(c, { "SelfSplitCount" }, c.actor.enemy.modDB)
	own(c, ...)
end
for _, name in ipairs({ "ShadowFlag", "NoAdditionalProjectiles", "AdditionalProjectilesAddBouncesInstead", "CannotSplit",
	"AdditionalProjectilesAddSplitsInstead", "AdditionalChainsAddSplitsInstead", "CannotFork", "ForkOnce", "CannotPierce", "PierceAllTargets" }) do
	use("projectiles " .. name, function(c) projectile(c, name) end)
end
-- Lua asks for these without a cfg, so that the row for the skill does not count.
use("ramps of the skill", function(c) projectile(c, "PointBlank", "FarShot") end)
use("ramps", function(c)
	projectile(c)
	flag(c, "PointBlank", "FarShot")
end)
use("fork twice", function(c) projectile(c, "ForkOnce", "ForkTwice") end)
use("forks used up", function(c)
	flags(c, { projectile = true })
	own(c, "ForkOnce", "ForkTwice")
	mod(c, "ForkCountMax", "BASE", 5, "Tree:1")
	mod(c, "ForkedCount", "BASE", 1, "Tree:1")
end)
use("all splits", function(c) projectile(c, "AdditionalProjectilesAddSplitsInstead", "AdditionalChainsAddSplitsInstead") end, { late = { "SplitCount" } })
use("fixed projectiles", function(c)
	projectile(c, "NoAdditionalProjectiles")
	c.data.fixedProjectileCount, c.data.extraBaseProjectiles = true, 3
end)
use("projectiles that are not fixed", function(c)
	projectile(c, "NoAdditionalProjectiles")
	c.data.extraBaseProjectiles = 3
end)
use("fixed projectiles without extra", function(c)
	projectile(c, "NoAdditionalProjectiles")
	c.data.fixedProjectileCount, c.data.extraBaseProjectiles = true, nil
end, { raises = "arithmetic on" })
use("projectile number", function(c)
	projectile(c)
	types(c, { ProjectileNumber = true })
end)
use("enemy is always pierced", function(c)
	projectile(c)
	c.actor.enemy.modDB:NewMod("AlwaysPierceSelf", "FLAG", true, "Tree:1")
end)
use("no pierce", function(c)
	flags(c, { projectile = true })
	mod(c, "PierceCount", "BASE", -50, "Tree:1")
	mod(c, "TwoAdditionalProjectilesChance", "BASE", 180, "Tree:1")
end)

-- Weapon cfgs as CalcActiveSkill makes them
local function hands(c, one, two)
	for hand = 1, 2 do
		local name = ("weapon%dCfg"):format(hand)
		if not c.skill[name] then
			local cfg = copyTable(c.skill.skillCfg, true)
			cfg.skillCond = setmetatable({ [hand == 1 and "MainHandAttack" or "OffHandAttack"] = true }, { __index = c.skill.skillCfg.skillCond })
			cfg.flags = OR64(cfg.flags, F.Hit)
			c.set(c.skill, name, cfg)
		end
	end
	flags(c, { weapon1Attack = one, weapon2Attack = two })
end
local RANGES = { "MeleeWeaponRange", "MeleeWeaponRangeMetre", "UnarmedRange", "UnarmedRangeMetre", "AdditionalStrikeTarget", "AreaOfEffect", "AreaOfEffectRadius" }
for i, held in ipairs({ { true, false }, { false, true }, { true, true }, { false, false } }) do
	for _, ranged in ipairs({ true, false }) do
		use(("melee %d %s"):format(i, tostring(ranged)), function(c)
			hands(c, held[1], held[2])
			flags(c, { melee = true })
			types(c, { MeleeSingleTarget = i ~= 2 })
			values(c, RANGES)
			for hand = 1, 2 do
				weapon(c, hand, "One Hand Sword").range = ranged and 9 + 4 * hand or nil
				mod(c, "MeleeWeaponRange", "BASE", 40 * hand, "Tree:6", 0, 0, { type = "Condition", var = hand == 1 and "MainHandAttack" or "OffHandAttack" })
			end
			c.data.radiusIsWeaponRange = true
		end)
	end
end
use("weapon range of another skill", function(c)
	hands(c, true, true)
	flags(c, { melee = false, area = true })
	c.data.radiusIsWeaponRange = true
	c.set(c.actor, "weaponRange1", 13)
	c.set(c.actor, "weaponRange2", 17)
end)
use("no weapon range", function(c)
	hands(c, true, false)
	flags(c, { melee = false, area = true })
	c.data.radiusIsWeaponRange = true
	c.set(c.actor, "weaponRange1", nil)
end, { raises = "bad argument" })

local AREAS = { "AreaOfEffect", "AreaOfEffectPrimary", "AreaOfEffectSecondary", "AreaOfEffectTertiary", "AreaOfEffectRadius", "ProjectileSpeed" }
local function area(c)
	values(c, AREAS)
	c.data.radius, c.data.radiusExtra, c.data.radiusSecondary, c.data.radiusTertiary = 21, 3, 9, 33
end
use("areas", area)
use("area without extra", function(c)
	area(c)
	c.data.radiusExtra = nil
end)
use("area of molten strike", function(c)
	area(c)
	c.data.projectileSpeedAppliesToMSAreaOfEffect = true
end)
use("area of molten strike without the second radius", function(c)
	area(c)
	c.data.radiusSecondary = nil
	c.data.projectileSpeedAppliesToMSAreaOfEffect = true
end, { raises = "arithmetic on local 'deadzoneRadius'" })
use("area with a margin", function(c)
	area(c)
	c.data.radiusTertiaryBaseMargin = 30
end, { refuses = "radius with a random margin" })
use("area without a radius", function(c)
	flags(c, { area = true })
	values(c, AREAS)
	c.data.radius = nil
end)
use("small area", function(c)
	area(c)
	mod(c, "AreaOfEffect", "INC", -170, "Tree:1")
end)

local EFFECTS = { "AuraEffect", "SkillAuraEffectOnSelf", "Magnitude", "ReservationMultiplier", "SpiritReserved", "Reserved", "SpiritReservationEfficiency",
	"ReservationEfficiency", "CurseEffect", "CurseActivation", "CurseDelay", "CurseDelayBase", "MarkEffect", "PerfectTiming", "PerfectTimingBase",
	"MinionRevivalSpeed", "LinkEffect", "BuffEffect", "RemnantEffect", "LifeGainPerRemnant", "ManaGainPerRemnant", "BreachFlameChaosGain",
	"BreachFlameLifeLeech", "BreachFlameManaLeech", "IceCrystalLife", "IceCrystalLifeBase", "HazardRearmChance", "WarcryEffect" }
local EFFECT_TYPES = { Aura = true, HasReservation = true, ReservationBecomesCost = false, AppliesCurse = true, Mark = true, PerfectTiming = true,
	Link = true, GeneratesRemnants = true, IceCrystal = true }
local function effects(c, ...)
	types(c, EFFECT_TYPES)
	values(c, EFFECTS)
	own(c, ...)
end
use("effects", function(c)
	effects(c, "RevivingMinion", "CanCreateHazards")
	c.data.curseDelay = 0.7
end)
use("aura for others", function(c)
	effects(c)
	c.data.auraCannotAffectSelf = true
end)
use("reservation of a fraction", function(c)
	effects(c)
	mod(c, "ReservationMultiplier", "INC", 0.12345, "Tree:9")
end)
use("reservation as a cost", function(c)
	effects(c)
	types(c, { ReservationBecomesCost = true })
end)
for name, value in pairs({ ReservationMultiplier = -100, Reserved = -100, SpiritReservationEfficiency = -300 }) do
	use("no reservation from " .. name, function(c)
		effects(c)
		mod(c, name, name:find("Efficiency") and "INC" or "MORE", value, "Tree:9")
	end)
end
use("remnants of allies", function(c) effects(c, "RemnantsAffectAllies", "BreachFlameEffectDoubled") end)
use("doubled flames", function(c) effects(c, "BreachFlameEffectDoubled") end)
use("remnants without gains", function(c)
	types(c, { GeneratesRemnants = true })
	mod(c, "LifeGainPerRemnant", "BASE", -4, "Tree:1")
end)
use("revival of a companion", function(c)
	effects(c, "RevivingMinion")
	types(c, { CreatesCompanion = true })
end)
use("revival fixed", function(c)
	effects(c, "RevivingMinion")
	mod(c, "BaseReviveTime", "OVERRIDE", 3.7, "Tree:1", c.skill.skillCfg.flags)
end)

local TIMES = { "Duration", "PrimaryDuration", "DamagingAilmentDuration", "MineDuration", "SecondaryDuration", "TertiaryDuration",
	"SoulGainPreventionDuration", "TotemDuration", "CooldownRecovery", "CooldownRecoveryFromTemporalis", "CooldownChanceNotConsume",
	"WarcryEffect", "BuffEffect", "WarcryCastTime", "WarcrySpeed" }
local function times(c, cooldown)
	values(c, TIMES)
	c.data.cooldown = cooldown
	c.data.duration, c.data.durationSecondary, c.data.durationTertiary, c.data.auraDuration, c.data.reserveDuration = 4, 2.5, 7.1, 3.3, 8
	c.data.soulPreventionDuration = 5
	types(c, { Vaal = false })
end
local function slower(c)
	c.set(c.env, "mode_effective", true)
	for _, name in ipairs({ "debuff", "debuffSecondary", "debuffTertiary" }) do c.data[name] = true end
	c.actor.enemy.modDB:NewMod("BuffExpireFaster", "MORE", -40, "Tree:1", c.skill.skillCfg.flags)
	c.actor.enemy.modDB:NewMod("BuffExpireFaster", "INC", 13, "Tree:1")
end
use("durations", function(c) times(c, 30) end)
use("durations without cooldown", function(c)
	c.data.duration, c.data.durationSecondary = 4, 2.5
	c.data.cooldown = nil
end)
use("debuffs", function(c)
	times(c, 30)
	slower(c)
end)
use("debuffs at the cap", function(c)
	times(c, 30)
	slower(c)
	c.actor.enemy.modDB:NewMod("BuffExpireFaster", "MORE", -99, "Tree:2")
end)
use("debuffs without effects", function(c)
	times(c, 30)
	slower(c)
	c.set(c.env, "mode_effective", false)
end)
use("durations of mines", function(c)
	times(c, 30)
	c.data.mineDurationAppliesToSkill, c.data.skillEffectAppliesToSoulGainPrevention = true, true
end)
use("no duration", function(c)
	times(c, 30)
	for _, name in ipairs({ "Duration", "DamagingAilmentDuration", "SoulGainPreventionDuration" }) do mod(c, name, "MORE", -100, "Tree:9") end
end)
use("negative duration", function(c)
	times(c, 30)
	mod(c, "Duration", "INC", -900, "Tree:9")
end)
use("cooldown stops in the duration", function(c)
	times(c, 3)
	own(c, "NoCooldownRecoveryInDuration")
end)
use("vaal skill", function(c)
	times(c, 30)
	types(c, { Vaal = true })
end)
use("average cooldown", function(c)
	times(c, 3)
	c.set(c.env.configInput, "cooldownMode", "AVERAGE")
end)
use("average cooldown without a chance", function(c)
	c.data.cooldown = 3
	c.set(c.env.configInput, "cooldownMode", "AVERAGE")
end)
use("added cooldown", function(c)
	times(c)
	flags(c, { trap = false, mine = false })
end)
use("short cooldown", function(c)
	c.data.cooldown = 1
	mod(c, "CooldownRecoveryFromTemporalis", "BASE", -3, "Tree:1")
end)
use("cooldown fixed", function(c)
	times(c, 3)
	mod(c, "CooldownRecovery", "OVERRIDE", 0.7123, "Tree:1")
end)
use("stored uses", function(c)
	times(c, 3)
	c.data.storedUses = 3
	values(c, { "AdditionalCooldownUses" })
end, { late = { "StoredUses" } })
use("highest skill data read later", function(c)
	times(c, 30)
	global(c, "SkillData", "LIST", { key = "duration", value = 90, merge = "MAX" }, "Skill:1")
end, { late = { "data duration" } })
for _, entry in ipairs({ { "cooldown", 4 }, { "duration", 3 }, { "storedUses", 5 }, { "radius", 31 }, { "durationSecondary", 1 } }) do
	use("skill data read later " .. entry[1], function(c)
		times(c, 30)
		-- The last row of the list
		global(c, "SkillData", "LIST", { key = entry[1], value = entry[2] }, "Skill:1")
	end, { late = { "data " .. entry[1] } })
end
use("added uses", function(c)
	times(c, 3.017)
	c.data.storedUses, c.data.VaalStoredUses = nil, nil
	mod(c, "AdditionalCooldownUses", "BASE", 1, "Tree:1")
end)
use("one stored use", function(c)
	times(c, 3)
	c.data.storedUses = 1
end)
use("stored vaal uses", function(c)
	times(c, 3.1)
	c.data.VaalStoredUses = 2
end)
use("no recovery", function(c)
	c.data.cooldown = 3
	mod(c, "CooldownRecovery", "INC", -150, "Tree:1")
end)
for _, name in ipairs({ "warcry", "warcry at most", "instant warcry", "warcry with autoexertion", "short warcry" }) do
	use(name, function(c)
		times(c, name == "short warcry" and 900 or 2)
		types(c, { Warcry = true })
		flags(c, { warcry = true })
		if name == "warcry at most" then c.env.modDB:NewMod("Condition:WarcryMaxHit", "FLAG", true, "Config") end
		if name == "instant warcry" then own(c, "InstantWarcry") end
		if name == "warcry with autoexertion" then c.data.SupportedByAutoexertion = true end
		if name ~= "short warcry" then return end
		slower(c)
		mod(c, "WarcryCastTime", "BASE", 0.001 - c.mods:Sum("BASE", c.skill.skillCfg, "WarcryCastTime"), "Tree:8")
	end)
end
-- Lua asks env.modDB, which does not see the modifiers of the skill.
use("warcry at most for the skill only", function(c)
	times(c, 900)
	types(c, { Warcry = true })
	flags(c, { warcry = true })
	mod(c, "Condition:WarcryMaxHit", "FLAG", true, "Tree:1")
end)
use("warcry with the duration of mines", function(c)
	times(c, 900)
	types(c, { Warcry = true })
	flags(c, { warcry = true })
	c.data.mineDurationAppliesToSkill = true
	mod(c, "MineDuration", "MORE", 150, "Tree:2")
end)
use("warcry with a negative duration", function(c)
	times(c, 900)
	types(c, { Warcry = true })
	flags(c, { warcry = true })
	mod(c, "Duration", "INC", -900, "Tree:9")
end)
use("warcry with added uses", function(c)
	times(c, 6.017)
	types(c, { Warcry = true })
	flags(c, { warcry = true })
	c.data.storedUses, c.data.VaalStoredUses = nil, nil
	mod(c, "AdditionalCooldownUses", "BASE", 1, "Tree:1")
end)
for name, plant in pairs({
	slow = { "INC", "ActionSpeed", -30 }, chained = { "INC", "TemporalChainsActionSpeed", -99 }, lowest = { "MAX", "MinimumActionSpeed", 160 },
	limited = { "MAX", "MaximumActionSpeedReduction", 20 }, unaffected = { "FLAG", "UnaffectedBySlows", true },
}) do
	use("warcry " .. name, function(c)
		times(c, 2)
		flags(c, { warcry = true })
		global(c, "ActionSpeed", "INC", 45, "Tree:1")
		global(c, "TemporalChainsActionSpeed", "INC", -15, "Tree:1")
		global(c, plant[2], plant[1], plant[3], "Tree:2")
	end)
end

local TRAPS = { "TrapThrowingTime", "SkillTrapThrowingTime", "TrapThrowingSpeed", "TrapThrowCount", "TrapTriggerAreaOfEffect", "MineLayingTime",
	"SkillMineThrowingTime", "MineLayingSpeed", "MineThrowCount", "MineDetonationAreaOfEffect", "AreaOfEffect" }
local function throws(c, trap, mine)
	flags(c, { trap = trap, mine = mine })
	values(c, TRAPS)
	c.data.trapCooldown, c.data.cooldown = nil, nil
	c.output.ActionSpeedMod = 1.13
end
for i, made in ipairs({ { true, false }, { false, true }, { true, true } }) do
	use("throws " .. i, function(c) throws(c, made[1], made[2]) end)
	use("throws with a cooldown " .. i, function(c)
		throws(c, made[1], made[2])
		c.data.cooldown = 5
		values(c, { "ShadowName", "CooldownRecovery" })
	end)
	use("throws with a trap cooldown " .. i, function(c)
		throws(c, made[1], made[2])
		c.data.trapCooldown = 0.05
		mod(c, "CooldownRecoveryFromTemporalis", "BASE", -0.02, "Tree:1")
	end)
	use("throws with an added cooldown " .. i, function(c)
		throws(c, made[1], made[2])
		values(c, { "CooldownRecovery", "CooldownRecoveryFromTemporalis" })
	end)
	use("throws of a fixed number " .. i, function(c)
		throws(c, made[1], made[2])
		c.env.modDB:NewMod("TrapThrowCount", "OVERRIDE", 4, "Config")
		c.env.modDB:NewMod("MineThrowCount", "OVERRIDE", 5, "Config")
	end)
	use("throws of a fixed number for the skill only " .. i, function(c)
		throws(c, made[1], made[2])
		mod(c, "TrapThrowCount", "OVERRIDE", 4, "Tree:1")
		mod(c, "MineThrowCount", "OVERRIDE", 5, "Tree:1")
	end)
	use("throws at the server rate " .. i, function(c)
		throws(c, made[1], made[2])
		for _, name in ipairs({ "TrapThrowingTime", "MineLayingTime" }) do
			mod(c, name, "BASE", 0.004 - c.mods:Sum("BASE", c.skill.skillCfg, name), "Tree:9")
		end
		c.data.trapCooldown = 5
	end, { late = { "TrapThrowingSpeed", "MineLayingSpeed" } })
	use("fast throws " .. i, function(c)
		throws(c, made[1], made[2])
		for _, name in ipairs({ "SkillTrapThrowingTime", "SkillMineThrowingTime" }) do mod(c, name, "MORE", -100, "Tree:9") end
		for _, name in ipairs({ "TrapThrowingSpeed", "MineLayingSpeed" }) do mod(c, name, "MORE", 90000, "Tree:9") end
	end)
end
use("aura of a mine", function(c)
	throws(c, false, true)
	types(c, { Aura = true })
	flags(c, { area = false })
	c.data.radius = nil
end)
use("no mine", function(c)
	flags(c, { trap = false, mine = true })
	c.output.ActionSpeedMod = 1
	c.data.cooldown = nil
	mod(c, "MineLayingTime", "BASE", 0.3, "Tree:1")
	mod(c, "MineThrowCount", "BASE", 0.5, "Tree:1")
end)
use("throws without action speed", function(c)
	throws(c, true, false)
	c.output.ActionSpeedMod = nil
end, { raises = "arithmetic on a nil value" })

local TOTEMS = { "BallistaPlacementTime", "TotemPlacementTime", "TotemPlacementSpeed", "ActiveTotemLimit", "ActiveBallistaLimit", "TotemLife",
	"TotemEnergyShield", "TotemBlockChance", "TotemArmour", "BrandAttachmentRange", "ActiveBrandLimit" }
local function totem(c, ballista)
	flags(c, { totem = true, ballista = ballista, brand = true })
	values(c, TOTEMS)
	local kinds = {}
	for kind in pairs(c.env.data.totemLifeMult) do kinds[#kinds + 1] = kind end
	table.sort(kinds)
	c.set(c.skill, "skillTotemId", kinds[3])
	c.data.totemLevel = 63
end
use("totem", function(c) totem(c, false) end)
for level = 10, 60, 10 do
	use("totem of level " .. level, function(c)
		totem(c, false)
		c.data.totemLevel = level
		c.set(c.env.data.totemLifeMult, c.skill.skillTotemId, 1.2345)
		mod(c, "TotemLife", "INC", 900, "Tree:1")
	end)
end
use("ballista", function(c) totem(c, true) end)
use("totems of a fixed number", function(c)
	totem(c, false)
	mod(c, "ActiveBallistaLimit", "OVERRIDE", 4, "Tree:1", c.skill.skillCfg.flags)
	c.env.modDB:NewMod("TotemsSummoned", "OVERRIDE", 2, "Config")
end)
use("totem without a level", function(c)
	totem(c, false)
	c.data.totemLevel = nil
end, { raises = "arithmetic on" })
use("totem of an unknown kind", function(c)
	totem(c, false)
	c.set(c.skill, "skillTotemId", -5)
end, { raises = "arithmetic on" })
local function corpse(c, level)
	flags(c, { corpse = true })
	mod(c, "CorpseLevel", "BASE", level, "Tree:1", c.skill.skillCfg.flags)
	values(c, { "CorpseLife" })
	c.data.corpseMonsterVariety = nil
end
use("corpse", function(c) corpse(c, 71 - c.mods:Sum("BASE", c.skill.skillCfg, "CorpseLevel")) end)
use("corpse on a map", function(c)
	corpse(c, 71 - c.mods:Sum("BASE", c.skill.skillCfg, "CorpseLevel"))
	c.set(c.env, "enemyLevel", 80)
	c.set(c.env.data.mapLevelLifeMult, 80, 1.375)
end)
use("corpse without a level", function(c) corpse(c, -900) end, { raises = "arithmetic on" })
use("corpse of a variety", function(c)
	corpse(c, 71 - c.mods:Sum("BASE", c.skill.skillCfg, "CorpseLevel"))
	c.data.corpseMonsterVariety = "Shadow"
end, { refuses = "corpse of a monster variety" })

for _, limited in ipairs({ true, false }) do
	use("detonation " .. tostring(limited), function(c)
		types(c, { DetonatesAfterTime = true })
		values(c, { "DetonationTime", "ActiveEarthquakeLimit", "SkillLimit" })
		c.data.hitRateLimitedByDetonation = limited
	end)
end
use("corrupted blood", function(c) values(c, { "CorruptedBlood", "MonsterPower" }) end)
use("corrupted blood by power", function(c)
	values(c, { "CorruptedBlood", "MonsterPower" })
	own(c, "CorruptedBloodMultiplyByMonsterPower")
end)
use("corrupted blood by a fixed power", function(c)
	values(c, { "CorruptedBlood", "MonsterPower" })
	own(c, "CorruptedBloodMultiplyByMonsterPower")
	mod(c, "MonsterPower", "OVERRIDE", 20, "Config", c.skill.skillCfg.flags)
end)

local COSTS = { "Mana", "Life", "ES", "Ward", "Soul", "Rage", "ManaPercent", "ESPercent", "LifePercent", "WardPercent", "ManaPerMinute", "ESPerMinute",
	"LifePerMinute", "WardPerMinute", "ManaPercentPerMinute", "ESPercentPerMinute", "LifePercentPerMinute" }
local function costs(c, ...)
	local names, cost = { "Cost", "CostEfficiency" }, {}
	for i, name in ipairs(COSTS) do
		cost[name] = i * 17 + 5
		names[#names + 1] = name .. "CostNoMult"
		names[#names + 1] = name .. "CostBase"
		names[#names + 1] = name .. "Cost"
		if i < 7 then names[#names + 1] = name .. "CostEfficiency" end
	end
	values(c, names)
	c.set(c.skill.activeEffect.grantedEffectLevel, "cost", cost)
	mod(c, "SupportManaMultiplier", "MORE", 33.333, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "SupportManaMultiplier", "MORE", 7, "Tree:2")
	own(c, ...)
end
use("costs", costs, { late = { "ManaCost", "ManaCostRaw", "LifeCost", "ESCost" } })
use("costs with a global multiplier", function(c)
	costs(c)
	global(c, "SupportManaMultiplier", "MORE", 13.37, "Tree:1")
end)
use("costs of a grenade beside an ammo", function(c)
	crossbowWithAmmo(c)
	types(c, { Grenade = true })
	costs(c)
end)
use("costs of the ammo", function(c)
	crossbowWithAmmo(c)
	costs(c)
end)
use("costs of the ammo, which has none", function(c)
	crossbowWithAmmo(c, {})
	costs(c)
end)
use("costs beside an ammo without a cost of its own", function(c)
	crossbowWithAmmo(c)
	c.actor.activeSkillList[2].activeEffect.grantedEffectLevel.cost = nil
	costs(c)
end)
use("no cost", function(c) costs(c, "HasNoCost") end)
use("no base cost", function(c)
	costs(c)
	c.set(c.skill.activeEffect.grantedEffectLevel, "cost", {})
end)
use("no table of costs", function(c)
	costs(c)
	c.set(c.skill.activeEffect.grantedEffectLevel, "cost", nil)
end)
use("a base cost of 0", function(c)
	costs(c)
	c.set(c.skill.activeEffect.grantedEffectLevel, "cost", { Mana = 0 })
end)
use("costs fixed", function(c)
	costs(c)
	for i, name in ipairs(COSTS) do mod(c, "Base" .. name .. "CostOverride", "OVERRIDE", 100 - 4.567 * i, "Tree:1", c.skill.skillCfg.flags) end
end)
use("cost of nothing", function(c)
	c.set(c.skill.activeEffect.grantedEffectLevel, "cost", nil)
end)
local EXTRA = { BaseManaCostAsLifeCost = 35, ManaCostAsEnergyShieldCost = 45, HybridManaAndLifeCost_Life = 55, WardCostAsPercentOfLifeCost = 65,
	WardCostAsPercentOfManaCost = 75 }
for name, value in pairs(EXTRA) do
	use(name, function(c)
		costs(c)
		mod(c, name, "BASE", value, "Tree:1", c.skill.skillCfg.flags)
	end)
end
use("all extra costs", function(c)
	costs(c)
	for name, value in pairs(EXTRA) do mod(c, name, "BASE", value, "Tree:1") end
end)
use("all extra costs of life", function(c)
	costs(c, "CostLifeInsteadOfMana")
	for name, value in pairs(EXTRA) do mod(c, name, "BASE", value, "Tree:1") end
end)
use("hybrid cost at the cap", function(c)
	costs(c)
	mod(c, "HybridManaAndLifeCost_Life", "BASE", 170, "Tree:1")
end)
use("negative ward cost", function(c)
	costs(c)
	mod(c, "WardCostAsPercentOfLifeCost", "BASE", -65, "Tree:1")
end)
use("life for mana", function(c) costs(c, "CostLifeInsteadOfMana") end)
use("shield for mana", function(c)
	costs(c, "SpellCostESInsteadOfMana")
	types(c, { Spell = true })
end)
use("shield for mana of an attack", function(c)
	costs(c, "SpellCostESInsteadOfMana")
	types(c, { Spell = false })
end)
use("life and shield for mana", function(c)
	costs(c, "SpellCostESInsteadOfMana", "CostLifeInsteadOfMana")
	types(c, { Spell = true })
end)
use("lower mana cost for life", function(c)
	costs(c, "CostLifeInsteadOfMana")
	mod(c, "ManaCost", "BASE", -200, "Tree:1")
end)
use("rage for souls", function(c) costs(c, "CostRageInsteadOfSouls") end)
for _, way in ipairs({ "INC", "MORE" }) do
	for _, name in ipairs({ "Cost", "ManaCost", "SoulCost", "RageCost" }) do
		use(("lower %s %s"):format(way, name), function(c)
			costs(c)
			mod(c, name, way, -73, "Tree:1")
		end)
		use(("negative %s %s"):format(way, name), function(c)
			costs(c)
			mod(c, name, way, -230, "Tree:1")
		end)
	end
end
for _, from in ipairs({ "data", "level", "neither" }) do
	use("cost from the reservation of " .. from, function(c)
		costs(c)
		types(c, { ReservationBecomesCost = true, HasReservation = true })
		local to = c.skill.activeEffect.grantedEffectLevel
		c.set(to, "manaReservationFlat", from ~= "neither" and 21 or nil)
		c.set(to, "manaReservationPercent", from ~= "neither" and 33 or nil)
		c.data.manaReservationFlat, c.data.manaReservationPercent = from == "data" and 31 or nil, from == "data" and 27 or nil
		c.output.Mana = 1237
	end)
end
use("shield protects mana", function(c)
	global(c, "EnergyShieldProtectsMana", "FLAG", true, "Tree:1")
	c.output.EnergyShield, c.output.ManaUnreserved = 431, 77
end)
use("no pools", function(c) c.output.EnergyShield, c.output.ManaUnreserved = nil, nil end)
use("sacrificial zeal", function(c)
	costs(c)
	flag(c, "Condition:SacrificialZeal")
end)
use("sacrificial zeal without a cost", function(c)
	flag(c, "Condition:SacrificialZeal", "HasNoCost")
	c.output.ManaHasCost = nil
end)
use("preDamageFunc", function(c) c.set(c.skill.activeEffect.grantedEffect, "preDamageFunc", function() end) end, { refuses = "preDamageFunc" })

---------------------------------------------------------------------------
-- Section O-c/main

local DAMAGE = { "Physical", "Lightning", "Cold", "Fire", "Chaos" }
local function attack(c, one, two)
	hands(c, one, two)
	flags(c, { attack = true, unarmed = false, warcry = false, bothWeaponAttack = one and two })
	for hand = 1, 2 do
		local held = weapon(c, hand, "One Hand Sword")
		held.CritChance, held.AttackRate = 5 + hand, 1.4
	end
	c.data.CritChance = nil
end
for i, held in ipairs({ { true, false }, { false, true }, { true, true }, { false, false } }) do
	main("passes " .. i, function(c) attack(c, held[1], held[2]) end)
	main("unarmed passes " .. i, function(c)
		attack(c, held[1], held[2])
		flags(c, { unarmed = true })
	end)
	main("replaced unarmed passes " .. i, function(c)
		attack(c, held[1], held[2])
		flags(c, { unarmed = i > 2, replaceUnarmed = true })
		c.data.attackTime = 730
	end)
	main("crit chance of the skill " .. i, function(c)
		attack(c, held[1], held[2])
		c.data.CritChance = 11.5
		mod(c, "WeaponBaseCritChance", "OVERRIDE", 9, "Tree:1", c.skill.skillCfg.flags)
	end)
	main("fixed crit chance " .. i, function(c)
		attack(c, held[1], held[2])
		mod(c, "WeaponBaseCritChance", "OVERRIDE", 9, "Tree:1", c.skill.skillCfg.flags)
		if i == 3 then c.actor.weaponData2.type = "None" end
	end)
end
main("fixed crit chance without a type", function(c)
	attack(c, true, true)
	c.actor.weaponData1.type, c.actor.weaponData2.type = nil, nil
	mod(c, "WeaponBaseCritChance", "OVERRIDE", 9, "Tree:1")
end)
for _, mace in ipairs({ true, false }) do
	main("facebreaker " .. tostring(mace), function(c)
		attack(c, true, true)
		c.set(c.skill.activeEffect.grantedEffect, "weaponTypes", { ["One Hand Mace"] = mace or nil, Shadow = true })
		for hand = 1, 2 do
			local held = c.actor["weaponData" .. hand]
			held.FacebreakerItemDamage = true
			held.FacebreakerPhysicalMin, held.FacebreakerPhysicalMax, held.FacebreakerChaosMax = 13, 29, 44
		end
	end, { late = { "source" } })
end
main("precise technique", function(c)
	attack(c, true, false)
	c.set(c.env.keystonesAdded, "Precise Technique", true)
end)
for i, kind in ipairs({ "Physical", "Fire", "Cold" }) do
	main("off hand damage " .. kind, function(c)
		attack(c, true, true)
		c.data[("setOffHand%sMin"):format(kind)], c.data[("setOffHand%sMax"):format(kind)] = 17 * i, 31 * i
		c.data.attackTime = 700 + i
	end)
	main("off hand damage without a maximum " .. kind, function(c)
		attack(c, true, true)
		c.data[("setOffHand%sMin"):format(kind)] = 17 * i
	end)
end
main("no weapon cfg", function(c)
	attack(c, true, false)
	c.set(c.skill, "weapon1Cfg", nil)
	c.set(c.skill, "weapon2Cfg", nil)
end, { raises = "attempt to index a nil value" })
main("no damage", function(c) own(c, "DealNoDamage", "DealNoDamageOverTime") end)
for _, kind in ipairs(DAMAGE) do main("no damage of " .. kind, function(c) own(c, "DealNo" .. kind) end) end
for _, level in ipairs({ 0, 71 }) do
	main("explosion of a corpse " .. level, function(c)
		c.set(c.env, "enemyLevel", level > 0 and level or nil)
		c.data.explodeCorpse, c.data.selfFireExplosionLifeMultiplier = true, 0.06
	end)
	main("explosion of a monster " .. level, function(c)
		c.set(c.env, "enemyLevel", level > 0 and level or nil)
		flags(c, { monsterExplode = true })
		c.data.FireEffectiveExplodePercentage, c.data.ChaosEffectiveExplodePercentage = 10, 7.5
	end)
end
for _, kind in ipairs(DAMAGE) do
	main("explosion of a known corpse " .. kind, function(c)
		c.data.explodeCorpse, c.data.corpseLife, c.data.corpseExplosionDamageType = true, 12345, kind
		c.data.corpseExplosionLifeMultiplier, c.data.selfFireExplosionLifeMultiplier = 0.07, 0.06
	end)
end
main("explosion of another type", function(c)
	c.data.explodeCorpse, c.data.corpseLife, c.data.corpseExplosionDamageType, c.data.corpseExplosionLifeMultiplier = true, 12345, "Shadow", 1
end, { refuses = "explosion of an unknown damage type" })
main("explosion without a multiplier", function(c)
	c.data.explodeCorpse, c.data.corpseLife = true, 12345
	c.data.corpseExplosionLifeMultiplier, c.data.selfFireExplosionLifeMultiplier = nil, nil
end, { raises = "arithmetic on" })

-- { share of one, scale }: below and above 100% in sum, for the skill and for all
local function conversions(c, skill, all)
	local flags = c.skill.skillCfg.flags
	for i, from in ipairs(DAMAGE) do
		for j, to in ipairs(DAMAGE) do
			if skill > 0 then
				mod(c, "Skill" .. from .. "DamageConvertTo" .. to, "BASE", skill * ((i * 7 + j * 3) % 11), "Tree:1", flags)
				if i == 1 then mod(c, "SkillDamageConvertTo" .. to, "BASE", skill * (j % 3), "Tree:2") end
			end
			if all > 0 then
				mod(c, from .. "DamageConvertTo" .. to, "BASE", all * ((i * 5 + j * 2) % 13 - 2), "Tree:3", flags)
				if i == 1 then
					mod(c, "DamageConvertTo" .. to, "BASE", all * (j % 2), "Tree:4")
					mod(c, "ElementalDamageConvertTo" .. to, "BASE", all * (j % 4), "Tree:5")
					mod(c, "NonChaosDamageConvertTo" .. to, "BASE", all * ((j + 1) % 3), "Tree:6")
				end
			end
		end
	end
end
for _, scale in ipairs({ { 1, 0 }, { 0, 1 }, { 1.3, 1.7 }, { 5, 0 }, { 0, 6 }, { 5, 6 }, { 1.1, 6 }, { 6, 1.1 } }) do
	main(("conversion %g %g"):format(scale[1], scale[2]), function(c) conversions(c, scale[1], scale[2]) end)
end

---------------------------------------------------------------------------
-- Section O-d/speed

local ACCURACY = { "Accuracy", "AccuracyVsEnemy", "AccuracyPenalty", "HitChance", "reduceEnemyBlock" }
local SPEED = { "Speed", "TotalAttackTime", "TotalCastTime", "SkillAttackTime", "CooldownRecovery", "ActiveSkillsLinkedToTrigger", "QuantityMultiplier" }
-- A skill, an attack with one hand or one with both. The enemy evades and blocks.
local BY = { ["skill"] = {}, ["main hand"] = { true, false }, ["off hand"] = { false, true }, ["both hands"] = { true, true } }
local function start(c, by, more)
	local one, two = unpack(BY[by])
	if one ~= nil then
		attack(c, one, two)
	else
		flags(c, { attack = false, bothWeaponAttack = false })
		for _, name in ipairs({ "weaponData1", "weaponData2" }) do c.set(c.actor, name, copyTable(c.actor[name] or {}, true)) end
	end
	flags(c, { fakeHit = false, warcry = false, selfCast = false, totem = false, channelRelease = false, brand = false })
	types(c, { Channel = true, UsableWhileMoving = false })
	values(c, ACCURACY)
	values(c, SPEED)
	values(c, { "Evasion", "BlockChance" }, c.actor.enemy.modDB)
	mod(c, "Accuracy", "BASE", 300, "Tree:7")
	c.env.modDB:NewMod("Multiplier:enemyDistance", "BASE", 47, "Config")
	c.set(c.skill.activeEffect.grantedEffect, "castTime", 0.85)
	for i, label in ipairs({ "Skill", "MainHand", "OffHand" }) do mod(c, "Speed", "INC", 5 + i, "Tree:6", 0, 0, { type = "Condition", var = label .. "AccRatingHigherThanMaxLife" }) end
	for _, name in ipairs({ "timeOverride", "fixedCastTime", "triggerTime", "triggerRate", "triggered", "castTimeOverride", "reloadTime", "hitTimeOverride", "maxHitRatePerEnemy",
		"hitTimeMultiplier", "hitRateLimitedByDetonation", "channelTimeMultiplier", "triggeredOnDeath", "cannotBeEvaded" }) do c.data[name] = nil end
	c.output.ActionSpeedMod = 1.13
	for name, value in pairs(more or {}) do c.data[name] = value end
end
-- The same change for a skill and for attacks
local function speeds(name, change, more)
	for _, by in ipairs({ "skill", "main hand", "off hand", "both hands" }) do
		speed(name .. " of the " .. by, function(c)
			start(c, by)
			change(c, by)
		end, more and copyTable(more, true))
	end
end
speeds("speed", function() end)
speeds("burst", function(c) c.data.averageBurstHits = 2.5 end)
speeds("burst of repeats", function(c)
	local one, two = c.flags.weapon1Attack, c.flags.weapon2Attack
	repeats(c, 3, "FINAL")
	flags(c, { weapon1Attack = one, weapon2Attack = two })
end)
speeds("only the final repeat", function(c) flag(c, "OnlyFinalRepeat", "TriggeredBySnipe") end)
speeds("accuracy without a penalty", function(c)
	global(c, "NoAccuracyDistancePenalty", "FLAG", true, "Tree:1", c.skill.skillCfg.flags, 0, { type = "SkillName", skillName = c.skill.skillCfg.skillName })
end)
for _, distance in ipairs({ 3, 20, 300 }) do
	speed("accuracy at a distance of " .. distance, function(c)
		start(c, "main hand")
		c.env.modDB:NewMod("Multiplier:enemyDistance", "BASE", distance - 47, "Config")
		-- Enough evasion for the penalty to change the chance to hit
		c.actor.enemy.modDB:NewMod("Evasion", "BASE", 9000, "Config")
	end)
end
speeds("accuracy of the main hand", function(c)
	flag(c, "Condition:OffHandAccuracyIsMainHandAccuracy")
	mod(c, "Accuracy", "BASE", 77, "Tree:8", 0, 0, { type = "Condition", var = "OffHandAttack" })
end)
speeds("no accuracy", function(c) mod(c, "Accuracy", "MORE", -100, "Tree:8") end)
speeds("fake hit", function(c) flags(c, { fakeHit = true }) end)
speeds("cannot be evaded", function(c) own(c, "CannotBeEvaded") end)
speeds("cannot be evaded by its data", function(c) c.data.cannotBeEvaded = true end)
for _, effective in ipairs({ true, false }) do
	speed("enemy cannot evade " .. tostring(effective), function(c)
		start(c, "both hands")
		c.set(c.env, "mode_effective", effective)
		c.actor.enemy.modDB:NewMod("CannotEvade", "FLAG", true, "Config")
	end)
end
speeds("hit chance over the cap", function(c)
	own(c, "Condition:HitChanceCanExceed100")
	mod(c, "Accuracy", "BASE", 90000, "Tree:8")
	mod(c, "HitChance", "MORE", 31, "Tree:8")
	mod(c, "HitChance", "INC", 0.3, "Tree:6", 0, 0, { type = "PerStat", stat = "AccuracyHitChance" })
end)
speeds("hit chance below the cap", function(c)
	own(c, "Condition:HitChanceCanExceed100")
	c.actor.enemy.modDB:NewMod("Evasion", "BASE", 9000, "Config")
end)
speeds("hit chance over the cap that nobody evades", function(c)
	own(c, "Condition:HitChanceCanExceed100", "CannotBeEvaded")
	mod(c, "HitChance", "MORE", -90, "Tree:8")
end)
speeds("no block", function(c) c.actor.enemy.modDB:NewMod("CannotBlockAttacks", "FLAG", true, "Config") end)
speeds("block over the cap", function(c) c.actor.enemy.modDB:NewMod("BlockChance", "BASE", 250, "Config") end)
speeds("less block than reduced", function(c) mod(c, "reduceEnemyBlock", "BASE", 300, "Tree:8") end)
-- Few enough for a cut fraction to change the chance to hit
for i = 1, 5 do
	speeds("little accuracy " .. i, function(c, by)
		local cfg, enemy = c.skill[by == "off hand" and "weapon2Cfg" or "weapon1Cfg"] or c.skill.skillCfg, c.actor.enemy.modDB
		mod(c, "AccuracyVsEnemy", "BASE", (4 + i * 17.37) / calcLib.mod(c.mods, cfg, "Accuracy", "AccuracyVsEnemy") - c.mods:Sum("BASE", cfg, "Accuracy", "AccuracyVsEnemy"), "Tree:9")
		enemy:NewMod("Evasion", "BASE", 20.45 / calcLib.mod(enemy, nil, "Evasion") - enemy:Sum("BASE", nil, "Evasion"), "Tree:9")
	end)
end
speeds("accuracy above the life of the player only", function(c)
	c.output.Life = 1e9
	c.set(c.env, "player", setmetatable({ output = { Life = 1 } }, { __index = c.actor }))
end)
speeds("accuracy above life", function(c) c.output.Life = 1 end)
speeds("accuracy equal to life", function(c)
	mod(c, "Accuracy", "MORE", -100, "Tree:8")
	c.output.Life = 0
end)

speeds("instant", function(c) c.set(c.skill.activeEffect.grantedEffect, "castTime", 0) end)
speeds("instant with a cast time", function(c)
	c.set(c.skill.activeEffect.grantedEffect, "castTime", 0)
	c.data.castTimeOverride = 0.61
end)
speeds("instant trigger", function(c)
	c.set(c.skill.activeEffect.grantedEffect, "castTime", 0)
	c.data.triggered, c.data.triggerTime = true, 0.7
end)
speeds("fixed time", function(c) c.data.timeOverride = 0.37 end)
speeds("fixed time on death", function(c) c.data.timeOverride, c.data.triggeredOnDeath = 0.37, true end)
speeds("fixed cast time", function(c) c.data.fixedCastTime = true end)
speeds("fixed cast time without one", function(c)
	c.data.fixedCastTime = true
	c.set(c.skill.activeEffect.grantedEffect, "castTime", nil)
end, { raises = "arithmetic on" })
speeds("no cast time", function(c) c.set(c.skill.activeEffect.grantedEffect, "castTime", nil) end)
speeds("trigger time", function(c) c.data.triggerTime, c.data.triggered = 0.7, true end)
speeds("trigger time without links", function(c)
	c.data.triggerTime, c.data.triggered = 0.7, true
	mod(c, "ActiveSkillsLinkedToTrigger", "BASE", -90, "Tree:8")
end)
speeds("trigger rate", function(c) c.data.triggerRate, c.data.triggered, c.data.showAverage = 3.3, true, true end)
speeds("trigger data without a trigger", function(c) c.data.triggerRate, c.data.triggerTime = 3.3, 0.7 end)

speeds("multiplier of the attack rate", function(c)
	c.data.attackSpeedMultiplier, c.data.attackSpeedFinal, c.data.additionalAttackTime = -23, 7, 0.11
end)
speeds("no attack rate", function(c)
	c.data.attackSpeedMultiplier = -23
	for hand = 1, 2 do c.actor["weaponData" .. hand].AttackRate = nil end
end)
speeds("attack rate of zero", function(c) c.actor.weaponData1.AttackRate = 0 end)
speeds("cast time of attacks", function(c)
	c.data.castTimeOverridesAttackTime = true
	for hand = 1, 2 do c.actor["weaponData" .. hand].AttackSpeedInc = 11 * hand end
end)
speeds("cast time of attacks fixed", function(c) c.data.castTimeOverridesAttackTime, c.data.castTimeOverride = true, 0.61 end)
speeds("no attack time", function(c) mod(c, "SkillAttackTime", "MORE", -100, "Tree:8") end)

local TRAUMA = { "TraumaDuration", "Duration", "DamagingAilmentDuration", "ExtraTrauma" }
local function trauma(c)
	flag(c, "HasTrauma")
	values(c, TRAUMA)
	c.output.Repeats = 1.5
end
speeds("trauma", trauma)
speeds("trauma that speeds up", function(c)
	trauma(c)
	mod(c, "SpeedPerTrauma", "INC", 1.7, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "SpeedPerTrauma", "INC", 0.9, "Tree:6", 0, 0, { type = "Condition", var = "MainHandAttack" })
	mod(c, "Multiplier:TraumaStacks", "BASE", 2, "Tree:6", 0, 0, { type = "Condition", var = "MainHandAttack" })
	mod(c, "Multiplier:TraumaStacks", "BASE", 5, "Config")
	mod(c, "ExtraTrauma", "BASE", 200, "Tree:8")
end)
speeds("trauma at the cap", function(c)
	trauma(c)
	mod(c, "SpeedPerTrauma", "INC", 90, "Tree:1", c.skill.skillCfg.flags)
end)
speeds("trauma below the cap", function(c)
	trauma(c)
	mod(c, "SpeedPerTrauma", "INC", 0.4, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "TraumaDuration", "MORE", -60, "Tree:1")
end)
speeds("trauma without an end", function(c)
	trauma(c)
	mod(c, "SpeedPerTrauma", "INC", 9000, "Tree:1", c.skill.skillCfg.flags)
end)
-- The increases go past the cap although each stack adds next to nothing.
speeds("trauma above the cap", function(c)
	trauma(c)
	mod(c, "SpeedPerTrauma", "INC", 0.001, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "Speed", "MORE", 90000, "Tree:8")
end)
-- Several chances to hit, for the order of the roundings
for i = 1, 4 do
	speed("trauma with misses " .. i, function(c)
		start(c, "main hand")
		trauma(c)
		mod(c, "SpeedPerTrauma", "INC", 0.4, "Tree:1", c.skill.skillCfg.flags)
		mod(c, "TraumaDuration", "MORE", -60, "Tree:1")
		c.actor.enemy.modDB:NewMod("Evasion", "BASE", 700 * i, "Config")
	end)
end
speeds("trauma of repeats", function(c)
	local one, two = c.flags.weapon1Attack, c.flags.weapon2Attack
	repeats(c, 3, "FINAL")
	flags(c, { weapon1Attack = one, weapon2Attack = two })
	trauma(c)
	mod(c, "SpeedPerTrauma", "INC", 0.4, "Tree:1", c.skill.skillCfg.flags)
end)
speeds("trauma without hands", function(c)
	trauma(c)
	c.output.ActionSpeedMod = nil
end, { raises = "arithmetic on" })
speeds("sustained by the main hand", function(c) mod(c, "Multiplier:SustainableTraumaStacks", "BASE", 2, "Tree:6", 0, 0, { type = "Condition", var = "MainHandAttack" }) end)
speeds("stacks of trauma", function(c) mod(c, "Multiplier:TraumaStacks", "BASE", 5, "Config") end)
speeds("sustained trauma of another kind", function(c)
	mod(c, "Multiplier:SustainableTraumaStacks", "BASE", 6.5, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "Multiplier:VoltaxicWaitingStages", "BASE", 3, "Tree:1")
	mod(c, "Multiplier:VoltaxicWaitingStages", "BASE", 1, "Tree:6", 0, 0, { type = "Multiplier", var = "BuffOnSelf" })
	-- The queries for the player have no cfg, so they pass over the second one.
	mod(c, "Multiplier:VoltaxicWaitingStages", "BASE", 30, "Tree:1", c.skill.skillCfg.flags)
	global(c, "ShadowBuff", "BASE", 1, "Tree:1", 0, 0, { type = "Multiplier", var = "BuffOnSelf" })
	c.actor.modDB.multipliers.BuffOnSelf = 2
end)

speed("warcry speed", function(c)
	start(c, "skill")
	flags(c, { warcry = true })
	types(c, { Warcry = true })
end)
speed("warcry speed without a cast time", function(c)
	start(c, "main hand")
	flags(c, { warcry = true })
end, { raises = "arithmetic on" })
speeds("self cast", function(c) flags(c, { selfCast = true }) end)
speeds("self cast without an action speed", function(c)
	flags(c, { selfCast = true })
	c.output.ActionSpeedMod = nil
end, { raises = "arithmetic on" })
for _, least in ipairs({ 0.05, 9 }) do
	speeds("channel for " .. least, function(c) c.data.channelTimeMultiplier, c.data.minChannelTime = 1.7, least end)
	speeds("fixed channel for " .. least, function(c) c.data.channelTimeMultiplier, c.data.minChannelTime, c.data.channelTimeOverride = 1.7, least, 0.41 end)
end
speeds("channel without a least time", function(c) c.data.channelTimeMultiplier = 1.7 end)
for _, inc in ipairs({ 17, 23, 31 }) do
	speeds("totem speed " .. inc, function(c)
		totem(c, false)
		global(c, "TotemActionSpeed", "INC", inc, "Tree:1")
		global(c, "TotemActionSpeed", "INC", 170, "Tree:1", c.skill.skillCfg.flags)
	end)
end
local function noCooldown(c) mod(c, "CooldownRecovery", "BASE", -c.mods:Sum("BASE", c.skill.skillCfg, "CooldownRecovery"), "Tree:9") end
for name, channel in pairs({ speed = false, channel = true }) do
	speeds(name .. " at the server tick", function(c)
		noCooldown(c)
		types(c, { Channel = channel })
		mod(c, "Speed", "MORE", 9000, "Tree:8")
		mod(c, "TotalAttackTime", "MORE", 0, "Tree:8")
		for _, name in ipairs({ "TotalAttackTime", "TotalCastTime", "Speed" }) do mod(c, name, "BASE", -c.mods:Sum("BASE", c.skill.weapon1Cfg or c.skill.skillCfg, name), "Tree:9") end
	end)
end
for _, castable in ipairs({ true, false }) do
	speeds("speed with a cooldown " .. tostring(castable), function(c)
		c.data.cooldown = 7
		flags(c, { selfCast = castable })
		c.data.showAverage = true
	end)
end
speeds("speed of repeats with a cooldown", function(c)
	c.data.cooldown = 900
	repeats(c, 3, "FINAL")
end)
speeds("speed with an ignored cooldown", function(c)
	c.data.cooldown = 7
	own(c, "CooldownDoesNotLimitSkillSpeed")
end)

local function reloaded(c, kept, instant)
	c.data.reloadTime, c.data.boltCount = 1.15, 6
	values(c, { "InstantReloadChance" })
	mod(c, "ChanceToNotConsumeAmmo", "BASE", 3, "Tree:6", 0, 0, { type = "Condition", var = "MainHandAttack" })
	mod(c, "ChanceToNotConsumeAmmo", "BASE", 0.5, "Tree:6", 0, 0, { type = "PerStat", stat = "EffectiveBoltCount" })
	mod(c, "ChanceToNotConsumeAmmo", "BASE", kept, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "InstantReloadChance", "BASE", instant, "Tree:1", c.skill.skillCfg.flags)
	-- ReplaceMod takes the place of its own row only.
	mod(c, "Multiplier:BoltsReloadedPastFourSeconds", "BASE", 1, c.skill.activeEffect.grantedEffect.name)
	mod(c, "Multiplier:BoltsReloadedPastFourSeconds", "BASE", 2, "Tree:1")
end
for _, kept in ipairs({ -20, 0, 35, 100, 130 }) do
	speeds("reload with ammo kept " .. kept, function(c) reloaded(c, kept, kept == 35 and 160 or 25) end)
end
speeds("reload from the configuration", function(c)
	reloaded(c, 35, 25)
	for i, name in ipairs({ "Four", "Eight" }) do
		mod(c, ("Multiplier:BoltsReloadedPast%sSeconds"):format(name), "OVERRIDE", 9, "Tree:1")
		mod(c, ("Multiplier:BoltsReloadedPast%sSeconds"):format(name), "OVERRIDE", 3 * i, "Config")
	end
end)
speeds("reload of nothing from the configuration", function(c)
	reloaded(c, 35, 25)
	for _, name in ipairs({ "Four", "Eight" }) do mod(c, ("Multiplier:BoltsReloadedPast%sSeconds"):format(name), "OVERRIDE", 0, "Config") end
end)
speeds("reload without bolts", function(c)
	reloaded(c, 0, 25)
	c.data.boltCount = nil
end, { raises = "arithmetic on" })
speeds("reload without a time", function(c)
	reloaded(c, 0, 25)
	c.data.reloadTime = 0
end)
speed("reload of a skill without a name", function(c)
	start(c, "main hand")
	reloaded(c, 0, 25)
	c.set(c.skill.activeEffect.grantedEffect, "name", nil)
end, { refuses = "skill without a name" })

for _, charge in ipairs({ 0.1, 99, false }) do
	speed("plague bearer " .. tostring(charge), function(c)
		start(c, "skill")
		c.output.PlagueBearerStored, c.output.PlagueBearerChargeTime = 1000, charge or nil
	end)
end
local function hitTimes(name, change)
	speeds("hit time " .. name, function(c)
		c.data.showAverage = true
		change(c)
	end)
	speeds("hit time on death " .. name, function(c)
		change(c)
		c.data.triggeredOnDeath = true
	end)
end
hitTimes("fixed", function(c) c.data.hitTimeOverride = 0.33 end)
hitTimes("of the enemy", function(c) c.data.maxHitRatePerEnemy = 0.66 end)
hitTimes("of the enemy above", function(c) c.data.hitTimeOverride, c.data.maxHitRatePerEnemy = 0.33, 0.66 end)
hitTimes("of the enemy below", function(c) c.data.hitTimeOverride, c.data.maxHitRatePerEnemy = 0.77, 0.66 end)
for _, endless in ipairs({ true, false }) do
	speed("brand " .. tostring(endless), function(c)
		start(c, "skill")
		flags(c, { brand = true })
		c.data.hitTimeOverride, c.data.duration = 0.33, 5
		if endless then flag(c, "UnlimitedBrandDuration") end
	end)
end
for name, limit in pairsSortByKey({ limited = 3, unlimited = -900 }) do
	hitTimes("of patches " .. name, function(c)
		types(c, { DetonatesAfterTime = true })
		values(c, { "DetonationTime" })
		mod(c, "ActiveEarthquakeLimit", "BASE", limit, "Tree:1")
		c.data.hitRateLimitedByDetonation, c.data.hitTimeMultiplier = true, 1.9
	end)
end
hitTimes("of patches that detonate late", function(c)
	types(c, { DetonatesAfterTime = true })
	values(c, { "DetonationTime" })
	mod(c, "DetonationTime", "BASE", 900, "Tree:1")
	mod(c, "ActiveEarthquakeLimit", "BASE", 3, "Tree:1")
	c.data.hitRateLimitedByDetonation = true
end)
hitTimes("multiplied without the least channel", function(c) c.data.hitTimeMultiplier, c.data.minChannelTime = 1.9, 900 end)
hitTimes("of a fixed time that 1 / x changes", function(c) c.data.timeOverride = 0.47 end)
speeds("hit time of a trigger with a long cooldown", function(c)
	own(c, "CooldownDoesNotLimitSkillSpeed")
	c.data.hitTimeMultiplier, c.data.cooldown, c.data.triggered = 1.9, 900, true
end)
hitTimes("of patches without a detonation", function(c) c.data.hitRateLimitedByDetonation = true end)
for _, release in ipairs({ true, false }) do
	for name, more in pairs({ [""] = {}, ["with a cooldown"] = { cooldown = 5 }, ["with a short cooldown"] = { cooldown = 0.2 } }) do
		hitTimes(("multiplied %s %s"):format(name, tostring(release)), function(c)
			flags(c, { channelRelease = release })
			c.data.hitTimeMultiplier, c.data.minChannelTime, c.data.cooldown = 1.9, 4.5, more.cooldown
		end)
	end
	speeds("hit time of a trigger with a cooldown " .. tostring(release), function(c)
		flags(c, { channelRelease = release })
		c.data.hitTimeMultiplier, c.data.minChannelTime, c.data.cooldown, c.data.triggered = 1.9, 4.5, 5, true
	end)
end
speeds("hit time of fast attacks", function(c)
	noCooldown(c)
	c.data.hitTimeMultiplier = 0.00001
end)
speeds("hit time of an instant skill", function(c)
	c.set(c.skill.activeEffect.grantedEffect, "castTime", 0)
	c.data.hitTimeMultiplier = 1.9
end)
speeds("speed of the off hand", function(c)
	if not c.flags.weapon2Attack then c.output.OffHand = nil end
	flag(c, "UseOffhandAttackSpeed")
	c.actor.weaponData2.AttackRate = 0.4
end)
for _, count in ipairs({ -30, 0.5, 2.5 }) do
	speeds("quantity " .. count, function(c) mod(c, "QuantityMultiplier", "BASE", count - c.mods:Sum("BASE", c.skill.skillCfg, "QuantityMultiplier"), "Tree:9") end)
end
local function moving(c)
	types(c, { UsableWhileMoving = true })
	values(c, { "MovementSpeedPenalty", "SkillMovementSpeed" })
	c.output.MovementSpeedMod = 1.31
end
speeds("speed while moving", moving)
speeds("speed while moving without a penalty", function(c)
	moving(c)
	mod(c, "MovementSpeedPenalty", "INC", -900, "Tree:9")
end)
speeds("speed while moving with a fixed penalty", function(c)
	moving(c)
	mod(c, "MovementSpeedPenalty", "OVERRIDE", 0.45, "Tree:9", c.skill.skillCfg.flags)
end)

---------------------------------------------------------------------------
-- Section O-d/exerts, in all damage passes and without the rest of each pass

local EXERTS = { "RuthlessBlowStunMultiplier", "AncestralBoostMoreDamage", "EmpoweredIncrease", "AncestralBoostDamage", "AncestralBoostAreaOfEffect" }
local function strike(c, by)
	start(c, by)
	types(c, { MeleeSingleTarget = true, Melee = true, Slam = true, Channel = false, Vaal = false, Triggered = false, Retaliation = false })
	flags(c, { area = true })
	values(c, EXERTS)
	values(c, { "AreaOfEffect" })
	c.data.radius = 21
	c.set(c.env, "mode_buffs", true)
	c.set(c.env, "mode_combat", true)
end
local function exerts(name, change, more)
	for _, by in ipairs({ "skill", "main hand", "both hands" }) do
		exert(name .. " of the " .. by, function(c)
			strike(c, by)
			change(c, by)
		end, more and copyTable(more, true))
	end
end
local function atMost(c) flag(c, "Condition:WarcryMaxHit") end
-- A warcry skill of the actor
local function cry(c, name, uses)
	local mods = new("ModList"):ModList(c.actor.modDB)
	mods.actor = c.actor
	local cfg = { flags = 0, keywordFlags = K.Warcry, skillName = name, skillCond = {}, skillTypes = { [SkillType.Warcry] = true } }
	local skill = { skillTypes = cfg.skillTypes, skillCfg = cfg, skillModList = mods, skillFlags = { warcry = true }, actor = c.actor,
		skillData = { cooldown = 6.5 + #name / 10, duration = 3.3, storedUses = uses }, activeEffect = { grantedEffect = { name = name, castTime = 0.8 }, statSet = { skillFlags = {} }, grantedEffectLevel = {} } }
	local own = { mods = mods, skill = skill }
	for i, stat in ipairs({ "CooldownRecovery", "Duration", "WarcrySpeed", "AdditionalCooldownUses" }) do
		mod(own, stat, "BASE", 0.5 * i, "Tree:1", 0, K.Warcry)
		mod(own, stat, "INC", 7 * i, "Tree:2", 0, K.Warcry)
		mod(own, stat, "INC", 90 * i, "Tree:3", F.Attack)
	end
	mod(own, "WarcrySpeed", "INC", 3 * #name, "Tree:4", 0, K.Warcry)
	local list = { skill }
	for i, other in ipairs(c.actor.activeSkillList) do list[i + 1] = other end
	c.set(c.actor, "activeSkillList", list)
	return skill
end
local function cries(c, uses)
	for i, name in ipairs({ "Ancestral", "Infernal", "Seismic" }) do
		cry(c, name .. " Cry", uses)
		c.env.modDB:NewMod(("Num%s"):format(({ "AncestralExerts", "InfernalEmpowers", "SeismicExerts" })[i]), "BASE", 2 * i + 1, "Tree:1")
	end
	c.env.modDB:NewMod("SeismicMoreAoE", "BASE", 47, "Tree:1")
	global(c, "InfernalExtraFireDamage", "BASE", 23, "Tree:1")
end
exerts("no exerts", function() end)
for _, uses in ipairs({ 0, 1, 3 }) do
	exerts("warcries with uses " .. uses, function(c) cries(c, uses > 0 and uses or nil) end)
	exerts("warcries at most with uses " .. uses, function(c)
		cries(c, uses > 0 and uses or nil)
		atMost(c)
	end)
end
-- Attacks that are too fast for a warcry to empower all of them
for i, time in ipairs({ 0.37, 0.53, 0.71 }) do
	exerts("fast attacks with warcries " .. i, function(c)
		cries(c, i)
		c.data.timeOverride = time
	end)
end
-- Another store for the environment than for the actor, as with a minion
exerts("warcries of another environment", function(c)
	cries(c, 2)
	c.data.timeOverride = 0.53
	for i, name in ipairs({ "NumAncestralExerts", "NumInfernalEmpowers", "NumSeismicExerts", "SeismicMoreAoE", "InfernalExtraFireDamage" }) do
		c.actor.enemy.modDB:NewMod(name, "BASE", i + 1, "Tree:1")
	end
	c.set(c.env, "modDB", c.actor.enemy.modDB)
end)
exerts("fast attacks with warcries at most", function(c)
	cries(c, 1)
	c.data.timeOverride = 0.37
	atMost(c)
end)
exerts("less than one use of warcries", function(c)
	cries(c, 0.3)
	c.data.timeOverride = 9
end)
exerts("warcry with a debuff", function(c)
	cry(c, "Infernal Cry", 1).skillData.debuff = true
	c.set(c.env, "mode_effective", true)
	c.actor.enemy.modDB:NewMod("BuffExpireFaster", "MORE", -40, "Tree:1", 0, K.Warcry)
end)
exerts("slow attacks with warcries", function(c)
	cries(c, 1)
	mod(c, "Speed", "MORE", -90, "Tree:9")
end)
exerts("ancestral cry alone", function(c)
	cry(c, "Ancestral Cry", 1)
	c.env.modDB:NewMod("NumAncestralExerts", "BASE", 3, "Tree:1")
end)
exerts("warcries twice", function(c)
	cries(c, 1)
	cry(c, "Infernal Cry", 2)
end)
exerts("warcry known before", function(c)
	cries(c, 1)
	c.output.InfernalCryCalculated, c.output.GlobalWarcryUptimeRatio = true, 9
end)
exerts("warcry without fire", function(c)
	cries(c, 1)
	global(c, "InfernalExtraFireDamage", "BASE", -23, "Tree:1")
end)
for _, name in ipairs({ "MeleeSingleTarget", "Melee", "Slam" }) do
	exerts("warcries without " .. name, function(c)
		cries(c, 1)
		types(c, { [name] = false })
	end)
end
for _, name in ipairs({ "Triggered", "Retaliation" }) do
	exerts("warcries for " .. name, function(c)
		cries(c, 1)
		types(c, { [name] = true })
	end)
end
exerts("warcries without buffs", function(c)
	cries(c, 1)
	c.set(c.env, "mode_buffs", false)
end)
exert("warcry that exerts itself", function(c)
	strike(c, "skill")
	c.set(c.skill.activeEffect.grantedEffect, "name", "Infernal Cry")
	c.env.modDB:NewMod("NumInfernalEmpowers", "BASE", 2, "Tree:1")
	c.data.cooldown, c.data.duration = 6.5, 3.3
	c.data.storedUses = 2
end)
for _, name in ipairs({ "Intimidating Cry", "Rallying Cry", "Battlemage's Cry" }) do
	exert("unknown warcry " .. name, function(c)
		strike(c, "skill")
		cry(c, name, 1)
	end, { refuses = "warcry that the game lacks" })
end
exert("explosive arrow", function(c)
	strike(c, "both hands")
	c.set(c.skill.activeEffect.grantedEffect, "name", "Explosive Arrow")
	c.set(c.skill.activeEffect.grantedEffect, "explosiveArrowFunc", function() end)
end, { refuses = "Explosive Arrow" })

local function ruthless(c, count, way)
	mod(c, "RuthlessBlowMaxCount", "BASE", count, "Skill:1", c.skill.skillCfg.flags)
	c.set(c.env.configInput, "ruthlessSupportMode", way)
end
for name, way in pairs({ default = false, average = "AVERAGE", most = "MAX" }) do
	exerts("ruthless " .. name, function(c) ruthless(c, 3, way or nil) end)
	for _, uses in ipairs({ 0, 3, 4 }) do
		exerts(("ruthless %s of a mirage %d"):format(name, uses), function(c)
			ruthless(c, 3, way or nil)
			c.set(c.skill.skillCfg.skillCond, "usedByMirage", true)
			c.data.mirageUses = uses > 0 and uses or nil
		end)
	end
end
for i = 1, 4 do
	exerts("ruthless with a multiplier " .. i, function(c)
		ruthless(c, 3)
		mod(c, "RuthlessBlowStunMultiplier", "BASE", 1.7 * i, "Tree:1")
	end)
end
exerts("ruthless of another way", function(c) ruthless(c, 3, "SHADOW") end, { raises = "arithmetic on" })
exerts("no ruthless blow", function(c) ruthless(c, -c.mods:Sum("BASE", c.skill.skillCfg, "RuthlessBlowMaxCount"), "SHADOW") end)
exerts("no combat", function(c)
	ruthless(c, 3, "MAX")
	mod(c, "FistOfWarCooldown", "BASE", 3, "Tree:1")
	c.set(c.env, "mode_combat", false)
end)

local BOOSTS = {
	["fist of war"] = { FistOfWarCooldown = 2.9 },
	["fast fist of war"] = { FistOfWarCooldown = 0.01 },
	["ancestral call"] = { AncestralCallCooldown = 1.7 },
	["fist of war and ancestral call"] = { FistOfWarCooldown = 2.9, AncestralCallCooldown = 11 },
	["empowerment"] = { AncestralEmpowerment = true },
	["empowerment and fist of war"] = { AncestralEmpowerment = true, FistOfWarCooldown = 2.9 },
	["empowerment and slow fist of war"] = { AncestralEmpowerment = true, FistOfWarCooldown = 290 },
	["all boosts"] = { AncestralEmpowerment = true, FistOfWarCooldown = 290, AncestralCallCooldown = 1.7 },
}
local function boosts(c, name)
	for stat, value in pairs(BOOSTS[name]) do
		if value == true then own(c, stat) else mod(c, stat, "BASE", value, "Tree:1", c.skill.skillCfg.flags) end
	end
	-- Rows of the area that a later step reads again
	mod(c, "Damage", "INC", 5, "Tree:1", F.Attack)
end
for name in pairsSortByKey(BOOSTS) do
	exerts(name, function(c) boosts(c, name) end)
	exerts(name .. " at most", function(c)
		boosts(c, name)
		atMost(c)
	end)
end
for _, kind in ipairs({ "Vaal", "Channel" }) do
	exerts("all boosts of a skill of type " .. kind, function(c)
		boosts(c, "all boosts")
		types(c, { [kind] = true })
	end)
end
exerts("no boosts without a slam", function(c)
	boosts(c, "all boosts")
	types(c, { Slam = false })
end)
for i, time in ipairs({ 0.37, 0.53, 0.71, 0.83, 0.97 }) do
	exerts("boosts of fast attacks " .. i, function(c)
		boosts(c, "fist of war")
		c.data.timeOverride = time
		mod(c, "AncestralBoostMoreDamage", "BASE", 1.7 * i, "Tree:1")
	end)
end
-- Lua asks for these flags again behind the outputs that they depend on.
exerts("empowerment that the boosts end", function(c)
	boosts(c, "fist of war")
	mod(c, "AncestralEmpowerment", "FLAG", true, "Tree:1", 0, 0, { type = "StatThreshold", stat = "AncestralEmpowermentCombinedUptimeRatio", threshold = 0, upper = true })
end)
exerts("uptime at most once it is known", function(c)
	boosts(c, "fist of war")
	c.data.timeOverride = 0.37
	mod(c, "MaxBoostedUptimeRatio", "FLAG", true, "Tree:1", 0, 0, { type = "StatThreshold", stat = "ExertedAttackAvgDmg", threshold = 0.01 })
end)
exerts("boosts and warcries", function(c)
	boosts(c, "all boosts")
	cries(c, 3)
end)
for _, name in ipairs({ "MaxBoostedUptimeRatio", "MaxEmpoweredUptimeRatio" }) do
	exerts(name, function(c)
		own(c, name)
		boosts(c, "fist of war")
	end)
	exerts(name .. " at most", function(c)
		own(c, name)
		atMost(c)
	end)
end
exerts("uptimes known before", function(c)
	boosts(c, "fist of war")
	c.output.ExertedAttackUptimeRatio, c.output.BoostedAttackUptimeRatio = 71, 72
	c.output.ExertedAttackUptimeRatioCalculated, c.output.BoostedAttackUptimeRatioCalculated = true, true
end)

---------------------------------------------------------------------------
-- The functions of the head

-- States with room for every wrong state that shadow_offence.lua plants
for name, both in pairs({ attack = true, skill = false }) do
	heads("planted faults of an " .. name, function(c)
		if both then attack(c, true, true) else flags(c, { attack = false }) end
		mod(c, "SkillData", "LIST", { key = "shadowScaled", value = 2 }, "Skill:1", 0, 0, LIMITED)
		-- Copies that become rows of the skill
		flag(c, "PinBuildupInsteadOfHeavyStunBuildup", "FreezeBuildupInsteadOfStunBuildup")
		mod(c, "EnemyHeavyStunBuildup", "INC", 21, "Tree:1", 0, 0, COMBAT)
		mod(c, "EnemyHeavyStunBuildup", "INC", 22, "Tree:2")
		mod(c, "Damage", "MORE", 7, "Tree:3")
		mod(c, "Damage", "INC", 7, "Tree:3", 0, 0, { type = "SkillType", skillType = 9997 })
		cries(c, 3)
	end, { planted = true })
end

local function damages(c)
	local flags = c.skill.skillCfg.flags
	for i, kind in ipairs(DAMAGE) do
		for j, name in ipairs({ kind .. "Min", kind .. "Max" }) do
			mod(c, name, "BASE", 11 * i * j + 0.5, "Tree:1", flags)
			c.actor.enemy.modDB:NewMod("Self" .. name, "BASE", 3 * i * j, "Tree:1", flags)
			c.data[name] = 5 * i * j
			c.data[kind .. "Bonus" .. (j == 1 and "Min" or "Max")] = 2 * i * j
		end
		values(c, { "ShadowName", "Added" .. kind .. "Damage", kind .. "Damage", "Min" .. kind .. "Damage", "Max" .. kind .. "Damage" })
		mod(c, kind .. "Damage", "INC", 13 * i, "Tree:7")
		-- A base that baseHit wrote for the type before
		if i > 1 then
			mod(c, kind .. "Min", "BASE", 1, "Tree:8", 0, 0, { type = "PerStat", stat = DAMAGE[i - 1] .. "MinBase", div = 3 })
			mod(c, kind .. "Max", "BASE", 1, "Tree:8", 0, 0, { type = "PerStat", stat = DAMAGE[i - 1] .. "MaxBase", div = 2 })
		end
	end
	values(c, { "AddedDamage", "Damage", "ElementalDamage" })
end
-- Writes of the first sections that the damage reads. The attack is one of a projectile.
local function shoots(c)
	attack(c, true, true)
	flags(c, { projectile = true })
	for _, name in ipairs({ "skillCfg", "weapon1Cfg", "weapon2Cfg" }) do
		local cfg = c.skill[name]
		if cfg then
			c.set(cfg, "flags", bit.bor(cfg.flags, F.Attack, F.Projectile))
			c.set(cfg, "skillDist", 20)
		end
	end
	damages(c)
end
heads("damage of ramps", function(c)
	shoots(c)
	flag(c, "PointBlank", "FarShot")
end, { late = { "mod Damage" } })
heads("damage of converted strength", function(c)
	shoots(c)
	flag(c, "SpellDamageAppliesToAttacks")
	mod(c, "Damage", "INC", 17, "Strength", F.Spell)
	mod(c, "PhysicalDamage", "INC", 90, "Strength", bit.bor(F.Attack, F.Projectile))
end, { late = { "mod PhysicalDamage" } })
heads("damage of a wand with chaos", function(c)
	damages(c)
	c.data.gainPercentBaseWandDamageToSpells = 150
	for hand = 1, 2 do
		local held = weapon(c, hand, "Wand")
		held.ChaosMin, held.ChaosMax = 23, 47
	end
end, { late = { "mod ChaosMin", "mod ChaosMax" } })
local function gains(c)
	local flags = c.skill.skillCfg.flags
	for i, from in ipairs(DAMAGE) do
		for j, to in ipairs(DAMAGE) do
			mod(c, from .. "DamageAs" .. to, "BASE", (i * 5 + j * 2) % 13 - 2, "Tree:1", flags)
			mod(c, from .. "DamageGainAs" .. to, "BASE", (i * 7 + j * 3) % 11, "Tree:2")
			mod(c, "Skill" .. from .. "DamageGainAs" .. to, "BASE", (i * 3 + j * 4) % 9 - 3, "Tree:3", flags)
			if i == 1 then
				for k, name in ipairs({ "DamageAs", "DamageGainAs", "ElementalDamageAs", "ElementalDamageGainAs", "NonChaosDamageAs", "NonChaosDamageGainAs",
					"SkillDamageGainAs", "SkillElementalDamageGainAs", "SkillNonChaosDamageGainAs" }) do
					mod(c, name .. to, "BASE", (j * k) % 7 + k / 8, "Tree:4")
				end
			end
		end
	end
end
for _, by in ipairs({ "skill", "main hand", "both hands" }) do
	local function start(c)
		if by ~= "skill" then attack(c, true, by == "both hands") end
		damages(c)
	end
	heads("damage of the " .. by, start)
	heads("converted and gained damage of the " .. by, function(c)
		start(c)
		conversions(c, 1.3, 1.7)
		gains(c)
	end)
	heads("cold gains of the " .. by, function(c)
		start(c)
		gains(c)
		own(c, "DamageGainIsOnlyCold")
	end)
	heads("base multiplier of the " .. by, function(c)
		start(c)
		c.set(c.skill.activeEffect.grantedEffectLevel, "baseMultiplier", nil)
		c.data.baseMultiplier = 1.37
	end)
	heads("base multiplier of the level of the " .. by, function(c)
		start(c)
		c.set(c.skill.activeEffect.grantedEffectLevel, "baseMultiplier", 1.73)
		c.data.baseMultiplier = 1.37
	end)
	heads("unscalable damage of the " .. by, function(c)
		start(c)
		c.data.unscalableDamage, c.data.ColdMin = true, nil
	end)
end
heads("no base damage", function(c)
	for _, kind in ipairs(DAMAGE) do
		for _, name in ipairs({ "Min", "Max", "BonusMin", "BonusMax" }) do c.data[kind .. name] = nil end
	end
end)

local RESOURCES = { "Life", "Mana", "EnergyShield" }
local function leech(c)
	local flags = c.skill.skillCfg.flags
	for i, res in ipairs(RESOURCES) do
		local none = { type = "Condition", var = "No" .. res .. "LeechFromPhysicalDamage", neg = true }
		mod(c, "PhysicalDamage" .. res .. "Leech", "BASE", 3 * i, "Tree:1", flags, 0, none, COMBAT)
		mod(c, "PhysicalDamage" .. res .. "Leech", "BASE", 4 * i, "Tree:2", 0, 0, COMBAT, none)
		mod(c, "PhysicalDamage" .. res .. "Leech", "BASE", 5 * i, "Tree:3")
		global(c, "PhysicalDamage" .. res .. "Leech", "BASE", 6 * i, "Tree:4")
		-- The copy of this one takes the place of a modifier.
		global(c, "PhysicalDamage" .. res .. "Leech", "BASE", 7 * i, "Tree:5")
		global(c, "FireDamage" .. res .. "Leech", "BASE", 0.5, "Tree:5")
		global(c, "ElementalDamage" .. res .. "Leech", "BASE", 0.25, "Tree:5")
		mod(c, "Damage" .. res .. "Leech", "BASE", 0.75 * i, "Tree:6", flags)
		mod(c, "ChaosDamage" .. res .. "Leech", "BASE", 0.3 * i, "Tree:6", flags)
		mod(c, "PhysicalDamage" .. res .. "Leech", "INC", 50, "Tree:7")
		c.actor.enemy.modDB:NewMod("SelfDamage" .. res .. "Leech", "BASE", 20 * i, "Tree:1", flags)
	end
end
heads("leech", leech)
heads("leech of both hands", function(c)
	attack(c, true, true)
	leech(c)
	for _, res in ipairs(RESOURCES) do own(c, res .. "LeechBasedOnFireDamage") end
end)
for _, res in ipairs(RESOURCES) do
	for _, kind in ipairs({ "Lightning", "Fire", "Chaos", "Physical", "Elemental" }) do
		heads(("leech of %s based on %s"):format(res, kind), function(c)
			leech(c)
			own(c, ("%sLeechBasedOn%sDamage"):format(res, kind))
			-- Without it the physical modifiers count for physical damage too.
			if kind ~= "Physical" and res ~= "Mana" then flag(c, ("No%sLeechFromElementalDamage"):format(res)) end
		end)
	end
	heads("no leech from physical damage of " .. res, function(c)
		leech(c)
		c.actor.modDB.conditions["No" .. res .. "LeechFromPhysicalDamage"] = true
		mod(c, ("Condition:No%sLeechFromPhysicalDamage"):format(res), "FLAG", true, "Tree:1")
		own(c, res .. "LeechBasedOnColdDamage")
	end, { refuses = "modifier that leech changes in place" })
	heads("no leech from oppositely marked physical damage of " .. res, function(c)
		local var = "No" .. res .. "LeechFromPhysicalDamage"
		c.actor.modDB.conditions[var] = true
		mod(c, "PhysicalDamage" .. res .. "Leech", "BASE", 3, "Tree:1", 0, 0, { type = "Condition", var = var })
		mod(c, "Condition:" .. var, "FLAG", true, "Tree:1")
	end, { refuses = "modifier that leech changes in place" })
	heads("no leech from marked physical damage of " .. res, function(c)
		local none = { type = "Condition", var = "No" .. res .. "LeechFromPhysicalDamage", neg = true }
		mod(c, "PhysicalDamage" .. res .. "Leech", "BASE", 3, "Tree:1", 0, 0, none)
		mod(c, "PhysicalDamage" .. res .. "Leech", "BASE", 5, "Tree:2", 0, 0, COMBAT, none)
		mod(c, ("Condition:No%sLeechFromPhysicalDamage"):format(res), "FLAG", true, "Tree:1")
		own(c, res .. "LeechBasedOnColdDamage")
	end)
end

---------------------------------------------------------------------------
-- Section O-e. The outputs of the passes stay until the hands are combined, so most states are compared there.

local TAKEN = { "DamageTaken", "ElementalDamageTaken", "ProjectileDamageTaken", "ProjectileAttackDamageTaken", "TrapMineDamageTaken", "SelfCritChance",
	"SelfCritMultiplier", "SelfDoubleDamageChance", "Armour", "PhysicalDamageReduction", "ElementalResist", "LifeRegen", "ManaRegen", "EnergyShieldRegen",
	"SelfLifeOnHit", "SelfManaOnHit", "SelfEnergyShieldOnHit" }
local DEALT = { "CritChance", "CritMultiplier", "CritMultiplierAppliesToDegen", "DoubleDamageChance", "DoubleDamageChanceOnCrit", "TripleDamageChanceOnCrit",
	"AftershockChance", "DPS", "LuckyHitsChance", "ElementalPenetration", "ElementalPenetrationMinimum", "ChaosPenetration", "CalcArmourAsThoughDealing",
	"EnemyPhysicalDamageReduction", "PartialIgnoreEnemyPhysicalDamageReduction", "ChanceToIgnoreEnemyArmour", "DamageLifeLeechToPlayer", "SealRepeatPenalty" }
for _, kind in ipairs(DAMAGE) do
	TAKEN[#TAKEN + 1] = kind .. "DamageTaken"
	if kind ~= "Physical" then TAKEN[#TAKEN + 1] = kind .. "Resist" end
	DEALT[#DEALT + 1] = kind .. "LuckyHitsChance"
	if kind ~= "Physical" and kind ~= "Chaos" then
		DEALT[#DEALT + 1], DEALT[#DEALT + 2] = kind .. "Penetration", kind .. "PenetrationMinimum"
	end
end
for _, res in ipairs(RESOURCES) do
	for _, name in ipairs({ "Instant" .. res .. "Leech", res .. "LeechRate", res .. "LeechAmount", res .. "OnHit", res .. "OnKill" }) do DEALT[#DEALT + 1] = name end
end
local function enemy(c, name, kind, value, ...) c.actor.enemy.modDB:NewMod(name, kind, value, ...) end
-- A modifier of one hand
local function ofHand(c, hand, name, kind, value) mod(c, name, kind, value, "Tree:1", 0, 0, { type = "Condition", var = hand == 1 and "MainHandAttack" or "OffHandAttack" }) end
local function deals(c, by)
	strike(c, by)
	flags(c, { hit = true, monsterExplode = false, minion = false, projectile = false, trap = false, mine = false })
	damages(c)
	leech(c)
	values(c, DEALT)
	values(c, TAKEN, c.actor.enemy.modDB)
	-- For the queries without a cfg
	for i, name in ipairs(TAKEN) do enemy(c, name, "INC", i % 7 + 1.5, "Tree:7") end
	if by == "skill" then c.data.CritChance = 7.5 end
	for _, name in ipairs({ "showAverage", "combinesHitsWhenDualWielding", "doubleHitsWhenDualWielding", "averageBurstHits", "unscalableDamage",
		"triggerOverlapsDuration", "cannotCauseAftershock", "dpsMultiplier" }) do c.data[name] = nil end
	c.set(c.env, "mode_effective", true)
	c.set(c.env.configInput, "PvpScaling", nil)
end
local function totals(name, change, more)
	for _, by in ipairs(more and more.by or { "skill", "both hands" }) do
		combine(name .. " of the " .. by, function(c)
			deals(c, by)
			change(c, by)
		end, more and { refuses = more.refuses, raises = more.raises } or nil)
	end
end
for _, by in ipairs({ "skill", "main hand", "off hand", "both hands" }) do
	passes("damage passes of the " .. by, function(c) deals(c, by) end)
end
local ALL = { by = { "skill", "main hand", "off hand", "both hands" } }
totals("hits", function() end, ALL)
totals("hits outside of fights", function(c) c.set(c.env, "mode_effective", false) end)
totals("no hits", function(c) flags(c, { hit = false }) end)
totals("hits without fire and physical damage", function(c) flag(c, "DealNoFire", "DealNoPhysical") end)
totals("hits without buffs", function(c)
	c.set(c.env, "mode_buffs", false)
	c.set(c.env, "mode_combat", false)
end)

-- Critical strikes
totals("no critical strikes", function(c) own(c, "NeverCrit") end)
for _, count in ipairs({ 1, 3 }) do
	for _, repeatMode in ipairs({ "None", "AVERAGE", "FINAL" }) do
		totals(("critical strikes on the final repeat %s %d"):format(repeatMode, count), function(c, by)
			repeats(c, count, repeatMode)
			own(c, "SpellSkillsCannotDealCriticalStrikesExceptOnFinalRepeat", "SpellSkillsAlwaysDealCriticalStrikesOnFinalRepeat")
			c.data.CritChance = 7.5
		end, { by = { "skill" } })
	end
end
totals("no critical strike on the final repeat", function(c)
	repeats(c, 3, "FINAL")
	own(c, "SpellSkillsCannotDealCriticalStrikesExceptOnFinalRepeat")
	c.output.CritChance = nil
end, { by = { "skill" }, raises = "CritChance" })
for _, chance in ipairs({ 100, 37.5, 0 }) do
	totals("critical strikes fixed at " .. chance, function(c)
		mod(c, "CritChance", "OVERRIDE", chance, "Tree:1", c.skill.skillCfg.flags)
	end, ALL)
	totals("bifurcated critical strikes fixed at " .. chance, function(c)
		mod(c, "CritChance", "OVERRIDE", chance, "Tree:1", c.skill.skillCfg.flags)
		own(c, "BifurcateCrit")
	end)
	totals("inevitable critical strikes fixed at " .. chance, function(c)
		mod(c, "CritChance", "OVERRIDE", chance, "Tree:1", c.skill.skillCfg.flags)
		own(c, "InevitableCriticalHits")
	end)
end
totals("fixed base of critical strikes", function(c)
	mod(c, "CritChanceBase", "OVERRIDE", 11.25, "Tree:1", c.skill.skillCfg.flags)
	own(c, "BaseCritFromMainHand")
end)
totals("critical strikes of the main hand", function(c)
	weapon(c, 1, "One Hand Sword").CritChance = 8.75
	own(c, "BaseCritFromMainHand")
end)
totals("critical strikes of a main hand without a chance", function(c)
	weapon(c, 1, "One Hand Sword").CritChance = nil
	own(c, "BaseCritFromMainHand")
end, { by = { "skill" }, raises = "arithmetic" })
totals("no base of critical strikes", function(c)
	c.data.CritChance = nil
	for hand = 1, 2 do c.actor["weaponData" .. hand].CritChance = nil end
	mod(c, "CritChance", "BASE", -500, "Tree:1")
end)
totals("base of critical strikes below zero", function(c)
	mod(c, "CritChance", "BASE", -500, "Tree:1")
	c.data.CritChance = -3
end)
totals("less critical strikes than none", function(c) mod(c, "CritChance", "INC", -700, "Tree:1") end)
totals("fixed cap of critical strikes", function(c) mod(c, "CritChanceCap", "OVERRIDE", 6.125, "Tree:1") end)
totals("fixed cap of critical strikes outside of fights", function(c)
	mod(c, "CritChanceCap", "OVERRIDE", 6.125, "Tree:1")
	c.set(c.env, "mode_effective", false)
end)
totals("cap of critical strikes", function(c)
	-- Lua asks for this without a cfg.
	mod(c, "CritChanceCap", "OVERRIDE", 4, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "CritChanceCap", "BASE", -60, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "CritChance", "BASE", 90, "Tree:1")
end)
totals("lucky critical strikes", function(c) own(c, "CritChanceLucky") end)
totals("lucky critical strikes outside of fights", function(c)
	own(c, "CritChanceLucky", "BifurcateCrit", "InevitableCriticalHits")
	c.set(c.env, "mode_effective", false)
end)
totals("bifurcated critical strikes", function(c) own(c, "BifurcateCrit") end)
totals("inevitable critical strikes", function(c) own(c, "InevitableCriticalHits") end)
totals("rare inevitable critical strikes", function(c)
	own(c, "InevitableCriticalHits")
	mod(c, "CritChance", "MORE", -90, "Tree:1")
end)
totals("inevitable bifurcated critical strikes", function(c) own(c, "InevitableCriticalHits", "BifurcateCrit", "CritChanceLucky") end)
totals("no critical damage", function(c) own(c, "NoCritMultiplier") end)
totals("fixed critical damage", function(c)
	mod(c, "CritMultiplier", "OVERRIDE", 87.5, "Tree:1", c.skill.skillCfg.flags)
	own(c, "BifurcateCrit")
end)
totals("critical damage below zero", function(c) mod(c, "CritMultiplier", "BASE", -900, "Tree:1") end)
for _, name in ipairs({ "MainHandCritIsEqualToParent", "MainHandCritIsEqualToPartyMember", "AttackCritIsEqualToParentMainHand" }) do
	totals("critical strikes by " .. name, function(c)
		own(c, name)
		-- Only for Lua, which would raise without these
		local weapon = { output = {}, weaponData1 = { CritChance = 5 } }
		c.set(c.actor, "parent", weapon)
		c.set(c.actor, "partyMembers", weapon)
	end, { by = { "skill" }, refuses = "crit chance of the parent or the party" })
end

-- Double damage, aftershocks and culling
totals("triple damage", function(c) values(c, { "TripleDamageChance" }) end)
totals("double and triple damage above the limit", function(c)
	mod(c, "TripleDamageChance", "BASE", 230, "Tree:1")
	mod(c, "DoubleDamageChance", "BASE", 170, "Tree:1")
	mod(c, "DoubleDamageChanceOnCrit", "BASE", 170, "Tree:1")
	mod(c, "TripleDamageChanceOnCrit", "BASE", 170, "Tree:1")
end)
totals("double damage above the limit", function(c) mod(c, "DoubleDamageChance", "BASE", 170, "Tree:1") end)
totals("hits with a time of their own", function(c) c.data.hitTimeOverride = 0.37 end, ALL)
totals("double damage by a warcry", function(c) c.output.IntimidatingUpTimeRatio = 40 end, { by = { "skill" }, refuses = "warcry that the game lacks" })
totals("no aftershocks", function(c) c.data.cannotCauseAftershock = true end)
totals("no slam", function(c) types(c, { Slam = false }) end)
totals("multiplied damage", function(c) c.data.dpsMultiplier = 1.375 end)
for _, without in ipairs({ "nothing", "rate", "duration", "flag" }) do
	totals("overlaps without " .. without, function(c)
		c.data.triggerOverlapsDuration = without ~= "flag" or nil
		c.data.triggerRate = without ~= "rate" and 2.3 or nil
		c.data.duration = without ~= "duration" and 3.1 or nil
	end, { by = { "skill" } })
end
for _, rarity in ipairs({ "Normal", "RareOrUnique", "Unique" }) do
	totals("culling of " .. rarity, function(c)
		own(c, "CritCanCull", "CanCull")
		values(c, { "CullPercent" })
		-- The default enemy is a unique boss
		for _, name in ipairs({ "Condition:RareOrUnique", "Condition:Unique" }) do c.set(c.actor.enemy.modDB.mods, name, nil) end
		if rarity ~= "Normal" then enemy(c, "Condition:RareOrUnique", "FLAG", true, "Config") end
		if rarity == "Unique" then enemy(c, "Condition:Unique", "FLAG", true, "Config") end
		enemy(c, "LifeReservationPercent", "BASE", 17, "Config")
		enemy(c, "LifeReservationPercent", "BASE", 31, "Config", c.skill.skillCfg.flags)
	end)
end
totals("culling by critical strikes", function(c) own(c, "CritCanCull") end)
totals("fixed culling", function(c)
	mod(c, "CriticalCullPercent", "OVERRIDE", 23, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "CullPercent", "OVERRIDE", 9, "Tree:1", c.skill.skillCfg.flags)
	mod(c, "CullPercent", "INC", 12, "Tree:1", c.skill.skillCfg.flags)
end)
totals("culling without hits", function(c)
	own(c, "CritCanCull", "CanCull")
	flags(c, { fakeHit = true })
end)
totals("culling by sure critical strikes", function(c)
	own(c, "CritCanCull")
	mod(c, "CritChance", "OVERRIDE", 100, "Tree:1")
end)

-- Damage of a hit
totals("the most of warcries", function(c)
	cries(c, 1)
	atMost(c)
end)
-- With a cfg, the ramp of a flag raises an error. The hits ask for this flag without one.
totals("a flag for the most of warcries that needs no cfg", function(c)
	c.set(c.skill.skillCfg, "skillDist", 30)
	mod(c, "Condition:WarcryMaxHit", "FLAG", true, "Tree:1", 0, 0, { type = "DistanceRamp", ramp = { { 10, 0.5 }, { 70, 1.5 } } })
end)
totals("warcries", function(c) cries(c, 1) end)
totals("unscalable hits", function(c) c.data.unscalableDamage = true end)
for _, name in ipairs({ "LuckyHits", "LightningNoCritLucky", "CritLucky", "ElementalLuckHits" }) do totals("lucky by " .. name, function(c) own(c, name) end) end
-- The cfg of the skill has no hand.
for _, name in ipairs({ "LuckyHits", "LightningNoCritLucky", "CritLucky", "ElementalLuckHits" }) do
	totals("lucky hand by " .. name, function(c) mod(c, name, "FLAG", true, "Tree:1", 0, 0, { type = "Condition", var = "MainHandAttack" }) end, { by = { "both hands" } })
end
totals("chance of a lucky hand", function(c) mod(c, "LuckyHitsChance", "BASE", 35, "Tree:1", 0, 0, { type = "Condition", var = "OffHandAttack" }) end, { by = { "both hands" } })
totals("surely lucky", function(c) mod(c, "LuckyHitsChance", "BASE", 300, "Tree:1") end)
totals("converted and gained damage", function(c)
	conversions(c, 1.3, 1.7)
	gains(c)
end)
totals("gains of the hands", function(c)
	for hand = 1, 2 do ofHand(c, hand, "DamageGainAsCold", "BASE", 13 * hand) end
end, { by = { "both hands" } })
totals("damage only from gains of the skill", function(c, by)
	gains(c)
	own(c, "DamageGainIsOnlyCold")
end)
for _, chance in ipairs({ 0.3, 1, 4, -2 }) do
	totals("resistances inverted by " .. chance, function(c) mod(c, "HitsInvertEleResChance", "CHANCE", chance, "Tree:1", c.skill.skillCfg.flags) end)
end
totals("no elemental penetration", function(c) own(c, "CannotElePenIgnore") end)
totals("only negative elemental resistances", function(c) global(c, "IgnoreNonNegativeEleRes", "FLAG", true, "Tree:1", c.skill.skillCfg.flags) end)
totals("only negative elemental resistances below zero", function(c)
	global(c, "IgnoreNonNegativeEleRes", "FLAG", true, "Tree:1")
	mod(c, "HitsInvertEleResChance", "CHANCE", 0.4, "Tree:1")
	enemy(c, "ColdResist", "BASE", -90, "Config")
end)
totals("damage with every flag of elemental resistances", function(c)
	global(c, "IgnoreNonNegativeEleRes", "FLAG", true, "Tree:1")
	own(c, "CannotElePenIgnore", "IgnoreElementalResistances")
	mod(c, "HitsInvertEleResChance", "CHANCE", 0.4, "Tree:1")
end)
for i, set in ipairs({ { projectile = true }, { trap = true }, { mine = true }, { projectile = true, trap = true, mine = true } }) do
	totals("damage of a way " .. i, function(c)
		flags(c, set)
		if set.trap then c.data.showAverage, c.data.cooldown = true, nil end
	end)
end
totals("resistances ignored", function(c) own(c, "IgnoreElementalResistances", "IgnoreChaosResistance") end)
totals("one resistance ignored", function(c)
	own(c, "IgnoreFireResistance")
	enemy(c, "SelfIgnoreColdResistance", "FLAG", true, "Tree:1")
	enemy(c, "SelfIgnoreChaosResistance", "FLAG", true, "Tree:1")
end)
totals("fixed resistances", function(c)
	enemy(c, "ColdResist", "OVERRIDE", 33, "Tree:1", c.skill.skillCfg.flags)
	enemy(c, "ChaosResist", "OVERRIDE", 990, "Tree:1", c.skill.skillCfg.flags)
	enemy(c, "FireResist", "OVERRIDE", -990, "Tree:1", c.skill.skillCfg.flags)
end)
totals("resistances less than none", function(c) enemy(c, "ElementalResist", "INC", -900, "Tree:1") end)
for _, fixed in ipairs({ true, false }) do
	for _, most in ipairs({ 50, 81.5, 200 }) do
		totals(("highest resistances %d %s"):format(most, tostring(fixed)), function(c)
			for _, kind in ipairs({ "Lightning", "Cold", "Fire", "Chaos" }) do
				c.set(c.env.configInput, "enemy" .. kind .. "Resist", most)
				enemy(c, kind .. "Resist", "BASE", 500, "Config")
			end
			if fixed then enemy(c, "DoNotChangeMaxResFromConfig", "FLAG", true, "Config") end
		end, { by = { "skill" } })
	end
end
totals("resistances of the player", function(c)
	for i, kind in ipairs({ "Lightning", "Cold", "Fire", "Chaos" }) do
		c.env.modDB:NewMod("Enemy" .. kind .. "ResistEqualToYours", "FLAG", true, "Tree:1")
		c.set(c.env.player.output, kind .. "Resist", 13 * i + 0.5)
	end
end)
for i, kind in ipairs({ "Lightning", "Cold", "Fire", "Chaos" }) do
	totals("resistance of a party member " .. i, function(c)
		local party = c.env.partyMembers.modDB
		c.set(c.env.partyMembers, "output", { [kind .. "Resist"] = 21 })
		c.set(party, "Flag", function(self, cfg, ...)
			return ... == "Enemy" .. kind .. "ResistEqualToYours" or getmetatable(party).__index.Flag(self, cfg, ...)
		end)
	end, { by = { "skill" }, refuses = "resistance of a party member" })
end
for _, names in ipairs({ { "ChaosDamageUsesLowestResistance" }, { "ChaosDamageUsesHighestResistance" }, { "ElementalDamageUsesLowestResistance" },
	{ "ElementalDamageUsesLowestResistance", "ChaosDamageUsesHighestResistance" }, { "ElementalDamageUsesLowestResistance", "ChaosDamageUsesLowestResistance" } }) do
	for _, way in ipairs({ "", " in order", " without cold", " in reverse" }) do
		totals("damage by " .. table.concat(names, " and ") .. way, function(c, by)
			own(c, unpack(names))
			for i, kind in ipairs({ "Lightning", "Cold", "Fire", "Chaos" }) do
				if way == " in order" then enemy(c, kind .. "Resist", "OVERRIDE", 11 * i, "Config") end
				-- Another order for each hand
				if by == "both hands" then
					enemy(c, kind .. "Resist", "OVERRIDE", 11 * i, "Config", 0, 0, { type = "Condition", var = "MainHandAttack" })
					enemy(c, kind .. "Resist", "OVERRIDE", 60 - 11 * i, "Config", 0, 0, { type = "Condition", var = "OffHandAttack" })
				end
				if way == " in reverse" then enemy(c, kind .. "Resist", "OVERRIDE", 60 - 11 * i, "Config") end
			end
			if way == " without cold" then
				own(c, "IgnoreColdResistance")
				enemy(c, "ColdResist", "OVERRIDE", (names[2] or names[1]):find("Lowest") and -50 or 74, "Config")
			end
		end, { by = way == "" and { "skill", "both hands" } or { "skill" } })
	end
end

-- Armour of the enemy
local function armoured(c)
	mod(c, "PhysicalMin", "BASE", 900, "Tree:9")
	mod(c, "PhysicalMax", "BASE", 1900, "Tree:9")
	enemy(c, "Armour", "BASE", 2500, "Config")
	-- Between its limits
	enemy(c, "PhysicalDamageReduction", "BASE", -30, "Tree:9")
end
totals("armour", armoured)
totals("no armour", function(c)
	armoured(c)
	enemy(c, "Armour", "OVERRIDE", 0, "Config")
end)
totals("fixed armour", function(c)
	armoured(c)
	enemy(c, "Armour", "OVERRIDE", 4321, "Config")
end)
totals("armour below zero", function(c)
	armoured(c)
	enemy(c, "Armour", "BASE", -30000, "Tree:9")
	c.actor.modDB.conditions.CanArmourBreakBelowZero = true
end)
totals("armour below zero without the condition", function(c)
	armoured(c)
	enemy(c, "Armour", "BASE", -30000, "Tree:9")
end)
for _, fixed in ipairs({ false, 1234 }) do
	totals("broken armour " .. tostring(fixed), function(c)
		armoured(c)
		c.actor.modDB.conditions.CanArmourBreakBelowZero = true
		c.actor.enemy.modDB.conditions.ArmourBrokenBelowZeroMax = true
		if fixed then enemy(c, "Armour", "OVERRIDE", fixed, "Config") end
	end)
end
totals("armour ignored", function(c)
	armoured(c)
	own(c, "IgnoreEnemyArmour")
end)
totals("armour ignored in part", function(c)
	armoured(c)
	enemy(c, "IgnoreArmour", "BASE", 700, "Tree:1")
end)
totals("armour ignored beyond its amount", function(c)
	armoured(c)
	enemy(c, "IgnoreArmour", "BASE", 70000, "Tree:1")
end)
totals("armour always ignored", function(c)
	armoured(c)
	mod(c, "ChanceToIgnoreEnemyArmour", "BASE", 300, "Tree:1")
end)
totals("damage reduction ignored", function(c)
	armoured(c)
	own(c, "IgnoreEnemyPhysicalDamageReduction")
end)
for _, chance in ipairs({ 35, 130 }) do
	for _, mode in ipairs({ "MAX", "MIN", "AVERAGE" }) do
		totals(("damage reduction ignored by %d %s"):format(chance, mode), function(c)
			armoured(c)
			mod(c, "ChanceToIgnoreEnemyPhysicalDamageReduction", "BASE", chance, "Tree:1", c.skill.skillCfg.flags)
			c.set(c.env.configInput, "ChanceToIgnoreEnemyPhysicalDamageReductionMode", mode)
		end, { by = { "skill" } })
	end
end
for _, reduction in ipairs({ -900, 900 }) do
	totals("damage reduction of " .. reduction, function(c) enemy(c, "PhysicalDamageReduction", "BASE", reduction - 1000, "Tree:1") end)
end

-- Conditions of the damage types
for _, ignored in ipairs({ false, true }) do
	totals("elemental equilibrium " .. tostring(ignored), function(c)
		own(c, "ElementalEquilibrium")
		flag(c, "DealNoCold")
		c.set(c.env.configInput, "EEIgnoreHitDamage", ignored or nil)
		-- The leech asks for this behind the conditions.
		enemy(c, "SelfDamageLifeLeech", "BASE", 40, "Tree:9", 0, 0, { type = "Condition", var = "HitByLightningDamage" })
	end)
end
totals("elemental equilibrium without elements", function(c)
	own(c, "ElementalEquilibrium")
	flag(c, "DealNoCold", "DealNoFire", "DealNoLightning")
end)
totals("fixed highest damage", function(c) flag(c, "IsHighestDamageTypeOVERRIDE") end)
for i, kind in ipairs(DAMAGE) do totals("most damage by " .. kind, function(c) mod(c, kind .. "Damage", "MORE", 900 + i, "Tree:9") end) end

-- Leech and gains
for _, res in ipairs(RESOURCES) do
	totals("no leech of " .. res, function(c) own(c, "CannotLeech" .. res) end)
	totals("no leech of " .. res .. " from the enemy", function(c) enemy(c, "CannotLeech" .. res .. "FromSelf", "FLAG", true, "Tree:1") end)
	totals("no gain of " .. res, function(c) own(c, "CannotGain" .. res) end)
	totals("instant leech of " .. res, function(c) mod(c, "Instant" .. res .. "Leech", "BASE", 100, "Tree:1") end, ALL)
	totals("slow leech of " .. res, function(c) mod(c, res .. "LeechRate", "MORE", -100, "Tree:1") end)
	totals("less instant leech than none of " .. res, function(c) mod(c, "Instant" .. res .. "Leech", "BASE", -500, "Tree:1") end)
	totals("less leech than none of " .. res, function(c) mod(c, res .. "LeechAmount", "INC", -900, "Tree:1") end)
	totals("no critical leech of " .. res, function(c)
		mod(c, "FireDamage" .. res .. "Leech", "BASE", 11, "Tree:9", 0, 0, { type = "Condition", var = "CriticalStrike", neg = true })
		mod(c, "ColdDamage" .. res .. "Leech", "BASE", 17, "Tree:9", 0, 0, { type = "Condition", var = "CriticalStrike" })
	end)
	totals("only critical leech of " .. res, function(c)
		mod(c, "CannotLeech" .. res, "FLAG", true, "Tree:1", 0, 0, { type = "Condition", var = "CriticalStrike", neg = true })
	end)
	-- The strike with one of them instant takes the duration of the other.
	combine("instant leech of one hand for " .. res, function(c)
		deals(c, "both hands")
		mod(c, "Instant" .. res .. "Leech", "BASE", -200, "Tree:9")
		ofHand(c, 1, "Instant" .. res .. "Leech", "BASE", 900)
	end)
end
totals("leech of the player only", function(c)
	local mods = c.actor.enemy.modDB.mods
	for _, res in ipairs(RESOURCES) do mods["SelfDamage" .. res .. "Leech"] = nil end
end)
totals("leech without life outside of leech", function(c) own(c, "CannotRecoverLifeOutsideLeech") end)
totals("hits without damage", function(c) flags(c, { fakeHit = true }) end)
totals("leech of a totem", function(c) flags(c, { totem = true }) c.set(c.skill, "skillTotemId", 1) c.data.totemLevel = 63 end, { by = { "skill" } })
totals("leech of a totem that cannot leech", function(c)
	flags(c, { totem = true })
	c.set(c.skill, "skillTotemId", 1)
	c.data.totemLevel = 63
	own(c, "CannotLeechLife", "GhostReaver")
end, { by = { "skill" } })
totals("leech of life as energy shield", function(c) flag(c, "GhostReaver") end)
totals("no leech of life as energy shield", function(c)
	flag(c, "GhostReaver")
	own(c, "CannotLeechLife")
end)
for _, crit in ipairs({ 0, 40, 100 }) do
	totals("leech only by critical strikes at " .. crit, function(c)
		mod(c, "CritChance", "OVERRIDE", crit, "Tree:1")
		own(c, "ShadowFlag")
		for _, kind in ipairs({ "Fire", "Cold" }) do mod(c, "Deal" .. "No" .. kind, "FLAG", true, "Tree:1") end
	end)
end
totals("leech of mana as energy shield", function(c)
	own(c, "ManaLeechRecoversEnergyShield")
	mod(c, "InstantEnergyShieldLeech", "BASE", 20, "Tree:1")
end)
totals("instant leech of mana as energy shield", function(c)
	own(c, "ManaLeechRecoversEnergyShield")
	mod(c, "InstantManaLeech", "BASE", 90, "Tree:1")
end)
totals("damage above the limit of leech", function(c)
	mod(c, "PhysicalMin", "BASE", 90000, "Tree:9")
	mod(c, "PhysicalMax", "BASE", 190000, "Tree:9")
end)
for _, showAverage in ipairs({ false, true }) do
	for _, way in ipairs({ "alternating", "combinesHitsWhenDualWielding", "doubleHitsWhenDualWielding" }) do
		for _, strong in ipairs({ "weak", "strong", "off hand", "slow", "main hand only" }) do
			combine(("%s hands %s %s"):format(strong, way, tostring(showAverage)), function(c)
				deals(c, "both hands")
				c.data.showAverage = showAverage or nil
				if way ~= "alternating" then c.data[way] = true end
				if strong == "strong" then
					mod(c, "PhysicalMin", "BASE", 90000, "Tree:9")
					mod(c, "PhysicalMax", "BASE", 190000, "Tree:9")
				elseif strong == "off hand" then ofHand(c, 1, "Damage", "MORE", -60)
				elseif strong == "slow" then
					noCooldown(c)
					mod(c, "Speed", "MORE", -99, "Tree:9")
				elseif strong == "main hand only" then
					for _, res in ipairs(RESOURCES) do ofHand(c, 2, "CannotLeech" .. res, "FLAG", true) end
				end
			end)
		end
	end
	-- The hand that leeches longer and has more leeches at once is the off hand, or the other one has no damage.
	for _, way in ipairs({ "alternating", "combinesHitsWhenDualWielding", "doubleHitsWhenDualWielding" }) do
		for _, only in ipairs({ "longer off hand", "no damage of the off hand", "no damage of the main hand" }) do
			combine(("%s %s %s"):format(only, way, tostring(showAverage)), function(c)
				deals(c, "both hands")
				c.data.showAverage = showAverage or nil
				if way ~= "alternating" then c.data[way] = true end
				if only == "longer off hand" then
					for _, res in ipairs(RESOURCES) do ofHand(c, 2, res .. "LeechRate", "MORE", -80) end
				else
					mod(c, "PhysicalMin", "BASE", 90000, "Tree:9")
					mod(c, "PhysicalMax", "BASE", 190000, "Tree:9")
					ofHand(c, only:find("off") and 2 or 1, "Damage", "MORE", -100)
				end
			end)
		end
	end
	totals("average of leech " .. tostring(showAverage), function(c) c.data.showAverage = showAverage or nil end, ALL)
end
totals("leech of one hand that is empty", function(c)
	flags(c, { weapon1Attack = false, weapon2Attack = true })
	mod(c, "LifeLeechRate", "INC", 40, "Tree:9")
end, { by = { "off hand" } })
totals("only instant leech of life", function(c) flag(c, "UnaffectedByNonInstantLifeLeech") end)
totals("leech of life on full life", function(c) flag(c, "ImmortalAmbition") end)
totals("only instant leech of life on full life", function(c) flag(c, "ImmortalAmbition", "UnaffectedByNonInstantLifeLeech") end)
for _, value in ipairs({ 0.25, 1.75 }) do
	totals("recovery of leech " .. value, function(c)
		for i, res in ipairs(RESOURCES) do c.output[res .. "RecoveryRateMod"] = value + i / 8 end
	end)
end
totals("leech of an enemy without a level", function(c) c.set(c.env.data, "monsterLeechResistanceTable", {}) end, { by = { "skill" }, raises = "arithmetic" })
totals("no rate of recovery", function(c) for _, res in ipairs(RESOURCES) do c.output[res .. "RecoveryRateMod"] = nil end end)

-- The averages and what is made of them
for _, chance in ipairs({ 35, false }) do
	totals("explosion with a chance " .. tostring(chance), function(c)
		c.output.ExplodeChance = chance or nil
		flags(c, { monsterExplode = true })
		c.set(c.skill.activeEffect.statSet, "skillFlags", c.flags)
		c.data.hitChanceIsExplodeChance = chance or nil
		c.data.corpseExplosionLifeMultiplier = 0.06
		corpse(c, 63)
	end, { by = { "skill" } })
end
totals("explosion without a chance", function(c)
	flags(c, { monsterExplode = true })
	c.data.hitChanceIsExplodeChance = true
end, { by = { "skill" }, raises = "arithmetic" })
totals("damage to players", function(c) c.set(c.env.configInput, "PvpScaling", true) end, { by = { "skill" }, refuses = "PvP damage" })
for _, grenade in ipairs({ true, false }) do
	totals("hits of a crossbow " .. tostring(grenade), function(c)
		types(c, { CrossbowSkill = true, Grenade = grenade })
		c.data.showAverage = true
		for hand = 1, 2 do c.actor["weaponData" .. hand].ReloadTime = 0.85 + hand / 8 end
	end, { by = { "main hand", "both hands" } })
end
for _, name in ipairs({ "averageBurstHits", "doubleHitsWhenDualWielding", "both" }) do
	totals("burst of " .. name, function(c)
		if name ~= "doubleHitsWhenDualWielding" then c.data.averageBurstHits = 2.5 end
		if name ~= "averageBurstHits" then c.data.doubleHitsWhenDualWielding = true end
	end, ALL)
end
totals("burst of repeated hits", function(c, by)
	local one, two = c.flags.weapon1Attack, c.flags.weapon2Attack
	repeats(c, 3, "FINAL")
	flags(c, { weapon1Attack = one, weapon2Attack = two })
end)
for _, name in ipairs({ "DamageSeal", "AreaSeal", "NoRepeatBonuses" }) do
	totals("burst with seals " .. name, function(c)
		seals(c, name == "AreaSeal" and "AreaSeal" or "DamageSeal")
		c.data.averageBurstHits = 2.5
		flags(c, { attack = false })
		if name == "NoRepeatBonuses" then flag(c, name) end
	end, { by = { "skill" } })
end
-- The number of hits that the seals of O-a leave
totals("burst with an earlier number of hits", function(c) c.output.AverageBurstHits = 3.5 end)
totals("minions", function(c) minionSkill(c, "ActiveShadowLimit") values(c, { "MinionPerCastCount" }) end, { by = { "skill" } })

for _, kind in ipairs({ "Fire", "Elemental" }) do
	totals("leech based on " .. kind, function(c)
		for _, res in ipairs(RESOURCES) do own(c, ("%sLeechBasedOn%sDamage"):format(res, kind)) end
	end)
end
-- The time of both hands reads the limit that the hand wrote.
totals("limited hits with a multiplier of the time", function(c) c.data.maxHitRatePerEnemy, c.data.hitTimeMultiplier = 0.66, 1.9 end, { by = { "main hand" } })

-- What the checks of made states have to report
case("refusal that Rust does not give", function() end, { refuses = "Shadow", misses = "no refusal, but nil" })
main("error that Rust does not share", function(c) c.set(c.mods, "More", function() error("SHADOW ERROR") end) end,
	{ raises = "SHADOW ERROR", misses = "Lua raises and Rust does not refuse" })
return cases
