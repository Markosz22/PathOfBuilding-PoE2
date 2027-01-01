-- Build shortest routes once per allocation mode, then only reconstruct
-- the requested path during hover and allocation.
local ffi = require("ffi")
ffi.cdef[[
typedef struct {
	unsigned int start, endIndex, ascendancy, mode;
	unsigned char allocated, locked, hidden, mastery, classStart, global;
} PobRouteNode;
typedef struct { unsigned int distance, root, step; } PobPathState;
typedef struct { unsigned int node, previous; } PobPathStep;
int pob_tree_paths(const PobRouteNode *, size_t, const unsigned int *, size_t,
	const unsigned int *, size_t, PobPathState *, PobPathStep *, size_t);
void pob_routes(const PobRouteNode *, size_t, const unsigned int *, size_t,
	const unsigned int *, size_t, unsigned int, int, unsigned int, unsigned int *);
]]
local lib = ffi.load("../native/target/release/pob_power.dll")
local array = ffi.typeof("unsigned int[?]")
local newTable = require("table.new")

local function topology(spec)
	local list, index, ascendancies = {}, {}, {}
	local edges = 0
	for _, node in pairs(spec.nodes) do
		list[#list + 1] = node
		index[node] = #list
		edges = edges + #node.linked
	end
	local nodes = ffi.new("PobRouteNode[?]", #list + 1)
	local links = array(edges)
	local offset, classes = 0, 0
	for i, node in ipairs(list) do
		local row = nodes[i]
		row.start = offset
		for _, other in ipairs(node.linked) do
			links[offset] = assert(index[other], "Missing passive link")
			offset = offset + 1
		end
		row.endIndex = offset
		local name = node.ascendancyName
		if name then
			if not ascendancies[name] then
				classes = classes + 1
				ascendancies[name] = classes
			end
			row.ascendancy = ascendancies[name]
		end
		row.mastery = node.type == "Mastery" and 1 or 0
		row.classStart = (node.type == "ClassStart" or node.type == "AscendClassStart") and 1 or 0
		row.global = (node.type == "Keystone" or node.type == "Socket" or node.containJewelSocket) and 1 or 0
	end
	return { list = list, index = index, nodes = nodes, links = links, edges = edges }
end

local function graph(spec, rebuilding)
	local g = spec.nativeTopology or topology(spec)
	spec.nativeTopology = g
	for i, node in ipairs(g.list) do
		local row = g.nodes[i]
		row.mode = node.allocMode or 0
		row.allocated = node.alloc and 1 or 0
		row.hidden = node.variantRequirement and (not node.variantRequirement.effectId or not spec:IsNodeVariantVisible(node)) and 1 or 0
		row.locked = 0
		if node.unlockConstraint then
			for _, id in ipairs(node.unlockConstraint.nodes) do
				-- The reference only dereferences reached prerequisites.
				if not spec.nodes[id] then return end
				if not spec.nodes[id].alloc then
					row.locked = 1
					break
				end
			end
		end
	end
	if rebuilding then return g end
	local roots, count = array(#g.list + 1), 0
	for _, node in pairs(spec.allocNodes) do
		roots[count] = assert(g.index[node], "Missing allocated passive")
		count = count + 1
	end
	g.roots, g.count, g.routes, g.promotions = roots, count, {}, {}
	return g
end

local function allocation(spec, target, mode, allocatedOnly, skipRoot)
	local g = spec.nativePathCache or graph(spec)
	if not g then return spec:GetAllocationPathLua(target, mode, allocatedOnly, skipRoot) end
	spec.nativePathCache = g
	local current = g.index[target]
	if not current or g.nodes[current].hidden ~= 0 then return end
	local cache = allocatedOnly and g.promotions or g.routes
	-- Promotion normally skips a weapon-set node. It is already excluded
	-- from the normal roots used by the allocated-only search.
	local skip = skipRoot and g.index[skipRoot] or 0
	if allocatedOnly and skip > 0 and g.nodes[skip].mode ~= 0 then skip = 0 end
	local prev = skip == 0 and cache[mode]
	if not prev then
		prev = array(#g.list + 1)
		lib.pob_routes(g.nodes, #g.list + 1, g.links, g.edges, g.roots, g.count,
			mode, allocatedOnly and 1 or 0, skip, prev)
		if skip == 0 then cache[mode] = prev end
	end
	if prev[current] == 0 then return end
	local path = {}
	while prev[current] ~= current do
		path[#path + 1] = g.list[current]
		current = prev[current]
	end
	path.root = g.list[current]
	return path
end

local function buildPaths(spec, roots)
	if #roots == 0 then return true end
	local g = graph(spec, true)
	if not g then return false end
	local indices = array(#roots)
	for i, root in ipairs(roots) do indices[i-1] = assert(g.index[root], "Missing passive root") end
	local size = #g.list + 1
	if not g.states then
		g.states = ffi.new("PobPathState[?]", size)
		g.capacity = 2 * size
		g.steps = ffi.new("PobPathStep[?]", g.capacity)
	end
	local states, steps = g.states, g.steps
	repeat
		-- Alternate class starts improve paths from the first pass. Do not
		-- replace a path table unless this pass reached it with a better route.
		for i, node in ipairs(g.list) do
			local state = states[i]
			state.distance = node.pathDist or 0xffffffff
			state.root = node.pathRoot and assert(g.index[node.pathRoot]) or 0
			state.step = 0xffffffff
		end
		local ok = lib.pob_tree_paths(g.nodes, size, g.links, g.edges, indices, #roots, states, steps, g.capacity)
		if ok == 0 then
			g.capacity = g.capacity * 2
			steps = ffi.new("PobPathStep[?]", g.capacity)
			g.steps = steps
		end
	until ok == 1
	for i, node in ipairs(g.list) do
		local state = states[i]
		local step = state.step
		if step ~= 0xffffffff then
			local path = node.path and wipeTable(node.path) or newTable(state.distance, 0)
			local pos = 1
			while step ~= 0 do
				local entry = steps[step]
				path[pos] = g.list[entry.node]
				pos = pos + 1
				step = entry.previous
			end
			node.path, node.pathRoot, node.pathDist = path, g.list[state.root], state.distance
		end
	end
	return true
end

return { allocation = allocation, buildPaths = buildPaths }
