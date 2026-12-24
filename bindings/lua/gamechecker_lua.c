/* Lua binding of the gamechecker library, for Lua 5.1-5.4 and LuaJIT.
 *
 *   cc -shared -fPIC -I/usr/include/lua5.4 -I../../include gamechecker_lua.c \
 *      -L$TARGET -lgamechecker -o gamechecker.so
 *
 *   local gamechecker = require("gamechecker")
 *   local gc = assert(gamechecker.open())        -- or open(db_path, ra_path)
 *   local game = assert(gc:identify("Super Mario Land (World).gb"))
 *   print(game.certainty, game.system.id, game.name)
 *
 * Results are tables; JSON null becomes nil (so absent), and gamechecker.null marks it in arrays.
 * Failures return nil and a message. */
#include <gamechecker.h>
#include <lauxlib.h>
#include <lua.h>

#if LUA_VERSION_NUM < 502 && !defined(luaL_newlib) /* Lua 5.1; LuaJIT 2.1 has these */
#define luaL_setfuncs(L, l, n) luaL_register(L, NULL, l)
#define luaL_newlib(L, l) (lua_newtable(L), luaL_register(L, NULL, l))
#endif

#define META "gamechecker"

static gamechecker **check(lua_State *L) {
    gamechecker **h = (gamechecker **)luaL_checkudata(L, 1, META);
    if (!*h) luaL_error(L, "the gamechecker is closed");
    return h;
}

static void push_value(lua_State *L, const gamechecker_value *v) {
    size_t i, n;
    switch (gamechecker_type(v, NULL)) {
    case GAMECHECKER_BOOL: lua_pushboolean(L, gamechecker_number(v, NULL) != 0); break;
    case GAMECHECKER_NUMBER: {
        double d = gamechecker_number(v, NULL);
#if LUA_VERSION_NUM >= 503
        if (d == (double)(lua_Integer)d) { lua_pushinteger(L, (lua_Integer)d); break; }
#endif
        lua_pushnumber(L, d);
        break;
    }
    case GAMECHECKER_STRING: lua_pushstring(L, gamechecker_string(v, NULL)); break;
    case GAMECHECKER_ARRAY:
        n = gamechecker_count(v, NULL);
        lua_createtable(L, (int)n, 0);
        for (i = 0; i < n; i++) {
            push_value(L, gamechecker_child(v, NULL, i));
            lua_rawseti(L, -2, (int)i + 1);
        }
        break;
    case GAMECHECKER_OBJECT:
        n = gamechecker_count(v, NULL);
        lua_createtable(L, 0, (int)n);
        for (i = 0; i < n; i++) {
            const gamechecker_value *c = gamechecker_child(v, NULL, i);
            if (gamechecker_type(c, NULL) == GAMECHECKER_NULL) continue;
            push_value(L, c);
            lua_setfield(L, -2, gamechecker_key(v, NULL, i));
        }
        break;
    default: /* null in an array */
        lua_getfield(L, LUA_REGISTRYINDEX, META ".null");
    }
}

/* Push a JSON result as a table (or nil, message); frees both strings. */
static int push_json(lua_State *L, char *json, char *err) {
    gamechecker_value *v;
    if (!json) {
        lua_pushnil(L);
        lua_pushstring(L, err ? err : "gamechecker failed");
        gamechecker_string_free(err);
        return 2;
    }
    v = gamechecker_parse(json, NULL);
    gamechecker_string_free(json);
    push_value(L, v);
    gamechecker_value_free(v);
    return 1;
}

static int l_open(lua_State *L) {
    char *err = NULL;
    gamechecker *g = gamechecker_open(luaL_optstring(L, 1, NULL), luaL_optstring(L, 2, NULL), &err);
    gamechecker **h;
    if (!g) return push_json(L, NULL, err);
    h = (gamechecker **)lua_newuserdata(L, sizeof *h);
    *h = g;
    luaL_getmetatable(L, META);
    lua_setmetatable(L, -2);
    return 1;
}

static int l_close(lua_State *L) {
    gamechecker **h = (gamechecker **)luaL_checkudata(L, 1, META);
    gamechecker_close(*h);
    *h = NULL;
    return 0;
}

/* results[table] = its JSON, so artwork() can hand a result back (weak keys) */
static void remember(lua_State *L, const char *json) {
    lua_getfield(L, LUA_REGISTRYINDEX, META ".results");
    lua_pushvalue(L, -2);
    lua_pushstring(L, json);
    lua_rawset(L, -3);
    lua_pop(L, 1);
}

static int l_identify(lua_State *L) {
    gamechecker **h = check(L);
    char *err = NULL;
    char *json = gamechecker_identify_json(*h, luaL_checkstring(L, 2), &err);
    gamechecker_value *v;
    if (!json) return push_json(L, NULL, err);
    v = gamechecker_parse(json, NULL);
    push_value(L, v);
    gamechecker_value_free(v);
    remember(L, json);
    gamechecker_string_free(json);
    return 1;
}

static int artwork(lua_State *L, int find) {
    gamechecker **h = check(L);
    const char *json;
    char *err = NULL;
    luaL_checktype(L, 2, LUA_TTABLE);
    lua_getfield(L, LUA_REGISTRYINDEX, META ".results");
    lua_pushvalue(L, 2);
    lua_rawget(L, -2);
    json = lua_tostring(L, -1);
    if (!json) luaL_argerror(L, 2, "not a result of identify()");
    return push_json(L, find ? gamechecker_find_artwork_json(*h, json, &err) : gamechecker_artwork_json(*h, json, &err), err);
}

static int l_artwork(lua_State *L) { return artwork(L, 0); }
static int l_find_artwork(lua_State *L) { return artwork(L, 1); }

static int l_system_icons(lua_State *L) {
    return push_json(L, gamechecker_system_icons_json(luaL_checkstring(L, 1), luaL_optstring(L, 2, NULL)), NULL);
}

static int l_sources(lua_State *L) {
    return push_json(L, gamechecker_sources_json(luaL_optstring(L, 1, NULL), luaL_optstring(L, 2, NULL)), NULL);
}

static int l_update(lua_State *L) {
    char *err = NULL;
    if (gamechecker_update(luaL_optstring(L, 1, NULL), luaL_optstring(L, 2, NULL), luaL_optstring(L, 3, NULL), &err) != 0)
        return push_json(L, NULL, err);
    lua_pushboolean(L, 1);
    return 1;
}

static int l_update_available(lua_State *L) {
    char *err = NULL;
    int n = gamechecker_update_available(luaL_checkstring(L, 1), luaL_optstring(L, 2, NULL), luaL_optstring(L, 3, NULL), &err);
    if (err) return push_json(L, NULL, err);
    if (n < 0) lua_pushnil(L); else lua_pushboolean(L, n);
    return 1;
}

/* set_retroachievements_key(key): needed only to download "retroachievements-hubs"; nil or ""
 * forgets it. Kept for this process, never saved. */
static int l_set_retroachievements_key(lua_State *L) {
    gamechecker_set_retroachievements_key(luaL_optstring(L, 1, NULL));
    return 0;
}

static int l_has_retroachievements_key(lua_State *L) {
    lua_pushboolean(L, gamechecker_has_retroachievements_key());
    return 1;
}

static int l_list_roms(lua_State *L) {
    char *err = NULL;
    char *json = gamechecker_list_roms_json(luaL_checkstring(L, 1), &err);
    return push_json(L, json, err);
}

static const luaL_Reg methods[] = {
    {"identify", l_identify}, {"artwork", l_artwork}, {"find_artwork", l_find_artwork},
    {"close", l_close}, {"__gc", l_close}, {NULL, NULL}};

static const luaL_Reg functions[] = {
    {"open", l_open}, {"system_icons", l_system_icons}, {"sources", l_sources}, {"update", l_update},
    {"update_available", l_update_available}, {"list_roms", l_list_roms},
    {"set_retroachievements_key", l_set_retroachievements_key}, {"has_retroachievements_key", l_has_retroachievements_key},
    {NULL, NULL}};

int luaopen_gamechecker(lua_State *L) {
    luaL_newmetatable(L, META);
    luaL_setfuncs(L, methods, 0);
    lua_pushvalue(L, -1);
    lua_setfield(L, -2, "__index");
    lua_pop(L, 1);
    lua_newtable(L); /* results, with weak keys */
    lua_newtable(L);
    lua_pushstring(L, "k");
    lua_setfield(L, -2, "__mode");
    lua_setmetatable(L, -2);
    lua_setfield(L, LUA_REGISTRYINDEX, META ".results");
    luaL_newlib(L, functions);
    lua_newuserdata(L, 1); /* a unique value for JSON null inside arrays */
    lua_pushvalue(L, -1);
    lua_setfield(L, LUA_REGISTRYINDEX, META ".null");
    lua_setfield(L, -2, "null");
    lua_pushstring(L, gamechecker_version());
    lua_setfield(L, -2, "version");
    return 1;
}

