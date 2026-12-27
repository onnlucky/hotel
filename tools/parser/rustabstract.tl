# the Rust backend of tlmeta: a parser in Rust (src/parser/); the actions of a grammar, written as C
# expressions like `process_expr(l, rs)` or `tlINT('"')` (the grammars were first made for a VM in C),
# are translated to the functions of src/parser/meta.rs

rustabstract = (grammar ->


names = Map.mutable
grammar.each: rule -> names[rule.name] = rule

TERMS = [prim=true,token=true,indent=true,addindent=true,setindent=true,resetindent=true,anchor=true]

callersmap = Map.mutable
callingmap = Map.mutable
callers = rule, name ->
    assert name
    { TERMS[rule.type]    }: null
    { rule.type == "not"  }: callers(rule.term, name)
    { rule.type == "ahead"}: callers(rule.term, name)
    { rule.type == "name" }: callers(rule.term, name)
    { rule.type == "call" }: callersmap[rule.target] = (callersmap[rule.target] or 0) + 1
                             callingmap[name] = (callingmap[name] or 0) + 1
    { rule.type == "or"   }: rule.terms.each(t -> callers(t, name))
    { rule.type == "opt"  }: callers(rule.term, name)
    { rule.type == "star" }: callers(rule.term, name)
    { rule.type == "plus" }: callers(rule.term, name)
    { rule.type == "starsep" }: callers(rule.term, name); callers(rule.sep, name)
    { rule.type == "plussep" }: callers(rule.term, name); callers(rule.sep, name)
    { rule.type == "and"  }: rule.terms.each(t -> callers(t, name))
    {                     }: throw "unknown callers $(repr(rule))"
grammar.each: rule -> callers(rule, rule.name)

consumers = Map.mutable

# TODO fold this in with tracing??
# 2 == terminal
# 1 == maybe but might not consume tokens
# false == not terminal
isterm2 = rule, seen ->
    assert seen
    name = try(rule.name)
    seen = { not name        }: seen
           { seen.find(name) }: return false
           {                 }: seen.add(name)
    #print "seen:", try(rule.name), repr(seen)
    { rule.type == "prim" and try(rule.text) }: 2
    { TERMS[rule.type]    }: 1
    { rule.type == "call" }: isterm(names[rule.target], seen)
    { rule.type == "not"  }: if isterm(rule.term, seen): return 1
    { rule.type == "ahead"}: if isterm(rule.term, seen): return 1
    { rule.type == "name" }: isterm(rule.term, seen)
    { rule.type == "or"   }:
        var $type = 2
        rule.terms.each: term ->
            t = isterm(term, seen)
            if not t: return false
            if t == 1: $type = t
        return $type
    { rule.type == "opt"  }: if isterm(rule.term, seen): return 1
                             return false
    { rule.type == "star" }:
        if isterm(rule.term, seen): return 1
        return false
    { rule.type == "plus" }:
        isterm(rule.term, seen)
    { rule.type == "starsep" }:
        if isterm(rule.term, seen) and isterm(rule.sep, seen): return 1
        return false
    { rule.type == "plussep" }:
        if not isterm(rule.sep, seen): return false
        isterm(rule.term, seen)
    { rule.type == "and"  }:
        var $type = 1
        rule.terms.each: term ->
            t = isterm(term, seen)
            if not t: return false
            if t == 2: $type = t
        return $type
    {                     }: throw "unknown isterm $(repr(rule))"

isterm = rule, seen ->
    cache = consumers[rule]
    if isDefined(cache): return cache
    term = isterm2(rule, seen)
    consumers[rule] = term

# TODO cache as well, or merge with above??
directleft = Map.mutable
trace = rule ->
    step = rule, seen ->
        { rule.type == "prim" and try(rule.text) }: true
        { TERMS[rule.type]    }: false
        { rule.type == "call" }:
            if seen.find(rule.target):
                directleft[rule.target] = true
                return true, true
            step(names[rule.target], seen.add(rule.target))
        { rule.type == "not"  }: false
        { rule.type == "ahead"}: false
        { rule.type == "name" }: step(rule.term, seen)
        { rule.type == "opt"  }: false
        { rule.type == "star" }: false
        { rule.type == "starsep" }: false
        { rule.type == "plus" }: return step(rule.term, seen)
        { rule.type == "plussep" }: return step(rule.term, seen)
        { rule.type == "or"   }:
            rule.terms.each: term ->
                if not step(term, seen): return false
            return true
        { rule.type == "and"  }:
            rule.terms.each: term ->
                # handle type == "call" when it is direct left recursive
                consumes, direct = step(term, seen)
                if direct: continue
                if consumes: return true
            return false
        {                     }:
            throw "unknown step for: $(repr(rule))"
    step(rule, [rule.name])

grammar = grammar.map(rule ->
    terminal = isterm(rule, [])
    terminal = try(terminal >= 2) or false
    consumes = trace(rule)
    callers = callersmap[rule.name] or 0
    calling = callingmap[rule.name] or 0
    left = directleft[rule.name] or false
    if false: print "rule:", rule.name, rule.type, "terminal:", terminal, "consumes:", consumes, "callers:", callers, "calling:", calling, "left:", left
    Object.set(rule, {{terminal, consumes, callers, calling, left}})
)
names.clear
grammar.each: rule -> names[rule.name] = rule


# ---- Rust ----

lines = List.mutable
lines.add "// generated by tools/parser/tlmeta.tl with rustabstract.tl: do not edit"
lines.add "#![allow(unused_mut, unused_variables, unused_labels, unused_assignments, non_snake_case, dead_code)]"
lines.add ""
lines.add "use super::meta::*;"
lines.add "use crate::value::Value;"
lines.add ""
lines.add "pub fn parse_start(p: &mut Parser) -> State {"
lines.add "    r_start(p, 0, 0, false)"
lines.add "}"
lines.add ""

# a Rust string literal of a text
rstr = text ->
    out = text.map(c ->
        { c == "\"" }: "\\\""
        { c == "\\" }: "\\\\"
        { c == "\n" }: "\\n"
        { c == "\r" }: "\\r"
        { c == "\t" }: "\\t"
        { c.code < 32 }: "\\u{" + c.code.toString(16) + "}"
        { }: c
    )
    "\"" + out.join("") + "\""

IDSTART = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_"
IDCHAR = IDSTART + "0123456789"
DIGITS = "0123456789"

# an action, a C expression of calls, names and literals, as Rust: a call `f(...)` is `m_f(...)` of
# meta.rs, a name the value it was bound to (v_name), `_p` the parser, tlNull null and C's null (no
# value) undefined
translate = act ->
    # how often each name is in it: the last use of a value can have it, others get a copy
    uses = Map.mutable(default=0)
    out = List.mutable
    n = act.size
    var $word = ""
    act.each: c ->
        { IDCHAR.find(c) }: $word = $word + c
        {                }: uses[$word] += 1; $word = ""
    uses[$word] += 1
    var i = 1
    while i <= n:
        c = act[i]
        if IDSTART.find(c):
            var j = i
            while j <= n and IDCHAR.find(act[j]): j += 1
            id = act[i:j - 1]
            i = j
            var k = i
            while k <= n and act[k] == " ": k += 1
            iscall = k <= n and act[k] == "("
            { iscall }: out.add("m_" + id)
            { id == "_p" }: out.add("p")
            # C's null is no value at all: a field set to it reads as undefined
            { id == "null" }: out.add("Value::undef()")
            { id == "tlNull" }: out.add("Value::Null")
            { id == "tlTrue" }: out.add("Value::Bool(true)")
            { id == "tlFalse" }: out.add("Value::Bool(false)")
            { uses[id] > 1 }: uses[id] -= 1; out.add("v_" + id + ".clone()")
            { }: out.add("v_" + id)
            continue
        if c == "'":
            var j = i + 1
            if act[j] == "\\": j += 1
            j += 1
            # C's '\b' and '\f' are no escapes in Rust
            lit = { act[i:j] == "'\\b'" }: "'\\u{8}'"
                  { act[i:j] == "'\\f'" }: "'\\u{c}'"
                  {                      }: act[i:j]
            out.add("Value::Int(" + lit + " as i64)")
            i = j + 1
            continue
        if DIGITS.find(c) or (c == "-" and i < n and DIGITS.find(act[i + 1])):
            var j = i + 1
            while j <= n and DIGITS.find(act[j]): j += 1
            out.add("Value::Int(" + act[i:j - 1] + ")")
            i = j
            continue
        out.add(c)
        i += 1
    out.join("")

emit_declare = rule -> null

can_optimize_and = t ->
    if not try(t.type == "and"): return false
    if try(t.act): return false
    if t.terms.size != 1: return false
    if t.terms[1].type == "name": return false
    true

directterm = term ->
    if term.type != "call": return
    if not directleft[term.target]: return
    rule = names[term.target]
    if rule.type != "and": return
    rule.terms.first

# returns true if this parse always consumes input if successful
consumes = term ->
    { term.type == "call" }: return names[term.target].consumes
    { term.type == "prim" }: return try(term.text) != null
    { term.type == "name" }: return consumes(term.term)
    { term.type == "token"}: return false
    { }: throw "unknown consumes term:"+ repr(term)

emit = term, ignored(=null) ->
    sign = if(ignored, "true", "ignored")
    { term.type == "call" }: "r_$(term.target)(p, pos, if start == pos { rec } else { 0 }, $sign)"
    { term.type == "prim" and try(term.text) }:
        text = rstr(term.text)
        "prim_$(term.target)(p, pos, $text, $sign)"
    { term.type == "prim" }: "prim_$(term.target)(p, pos, $sign)"
    { term.type == "name" }: return emit(term.term, ignored)
    { term.type == "token"}:
        token = rstr(term.token)
        "state_ok(pos, if $sign { Value::Null } else { Value::str($token) })"
    { }: throw "unknown emit term:"+ repr(term)

# if what a rule gives depends on the indentation around it; seen: the rules looked at
isindented = rule, seen ->
    in = r -> isindented(r, seen)
    { rule.type == "call" }:
        if seen.has(rule.target): return false
        seen.add(rule.target)
        in(names[rule.target])
    { ["indent", "addindent", "setindent"].indexOf(rule.type) }: true
    { rule.type == "or" }: rule.terms.any(in)
    { rule.type == "and" }:
        # after a resetindent it does not
        reset = rule.terms.find(t -> t.type == "resetindent")
        rule.terms[:(reset or rule.terms.size + 1) - 1].any(in)
    { rule.type == "starsep" or rule.type == "plussep" }: in(rule.term) or in(rule.sep)
    { ["not", "ahead", "name", "opt", "star", "plus"].indexOf(rule.type) }: in(rule.term)
    { }: false

# the rules of hotel's own grammar that are tried again and again at one place, by one rule after the
# other: what they gave there is kept, also that they failed. The other grammars hardly ever go back
KEEP = { names.has("mexpr") }: ["ws", "wsnl", "sign", "num", "name", "text", "reserved", "opname", "ref", "intro", "met"]
       {                    }: []
KEEP.each: name ->
    assert not directleft[name]
    assert not isindented(names[name], Set.mutable(name)), "what $name gives depends on the indentation"

rectokens = Map.mutable
rectoken = name ->
    if not rectokens.has(name): rectokens[name] = rectokens.size
    1 << rectokens[name]

emit_rule = rule ->
    rn = rstr(rule.name)
    keep = KEEP.indexOf(rule.name)
    if keep:
        lines.add "fn r_$(rule.name)(p: &mut Parser, start: usize, rec: u64, ignored: bool) -> State { // kept"
        lines.add "    let token = $(100 + keep * 2) + ignored as u32;"
        lines.add "    if let Some(s) = kept(p, start, token) { return s; }"
        lines.add "    let r = r_$(rule.name)_new(p, start, rec, ignored);"
        lines.add "    keep(p, start, token, r)"
        lines.add "}"
        lines.add ""
    fn = { keep }: rule.name + "_new"
         {      }: rule.name
    # what these gave at a place is kept, apart for when the value is ignored, as then there is none
    kept = ["expr", "mexpr", "value", "body", "bodynl"].indexOf(rule.name)
    cache = { kept }: "$(kept * 2) + ignored as u32"
            {      }: "0"
    if kept:
        lines.add "fn r_$(fn)(p: &mut Parser, start: usize, rec: u64, ignored: bool) -> State { // $(rule.type)"
        lines.add "    let c = cached(p, start, $cache);"
        lines.add "    if c.ok { return parser_pass(p, start, c, 0); }"
        lines.add "    if too_deep(p, start) { return c; }"
        lines.add "    p.depth += 1;"
        lines.add "    let r = r_$(fn)_depth(p, start, rec, ignored);"
        lines.add "    p.depth -= 1;"
        lines.add "    r"
        lines.add "}"
        lines.add ""
        lines.add "fn r_$(fn)_depth(p: &mut Parser, start: usize, mut rec: u64, ignored: bool) -> State { // $(rule.type)"
    else:
        lines.add "fn r_$(fn)(p: &mut Parser, start: usize, mut rec: u64, ignored: bool) -> State { // $(rule.type)"
    lines.add "    let mut pos = start;"
    pass = "parser_pass(p, start, "
    { can_optimize_and(rule) }:
        assert not directleft[rule.name]
        lines.add "    let r = " + emit(rule.terms[1]) + ";"
        if consumes(rule.terms[1]):
            lines.add "    if r.ok { parser_commit(p, r.pos, $rn, 1); }"
        lines.add "    if r.ok { return $(pass)r, $cache); }"
        lines.add "    if p.error_line != 0 { return r; }"
        lines.add "    parser_fail(p, start)"
    { rule.type == "not" }:
        lines.add "    let r = " + emit(rule.term, true) + ";"
        lines.add "    if r.ok { return parser_fail(p, start); }"
        lines.add "    $(pass)state_ok(start, Value::Null), $cache)"
    { rule.type == "ahead" }:
        lines.add "    let r = " + emit(rule.term, true) + ";"
        lines.add "    if !r.ok { return parser_fail(p, start); }"
        lines.add "    $(pass)state_ok(start, Value::Null), $cache)"
    { rule.type == "opt" }:
        lines.add "    let mut v = Value::Null;"
        lines.add "    let r = " + emit(rule.term) + ";"
        lines.add "    if r.ok { v = r.value; pos = r.pos; }"
        lines.add "    $(pass)state_ok(pos, v), $cache)"
    { rule.type == "star" }:
        lines.add "    let mut arr: Option<Vec<Value>> = if ignored { None } else { Some(vec![]) };"
        lines.add "    loop {"
        lines.add "        let r = " + emit(rule.term) + ";"
        lines.add "        if !r.ok { return $(pass)state_ok(pos, list_of(arr)), $cache); }"
        lines.add "        if let Some(a) = &mut arr { a.push(r.value); }"
        lines.add "        pos = r.pos;"
        lines.add "    }"
    { rule.type == "starsep" or rule.type == "plussep" }:
        lines.add "    let mut arr: Option<Vec<Value>> = if ignored { None } else { Some(vec![]) };"
        lines.add "    let r = " + emit(rule.term) + ";"
        { rule.type == "starsep" }: lines.add "    if !r.ok { return $(pass)state_ok(pos, list_of(arr)), $cache); }"
        {                        }: lines.add "    if !r.ok { return parser_fail(p, start); }"
        lines.add "    if let Some(a) = &mut arr { a.push(r.value); }"
        lines.add "    pos = r.pos;"
        lines.add "    loop {"
        lines.add "        let r = " + emit(rule.sep, true) + ";"
        lines.add "        if !r.ok { return $(pass)state_ok(pos, list_of(arr)), $cache); }"
        lines.add "        let pos2 = r.pos;"
        lines.add "        pos = r.pos;"
        lines.add "        let r = " + emit(rule.term) + ";"
        lines.add "        if !r.ok { return $(pass)state_ok(pos2, list_of(arr)), $cache); }"
        lines.add "        if let Some(a) = &mut arr { a.push(r.value); }"
        lines.add "        pos = r.pos;"
        lines.add "    }"
    { rule.type == "plus" }:
        lines.add "    let mut arr: Option<Vec<Value>> = if ignored { None } else { Some(vec![]) };"
        lines.add "    let r = " + emit(rule.term) + ";"
        lines.add "    if !r.ok { return parser_fail(p, start); }"
        lines.add "    if let Some(a) = &mut arr { a.push(r.value); }"
        lines.add "    pos = r.pos;"
        lines.add "    loop {"
        lines.add "        let r = " + emit(rule.term) + ";"
        lines.add "        if !r.ok { return $(pass)state_ok(pos, list_of(arr)), $cache); }"
        lines.add "        if let Some(a) = &mut arr { a.push(r.value); }"
        lines.add "        pos = r.pos;"
        lines.add "    }"
    { rule.type == "or" }:
        directs = List.mutable
        lines.add "    let mut r: State;"
        if rule.terms.map(t -> directterm(t)).filter.size > 0:
            rec = rectoken(rule.name)
            lines.add "    if (rec & $rec) == $rec { return parser_fail(p, start); }"
            lines.add "    rec |= $rec;"
        lines.add "    'directs: {"
        rule.terms.each: term ->
            direct = directterm(term)
            { direct }: if directs.find(direct): continue
                        directs.add(direct)
                        lines.add "        r = " + emit(direct) + ";"
                        lines.add "        if r.ok { break 'directs; }"
            {        }: lines.add "        r = " + emit(term) + ";"
                        if directs.size > 0:
                            lines.add "        if r.ok { break 'directs; }"
                        if directs.size == 0:
                            lines.add "        if r.ok { return $(pass)r, $cache); }"
                            lines.add "        if p.error_line != 0 { return r; }"
        # the block is the last expression of the function, unless the loop below follows it
        { directs.size > 0 }: lines.add "        return parser_fail(p, start);"
        {                  }: lines.add "        parser_fail(p, start)"
        lines.add "    }"
        if directs.size > 0:
            lines.add "    loop {"
            lines.add "        let r2 = r;"
            lines.add "        pos = r2.pos;"
            rule.terms.each: term ->
                if not directterm(term): continue
                lines.add "        r = " + emit(term) + ";"
                lines.add "        if r.ok { continue; }"
            lines.add "        return $(pass)r2, $cache);"
            lines.add "    }"
    { rule.type == "and" }:
        var $anchor = null
        var $indent = null
        bound = List.mutable
        lines.add "    let mut r = state_fail(start);"
        rule.terms.each: term, n ->
            # skip first term if directleft recursive, or parent will take care of it
            if n == 1 and directleft[rule.name]: continue
            if term.type == "resetindent":
                lines.add "    let indent_saved = p.indent; p.indent = 0;"
                $indent = true
                continue
            if term.type == "addindent":
                lines.add "    let new_indent = parser_indent(p, pos);"
                lines.add "    if p.indent >= new_indent { return parser_fail(p, pos); }"
                lines.add "    let indent_saved = p.indent; p.indent = new_indent;"
                $indent = true
                continue
            if term.type == "setindent":
                lines.add "    let new_indent = parser_indent(p, pos);"
                lines.add "    if p.indent > new_indent { return parser_fail(p, pos); }"
                lines.add "    let indent_saved = p.indent; p.indent = new_indent;"
                $indent = true
                continue
            restore = { $indent }: "p.indent = indent_saved; "
                      {         }: ""
            if term.type == "indent":
                lines.add "    if p.indent != parser_indent(p, pos) { $(restore)return parser_fail(p, pos); }"
                continue
            if term.type == "anchor":
                msg = rstr(term.msg)
                { not $anchor }: lines.add "    let mut anchor = parser_set_anchor(p, Some($msg));"
                {             }: lines.add "    anchor = parser_set_anchor(p, Some($msg));"
                $anchor = true
                continue
            ignored = { term.type == "name"  }: false
                      { n == rule.terms.size }: bound.size > 0
                      {                      }: true
            lines.add "    r = " + emit(term, ignored) + ";"
            { not $anchor }: lines.add "    if !r.ok { $(restore)return parser_fail(p, pos); }"
            {             }: lines.add "    if !r.ok { $(restore)return parser_error(p, $rn, start, pos); }"
            if term.type == "name":
                assert not ignored
                bound.add term.value
                lines.add "    let v_$(term.value) = r.value;"
            lines.add "    pos = r.pos;"
            if consumes(term):
                lines.add "    parser_commit(p, pos, $rn, $n);"
        { try(rule.act)  }:
            act = translate(rule.act)
            { act == "Value::Null" }: lines.add "    let v = Value::Null;"
            {                      }: lines.add "    let v = if !ignored { " + act + " } else { Value::Null };"
        { bound.size > 0 }:
            inner = bound.toList.map(n -> "(\"$n\", v_$n)").join(", ")
            lines.add "    let v = if !ignored { object_of([$inner]) } else { Value::Null };"
        {                }:
            lines.add "    let v = r.value;"
        if $anchor: lines.add "    p.anchor = anchor;"
        if $indent: lines.add "    p.indent = indent_saved;"
        if try(rule.act): lines.add "    if p.error_line != 0 { return state_fail(start); }"
        lines.add "    $(pass)state_ok(pos, v), $cache)"
    { }: throw "unknown emit_rule: " +repr(rule)
    lines.add "}"
    lines.add ""
grammar.each(r -> emit_rule(r))

return lines.join("\n")
)
