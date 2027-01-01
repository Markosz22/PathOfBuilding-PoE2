-- Synthetic fixtures only. Checks that a worker which keeps the unchanged parts of its build (worker.lua, reload)
-- gives the results of one that loads every build in full. reload.py runs three processes per fixture:
--   edits   a PoB main state makes seeded random edits, or those of a CASE, and writes each build text a ranking would send
--   partial and full   a worker takes those texts in order and writes every number of the main pass, base and candidates
local file, mode, folder, seed, worker, states = (...):match("^(.-)|(.-)|(.-)|(%d+)|(.-)|(%l*)$")
local ffi = require("ffi")
-- worker.lua replaces io.open by one that refuses to write
local open = io.open
local function read(path) local f = assert(open(path, "rb")) local text = f:read("*a") f:close() return text end
local function write(path, text) local f = assert(open(path, "wb")) f:write(text) f:close() end
local COUNT = 18
-- Loads whose state before the first calculation is written and compared
local STATES = 4

if mode == "edits" then
	package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
	package.cpath = "../runtime/?.dll;" .. package.cpath
	arg = { }
	print = function() end
	io.read = function() error(__mainObject__.promptMsg) end
	dofile("Modules/NativeItems.lua")
	dofile("HeadlessWrapper.lua")
	main.disableDevAutoSave = true
	dofile("../native/audit/link_order.lua")
	local function frame()
		build.buildFlag = true
		runCallback("OnFrame")
		assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
	end
	local log = { }
	local function save(kind, ids, change)
		log[#log + 1] = kind .. "\t" .. table.concat(ids, ",")
		local text = build:SaveDB("Node Power", true)
		write(folder .. "/" .. #log .. ".xml", change and change(text) or text)
	end
	local case = file:match("^case:(.*)$")
	if case then
		dofile("../native/audit/reload_cases.lua")[case](frame, save, read)
		write(folder .. "/edits.txt", table.concat(log, "\n") .. "\n")
		return "edits " .. #log
	end
	loadBuildFromXML(read(file))
	math.randomseed(tonumber(seed))
	local function pick(accept)
		local ids = { }
		for id, node in pairs(build.spec.nodes) do
			if id > 0 and node.modKey ~= "" and accept(node) then ids[#ids + 1] = id end
		end
		table.sort(ids)
		return ids[1] and build.spec.nodes[ids[math.random(#ids)]]
	end
	local function commit() build.spec:AddUndoState() end
	local edits = { }
	function edits.allocate()
		local node = pick(function(n) return not n.alloc and n.path and n.pathDist < 7 end)
		build.spec:AllocNode(node) commit()
		return node.id
	end
	function edits.remove()
		local node = pick(function(n) return n.alloc and n.type ~= "ClassStart" and n.type ~= "AscendClassStart" end)
		if not node then return edits.allocate() end
		build.spec:DeallocNode(node) commit()
		return node.id
	end
	function edits.weaponSet()
		local node = pick(function(n) return not n.alloc and n.path and n.pathDist < 5 and not n.ascendancyName end)
		build.spec.allocMode = math.random(2)
		build.spec:AllocNode(node) commit()
		build.spec.allocMode = 0
		return node.id
	end
	function edits.attribute()
		local node = pick(function(n) return n.alloc and n.isAttribute end)
		if not node then return edits.allocate() end
		build.spec:SwitchAttributeNode(node.id, math.random(3)) build.spec:BuildAllDependsAndPaths() commit()
		return node.id
	end
	function edits.undo() build.spec:Undo() return "" end
	function edits.level()
		build.characterLevelAutoMode = false
		build.characterLevel = math.random(30, 95)
		build.configTab:BuildModList()
		return build.characterLevel
	end
	function edits.skill()
		local groups = build.skillsTab.socketGroupList
		local group = groups[1] and groups[math.random(#groups)]
		local gem = group and group.gemList[1]
		if not gem or group.source then return edits.allocate() end
		gem.level = math.random(1, 20)
		build.skillsTab:ProcessSocketGroup(group)
		return gem.level
	end
	function edits.autoLevel() build.characterLevelAutoMode = true return "" end
	function edits.config()
		local input = build.configTab.input
		input.enemyIsBoss = ({ "None", "Boss", "Pinnacle" })[math.random(3)]
		input.conditionLowLife = math.random(2) == 1
		build.configTab:BuildModList()
		return input.enemyIsBoss
	end
	function edits.spec()
		-- A second tree, and switching between both
		local tab = build.treeTab
		if #tab.specList == 1 then
			local copy = new("PassiveSpec"):PassiveSpec(build, build.spec.treeVersion)
			copy.jewels = copyTable(build.spec.jewels)
			copy:RestoreUndoState(build.spec:CreateUndoState())
			copy:BuildClusterJewelGraphs()
			table.insert(tab.specList, copy)
		end
		tab:SetActiveSpec(3 - tab.activeSpec)
		return tab.activeSpec
	end
	function edits.item()
		local item = new("Item"):Item("Rarity: RARE\nReload Ring\nRuby Ring\n+" .. math.random(10, 90) .. " to maximum Life")
		build.itemsTab:AddItem(item, true)
		build.itemsTab:PopulateSlots()
		build.itemsTab.slots["Ring 1"]:SetSelItemId(item.id)
		return item.id
	end
	local order = { "allocate", "remove", "allocate", "remove", "weaponSet", "allocate", "attribute", "undo", "config",
		"level", "level", "allocate", "skill", "autoLevel", "allocate", "remove", "spec", "allocate", "spec", "item", "allocate" }
	for i = 1, COUNT do
		-- Both the first edits in order and random ones. Some builds never reach the worker, as after a cancel.
		local kind = i == 1 and "start" or i % 2 == 0 and order[(i / 2 + tonumber(seed) * 7) % #order + 1] or order[math.random(#order)]
		local what = i == 1 and "" or edits[kind]()
		frame()
		if math.random(6) == 1 and i > 1 then
			kind = kind .. " (skipped) then allocate"
			what = edits.allocate()
			frame()
		end
		local ids = { }
		local nodes = { }
		for id, node in pairs(build.spec.nodes) do
			if id > 0 and node.modKey ~= "" and (node.alloc and not build.calcsTab.mainEnv.grantedPassives[id]
				or not node.alloc and node.path and node.pathDist < 9) then nodes[#nodes + 1] = id end
		end
		table.sort(nodes)
		for _ = 1, 12 do
			local id = nodes[math.random(#nodes)]
			ids[#ids + 1] = build.spec.nodes[id].alloc and -id or id
		end
		save(kind .. " " .. what, ids)
	end
	write(folder .. "/edits.txt", table.concat(log, "\n") .. "\n")
	return "edits " .. COUNT
end

local init = assert(loadfile(worker))()
dofile("../native/audit/link_order.lua")
local index
for i, stat in ipairs(data.powerStatList) do if stat.stat == "CombinedDPS" then index = i end end
local loads = require("Modules.CalcBase").nativeWorkerLoads
local bytes = ffi.new("double[1]")
local function collect(lines, prefix, output)
	for key, value in pairs(output) do
		if type(value) == "number" then
			bytes[0] = value
			lines[#lines + 1] = prefix .. key .. "=" .. ffi.string(bytes, 8):gsub(".", function(c) return ("%02x"):format(c:byte()) end)
		elseif type(value) == "boolean" or type(value) == "string" then
			lines[#lines + 1] = prefix .. key .. "=" .. tostring(value)
		elseif type(value) == "table" and (key == "MainHand" or key == "OffHand" or key == "Minion") then
			collect(lines, prefix .. key .. ".", value)
		end
	end
end
-- Everything a node holds that a calculation can read
local function nodes(lines)
	for id, node in pairs(build.spec.nodes) do
		local mods = { }
		for i, mod in ipairs(node.modList or { }) do mods[i] = modLib.formatMod(mod) end
		lines[#lines + 1] = table.concat({ "node", id, tostring(node.alloc), tostring(node.allocMode), node.connectedToStart and "connected" or "-",
			tostring(node.distanceToClassStart), #(node.depends or { }), node.dn or "", table.concat(mods, ";") }, " ")
	end
	local order = { }
	for id in pairs(build.spec.allocNodes) do order[#order + 1] = id end
	lines[#lines + 1] = "allocated in order " .. table.concat(order, ",")
end
-- Everything reachable from the build before the first calculation of a load, so a full and a partial load must
-- agree on it. Left out: shared game data, and what only the interface reads (with the reason).
local SKIP = { }
for name in ([[tree data main latestTree
	controls dragTargetList anchor anchorControls runeSlots lastSlot connectorQueue compareSpec socketGroupRow
	loadoutsList xmlSectionList
	activeSocketList initSockets inactive jewelRadiusData
	powerStatList powerStat powerBuildFlag power nativeWorkerLoads
	outputRevision abortSave
	depends]]):gmatch("%S+") do SKIP[name] = true end
-- controls to socketGroupRow: layout. loadoutsList: menu. xmlSectionList: read by the load itself.
-- activeSocketList to jewelRadiusData, and the label of a slot: order, visibility and tooltips of the Items tab.
-- powerStatList to nativeWorkerLoads: set by the ranking. outputRevision: only compared with itself.
-- abortSave: autosave. depends: the order of a set, the node lines compare its size.
local function state(path)
	local lines = { }
	local seen, queue, head = { [build.spec] = "spec", [build.itemsTab] = "items", [build] = "build" }, { build.spec, build.itemsTab, build }, 1
	local shared = { [data] = true, [main] = true, [_G] = true, [common] = true }
	for _, class in pairs(common.classes) do shared[class] = true end
	local function name(key)
		return type(key) == "table" and "{" .. tostring(key.id or key.name or key.modKey or "?") .. "}" or tostring(key)
	end
	while queue[head] do
		local from = queue[head]
		head = head + 1
		local where, keys, names = seen[from], { }, { }
		for key in pairs(from) do keys[#keys + 1] = key end
		-- A node reads what it does not have from the tree data
		local meta = getmetatable(from)
		local parent = where:match("^spec%.[%a]*[nN]odes%.%d+$") and meta and type(meta.__index) == "table" and meta.__index
		for key in pairs(parent or { }) do
			if rawget(from, key) == nil then keys[#keys + 1] = key end
		end
		for _, key in ipairs(keys) do names[key] = type(key) .. name(key) end
		table.sort(keys, function(a, b)
			if type(a) == "number" and type(b) == "number" then return a < b end
			return names[a] < names[b]
		end)
		for _, key in ipairs(keys) do
			local value, at = from[key], where .. "." .. name(key)
			if SKIP[key] or shared[value] or key == "label" and where:match("^items%.orderedSlots%.%d+$") then
			elseif type(value) == "table" then
				if seen[value] then
					lines[#lines + 1] = at .. " -> " .. seen[value]
				else
					seen[value], queue[#queue + 1] = at, value
					-- An empty table counts as missing, like false
					if next(value) ~= nil then lines[#lines + 1] = at .. " {}" end
				end
			elseif type(value) == "number" then
				lines[#lines + 1] = at .. " = " .. ("%.17g"):format(value)
			elseif type(value) == "string" or value == true then
				lines[#lines + 1] = at .. " = " .. tostring(value):gsub("[\r\n]+", " ")
			end
		end
	end
	write(path, table.concat(lines, "\n") .. "\n")
end
local stateFile
local class = common.classes.CalcsTab
local buildOutput = class.BuildOutput
class.BuildOutput = function(...)
	local path = stateFile
	stateFile = nil
	if path then state(path) end
	return buildOutput(...)
end

local out, plan = { }, { }
for line in read(folder .. "/edits.txt"):gmatch("[^\n]+") do plan[#plan + 1] = line end
for i, line in ipairs(plan) do
	local kind, ids = line:match("^(.-)\t(.*)$")
	local partial, full = loads.partial, loads.full
	-- The first load of a worker is always full
	if states == "states" and i > 1 and i <= STATES then stateFile = folder .. "/state-" .. mode .. "-" .. i .. ".txt" end
	local scorer, base = init(read(folder .. "/" .. i .. ".xml"), index, mode == "full")
	local calc = build.calcsTab:GetMiscCalculator()
	local lines = { }
	collect(lines, "main.", build.calcsTab.mainEnv.player.output)
	collect(lines, "base.", select(2, build.calcsTab:GetMiscCalculator()))
	nodes(lines)
	for id in ids:gmatch("-?%d+") do
		id = tonumber(id)
		local set = { [assert(build.spec.nodes[math.abs(id)])] = true }
		collect(lines, id .. ".", calc(id < 0 and { removeNodes = set } or { addNodes = set }, true))
		lines[#lines + 1] = id .. " score " .. ("%.17g"):format((scorer(id)))
	end
	table.sort(lines)
	out[#out + 1] = "# " .. i .. "\t" .. kind .. "\t" .. (loads.partial > partial and "partial" or loads.full > full and "full" or "none")
	out[#out + 1] = table.concat(lines, "\n")
end
write(folder .. "/" .. mode .. ".txt", table.concat(out, "\n") .. "\n")
return ("loads full %d partial %d failed %d"):format(loads.full, loads.partial, loads.failed)
