-- Puts the passive tree's links in node ID order before a build copies them. PassiveTree builds linkedId with
-- pairs(), whose order changes between launches, also upstream. It decides which of two equally long paths a node
-- gets, so two processes could compare different paths. Run by harness scripts that compare processes, on both
-- sides, after HeadlessWrapper.lua and before the build loads. The app itself keeps PoB's order.
local function sortLinks(tree)
	for _, node in pairs(tree.nodes) do
		if node.linkedId then table.sort(node.linkedId) end
	end
end
for _, tree in pairs(main.tree) do sortLinks(tree) end
local load = main.LoadTree
function main:LoadTree(version, ...)
	local known = self.tree[version]
	local tree = load(self, version, ...)
	if tree and not known then sortLinks(tree) end
	return tree
end
