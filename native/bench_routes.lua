local log, file = ...
if file then
	local input = assert(io.open(file, "rb"))
	loadBuildFromXML(input:read("*a"))
	input:close()
else
	newBuild()
end
local spec = build.spec
-- Share the live graph and allocation state, but resolve every routing
-- method, including the predicates called during traversal, from the pin.
local oracle = {}
if referencePassiveSpec then
	setfenv(assert(loadstring(referencePassiveSpec, "@reference/PassiveSpec.lua")), setmetatable({
		newClass = function(name)
			assert(name == "PassiveSpec")
			return oracle
		end,
	}, { __index = _G }))()
	for _, name in ipairs({ "GetAllocationPath", "GetEffectiveAllocationPath", "BuildNodePathsToRootNodes",
		"CanPathThroughAllocMode", "IsNodeVariantVisible" }) do
		assert(type(oracle[name]) == "function", "Missing upstream PassiveSpec:"..name)
	end
else
	oracle.GetAllocationPath = spec.GetAllocationPathLua
end
setmetatable(oracle, { __index = spec })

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
	local function time(label, tree)
		local times = {}
		local start = now()
		tree:GetEffectiveAllocationPath(hover[1])
		local first = now() - start
		for i = 1, 2000 do
			local target = hover[(i-1) % #hover + 1]
			start = now()
			tree:GetEffectiveAllocationPath(target)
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
	time("Native", spec)
	time("Lua", oracle)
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
	for i, node in ipairs(targets) do reference[i] = oracle:GetAllocationPath(node, mode) end
	local luaElapsed = os.clock() - luaStart
	for i, node in ipairs(targets) do
		check(node, mode, paths[i], reference[i])
	end
	log(("Set %d | %d exact paths | Lua %.3fs | native %.3fs"):format(mode, #targets, luaElapsed, elapsed))
	io.flush()
end
for _, node in pairs(spec.allocNodes) do
	local mode = node.allocMode or 0
	check(node, mode, spec:GetAllocationPath(node, mode, true, node), oracle:GetAllocationPath(node, mode, true, node))
end

local passes, compared, luaTime, nativeTime = 0, 0, 0, 0
local adapter, buildPaths
if referencePassiveSpec then
	local native = spec.BuildNodePathsToRootNodes
	adapter = require("Modules.NativePaths")
	buildPaths = adapter.buildPaths
	local dispatched
	adapter.buildPaths = function(...)
		dispatched = buildPaths(...)
		return dispatched
	end

	local function snapshot(copyPaths)
		local state = {}
		for nodeId, node in pairs(spec.nodes) do
			local path = node.path
			if copyPaths and path then path = { unpack(path) } end
			state[nodeId] = { dist = node.pathDist, root = node.pathRoot, path = path }
		end
		return state
	end
	local function restore(state)
		for id, before in pairs(state) do
			local node = spec.nodes[id]
			node.pathDist, node.pathRoot, node.path = before.dist, before.root, before.path
		end
	end
	local function checkRootPaths(roots, extra)
		-- Both implementations can wipe existing paths in place. Copy the
		-- arrays for the second pass but keep the same node identities.
		local before = snapshot(true)
		local start = os.clock()
		assert(oracle:BuildNodePathsToRootNodes(roots) == nil)
		luaTime = luaTime + os.clock() - start
		local expected = snapshot()
		restore(before)
		if extra then before = snapshot(true) end
		start = os.clock()
		dispatched = false
		assert(native(spec, roots) == nil and dispatched, "Root path calculation fell back to Lua")
		nativeTime = nativeTime + os.clock() - start
		passes = passes + 1
		for id, row in pairs(expected) do
			local node = spec.nodes[id]
			local label = ("pass %d, node %d"):format(passes, id)
			assert(node.pathDist == row.dist and node.pathRoot == row.root, "Distance or root differs for "..label)
			assert((node.path == nil) == (row.path == nil), "Missing or unexpected path for "..label)
			if row.path then
				assert(#node.path == #row.path, "Path length differs for "..label)
				for i, step in ipairs(row.path) do
					assert(node.path[i] == step, "Different root path at step "..i.." for "..label)
				end
			end
			compared = compared + 1
		end
		if extra then restore(before) end
	end

	-- Intercept both passes so the initial distances and root order come
	-- directly from BuildAllDependsAndPaths, including after each tree edit.
	local alternate
	for _, node in ipairs(targets) do
		if node.type == "ClassStart" and not node.alloc then
			alternate = node
			break
		end
	end
	assert(alternate, "No alternate class start")
	local first = true
	function spec:BuildNodePathsToRootNodes(roots)
		if first and #roots > 1 then
			local reversed = {}
			for i = #roots, 1, -1 do reversed[#reversed + 1] = roots[i] end
			checkRootPaths(reversed, true)
		end
		checkRootPaths(roots)
		if first then checkRootPaths({ alternate }, true) end
		first = not first
	end
	spec:BuildAllDependsAndPaths()
end
if not file then
	allocate(28992, 2)
	local target = spec.nodes[28992]
	check(target, 2, spec:GetAllocationPath(target, 2), oracle:GetAllocationPath(target, 2))
	spec:DeallocNode(target)
	assert(not spec.nativePathCache)
	check(target, 2, spec:GetAllocationPath(target, 2), oracle:GetAllocationPath(target, 2))
end
log("Promotion and skipped-root paths matched Lua")
if referencePassiveSpec then
	spec.BuildNodePathsToRootNodes = nil
	adapter.buildPaths = buildPaths
	assert(passes >= (file and 3 or 12) and compared == #targets * passes, "Incomplete root path checks")
	log(("Root distances and ordered paths matched pinned Lua | %d passes | %d nodes | Lua %.3fs | native %.3fs"):format(
		passes, compared, luaTime, nativeTime))
end
