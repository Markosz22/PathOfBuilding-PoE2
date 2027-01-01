local ffi=require("ffi")
local cases=assert(loadfile("native/audit/shadow_buffs_cases.lua"))
local source,scale,paths=(...):match("^(.-)\30(.-)\30(.*)$")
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
local function pinned(code)
	local chunk=assert(loadstring(code,"@pinned/CalcPerform.lua"))
	setfenv(chunk,setmetatable({require=function(name)
		if name=="Modules.CalcBase" then return own end
		return require(name)
	end},{__index=_G}))
	jit.off(chunk,true)
	return chunk()
end
local install=assert(loadstring("local ModStoreClass=...;local m_floor,m_modf=math.floor,math.modf\n"..scale,"@pinned/ModStore.lua"))
for _,class in ipairs({"ModStore","ModList","ModDB"}) do
	local c=assert(common.classes[class])
	install(c)
end
local merge=pinned(source.."\nreturn mergeBuff")
local lib=ffi.load(os.getenv("POB_BUFFS_DLL") or "native/target/release/pob_power.dll")
local D=require("Modules.NativeData")(lib)
local why=D.loadStatic()
assert(not why,why)
ffi.cdef[[
const char *pob_buffs_check(const char *,size_t,const uint32_t *,size_t,const char *,size_t,const char *,size_t,const char *,size_t,double *,size_t *);
]]
local length=ffi.new("size_t[1]")
local packed
local api=require("Modules.NativeStore")({
	pob_store_load=function(bytes,size) packed=ffi.string(bytes,size) return 0 end,
	pob_store_free=function() end,
})
local NONE=0xffffffff

local P=require("Modules.NativePerform")
-- Writes rows as the port has to give them back
local function attach(ctx)
	ctx.pack=packed
	-- Where the last names are that a case leaves without a symbol
	local write=ctx.sym
	function ctx.sym(s)
		write(s)
		if s=="TotemArmour" then ctx.totemWord,ctx.armourWord=ctx.armourWord,#ctx.words
		elseif s and s:find("^AffectedBy") then ctx.affectedWord=#ctx.words end
	end
	function ctx.items(list)
		local put,sym,num,class,value=ctx.put,ctx.sym,ctx.num,ctx.class,ctx.value
		put(#list)
		for _,mod in ipairs(list) do
			local _,v,rest=P.payload(mod)
			put(ctx.buffs.ids[mod] and ctx.a.rows.map[mod] or NONE)
			sym(mod.name) sym(mod.type) num(mod.flags or 0) num(mod.keywordFlags or 0) sym(mod.source)
			class(P.tagParams(mod)) class(P.shape(mod,rest)) value(v) value(mod[1] and P.powerBonus(mod[1]))
		end
	end
end

local function compare(ctx)
	local w=ctx.words
	local words=ffi.new("uint32_t[?]",#w,w)
	local timing=ffi.new("double[1]",ctx.measure and 1 or 0)
	local err=lib.pob_buffs_check(ctx.pack,#ctx.pack,words,#w,ctx.after or "",#(ctx.after or ""),
		ctx.mid or "",#(ctx.mid or ""),ctx.post or "",#(ctx.post or ""),timing,length)
	ctx.us=tonumber(timing[0])
	if err~=nil then return ffi.string(err,tonumber(length[0])) end
end

local mutations=tonumber(os.getenv("POB_BUFFS_MUTATIONS"))
-- When Lua raises there is no success packet. Only mutate the
-- refusal reason on such inputs, never read nonexistent results.
local reasons={}
for id in (os.getenv("POB_BUFFS_REASONS") or ""):gmatch("%d+") do reasons[tonumber(id)]=true end
local killed,hits={},ffi.new("uint8_t[512]")
ffi.cdef[[void pob_buffs_fault(uint32_t); void pob_buffs_hits(uint8_t *);]]
local previous
local function check(ctx)
	local err=compare(ctx)
	if mutations and not ctx.mid then
		lib.pob_buffs_hits(hits)
		for i=1,mutations do
			if hits[i]~=0 and not killed[i] and (not err or ctx.complete or reasons[i]) then
				-- Another state first, so that what it leaves behind differs
				if previous then compare(previous) end
				lib.pob_buffs_fault(i)
				local broken=compare(ctx)
				lib.pob_buffs_fault(0)
				assert(broken~="the loader panicked","panic in mutation "..i)
				if broken~=err then killed[i]=true end
			end
		end
		if ctx.complete and not err then previous=ctx end
	end
	return err
end
local count,planted=0,0
local function rows(label,lists,raises)
	local ctx=P.context()
	ctx.buffs={rows={},ids={}}
	for _,group in ipairs(lists) do for _,mod in ipairs(group[3]) do P.buffRow(ctx,mod) end end
	P.pack(ctx,api.pack)
	attach(ctx)
	P.buffTemplates(ctx)
	local dest={}
	ctx.put(#lists)
	for _,group in ipairs(lists) do
		local scale,nearest,mods=unpack(group)
		ctx.num(scale) ctx.bool(nearest) ctx.put(#mods)
		for _,mod in ipairs(mods) do ctx.put(ctx.buffs.ids[mod]) end
		local src=new("ModList"):ModList()
		src:ScaleAddList(mods,scale,nearest)
		local ok,why=pcall(merge,src,dest,"test")
		if not ok then
			assert(raises and tostring(why):find("compare"),tostring(why))
			assert(check(ctx)==raises,label)
			count=count+1
			return
		end
	end
	assert(not raises,label)
	if label=="merge" then
		local original=#ctx.words
		local row=dest.test[1]
		local before=row.value
		row.value=before+2^-50
		ctx.items(dest.test)
		assert(compare(ctx):find("row 0"))
		row.value=before
		while #ctx.words>original do table.remove(ctx.words) end
		planted=planted+1
	end
	ctx.items(dest.test)
	local diff=check(ctx)
	assert(not diff,label.." "..tostring(diff))
	count=count+1
end
local function start(env,phase)
	local ctx=P.context(env)
	P.buffs(ctx,phase)
	P.addStores(ctx)
	P.pack(ctx,api.pack)
	attach(ctx)
	P.buffWords(ctx)
	ctx.put(phase or 0)
	return ctx
end
local function finish(ctx,stage)
	-- Reserve previous identities, as in shadow_offence.
	local a,lists=ctx.reserved or ctx.a,{}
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
	for _,k in ipairs({"strings","refs","rows","stores","actors","items","links","conditions","stats","skillTypes","gemTags","baseFlags","searches"}) do
		for i=(k=="rows" or k=="stores") and 1 or 0,a[k].n-1 do
			assert(a[k].list[i]==h.arena[k].list[i],"renumbered "..k.." "..i)
		end
	end
	if stage then
		ctx[stage]=packed
		if stage=="post" then ctx.reserved=h.arena end
		return
	end
	local n=#ctx.words+1
	ctx.put(0)
	for id=1,h.arena.rows.n-1 do
		local m=h.arena.rows.list[id]
		if ctx.buffs.ids[m] or (id>=a.rows.n and a.strings.map[m.name] and (not m.source or a.strings.map[m.source])) then
			ctx.words[n]=ctx.words[n]+1
			ctx.put(id) ctx.put(0)
			local pos=#ctx.words
			ctx.items({m})
			ctx.words[pos]=#ctx.words-pos
		end
	end
	ctx.after=packed
end

local function part(first,last)
	local lines={}
	for line in (source.."\n"):gmatch("(.-)\n") do lines[#lines+1]=line end
	return table.concat(lines,"\n",first,last)
end
local prelude
local preCount=0
local function pre(label,env,expected)
	local ctx=start(env)
	local ok,why=pcall(prelude,env)
	if not ok then
		assert(expected and tostring(why):find("table index is nil"),tostring(why))
	else
		assert(not expected,label)
		for _,s in ipairs(env.player.activeSkillList) do
			local list=own.getSkillBuffs(env,s,s.skillModList)
			local extra=list~=s.buffList
			ctx.bool(extra)
			assert(#list==#s.buffList+(extra and 1 or 0))
			for i,v in ipairs(s.buffList) do assert(list[i]==v) end
			if extra then
				local buff=list[#list]
				local mod=buff.modList[1]
				assert(buff.name==s.activeEffect.grantedEffect.name and buff.type=="Buff")
				assert(mod.name=="DamageGainAsChaos" and mod.type=="BASE" and mod.source==s.activeEffect.grantedEffect.modSource)
				assert(mod[1].remnant and mod[1].unscalable and mod[1].effectName==buff.name)
				ctx.num(mod.value) ctx.value(buff.remnantsAffectAllies)
			end
		end
	end
	finish(ctx)
	local err=check(ctx)
	assert(err==expected,label.." "..tostring(err))
	preCount=preCount+1
end
local function slice(last,tail)
	local parts={part(1,131)}
	local function at(i,j)
		parts[#parts+1]=("\n"):rep(i-select(2,table.concat(parts):gsub("\n",""))-2).."\n"..part(i,j)
	end
	at(734,764)
	parts[#parts+1]="\nreturn function(env) local modDB,enemyDB,output=env.modDB,env.enemyDB,env.player.output; local function mergeFlasks() end; local function doActorCharges() end"
	at(2253,last)
	return pinned(table.concat(parts).."\n"..tail.."\nend")
end
prelude=slice(2290,"")
local collect=slice(3535,"return guards,guardOrder,curses,guardSlots,allyCurses")
-- Rust has the curses of the party in the same list
local function joined(curses,allied)
	for _,c in ipairs(allied) do curses[#curses+1]=c end
end
local function pairsOrder(ctx,t)
	local keys={}
	for k in pairs(t) do keys[#keys+1]=k end
	ctx.put(#keys)
	for _,k in ipairs(keys) do ctx.sym(k) end
end
-- base: the unchanged state whose order the candidate e uses, and the condition that e has besides
local function slots(ctx,e,curses,selected,base,changed)
	pairsOrder(ctx,(base or e).buffs) pairsOrder(ctx,(base or e).debuffs)
	if changed then ctx.sym(changed) end
	ctx.value(e.player.output.EnemyCurseLimit) ctx.value(e.player.output.EnemyMarkLimit)
	ctx.put(#e.curseSlots)
	for _,slot in ipairs(e.curseSlots) do
		local at
		for i,c in ipairs(curses) do if c==slot then at=i-1 break end end
		ctx.put(at)
	end
	ctx.put(#selected) for _,g in ipairs(selected) do ctx.sym(g.name) end
end
local function result(ctx,env,guards,order,curses)
	local put,bool,sym,value=ctx.put,ctx.bool,ctx.sym,ctx.value
	for _,s in ipairs(env.player.activeSkillList) do value(s.buffSkill) value(s.debuffSkill) value(s.totemBuffSkill) end
	for _,tag in ipairs(ctx.buffs.tags) do value(tag and P.powerBonus(tag) or nil) end
	local function groups(t)
		local keys={}
		for key in pairs(t) do keys[#keys+1]=key end
		put(#keys)
		for _,k in ipairs(keys) do sym(k) bool(t[k].notBuff) ctx.items(t[k]) end
	end
	groups(env.buffs) groups(env.debuffs) groups(guards)
	put(#order) for _,name in ipairs(order) do sym(name) end
	put(#curses)
	for _,c in ipairs(curses) do
		sym(c.name) ctx.num(c.priority) value(c.isMark) bool(c.ignoreCurseLimit)
		value(c.socketedCursesHexLimit) bool(c.buffModList) ctx.items(c.buffModList or c.modList)
	end
end
-- Rebuild the same string and actor-keyed sets in this Lua VM. Require
-- pairs to produce the same traversal, including across table growth.
local function stable(keys)
	local function make()
		local t={}
		for _,k in ipairs(keys) do t[k]=true end
		return t
	end
	local a,b=make(),make()
	local k
	for key in pairs(a) do
		k=next(b,k)
		assert(key==k,"unstable pairs order")
	end
	assert(next(b,k)==nil)
end
local strings,actors={},{}
for i=1,128 do
	strings[i]="Aura "..(i*3571%499)
	actors[i]={}
	stable(strings)
	stable(actors)
end

local runs=0
-- missing: a text that Rust gets without a symbol
local function run(label,e,expected,missing)
	if label=="random 1" then debug.sethook() end
	local ctx=start(e,2)
	if missing then ctx.words[ctx[missing]]=NONE end
	local first=#ctx.words+1
	local ok,guards,order,curses,selected,allied=pcall(collect,e)
	if not ok then
		assert(expected and expected:find("Raises") and tostring(guards):find("nil"),label.." "..tostring(guards))
		if expected:find("affectedByAura") then
			assert(tostring(guards):find("pairs"),tostring(guards))
			pairsOrder(ctx,e.buffs) pairsOrder(ctx,e.debuffs)
		end
	else
		ctx.complete=true
		joined(curses,allied)
		slots(ctx,e,curses,selected)
		ctx.flags=#ctx.words+1
		result(ctx,e,guards,order,curses)
	end
	finish(ctx)
	local err=check(ctx)
	assert(err==expected,label.." "..tostring(err).." expected "..tostring(expected))
	-- Corrupt only the comparison side, once at a time.
	local function change(i,v)
		local old=ctx.words[i]
		ctx.words[i]=v
		assert(compare(ctx),label.." missed changed result")
		ctx.words[i]=old
		planted=planted+1
	end
	if label=="plain" then
		change(ctx.flags,1)
		change(first+1,0xffffffff)
		for _,key in ipairs({"conditions","multipliers"}) do
			local t=e.modDB[key]
			local name=assert(next(t))
			local old=t[name]
			if key=="conditions" then t[name]=false else t[name]=old+1 end
			local n=#ctx.words
			finish(ctx)
			local pos=ctx.words
			while #pos>n do table.remove(pos) end
			assert(compare(ctx):find("conditions or multipliers"))
			t[name]=old
			planted=planted+1
		end
	elseif label=="priorities" then
		-- No buff or debuff groups, then two numeric limits and slot count.
		change(first+3,bit.bxor(ctx.words[first+3],1))
		change(first+9,0xffffffff)
	end
	runs=runs+1
end
-- The order is bound on one state and used on another one, as in a ranking
local candidates=0
local function candidate(label,build,changed,expected)
	local base,e=build(),build()
	collect(base)
	local ctx=start(e,4)
	e.modDB.conditions[changed]=true
	local guards,order,curses,selected,allied=collect(e)
	joined(curses,allied)
	ctx.complete=true
	slots(ctx,e,curses,selected,base,changed)
	result(ctx,e,guards,order,curses)
	finish(ctx)
	local err=check(ctx)
	assert(err==expected,label.." "..tostring(err).." expected "..tostring(expected))
	candidates=candidates+1
end
local hits,hitms={},{}
debug.sethook(function(_,line)
	local name=debug.getinfo(2,"S").source
	if name=="@pinned/CalcPerform.lua" then hits[line]=true
	elseif name=="@pinned/ModStore.lua" then hitms[line+80]=true end
end,"l")
local refusals=0
local function reject(e,reason,kind)
	local ctx=start(e,2)
	if reason=="missing totem modifier name" then ctx.words[assert(ctx.armourWord)]=NONE end
	if reason=="text without a symbol" then ctx.words[ctx.affectedWord]=NONE end
	finish(ctx)
	local err=check(ctx)
	assert(err=='refused '..(kind or "Unsupported")..'("'..reason..'")',reason.." "..tostring(err))
	refusals=refusals+1
end
cases(rows,pre,run,reject,candidate)
debug.sethook()
local function lines(t)
	local keys={}
	for k in pairs(t) do keys[#keys+1]=k end
	table.sort(keys)
	return table.concat(keys,",")
end

local rejected={Minion=9,MinionDamage=14}
assert(count==16 and preCount==18 and runs==76+60+1200+300 and refusals==14 and candidates==8 and planted==7,"counts")
local current,total,refused,times=nil,0,0,{}
function own.buffStart(e)
	local ctx=start(e,3)
	ctx.measure=(current=="LargeTree" or current=="ChargesBuffs") and e.mode=="CALCULATOR" and not times[current]
	return ctx
end
own.buffMid=finish
function own.buffEnd(ctx,e,guards,order,curses,selected,allied)
	joined(curses,allied)
	slots(ctx,e,curses,selected)
	result(ctx,e,guards,order,curses)
	finish(ctx)
	local err=check(ctx)
	if err then
		assert(rejected[current] and err=='refused Unsupported("buffs with env.minion")',current.." "..e.mode.." "..err)
		refused=refused+1
		rejected[current]=rejected[current]-1
	elseif ctx.measure then times[current]=ctx.us end
	total=total+1
end
local insert={
	[2253]="local __buff=calcs.buffStart(env); ",
	[3228]="calcs.buffMid(__buff,'mid'); ",
	[3241]="calcs.buffMid(__buff,'post'); ",
	[3538]="calcs.buffEnd(__buff,env,guards,guardOrder,curses,guardSlots,allyCurses); ",
}
local i=0
local instrumented=source:gsub("([^\n]*)\n",function(line)
	i=i+1
	return (insert[i] or "")..line.."\n"
end)
local old=calcs.perform
pinned(instrumented)
calcs.perform=own.perform
local stat
for i,k in ipairs(data.powerStatList) do if k.stat=="CombinedDPS" then stat=i break end end
for _,build in ipairs(builds) do
	current=build[1]
	local n=total
	local calc=init(build[2],-assert(stat))
	calc("")
	assert(total>n,current)
end
calcs.perform=old
assert(total==648 and rejected.Minion==0 and rejected.MinionDamage==0,total)
local report=""
if mutations then
	local surviving={}
	for i=1,mutations do if not killed[i] then surviving[#surviving+1]=i end end
	report=" detected "..(mutations-#surviving).." survivors "..(#surviving==0 and "none" or table.concat(surviving,","))
end
return ("rows %d prelude %d named %d excluded %d candidates %d random 0/1500 refused planted %d fixtures %d calls %d refused %d LargeTree %.3fus ChargesBuffs %.3fus"):format(
	count,preCount,runs-1500,refusals,candidates,planted,#builds,total,refused,times.LargeTree,times.ChargesBuffs)..report.."\n"..lines(hits).."\n"..lines(hitms)
