local log, file = ...
if file then
	local input = assert(io.open(file, "rb"))
	loadBuildFromXML(input:read("*a"))
	input:close()
else
	newBuild()
end
local spec = build.spec
local function check(node, mode, actual, expected)
	local label = ("node %d, set %d"):format(node.id, mode)
	if not expected then
		assert(not actual, "Unexpected route for " .. label)
		return
	end
	assert(actual and #actual == #expected and actual.root == expected.root, "Path or root differs for " .. label)
	for i, other in ipairs(expected) do
		assert(actual[i] == other, "Different branch at step " .. i .. " for " .. label)
	end
end

local function allocate(id, mode)
	local node = assert(spec.nodes[id])
	spec.allocMode = mode
	spec:AllocNode(node)
	assert(node.alloc and node.allocMode == mode)
	assert(not spec.nativePathCache, "Tree edit retained old paths")
end

if not file then
	-- Same branch as TestPassiveSpec's weapon-set detour.
	allocate(56651, 0)
	allocate(35324, 0)
	allocate(35660, 1)
	allocate(18548, 1)
end

local targets = {}
for _, node in pairs(spec.nodes) do targets[#targets + 1] = node end
table.sort(targets, function(a, b) return a.id < b.id end)

-- Time the same function used by PassiveTreeView. Restrict this measurement
-- to paths where weapon-set routing has to avoid a socket or keystone.
local function measureHover()
	local ffi = require("ffi")
	ffi.cdef[[
	int QueryPerformanceCounter(int64_t *);
	int QueryPerformanceFrequency(int64_t *);
	]]
	local counter = ffi.new("int64_t[1]")
	assert(ffi.C.QueryPerformanceFrequency(counter) ~= 0)
	local frequency = tonumber(counter[0])
	local function now()
		ffi.C.QueryPerformanceCounter(counter)
		return tonumber(counter[0])
	end
	local hover = {}
	for _, node in ipairs(targets) do
		if node.path and not node.alloc and #node.intuitiveLeapLikesAffecting == 0 then
			for _, step in ipairs(node.path) do
				if not step.alloc and (step.type == "Keystone" or step.type == "Socket" or step.containJewelSocket) then
					hover[#hover + 1] = node
					break
				end
			end
		end
	end
	if #hover == 0 then return end
	local function time(label)
		local times = {}
		local start = now()
		spec:GetEffectiveAllocationPath(hover[1])
		local first = now() - start
		for i = 1, 2000 do
			local target = hover[(i-1) % #hover + 1]
			start = now()
			spec:GetEffectiveAllocationPath(target)
			times[i] = now() - start
		end
		table.sort(times)
		local us = 1000000 / frequency
		log(("%s | %d hover targets | first %.1f us | p50 %.1f us | p99 %.1f us | max %.1f us"):format(
			label, #hover, first * us, times[1000] * us, times[1980] * us, times[2000] * us))
	end
	local oldMode = spec.allocMode
	spec.allocMode = 2
	spec.nativePathCache = nil
	time("Native")
	spec.GetAllocationPath = spec.GetAllocationPathLua
	time("Lua")
	spec.GetAllocationPath = nil
	spec.allocMode = oldMode
	spec.nativePathCache = nil
end
measureHover()

for mode = 0, 3 do
	local paths = {}
	local start = os.clock()
	for i, node in ipairs(targets) do paths[i] = spec:GetAllocationPath(node, mode) end
	local elapsed = os.clock() - start
	assert(spec.nativePathCache, "Native route search was disabled")
	local luaStart = os.clock()
	local reference = {}
	for i, node in ipairs(targets) do reference[i] = spec:GetAllocationPathLua(node, mode) end
	local luaElapsed = os.clock() - luaStart
	for i, node in ipairs(targets) do
		check(node, mode, paths[i], reference[i])
	end
	log(("Set %d | %d exact paths | Lua %.3fs | native %.3fs"):format(mode, #targets, luaElapsed, elapsed))
	io.flush()
end
for _, node in pairs(spec.allocNodes) do
	local mode = node.allocMode or 0
	check(node, mode, spec:GetAllocationPath(node, mode, true, node), spec:GetAllocationPathLua(node, mode, true, node))
end
if not file then
	allocate(28992, 2)
	local target = spec.nodes[28992]
	check(target, 2, spec:GetAllocationPath(target, 2), spec:GetAllocationPathLua(target, 2))
	spec:DeallocNode(target)
	assert(not spec.nativePathCache)
	check(target, 2, spec:GetAllocationPath(target, 2), spec:GetAllocationPathLua(target, 2))
end
log("Promotion and skipped-root paths matched Lua")
