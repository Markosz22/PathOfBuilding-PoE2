-- Experimental Windows development backend. Loaded only when explicitly enabled.
local ffi = require("ffi")
ffi.cdef[[
typedef struct { double primary, defence; } PobScore;
void pob_prepare_v1(size_t);
void *pob_start(const char *, size_t, int, const double *, size_t, const int *, const unsigned int *, size_t, size_t);
int pob_poll(void *, PobScore *, char *);
void pob_drop(void *);
]]
local lib = ffi.load("../native/target/release/pob_power.dll")
local native
local reference = {}

local function install(calcs, threads)
	native = native or require("Modules.NativeCalcs")(lib)
	lib.pob_prepare_v1(threads)
	for name, func in pairs(native) do
		reference[name] = reference[name] or assert(calcs[name], "Unknown calculation " .. name)
		calcs[name] = func
	end
end

local function cancel(tab)
	if tab.nativePowerRequest then
		lib.pob_drop(ffi.gc(tab.nativePowerRequest, nil))
		tab.nativePowerRequest = nil
	end
end

local function collectNodes(tab, distances, cacheKey)
	local keys, ids, seen = {}, {}, {}
	for _, bucket in ipairs(distances) do
		local distance = bucket[1]
		if tab.nodePowerMaxDepth and distance > tab.nodePowerMaxDepth then break end
		for id, node in pairs(bucket[2]) do
			if node.alloc or not (distance == 1000 and node.ascendancyName) then
				if id <= 0 or id > 2147483647 then return end
				local key = cacheKey(tab.mainEnv, node) .. (node.alloc and "_remove" or "")
				if not seen[key] then
					seen[key] = true
					keys[#keys + 1] = key
					ids[#ids + 1] = node.alloc and -id or id
				end
			end
		end
	end
	return keys, ids
end

local function collectPaths(queue)
	local keys, ids = {}, {}
	local offsets = ffi.new("unsigned int[?]", #queue.list + 1)
	for index, entry in ipairs(queue.list) do
		local path = {}
		for node in pairs(entry.override.addNodes or entry.override.removeNodes) do
			if not node.id or node.id <= 0 or node.id > 2147483647 then return end
			path[#path + 1] = node.alloc and -node.id or node.id
		end
		table.sort(path)
		-- A removal can include unallocated dependencies. Prefix report
		-- paths with the operation and keep the sign for the XML check.
		ids[#ids + 1] = 0
		ids[#ids + 1] = entry.override.removeNodes and -1 or 1
		for _, id in ipairs(path) do ids[#ids + 1] = id end
		offsets[index] = #ids
		keys[index] = index
	end
	return keys, ids, offsets
end

local function calculate(tab, distances, cacheKey, base, threads)
	local selection = tab.powerStat or data.powerStatList[1]
	local stat
	for index, entry in ipairs(data.powerStatList) do
		if entry == selection then
			stat = index
			break
		end
	end
	if not stat or selection.ignoreForNodes then return end
	local keys, ids, offsets
	if distances then
		keys, ids = collectNodes(tab, distances, cacheKey)
	else
		keys, ids, offsets = collectPaths(tab.pathPowerQueue)
	end
	if not ids or #ids == 0 then return end
	local values = ffi.new("double[8]")
	if selection.stat then
		values[0] = data.powerStatList.GetFromOutput(base, selection)
	else
		values[0] = base.CombinedDPS + (base.Minion and base.Minion.CombinedDPS or 0)
		values[1], values[2] = base.LifeUnreserved, base.Armour
		values[3] = base.EnergyShieldRecoveryCap or base.EnergyShield
		values[4], values[5] = base.Evasion, base.LifeRegenRecovery
		values[6], values[7] = base.EnergyShieldRegenRecovery, base.Life
	end
	local xml = assert(tab.build:SaveDB("Node Power"))
	local request = lib.pob_start(xml, #xml, stat, values, selection.stat and 1 or 8,
		ffi.new("int[?]", #ids, ids), offsets, #keys, threads)
	if request == nil then
		ConPrintf("Unable to start Node Power workers. Using Lua.")
		return
	end
	tab.nativePowerRequest = ffi.gc(request, lib.pob_drop)
	local results, message = ffi.new("PobScore[?]", #keys), ffi.new("char[1024]")
	while true do
		local done = lib.pob_poll(request, results, message)
		if done < 0 then
			cancel(tab)
			ConPrintf("Node Power worker failed. Using Lua. %s", ffi.string(message))
			return
		end
		if done == #keys then break end
		if tab.build.powerBuilderProgressCallback then
			tab.build.powerBuilderProgressCallback(math.floor(done / #keys * 100), not distances)
		end
		coroutine.yield()
	end
	cancel(tab)
	local scores = {}
	for i, key in ipairs(keys) do
		scores[key] = { results[i-1].primary, results[i-1].defence }
	end
	return scores
end

return { calculate = calculate, cancel = cancel, install = install, reference = reference }
