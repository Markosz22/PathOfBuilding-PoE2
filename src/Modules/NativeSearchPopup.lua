local Search = require("Modules.NativeSearch")

return function(treeTab)
	local build = treeTab.build
	local stat = build.calcsTab.powerStat
	local controls = {}
	local search
	local function stop()
		if search then
			search:close()
			search = nil
		end
	end
	local function close()
		stop()
		main:ClosePopup()
	end

	controls.points = new("LabelControl"):LabelControl(nil, { -126, 29, 0, 16 }, "Point budget")
	controls.budget = new("EditControl"):EditControl(nil, { -36, 27, 74, 20 }, "8", nil, "%D", 3)
	controls.budget.enabled = function() return not search end
	controls.status = new("LabelControl"):LabelControl(nil, { 0, 60, 0, 16 }, "Search single paths and pairs of paths at the current character level.")
	controls.score = new("LabelControl"):LabelControl(nil, { 0, 81, 0, 16 }, "Only improvements are shown.")
	controls.list = new("ListControl"):ListControl(nil, { 0, 107, 470, 208 }, 18, "VERTICAL", false)
	controls.list.colLabels = true
	controls.list.colList = {
		{ width = 270, label = "Passive" },
		{ width = 102, label = "Type" },
		{ width = 74, label = "Node ID" },
	}
	function controls.list:GetRowValue(column, index, node)
		return column == 1 and node.dn or column == 2 and node.type or tostring(node.id)
	end
	function controls.list:OnSelClick(index, node)
		treeTab.jumpToNode, treeTab.jumpToX, treeTab.jumpToY = true, node.x, node.y
		close()
	end
	controls.hint = new("LabelControl"):LabelControl(nil, { 0, 325, 0, 16 }, "Click a row to stop and focus that passive. No points are spent.")
	controls.limit = new("LabelControl"):LabelControl(nil, { 0, 346, 0, 16 }, "^8Check allocation restrictions and attribute choices in the tree.")
	controls.close = new("ButtonControl"):ButtonControl(nil, { 0, 375, 90, 21 }, "Close", close)
	controls.run = new("ButtonControl"):ButtonControl(nil, { 79, 27, 125, 20 },
		function() return search and "Stop" or "Search paths" end, function()
			if search then
				stop()
				controls.status.label = "Stopped. Results are provisional."
				return
			end
			controls.list.list = {}
			controls.list.selValue, controls.list.selIndex = nil, nil
			controls.score.label = ""
			local job, err = Search.prepare(build, stat, tonumber(controls.budget.buf))
			if job then
				local started
				started, err = job:start(false)
				if started then search = job end
			end
			controls.status.label = err or "Starting search..."
		end)

	local popup = main:OpenPopup(510, 410, "Passive search  /  "..stat.label, controls, "run", "budget", "close")
	local draw = popup.Draw
	function popup:Draw(viewPort)
		if search then
			local status, err = search:poll()
			if err then
				stop()
				controls.status.label = "^1Search failed. See the error message."
				main:OpenMessagePopup("Passive search", err)
				return
			end
			local row = search.row
			controls.status.label = string.format("%s   %d combinations checked", status == 1 and "Finished" or "Searching...", tonumber(row.completed))
			controls.score.label = row.count == 0 and "No improvement found yet." or
				string.format("Best score change   ^2%+.8g^7    /    %d points", row.score, tonumber(row.count))
			local list = controls.list.list
			for i = 1, tonumber(row.count) do
				list[i] = build.spec.nodes[search.result[i-1]]
			end
			for i = #list, tonumber(row.count) + 1, -1 do list[i] = nil end
			if status == 1 then
				if row.count == 0 then controls.score.label = "No improvement within this budget." end
				stop()
			end
		end
		draw(self, viewPort)
	end
end
