/* Lua 5.1 as its makers have it, in one piece. `.config/lua.json` says which, and `bun tools/main.ts blood-store` puts it
   there. It can load no libraries of C. */
#define luaall_c
#define LUA_USE_POSIX
/* ldebug.c has a `getline` of its own. */
#include <stdio.h>
#include "vendor/lapi.c"
#include "vendor/lcode.c"
#include "vendor/ldebug.c"
#include "vendor/ldo.c"
#include "vendor/ldump.c"
#include "vendor/lfunc.c"
#include "vendor/lgc.c"
#include "vendor/llex.c"
#include "vendor/lmem.c"
#include "vendor/lobject.c"
#include "vendor/lopcodes.c"
#include "vendor/lparser.c"
#include "vendor/lstate.c"
#include "vendor/lstring.c"
#include "vendor/ltable.c"
#include "vendor/ltm.c"
#include "vendor/lundump.c"
#include "vendor/lvm.c"
#include "vendor/lzio.c"

#include "vendor/lauxlib.c"
#include "vendor/lbaselib.c"
#include "vendor/ldblib.c"
#include "vendor/linit.c"
#include "vendor/liolib.c"
#include "vendor/lmathlib.c"
#include "vendor/loadlib.c"
#include "vendor/loslib.c"
#include "vendor/lstrlib.c"
#include "vendor/ltablib.c"
