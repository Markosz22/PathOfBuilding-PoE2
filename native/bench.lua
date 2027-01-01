package.path = "../runtime/lua/?.lua;../runtime/lua/?/init.lua;" .. package.path
package.cpath = "../runtime/?.dll;" .. package.cpath
arg = {}
local ffi = require("ffi")
ffi.cdef[[void Sleep(unsigned long);]]
local log = print
print = function() end
io.read = function() error(__mainObject__.promptMsg) end
dofile("Modules/NativeItems.lua")
dofile("HeadlessWrapper.lua")
if os.getenv("POB_BENCH_SLOTS") then
	return assert(loadfile("../native/bench_slots.lua"))(log, ffi.load("../native/target/release/pob_power.dll"))
end
if os.getenv("POB_STORE_MODE") then
	return assert(loadfile("../native/bench_store.lua"))(log, ffi.load("../native/target/release/pob_power.dll"))
end
local file = os.getenv("POB_BENCH_XML")
if os.getenv("POB_BENCH_ROUTES") then
	return assert(loadfile("../native/bench_routes.lua"))(log, file)
end
if file then
	local input = assert(io.open(file, "rb"))
	loadBuildFromXML(input:read("*a"))
	input:close()
	-- Loading can change the automatic level. The next frame applies it.
	build.buildFlag = true
	runCallback("OnFrame")
	assert(not __mainObject__.promptMsg, __mainObject__.promptMsg)
else
	newBuild()
	build.skillsTab:PasteSocketGroup((os.getenv("POB_BENCH_SKILL") or "Fireball") .. " 20/0  1")
	build.skillsTab.socketGroupList[1].includeInFullDPS = true
	local target
	for id, node in pairs(build.spec.nodes) do
		if node.pathDist == 8 and node.type == "Notable" and (not target or id < target.id) then
			target = node
		end
	end
	build.spec:AllocNode(assert(target))
	build.buildFlag = true
	runCallback("OnFrame")
	-- Auto level updates after the allocation frame.
	runCallback("OnFrame")
end
local tab = build.calcsTab
if os.getenv("POB_SWEEP_COUNT") then
	return assert(loadfile("../native/bench_ehp.lua"))(tab.calcs, nil, log)
end
-- The main state must provide an independent Lua oracle, including its base pass.
local function bits(n) return ffi.string(ffi.new("double[1]", n), 8) end
local function outputs()
	local result = {}
	local function collect(prefix, output)
		for key, value in pairs(output) do
			local name = prefix .. "." .. key
			if type(value) == "number" then
				result[name] = value
			elseif type(value) == "table" and (key == "MainHand" or key == "OffHand" or key == "Minion") then
				collect(name, value)
			end
		end
	end
	collect("MAIN", tab.mainOutput)
	collect("CALCS", tab.calcsOutput)
	return result
end
local initial = outputs()
-- Native dispatch in this state's application pass, before any sweep calls an
-- adapter directly. native/audit/ports.py requires native calls per stage.
do
	local dispatch, names = {}, {}
	for _, module in ipairs({ "NativeDefence", "NativeModifiers", "NativeOffence" }) do
		for name, counter in pairs(require("Modules." .. module).counts) do
			assert(not dispatch[name], "Duplicate dispatch counter " .. name)
			dispatch[name] = counter
			names[#names + 1] = name
		end
	end
	table.sort(names)
	for _, name in ipairs(names) do
		local counter, reasons = dispatch[name], {}
		for reason in pairs(counter) do
			if reason ~= "native" then reasons[#reasons + 1] = reason end
		end
		table.sort(reasons)
		local line = { "Native dispatch " .. name, "native " .. counter.native }
		for _, reason in ipairs(reasons) do line[#line + 1] = reason .. " " .. counter[reason] end
		log(table.concat(line, " | "))
	end
end
if os.getenv("POB_BENCH_DISPATCH") then return end
local native = {}
for name, original in pairs(require("Modules.NativePower").reference) do
	native[name], tab.calcs[name] = tab.calcs[name], original
end
build.buildFlag = true
runCallback("OnFrame")
if os.getenv("POB_SEARCH_STAT") and not referenceCalcs then
	return assert(loadfile("../native/search.lua"))(log)
end
local function check(name, a, b, uncapped)
	local lua = tab.calcs[name](a, b, uncapped)
	local rust = native[name](a, b, uncapped)
	if lua ~= rust or (lua == 0 and 1/lua ~= 1/rust) then
		error(string.format("%s(%.17g, %.17g) Lua %.17g vs Rust %.17g", name, a, b, lua, rust))
	end
end
local function checkInputs(a, b)
	check("hitChance", a, b)
	check("hitChance", a, b, true)
	check("monsterHitChance", a, b)
	check("deflectChance", a, b)
	check("armourReductionF", a, b)
end
for _, a in ipairs({ -100, -1, 0, 0.5, 1, 100, 1e9 }) do
	for _, b in ipairs({ -1, 0, 0.5, 1, 100, 1e9 }) do checkInputs(a, b) end
end
for i = 1, 200000 do checkInputs(i % 7919 - 100, (i * 17 % 3571) / 3) end
log("Defence sweep matched Lua")
assert(loadfile("../native/bench_resources.lua"))(tab.calcs, native, log)
assert(loadfile("../native/bench_ehp.lua"))(tab.calcs, native.simulateHits, log)
assert(loadfile("../native/bench_offence.lua"))(tab.calcs, native, log)
-- Load upstream methods without registering duplicate classes.
local function referenceClass(class)
	local methods = {}
	local chunk = assert(loadstring(_G["reference"..class], "@reference/"..class..".lua"))
	setfenv(chunk, setmetatable({ newClass = function(name)
		assert(name == class)
		return methods
	end }, { __index = _G }))()
	return methods
end
local store = referenceModStore and referenceClass("ModStore")
assert(loadfile("../native/bench_modifiers.lua"))(tab.calcs, native, store, log, referenceModDB and referenceClass("ModDB"))
if referenceCalcs then
	assert(loadfile("../native/bench_resistances.lua"))(tab.calcs, native, store, referenceClass("ModDB"), log)
	for _, class in ipairs({ "ModDB", "ModList" }) do
		local mt = getmetatable(new(class))
		mt.EvalMod = assert(store.EvalMod)
		mt.ScaleAddMod = assert(store.ScaleAddMod)
		for name, method in pairs(referenceClass(class)) do mt[name] = method end
	end
	-- These modules install their functions into the existing CalcBase table.
	-- Only the serial state is changed. Worker states keep the working tree.
	for _, module in ipairs({ "CalcSetup", "CalcDefence", "CalcOffence", "Calcs" }) do
		assert(loadstring(_G["reference"..module], "@reference/"..module..".lua"))()
	end
	wipeGlobalCache()
	build.buildFlag = true
	runCallback("OnFrame")
end
local serialOutputs, count = outputs(), 0
for name, value in pairs(initial) do
	local other = assert(serialOutputs[name], "Missing Lua output " .. name)
	assert(bits(value) == bits(other), string.format("%s native %.17g vs Lua %.17g", name, value, other))
	count = count + 1
end
for name in pairs(serialOutputs) do assert(initial[name], "Missing native output " .. name) end
log(count .. " Main and Calcs numeric outputs matched Lua")
if os.getenv("POB_SEARCH_STAT") then
	return assert(loadfile("../native/search.lua"))(log)
end
tab.nodePowerMaxDepth = tonumber(os.getenv("POB_BENCH_DEPTH"))
local export = os.getenv("POB_BENCH_EXPORT")
if export then
	local out = assert(io.open(export, "wb"))
	out:write(assert(build:SaveDB("code")))
	out:close()
end
local function run(parallel)
	tab.powerMax, tab.pathPowerQueue = nil, nil
	local start, longest, paths = os.clock(), 0, 0
	local function report()
		if tab.pathPowerQueue then
			paths = #tab.pathPowerQueue.list
			tab:PathPowerBuilder()
		end
	end
	if parallel then
		local originalLog = ConPrintf
		ConPrintf = function(format, ...)
			if format:find("Node Power", 1, true) then log(string.format(format, ...)) end
			return originalLog(format, ...)
		end
		local co = coroutine.create(function()
			tab:PowerBuilder()
			report()
		end)
		local original = tab.miscCalculator[1]
		tab.miscCalculator[1] = function()
			error("Unexpected serial fallback for "..(tab.powerStat.stat or "combined").." ("..(tab.pathPowerQueue and "path" or "single")..")")
		end
		repeat
			local before = os.clock()
			assert(coroutine.resume(co, tab))
			longest = math.max(longest, os.clock() - before)
			if coroutine.status(co) == "dead" then break end
			-- Sleep(1) can round up to a full Windows timer tick.
			ffi.C.Sleep(0)
			assert(os.clock() - start < 300, "Power timeout")
		until false
		tab.miscCalculator[1] = original
		ConPrintf = originalLog
	else
		tab:PowerBuilder()
		report()
	end
	local elapsed = os.clock() - start
	local snapshot = { max = tab.powerMax }
	for id, node in pairs(build.spec.nodes) do
		snapshot[id] = copyTable(node.power)
	end
	return snapshot, elapsed, longest, paths
end

local function compare(a, b)
	for id, values in pairs(a) do
		for field, v in pairs(values) do
			local other = b[id][field]
			if type(v) == "number" and type(other) == "number" then
				assert(bits(v) == bits(other), string.format("%s %s %.17g vs %.17g", id, field, v, other))
			else
				assert(v == other, tostring(id) .. " " .. field)
			end
		end
	end
end

local stats = { "CombinedDPS", "combined", "Life", "FullDPS", "TotalEHP", "PhysicalTakenHit", "CombinedDPS" }
if tab.mainOutput.Minion then table.insert(stats, "MinionLife") end
for _, stat in ipairs(stats) do
	local checked = false
	for _, entry in ipairs(data.powerStatList) do
		if entry.stat == stat or (stat == "combined" and entry.combinedOffDef) then
			tab.powerStat = entry
			local result, parallel, longest, paths = run(true)
			local reference, serial = run(false)
			compare(reference, result)
			compare(result, reference)
			log(string.format("%s exact | %d paths | Lua %.3fs | workers %.3fs | %.2fx | longest resume %.1fms",
				stat, paths, serial, parallel, serial / parallel, longest * 1000))
			io.flush()
			checked = true
			break
		end
	end
	assert(checked, "Missing Node Power ranking " .. stat)
end
