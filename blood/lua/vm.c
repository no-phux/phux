/* One Lua state on a thread of its own.

   Blood gives it a piece of work and waits. The Lua runs until it is done or asks for something, and then Blood has its
   turn: the two never run at once. So nothing of Blood is called from here, and whoever waits can see that a piece of work
   takes too long, even inside one call of C. All that passes is JSON. */
#include <errno.h>
#include <math.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "vendor/lua.h"

#include "vendor/lauxlib.h"
#include "vendor/lualib.h"

#include "text.h"

/* The `rex` table. It is Lua, as most of what it does is look at Lua values. */
static const char PRELUDE[] = {
#embed "rex/start.lua"
    , '\n',
#embed "rex/keys.lua"
    , '\n',
#embed "rex/actions.lua"
    , '\n',
#embed "rex/calls.lua"
    , '\n',
#embed "rex/misc.lua"
    , '\n',
#embed "rex/ui.lua"
    , '\n',
#embed "rex/exec.lua"
    , '\n',
#embed "rex/script.lua"
    , '\n',
#embed "rex/sandbox.lua"
    , '\n',
#embed "rex/end.lua"
};

enum { STEP = 1000, STACK = 16 << 20 };
enum { RUNS, ASKS, DONE, BROKEN };
enum { FINE, INSTRUCTIONS, MEMORY, LATE };

typedef struct Vm {
  lua_State *L;
  pthread_t thread;
  pthread_mutex_t lock;
  pthread_cond_t turned;
  int state;        /* RUNS while Lua has its turn */
  int ends;
  Text in, out;
  /* What the work may use. 0 is no limit. */
  uint64_t instructions, memory, allowed;
  uint64_t used, held;
  int depth, tripped, starved;
  double late, seconds;
} Vm;

static double now(clockid_t clock) {
  struct timespec t;
  clock_gettime(clock, &t);
  return (double)t.tv_sec + (double)t.tv_nsec / 1e9;
}

/* ---- Limits ---- */

static void *allocate(void *ud, void *old, size_t had, size_t wanted) {
  Vm *vm = ud;
  if (wanted == 0) {
    free(old);
    vm->held -= had;
    return NULL;
  }
  if (vm->allowed && vm->depth && wanted > had && vm->held + (wanted - had) > vm->allowed) {
    vm->starved = 1;
    return NULL;
  }
  void *fresh = realloc(old, wanted);
  if (fresh) vm->held += wanted - had;
  return fresh;
}

static Vm *vm_of(lua_State *L) {
  void *ud;
  lua_getallocf(L, &ud);
  return ud;
}

/* Says which limit was passed. */
static int push_why(lua_State *L, const Vm *vm) {
  switch (vm->tripped) {
  case INSTRUCTIONS:
    lua_pushfstring(L, "budget exceeded: instructions: the work ran more than %f Lua instructions", (double)vm->instructions);
    return 1;
  case MEMORY:
    lua_pushfstring(L, "budget exceeded: memory: Lua used more than %f bytes", (double)vm->memory);
    return 1;
  case LATE:
    lua_pushfstring(L, "loading took longer than %fs", vm->seconds);
    return 1;
  default: return 0;
  }
}

static void tick(lua_State *L, lua_Debug *ar) {
  (void)ar;
  Vm *vm = vm_of(L);
  if (vm->depth == 0) return;
  if (vm->tripped == FINE) {
    vm->used += STEP;
    if (vm->instructions && vm->used > vm->instructions) vm->tripped = INSTRUCTIONS;
    else if (vm->late > 0 && now(CLOCK_MONOTONIC) >= vm->late) vm->tripped = LATE;
  }
  if (push_why(L, vm)) lua_error(L);
}

/* run(f, ...) -> true, results... | false, error, which limit. One piece of work. What is run inside of it counts as its. */
static int run(lua_State *L) {
  Vm *vm = vm_of(L);
  if (vm->depth++ == 0) {
    vm->used = 0;
    vm->tripped = FINE;
  }
  vm->starved = 0;
  int status = lua_pcall(L, lua_gettop(L) - 1, LUA_MULTRET, 0);
  vm->depth--;
  if (status == LUA_ERRMEM && vm->starved) vm->tripped = MEMORY;
  if (status == 0 && vm->tripped == FINE) {
    lua_pushboolean(L, 1);
    lua_insert(L, 1);
    return lua_gettop(L);
  }
  if (status == 0) lua_settop(L, 0), lua_pushnil(L);
  lua_pushboolean(L, 0);
  lua_insert(L, 1);
  lua_settop(L, 2);
  int more = push_why(L, vm);
  if (vm->depth == 0 || vm->tripped == MEMORY) vm->tripped = FINE;
  return 2 + more;
}

/* Calls what it stands for, and then goes on failing if a limit was passed meanwhile. So `pcall` can not catch that. */
static int guarded(lua_State *L) {
  lua_pushvalue(L, lua_upvalueindex(1));
  lua_insert(L, 1);
  lua_call(L, lua_gettop(L) - 1, LUA_MULTRET);
  if (push_why(L, vm_of(L))) return lua_error(L);
  return lua_gettop(L);
}

/* guard(f) -> f, but for what a limit ends. */
static int guard(lua_State *L) {
  luaL_checktype(L, 1, LUA_TFUNCTION);
  lua_settop(L, 1);
  lua_pushcclosure(L, guarded, 1);
  return 1;
}

/* limit(instructions, memory): counts from here on. */
static int limit(lua_State *L) {
  Vm *vm = vm_of(L);
  vm->instructions = (uint64_t)luaL_checknumber(L, 1);
  vm->memory = (uint64_t)luaL_checknumber(L, 2);
  vm->allowed = vm->memory ? vm->held + vm->memory : 0;
  /* It collects no garbage when it finds no room, so it does that early. */
  if (vm->memory) lua_gc(L, LUA_GCSETPAUSE, 110);
  if (vm->instructions || vm->memory) lua_sethook(L, tick, LUA_MASKCOUNT, STEP);
  return 0;
}

/* within(seconds): the work ends then. 0 takes that back. */
static int within(lua_State *L) {
  Vm *vm = vm_of(L);
  vm->seconds = luaL_checknumber(L, 1);
  vm->late = vm->seconds > 0 ? now(CLOCK_MONOTONIC) + vm->seconds : 0;
  if (vm->seconds > 0) lua_sethook(L, tick, LUA_MASKCOUNT, STEP);
  return 0;
}

/* ---- What Lua may ask ---- */

/* Gives Blood its turn, and waits for the next of its own. */
static void turn(Vm *vm, int state) {
  fflush(NULL);
  pthread_mutex_lock(&vm->lock);
  vm->state = state;
  pthread_cond_broadcast(&vm->turned);
  while (vm->state != RUNS) pthread_cond_wait(&vm->turned, &vm->lock);
  pthread_mutex_unlock(&vm->lock);
}

/* host(question) -> answer */
static int host(lua_State *L) {
  Vm *vm = vm_of(L);
  luaL_checkany(L, 1);
  text_clear(&vm->out);
  const char *why = json_write(L, 1, &vm->out, 0);
  if (why) return luaL_error(L, "%s", why);
  turn(vm, ASKS);
  if (json_read(L, vm->in.at, vm->in.len)) return 1;
  return luaL_error(L, "the answer is no JSON");
}

static int clock_now(lua_State *L) {
  lua_pushnumber(L, now(CLOCK_MONOTONIC));
  return 1;
}

/* encode(value, indent) -> text | nil, why */
static int encode(lua_State *L) {
  Text *out = &vm_of(L)->out;
  text_clear(out);
  const char *why = json_write(L, 1, out, lua_toboolean(L, 2));
  if (why) {
    lua_pushnil(L);
    lua_pushstring(L, why);
  } else {
    lua_pushlstring(L, out->at, out->len);
  }
  return why ? 2 : 1;
}

/* decode(text) -> value | nil, why */
static int decode(lua_State *L) {
  size_t n;
  const char *text = luaL_checklstring(L, 1, &n);
  if (json_read(L, text, n)) return 1;
  lua_pushnil(L);
  lua_pushliteral(L, "it is no JSON");
  return 2;
}

/* wide(bytes): each byte as the character of its number, so that any bytes can stand in JSON. */
static int wide(lua_State *L) {
  size_t n;
  const unsigned char *from = (const unsigned char *)luaL_checklstring(L, 1, &n);
  luaL_Buffer b;
  luaL_buffinit(L, &b);
  for (size_t i = 0; i < n; i++) {
    if (from[i] >= 0x80) luaL_addchar(&b, (char)(0xC0 | from[i] >> 6));
    luaL_addchar(&b, (char)(from[i] < 0x80 ? from[i] : 0x80 | (from[i] & 0x3F)));
  }
  luaL_pushresult(&b);
  return 1;
}

/* narrow(text): back to the bytes. */
static int narrow(lua_State *L) {
  size_t n;
  const unsigned char *from = (const unsigned char *)luaL_checklstring(L, 1, &n);
  luaL_Buffer b;
  luaL_buffinit(L, &b);
  for (size_t i = 0; i < n; i++) {
    int is_two = from[i] >= 0xC0 && i + 1 < n;
    luaL_addchar(&b, (char)(is_two ? from[i] << 6 | (from[i + 1] & 0x3F) : from[i]));
    i += (size_t)is_two;
  }
  luaL_pushresult(&b);
  return 1;
}

/* ---- The thread ---- */

static const luaL_Reg CORE[] = {
    {"run", run},       {"guard", guard},   {"limit", limit}, {"within", within},   {"host", host}, {"now", clock_now},
    {"encode", encode}, {"decode", decode}, {"wide", wide},   {"narrow", narrow}, {NULL, NULL},
};

static int begin(lua_State *L) {
  luaL_openlibs(L);
  if (luaL_loadbuffer(L, PRELUDE, sizeof PRELUDE, "=rex")) return lua_error(L);
  lua_newtable(L);
  for (const luaL_Reg *one = CORE; one->name; one++) {
    lua_pushcfunction(L, one->func);
    lua_setfield(L, -2, one->name);
  }
  lua_call(L, 1, 1);
  return 1;
}

/* The work is on the stack as JSON in `in`; the function that does it is the one argument. */
static int work(lua_State *L) {
  Vm *vm = vm_of(L);
  if (!json_read(L, vm->in.at, vm->in.len)) return luaL_error(L, "the work is no JSON");
  lua_call(L, 1, 1);
  text_clear(&vm->out);
  const char *why = json_write(L, -1, &vm->out, 0);
  return why ? luaL_error(L, "%s", why) : 0;
}

static void *lives(void *ud) {
  Vm *vm = ud;
  lua_State *L = vm->L;
  int state = DONE;
  lua_settop(L, 0);
  lua_pushcfunction(L, begin);
  if (lua_pcall(L, 0, 1, 0)) state = BROKEN;
  for (;;) {
    if (state == BROKEN) {
      const char *why = lua_tostring(L, -1);
      text_clear(&vm->out);
      text_add(&vm->out, why ? why : "?", strlen(why ? why : "?"));
    }
    turn(vm, state);
    if (vm->ends || state == BROKEN) break;
    lua_settop(L, 1);
    lua_pushcfunction(L, work);
    lua_pushvalue(L, 1);
    state = lua_pcall(L, 1, 0, 0) ? BROKEN : DONE;
  }
  return NULL;
}

/* ---- For Blood ---- */

Vm *phux_lua_open(void) {
  Vm *vm = calloc(1, sizeof *vm);
  if (!vm) return NULL;
  vm->L = lua_newstate(allocate, vm);
  pthread_attr_t attr;
  pthread_mutex_init(&vm->lock, NULL);
  pthread_cond_init(&vm->turned, NULL);
  pthread_attr_init(&attr);
  pthread_attr_setstacksize(&attr, STACK);
  int failed = !vm->L || pthread_create(&vm->thread, &attr, lives, vm);
  pthread_attr_destroy(&attr);
  if (!failed) return vm;
  if (vm->L) lua_close(vm->L);
  free(vm);
  return NULL;
}

/* Waits so long for the turn of Blood, and answers the state. */
int32_t phux_lua_wait(Vm *vm, uint32_t ms) {
  struct timespec end;
  clock_gettime(CLOCK_REALTIME, &end);
  end.tv_nsec += (long)(ms % 1000) * 1000000;
  end.tv_sec += ms / 1000 + end.tv_nsec / 1000000000;
  end.tv_nsec %= 1000000000;
  pthread_mutex_lock(&vm->lock);
  while (vm->state == RUNS && pthread_cond_timedwait(&vm->turned, &vm->lock, &end) != ETIMEDOUT) {}
  int state = vm->state;
  pthread_mutex_unlock(&vm->lock);
  return state;
}

/* What was asked, or came out of the work. Only while Blood has its turn. */
uint64_t phux_lua_said(Vm *vm, uint8_t *to, size_t n) {
  if (n >= vm->out.len && vm->out.len) memcpy(to, vm->out.at, vm->out.len);
  return vm->out.len;
}

/* The answer, or the next work. Ends the turn of Blood. */
void phux_lua_go(Vm *vm, const uint8_t *text, size_t n) {
  pthread_mutex_lock(&vm->lock);
  text_clear(&vm->in);
  text_add(&vm->in, (const char *)text, n);
  vm->state = RUNS;
  pthread_cond_broadcast(&vm->turned);
  pthread_mutex_unlock(&vm->lock);
}

/* One that still runs, or waits for an answer, can't be ended: it stays until the process goes. */
void phux_lua_close(Vm *vm) {
  pthread_mutex_lock(&vm->lock);
  int state = vm->state;
  if (state == DONE) {
    vm->ends = 1;
    vm->state = RUNS;
    pthread_cond_broadcast(&vm->turned);
  }
  pthread_mutex_unlock(&vm->lock);
  if (state != DONE && state != BROKEN) return;
  if (state == BROKEN) phux_lua_go(vm, (const uint8_t *)"", 0);
  pthread_join(vm->thread, NULL);
  lua_close(vm->L);
  free(vm->in.at);
  free(vm->out.at);
  pthread_mutex_destroy(&vm->lock);
  pthread_cond_destroy(&vm->turned);
  free(vm);
}

/* The time that all threads of this process have used. */
double phux_lua_cpu(void) { return now(CLOCK_PROCESS_CPUTIME_ID); }

static const uint8_t TYPES[] = {
#embed "../../crates/phux/lua/rex.d.lua"
};
static const uint8_t COMMAND[] = {
#embed "command.sh"
};
static const uint8_t PROGRAM[] = {
#embed "command_keys.lua"
    , '\n',
#embed "command.lua"
};

/* A file that phux writes for others: what an editor knows `rex` by, the command `rex`, and what that runs. */
uint64_t phux_lua_file(uint32_t which, uint8_t *to, uint64_t room) {
  const uint8_t *from = which == 2 ? PROGRAM : which ? COMMAND : TYPES;
  uint64_t n = which == 2 ? sizeof PROGRAM : which ? sizeof COMMAND : sizeof TYPES;
  memcpy(to, from, n < room ? n : room);
  return n;
}
