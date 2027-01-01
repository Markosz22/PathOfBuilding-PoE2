-- Path of Building
--
-- Module: Native Items
-- For workers and checks, run before HeadlessWrapper.lua. PoB builds every unique and rare item at the start, half of its
-- starting time. Without a window only a unique item of a build looks for one, so the first look builds the lists.
--
local run = dofile
dofile = function(file)
	if file ~= "Launch.lua" then return run(file) end
	dofile = run
	run(file)
	local init = launch.OnInit
	function launch:OnInit()
		init(self)
		local main = self.main
		-- Without onFrameFuncs the start failed, and HeadlessWrapper.lua says why
		local load = main and main.onFrameFuncs and main.onFrameFuncs.LoadItems
		if not load then return end
		main.onFrameFuncs.LoadItems = nil
		setmetatable(main.uniqueDB.list, { __index = function(list, name)
			setmetatable(list, nil)
			while main.uniqueDB.loading or main.rareDB.loading do load() end
			return list[name]
		end })
	end
end
