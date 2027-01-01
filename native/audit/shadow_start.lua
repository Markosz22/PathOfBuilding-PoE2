-- Runs calcs.perform of the pin, packs its state around the ranges that
-- native/src/calc/start.rs ports and lets pob_start_check compare the two.
local ffi=require("ffi")
local cases=assert(loadfile("native/audit/shadow_start_cases.lua"))
local source,scale,paths,made=(...):match("^(.-)\30(.-)\30(.-)\30(.*)$")
local builds={}
for path in paths:gmatch("[^|]+") do
	local f=assert(io.open(path,"rb"))
	builds[#builds+1]={path:match("([^/]+).xml$"),f:read("*a")}
	f:close()
end
package.preload["Modules.NativeSnapshot"]=function() return {attach=function() end} end
local init=assert(loadfile("native/src/worker.lua"))("profile")
local calcs=require("Modules.CalcBase")
local own=setmetatable({},{__index=calcs})

-- calcs.perform gives every skill a new skillModList. The pack before the call
-- needs them, so they are made first and `new` hands them out.
local waiting={}
local function make(name)
	local object=new(name)
	if name~="ModList" or not next(waiting) then return object end
	return {ModList=function(_,parent)
		local made=parent and waiting[parent]
		if made then waiting[parent]=nil return made end
		return object:ModList(parent)
	end}
end
local function pinned(code)
	local chunk=assert(loadstring(code,"@pinned/CalcPerform.lua"))
	setfenv(chunk,setmetatable({new=make,require=function(name)
		if name=="Modules.CalcBase" then return own end
		return require(name)
	end},{__index=_G}))
	jit.off(chunk,true)
	return chunk()
end
local install=assert(loadstring("local ModStoreClass=...;local m_floor,m_modf=math.floor,math.modf\n"..scale,"@pinned/ModStore.lua"))
for _,class in ipairs({"ModStore","ModList","ModDB"}) do install(assert(common.classes[class])) end

local lib=ffi.load(os.getenv("POB_START_DLL") or "native/target/release/pob_power.dll")
local why=require("Modules.NativeData")(lib).loadStatic()
assert(not why,why)
ffi.cdef[[
const char *pob_start_check(const char **,const size_t *,const uint32_t *,size_t,double *,size_t *);
]]
local packed
local api=require("Modules.NativeStore")({
	pob_store_load=function(bytes,size) packed=ffi.string(bytes,size) return 0 end,
	pob_store_free=function() end,
})
local NONE=0xffffffff
local attributes={"Str","Dex","Int"}
local P=require("Modules.NativePerform")
local signature,payload=P.signature,P.payload
local private={}

-- The inputs as the app collects them. A state can ask for wrong ones.
local function begin(env,skipEHP)
	local player=env.player
	local finish=P.begin(env)
	local ctx=P.context(env)
	ctx.finish=finish
	P.start(ctx,skipEHP,private)
	local own=ctx.start
	for _,worn in ipairs(own.worn) do
		if env.unknownSource then worn.source=nil end
		if env.otherSource then worn.percent=worn.percent+1 worn.source="Other" ctx.texts.Other=true end
	end
	local orders=own.orders
	local function known(keys) return {{keys,P.pairsOver(keys)}} end
	if env.wrongFlasks then orders.flasks=known({"LifeFlask","ManaFlask"}) end
	if env.wrongLegacies then orders.legacies=known({"LegacyOfRuby","LegacyOfJade"}) end
	for kind,wrong in pairs({recovery=env.reversed or false,legacies=env.reversedLegacies or false}) do
		for _,own in ipairs(wrong and orders[kind] or {}) do own[2]={own[2][2],own[2][1]} end
	end
	own.chillFirst=own.chillFirst~=(env.reversedAilments==true)
	for _,skill in ipairs(player.activeSkillList) do
		waiting[skill.baseSkillModList]=skill.skillModList
	end
	P.addStores(ctx)
	P.pack(ctx,api.pack)
	ctx.before=packed
	P.startWords(ctx)
	ctx.inputs=#ctx.words
	return ctx
end

-- A second pack that keeps every number of the first
local function again(ctx)
	local a,lists=ctx.a,{}
	for i,k in ipairs({"strings","refs"}) do
		local t={}
		for j=0,a[k].n-1 do t[j+1]=a[k].list[j] end
		lists[i]={type="MonsterTag",monsterTagList=t}
	end
	local store=new("ModList"):ModList()
	store.actor=ctx.root.actor
	store:NewMod("NativeTexts","LIST",true,nil,0,0,unpack(lists))
	for i=1,a.rows.n-1 do store:AddMod(a.rows.list[i]) end
	local h=api.pack(store,ctx.stores,ctx.cfgs)
	assert(not h.broken,h.broken)
	for _,k in ipairs({"strings","refs","rows","stores","actors","links"}) do
		for i=(k=="rows" or k=="stores") and 1 or 0,a[k].n-1 do
			assert(a[k].list[i]==h.arena[k].list[i],"renumbered "..k.." "..i)
		end
	end
	return packed,h.arena
end
local function shapes(ctx,arena)
	local seen,at={},#ctx.words+1
	local n=0
	ctx.put(0)
	for id=1,arena.rows.n-1 do
		local mod=arena.rows.list[id]
		local ref=type(mod.value)=="table" and arena.refs.map[mod.value]
		if ref and not seen[ref] then
			local _,v,shape=payload(mod)
			seen[ref]=true
			n=n+1
			-- A text that only the second pack has is no number of a payload.
			if type(v)=="string" and not ctx.a.strings.map[v] then v=nil end
			ctx.put(ref) ctx.class(signature(shape)) ctx.value(v,arena)
		end
	end
	ctx.words[at]=n
end
local function applied(ctx,env)
	for _,actor in ipairs({env.player,env.enemy}) do
		local rows={}
		for mod in pairs(actor.appliedEnemyModifiers) do rows[#rows+1]=assert(ctx.a.rows.map[mod]) end
		ctx.put(#rows) for _,id in ipairs(rows) do ctx.put(id) end
	end
	for _,own in ipairs(ctx.start.payloads) do if own.mod then ctx.sym(own.mod.source) end end
end
-- The parts that a later pair of packs can hold
local BETWEEN,KEYSTONES,CLOSING=0,1,2
local function done(ctx,env,bonechill)
	local put,sym=ctx.put,ctx.sym
	put(BETWEEN)
	local names={}
	for name in pairs(env.keystonesAdded) do names[#names+1]=name end
	put(#names) for _,name in ipairs(names) do sym(name) end
	ctx.complete=true
	applied(ctx,env)
	ctx.bool(bonechill)
	local saviour={}
	for i,skill in ipairs(env.player.activeSkillList) do if skill.infoTrigger=="Saviour" then saviour[#saviour+1]=i-1 end end
	put(#saviour) for _,at in ipairs(saviour) do put(at) end
	for _,attr in ipairs(attributes) do
		local at
		for i,need in ipairs(env.requirementsTable) do if need==env.player.output["Req"..attr.."Item"] then at=i-1 end end
		put(at or NONE)
	end
	local arena
	ctx.after,arena=again(ctx)
	shapes(ctx,arena)
end

local length=ffi.new("size_t[1]")
local function compare(ctx,runs)
	local words=ffi.new("uint32_t[?]",#ctx.words,ctx.words)
	local packs={ctx.before,ctx.after or ctx.before,ctx.later or "",ctx.last or ""}
	local sizes=ffi.new("size_t[4]",{#packs[1],#packs[2],#packs[3],#packs[4]})
	local timing=ffi.new("double[1]",runs or 0)
	local err=lib.pob_start_check(ffi.new("const char*[4]",packs),sizes,words,#ctx.words,timing,length)
	if err~=nil then return ffi.string(err,tonumber(length[0])) end
	return nil,tonumber(timing[0])
end

-- Planted faults of mutate_start.py. A fault that a call reaches runs there again,
-- until a state shows it. After all states made by hand, TRIES random ones have to do.
-- The same holds for the keystones after the buffs, which every state adds alike.
local TRIES,trying=40,false
local mutations=tonumber(os.getenv("POB_START_MUTATIONS"))
local share=tonumber(made:match("^faults(%d)$"))
local killed,reached,hit={},{},ffi.new("uint8_t[4096]")
ffi.cdef[[void pob_start_fault(uint32_t); void pob_start_hits(uint8_t *);]]
local before,now
local late,lates=false,{}
local function check(ctx)
	if not mutations then return compare(ctx) end
	-- A state is checked once for each of its parts.
	if now~=ctx then before,now=now,ctx end
	local none=ffi.new("uint8_t[4096]")
	lib.pob_start_hits(none)
	local err=compare(ctx)
	lib.pob_start_hits(hit)
	for i=1,mutations do
		if hit[i]~=0 and i%2==share then
			reached[i]=(reached[i] or 0)+(trying and 1 or 0)
			local again=late
			if again then lates[i]=(lates[i] or 0)+1 end
			if not killed[i] and reached[i]<=TRIES and (not again or lates[i]<=TRIES) then
				lib.pob_start_fault(i)
				killed[i]=compare(ctx)~=err
				if not killed[i] and before and (trying or ctx.env.after) then
					-- What another state leaves in the memory
					compare(before)
					killed[i]=compare(ctx)~=err
				end
				lib.pob_start_fault(0)
			end
		end
	end
	return err
end

-- The range alone, at the lines of the pin, for the states made by hand
local lines={}
for line in (source.."\n"):gmatch("(.-)\n") do lines[#lines+1]=line end
local CLOSES,DEFENCE=3539,3758
assert(lines[DEFENCE]:find("calcs.defence(env, env.player)",1,true))
local FIRST,LAST=assert(lines[1429]:match("^function calcs.perform%(")) and 1429,2251
local function upvalue(fn,name)
	for i=1,200 do
		local key,v=debug.getupvalue(fn,i)
		if key==name then return v end
	end
	error("no upvalue "..name)
end
pinned(table.concat(lines,"\n",1,LAST)..[[
	calcs.startDone(env,hasGuaranteedBonechill,mergeFlasks,mergeKeystones,doActorCharges) end
]]..("\n"):rep(CLOSES-LAST-2)..[[
	calcs.closing=function(env,skipEHP,hasGuaranteedBonechill,loyaltyRedirect) local modDB,enemyDB,output,breakdown,buffs=env.modDB,env.enemyDB,env.player.output,env.player.breakdown,{}
]]..table.concat(lines,"\n",CLOSES,DEFENCE-1).."\nend")
local range,closes=own.perform,own.closing
assert(debug.getinfo(closes,"S").linedefined==CLOSES-1)
private.legacies=upvalue(range,"legacies")
private.getDecaySkillData=upvalue(upvalue(closes,"doDecay"),"getDecaySkillData")
local counts={named=0,refused=0,raised=0,random=0,randomRefused=0,planted=0,closed=0,closedRaised=0}
local pending
-- Resumes from the state of the range, with the rows that exist by then.
function own.laterBegin(ctx)
	local words={}
	for i=1,ctx.inputs do words[i]=ctx.words[i] end
	while #ctx.words>0 do table.remove(ctx.words) end
	for i,word in ipairs(words) do ctx.words[i]=word end
	ctx.later=again(ctx)
end
function own.laterEnd(ctx,env,part)
	local arena
	ctx.put(part)
	if part==CLOSING then
		applied(ctx,env)
		ctx.value(env.player.mainSkill.decayInflicted) ctx.value(env.player.mainSkill.decayRemoved)
	elseif part==KEYSTONES then
		local n=0
		for _ in pairs(env.keystonesAdded) do n=n+1 end
		ctx.put(n) for name in pairs(env.keystonesAdded) do ctx.sym(name) end
	end
	ctx.last,arena=again(ctx)
	shapes(ctx,arena)
end
local afterwards,closed
function own.startDone(env,bonechill,mergeFlasks,mergeKeystones,doActorCharges)
	done(pending,env,bonechill)
	afterwards=function()
		own.laterBegin(pending)
		if env.mode_combat then mergeFlasks(env.flasks,true,nil) end
		local ok=pcall(doActorCharges,env,env.player)
		if ok then own.laterEnd(pending,env,BETWEEN) else pending.put(BETWEEN) pending.last=pending.later end
		local err=check(pending)
		if not ok then assert(err and err:find("^refused Raises"),"between "..tostring(err))
		-- LuaJIT can add the two keys in the order of pairs, so another order has to show.
		else assert((err~=nil)==(env.reversed==true),"between "..tostring(err)) end
		own.laterBegin(pending)
		env.modDB:NewMod("Keystone","LIST","Late","Item:9:Late")
		pending.later=again(pending)
		mergeKeystones(env)
		own.laterEnd(pending,env,KEYSTONES)
		late=true
		err=check(pending)
		late=false
		assert(not err,"keystones "..tostring(err))
	end
	-- A random state may raise. Then the port has to refuse it.
	closed=function(label,expected,raises,anyway)
		own.laterBegin(pending)
		local ok,why=pcall(closes,env,env.skipEHP,bonechill)
		assert(anyway or ok==not raises and (ok or tostring(why):find(raises)),label.." "..tostring(why))
		if ok then own.laterEnd(pending,env,CLOSING) else pending.put(CLOSING) pending.last=pending.later end
		local err=check(pending)
		if anyway and not ok then
			assert(err and err:find("^refused Raises"),label.." closing "..tostring(why).." but "..tostring(err))
			counts.closedRaised=counts.closedRaised+1
			return
		end
		if env.reversedAilments then assert(err and err:find("^store"),label) err=nil end
		assert(err==expected,label.." closing "..tostring(err).." expected "..tostring(expected))
		counts.closed=counts.closed+1
	end
end

local reasons={}
local hits,hitms={},{}
local function hook(_,line)
	local name=debug.getinfo(2,"S").source
	if name=="@pinned/CalcPerform.lua" then hits[line]=true
	elseif name=="@pinned/ModStore.lua" then hitms[line+80]=true end
end
-- The inputs are bound before env.candidate changes the state, as a ranking
-- binds them on the unchanged build and uses them for a changed one.
local function start(env)
	local ctx=begin(env,env.skipEHP)
	if env.candidate then
		env.candidate(env)
		ctx.before,ctx.a=again(ctx)
	end
	return ctx
end
-- Compares a made state. expected is a refusal, raises what Lua's error has.
local function run(label,env,expected,raises,only)
	pending=start(env)
	debug.sethook(hook,"l")
	-- Without the module of minions Lua cannot run the states that skip it.
	local ok,why=not env.skipLua,"skipped"
	-- The made states have no skills for a minion.
	local create=own.createMinionSkills
	own.createMinionSkills=function(_,skill) skill.minion.activeSkillList={} skill.minion.mainSkill=skill end
	if ok then ok,why=pcall(range,env) end
	own.createMinionSkills=create
	debug.sethook()
	waiting={}
	if raises then assert(not ok and tostring(why):find(raises),label.." "..tostring(why))
	else assert(ok or env.skipLua,label.." "..tostring(why)) end
	if not ok then
		while #pending.words>pending.inputs do table.remove(pending.words) end
		pending.after=nil
		pending.bool(false)
	end
	local err=check(pending)
	if env.reversedLegacies then assert(err and err:find("^store"),label) err=nil end
	assert(err==expected,label.." "..tostring(err).." expected "..tostring(expected))
	local kind=raises and "raised" or expected and "refused" or "named"
	counts[kind]=counts[kind]+1
	if kind=="named" and not only then
		debug.sethook(hook,"l")
		afterwards()
		closed(label,env.closes,env.closeRaises)
		debug.sethook()
	end
	return pending
end
local function random(label,env)
	trying=true
	pending=start(env)
	range(env)
	waiting={}
	local err=check(pending)
	if err and env.candidate then
		assert(err=='refused Unsupported("other keys than the unchanged build")',label.." "..err)
		counts.randomRefused=counts.randomRefused+1
	else
		assert(not err,label.." "..tostring(err))
		closed(label,nil,nil,true)
	end
	counts.random=counts.random+1
end
-- Changes one result of Lua, which has to be found.
local function plant(label,env,change)
	local ctx=run(label,env,nil,nil,true)
	local function redo()
		while #ctx.words>ctx.inputs do table.remove(ctx.words) end
		done(ctx,env,false)
	end
	redo()
	assert(not compare(ctx),label)
	change(env)
	redo()
	assert(compare(ctx),label.." missed a changed result")
	counts.named=counts.named-1
	counts.planted=counts.planted+1
end
-- What the part after the buffs asks for, by name and type
local asked,known={},{}
for at,line in ipairs(lines) do
	if at>=216 and at<=307 or at>=787 and at<1253 or at>=CLOSES and at<DEFENCE then
		for query,args in line:gmatch(":(%u%a+)%((.-)%)") do
			local kind=args:match('^"(%u+)"') or ({Flag="FLAG",Override="OVERRIDE",More="MORE",Max="MAX",SumNegativeValues="INC"})[query]
			for name in args:gsub('^"%u+"',""):gsub("^SkillType.*",""):gmatch('"([%a:]+)"') do
				if kind and query~="NewMod" and query~="List" and query~="Tabulate" and not known[name..kind] then
					known[name..kind]=true
					asked[#asked+1]={name,kind}
				end
			end
		end
		for args in line:gmatch("calcLib.mod%((.-)%)") do
			for name in args:gmatch('"([%a:]+)"') do
				for _,kind in ipairs({"INC","MORE"}) do
					if not known[name..kind] then known[name..kind]=true asked[#asked+1]={name,kind} end
				end
			end
		end
	end
end
for _,name in ipairs({"ChillVal","ShockVal","ChillBase","ShockOverride","ShockMinimum","ChillMax","ShockMax","SelfShockMagnitude","EnemyShockMagnitude"}) do
	asked[#asked+1]={name,name:find("Magnitude") and "INC" or "BASE"}
end
if made~="" then cases(run,random,plant,private.legacies,asked) end

local total,later,refused,times,current=0,0,{},{},nil
local fixtureReasons={}
local function finish(ctx,what)
	local key=current..(what==CLOSING and " closing" or "")
	local runs=(what=="start" or what==CLOSING) and times[key]==0 and ctx.env.mode=="CALCULATOR" and 4000
	local err,us=check(ctx)
	if not err and runs then
		-- The best of several, because the other part runs at the same time
		us=1/0
		for _=1,8 do us=math.min(us,select(2,compare(ctx,runs))) end
		times[key]=us
	end
	if err then
		assert(err:find("^refused Unsupported"),current.." "..ctx.env.mode.." "..what.." "..err)
		local key=current.." "..err
		if not refused[key] then refused[key]=0 fixtureReasons[#fixtureReasons+1]=key end
		refused[key]=refused[key]+1
	end
end
function own.startBegin(env,skipEHP)
	local ctx=begin(env,skipEHP)
	ctx.finish()
	return ctx
end
function own.startEnd(ctx,env,bonechill)
	done(ctx,env,bonechill)
	finish(ctx,"start")
	total=total+1
	return ctx
end
function own.laterCheck(ctx,env,part)
	own.laterEnd(ctx,env,part)
	finish(ctx,part)
	later=later+1
end
local function insert(line,has,text)
	assert(lines[line]:find(has,1,true),lines[line])
	lines[line]=text:gsub("%%",function() return lines[line] end)
end
insert(1437,"mergeKeystones(env)","local __start=calcs.startBegin(env,skipEHP); %")
insert(1436,"env.keystonesAdded","%")
lines[2252]="calcs.startEnd(__start,env,hasGuaranteedBonechill); "..lines[2252]
insert(3228,"if env.mode_combat then","calcs.laterBegin(__start); %")
insert(3235,"doActorCharges(env, env.player)","% calcs.laterCheck(__start,env,0);")
insert(3538,"mergeKeystones(env)","calcs.laterBegin(__start); % calcs.laterCheck(__start,env,1); calcs.laterBegin(__start);")
insert(DEFENCE,"calcs.defence","calcs.laterCheck(__start,env,2); %")
pinned(table.concat(lines,"\n"))
local old=calcs.perform
calcs.perform=own.perform
local stat
for i,k in ipairs(data.powerStatList) do if k.stat=="CombinedDPS" then stat=i break end end
times={LargeTree=0,["LargeTree closing"]=0,ChargesBuffs=0,["ChargesBuffs closing"]=0}
for _,build in ipairs(builds) do
	current=build[1]
	local n=total
	init(build[2],-assert(stat))("")
	assert(total>n,current)
end
calcs.perform=old
local out={}
for _,key in ipairs(fixtureReasons) do out[#out+1]=key.." x"..refused[key] end
out[#out+1]=("named %d refused %d raised %d planted %d random %d refused %d closed %d raised %d fixtures %d calls %d later %d"):format(counts.named,counts.refused,
	counts.raised,counts.planted,counts.random,counts.randomRefused,counts.closed,counts.closedRaised,#builds,total,later)
for name,us in pairs(times) do if us>0 then out[#out+1]=("%s %.2f us per call"):format(name,us) end end
if mutations then
	local alive={}
	for i=1,mutations do if i%2==share and not killed[i] then alive[#alive+1]=(reached[i] and "" or "-")..i end end
	out[#out+1]="survivors "..(#alive==0 and "none" or table.concat(alive,","))
end
local function numbers(t)
	local keys={}
	for k in pairs(t) do keys[#keys+1]=k end
	table.sort(keys)
	return table.concat(keys,",")
end
return table.concat(out,"\n").."\n"..numbers(hits).."\n"..numbers(hitms)
