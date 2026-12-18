-- Build shortest routes once per allocation mode, then only reconstruct
-- the requested path during hover and allocation.
local ffi = require("ffi")
ffi.cdef[[
typedef struct {
	unsigned int start, endIndex, ascendancy, mode;
	unsigned char allocated, locked, hidden, mastery, classStart, global;
} PobRouteNode;
void pob_routes(const PobRouteNode *, size_t, const unsigned int *, size_t,
	const unsigned int *, size_t, unsigned int, int, unsigned int, unsigned int *);
]]
local lib = ffi.load("../native/target/release/pob_power.dll")
local array = ffi.typeof("unsigned int[?]")

local function graph(spec)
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
		row.mode = node.allocMode or 0
		row.allocated = node.alloc and 1 or 0
		row.mastery = node.type == "Mastery" and 1 or 0
		row.classStart = (node.type == "ClassStart" or node.type == "AscendClassStart") and 1 or 0
		row.global = (node.type == "Keystone" or node.type == "Socket" or node.containJewelSocket) and 1 or 0
		if node.variantRequirement and (not node.variantRequirement.effectId or not spec:IsNodeVariantVisible(node)) then
			row.hidden = 1
		end
		if node.unlockConstraint then
			for _, id in ipairs(node.unlockConstraint.nodes) do
				if not spec.nodes[id].alloc then
					row.locked = 1
					break
				end
			end
		end
	end
	local roots, count = array(#list + 1), 0
	for _, node in pairs(spec.allocNodes) do
		roots[count] = assert(index[node], "Missing allocated passive")
		count = count + 1
	end
	return {
		list = list, index = index, nodes = nodes, links = links, edges = edges,
		roots = roots, count = count, routes = {}, promotions = {},
	}
end

return function(spec, target, mode, allocatedOnly, skipRoot)
	local g = spec.nativePathCache or graph(spec)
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
