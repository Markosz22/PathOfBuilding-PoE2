-- Run unchanged in a clean upstream checkout and in the native fork.
local input = ...
package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
local ffi = require("ffi")
ffi.cdef[[void Sleep(unsigned long);]]
arg = {}
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
dofile("HeadlessWrapper.lua")
main.disableDevAutoSave = true
if input == "minion" then
	newBuild()
	build.skillsTab:PasteSocketGroup("Skeletal Sniper 20/0  1")
	build.skillsTab.socketGroupList[1].includeInFullDPS = true
	build.buildFlag = true
	runCallback("OnFrame")
	runCallback("OnFrame")
else
	local file = assert(io.open(input, "rb"))
	loadBuildFromXML(file:read("*a"))
	file:close()
end
assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
local tab = build.calcsTab
local lines, bytes = {}, ffi.new("double[1]")
local function collect(prefix, output)
	for key, value in pairs(output) do
		local name = prefix .. "." .. key
		if type(value) == "number" then
			bytes[0] = value
			local hex = ffi.string(bytes, 8):gsub(".", function(c) return ("%02x"):format(c:byte()) end)
			lines[#lines+1] = name .. "=" .. hex
		elseif type(value) == "table" and (key == "MainHand" or key == "OffHand" or key == "Minion") then
			collect(name, value)
		end
	end
end
collect("MAIN", tab.mainOutput)
collect("CALCS", tab.calcsOutput)
assert(#lines > 0, "Empty build output")
local native = os.getenv("POB_POWER_THREADS")
local runs = 0
if native then
	local power = require("Modules.NativePower")
	local calculate = power.calculate
	power.calculate = function(...)
		local scores = assert(calculate(...), "Unexpected serial fallback")
		runs = runs + 1
		return scores
	end
end
local stats = { "CombinedDPS", "combined", "Life", "FullDPS", "TotalEHP", "PhysicalTakenHit" }
if input == "minion" then stats[#stats+1] = "MinionLife" end
for _, stat in ipairs(stats) do
	tab.powerStat, tab.powerMax, tab.pathPowerQueue = nil, nil, nil
	for _, entry in ipairs(data.powerStatList) do
		if entry.stat == stat or (stat == "combined" and entry.combinedOffDef) then
			tab.powerStat = entry
			break
		end
	end
	assert(tab.powerStat, "Missing ranking " .. stat)
	local before, start = runs, os.clock()
	local function calculate()
		tab:PowerBuilder()
		if tab.pathPowerQueue then tab:PathPowerBuilder() end
	end
	if native then
		local co = coroutine.create(calculate)
		repeat
			assert(coroutine.resume(co))
			assert(os.clock() - start < 300, "Power timeout")
			ffi.C.Sleep(0)
		until coroutine.status(co) == "dead"
		assert(runs > before, "No native calculation for " .. stat)
	else
		calculate()
	end
	collect(stat .. ".max", tab.powerMax)
	local n = #lines
	for id, node in pairs(build.spec.nodes) do
		collect(stat .. "." .. id, node.power)
	end
	assert(#lines > n, "Empty ranking " .. stat)
end
table.sort(lines)
return table.concat(lines, "\n")
