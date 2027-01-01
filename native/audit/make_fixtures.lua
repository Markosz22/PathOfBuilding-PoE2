-- Synthetic fixture builds, made through PoB itself so items, gems and nodes are real for this version.
-- make_fixtures.py runs it once per fixture with the recipe name and writes native/audit/fixtures/<name>.xml.
-- No recipe reads a user's build. Every item mod line must parse, every gem and node must exist.
local name = ...
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
arg = {}
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
dofile("HeadlessWrapper.lua")
main.disableDevAutoSave = true

local function frame()
	build.buildFlag = true
	runCallback("OnFrame")
	assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
end

local function class(className, ascendancy)
	local spec = build.spec
	for id, cls in pairs(spec.tree.classes) do
		if cls.name == className then
			spec:SelectClass(id)
			if ascendancy then
				for ascendId, asc in pairs(cls.classes) do
					if asc.name == ascendancy then spec:SelectAscendClass(ascendId) return end
				end
				error("No ascendancy " .. ascendancy)
			end
			return
		end
	end
	error("No class " .. className)
end

-- Allocate a node and its path by name. Names that occur more than once need an id.
local function alloc(nodeName)
	local found
	for _, node in pairs(build.spec.nodes) do
		if node.dn == nodeName and (not node.ascendancyName or node.ascendancyName == build.spec.curAscendClassName) then
			assert(not found, "Node name " .. nodeName .. " is not unique")
			found = node
		end
	end
	assert(found, "No node " .. nodeName)
	if not found.alloc then
		assert(found.path or found.ascendancyName, "No path to " .. nodeName)
		build.spec:AllocNode(found)
	end
	assert(found.alloc, "Could not allocate " .. nodeName)
	build.spec:AddUndoState()
end

-- A socket group. Lines as in a pasted group: "Name level/quality  count", optionally "Slot: ...".
local function gems(text, full)
	local before = #build.skillsTab.socketGroupList
	build.skillsTab:PasteSocketGroup(text)
	local group = assert(build.skillsTab.socketGroupList[before + 1], "Group not added: " .. text)
	local expected = 0
	for line in text:gmatch("[^\n]+") do
		if line:match("%d+/%d+") then expected = expected + 1 end
	end
	assert(#group.gemList == expected, "Missing gem in " .. text)
	for _, gem in ipairs(group.gemList) do
		assert(gem.gemData, "Unknown gem " .. tostring(gem.nameSpec))
	end
	group.includeInFullDPS = full ~= false
	return before + 1
end

local function item(slotName, lines)
	local text = table.concat(lines, "\n")
	local new = new("Item"):Item(text)
	assert(new.base, "Unknown base in " .. text)
	for _, line in ipairs(new.explicitModLines) do
		assert(not line.extra, "Mod line does not parse: " .. line.line)
	end
	build.itemsTab:AddItem(new, true)
	local slot = assert(build.itemsTab.slots[slotName], "No slot " .. slotName)
	slot:SetSelItemId(new.id)
	if slotName:match("^Flask") or slotName:match("^Charm") then slot.active = true end
	build.itemsTab:PopulateSlots()
	return new
end

local function rare(base, ...)
	return { "Rarity: RARE", "Fixture " .. base, base, "--------", "Item Level: 80", "--------", ... }
end

-- Configuration inputs. customMods goes into the first custom modifier block, and every line must parse.
local function config(values)
	local configTab = build.configTab
	for key, value in pairs(values) do
		if key == "customMods" then
			for line in value:gmatch("[^\n]+") do
				local mods, extra = modLib.parseMod(line)
				assert(mods and #mods > 0 and not extra, "Custom mod does not parse: " .. line)
			end
			configTab.configSets[configTab.activeConfigSetId].customModsList[1].text = value
		else
			configTab.input[key] = value
		end
	end
	configTab:BuildModList()
end

local recipes = { }

-- D-a reservation and costs, P-a curse limit, X exposure.
-- Blasphemy reserves Spirit for an aura curse, two more curses exceed the limit that Whispers of Doom raises,
-- Blood Magic turns costs into Life, a shield adds block, and two exposure supports put exposure on the enemy.
recipes.Reservation = function()
	class("Witch")
	alloc("Blood Magic")
	alloc("Whispers of Doom")
	item("Weapon 1", rare("Rattling Sceptre", "+40 to maximum Mana", "20% increased Spell Damage"))
	item("Weapon 2", rare("Splintered Tower Shield", "+30 to maximum Life", "+10% to Fire Resistance"))
	item("Body Armour", rare("Fur Plate", "+50 to maximum Life"))
	item("Amulet", rare("Amber Amulet", "+40 to Spirit"))
	local mainGroup = gems("Spark 20/0  1\nFire Exposure 20/0  1\nLightning Exposure 20/0  1")
	gems("Blasphemy 20/0  1\nDespair 20/0  1", false)
	gems("Herald of Ice 20/0  1", false)
	gems("Elemental Weakness 20/0  1", false)
	gems("Enfeeble 20/0  1", false)
	build.mainSocketGroup = mainGroup
end

-- D-a: skills reserve Life instead of Mana, Atziri's Communion turns Archmage's Spirit into a percentage of
-- Life, and maximum Fire Resistance also applies to the other maximum elemental resistances.
recipes.LifeReservation = function()
	class("Witch")
	item("Weapon 1", rare("Rattling Sceptre", "+40 to maximum Mana"))
	item("Body Armour", rare("Fur Plate", "+80 to maximum Life", "+20% to Fire Resistance"))
	config({ customMods = "Skills reserve Life instead of Mana\n+3% to Maximum Fire Resistance\n" ..
		"Modifiers to Maximum Fire Resistance also apply to Maximum Cold and Lightning Resistances" })
	build.mainSocketGroup = gems("Spark 20/0  1")
	gems("Archmage 20/0  1\nAtziri's Communion 20/0  1", false)
end

-- D-a and D-b defence conversion: Iron Reflexes turns Evasion into Armour, Scarred Faith recoups prevented
-- physical damage as Energy Shield, gear mixes Armour, Evasion and Energy Shield, and the resistance cap follows
-- the highest maximum. Attacks always hit, and prevented physical damage regenerates Life.
recipes.ArmourRecoup = function()
	class("Warrior")
	alloc("Iron Reflexes")
	alloc("Scarred Faith")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	item("Body Armour", rare("Chain Mail", "+60 to maximum Life", "30% increased Armour and Evasion"))
	item("Helmet", rare("Felt Cap", "+40 to Evasion Rating", "+2% to maximum Fire Resistance"))
	item("Gloves", rare("Rope Cuffs", "+20 to maximum Energy Shield", "+30% to Cold Resistance"))
	item("Boots", rare("Mail Sabatons", "+30% to Fire Resistance", "+25% to Lightning Resistance", "+13% to Chaos Resistance"))
	config({ conditionBeenHitRecently = true,
		customMods = "Elemental Resistances are capped by your highest Maximum Elemental Resistance instead\n" ..
			"Convert 2% of maximum Life to twice as much Armour per 1% Chaos Resistance above 0%\n" ..
			"Modifiers to Fire Resistance also apply to Cold and Lightning Resistances at 50% of their value\n" ..
			"Gain Deflection Rating equal to 20% of Armour\n" ..
			"Cannot Evade Enemy Attacks\n" ..
			"10% of Physical Damage prevented from Hits in the past 4 seconds is Regenerated as Life per second" })
	build.mainSocketGroup = gems("Boneshatter 20/0  1")
end

-- D-c recovery: Eternal Youth recharges Life, Arcane Surge, regeneration, recoup and leech.
recipes.Recovery = function()
	class("Sorceress")
	alloc("Eternal Youth")
	item("Weapon 1", rare("Withered Wand", "+40 to maximum Mana"))
	item("Body Armour", rare("Feathered Robe", "+60 to maximum Energy Shield", "+40 to maximum Life"))
	item("Helmet", rare("Runeforged Twig Circlet", "+30 to maximum Energy Shield", "Regenerate 10 Life per second"))
	item("Ring 1", rare("Abyssal Signet", "10% of Damage taken Recouped as Life", "+30 to maximum Mana"))
	item("Belt", rare("Golden Obi", "20% increased Energy Shield Recharge Rate"))
	config({ buffArcaneSurge = true, conditionBeenHitRecently = true,
		customMods = "Modifiers to Ignite Duration on you apply to all Elemental Ailments\n" ..
			"20% reduced Ignite Duration on you" })
	build.mainSocketGroup = gems("Frostbolt 20/0  1\nArcane Surge 20/0  1")
end

-- P-a buffs and charges: charges, Rage, Onslaught, Adrenaline, Fortification, Elusive, wither, broken armour,
-- blind, chill, mana burn, active flasks and a charm. A crossbow adds reloads.
recipes.ChargesBuffs = function()
	class("Mercenary")
	item("Weapon 1", rare("Tense Crossbow", "40% increased Physical Damage", "+20% to Critical Damage Bonus"))
	item("Body Armour", rare("Leather Vest", "+60 to maximum Life"))
	item("Flask 1", { "Rarity: MAGIC", "Medium Life Flask", "--------", "Item Level: 80" })
	item("Flask 2", { "Rarity: MAGIC", "Medium Mana Flask", "--------", "Item Level: 80" })
	item("Charm 1", { "Rarity: MAGIC", "Ruby Charm", "--------", "Item Level: 80" })
	config({ usePowerCharges = true, useFrenzyCharges = true, useEnduranceCharges = true,
		multiplierRage = 20, CanGainRage = true, buffOnslaught = true, conditionEnemyArmourBroken = true, buffElusive = true,
		multiplierWitheredStackCount = 5, conditionUsingFlask = true, multiplierManaBurnStacks = 3,
		customMods = "You have Adrenaline\nYou have Elusive\nYou are Blind\nYou are Chilled\n" ..
			"+10 to maximum Fortification\nYou have Fortify\n+1 to Maximum Rage" })
	build.mainSocketGroup = gems("Armour Piercing Rounds 20/0  1")
end

-- O-a, O-c, O-d and O-e with two different maces, warcries that boost and empower melee attacks, culling and a
-- random elemental gain.
recipes.DualWield = function()
	class("Warrior")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage", "+10% to Critical Hit Chance"))
	item("Weapon 2", rare("Slim Mace", "Adds 5 to 10 Fire Damage", "20% increased Attack Speed"))
	item("Body Armour", rare("Fur Plate", "+60 to maximum Life"))
	config({ customMods = "Gain 10% of Physical Damage as extra Damage of a random Element" })
	build.mainSocketGroup = gems("Boneshatter 20/0  1\nCulling Strike I 20/0  1")
	gems("Infernal Cry 20/0  1")
	gems("Seismic Cry 20/0  1")
	gems("Ancestral Cry 20/0  1")
	gems("Earthquake 20/0  1")
end

-- O-b: totem, trap, cooldown, remnants, corpses and durations, all in the full DPS.
recipes.TotemTrap = function()
	class("Mercenary")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	item("Body Armour", rare("Fur Plate", "+60 to maximum Life"))
	build.mainSocketGroup = gems("Shockwave Totem 20/0  1")
	gems("Fire Trap 20/0  1")
	gems("Frost Bomb 20/0  1")
	gems("Detonate Dead 20/0  1")
	gems("Flame Wall 20/0  1")
end

-- O-f: bleed and poison on a physical attack, freeze and shock on spells, and wall spells. P-a: wither.
recipes.Ailments = function()
	class("Huntress")
	item("Weapon 1", rare("Hardwood Spear", "40% increased Physical Damage", "Adds 3 to 6 Chaos Damage"))
	item("Body Armour", rare("Leather Vest", "+60 to maximum Life"))
	-- No impale: CalcOffence sets its chance to 0 as a legacy PoE1 ailment.
	config({ conditionEnemyBleeding = true, conditionEnemyPoisoned = true, conditionEnemyChilled = true,
		multiplierWitheredStackCount = 5, customMods = "Melee Weapon Hits inflict 2 Withered Debuffs for 4 seconds" })
	build.mainSocketGroup = gems("Rake 20/0  1\nBleed I 20/0  1\nPoison I 20/0  1")
	gems("Frostbolt 20/0  1\nFreeze 20/0  1")
	gems("Spark 20/0  1\nShock 20/0  1")
	gems("Frost Wall 20/0  1")
	gems("Flame Wall 20/0  1")
end

-- O-g and O-e: damage over time skills, inevitable crits, repeats and parry. D-b: Energy Shield becomes Ward.
recipes.DotCull = function()
	class("Witch")
	item("Weapon 1", rare("Withered Wand", "+40 to maximum Mana"))
	item("Weapon 2", rare("Leather Buckler", "+30 to maximum Life"))
	item("Body Armour", rare("Feathered Robe", "+30 to maximum Energy Shield", "20% increased Energy Shield"))
	config({ SecondsSinceInevitableCrit = 2,
		customMods = "Inevitable Critical Hits\nSpell Skills cannot deal Critical Hits except on final Repeat\n" ..
			"Increases and Reductions to Maximum Energy Shield instead apply to Ward" })
	build.mainSocketGroup = gems("Essence Drain 20/0  1")
	gems("Contagion 20/0  1")
	gems("Spark 20/0  1\nSpell Echo 20/0  1")
	-- The buckler grants Parry in a group of its own. Add it to the full DPS too.
	frame()
	for _, group in ipairs(build.skillsTab.socketGroupList) do group.includeInFullDPS = true end
end

-- E-a to E-c: Mind Over Matter with Eldritch Battery, guard, a companion that takes damage first, damage taken
-- as another type and damage over time from the enemy.
recipes.MindOverMatter = function()
	class("Sorceress")
	alloc("Mind Over Matter")
	alloc("Eldritch Battery")
	item("Weapon 1", rare("Withered Wand", "+40 to maximum Mana"))
	item("Body Armour", rare("Feathered Robe", "+80 to maximum Energy Shield", "+40 to maximum Mana"))
	item("Helmet", rare("Runeforged Twig Circlet", "+30 to maximum Energy Shield", "+30% to Fire Resistance"))
	config({ guardAmount = 200, TotalCompanionLife = 500,
		customMods = "20% of Damage from Hits is taken from your Damageable Companion's Life before you\n" ..
			"20% of Physical Damage from Hits taken as Fire Damage" })
	build.mainSocketGroup = gems("Frostbolt 20/0  1")
end

-- X triggers: a meta gem triggers a spell on critical hits. The nested environment must be refused.
recipes.CastOnCrit = function()
	class("Witch")
	item("Weapon 1", rare("Withered Wand", "+40 to maximum Mana", "+50% to Critical Hit Chance"))
	build.mainSocketGroup = gems("Cast on Critical 20/0  1\nSpark 20/0  1")
	gems("Frostbolt 20/0  1")
end

-- Minion damage that tree candidates change, with tagged and fractional rows on the allocated nodes.
recipes.MinionDamage = function()
	class("Witch")
	item("Weapon 1", rare("Rattling Sceptre", "Minions deal 20% increased Damage"))
	build.mainSocketGroup = gems("Raise Zombie 20/0  1")
	gems("Skeletal Brute 20/0  1")
end

-- D-a inputs no other fixture sets: a Herald with forced Mana reservation, a skill that costs flat Life, a
-- skill channelled past its first stage, EHP that is unlucky, Low Energy Shield and a slower enemy, on a shield
-- with block and a body armour with Evasion, Energy Shield and Runic Ward.
recipes.ForcedReservation = function()
	class("Witch")
	item("Weapon 1", rare("Wooden Club", "+40 to maximum Mana"))
	item("Weapon 2", rare("Splintered Tower Shield", "+30 to maximum Life"))
	item("Body Armour", rare("Runeforged Exquisite Vest", "+40 to maximum Energy Shield", "+60 to maximum Life"))
	config({ EHPUnluckyWorstOf = 2, conditionLowEnergyShield = true, enemySpeed = 900,
		customMods = "Mana Reservation of Herald Skills is always 45%" })
	local mainGroup = gems("Flameblast 20/0  1")
	build.skillsTab.socketGroupList[mainGroup].gemList[1].skillStageCount = 5
	gems("Herald of Ice 20/0  1", false)
	gems("Blood Rage 20/0  1", false)
	build.mainSocketGroup = mainGroup
end

-- D-a: totems that reserve Spirit, with the line of the Ancestral Bond keystone. It is ExtraSpirit tagged with
-- SkillType on the player, so the native pool pass declines this build (POOL_FALLBACKS). A custom modifier rather
-- than the keystone, so that no candidate removes the cause of the fallback.
recipes.TotemReservation = function()
	class("Warrior")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	item("Amulet", rare("Amber Amulet", "+40 to Spirit"))
	config({ customMods = "Totems reserve 75 Spirit each" })
	build.mainSocketGroup = gems("Shockwave Totem 20/0  1")
end

-- O-b and O-d: slams of two maces that a boost, warcries and ruthless blows empower, with a limit of patches
-- that caps the hit rate and a hit chance above 100%.
recipes.BoostedSlam = function()
	class("Warrior")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage", "+600 to Accuracy Rating"))
	item("Weapon 2", rare("Slim Mace", "20% increased Attack Speed"))
	item("Body Armour", rare("Fur Plate", "+60 to maximum Life"))
	config({ customMods = "Chance to Hit with Attacks can exceed 100%\nEmpowered Attacks deal 30% increased Damage\n" ..
		"Ancestrally Boosted Attacks deal 30% increased Damage\nIncreases and Reductions to Cast Speed apply to Attack Speed\n" ..
		"15% increased Cast Speed\nIncreases and Reductions to Spell damage also apply to Attacks\n30% increased Spell Damage\n" ..
		"30% of Skill Mana Costs Converted to Life Costs" })
	build.mainSocketGroup = gems("Earthquake 20/0  1\nFist of War III 1/0  1\nRuthless 1/0  1")
	gems("Seismic Cry 20/0  1", false)
	gems("Infernal Cry 20/0  1", false)
end

-- O-a, O-b and O-d: a grenade with a cooldown, stored uses and a chance to activate twice.
recipes.Grenade = function()
	class("Mercenary")
	item("Weapon 1", rare("Tense Crossbow", "40% increased Physical Damage"))
	config({ customMods = "Grenades have 20% chance to activate a second time\nGrenade Skills have +1 Cooldown Use\n" ..
		"30% increased Skill Effect Duration\n10% increased Cooldown Recovery Rate" })
	build.mainSocketGroup = gems("Explosive Grenade 20/0  1")
end

-- O-a, O-b and O-d: arrows that pierce, fork and chain, with damage by distance and by projectile speed.
recipes.BowArrows = function()
	class("Ranger")
	item("Weapon 1", rare("Crude Bow", "40% increased Physical Damage"))
	config({ customMods = "Arrows Fork\nArrows Pierce an additional Target\nProjectiles have 50% chance to Chain an additional time\n" ..
		"Projectiles deal 25% more damage at Close Range\nFar Shot\nIncreases and Reductions to Projectile Speed also apply to Damage with Bows\n" ..
		"20% increased Projectile Speed\nBow Attacks fire an additional Arrow\nYou have no Accuracy Penalty at Distance\n" ..
		"Skills Cost Life instead of Mana" })
	build.mainSocketGroup = gems("Lightning Arrow 20/0  1")
end

-- O-a and O-d: a spell that seals and repeats.
recipes.SealedSpell = function()
	class("Sorceress")
	item("Weapon 1", rare("Withered Wand", "+40 to maximum Mana", "20% increased Cast Speed"))
	config({ repeatMode = "AVERAGE" })
	build.mainSocketGroup = gems("Fireball 20/0  1\nUnleash 1/0  1\nSpell Echo 1/0  1")
end

-- O-b and O-d: a warcry as the main skill, with its cooldown and use time.
recipes.WarcrySkill = function()
	class("Warrior")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	build.mainSocketGroup = gems("Seismic Cry 20/0  1")
end

-- P-a applyEnemyModifiers: allocated nodes, custom modifiers and an active charm that modify the enemy, some with
-- the same name, before and after the first of the two calls, and curses and ailments that add enemy modifiers of
-- those names in between. Phasing decides a line with tags on the outside.
recipes.EnemyMods = function()
	class("Monk")
	alloc("Blinding Strike")
	alloc("Frantic Swings")
	alloc("Electrocution")
	alloc("Fated End")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	item("Body Armour", rare("Leather Vest", "+60 to maximum Life"))
	item("Belt", rare("Rawhide Belt", "Has 3 Charm Slots"))
	item("Charm 1", { "Rarity: MAGIC", "Ruby Charm", "--------", "Item Level: 80", "--------",
		"15% increased Blind Effect", "Enemies Ignited by you during Effect take 10% increased Damage" })
	-- Saving reads the state from the item set, not from the slot
	build.itemsTab.activeItemSet["Charm 1"].active = true
	config({ conditionUsingFlask = true, conditionEnemyIgnited = true, conditionEnemyBlinded = true,
		customMods = "10% increased Blind Effect\nNearby Enemies have an additional 5% chance to receive a Critical Hit\n" ..
			"Nearby Enemies have 20% less Accuracy Rating while you have Phasing\nYou have Phasing" })
	build.mainSocketGroup = gems("Boneshatter 20/0  1")
	gems("Vulnerability 20/0  1", false)
end

-- P-a doActorCharges and the Chill and Freeze blocks of doActorMisc: all three charges in use, one of them fewer
-- than its maximum, minimum charges, a chilled and frozen player who slows down less, and an active charm and
-- flask. Auras add to a duration and to a maximum between the two calls of doActorCharges.
-- Without Rage in the base, so that a candidate that gains it takes the Rage block, at the minimum
-- Rage. Adrenaline and Malediction append Damage rows before and after the block's.
recipes.ChargesUsed = function()
	class("Huntress")
	alloc("Fervour")
	alloc("Overflowing Power")
	alloc("Freedom of Movement")
	alloc("Slippery Ice")
	item("Weapon 1", rare("Hardwood Spear", "40% increased Physical Damage"))
	item("Body Armour", rare("Leather Vest", "+60 to maximum Life"))
	item("Belt", rare("Rawhide Belt", "Has 3 Charm Slots"))
	item("Flask 1", { "Rarity: MAGIC", "Medium Life Flask", "--------", "Item Level: 80" })
	item("Charm 1", { "Rarity: MAGIC", "Ruby Charm", "--------", "Item Level: 80" })
	-- Saving reads the state from the item set, not from the slot
	build.itemsTab.activeItemSet["Flask 1"].active = true
	build.itemsTab.activeItemSet["Charm 1"].active = true
	config({ usePowerCharges = true, useFrenzyCharges = true, useEnduranceCharges = true, overrideEnduranceCharges = 2,
		conditionUsingFlask = true, conditionChilled = true, conditionChilledEffect = 20, conditionSelfChill = true, conditionFrozen = true,
		buffAdrenaline = true,
		customMods = "+1 to Minimum Frenzy Charges\n+1 to Maximum Endurance Charges\n" ..
			"15% increased Charge Duration\n10% increased Magnitude of Chill you inflict\n" ..
			"You and Allies in your Presence have 10% increased Charge Duration\n" ..
			"You and Allies in your Presence have +1 to Maximum Power Charges\n+3 to Minimum Rage\nYou have Malediction" })
	build.mainSocketGroup = gems("Rake 20/0  1")
end

-- P-a the Rage block of doActorMisc in the base: Rage below its maximum from several nodes, so that removing one
-- keeps it, nodes that change its maximum and its loss, minimum Rage, a Rage Effect that is
-- rounded, and a node against slows with a chilled player.
recipes.RageSlows = function()
	class("Druid", "Shaman")
	alloc("Furious Wellspring")
	alloc("Bestial Rage")
	alloc("Unforgiving")
	alloc("Prolonged Fury")
	alloc("Near at Hand")
	alloc("Endurance")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	item("Body Armour", rare("Fur Plate", "+60 to maximum Life"))
	config({ multiplierRage = 34, conditionChilled = true, useEnduranceCharges = true,
		customMods = "+3 to Minimum Rage\n15% increased Rage Effect" })
	build.mainSocketGroup = gems("Boneshatter 20/0  1")
end

-- P-a candidates that the charge and Rage steps must refuse. Onslaught reads a Frenzy Charge count and whether
-- Rage is at its maximum before the boundary, so a node that changes either has another reader. The minimum Chill, after the
-- Rage block, depends on the latter too. Removing a
-- maximum Power Charge leaves none to consume above the minimum, which is another branch, and One with the
-- Storm, within reach, needs the main skill's configuration. Power Charges are converted in RageOnce.
recipes.StepRefusals = function()
	class("Monk")
	alloc("Fervour")
	alloc("Overflowing Power")
	alloc("Martial Artistry")
	-- "Rage on Hit" is the name of several nodes
	local node = build.spec.nodes[55746]
	assert(node.dn == "Rage on Hit" and node.path, "No path to Rage on Hit")
	build.spec:AllocNode(node)
	item("Weapon 1", rare("Long Quarterstaff", "40% increased Physical Damage"))
	item("Body Armour", rare("Leather Vest", "+60 to maximum Life"))
	config({ usePowerCharges = true, useFrenzyCharges = true, useEnduranceCharges = true, buffOnslaught = true,
		multiplierRage = 100,
		customMods = "10% increased Onslaught Effect per Frenzy Charge\n10% increased Onslaught Effect while at maximum Rage\n" ..
			"+3 to Minimum Power Charges\nModifiers to minimum Endurance Charges instead apply to minimum Brutal Charges\n" ..
			"+2 to Minimum Endurance Charges\nMaximum Brutal Charges is equal to Maximum Endurance Charges\n" ..
			"Gain Brutal Charges instead of Endurance Charges\nCount as having maximum number of Endurance Charges\n" ..
			"Inherent effects from having Rage are tripled\nChills from your Hits always reduce Action Speed by at least 10%\n" ..
			"20% increased Magnitude of Ailments you inflict while at maximum Rage" })
	build.mainSocketGroup = gems("Glacial Cascade 20/0  1")
end

-- P-a the Rage block with a single source of Rage, so that removing that node leaves the block: Rage at its
-- maximum, which adds a condition, and applied to spells. Power and Frenzy Charges become Absorption and Affliction
-- Charges, and the player's Chill is reversed and limited.
recipes.RageOnce = function()
	class("Warrior")
	-- "Rage on Hit" is the name of several nodes
	local node = build.spec.nodes[55746]
	assert(node.dn == "Rage on Hit" and node.path, "No path to Rage on Hit")
	build.spec:AllocNode(node)
	item("Weapon 1", rare("Rattling Sceptre", "+40 to maximum Mana"))
	item("Body Armour", rare("Fur Plate", "+60 to maximum Life"))
	config({ multiplierRage = 100, usePowerCharges = true, useFrenzyCharges = true, conditionChilled = true,
		customMods = "Rage grants Spell damage instead of Attack damage\n" ..
			"Gain Absorption Charges instead of Power Charges\nMaximum Absorption Charges is equal to Maximum Power Charges\n" ..
			"Modifiers to minimum Power Charges instead apply to minimum Absorption Charges\n+2 to Minimum Power Charges\n" ..
			"Gain Affliction Charges instead of Frenzy Charges\nMaximum Affliction Charges is equal to Maximum Frenzy Charges\n" ..
			"Modifiers to minimum Frenzy Charges instead apply to minimum Affliction Charges\n+1 to Minimum Frenzy Charges\n" ..
			"The Effect of Chill on you is Reversed\nYour Chills can Reduce Action Speed by up to a maximum of 25%" })
	build.mainSocketGroup = gems("Spark 20/0  1")
end

-- D-a block: a shield whose block chance is replaced, chances above their maximum, block against projectiles and
-- spells, doubled armour, and resistances above their maximum.
recipes.BlockCaps = function()
	class("Warrior")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	item("Weapon 2", rare("Splintered Tower Shield", "+30 to maximum Life", "30% increased Block chance"))
	item("Body Armour", rare("Chain Mail", "+60 to maximum Life"))
	config({ customMods = "Gain 35% Base Chance to Block from Equipped Shield instead of the Shield's value\n" ..
		"40% increased Block chance\n+30% to Block chance\n20% more Block chance\n+4% to maximum Block chance\n+30% chance to Block Projectile Attack Damage\n" ..
		"+20% chance to Block Spell Damage\n+5% chance to Block Projectile Spell Damage\n+2% to maximum Chance to Block Spell Damage\n" ..
		"Armour from Equipped Body Armour is doubled\n+250% to Fire Resistance\n+2% to maximum Fire Resistance\n" ..
		"Totems have +150% to all Elemental Resistances" })
	build.mainSocketGroup = gems("Boneshatter 20/0  1")
end

-- D-a block at its maximum if nothing was blocked recently, block modifiers that raise maximum resistances
-- instead, doubled armour with Iron Reflexes, and slows that are ignored or capped.
recipes.BlockRecently = function()
	class("Warrior")
	alloc("Iron Reflexes")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	item("Weapon 2", rare("Splintered Tower Shield", "+30 to maximum Life"))
	item("Body Armour", rare("Exquisite Vest", "+60 to maximum Life", "+40 to Evasion Rating"))
	config({ customMods = "You are at Maximum Chance to Block Attack Damage if you have not Blocked Recently\n" ..
		"Chance to Block Spell Damage is equal to Chance to Block Attack Damage\n" ..
		"Modifiers to Maximum Block Chance instead apply to Maximum Resistances\n+5% to maximum Block chance\n" ..
		"Armour from Equipped Body Armour is doubled\n+150% to all Elemental Resistances\n" ..
		"Your speed is unaffected by Slows\nYou cannot be Slowed to below base speed\n30% reduced Action Speed" })
	build.mainSocketGroup = gems("Boneshatter 20/0  1")
end

-- D-a reservation: Chaos Inoculation, Heralds and an aura curse with less reservation and more efficiency, a part
-- of Life that is always reserved, another threshold for Low Mana, no block and a resistance below its minimum.
recipes.InoculationReservation = function()
	class("Monk")
	alloc("Chaos Inoculation")
	item("Weapon 1", rare("Wooden Club", "+40 to maximum Mana"))
	item("Weapon 2", rare("Splintered Tower Shield", "+30 to maximum Life"))
	item("Body Armour", rare("Feathered Robe", "+60 to maximum Energy Shield"))
	item("Amulet", rare("Amber Amulet", "+60 to Spirit"))
	config({ customMods = "Persistent Buffs have 50% less Reservation\n20% increased Spirit Reservation Efficiency\n" ..
		"Reserves 15% of Life\nYou are considered on Low Mana while at 50% of maximum Mana or below instead\nCannot Block\n" ..
		"-300% to Cold Resistance" })
	build.mainSocketGroup = gems("Spark 20/0  1")
	gems("Herald of Ice 20/0  1\nDialla's Desire 1/0  1", false)
	gems("Herald of Thunder 20/0  1", false)
	gems("Blasphemy 20/0  1\nDespair 20/0  1", false)
end

-- D-b conversion between pools and defences, copied increases, deflection, dodge and suppression.
recipes.ResourceConversion = function()
	class("Sorceress")
	item("Weapon 1", rare("Withered Wand", "+40 to maximum Mana", "20% increased Mana Regeneration Rate"))
	item("Weapon 2", rare("Splintered Tower Shield", "+30 to maximum Life"))
	item("Body Armour", rare("Feathered Robe", "+60 to maximum Energy Shield", "40% increased Energy Shield"))
	item("Helmet", rare("Felt Cap", "+40 to Evasion Rating"))
	item("Boots", rare("Mail Sabatons", "20% increased Movement Speed", "+25% to Lightning Resistance"))
	config({ customMods = "Convert All Armour to Evasion Rating\n10% of Maximum Life Converted to Energy Shield\n" ..
		"Convert 50% of maximum Energy Shield to maximum Mana\nGain 13% of maximum Mana as Extra maximum Energy Shield\n" ..
		"Gain 15% of Evasion Rating as extra Armour\nGain 8% of maximum Life as Extra maximum Runic Ward\n" ..
		"Evasion Rating is increased by Uncapped Lightning Resistance\n+130% to Lightning Resistance\n" ..
		"Increases and Reductions to Mana Regeneration Rate also apply to Energy Shield Recharge Rate\n" ..
		"Increases and Reductions to Movement Speed also apply to Energy Shield Recharge Rate\n" ..
		"Increases and Reductions to Armour also apply to Energy Shield Recharge Rate at 40% of their value\n" ..
		"30% increased Armour\nGain Deflection Rating equal to 10% of Evasion Rating\nChance to Deflect is Lucky\n" ..
		"30% chance to Suppress Spell Damage\n25% chance to Dodge Attacks" })
	build.mainSocketGroup = gems("Spark 20/0  1")
end

-- D-b conversion of Energy Shield and body armour to Ward and Life, limits on the recovery of Energy Shield,
-- lucky block that prevents a part, and unlucky evasion.
recipes.WardConversion = function()
	class("Monk")
	item("Weapon 1", rare("Wooden Club", "40% increased Physical Damage"))
	item("Weapon 2", rare("Splintered Tower Shield", "+30 to maximum Life"))
	item("Body Armour", rare("Chain Mail", "+60 to maximum Life", "+50 to Evasion Rating"))
	item("Helmet", rare("Felt Cap", "+40 to maximum Energy Shield"))
	config({ customMods = "Increases and Reductions to maximum Energy Shield instead apply to Ward\n30% increased maximum Energy Shield\n" ..
		"Gain Ward instead of 30% of Armour and Evasion Rating from Equipped Body Armour\n+50 to maximum Energy Shield\n" ..
		"Gain 8% of maximum Life as Extra maximum Runic Ward\nCannot Recover Energy Shield to above Evasion Rating\n" ..
		"Armour is increased by Uncapped Fire Resistance\n+130% to Fire Resistance\nChance to Block is Lucky\n" ..
		"You take 20% of Damage from Blocked Hits\nChance to Evade is Unlucky\n20% increased Chance to Evade" })
	build.mainSocketGroup = gems("Boneshatter 20/0  1")
end

-- X exposure on all three elements, each from two skills with another magnitude, the configuration, items and an
-- ascendancy node, and nodes that change its effect or lower Resistances further. One skill has its own Exposure
-- Effect. Primal Strikes is before Oil Grenade for the player, but the enemy gets the stronger one last.
recipes.Exposures = function()
	class("Druid", "Shaman")
	alloc("Overexposure")
	alloc("Turning of the Seasons")
	item("Weapon 1", rare("Hardwood Spear", "40% increased Physical Damage", "Adds 5 to 10 Fire Damage"))
	item("Weapon 1 Swap", rare("Tense Crossbow", "40% increased Physical Damage"))
	item("Body Armour", rare("Leather Vest", "+60 to maximum Life"))
	config({ conditionEnemyFireExposure = true, conditionEnemyColdExposure = true, conditionEnemyLightningExposure = true,
		conditionEnemyShocked = true, conditionEnemyIgnited = true,
		customMods = "15% increased Fire Exposure Effect\nCold Exposure you inflict lowers Total Cold Resistance by an extra 4%\n" ..
			"Exposure you inflict applies at least -18% to the affected Resistance" })
	build.mainSocketGroup = gems("Primal Strikes 20/0  1\nPotent Exposure 20/0  1\nLightning Exposure 20/0  1")
	gems("Oil Grenade 20/0  1\nFire Exposure 20/0  1")
end

local function export()
	frame()
	frame()
	return assert(build:SaveDB("code"))
end

newBuild()
-- Not a fixture: reduced reproduction of an upstream error. A repeating spell with only this half of the
-- final repeat pair leaves CritChance nil in CalcOffence (pin line 4283), so building it fails.
recipes.ReproFinalRepeat = function()
	class("Witch")
	item("Weapon 1", rare("Withered Wand", "+40 to maximum Mana"))
	config({ customMods = "Spell Skills cannot deal Critical Hits except on final Repeat" })
	build.mainSocketGroup = gems("Comet 20/0  1\nSpell Echo 20/0  1")
end

local recipe = assert(recipes[name], "No recipe " .. tostring(name))
recipe()
return export()
