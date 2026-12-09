#include "tl.h"
#include "platform.h"

typedef struct State {
    int ok;
    int pos;
#ifndef NO_VALUE
    tlHandle value;
#endif
} State;

typedef struct CacheState {
    int start;
    int token;
    State state;
} CacheState;

typedef struct Parser {
    int len;
    const char* input;
    int upto;
    bool backtracking;
    const char* anchor;
    int indent;

    const char* last_rule;
    int last_step;

    int cache_at;
    int cache_len;
    CacheState* cache;

    uint8_t* out;
#ifndef NO_VALUE
    tlHandle value;
#endif

    int error_line;
    int error_char;
    int error_pos_begin;
    int error_pos_end;
    int error_line_begin;
    int error_line_end;
    const char* error_rule;
    const char* error_msg;
} Parser;

static void init();
static Parser* parser_new(const char* input, int len) {
#ifndef NO_VALUE
    init();
#endif
    Parser* parser = calloc(1, sizeof(Parser));
    if (!len) len = (int)strlen(input);
    parser->len = len;
    parser->input = input;
    parser->out = calloc(1, len + 1);
    parser->indent = -1;
    return parser;
}

static void parser_free(Parser* parser) {
    free(parser->out);
    free(parser);
}

static void parser_line_char(Parser* p, int pos, int* pline, int* pchar) {
    int l = 0; int c = 0;
    for (int i = 0; i < pos; i++) {
        if (p->input[i] == '\n') { l++; c = 0; } else { c++; }
    }
    if (pline) *pline = l + 1;
    if (pchar) *pchar = c + 1;
}

static void parser_process_error(Parser* p) {
    parser_line_char(p, p->error_pos_end, &p->error_line, &p->error_char);

    int begin = p->error_pos_begin;
    int end = p->error_pos_end;
    while (begin > 0 && p->input[begin] != '\n') begin--;
    while (end < p->len && p->input[end] != '\n') end++;
    if (begin != 0 && begin < end) begin++;
    p->error_line_begin = begin;
    p->error_line_end = end;
}

typedef State(*ParserRule)(Parser*, int, int, bool);
static bool parser_parse(Parser* p, ParserRule rule) {
    State s = rule(p, 0, 0, false);
    if (!s.ok) {
        if (!p->error_msg) {
            p->error_msg = p->last_rule;
            p->error_rule = p->last_rule;
            p->error_pos_begin = p->error_pos_end = p->upto;
            parser_process_error(p);
        }
        return false;
    } else if (p->input[s.pos] != 0) {
        p->error_msg = "incomplete parse";
        return false;
    }
#ifndef NO_VALUE
    p->value = s.value;
#endif
    return true;
}

static int parser_indent(Parser* p, int pos) {
    int indent = 0;
    int begin = pos;
    while (begin > 0 && p->input[begin] != '\n') begin--;
    if (begin != 0 && begin < pos) begin++;
    for (; begin < pos; begin++) {
        char c = p->input[begin];
        if (c == '\t') {
            indent += 1 << 16;
        } else {
            indent += 1;
        }
    }
    //print("indent: %d", indent);
    return indent;
}

static State state_fail(int pos) {
    return (State){.pos=pos};
}

static State state_ok(int pos, tlHandle value) {
#ifndef NO_VALUE
    return (State){.ok=1,.pos=pos,.value=value};
#else
    return (State){.ok=1,.pos=pos};
#endif
}

typedef State(Rule)(Parser*,int);

static State parser_enter(Parser* p, const char* name, int pos) {
    //print(">> enter: %s %d '%c'", name, pos, p->input[pos]);
    return (State){};
}
static const char* parser_set_anchor(Parser* p, const char* anchor) {
    const char* prev = p->anchor;
    p->anchor = anchor;
    //print("SET ANCHOR %s", anchor);
    return prev;
}

static State parser_error(Parser* p, const char* name, int begin, int end) {
    const int pos = end;
    if (p->error_msg) return state_fail(pos);

    if (end < begin) end = begin;

    p->error_rule = name;
    p->error_msg = p->anchor;
    p->error_pos_begin = begin;
    p->error_pos_end = end;

    parser_process_error(p);
    return state_fail(pos);
}

static State parser_fail(Parser* p, const char* name, int pos) {
    p->backtracking = true;
    return state_fail(pos);
}

static void parser_commit(Parser* p, int pos, const char* name, int step) {
    //print(">> commit: %s@%d %d", name, step, pos);
    if (pos > p->upto) {
        p->backtracking = false;
    }
    if (!p->backtracking && pos >= p->upto) {
        //print(">> COMMIT: %s@%d %d", name, step, pos);
        p->upto = pos;
        p->last_rule = name;
        p->last_step = step;
    }
}

static State parser_pass(Parser* p, const char* name, int start, State state, int cache_token) {
    //print("<< pass: %s (cache: %d) %d -- %s", name, cache_token, state.pos, tl_repr(state.value));
    if (!cache_token) return state;
    for (int i = p->cache_at - 1; i >= 0; i--) {
        if (p->cache[i].start == start && p->cache[i].token == cache_token) {
            assert(p->cache[i].state.ok);
            if (p->cache[i].state.pos == state.pos) {
                assert(p->cache[i].state.value == state.value);
                return state;
            }
            //print("CACHE UPDATE: %s %d(%d), %d - %d(was: %d)", name, i, p->cache_at, start, state.pos, p->cache[i].state.pos);
            p->cache[i].start = start;
            p->cache[i].token = cache_token;
            p->cache[i].state = state;
            return state;
        }
    }
    if (p->cache_len <= p->cache_at) {
        if (p->cache_len == 0) p->cache_len = 1024; else p->cache_len *= 2;
        p->cache = realloc(p->cache, p->cache_len * sizeof(CacheState));
        //print("resizing cache: %d", p->cache_len);
    }
    //print("CACHE INSERT: %s %d, %d - %d", name, p->cache_at, start, state.pos);
    p->cache[p->cache_at].start = start;
    p->cache[p->cache_at].token = cache_token;
    p->cache[p->cache_at].state = state;
    p->cache_at++;
    return state;
}

static State cached(Parser* p, const char* name, int pos, int cache_token) {
    for (int i = p->cache_at - 1; i >= 0; i--) {
        if (p->cache[i].start == pos && p->cache[i].token == cache_token) {
            //print("CACHE HIT: %s %d(%d), %d - %d", name, i, p->cache_at, pos, p->cache[i].state.pos);
            assert(p->cache[i].state.ok);
            return p->cache[i].state;
        }
    }
    //print("CACHE MISS: %s %d %d", name, pos, p->cache_at);
    return state_fail(pos);
}

static State prim_end(Parser* p, int pos, bool ignored) {
    int c = p->input[pos];
    if (c) return state_fail(pos);
    return state_ok(pos, tlNull);
}

static State prim_pos(Parser* p, int pos, bool ignored) {
    return state_ok(pos, tlINT(pos));
}

static State prim_any(Parser* p, int pos, bool ignored) {
    int c = p->input[pos];
    if (!c) return state_fail(pos);
    return state_ok(pos + 1, tlINT(c));
}

static State prim_ws(Parser* p, int pos, bool ignored) {
    while (1) {
        int c = p->input[pos];
        if (c == 0 || c > 32 || c == '\r' || c == '\n') break;
        pos++;
    }
    return state_ok(pos, tlNull);
}

// `linestart` in a grammar: matches nothing, where only spaces and tabs come before pos on its line
static State prim_linestart(Parser* p, int pos, bool ignored) {
    for (int i = pos - 1; i >= 0 && p->input[i] != '\n' && p->input[i] != '\r'; i--) {
        if (p->input[i] != ' ' && p->input[i] != '\t') return parser_fail(p, "linestart", pos);
    }
    return state_ok(pos, tlNull);
}

// a text of several lines (`"""` or `'''`) loses the indentation of its closing delimiter: the
// first line from pos that starts with it, after spaces and tabs; -1 if no line does
static int ml_close_indent(Parser* p, int pos, const char* delim, int* begin) {
    int at = pos;
    while (p->input[at]) {
        int line = at;
        while (p->input[at] == ' ' || p->input[at] == '\t') at++;
        if (strncmp(p->input + at, delim, 3) == 0) { *begin = line; return at - line; }
        while (p->input[at] && p->input[at] != '\n' && p->input[at] != '\r') at++;
        if (p->input[at] == '\r' && p->input[at + 1] == '\n') at += 2;
        else if (p->input[at]) at++;
    }
    return -1;
}

// at the start of a line of a text of several lines: skips the indentation of the closing
// delimiter, or all of a blank line's; an error for a line that is indented less
static State ml_indent(Parser* p, int pos, const char* delim, const char* name) {
    int begin = 0;
    int indent = ml_close_indent(p, pos, delim, &begin);
    if (indent < 0) return parser_fail(p, name, pos);
    if (strncmp(p->input + pos, p->input + begin, indent) == 0) return state_ok(pos + indent, tlNull);
    int at = pos;
    while (p->input[at] == ' ' || p->input[at] == '\t') at++;
    char c = p->input[at];
    if (c == '\n' || c == '\r' || c == 0) return state_ok(at, tlNull);
    const char* prev = parser_set_anchor(p, delim[0] == '\''
            ? "a line indented at least as deep as the closing ''' below"
            : "a line indented at least as deep as the closing \"\"\" below");
    State s = parser_error(p, name, at, at);
    parser_set_anchor(p, prev);
    return s;
}

// `mlindent` and `rlindent` in a grammar: the indentation of a line of a `"""` or `'''` text
static State prim_mlindent(Parser* p, int pos, bool ignored) {
    return ml_indent(p, pos, "\"\"\"", "mlindent");
}
static State prim_rlindent(Parser* p, int pos, bool ignored) {
    return ml_indent(p, pos, "'''", "rlindent");
}

static int hexdigit(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

// `ucode` in a grammar: the escape of a code point in a text, `\u{1F600}` (1 to 6 hex digits) or
// `€` (4, as JSON writes them), as the String of it; an error for one that is no code point
static State prim_ucode(Parser* p, int pos, bool ignored) {
    const char* in = p->input + pos;
    if (in[0] != '\\' || in[1] != 'u') return parser_fail(p, "ucode", pos);
    int c = 0, n = 0, end;
    if (in[2] == '{') {
        while (hexdigit(in[3 + n]) >= 0 && n < 7) { c = c * 16 + hexdigit(in[3 + n]); n++; }
        if (n == 0 || n > 6 || in[3 + n] != '}') {
            const char* prev = parser_set_anchor(p, "1 to 6 hex digits and a '}' after '\\u{'");
            State s = parser_error(p, "ucode", pos + 3 + n, pos + 3 + n);
            parser_set_anchor(p, prev);
            return s;
        }
        end = pos + 4 + n;
    } else {
        for (; n < 4; n++) {
            if (hexdigit(in[2 + n]) < 0) return parser_fail(p, "ucode", pos); // `\users` is just text
            c = c * 16 + hexdigit(in[2 + n]);
        }
        end = pos + 6;
    }
    if (c > 0x10FFFF || (c >= 0xD800 && c <= 0xDFFF)) {
        const char* prev = parser_set_anchor(p, "a code point: 0 to 10FFFF, but no surrogate (D800 to DFFF)");
        State s = parser_error(p, "ucode", pos, end);
        parser_set_anchor(p, prev);
        return s;
    }
#ifndef NO_VALUE
    return state_ok(end, ignored? tlNull : tlStringFromCode(c));
#else
    return state_ok(end, tlNull);
#endif
}

// the code of `\uXXXX` at in, or -1
static int hex4escape(const char* in) {
    if (in[0] != '\\' || in[1] != 'u') return -1;
    int c = 0;
    for (int n = 0; n < 4; n++) {
        int d = hexdigit(in[2 + n]);
        if (d < 0) return -1;
        c = c * 16 + d;
    }
    return c;
}

// `jucode` in a grammar: JSON's `€`, and `😀` for a character past U+FFFF (a
// surrogate pair), as the String of it; a surrogate on its own becomes U+FFFD
static State prim_jucode(Parser* p, int pos, bool ignored) {
    const char* in = p->input + pos;
    int c = hex4escape(in);
    if (c < 0) return parser_fail(p, "jucode", pos);
    int end = pos + 6;
    if (c >= 0xD800 && c <= 0xDBFF) {
        int low = hex4escape(in + 6);
        if (low >= 0xDC00 && low <= 0xDFFF) {
            c = 0x10000 + ((c - 0xD800) << 10) + (low - 0xDC00);
            end += 6;
        } else {
            c = 0xFFFD;
        }
    } else if (c >= 0xDC00 && c <= 0xDFFF) {
        c = 0xFFFD;
    }
#ifndef NO_VALUE
    return state_ok(end, ignored? tlNull : tlStringFromCode(c));
#else
    return state_ok(end, tlNull);
#endif
}

static State prim_wsnl(Parser* p, int pos, bool ignored) {
    while (1) {
        int c = p->input[pos];
        if (c == 0 || c > 32) break;
        pos++;
    }
    return state_ok(pos, tlNull);
}

static State prim_char(Parser* p, int pos, const char* chars, bool ignored) {
    //print("CHAR: %s", chars);
    int c = p->input[pos];
    if (!c) return state_fail(pos);
    while (*chars) {
        if (*chars == c) {
            return state_ok(pos + 1, tlINT(c));
        }
        chars++;
    }
    return state_fail(pos);
}

static State prim_text(Parser* p, int pos, const char* chars, bool ignored) {
    //print("TEXT: %s", chars);
    int start = pos;
    while (*chars) {
        int c = p->input[pos];
        if (!c) return state_fail(start);
        if (*chars != c) return state_fail(start);
        pos++; chars++;
    }
    if (ignored) return state_ok(pos, tlNull);

#ifndef NO_VALUE
    int len = pos - start;
    char* buf = malloc(len + 1);
    memcpy(buf, p->input + start, len);
    buf[len] = 0;

    return state_ok(pos, tlStringFromTake(buf, len));
#else
    return state_ok(pos, tlNull);
#endif
}

#ifndef NO_VALUE

static tlSym g_s_ref;
static tlSym g_s_target;
static tlSym g_s_call;
static tlSym g_s_block;
static tlSym g_s_op;
static tlSym g_s_pos;

static tlSym g_s_string;
static tlSym g_s_assert;
static tlSym g_s_if;
static tlSym g_s_else;
static tlSym g_s_not;

static tlSym g_s_k;
static tlSym g_s_v;
static tlSym g_s_n;
static tlSym g_s_r;

static tlSym g_s_get;
static tlSym g_s_slice;
static tlSym g_s_set;
static tlSym g_s__set;

static tlSym g_s_method;
static tlSym g_s_classmethod;
static tlSym g_s_asyncmethod;
static tlSym g_s_safemethod;
static tlSym g_s_setfieldop;
static tlSym g_s_setindexop;

static void init() {
    if (g_s_string) return;
    g_s_ref = tlSYM("ref");
    g_s_target = tlSYM("target");
    g_s_call = tlSYM("call");
    g_s_block = tlSYM("block");
    g_s_op = tlSYM("op");
    g_s_pos = tlSYM("pos");

    g_s_string = tlSYM("string");
    g_s_assert = tlSYM("assert");
    g_s_if = tlSYM("if");
    g_s_else = tlSYM("else");
    g_s_not = tlSYM("not");

    g_s_k = tlSYM("k");
    g_s_v = tlSYM("v");
    g_s_n = tlSYM("n");
    g_s_r = tlSYM("r");

    g_s_get = tlSYM("get");
    g_s_slice = tlSYM("slice");
    g_s_set = tlSYM("set");
    g_s__set = tlSYM("_set");

    g_s_method = tlSYM("method");
    g_s_classmethod = tlSYM("classmethod");
    g_s_asyncmethod = tlSYM("asyncmethod");
    g_s_safemethod = tlSYM("safemethod");
    g_s_setfieldop = tlSYM("setfieldop");
    g_s_setindexop = tlSYM("setindexop");
}

// ** tools **

/// add an element to the front of a tlList
static tlList* prepend(tlHandle list, tlHandle element) {
    return tlListPrepend(tlListAs(list), element);
}

/// take a list of lists and return a list with all sublist concatenated
static tlList* flatten(tlHandle list) {
    tlList* l = tlListAs(list);
    int size = tlListSize(l);
    if (size == 0) return tlListEmpty();
    tlList* res = tlListGet(l, 0);
    for (int i = 1; i < size; i++) {
        res = tlListCat(res, tlListGet(l, i));
    }
    return res;
}

/// make a string from a list of bytes (tlINT's) and Strings (a `\u{...}` escape)
static tlString* String(tlHandle list) {
    tlList* l = tlListAs(list);
    int n = tlListSize(l);
    int size = 0;
    for (int i = 0; i < n; i++) {
        tlHandle v = tlListGet(l, i);
        size += tlStringIs(v)? tlStringSize(tlStringAs(v)) : 1;
    }
    char* buf = malloc_atomic(size + 1);
    int j = 0;
    for (int i = 0; i < n; i++) {
        tlHandle v = tlListGet(l, i);
        if (tlStringIs(v)) {
            memcpy(buf + j, tlStringData(tlStringAs(v)), tlStringSize(tlStringAs(v)));
            j += tlStringSize(tlStringAs(v));
        } else {
            buf[j++] = tl_int(v);
        }
    }
    buf[j] = 0;
    return tlStringFromTake(buf, j);
}

/// make an Object from a list of key/value pairs: [{k=key,v=value}]
static tlObject* Object(tlHandle kvlist) {
    tlList* from = tlListAs(kvlist);
    int size = tlListSize(from);

    tlHashMap* map = tlHashMapNew();
    for (int i = 0; i < size; i++) {
        tlObject* kv = tlObjectAs(tlListGet(from, i));
        tlHandle k = tlObjectGet(kv, g_s_k);
        if (!k) continue;
        tlHandle v = tlObjectGet(kv, g_s_v);
        if (!v) v = tlNull;
        tlHashMapSet(map, k, v);
    }
    return tlHashMapToObject(map);
}

static int digitFromChar(int c, int radix) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'A' && c <= 'Z') return c - 'A';
    if (c >= 'a' && c <= 'z') return c - 'a';
    return 0;
}

/// make a decimal from: a tlINT(1/-1), tlList(tlINT('0'-'9')), tlList(tlINT('0'-'9')), exponent
/// the digits after the point are kept: `0.10` is a Decimal with 2 digits
static tlHandle FloatExp(tlHandle s, tlHandle whole, tlHandle frac, tlHandle exp) {
    int wn = whole? tlListSize(tlListAs(whole)) : 0;
    int fn = frac? tlListSize(tlListAs(frac)) : 0;
    char buf[wn + fn + 32];
    int n = 0;
    buf[n++] = (s && tl_int(s) < 0)? '-' : '+';
    for (int i = 0; i < wn; i++) buf[n++] = (char)tl_int(tlListGet(tlListAs(whole), i));
    if (!wn) buf[n++] = '0';
    buf[n++] = '.';
    for (int i = 0; i < fn; i++) buf[n++] = (char)tl_int(tlListGet(tlListAs(frac), i));
    if (exp && exp != tlNull) n += snprintf(buf + n, 24, "e%d", tl_int(exp));
    buf[n] = 0;
    return tlDecimalParse(buf, n);
}

static tlHandle DecimalLit(tlHandle s, tlHandle whole, tlHandle frac) {
    return FloatExp(s, whole, frac, null);
}

/// make a Float from: a tlINT(1/-1), tlList(tlINT('0'-'9')), tlList(tlINT('0'-'9')): `1.1f`, `1f`
/// read from the text as a double, not through a Decimal
static tlHandle FloatLit(tlHandle s, tlHandle whole, tlHandle frac) {
    int wn = whole? tlListSize(tlListAs(whole)) : 0;
    int fn = frac? tlListSize(tlListAs(frac)) : 0;
    char buf[wn + fn + 4];
    int n = 0;
    buf[n++] = (s && tl_int(s) < 0)? '-' : '+';
    for (int i = 0; i < wn; i++) buf[n++] = (char)tl_int(tlListGet(tlListAs(whole), i));
    if (!wn) buf[n++] = '0';
    buf[n++] = '.';
    for (int i = 0; i < fn; i++) buf[n++] = (char)tl_int(tlListGet(tlListAs(frac), i));
    buf[n] = 0;
    return tlFLOAT(strtod(buf, null));
}

/// make a number from: a tlINT(1/-1), tlList(tlINT('0'-'9')), radix
static tlHandle Number(tlHandle s, tlHandle whole, int radix) {
    tlList* l = tlListAs(whole);
    int n = tlListSize(l);
    char buf[n + 2];
    buf[0] = (s && tl_int(s) < 0)? '-' : '+';
    for (int i = 0; i < n; i++) {
        buf[i + 1] = tl_int(tlListGet(l, i));
    }
    buf[n + 1] = 0;
    return tlPARSENUM(buf, radix);
}


// ** transforms **

static tlHandle process_tail(tlHandle value, tlHandle tail) {
    if (tail == tlNull) return value;
    tlHandle target = tlObjectGet(tail, g_s_target);
    return tlObjectSet(tail, g_s_target, process_tail(value, target));
}

static tlHandle process_assert(tlHandle args, tlHandle tail, tlHandle pos, tlHandle begin, tlHandle end, Parser* parser) {
    int b = tl_int(begin);
    int e = tl_int(end);
    tlString* data = tlStringFromCopy(parser->input + b, e - b);
    tlHandle text = tlObjectFrom("n", g_s_string, "v", tlObjectFrom("type", g_s_string, "data", data, null), null);
    args = tlListAppend(tlListAs(args), text);
    tlHandle target = tlObjectFrom("type", g_s_ref, "name", g_s_assert, "pos", pos, null);
    tlHandle value = tlObjectFrom("target", target, "args", args, "type", g_s_call, "pos", begin, "endpos", end, null);
    return process_tail(value, tail);
}

static tlHandle process_if(tlHandle cond, tlHandle block, tlHandle els, tlHandle pos) {
    tlHandle target = tlObjectFrom("type", g_s_ref, "name", g_s_if, "pos", pos, null);
    tlList* args = tlListFrom1(tlObjectFrom("v", cond, null));
    if (els && els != tlNull) {
        args = tlListAppend(args, tlObjectFrom("n", g_s_else, "v", els, null));
    }
    return tlObjectFrom("target", target, "args", args, "type", g_s_call, "block", block, "pos", pos, null);
}
// does the expression return (or goto) from where it is, not from a function or scope inside it
static bool has_return(tlHandle h) {
    if (tlListIs(h)) {
        tlList* list = tlListAs(h);
        for (int i = 0, n = tlListSize(list); i < n; i++) {
            if (has_return(tlListGet(list, i))) return true;
        }
        return false;
    }
    if (!tlObjectIs(h)) return false;
    tlObject* o = tlObjectAs(h);
    tlSym type = tlSymCast(tlObjectGet(o, tlSYM("type")));
    if (type == tlSYM("function") || type == tlSYM("scope")) return false;
    if (type == g_s_ref) {
        tlSym name = tlSymCast(tlObjectGet(o, tlSYM("name")));
        return name == tlSYM("return") || name == tlSYM("goto");
    }
    for (int i = 0, n = tlObjectSize(o); i < n; i++) {
        if (has_return(tlObjectValueIter(o, i))) return true;
    }
    return false;
}

// `(e)` is just e, but when a return is in it, it must be a scope: return ends the ( ), like
// it does with more statements in it
static tlHandle process_paren(tlHandle e, tlHandle pos) {
    if (!has_return(e)) return e;
    return tlObjectFrom("pos", pos, "body", tlListFrom1(e), "type", tlSTR("scope"), null);
}

// `else if c: b` is the else of the enclosing if, it must be a block, like `else: b`; an else
// that is the if call itself would be evaluated as an argument, before the enclosing if runs
static tlHandle process_elif(tlHandle cond, tlHandle block, tlHandle els, tlHandle pos) {
    tlHandle elif = process_if(cond, block, els, pos);
    return tlObjectFrom("pos", pos, "body", tlListFrom1(elif), "type", tlSTR("block"), null);
}
static tlHandle process_postif(tlHandle cond, tlHandle expr, tlHandle pos) {
    tlHandle target = tlObjectFrom("type", g_s_ref, "name", g_s_if, "pos", pos, null);
    tlList* args = tlListFrom2(tlObjectFrom("v", cond, null), tlObjectFrom("v", expr, null));
    return tlObjectFrom("target", target, "args", args, "type", g_s_call, "pos", pos, null);
}
static tlHandle process_unless(tlHandle cond, tlHandle expr, tlHandle pos) {
    tlHandle target = tlObjectFrom("type", g_s_ref, "name", g_s_if, "pos", pos, null);
    tlHandle not_target = tlObjectFrom("type", g_s_ref, "name", g_s_not, "pos", pos, null);
    cond = tlObjectFrom("target", not_target, "args", tlListFrom1(tlObjectFrom("v", cond, null)), "type", g_s_call, "pos", pos, null);
    tlList* args = tlListFrom2(tlObjectFrom("v", cond, null), tlObjectFrom("v", expr, null));
    return tlObjectFrom("target", target, "args", args, "type", g_s_call, "pos", pos, null);
}

// the lines of a `"""` or `'''` text (each a list of Strings and `$name`/`$(...)`) as one node:
// the lines joined by new lines, a "string" without any `$`, a "stringlist" with
static tlHandle process_mltext(tlHandle lines, tlHandle pos) {
    tlList* ls = tlListAs(lines);
    int n = tlListSize(ls);
    int max = 1;
    for (int i = 0; i < n; i++) max += tlListSize(tlListAs(tlListGet(ls, i))) + 1;
    tlHandle* out = malloc(sizeof(tlHandle) * max);
    int count = 0;
    tlString* cur = null;
    for (int i = 0; i < n; i++) {
        if (i > 0) cur = cur? tlStringCat(cur, tlSTR("\n")) : tlSTR("\n");
        tlList* line = tlListAs(tlListGet(ls, i));
        for (int j = 0; j < tlListSize(line); j++) {
            tlHandle v = tlListGet(line, j);
            if (tlStringIs(v)) {
                cur = cur? tlStringCat(cur, tlStringAs(v)) : tlStringAs(v);
            } else {
                if (cur) out[count++] = cur;
                cur = null;
                out[count++] = v;
            }
        }
    }
    if (cur || count == 0) out[count++] = cur? cur : tlStringEmpty();
    tlHandle res;
    if (count == 1 && tlStringIs(out[0])) {
        res = tlObjectFrom("data", out[0], "type", tlSTR("string"), null);
    } else {
        tlList* data = tlListNew(count);
        for (int i = 0; i < count; i++) tlListSet_(data, i, out[i]);
        res = tlObjectFrom("pos", pos, "data", data, "type", tlSTR("stringlist"), null);
    }
    free(out);
    return res;
}

static tlHandle process_call(tlHandle args, tlHandle tail, tlHandle pos) {
    tlHandle value = tlObjectFrom("target", tlNull, "args", args,
            "type", g_s_call, "pos", pos, null);
    return process_tail(value, tail);
}

static tlHandle process_method(tlHandle type, tlHandle method, tlHandle args, tlHandle tail, tlHandle pos) {
    tlHandle ttype = tlNull;
    if (strcmp("::", tlStringData(type)) == 0) ttype = g_s_classmethod;
    else if (strcmp("?", tlStringData(type)) == 0) ttype = g_s_safemethod;
    else if (strcmp("!", tlStringData(type)) == 0) ttype = g_s_asyncmethod;
    else ttype = g_s_method;

    tlHandle value = tlObjectFrom("target", tlNull, "args", args, "method", method,
            "type", ttype, "pos", pos, null);
    return process_tail(value, tail);
}

static tlHandle process_set_field(tlHandle field, tlHandle value, tlHandle pos) {
    tlHandle f = tlObjectFrom("v", tlObjectFrom("type", g_s_string, "data", field, null), null);
    return tlObjectFrom("target", tlNull, "args", tlListFrom2(f, value), "method", g_s__set,
            "type", g_s_method, "pos", pos, null);
}

static tlHandle process_setop_field(tlHandle field, tlHandle value, tlHandle pos, tlHandle op) {
    return tlObjectFrom("target", tlNull, "type", g_s_setfieldop, "field", field, "rhs", value, "pos", pos, "op", op, null);
}

static tlHandle process_get(tlHandle key, tlHandle tail, tlHandle pos) {
    tlHandle value = tlObjectFrom("target", tlNull, "args", tlListFrom1(key), "method", g_s_get,
            "type", g_s_method, "pos", pos, null);
    return process_tail(value, tail);
}

static tlHandle process_set(tlHandle key, tlHandle value, tlHandle pos) {
    // index=true: `x[k] = v`, not `x.set(k, v)`, see the compiler
    return tlObjectFrom("target", tlNull, "args", tlListFrom2(key, value), "method", g_s_set,
            "type", g_s_method, "pos", pos, "index", tlTrue, null);
}

static tlHandle process_setop(tlHandle key, tlHandle value, tlHandle pos, tlHandle op) {
    return tlObjectFrom("target", tlNull, "type", g_s_setindexop, "key", key, "rhs", value, "pos", pos, "op", op, null);
}

static tlHandle process_slice(tlHandle from, tlHandle to, tlHandle tail, tlHandle pos) {
    tlHandle value = tlObjectFrom("target", tlNull, "args", tlListFrom2(from, to), "method", g_s_slice,
            "type", g_s_method, "pos", pos, null);
    return process_tail(value, tail);
}

static tlHandle process_expr(tlHandle lhs, tlHandle rhs) {
    tlList* list = tlListAs(rhs);
    for (int i = 0; i < tlListSize(list); i++) {
        tlObject* rhs = tlObjectAs(tlListGet(list, i));
        lhs = tlObjectFrom("type", g_s_op, "lhs", lhs,
            "rhs", tlObjectGet(rhs, g_s_r),
            "op", tlObjectGet(rhs, g_s_op),
            "pos", tlObjectGet(rhs, g_s_pos),
            null);
    }
    return lhs;
}

static tlHandle process_mcall(tlHandle ref, tlHandle arg, tlHandle pos) {
    return tlObjectFrom("target", ref, "args", tlListFrom1(arg),
            "type", g_s_call, "pos", pos, null);
}

static tlHandle process_add_block(tlHandle call, tlHandle block, tlHandle pos) {
    if (block == tlNull) return call;
    if (!tlObjectIs(call) || !tlObjectGet(call, g_s_target)) {
        call = tlObjectFrom("target", call, "args", tlListEmpty(),
                "type", g_s_call, "pos", pos, null);
    }
    return tlObjectSet(call, g_s_block, block);
}

// the block goes to the call right before the `:`, so in `not xs.any` or `a + xs.map` to the
// right-hand side of the operator
static tlHandle add_block_last(tlHandle e, tlHandle block, tlHandle pos) {
    if (tlObjectIs(e) && !tlObjectGet(e, g_s_target)) {
        tlHandle rhs = tlObjectGet(e, tlSYM("rhs"));
        if (rhs) return tlObjectSet(e, tlSYM("rhs"), add_block_last(rhs, block, pos));
    }
    return process_add_block(e, block, pos);
}

// `f(1, xs.map: x -> x * 2)`: a block after the last argument belongs to that argument, it is
// not the block of f; the block ends where the arguments end
static tlHandle process_arg_block(tlHandle args, tlHandle block, tlHandle pos) {
    if (block == tlNull) return args;
    tlList* list = tlListAs(args);
    int last = tlListSize(list) - 1;
    tlHandle arg = tlListGet(list, last);
    tlHandle v = add_block_last(tlObjectGet(arg, g_s_v), block, pos);
    return tlListSet(list, last, tlObjectSet(arg, g_s_v, v));
}


#endif
