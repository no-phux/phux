/* Text that grows, and Lua values to and from JSON.

   A table whose keys are exactly 1..n is an array, and any other an object, an empty one too. A whole number is written
   without a point. `null` is nil, and one inside an array is left out. */
enum { DEEPEST = 128 };
/* A table can hold another one many times over, so a small one can be long. */
static const size_t LONGEST = 64u << 20;

typedef struct Text {
  char *at;
  size_t len, room;
  int is_full;
} Text;

static void text_clear(Text *t) {
  t->len = 0;
  t->is_full = 0;
}

static void text_add(Text *t, const char *from, size_t n) {
  if (t->is_full || n > LONGEST - t->len) {
    t->is_full = 1;
    return;
  }
  if (t->len + n > t->room) {
    size_t room = (t->len + n) * 2;
    char *at = realloc(t->at, room);
    if (!at) {
      t->is_full = 1;
      return;
    }
    t->at = at;
    t->room = room;
  }
  if (n) memcpy(t->at + t->len, from, n);
  t->len += n;
}

static void text_say(Text *t, const char *s) { text_add(t, s, strlen(s)); }

/* ---- Lua to JSON ---- */

typedef struct Member {
  size_t key, key_len, value, value_len;
} Member;

/* How long the character at `s` is, and 0 if that is none. */
static size_t character(const unsigned char *s, size_t left) {
  if (s[0] < 0x80) return 1;
  size_t n = s[0] >= 0xC2 && s[0] < 0xE0 ? 2 : (s[0] & 0xF0) == 0xE0 ? 3 : s[0] >= 0xF0 && s[0] < 0xF5 ? 4 : 0;
  if (n == 0 || n > left) return 0;
  for (size_t i = 1; i < n; i++)
    if ((s[i] & 0xC0) != 0x80) return 0;
  if ((s[0] == 0xE0 && s[1] < 0xA0) || (s[0] == 0xED && s[1] > 0x9F)) return 0;
  return (s[0] == 0xF0 && s[1] < 0x90) || (s[0] == 0xF4 && s[1] > 0x8F) ? 0 : n;
}

static void write_string(Text *out, const char *text, size_t n) {
  static const char PLAIN[] = "\"\\\b\f\n\r\t", SHORT[] = "\"\\bfnrt";
  const unsigned char *s = (const unsigned char *)text;
  text_add(out, "\"", 1);
  for (size_t i = 0; i < n;) {
    const char *known = s[i] ? strchr(PLAIN, s[i]) : NULL;
    size_t len = character(s + i, n - i);
    if (known) {
      text_add(out, "\\", 1);
      text_add(out, &SHORT[known - PLAIN], 1);
    } else if (s[i] < 0x20) {
      char code[8];
      snprintf(code, sizeof code, "\\u%04x", s[i]);
      text_say(out, code);
    } else {
      text_add(out, len ? text + i : "\xEF\xBF\xBD", len ? len : 3);
    }
    i += len ? len : 1;
  }
  text_add(out, "\"", 1);
}

static const char *number_text(double n, char to[32]) {
  if (isnan(n)) return "NaN can't be encoded";
  if (isinf(n)) return n > 0 ? "inf can't be encoded" : "-inf can't be encoded";
  if (floor(n) == n && fabs(n) < 9007199254740992.0) {
    snprintf(to, 32, "%lld", (long long)n);
    return NULL;
  }
  for (int digits = 15; digits <= 17; digits++) {
    snprintf(to, 32, "%.*g", digits, n);
    if (strtod(to, NULL) == n) break;
  }
  return NULL;
}

static const char *write_value(lua_State *L, int at, Text *out, int indent, int depth);

static void new_line(Text *out, int indent, int depth) {
  if (!indent) return;
  text_add(out, "\n", 1);
  for (int i = 0; i < depth; i++) text_add(out, "  ", 2);
}

/* How many items it has if it is a list, and else 0. */
static size_t list_length(lua_State *L, int at) {
  size_t count = 0;
  lua_pushnil(L);
  while (lua_next(L, at)) {
    lua_pop(L, 1);
    double k = lua_type(L, -1) == LUA_TNUMBER ? lua_tonumber(L, -1) : 0;
    if (k < 1 || floor(k) != k) {
      lua_pop(L, 1);
      return 0;
    }
    count++;
  }
  return lua_objlen(L, at) == count ? count : 0;
}

static const char *write_list(lua_State *L, int at, size_t n, Text *out, int indent, int depth) {
  const char *why = NULL;
  text_add(out, "[", 1);
  for (size_t i = 1; i <= n && !why && !out->is_full; i++) {
    if (i > 1) text_add(out, ",", 1);
    new_line(out, indent, depth + 1);
    lua_rawgeti(L, at, (int)i);
    why = write_value(L, lua_gettop(L), out, indent, depth + 1);
    lua_pop(L, 1);
  }
  new_line(out, indent, depth);
  text_add(out, "]", 1);
  return why;
}

static const char *write_key(lua_State *L, int at, Text *out) {
  char number[32];
  size_t n;
  const char *why, *s;
  switch (lua_type(L, at)) {
  case LUA_TSTRING:
    s = lua_tolstring(L, at, &n);
    write_string(out, s, n);
    return NULL;
  case LUA_TNUMBER:
    why = number_text(lua_tonumber(L, at), number);
    if (!why) write_string(out, number, strlen(number));
    return why;
  case LUA_TBOOLEAN: return "a table key must be a string or a number, not a boolean";
  case LUA_TTABLE: return "a table key must be a string or a number, not a table";
  case LUA_TFUNCTION: return "a table key must be a string or a number, not a function";
  default: return "a table key must be a string or a number";
  }
}

static _Thread_local const Text *sorted;
static int by_key(const void *a, const void *b) {
  const Member *x = a, *y = b;
  size_t n = x->key_len < y->key_len ? x->key_len : y->key_len;
  int order = memcmp(sorted->at + x->key, sorted->at + y->key, n);
  return order ? order : (x->key_len > y->key_len) - (x->key_len < y->key_len);
}

/* In the order of the keys, as what phux writes elsewhere. */
static const char *write_object(lua_State *L, int at, Text *out, int indent, int depth) {
  const char *why = NULL;
  Text parts = {0};
  Member *all = NULL;
  size_t count = 0, room = 0;
  lua_pushnil(L);
  while (lua_next(L, at)) {
    if (count == room) {
      Member *more = realloc(all, (room = room * 2 + 8) * sizeof *all);
      if (!more) parts.is_full = 1;
      else all = more;
    }
    if (why || parts.is_full) {
      lua_pop(L, 2);
      break;
    }
    Member *one = &all[count++];
    one->key = parts.len;
    why = write_key(L, lua_gettop(L) - 1, &parts);
    one->key_len = parts.len - one->key;
    one->value = parts.len;
    if (!why) why = write_value(L, lua_gettop(L), &parts, indent, depth + 1);
    one->value_len = parts.len - one->value;
    lua_pop(L, 1);
  }
  if (parts.is_full) out->is_full = 1;
  if (!why && !parts.is_full) {
    sorted = &parts;
    if (count) qsort(all, count, sizeof *all, by_key);
    text_add(out, "{", 1);
    for (size_t i = 0; i < count; i++) {
      if (i) text_add(out, ",", 1);
      new_line(out, indent, depth + 1);
      text_add(out, parts.at + all[i].key, all[i].key_len);
      text_say(out, indent ? ": " : ":");
      text_add(out, parts.at + all[i].value, all[i].value_len);
    }
    if (count) new_line(out, indent, depth);
    text_add(out, "}", 1);
  }
  free(all);
  free(parts.at);
  return why;
}

static const char *write_value(lua_State *L, int at, Text *out, int indent, int depth) {
  char number[32];
  const char *why, *s;
  size_t n;
  if (depth > DEEPEST || !lua_checkstack(L, 8)) return "a table that contains itself can't be encoded";
  switch (lua_type(L, at)) {
  case LUA_TNIL: text_say(out, "null"); return NULL;
  case LUA_TBOOLEAN: text_say(out, lua_toboolean(L, at) ? "true" : "false"); return NULL;
  case LUA_TNUMBER:
    why = number_text(lua_tonumber(L, at), number);
    if (!why) text_say(out, number);
    return why;
  case LUA_TSTRING:
    s = lua_tolstring(L, at, &n);
    write_string(out, s, n);
    return NULL;
  case LUA_TTABLE:
    n = list_length(L, at);
    return n ? write_list(L, at, n, out, indent, depth) : write_object(L, at, out, indent, depth);
  case LUA_TFUNCTION: return "a function can't be encoded";
  case LUA_TTHREAD: return "a thread can't be encoded";
  default: return "a userdata can't be encoded";
  }
}

/* Adds the value to `out`, or answers why it can't be written. It raises nothing. */
static const char *json_write(lua_State *L, int at, Text *out, int indent) {
  if (at < 0) at = lua_gettop(L) + at + 1;
  const char *why = write_value(L, at, out, indent, 0);
  return why ? why : out->is_full ? "it is too long to be encoded" : NULL;
}

/* ---- JSON to Lua ---- */

typedef struct Reader {
  const char *at, *end;
} Reader;

static void skip_space(Reader *r) {
  while (r->at < r->end && strchr(" \t\n\r", *r->at) && *r->at) r->at++;
}

static int takes(Reader *r, const char *word) {
  size_t n = strlen(word);
  if ((size_t)(r->end - r->at) < n || memcmp(r->at, word, n)) return 0;
  r->at += n;
  return 1;
}

static int read_hex(Reader *r, unsigned *to) {
  *to = 0;
  if (r->end - r->at < 4) return 0;
  for (int i = 0; i < 4; i++, r->at++) {
    char c = *r->at, low = (char)(c | 0x20);
    if (c >= '0' && c <= '9') *to = *to << 4 | (unsigned)(c - '0');
    else if (low >= 'a' && low <= 'f') *to = *to << 4 | (unsigned)(low - 'a' + 10);
    else return 0;
  }
  return 1;
}

static int read_code(Reader *r, luaL_Buffer *b) {
  unsigned c, low;
  if (!read_hex(r, &c)) return 0;
  if (c >= 0xD800 && c < 0xE000) {
    if (c >= 0xDC00 || !takes(r, "\\u") || !read_hex(r, &low) || low < 0xDC00 || low > 0xDFFF) return 0;
    c = 0x10000 + ((c - 0xD800) << 10) + (low - 0xDC00);
  }
  if (c < 0x80) {
    luaL_addchar(b, (char)c);
    return 1;
  }
  int more = c < 0x800 ? 1 : c < 0x10000 ? 2 : 3;
  static const unsigned char FIRST[] = {0, 0xC0, 0xE0, 0xF0};
  luaL_addchar(b, (char)(FIRST[more] | c >> (6 * more)));
  while (more--) luaL_addchar(b, (char)(0x80 | ((c >> (6 * more)) & 0x3F)));
  return 1;
}

static int read_string(lua_State *L, Reader *r) {
  static const char SHORT[] = "\"\\/bfnrt", PLAIN[] = "\"\\/\b\f\n\r\t";
  luaL_Buffer b;
  if (!takes(r, "\"")) return 0;
  luaL_buffinit(L, &b);
  while (r->at < r->end && *r->at != '"') {
    const char *from = r->at;
    while (r->at < r->end && *r->at != '"' && *r->at != '\\' && (unsigned char)*r->at >= 0x20) r->at++;
    luaL_addlstring(&b, from, (size_t)(r->at - from));
    if (r->at == r->end || *r->at == '"') continue;
    if (*r->at++ != '\\' || r->at == r->end) return 0;
    char c = *r->at++;
    const char *known = c ? strchr(SHORT, c) : NULL;
    if (known) luaL_addchar(&b, PLAIN[known - SHORT]);
    else if (c != 'u' || !read_code(r, &b)) return 0;
  }
  luaL_pushresult(&b);
  return takes(r, "\"");
}

static size_t digits(Reader *r) {
  const char *from = r->at;
  while (r->at < r->end && *r->at >= '0' && *r->at <= '9') r->at++;
  return (size_t)(r->at - from);
}

static int read_number(lua_State *L, Reader *r) {
  char text[64];
  const char *from = r->at;
  takes(r, "-");
  const char *first = r->at;
  size_t whole = digits(r);
  if (whole == 0 || (whole > 1 && *first == '0')) return 0;
  if (takes(r, ".") && digits(r) == 0) return 0;
  if (takes(r, "e") || takes(r, "E")) {
    if (!takes(r, "+")) takes(r, "-");
    if (digits(r) == 0) return 0;
  }
  size_t n = (size_t)(r->at - from);
  if (n >= sizeof text) n = sizeof text - 1;
  memcpy(text, from, n);
  text[n] = 0;
  lua_pushnumber(L, strtod(text, NULL));
  return 1;
}

static int read_value(lua_State *L, Reader *r, int depth);

/* A list when `close` is `]`, and else an object. */
static int read_table(lua_State *L, Reader *r, char close, int depth) {
  const char end[2] = {close, 0};
  lua_newtable(L);
  skip_space(r);
  if (takes(r, end)) return 1;
  for (int n = 1;;) {
    skip_space(r);
    if (close == '}') {
      if (!read_string(L, r)) return 0;
      skip_space(r);
      if (!takes(r, ":")) return 0;
    }
    if (!read_value(L, r, depth + 1)) return 0;
    if (close == '}') lua_rawset(L, -3);
    else if (lua_isnil(L, -1)) lua_pop(L, 1);
    else lua_rawseti(L, -2, n++);
    skip_space(r);
    if (takes(r, end)) return 1;
    if (!takes(r, ",")) return 0;
  }
}

static int read_value(lua_State *L, Reader *r, int depth) {
  if (depth > DEEPEST || !lua_checkstack(L, LUA_MINSTACK)) return 0;
  skip_space(r);
  if (r->at == r->end) return 0;
  switch (*r->at) {
  case '"': return read_string(L, r);
  case '{': r->at++; return read_table(L, r, '}', depth);
  case '[': r->at++; return read_table(L, r, ']', depth);
  case 'n': lua_pushnil(L); return takes(r, "null");
  case 't': lua_pushboolean(L, 1); return takes(r, "true");
  case 'f': lua_pushboolean(L, 0); return takes(r, "false");
  default: return read_number(L, r);
  }
}

/* Pushes the value, or nothing and answers 0. */
static int json_read(lua_State *L, const char *text, size_t n) {
  int top = lua_gettop(L);
  Reader r = {text, text + n};
  if (read_value(L, &r, 0)) {
    skip_space(&r);
    if (r.at == r.end) return 1;
  }
  lua_settop(L, top);
  return 0;
}
