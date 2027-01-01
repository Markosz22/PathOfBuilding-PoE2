-- Edits for reload.lua that random ones do not reach. Each makes a partial reload with a mistake give wrong scores.
local function selectClass(name)
	for id, class in pairs(build.spec.tree.classes) do
		if class.name == name then return build.spec:SelectClass(id) end
	end
	error("No class " .. name)
end
local function equip(slotName, text)
	local item = new("Item"):Item(text)
	assert(item.base, text)
	build.itemsTab:AddItem(item, true)
	local slot = assert(build.itemsTab.slots[slotName], slotName)
	slot:SetSelItemId(item.id)
	if slotName:match("^Charm") then slot.active = true end
	build.itemsTab:PopulateSlots()
	assert(slot.selItemId == item.id, "Refused " .. slotName)
	return item
end
local function allocate(node)
	build.spec:AllocNode(node)
	assert(node.alloc)
	build.spec:AddUndoState()
end
local function deallocate(node)
	build.spec:DeallocNode(node)
	assert(not node.alloc)
	build.spec:AddUndoState()
end
-- The unallocated nodes that match, lowest IDs first
local function find(count, match)
	local ids = { }
	for id, node in pairs(build.spec.nodes) do
		if id > 0 and not node.alloc and node.modKey ~= "" and node.path and match(node, table.concat(node.sd or { }, "\n")) then ids[#ids + 1] = id end
	end
	table.sort(ids)
	while #ids > count do table.remove(ids) end
	assert(ids[1], "No nodes")
	return ids
end
local function neighbour(index)
	return build.spec.nodes[find(9, function(node) return node.pathDist == 1 and node.type == "Normal" and not node.ascendancyName and not node.isAttribute end)[index]]
end
local function shields()
	return find(12, function(node, text)
		return text:lower():match("shield") and not text:lower():match("energy shield") and not node.ascendancyName
	end)
end
local GIANTS_BLOOD = 32349
local MACE, SHIELD = "Rarity: NORMAL\nForge Maul", "Rarity: NORMAL\nSplintered Tower Shield"

local cases = { }

-- A two-hand mace and a shield in the weapon set that the Items tab does not show. Without Giant's Blood they stay
-- equipped, so a worker must not check its slots against the previous calculation.
function cases.OffhandSet(frame, save)
	newBuild()
	selectClass("Warrior")
	equip("Weapon 1 Swap", MACE)
	allocate(build.spec.nodes[GIANTS_BLOOD])
	frame()
	local shield = equip("Weapon 2 Swap", SHIELD)
	frame()
	for index, group in ipairs(build.skillsTab.socketGroupList) do
		if group.slot == "Weapon 1 Swap" and group.gemList[1].nameSpec:match("Mace") then build.mainSocketGroup = index end
	end
	frame()
	save("keystone", shields())
	deallocate(build.spec.nodes[GIANTS_BLOOD])
	frame()
	assert(build.itemsTab.slots["Weapon 2 Swap"].selItemId == shield.id, "The shield was removed")
	save("remove", shields())
	for index = 1, 3 do
		allocate(neighbour(index))
		frame()
		save("allocate", shields())
	end
end

-- Two jewels limited to one. The calculation disables the second and marks the item.
local function conquered(frame, save, names, lines)
	newBuild()
	selectClass("Warrior")
	local sockets = { }
	for id in pairs(build.itemsTab.sockets) do
		local node = build.spec.nodes[id]
		if node and node.path and node.nodesInRadius and not node.ascendancyName and not node.containJewelSocket and not node.charmSocket and not node.sinister then
			sockets[#sockets + 1] = node
		end
	end
	table.sort(sockets, function(a, b) return a.pathDist < b.pathDist or a.pathDist == b.pathDist and a.id < b.id end)
	local near = { }
	allocate(sockets[1])
	allocate(sockets[2])
	frame()
	local jewels = { }
	for index, name in ipairs(names) do
		local jewel = equip("Jewel " .. sockets[index].id, "Rarity: UNIQUE\nUndying Hate\nTimeless Jewel\nLimited to: 1 Historic\nRadius: Very Large\nImplicits: 0\n"
			.. "Glorifying the defilement of 5000 souls in tribute to " .. name .. lines .. "\nPassives in radius are Conquered by the Abyssals\nHistoric")
		frame()
		jewels[index] = jewel.id
		local ids = { }
		for id in pairs(sockets[index].nodesInRadius[jewel.jewelRadiusIndex]) do
			local node = build.spec.nodes[id]
			if node and not node.alloc and node.modKey ~= "" and node.path and node.type ~= "Socket" then ids[#ids + 1] = id end
		end
		table.sort(ids)
		for i = 1, 8 do near[#near + 1] = ids[i] end
	end
	local first, second = build.itemsTab.items[jewels[1]].jewelData, build.itemsTab.items[jewels[2]].jewelData
	assert(not first.limitDisabled ~= not second.limitDisabled, "The limit does not apply")
	save("jewels", near)
	for index = 1, 3 do
		allocate(neighbour(index))
		frame()
		save("allocate", near)
	end
end
function cases.LimitedJewels(frame, save)
	conquered(frame, save, { "Amanamu", "Kurgal" }, "")
end
-- The jewels also choose the notables that two others become.
function cases.OverrideJewels(frame, save)
	conquered(frame, save, { "Ulaman", "Kurgal" }, "\nOne Conquered Notable Passive Skill becomes Certain Hand\nOne Conquered Notable Passive Skill becomes Unburdened Shadow")
	local found = { }
	for _, node in pairs(build.spec.nodes) do
		if node.conqueredBy then found[node.dn] = true end
	end
	assert(found["Certain Hand"] and found["Unburdened Shadow"], "The chosen notables are missing")
end

-- The player opens saved copies of a build in turn. They differ in one node.
local function copies(frame, save, id, candidates)
	local with = build:SaveDB("Copy")
	build.spec:DeallocNode(build.spec.nodes[id])
	local without = build:SaveDB("Copy")
	for _, copy in ipairs({ with, without, with, without }) do
		loadBuildFromXML(copy, "Copy")
		frame()
		save(copy == with and "with" or "without", candidates())
	end
end
function cases.OffhandCopies(frame, save)
	newBuild()
	selectClass("Warrior")
	equip("Weapon 1", MACE)
	allocate(build.spec.nodes[GIANTS_BLOOD])
	frame()
	equip("Weapon 2", SHIELD)
	frame()
	copies(frame, save, GIANTS_BLOOD, shields)
end
function cases.CharmCopies(frame, save)
	newBuild()
	selectClass("Warrior")
	local id = find(1, function(node, text) return text:match("%+1 Charm Slot") and not node.ascendancyName end)[1]
	equip("Belt", "Rarity: RARE\nReload Belt\nRawhide Belt\n--------\nItem Level: 80\n--------\n+1 Charm Slot")
	for index, name in ipairs({ "Thawing Charm", "Staunching Charm", "Antidote Charm" }) do equip("Charm " .. index, "Rarity: MAGIC\n" .. name) end
	allocate(build.spec.nodes[id])
	frame()
	copies(frame, save, id, function() return find(12, function(node) return node.pathDist < 3 end) end)
end

-- A calculation removes a group that its item no longer grants, and with it moves the main group of the loaded build.
-- The next text names another main group than the one the worker is left with.
function cases.MainGroup(frame, save)
	newBuild()
	selectClass("Warrior")
	equip("Weapon 1 Swap", MACE)
	build.skillsTab:PasteSocketGroup("Fireball 10/0  1")
	build.skillsTab:PasteSocketGroup("Spark 10/0  1")
	frame()
	build.mainSocketGroup = #build.skillsTab.socketGroupList
	frame()
	local function near() return find(12, function(node) return node.pathDist < 3 end) end
	save("granted", near(), function(text)
		local count
		text, count = text:gsub("(<SkillSet .-)(<Skill )", function(set, first)
			return set .. '<Skill enabled="true" mainActiveSkill="1" mainActiveSkillCalcs="1" slot="Ring 1" source="Item:9:Gone">'
				.. '<Gem skillId="FireballPlayer" level="1" quality="0" enabled="true"/></Skill>\n\t\t\t' .. first
		end, 1)
		assert(count == 1, "No skill set")
		return text
	end)
	save("group", near())
	allocate(neighbour(1))
	frame()
	save("allocate", near())
end

-- The player switches trees and edits before the next ranking, and edits a tree that is then not in use
function cases.SwitchEdit(frame, save, read)
	loadBuildFromXML(read("../native/audit/fixtures/Equipped.xml"))
	frame()
	local tab = build.treeTab
	local copy = new("PassiveSpec"):PassiveSpec(build, build.spec.treeVersion)
	copy.jewels = copyTable(build.spec.jewels)
	copy:RestoreUndoState(build.spec:CreateUndoState())
	copy:BuildClusterJewelGraphs()
	table.insert(tab.specList, copy)
	local function step(kind)
		frame()
		save(kind, find(12, function(node) return node.pathDist < 4 end))
	end
	local function use(index)
		tab:SetActiveSpec(index)
		frame()
	end
	step("start")
	use(2)
	allocate(neighbour(1))
	allocate(neighbour(2))
	step("switch")
	use(1)
	allocate(neighbour(3))
	step("back")
	use(2)
	allocate(neighbour(1))
	use(1)
	step("unused")
	use(2)
	step("switch")
	allocate(neighbour(1))
	step("allocate")
end
return cases
