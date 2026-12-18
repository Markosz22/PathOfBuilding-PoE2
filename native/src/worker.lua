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
loadfile = function(file) return load(absolute(file)) end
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
dofile("HeadlessWrapper.lua")
-- Each XML replaces a disposable build. Build:Shutdown must never autosave
-- it when a worker switches to a new snapshot.
main.disableDevAutoSave = true
local calcs = require("Modules.CalcBase")
local native = require("Modules.NativeCalcs")(ffi.load(runtime .. "../native/target/release/pob_power.dll"))
for name, func in pairs(native) do
	assert(calcs[name], "Unknown calculation " .. name)
	calcs[name] = func
end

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

local lastXml, cache
return function(xml, index)
	if xml ~= lastXml then
		wipeGlobalCache()
		loadBuildFromXML(xml, "Node Power")
		assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
		build.calcsTab.miscCalculator = { calcs.getMiscCalculator(build, true) }
		lastXml, cache = xml, { full = {}, ehp = {}, standard = {} }
	end
	local tab = build.calcsTab
	-- Negative stat indices request a streaming search with no retained candidates.
	local selection = assert(data.powerStatList[math.abs(index)])
	tab.powerStat = selection
	local calc, base, full = tab:GetPowerCalculator()
	local outputs = full and cache.full or selection.requiresEHP and cache.ehp or cache.standard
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
