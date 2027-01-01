local log, lib = ...
main.disableDevAutoSave = true
local calcs = require("Modules.CalcBase")
local upstream = setmetatable({}, { __index = calcs })
local referenceEnv = setmetatable({ require = function(name)
	if name == "Modules.CalcBase" then return upstream end
	return require(name)
end }, { __index = _G })
for _, name in ipairs({ "CalcSetup", "Calcs" }) do
	setfenv(assert(loadstring(_G["reference"..name], "@reference/"..name..".lua")), referenceEnv)()
end
assert(rawget(upstream, "initEnv") and rawget(upstream, "getMiscCalculator"))
-- The grant scan is a PassiveSpec method. Take it from the pin as well.
local upstreamSpec = {}
setfenv(assert(loadstring(referencePassiveSpec, "@reference/PassiveSpec.lua")), setmetatable({
	newClass = function(name)
		assert(name == "PassiveSpec")
		return upstreamSpec
	end,
}, { __index = _G }))()
local scans = { "CollectGrantedPassiveNodesFromItems", "ResolveGrantedPassiveNodes" }
local function withUpstreamSpec(func, ...)
	local spec = build.spec
	for _, name in ipairs(scans) do
		assert(rawget(spec, name) == nil)
		rawset(spec, name, assert(upstreamSpec[name]))
	end
	local result = { func(...) }
	for _, name in ipairs(scans) do rawset(spec, name, nil) end
	return unpack(result)
end
local plan = require("Modules.NativeSlots")
local snapshots, overrides, fields = 0, 0, 0

local function compare(label, expected, actual)
	for key, value in pairs(expected) do
		local other = actual[key]
		if type(value) ~= "table" then
			assert(value == other and (value ~= 0 or 1/value == 1/other),
				label.."."..key.." expected "..tostring(value)..", got "..tostring(other))
			fields = fields + 1
		elseif key == "MainHand" or key == "OffHand" or key == "Minion" then
			compare(label.."."..key, value, assert(other))
		end
	end
	for key, value in pairs(actual) do
		if type(value) ~= "table" then
			assert(expected[key] ~= nil, label.." unexpected "..key)
		end
	end
end

-- Equipment state behind the outputs, including warnings and limits that no
-- power stat reads.
local function equipment(env)
	local state = {}
	for name, item in pairs(env.player.itemList) do state["item "..name] = item.modSource end
	for item, index in pairs(env.itemSlotIndex) do state["index "..item.modSource] = index end
	for id in pairs(env.grantedPassives) do state["granted "..id] = true end
	for name, value in pairs(env.itemModDB.multipliers) do state["multiplier "..name] = value end
	for i, rad in ipairs(env.radiusJewelList) do state["radius "..i] = rad.nodeId.." "..rad.item.modSource end
	for i, row in ipairs(env.requirementsTableItems) do state["requirement "..i] = row.sourceSlot end
	for kind, list in pairs(env.itemWarnings) do state["warning "..kind] = table.concat(list, "|") end
	for id, item in pairs(build.itemsTab.items) do
		state["limited "..id] = item.jewelData and item.jewelData.limitDisabled or false
	end
	return state
end

local function checkOrder(slots)
	local counts = { grants = 0, collect = 0, apply = 0 }
	local function expect(pass, slot)
		counts[pass] = counts[pass] + 1
		assert(slots[pass][counts[pass]] == slot, pass.." out of order at "..slot.slotName)
	end
	local total = 0
	for _, slot in pairs(build.itemsTab.orderedSlots) do
		total = total + 1
		local selected = build.itemsTab.items[slot.selItemId]
		local granting = selected
		if slot.nodeId then
			local id = build.spec.jewels[slot.nodeId]
			granting = build.itemsTab.items[id and id ~= 0 and id or slot.selItemId]
		end
		local conditional = slot.slotName == "Ring 3" or slot.slotName:find("Prospero's Coin", 1, true)
		if granting or conditional then expect("grants", slot) end
		if selected or conditional or slot.weaponSet then expect("collect", slot) end
		if selected or slot.weaponSet then expect("apply", slot) end
	end
	for pass, count in pairs(counts) do
		assert(count == #slots[pass] and count < total, pass.." wrong slot count")
	end
end

newBuild()
build.skillsTab:PasteSocketGroup("Fireball 20/0  1")
build.skillsTab.socketGroupList[1].includeInFullDPS = true
build.buildFlag = true
runCallback("OnFrame")
local function node(id, name)
	local found = assert(build.spec.nodes[id], "Missing node "..id)
	assert(found.dn == name, "Node "..id.." is now "..found.dn)
	return found
end
local function socketFor(id, name)
	node(id, name)
	return assert(build.itemsTab.sockets[id], "No socket "..id)
end
local nodeId, removeId
for id, candidate in pairsSortByKey(build.spec.nodes) do
	if candidate.type == "Normal" and not candidate.alloc and candidate.pathDist == 1 and #candidate.modList > 0 then
		if not removeId then removeId = id else nodeId = id break end
	end
end
assert(nodeId, "Need two adjacent passives")
build.spec:AllocNode(build.spec.nodes[removeId])
runCallback("OnFrame")
local empty = assert(build:SaveDB("code"))

-- Evaluate each override against upstream. Returns Intelligence per override.
local function check(label, cases)
	snapshots = snapshots + 1
	local slots = plan(lib, build)
	checkOrder(slots)
	local reads = {}
	local observed = setmetatable({}, { __index = function(_, pass)
		reads[pass] = true
		return slots[pass]
	end })
	local reference = withUpstreamSpec(upstream.getMiscCalculator, build)
	local planned = calcs.getMiscCalculator(build, true, observed)
	local _, player, enemy = calcs.initEnv(build, "CALCULATOR")
	local base = { cachedPlayerDB = player, cachedEnemyDB = enemy, copyBase = true, plainNodes = {}, slots = slots }
	local results = {}
	for _, case in ipairs(cases) do
		local name = label.." "..case[1]
		local function override()
			local result = {}
			for key, value in pairs(case[2]) do result[key] = value end
			return result
		end
		local expected = withUpstreamSpec(reference, override(), false, nil, true)
		local actual = planned(override(), false, nil, true)
		compare(name, expected, actual)
		assert(actual.Life > 0 and actual.Int > 0)
		compare(name.." equipment", equipment((withUpstreamSpec(upstream.initEnv, build, "CALCULATOR", override()))),
			equipment((calcs.initEnv(build, "CALCULATOR", override(), base))))
		results[case[1]] = actual.Int
		overrides = overrides + 1
	end
	assert(reads.grants and reads.collect and reads.apply, label.." skipped slot plan")
	return results
end
local function add(id, extra)
	local result = { addNodes = { [build.spec.nodes[id]] = true } }
	for key, value in pairs(extra or {}) do result[key] = value end
	return result
end
local function pair()
	return { { "add", add(nodeId) }, { "remove", { removeNodes = { [build.spec.nodes[removeId]] = true } } } }
end

local function create(base, mod, name)
	return new("Item"):Item(table.concat({
		"Rarity: RARE", name or "Test Item", base, "--------", "Item Level: 80", "--------", mod, "",
	}, "\n"))
end
local function equip(slot, base, mod, name)
	local item = create(base, mod, name)
	build.itemsTab:AddItem(item, true)
	if slot.nodeId then build.spec.jewels[slot.nodeId] = item.id end
	slot:SetSelItemId(item.id)
	build.buildFlag = true
	return item
end
local function reload(xml)
	wipeGlobalCache()
	loadBuildFromXML(xml, "Slot parity")
	assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
end

local baseline = check("empty", pair())
equip(build.itemsTab.slots.Amulet, "Gold Amulet", "Allocates Zarokh's Gift")
runCallback("OnFrame")
local gift = socketFor(11184, "Zarokh's Gift")
local granted = build.spec.allocNodes[11184]
assert(granted and granted.isGrantedPassive and granted.isFreeAllocate and not gift.inactive, "Missing granted socket")
local before = check("granted socket", pair())
equip(gift, "Sapphire", "+10 to Intelligence")
runCallback("OnFrame")
local after = check("socketed jewel", pair())
assert(after.add == before.add + 10 and after.remove == before.remove + 10, "Missing jewel bonus")

-- Leave the primary weapon empty. Alternate weapons apply under its name.
-- The third ring and the unallocated jewel only count for some candidates.
build.configTab.input.customMods = "Gain an additional Weapon Set"
build.configTab:BuildModList()
equip(build.itemsTab.slots["Weapon 1 Swap"], "Crude Bow", "+20 to Intelligence")
equip(build.itemsTab.slots["Weapon 1 Set 3"], "Crude Bow", "+30 to Intelligence")
equip(build.itemsTab.slots["Ring 3"], "Ruby Ring", "+40 to Intelligence")
equip(socketFor(31683, "Jewel Socket"), "Emerald", "+50 to Intelligence")
runCallback("OnFrame")
assert(build.itemsTab:GetWeaponSetCount() == 3)
reload(assert(build:SaveDB("code")))
local export = os.getenv("POB_BENCH_EXPORT")
if export then
	-- Source of fixtures/Equipped.xml, which runs these slots on real workers.
	build.spec:AllocNode(node(33989, "Jewel Socket"))
	runCallback("OnFrame")
	equip(socketFor(33989, "Jewel Socket"), "Ruby", "10% increased Fire Damage")
	for slot, item in pairs({
		Helmet = { "Rusted Greathelm", "+60 to maximum Life" },
		Gloves = { "Stocky Mitts", "+20 to Strength" },
		["Body Armour"] = { "Rusted Cuirass", "+10% to all Elemental Resistances" },
		Boots = { "Rough Greaves", "+30% to Fire Resistance" },
		Belt = { "Rawhide Belt", "+15 to Strength" },
		["Ring 1"] = { "Sapphire Ring", "+25 to maximum Mana" },
		["Ring 2"] = { "Topaz Ring", "20% increased Cast Speed" },
	}) do equip(build.itemsTab.slots[slot], unpack(item)) end
	runCallback("OnFrame")
	runCallback("OnFrame")
	local out = assert(io.open(export, "wb"))
	out:write(assert(build:SaveDB("code")))
	out:close()
	return log("Exported "..export)
end
node(34785, "Unfurled Finger")
local helmet = create("Rusted Greathelm", "+60 to Intelligence")
local sets = check("equipment", {
	{ "set1", add(nodeId, { weaponSet = 1 }) },
	{ "set2", add(nodeId, { weaponSet = 2 }) },
	{ "set3", add(nodeId, { weaponSet = 3 }) },
	{ "remove", { removeNodes = { [build.spec.nodes[removeId]] = true } } },
	{ "ring", add(34785) },
	{ "jewel", add(31683) },
	{ "helmet", add(nodeId, { repSlotName = "Helmet", repItem = helmet }) },
})
assert(sets.set1 == after.add, "Unexpected first weapon set")
assert(sets.set2 == sets.set1 + 20 and sets.set3 == sets.set1 + 30, "Wrong weapon set")
local unmodified = check("equipment", { { "base", { addNodes = {} } } }).base
assert(sets.ring == unmodified + 40, "Missing third ring")
assert(sets.jewel == unmodified + 50, "Missing jewel in a candidate socket")
assert(sets.helmet == sets.set1 + 60, "Missing replacement item")

-- The grant scan reads the tree's jewel first and the socket control second.
-- The later socket grants Zarokh's Gift, whose jewel grants another socket on
-- the next pass over the slots.
reload(empty)
local chain = build.spec:ResolveGrantedPassiveNodes("Sinister Jewel Socket")[1]
equip(assert(build.itemsTab.sockets[chain.id]), "Sapphire", "+70 to Intelligence", "Last Link")
local first = socketFor(31683, "Jewel Socket")
equip(first, "Emerald", "Allocates Zarokh's Gift\n+80 to Intelligence", "First Link")
equip(socketFor(11184, "Zarokh's Gift"), "Ruby", "Allocates Sinister Jewel Socket", "Second Link")
first.selItemId = 0
build.spec.jewels[11184] = nil
local links = check("chain", {
	{ "base", { addNodes = {} } },
	{ "add", add(31683) },
	{ "spec", add(31683, { spec = build.spec }) },
})
assert(links.add == links.base + 70, "Missing second grant pass")
assert(links.spec >= links.base + 70, "Missing tree override")

reload(empty)
local again = check("empty reload", pair())
assert(again.add == baseline.add and again.remove == baseline.remove)
log(("Slot plans matched Lua | %d snapshots | %d overrides | %d fields"):format(snapshots, overrides, fields))
