return function(lib)
	local functions = require("Modules.NativeDefence")(lib)
	for _, module in ipairs({ "Modules.NativeOffence", "Modules.NativeModifiers" }) do
		for name, func in pairs(require(module)(lib)) do
			functions[name] = func
		end
	end
	return functions
end
