// author: Onne Gorter, license: MIT (see license.txt)

// a regex implementations for hotel, uses libc regex

#include "platform.h"
#include "regex.h"

#include "value.h"
#include "string.h"

static void regexFinalizer(tlHandle handle);
static tlKind _tlRegexKind = {
    .name = "Regex",
    .finalizer = regexFinalizer,
};
tlKind* tlRegexKind;

TL_REF_TYPE(tlMatch);
struct tlMatch {
    tlHead head;
    tlString* string;
    int size;
    regmatch_t groups[];
};
static tlKind _tlMatchKind = {
    .name = "Match"
};
tlKind* tlMatchKind;

//. object Regex: create posix compatible regular expressions to match strings

static void regexFinalizer(tlHandle handle) {
    tlRegex* regex = tlRegexAs(handle);
    regfree(&regex->compiled);
}

//. call(pattern): create a regex using #pattern
//. > Regex("[^ ]+")
// TODO expose flags
static tlHandle _Regex_new(tlTask* task, tlArgs* args) {
    tlString* str = tlStringCast(tlArgsGet(args, 0));
    if (!str) TL_THROW("require a pattern");
    int flags = tl_int_or(tlArgsGet(args, 1), 0);

    tlRegex* regex = tlAlloc(tlRegexKind, sizeof(tlRegex));
    int r = regcomp(&regex->compiled, tlStringData(str), flags|REG_EXTENDED);
    if (r) {
        char buf[1024];
        regerror(r, &regex->compiled, buf, sizeof(buf));
        TL_THROW("Regex: %s", buf);
    }
    regex->pattern = str;
    return regex;
}

//. find(input): match a regex against #input and return the begin position and end position of the pattern, or null if not found
//. > s, e = Regex("[^ ]+").find("test more")
//. > assert s == 1 and e == 4
// TODO expose flags
static tlHandle _regex_find(tlTask* task, tlArgs* args) {
    tlRegex* regex = tlRegexAs(tlArgsTarget(args));
    tlString* str = tlStringCast(tlArgsGet(args, 0));
    if (!str) TL_THROW("require a String");

    int at = 1;
    tlHandle afrom = tlArgsGetNamed(args, tlSYM("from"));
    if (!afrom) afrom = tlArgsGet(args, at++);
    int from = at_offset_min(afrom, tlStringSize(str));
    if (from < 0) TL_THROW("from must be Number, not: %s", tl_str(afrom));
    from = tlStringByteForChar(str, from);

    int msize = 1;
    regmatch_t m[msize];
    int r = regexec(&regex->compiled, tlStringData(str) + from, msize, m, from?REG_NOTBOL:0);
    if (r == REG_NOMATCH) return tlNull;
    if (r == REG_ESPACE) TL_THROW("out of memory");
    return tlResultFrom(tlINT(tlStringCharForByte(str, m[0].rm_so + from) + 1), tlINT(tlStringCharForByte(str, m[0].rm_eo + from)), null);
}

//. match(string): match a regex against an input returns a #Match object or null if not a match
//. > Regex("[^ ]+").match("test more").main == "test"
// TODO expose flags
static tlHandle _regex_match(tlTask* task, tlArgs* args) {
    tlRegex* regex = tlRegexAs(tlArgsTarget(args));
    tlString* str = tlStringCast(tlArgsGet(args, 0));
    if (!str) TL_THROW("require a String");

    int at = 1;
    tlHandle afrom = tlArgsGetNamed(args, tlSYM("from"));
    if (!afrom) afrom = tlArgsGet(args, at++);
    int from = at_offset_min(afrom, tlStringSize(str));
    if (from < 0) TL_THROW("from must be Number, not: %s", tl_str(afrom));
    from = tlStringByteForChar(str, from);

    int msize = 256;
    regmatch_t m[msize];
    int r = regexec(&regex->compiled, tlStringData(str) + from, msize, m, from?REG_NOTBOL:0);
    if (r == REG_NOMATCH) return tlNull;
    if (r == REG_ESPACE) TL_THROW("out of memory");

    int size = 0;
    for (size = 0; size < msize; size++) {
        if (m[size].rm_so == -1) break;
    }

    tlMatch* match = tlAlloc(tlMatchKind, sizeof(tlMatch) + sizeof(regmatch_t) * size);
    match->string = str;
    match->size = size - 1;
    for (int i = 0; i < size; i++) {
        match->groups[i] = m[i];
        match->groups[i].rm_so += from;
        match->groups[i].rm_eo += from;
    }
    return match;
}

//. pattern: the #String the regex was made from
static tlHandle _regex_pattern(tlTask* task, tlArgs* args) {
    return tlRegexAs(tlArgsTarget(args))->pattern;
}

//. size: how many subexpressions (groups) the regex has, the size of its matches
static tlHandle _regex_size(tlTask* task, tlArgs* args) {
    return tlINT(tlRegexAs(tlArgsTarget(args))->compiled.re_nsub);
}

static tlString* matchPart(tlMatch* match, int at);
static void writeQuoted(tlBuffer* buf, tlString* str);
static int widthArg(tlArgs* args);
static tlString* cutText(const char* kind, int n, tlString* text, int width);
static tlString* quoted(tlString* str);

//. toString(width): the regex as `<Regex(2) "([a-z]+) (.+)">`: how many subexpressions it has and
//. its pattern; with #width the pattern is cut to fit in #width characters, but never to less than 10
static tlHandle _regex_toString(tlTask* task, tlArgs* args) {
    tlRegex* regex = tlRegexAs(tlArgsTarget(args));
    return cutText("Regex", (int)regex->compiled.re_nsub, quoted(regex->pattern), widthArg(args));
}

//. object Match: a #Regex result

//. main: the main result of the match, the part of the input string that actually matched the #Regex
static tlHandle _match_main(tlTask* task, tlArgs* args) {
    tlMatch* match = tlMatchAs(tlArgsTarget(args));
    if (match->groups[0].rm_eo == match->groups[0].rm_so) return tlStringEmpty();
    return tlStringFromCopy(tlStringData(match->string) + match->groups[0].rm_so, match->groups[0].rm_eo - match->groups[0].rm_so);
}

//. size: the amount of regex subexpressions matched
static tlHandle _match_size(tlTask* task, tlArgs* args) {
    tlMatch* match = tlMatchAs(tlArgsTarget(args));
    return tlINT(match->size);
}

//. get(at): get a subexpression
//. > m = Regex("\\[([^]]+)\\]\s*(.*)").match("[2014-01-01] hello world")
//. > m[1] == "2014-01-01"
//. > m[2] == "hello world"
static tlHandle _match_get(tlTask* task, tlArgs* args) {
    tlMatch* match = tlMatchAs(tlArgsTarget(args));
    int at = at_offset(tlArgsGet(args, 0), match->size);
    if (at < 0) return tlUndef();
    at++;
    if (match->groups[at].rm_eo == match->groups[at].rm_so) return tlStringEmpty();
    return tlStringFromCopy(tlStringData(match->string) + match->groups[at].rm_so, match->groups[at].rm_eo - match->groups[at].rm_so);
}

//. group(at): get begin and end of a subexpression, group(0) will return the begin and end of the whole (main) match
//. > m = Regex("\\[([^]]+)\\]\s*(.*)").match("[2014-01-01] hello world")
//. > b, e = m.group(1)
//. > assert b == 2 and e == 11
static tlHandle _match_group(tlTask* task, tlArgs* args) {
    tlMatch* match = tlMatchAs(tlArgsTarget(args));

    int at;
    if (tl_int_or(tlArgsGet(args, 0), -1) == 0) {
        at = 0;
    } else {
        at = at_offset(tlArgsGet(args, 0), match->size);
        if (at < 0) return tlUndef();
        at++;
    }
    return tlResultFrom(tlINT(tlStringCharForByte(match->string, match->groups[at].rm_so) + 1), tlINT(tlStringCharForByte(match->string, match->groups[at].rm_eo)), null);
}

// a part of the input a match covers, as a String
static tlString* matchPart(tlMatch* match, int at) {
    regmatch_t g = match->groups[at];
    if (g.rm_so < 0 || g.rm_eo <= g.rm_so) return tlStringEmpty();
    return tlStringFromCopy(tlStringData(match->string) + g.rm_so, g.rm_eo - g.rm_so);
}

static void writeQuoted(tlBuffer* buf, tlString* str) {
    tlString* esc = tlStringEscape(str, false);
    tlBufferWriteByte(buf, '"');
    tlBufferWrite(buf, tlStringData(esc), tlStringSize(esc));
    tlBufferWriteByte(buf, '"');
}

// the width argument of a toString(width), or -1 when there is none
static int widthArg(tlArgs* args) {
    tlHandle awidth = tlArgsGetNamed(args, tlSYM("width"));
    if (!awidth) awidth = tlArgsGet(args, 0);
    return tl_int_or(awidth, -1);
}

// <Kind(n) text>, with text cut to fit in width characters (when width >= 0), but never to less than
// 10 characters; a cut text ends in "...>"
static tlString* cutText(const char* kind, int n, tlString* text, int width) {
    char prefix[64];
    int prefixSize = snprintf(prefix, sizeof(prefix), "<%s(%d) ", kind, n);
    int chars = tlStringChars(text);
    const char* end = ">";
    if (width >= 0 && prefixSize + chars + 1 > width) {
        int room = width - prefixSize - 4; // room for the text, after it comes "...>"
        if (room < 10) room = 10;
        if (chars > room) {
            text = tlStringSub(text, 0, tlStringByteForChar(text, room));
            end = "...>";
        }
    }
    return tlStringCat(tlStringCat(tlStringFromCopy(prefix, prefixSize), text), tlStringFromStatic(end, strlen(end)));
}

static tlString* quoted(tlString* str) {
    tlBuffer* buf = tlBufferNew();
    writeQuoted(buf, str);
    return tlStringFromCopy(tlBufferData(buf), tlBufferSize(buf));
}

//. toString(width): the match as `<Match(2) ["x", "hello"]>`: how many subexpressions matched and
//. what they matched (the main match when there are none); with #width, what they matched is cut
//. to fit the text in #width characters, but never to less than 10: `<Match(2) ["x", "hello...>`
static tlHandle _match_toString(tlTask* task, tlArgs* args) {
    tlMatch* match = tlMatchAs(tlArgsTarget(args));
    if (match->size == 0) return cutText("Match", 0, quoted(matchPart(match, 0)), widthArg(args));

    tlBuffer* buf = tlBufferNew();
    tlBufferWriteByte(buf, '[');
    for (int i = 1; i <= match->size; i++) {
        if (i > 1) tlBufferWrite(buf, ", ", 2);
        writeQuoted(buf, matchPart(match, i));
    }
    tlBufferWriteByte(buf, ']');
    tlString* parts = tlStringFromCopy(tlBufferData(buf), tlBufferSize(buf));
    return cutText("Match", match->size, parts, widthArg(args));
}

tlHandle _isRegex(tlTask* task, tlArgs* args) { return tlBOOL(tlRegexIs(tlArgsGet(args, 0))); }

void regex_init_vm(tlVm* vm) {
    if (!_tlRegexKind.klass) {
        _tlRegexKind.klass = tlClassObjectFrom(
            "find", _regex_find,
            "match", _regex_match,
            "pattern", _regex_pattern,
            "size", _regex_size,
            "toString", _regex_toString,
            null
        );
        INIT_KIND(tlRegexKind);
    }
    tlObject* RegexStatic = tlClassObjectFrom(
        "call", _Regex_new,
        null
    );
    tlVmGlobalSet(vm, tlSYM("Regex"), RegexStatic);

    if (!_tlMatchKind.klass) {
        _tlMatchKind.klass = tlClassObjectFrom(
            "main", _match_main,
            "size", _match_size,
            "get", _match_get,
            "group", _match_group,
            "toString", _match_toString,
            null
        );
        INIT_KIND(tlMatchKind);
    }
}

