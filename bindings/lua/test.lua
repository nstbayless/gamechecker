-- LUA_CPATH="./?.so" lua test.lua ROM...
local gamechecker = require("gamechecker")
print("gamechecker " .. gamechecker.version)
local gc = assert(gamechecker.open())
for _, path in ipairs(arg) do
  local g = assert(gc:identify(path))
  print(string.format("%-10s %-10s %s", g.certainty, g.system.id or "?", g.name or "-"))
  for k, v in pairs(g.metadata) do print("    " .. k .. " = " .. tostring(v)) end
  local art = assert(gc:artwork(g))
  assert(type(art.boxart) == "table")
  if art.boxart[1] then print("    " .. art.boxart[1].url) end
end
local g, err = gc:identify("/nonexistent/file.gba")
assert(g == nil and err, "a missing file should fail")
print("missing file: " .. err)
assert(not pcall(gc.artwork, gc, {}), "artwork of a made-up table should fail")
assert(gamechecker.system_icons("snes").game:match("System%-content%.png$"))
assert(#gamechecker.sources() == 2)
local ok, err2 = gamechecker.update("nope")
assert(ok == nil and err2)
gc:close()
assert(not pcall(gc.identify, gc, "x"), "a closed checker should fail")
print("ok")
