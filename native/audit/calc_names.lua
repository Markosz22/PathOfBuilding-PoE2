-- Evaluates Lua expressions for calc_names.py. Each record holds assignments and an expression.
local records, out = ..., {}
for record in records:gmatch("[^\30]+") do
	local setup, expression = record:match("^(.-)\31(.*)$")
	out[#out + 1] = assert(loadstring(setup .. " return (" .. expression .. ")"))()
end
return table.concat(out, "\30")
