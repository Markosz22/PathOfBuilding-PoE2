-- SimpleGraphic changes the process working directory between frames.
-- Resolve worker reads against this installation without changing it back.
local ffi = require("ffi")
ffi.cdef[[
void *GetModuleHandleA(const char *);
unsigned long GetModuleFileNameA(void *, char *, unsigned long);
]]
local path = ffi.new("char[32768]")
local dll = ffi.C.GetModuleHandleA("lua51.dll")
assert(dll ~= nil and ffi.C.GetModuleFileNameA(dll, path, 32768) > 0)
local runtime = assert(ffi.string(path):match("^(.*[\\/])"))
package.path = runtime .. "lua/?.lua;" .. runtime .. "lua/?/init.lua;" .. runtime .. "../src/?.lua"
package.cpath = runtime .. "?.dll"
local function absolute(file)
	if file:match("^%a:") or file:match("^[\\/]") then return file end
	return runtime .. "../src/" .. file
end
local open, load, execute = io.open, loadfile, dofile
io.open = function(file, mode)
	assert(not mode or mode == "r" or mode == "rb", "Unexpected worker write to " .. file)
	return open(absolute(file), mode)
end
-- Cache compiled code for the worker lifetime. LoadModule still executes
-- each chunk with the current build arguments on every request.
local chunks = {
	["Modules/CalcSections.lua"] = false,
	["Modules/ConfigOptions.lua"] = false,
	["Modules/Calcs.lua"] = false,
	["Modules/CalcBreakdown.lua"] = false,
	["Modules/BuildDisplayStats.lua"] = false,
}
loadfile = function(file)
	local chunk = chunks[file]
	if chunk == nil then return load(absolute(file)) end
	if not chunk then
		local compiled, err = load(absolute(file))
		if not compiled then return nil, err end
		chunk = compiled
		chunks[file] = chunk
	end
	return chunk
end
dofile = function(file) return execute(absolute(file)) end
arg = {}
-- Workers must never dispatch nested requests.
local getenv = os.getenv
os.getenv = function(key)
	if key == "POB_POWER_THREADS" then return nil end
	return getenv(key)
end
print = function() end
-- No interactive error prompt on a background thread.
io.read = function() error(__mainObject__.promptMsg) end
dofile("Modules/NativeItems.lua")
dofile("HeadlessWrapper.lua")
-- Ranking and search supply the exact path IDs. Only the checks, which pass
-- "profile", need locally computed paths to find nearby nodes.
if ... ~= "profile" then
	function common.classes.PassiveSpec:BuildNodePathsToRootNodes() end
end
-- Each XML replaces a disposable build. Build:Shutdown must never autosave
-- it when a worker switches to a new snapshot.
main.disableDevAutoSave = true
local calcs = require("Modules.CalcBase")
local lib = ffi.load(runtime .. "../native/target/release/pob_power.dll")
local native = require("Modules.NativeCalcs")(lib)
local planSlots = require("Modules.NativeSlots")
-- Opt-in shadow comparison of the Rust passive node overlay, and with
-- POB_BOUNDARY_SHADOW=1 of the boundary. Results stay Lua. A shadow run
-- can also keep every Lua calculation (POB_SHADOW_LUA_CALCS=1).
local shadowing = getenv("POB_SNAPSHOT_SHADOW") == "1"
local luaCalcs = shadowing and getenv("POB_SHADOW_LUA_CALCS") == "1"
for name, func in pairs(native) do
	assert(calcs[name], "Unknown calculation " .. name)
	if not luaCalcs then calcs[name] = func end
end
local shadow = shadowing and require("Modules.NativeSnapshot").attach(lib, getenv("POB_BOUNDARY_SHADOW") == "1") or nil

-- Worker calculators consume Rust damage ranges without publishing UI matrices.
calcs.nativeWorker = true

-- Retain only the scalar fields used by power stats, never an actor or a
-- calculator environment. Derive the field names from upstream's stat list.
local fields = { LifeUnreserved = true, LifeRegenRecovery = true, EnergyShieldRegenRecovery = true }
for _, entry in ipairs(data.powerStatList) do
	if entry.stat then fields[entry.stat:gsub("^Minion", "")] = true end
end
local function snapshot(out)
	local result = {}
	for field in pairs(fields) do
		result[field] = out[field]
	end
	if out.Minion then result.Minion = snapshot(out.Minion) end
	return result
end

-- A passive edit changes the Tree section, sometimes the level with the Config
-- and Skills sections, and values that a load ignores. The rest of the loaded
-- build, mostly items and controls, can stay. split returns the parts of a
-- saved build, or nil if its layout is not the one ComposeXML writes.
local function cut(text, name)
	local from, open = text:find("\n\t<" .. name .. "[ >/][^\n]*")
	if not from then return end
	local to = open
	if text:sub(open - 1, open) ~= "/>" then
		_, to = text:find("\n\t</" .. name .. ">", open, true)
	end
	if not to or text:find("\n\t<" .. name .. "[ >/]", to) then return end
	return text:sub(from, to), text:sub(1, from - 1) .. text:sub(to + 1)
end
local function split(text)
	local tree, config, skills, view, rest
	tree, rest = cut(text, "Tree")
	if tree then config, rest = cut(rest, "Config") end
	if config then skills, rest = cut(rest, "Skills") end
	if skills then view, rest = cut(rest, "TreeView") end
	if not view then return end
	local parts = { config = config, skills = skills, specs = { } }
	-- Written for other programs, ignored by buildMode:Load
	for _, name in ipairs({ "PlayerStat", "MinionStat", "FullDPSSkill", "Buffs" }) do
		rest = rest:gsub("\n\t\t<" .. name .. " [^\n]*/>", "")
	end
	local head, attributes, tail = rest:match("^(.-\n\t<Build)( [^\n]*)(.*)$")
	if not head then return end
	parts.level = tonumber(attributes:match(' level="(%d+)"'))
	parts.viewMode = attributes:match(' viewMode="(%u+)"')
	-- Calculations change it, so a reload has to set it again
	parts.mainSocketGroup = tonumber(attributes:match(' mainSocketGroup="(%d+)"'))
	if not parts.level or not parts.viewMode or not parts.mainSocketGroup then return end
	parts.rest = head .. attributes:gsub(' level="%d+"', "", 1):gsub(' viewMode="%u+"', "", 1) .. tail
	local frame = tree:gsub("\n\t\t<Spec .-\n\t\t</Spec>", function(spec) parts.specs[#parts.specs + 1] = spec return "" end)
	parts.activeSpec = tonumber(frame:match('^\n\t<Tree activeSpec="(%d+)">\n\t</Tree>$'))
	return parts.activeSpec and parts
end
local function parse(text)
	return assert(common.xml.ParseXML(text))[1]
end

-- Applies a build that differs from the loaded one only in those sections, in
-- the order buildMode:Init loads them. Only unchanged specs that no calculation
-- used keep their objects.
local function reload(was, now, keepCalculator)
	local treeTab, calcsTab = build.treeTab, build.calcsTab
	-- What the last calculation left in the kept parts. Slots, jewels and specs
	-- read it before the next calculation, and a full load starts without it.
	calcsTab.mainEnv, calcsTab.mainOutput, calcsTab.calcsEnv, calcsTab.calcsOutput, calcsTab.miscCalculator = nil
	build.itemsTab.lastWeaponFlagState = nil
	build.skillsTab.weaponSetValidityCache, build.skillsTab.weaponSetValidityRevision = nil
	for _, itemSet in pairs(build.itemsTab.itemSets) do itemSet.charmLimit = nil end
	for _, item in pairs(build.itemsTab.items) do
		if item.jewelData then item.jewelData.limitDisabled = nil end
	end
	build.viewMode = now.viewMode
	build.characterLevel = now.level
	build.mainSocketGroup = now.mainSocketGroup
	-- Calculations change the loaded Config and Skills, so equal texts are not enough
	assert(not build.configTab:Load(parse(now.config), "Node Power"), "Config reload failed")
	assert(not build.skillsTab:Load(parse(now.skills), "Node Power"), "Skills reload failed")
	-- Selecting classes and nodes rebuilds the dependencies of a half-filled
	-- spec. Only the rebuild in PostLoad sees the finished one.
	local class = common.classes.PassiveSpec
	local rebuild = class.BuildAllDependsAndPaths
	class.BuildAllDependsAndPaths = function() end
	local loaded = { }
	local ok, err = pcall(function()
		for i, text in ipairs(now.specs) do
			if text ~= was.specs[i] or i == was.activeSpec or i == now.activeSpec then
				local xml = parse(text)
				local spec = new("PassiveSpec"):PassiveSpec(build, assert(xml.attrib.treeVersion))
				assert(not spec:Load(xml, "Node Power"), "Passive tree reload failed")
				treeTab.specList[i] = spec
				loaded[#loaded + 1] = spec
			end
		end
	end)
	class.BuildAllDependsAndPaths = rebuild
	assert(ok, err)
	treeTab:SetActiveSpec(now.activeSpec, true)
	for _, spec in ipairs(loaded) do spec:PostLoad() end
	build.outputRevision = build.outputRevision + 1
	-- A ranking reads neither the Calcs page nor, unless keepCalculator, the
	-- calculator that BuildOutput makes.
	local module = build.calcsTab.calcs
	local buildOutput, getMiscCalculator = module.buildOutput, module.getMiscCalculator
	module.buildOutput = function(build, mode, ...)
		if mode == "CALCS" then return build.calcsTab.mainEnv end
		return buildOutput(build, mode, ...)
	end
	if not keepCalculator then module.getMiscCalculator = function() end end
	ok, err = pcall(build.calcsTab.BuildOutput, build.calcsTab)
	module.buildOutput, module.getMiscCalculator = buildOutput, getMiscCalculator
	assert(ok, err)
	build:RefreshStatList()
	build.buildFlag = false
end

-- With POB_STRICT_RELOAD=1 (checks only) a failed partial reload is an error.
local strict = getenv("POB_STRICT_RELOAD") == "1"
local loads = { full = 0, partial = 0, failed = 0 }
calcs.nativeWorkerLoads = loads
local lastXml, lastParts, cache
return function(xml, index, full)
	if xml ~= lastXml or full then
		-- A failed load can leave build partially replaced. Invalidate before mutation.
		local old = lastParts
		lastXml, lastParts, cache = nil, nil, nil
		wipeGlobalCache()
		local initial, expected, payload = xml:match("^power%-level=(%d+),(%d+)\n(.*)$")
		local parts = split(payload or xml)
		local partial = not full and old and parts and old.rest == parts.rest
			and #old.specs == #parts.specs and #parts.specs == #build.treeTab.specList
		if partial then
			local ok, err = pcall(reload, old, parts, expected)
			if ok and __mainObject__.promptMsg then ok, err = false, __mainObject__.promptMsg end
			if not ok then
				assert(not strict, err)
				loads.failed = loads.failed + 1
				__mainObject__.promptMsg = nil
				wipeGlobalCache()
				partial = false
			end
		end
		if not partial then
			loadBuildFromXML(payload or xml, "Node Power")
			assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
		end
		loads[partial and "partial" or "full"] = loads[partial and "partial" or "full"] + 1
		if expected then
			-- Keep the calculator made before RefreshStatList. Full DPS uses its
			-- old DBs, while ordinary overrides build fresh DBs at the new level.
			assert(build.calcsTab.mainEnv.player.level == tonumber(initial) and build.characterLevel == tonumber(expected), "Auto level changed on XML reload")
		else
			build.calcsTab.miscCalculator = { calcs.getMiscCalculator(build, true, planSlots(lib, build)) }
		end
		lastXml, lastParts, cache = xml, parts, { full = {}, ehp = {}, standard = {}, ehpOnly = {}, defence = {} }
	end
	local tab = build.calcsTab
	-- Negative stat indices request a streaming search with no retained candidates.
	local selection = assert(data.powerStatList[math.abs(index)])
	tab.powerStat = selection
	local calc, base, full = tab:GetPowerCalculator()
	if shadow and not full then calc = shadow.wrap(calc, build) end
	-- Outputs without offence serve only the stats that need none
	local outputs = full and cache.full or tab:PowerSkipsOffence() and (selection.requiresEHP and cache.ehpOnly or cache.defence)
		or selection.requiresEHP and cache.ehp or cache.standard
	local function values(out)
		if selection.stat then
			return data.powerStatList.GetFromOutput(out, selection)
		end
		return out.CombinedDPS + (out.Minion and out.Minion.CombinedDPS or 0),
			out.LifeUnreserved, out.Armour, out.EnergyShieldRecoveryCap or out.EnergyShield,
			out.Evasion, out.LifeRegenRecovery, out.EnergyShieldRegenRecovery, out.Life
	end
	return function(id)
		if index > 0 and outputs[id] then return values(outputs[id]) end
		local nodes, remove = {}, false
		if type(id) == "string" then
			-- Use the exact override from the report, including alternate paths.
			local count = #id / ffi.sizeof("int")
			local ids = ffi.new("int[?]", count)
			ffi.copy(ids, id, #id)
			-- Search sends positive IDs only. Report paths carry a zero
			-- marker and an explicit operation before their signed IDs.
			local report = ids[0] == 0
			remove = report and ids[1] < 0
			for i = report and 2 or 0, count - 1 do
				local node = assert(build.spec.nodes[math.abs(ids[i])])
				assert((not not node.alloc) == (ids[i] < 0), "Path allocation changed on XML reload")
				nodes[node] = true
			end
		else
			local node = assert(build.spec.nodes[math.abs(id)])
			remove = id < 0
			assert((not not node.alloc) == remove, "Node allocation changed on XML reload")
			nodes[node] = true
		end
		local override = remove and { removeNodes = nodes } or { addNodes = nodes }
		if index < 0 then return values(calc(override)) end
		outputs[id] = snapshot(calc(override))
		return values(outputs[id])
	end, values(base)
end
