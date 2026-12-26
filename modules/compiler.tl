# hotel bytecode
#         8 |  7 |  6 |  5 |  4 |  3 |  2 |  1
# bytes: 128| 64 | 32 | 16 |  8 |  4 |  2 |  1
# TODO add -1.0 0.0 1.0 NaN -Inf +Inf ?
# format: tl01 ref [literals]*ref -> only a list of literals if ref is not a direct literal itself, last literal is root
# literal: number | string | list | map | set | binary | bytecode

# string: 000. .... byte*size       -> 5 bits size, utf8 encoded (1-32)
# list:   001. .... [ref]*size      -> 5 bits size (1-32)
# set:    010. .... [ref]*size      -> 5 bits size (1-32)
# map:    011. .... [ref,ref]*size  -> 5 bits size (1-32)
# raw:    100. .... byte*size       -> 5 bits size, raw bytes (1-32)
# bcode:  101. .... byte*size       -> 5 bits size, bytecode (1-32)

# number  1100 0... bytes*size      -> 1-8 byte signed int
# number  1100 1000 bytes*4         -> 4 byte float
# number  1100 1001 bytes*8         -> 8 byte float
# number  1100 1... bytes*size      -> (12,16,20,24,28,32,36,40) bytes bignum encoded number, not used?

# string  1110 0000 size byte*size  -> string, utf8 encoded
# list    1110 0001 size [ref]*size
# set     1110 0010 size [ref]*size
# map     1110 0011 size [ref,ref]*size
# raw     1110 0100 size byte*size  -> raw bytes
# bcode   1110 0101 size byte*size  -> byte code
# number  1110 0110 size byte*size  -> bignum encoded number
# number  1110 0111 size byte*size  -> decimal, as its text ("12.50")

# references, direct literals, lengths   0     1      2     3   4   5   6   7   8
# 11.. .... -> 6 bits literals, indexed [null, false, true, "", [], {}, -2, -1, 0, 1, ...]
# 11.. .... -> in bytecode, an instruction, replaces literals
# 0... ....                               -> 7
# 10.. .... 0... ....                     -> 13
# 10.. .... 10.. .... 0... ....           -> 19
# 10.. .... 10.. .... 10.. .... 0... .... -> 25
# notice, there is madness in there: 111. .... is the mask for all CALL opcodes, and 1100 1011 is
# INVOKE, when opcode reference module data, they can still reference the empty list using
# 1100 0100 oeps ;) it will work, but maybe better have instructions to load those?

encodeLiteral = v ->
    if isInt(v):
        if v < -2 or v > 0b0011_1111 - 8: return null
        return 0b1100_1000 + v
    { v == null  }: 0b1100_0000 | 0
    { isList(v)  }: { v.isEmpty }: 0b1100_0000 | 4
    { v == false }: 0b1100_0000 | 1
    { v == true  }: 0b1100_0000 | 2
    { v == ""    }: 0b1100_0000 | 3
    { v == {}    }: 0b1100_0000 | 5

encodeInt = i ->
    if i < 128: return i # a negative one is no byte: writing it throws
    if i >>  7 < 1 << 6: return Bytes(0b1000_0000 | i >> 7, i & 0b0111_1111)
    if i >> 13 < 1 << 6: return Bytes(0b1000_0000 | i >> 13, 0b1000_0000 | (i >> 7 & 0b0011_1111), i & 0b0111_1111)
    if i >> 19 < 1 << 6: return Bytes(0b1000_0000 | i >> 19, 0b1000_0000 | (i >> 13 & 0b0011_1111),
                                    0b1000_0000 | (i >> 7 & 0b0011_1111), i & 0b0111_1111)
    if i >> 25 < 1 << 6: return Bytes(0b1000_0000 | i >> 25, 0b1000_0000 | (i >> 19 & 0b0011_1111),
                                    0b1000_0000 | (i >> 13 & 0b0011_1111), 0b1000_0000 | (i >> 7 & 0b0011_1111), i & 0b0111_1111)
    assert false

encodeFloat = f ->
    Bytes(0b1100_1001) + f.bytes

encodeDecimal = d ->
    s = d.toString
    Bytes(0b1110_0111, encodeInt(s.byteSize), s)

encodeNumber = num ->
    # most are positions in the source
    if num >= 0 and num < 32768:
        if num < 128: return Bytes(0b1100_0000, num << 1)
        return Bytes(0b1100_0001, num >> 7, num << 1 & 0xFF)
    pos = num >= 0
    n = num.abs
    # the number in 1 to 8 bytes, highest first; the last byte has the sign in its lowest bit
    var count = 1
    while count < 8 and n >= 1 << (8 * count - 1): count += 1
    # not `1 << 63`: shifts are 64 bit signed, that overflows to a negative number
    if count < 8 or n < 2 ** 63:
        bytes = List.mutable(0b1100_0000 | (count - 1))
        var k = count - 1
        while k > 0:
            bytes.add(n >> (8 * k - 1) & 0xFF)
            k -= 1
        bytes.add((n << 1 | bool(pos, 0, 1)) & 0xFF)
        return Bytes(bytes)

    # from here on num is always a bignum (Num), whose bytes are 7 bits + sign then 8 bit digits;
    # Int.bytes is a different (32 bit) format
    bytes = num.bytes
    return Bytes(0b1110_0110, encodeInt(bytes.size), bytes)

encodeString = s ->
    assert isString s
    if s.byteSize < 32: return Bytes(0b0000_0000 | s.byteSize, s)
    return Bytes(0b1110_0000, encodeInt(s.byteSize), s)

# the elements of lists and maps are references already
encodeList = l ->
    if l.size < 32: return Bytes(0b0010_0000 | l.size, l)
    Bytes(0b1110_0001, encodeInt(l.size), l)

encodeMap = m ->
    size = m.size >> 1
    assert size * 2 == m.size
    if size < 32: return Bytes(0b0110_0000 | size, m)
    Bytes(0b1110_0011, encodeInt(size), m)

# the instructions, see src/code.rs; an operand that is a number is written by encodeInt
OP_END      = 0
OP_WORDS    = ["true"=0b1100_0000 + 0, "false"=0b1100_0000 + 1, "null"=0b1100_0000 + 2, "undefined"=0b1100_0000 + 3]
OP_INT      = 0b1100_0000 + 4
OP_DATA     = 0b1100_0000 + 6  # a literal of the module
OP_GLOBAL   = 0b1100_0000 + 7  # a name of the linked list
OP_ENVARG   = 0b1100_0000 + 8
OP_ENV      = 0b1100_0000 + 9
OP_ARG      = 0b1100_0000 + 10
OP_LOCAL    = 0b1100_0000 + 11
OP_ARGS     = 0b1100_0000 + 12
OP_ENVARGS  = 0b1100_0000 + 13
OP_THIS     = 0b1100_0000 + 14
OP_ENVTHIS  = 0b1100_0000 + 15
OP_BIND     = 0b1100_0000 + 16 # a function, bytecode among the literals, as a closure
OP_STORE    = 0b1100_0000 + 17
OP_RSTORE   = 0b1100_0000 + 18
OP_INVOKE   = 0b1100_0000 + 19
OP_CERR     = 0b1100_0000 + 20
OP_VGET     = 0b1100_0000 + 21
OP_VSTORE   = 0b1100_0000 + 22
OP_VRSTORE  = 0b1100_0000 + 23
OP_EVGET    = 0b1100_0000 + 24
OP_EVSTORE  = 0b1100_0000 + 25
OP_EVRSTORE = 0b1100_0000 + 26
OP_STMT     = 0b1100_0000 + 27
OP_VENV     = 0b1100_0000 + 28
OP_EVENV    = 0b1100_0000 + 29
OP_MCALL    = 0b1110_0000 + 0  # calls: with names 0b1_0000 more
OP_MCALLS   = 0b1110_0000 + 8
OP_FCALL    = 0b1110_0000 + 1
OP_CCALL    = 0b1110_0000 + 3

# `c += 1 if done` is `(c += 1) if done`: the parser puts a postfix if (or unless) on the value,
# `c += (1 if done)`, which adds null when not done, and null takes no operator; if the value of an
# op-assign is such an if, this gives the op-assign with the value inside the if, else null
conditionalOpAssign = term, value, with ->
    if not (value?type == "call" and value.target?type == "ref" and value.target.name == "if"): return null
    if value?block or value.args.size != 2 or value.args[2]?n: return null
    inner = Object.set(term, with(value.args[2].v))
    {type="call",target=value.target,args=[value.args[1], {v=inner}],pos=value.pos}

opname = op ->
    { op == "or"  }: op
    { op == "and" }: op
    { op == "xor" }: op
    { op == "not" }: op
    { op == "isa" }: op

    { op == "==" }: return "eq"
    { op == "!=" }: return "neq"

    { op == ">" }: return "gt"
    { op == ">=" }: return "gte"
    { op == "<" }: return "lt"
    { op == "<=" }: return "lte"

    { op == "~" }: return "bnot"
    { op == "&" }: return "band"
    { op == "|" }: return "bor"
    { op == "^" }: return "bxor"
    { op == "<<" }: return "lsh"
    { op == ">>" }: return "rsh"
    { op == ">>>" }: return "rrsh"

    { op == "+" }: return "add"
    { op == "-" }: return "sub"
    { op == "*" }: return "mul"
    { op == "/" }: return "div"
    { op == "//"}: return "idiv"
    { op == "/."}: return "fdiv"
    { op == "%" }: return "mod"
    { op == "**" }: return "pow"

compile = (text, ast(=null) ->
    globals = Map.mutable
    functions = List.mutable
    ids = List.mutable                # what is known of each name, by its id
    used = args.get("used", null)     # a MutableSet that gets the names of the link frame the code reads
    linked = Set.mutable              # the ids of the names of the link frame
    place = args.get("place", null)   # a MutableList that gets the parts of an error that names a line: before, line, after

    var closefn
    ScopeClass = {
        # TODO addOpen vs add, when function is named is clumsy, either collapse at assign, or do this
        addOpen = function, name, pos ->
            _, fn = functions.add({name=name or "",open=function,scope=this})
            if name:
                # check name, and if var, assign that
                ref = this.ref(name, peek=true)
                type = ids[ref?id]
                if type?type == "var" or type?stype == "var": return fn

                # otherwise create the name now
                type = "local"
                _, id = ids.add({{name,type},at=List.mutable(pos)})
                _, at = this.locals.add(name)
                this.names[name] = {arg=false,{at,id,fn,type}}
            return fn
        addOpenClass = class, name ->
            if this.open[name]: this.open[name].close
            this.open[name] = class
        add = name, pos, type ->
            type = type or "local"
            ref = this.names[name]
            if ref?fn and ref.at == this.lastOwn: return ref.at, ref.id
            _, id = ids.add({{name,type},at=List.mutable(pos)})
            _, at = this.locals.add(name)
            this.names[name] = {arg=false,{at,id,type}}
            return at, id
        # where the last local is that is not from the link frame
        lastOwn = ->
            var $at = this.locals.size
            while this.imports and this.imports.has($at): $at -= 1
            $at
        # a name of the link frame: it gets a local here when it is used, a repl may have thousands
        linkedName = name ->
            from, type, value = _frame_find(this.frame, name)
            if not from: return null
            _, at = this.locals.add(name)
            this.imports[at] = from
            type = type or "local"
            _, id = ids.add({{name,type},at=List.mutable(null)})
            linked.add(id)
            # a class from before: its members, for the classes that extend it
            if isUserClass(value): ids[id] = Object.set(ids[id], "members", _class_members(value).toMap)
            this.names[name] = {arg=false,{at,id,type}}
            this.names[name]
        close = ->
            this.names.each(name, ref ->
                if functions[ref?fn]?open: closefn(ref.fn)
            )
            this.open.each(name, open -> open.close)
        localvars = ->
            this.locals.map(name -> this.names[name]?type == "var")
        addarg = name, pos, field ->
            _, id = ids.add({{name},at=List.mutable(pos)})
            _, at = this.args.add(name)
            this.names[name] = {arg=true,field=field or false,{at,id}}
            return id
        # return and goto leave the nearest function or ( ) scope, passing through blocks
        greturn = level, pos ->
            if this.block and not this.returns: return this.parent.greturn(level + 1, pos)
            {type="return",scope=level, pos=pos}
        ggoto = level, pos ->
            if this.block and not this.returns: return this.parent.ggoto(level + 1, pos)
            {type="goto",scope=level, pos=pos}
        gbreak = level, pos, ls ->
            if this.block: return this.parent.gbreak(level + 1, pos, ls.add(level))
            if this.parent: return this.parent.gbreak(level + 1, pos, ls)
            {type="break",scope=ls, pos=pos}
        gcontinue = level, pos, ls ->
            if this.block: return this.parent.gcontinue(level + 1, pos, ls.add(level))
            if this.parent: return this.parent.gcontinue(level + 1, pos, ls)
            {type="continue",scope=ls, pos=pos}
        ref = name, level(=null), pos(=null) ->
            if name == "return": return this.greturn(0, pos)
            if name == "goto": return this.ggoto(0, pos)
            if name == "break": return this.gbreak(0, pos, [])
            if name == "continue": return this.gcontinue(0, pos, [])
            # a constructor argument that is a field is that field in functions and blocks inside it
            own = this.names[name]
            found = { own or not this.frame }: own
                    {                       }: this.linkedName(name)
            ref = { found?field and level }: null
                  {                       }: found
            if used and ref and not args["peek"] and linked.has(ref.id): used.add(name)
            if ref?fn and not args["peek"]:
                if functions[ref.fn].open: closefn(ref.fn)
            if ref and this.open[name] and not args["peek"]:
                this.open.del(name).close
            if ref:
                if ref.arg:
                    if not level: return {type="arg",at=ref.at,id=ref.id}
                    return {type="envarg",up=level,at=ref.at,id=ref.id}
                if not level: return {type="local",at=ref.at,id=ref.id,stype=ref.type}
                return {type="env",up=level,at=ref.at,id=ref.id,stype=ref.type}
            if name == "args" and not this.block:
                if not level: return {type="args"}
                return {type="envargs",up=level}
            if name == "this" and not this.block:
                if not level: return {type="this"}
                return {type="envthis",up=level}
            if this.parent:
                if not level: return this.parent.ref(name, 1, pos)
                return this.parent.ref(name, level + 1, pos)
            globals[name] = true
            return {type="global",{name,pos}}
    }
    # cache the position to line information for a little bit
    # (in bytes, as the parser counts pos and the VM reads them)
    lines = (
        bytes = text.toBytes
        var $at = 0
        lines = List.mutable
        loop:
            $at = bytes.find('\n', $at + 1)
            if not $at:
                lines.add(bytes.size)
                break
            if $at: lines.add($at)
        lines.toList
    )

    # pos is an offset, from 0: the first of a line is the size of what is above it, as lines has it
    lineFromPos = pos ->
        var $min = 1
        var $max = lines.size
        while $min < $max:
            mid = ($min + $max) // 2
            { lines[mid] <= pos }: $min = mid + 1
            {                   }: $max = mid
        return $min, pos - $min

    # throw an error that names the line pos is on, between before and after
    failAt = pos, before, after ->
        line, _ = lineFromPos(pos)
        if place: place.addAll([before, line, after])
        throw "$before$line$after"

    # block: args and this are those of the parent; returns: return ends this scope (a function,
    # or a ( ) scope, which is a block otherwise)
    # frame: the frame the main code continues from; imports: the locals that are names of it -> their index there
    Scope = parent, block(=null), returns(=null), ctor, frame(=null) -> {
        class = ScopeClass
        {parent, block, returns, frame}
        imports = frame and Map.mutable()
        parentVisible = parent?locals.size or 0
        block = block or false
        returns = returns or false
        ctor = ctor or false
        names = Map.mutable
        open = Map.mutable
        locals = List.mutable
        args = List.mutable
    }

    # The members of a class, between its methods (and its constructor) and the scope the class is
    # in: a name the class declares (a field, method or inner class) is a send to the object, `x`
    # is `this.x`, late bound; members of the classes it extends (when the compiler can see those)
    # only when no scope around has the name (Newspeak's comb rule: what a name means does not
    # change when a base class adds a member). It is no frame of its own, so it is no level.
    ClassScopeClass = {
        ref = name, level, pos ->
            member = this.members.get(name)
            if member: return this.memberRef(name, member, level)
            r = this.parent.ref(name, level, pos)
            inherited = this.inherited.get(name)
            if inherited and (r.type == "global" or r?inherited):
                return Object.set(this.memberRef(name, inherited, level), "inherited", true)
            r
        memberRef = name, member, level ->
            up = (level or 0) - 1
            target = { up <= 0 }: {type="this"}
                     {         }: {type="envthis",up=up}
            {type="member",{name,target,member},var=member == "var"}
        greturn = level, pos -> this.parent.greturn(level, pos)
        ggoto = level, pos -> this.parent.ggoto(level, pos)
        gbreak = level, pos, ls -> this.parent.gbreak(level, pos, ls)
        gcontinue = level, pos, ls -> this.parent.gcontinue(level, pos, ls)
    }
    ClassScope = parent, members, inherited -> {
        class = ClassScopeClass
        {parent, members, inherited}
        locals = []
        block = false
        returns = false
        ctor = false
    }

    # whether name is a var, or a var field, where scope is
    isVarName = scope, name ->
        ref = scope.ref(name, peek=true)
        if ref?type == "member": return ref.var
        type = ids[ref?id]
        type?type == "var" or type?stype == "var"

    setfield = scope, name, value, pos ->
        target = lex(scope, {type="ref",name="this",pos=pos})
        {type="call",target={type="global",pos=pos,name="_setfield"},args=[target,{type="data",data=name},value],pos=pos}

    # a member as a call on its object: `x` is `this.x`, `f(1)` is `this.f(1)`
    # the target of `x[k] = v` and `x[k] op= v` as `_settable(x)`: an error when x cannot change
    settable = target, pos ->
        {type="call",target={type="global",name="_settable",pos=pos},args=[target],pos=pos}

    memberCall = ref, args, names, block, pos ->
        {type="method",target=ref.target,method=ref.name,args=args,names=names,block=block,pos=pos,member=ref.member}

    # `a < b < c` is `a < b and b < c`, with b evaluated once: (.chain1 = a; .chain2 = b; .chain1 < .chain2
    # and .chain2 < c). They are evaluated from left to right, and c only when a < b. A value that
    # cannot change in between, a literal or a name that is no var, needs no hidden local; without any
    # it is just the `and`. wrap: what to make of that `and` (see assertCheck)
    isFixed = scope, term ->
        { term?type == "ref"    }:
            ref = scope.ref(term.name, peek=true)
            [|"arg", "envarg", "local", "env"|].has(ref.type) and not isVarName(scope, term.name)
        { term?type == "string" }: true
        {                       }: not isObject(term)
    var $chained = 0
    chained = scope, term, wrap ->
        links = term.links.add({op=term.op,r=term.rhs,pos=term.pos})
        ops = links.map(l -> l.op)
        inOrder = ops.all(op -> op == "<" or op == "<=" or op == "==") or ops.all(op -> op == ">" or op == ">=" or op == "==")
        if not inOrder:
            failAt(term.pos, "cannot chain `$(ops.join("` and `"))` on line ", ": a chain goes one way, `a < b <= c`, without `!=`; join others with 'and'")
        if ([term.lhs] + links.map(l -> l.r)).any(v -> v == "true" or v == "false"):
            failAt(term.pos, "a chain of comparisons on line ", " has true or false in it: `a == b == true` is `a == b and b == true`; use ( ) for `(a == b) == true`")
        inits = List.mutable
        hide = value ->
            if isFixed(scope, value): return value
            $chained += 1 # each its own name: the rest of a chain is in a scope inside this one
            hidden = ".chain$($chained)"
            inits.add({type="assign",to={type="local",name=hidden,pos=term.pos},{value}})
            {type="ref",name=hidden,pos=term.pos,of=value}
        compared = lhs, link, rhs -> {type="op",op=link.op,{lhs,rhs},pos=link.pos}
        # only the first two are always evaluated, the next one in the `and` when it gets there
        first = links[1]
        middle = first.r
        lhs = { isFixed(scope, middle) }: term.lhs
              {                        }: hide(term.lhs)
        mid = hide(middle)
        more = { links.size == 2 }: compared(mid, links[2], links[2].r)
               {                 }: {type="chain",lhs=mid,links=links[2:-2],op=term.op,rhs=term.rhs,pos=term.pos}
        both = wrap({type="op",op="and",lhs=compared(lhs, first, mid),rhs=more,pos=term.pos})
        if inits.isEmpty: return both
        {type="scope",body=inits.toList.add(both),pos=term.pos,synthetic=true}

    # `assert condition, message...` as `_assert(code, check, "message ...")`: it throws unless check is
    # null, and evaluates the message only then. Null for what the native assert reports itself.
    # The check keeps both sides of a comparison, so a failing assert shows them, each evaluated once.
    COMPARISONS = [|"==", "!=", "<", "<=", ">", ">="|]
    assertCall = scope, term ->
        # `assert a = 3` reads as a named argument, that nothing would check
        (term?args or []).each: a ->
            if a?n and a.n != "string" and a.n != "condition":
                failAt(term.pos, "did you mean `==` in the assert on line ", "? `$(a.n) = ...` does not compare")
        given = (term?args or []).filter(a -> not a?n)
        code = (term?args or []).find(a -> a?n == "string")
        if term?block or given.isEmpty or not code: return null
        wrong = what ->
            failAt(term.pos, "assert on line ", " $what")
        first = given[1].v
        messages = given[2:].map(a -> a.v)
        if messages.size > 0 and (first?type == "string" or first?type == "stringlist"):
            wrong("starts with a text, which is always true: the condition goes first, then the message")
        messages.each: m ->
            if m == "true" or m == "false" or m?type == "not" or m?type == "chain" or (m?type == "op" and (COMPARISONS.has(m.op) or [|"and", "or", "xor", "isa"|].has(m.op))):
                wrong("checks only its first argument, the others are its message: join conditions with 'and'")
        global = name -> {type="global",name=name,pos=term.pos}
        call = name, args -> {type="call",target=global(name),args=args,pos=term.pos}
        _, codearg = (term?args or []).find(a -> a?n == "string")
        check = [codearg.v, assertCheck(scope, first, false, true)]
        if messages.isEmpty: return call("_assert", check)
        # joined with spaces, as print does
        parts = List.mutable
        messages.each: m ->
            if not parts.isEmpty: parts.add({type="string",data=" "})
            parts.add(lex(scope, m))
        call("_assert", check.add(call("_String_text", parts.toList)))

    # what a condition comes to: null when it holds (or, with negate, when it does not); only tells
    # that it is all of the condition
    assertCheck = scope, term, negate, only ->
        call = name, args -> {type="call",target={type="global",name=name,pos=term?pos},args=args,pos=term?pos}
        flag = { negate }: "true"
               {        }: "false"
        { term?type == "not" }: assertCheck(scope, term.rhs, not negate, only)
        { term?type == "op" and COMPARISONS.has(term.op) }:
            call("_check", [{type="string",data=term.op}, lex(scope, term.lhs), lex(scope, term.rhs), flag])
        { term?type == "chain" }:
            # the comparison that fails shows, by the code of its values
            lex(scope, chained(scope, term, (both -> {type="check",term=both,{negate,only}})))
        { term?type == "op" and term.op == "isa" }:
            call("_check_isa", [lex(scope, term.lhs), lex(scope, term.rhs), assertCode(term.rhs), flag, {type="global",name="isa",pos=term.pos}])
        { term?type == "op" and (term.op == "and" or term.op == "or") }:
            # not (a and b) is (not a) or (not b)
            name = { (term.op == "and") != negate }: "_check_and"
                   {                             }: "_check_or"
            call(name, [assertCheck(scope, term.lhs, negate, false), assertCheck(scope, term.rhs, negate, false)])
        { }:
            isOnly = { only }: "true"
                     {      }: "false"
            call("_check_value", [lex(scope, term), assertCode(term), flag, isOnly])

    assertCode = term ->
        name = assertName(term)
        { name }: {type="string",data=name}
        {      }: "null"

    # the code of a name or a call on one, `xs.isEmpty` or `xs.has(...)`; null for others
    assertName = term ->
        dots = { (term?args or []).isEmpty and not term?block }: ""
               {                                              }: "(...)"
        { term?of               }: assertName(term.of) # what a chain keeps in a hidden local
        { term?type == "ref"    }: term.name
        { term?type == "call"   }: (name = assertName(term.target); if name: "$name$dots")
        { term?type == "method" }: (name = assertName(term.target); if name: "$name.$(term.method)$dots")

    # the members of the classes the compiler has seen, by the id of the name they are bound to
    var lastClassMembers = null

    closefn = n ->
        ref = functions[n]
        functions[n] = {name=ref.name,open=false}
        fn = lextop(ref.scope, ref.open)
        functions[n] = {name=ref.name,open=false,function=fn}

    # `local x` and `var x` arguments are only for classes
    plainArg = arg ->
        if arg?type == "localarg" or arg?type == "varfield":
            kind = { arg.type == "localarg" }: "local"
                   {                        }: "var"
            failAt(arg.pos, "'$kind $(arg.name)' on line ", ": only a class has '$kind' arguments")
        if arg?type == "collect": failAt(arg.pos, "did you mean `..$(arg.name)` on line ", "? The rest of the arguments is written with `..`")
        # a pattern and a `..rest` get names no other can have
        if arg?type == "patternarg": return Object.set(arg, {name=patternText(arg.pattern)})
        if arg?type == "rest": return Object.set(arg, {name="..$(arg.name)", rest=arg.name})
        arg

    # the parameters of a function: its argspec, and the statements that start its body (see argdefaults)
    parameters = scope, term ->
        fargs = (term?as or []).map(arg -> plainArg(arg))
        lastRest(fargs)
        fargs.each: arg -> scope.addarg(arg.name, arg.pos)
        return fargs.map(arg -> argspec(arg)), argdefaults(scope, fargs)
    lastRest = fargs ->
        fargs.each: arg, n ->
            if arg?rest and n < fargs.size: failAt(arg.pos, "`$(arg.name)` on line ", " has to be the last parameter")

    # ---- patterns, and `..` ----
    # `[a, {{x}}, ..rest] = v`, `a, b = 1, 2`, and patterns as parameters: one call gives the values for
    # all names in them, in order (_unpack and _values in src/natives/spread.rs), then these are stored
    # as those of `a, b = f()` are

    isPattern = t -> [|"listpattern", "objectpattern", "mappattern"|].has(t.type)

    # the names (and fields and elements) in a pattern, in order, as what they are assigned to
    patternLeaves = t ->
        { t.type == "listpattern"         }: t.items.map(e -> patternLeaves(e)).flatten
        { t.type == "mappattern"          }: t.map.map(e -> patternLeaves(e.v)).flatten
        { t.type == "optional"            }: patternLeaves(t.part)
        { t.type == "objectpattern"       }: t.fields.map(e -> (if e?names: return patternLeaves({type="listpattern",items=e.names})
                                                                patternLeaves(e.v))).flatten
        { t.type == "rest" and not t?name }: []
        { t.type == "rest"                }: [Object.set(t, "type", "local")]
        {                                 }: [t]

    # what _unpack gives values for, in order: the leaves, but a part with a default as it is, that
    # gets one value, undefined when it is missing (see lexers["multiassign"])
    patternSlots = t ->
        { t.type == "listpattern"         }: t.items.map(e -> patternSlots(e)).flatten
        { t.type == "mappattern"          }: t.map.map(e -> patternSlots(e.v)).flatten
        { t.type == "objectpattern"       }: t.fields.map(e -> (if e?names: return e.names
                                                                patternSlots(e.v))).flatten
        { t.type == "optional"            }: [t]
        {                                 }: patternLeaves(t)

    # a default is for a name or a pattern, in a list for the last ones
    checkOptional = items ->
        items.each: e, n ->
            if e.type != "optional": continue
            if e.part.type == "field" or e.part.type == "element":
                failAt(e.pos, "`$(patternText(e.part))` on line ", " cannot have a default, only a name or a pattern can")
            # (only a `..rest` at the end)
            if items.any(x, m -> m > n and x.type != "optional" and (x.type != "rest" or m < items.size)): failAt(e.pos, "`$(patternText(e))` on line ", " has a default, so what comes after it needs one too")
            if items[:n].any(x -> x.type == "rest"):
                failAt(e.pos, "`$(patternText(e))` on line ", " has a default, that cannot come after `..`")

    # a pattern as data for _unpack
    patternData = t ->
        { t.type == "optional"      }: true
        { t.type == "listpattern"   }: listData("[", t.items)
        { t.type == "mappattern"    }: keyedData("=", t.map)
        { t.type == "objectpattern" }: keyedData("{", t.fields)
        { t.type == "rest"          }: (if t?name: return null
                                        false)
        {                           }: null
    listData = kind, items ->
        rests = items.filter(e -> e.type == "rest")
        if rests.size > 1: failAt(rests[2].pos, "a second `..` on line ", ": only one part can take the rest")
        checkOptional(items)
        out = [kind, items.find(e -> e.type == "rest") or 0].mutable
        items.each: e -> out.add(patternData(e))
        out.toList
    keyedData = kind, entries ->
        out = [kind].mutable
        entries.each: e ->
            { e?names }: e.names.each: n -> out.add(patternLeaves(n)[1].name, patternData(n))
            {         }: out.add(e.n, patternData(e.v))
        out.toList

    patternText = t ->
        entry = e ->
            if e?names: return "{" + e.names.map(n -> patternText(n)).join(", ") + "}"
            key = { isString(e.n) }: e.n
                  {               }: repr(e.n)
            "$key=" + patternText(e.v)
        { t.type == "optional"      }:
            isConst, value = constOf(t.d)
            patternText(t.part) + "(=" + bool(isConst, repr(value), "...") + ")"
        { t.type == "listpattern"   }: "[" + t.items.map(e -> patternText(e)).join(", ") + "]"
        { t.type == "mappattern"    }: "[" + t.map.map(entry).join(", ") + "]"
        { t.type == "objectpattern" }: "{" + t.fields.map(entry).join(", ") + "}"
        { t.type == "rest"          }: ".." + (t?name or "")
        { t.type == "element"       }: t.target.name + "[...]"
        { t.type == "field"         }: t.target.name + "." + t.name
        {                           }: t.name

    global = name, args, pos -> {type="call",target={type="global",{name,pos}},{args,pos}}

    # the values for the leaves of the targets of `a, [b, c], ..d = value`
    multiValues = scope, multi, value, pos ->
        several = value?type == "values"
        fixed = multi.count(t -> t.type != "rest")
        needed = multi.count(t -> t.type != "rest" and t.type != "optional")
        checkOptional(multi)
        if several and not value.items.any(e -> e?type == "spread"):
            n = value.items.size
            if n < needed or (n > fixed and fixed == multi.size):
                failAt(value.pos, "$fixed $(bool(fixed == 1, "name", "names")) but $n $(bool(n == 1, "value", "values")) on line ", bool(n > fixed, ": take the others with `..rest`", ""))
        if not several and multi.size > 1 and (value?type == "list" or value?type == "set"):
            failAt(pos, "did you mean `= ..[` on line ", "? A list is one value, `..` in front of it gives its elements")
        # `a, b = 1, 2` and `a, b = f()`
        if not multi.any(t -> t.type == "rest" or isPattern(t)):
            if not several: return lex(scope, value)
            return spreadable(scope, {type="global",name="_values",{pos}}, value.items, pos)
        if multi.size == 1 and not several and isPattern(multi[1]):
            return global("_unpack", [{type="data",data=patternData(multi[1])}, {type="data",data=patternText(multi[1])}, lex(scope, value)], pos)
        values = { several }: spreadable(scope, {type="global",name="__list",{pos}}, value.items, pos)
                 {         }: global("_values_of", [lex(scope, value)], pos)
        text = multi.map(t -> patternText(t)).join(", ")
        global("_unpack", [{type="data",data=listData(",", multi)}, {type="data",data=text}, values], pos)

    # a call with some arguments to spread, those spread tells: _call_spread or _send_spread gets them
    # with what each is, null, a name or true for one to spread. call is the call as it is without any
    withSpread = call, spread ->
        if not spread.any: return call
        spec = call.args.map: _, n ->
            { spread[n] }: true
            {           }: (call?names or []).get(n, null)
        block = { call?block }: [call.block]
                {            }: []
        spec = {type="data",data=spec + block.map(_ -> "block")}
        if call.type == "call": return global("_call_spread", [call.target, spec] + call.args + block, call.pos)
        safe = bool(call.type == "safemethod", "true", "false")
        global("_send_spread", [call.target, {type="data",data=call.method}, safe, spec] + call.args + block, call.pos)
    isSpread = arg -> isDefined(arg?spread) and arg?spread != null

    # a call of target with the elements of a list, set or `a, b = ...`, that can be a `..xs`
    spreadable = scope, target, items, pos ->
        args = items.map: e ->
            { e?type == "spread" }: lex(scope, e.v)
            {                    }: lex(scope, e)
        withSpread({type="call",{target,args,pos}}, items.map(e -> e?type == "spread"))

    # a default value `x(=v)`: a literal is the value itself, in the argspec; any other expression is
    # evaluated in the function when the argument is missing (or undefined), see argdefaults
    hasDefault = arg -> isDefined(arg?d) and arg?d != null
    constOf = d ->
        { d == "null"        }: return true, null
        { d == "true"        }: return true, true
        { d == "false"       }: return true, false
        { d == "undefined"   }: return true, undefined
        { isNumber(d)        }: return true, d
        { d?type == "string" }: return true, d.data
        {                    }: return false, undefined

    argspec = arg ->
        # (without a value it is never read, see argdefault)
        if arg?rest: return [arg.name, null, false, true]
        if not hasDefault(arg):
            if arg?type == "lazy": return [arg.name, null, true]
            return [arg.name]
        isConst, value = constOf(arg.d)
        lazy = arg?type == "lazy"
        if lazy and not isConst:
            failAt(arg.pos, "the default of lazy argument '$(arg.name)' on line ", " must be a literal")
        # undefined has no literal in code: the 4th element says a missing argument is undefined
        if not isConst or isUndefined(value): return [arg.name, null, lazy, true]
        if lazy: return [arg.name, value, true]
        [arg.name, value]

    # the value of ref, or that of d when it is undefined
    orDefault = ref, d, pos ->
        missing = {type="call",target={type="ref",name="isUndefined",pos=pos},args=[{v=ref}],pos=pos}
        {type="guards",pos=pos,guards=[{cond=missing,body=[d],pos=pos}, {body=[ref],pos=pos}]}

    # the defaults that are expressions: `x = (if isUndefined(x): default else: x)` as a new local
    # that hides the argument, so `y(=x * 2)` sees the arguments before it; isField tells which
    # arguments of a constructor are fields, the local then is that field in functions inside it
    argdefaults = scope, fargs -> fargs.map(arg -> argdefault(scope, arg) or []).flatten
    # also what a pattern takes apart, and `rest` of `..rest`
    argdefault = scope, arg, isField ->
        if arg?type == "patternarg":
            ref = {type="ref",name=arg.name,pos=arg.pos}
            value = { hasDefault(arg) }: orDefault(ref, arg.d, arg.pos)
                    {                 }: ref
            patternLeaves(arg.pattern).each: t ->
                if t.type == "field" or t.type == "element":
                    failAt(arg.pos, "a parameter cannot set `$(patternText(t))` on line ", ": a pattern here has names only")
            return [lex(scope, {type="multiassign",multi=[arg.pattern],value=value,pos=arg.pos})]
        if arg?rest:
            local, id = scope.add(arg.rest, arg.pos)
            if isField and isField(arg): scope.names[arg.rest] = Object.set(scope.names[arg.rest], "field", true)
            return [{type="assign",to={type="local",name=arg.rest,pos=arg.pos,at=local,{id}},value=global("_args_rest", [{type="args"}], arg.pos)}]
        if not hasDefault(arg) or arg?type == "lazy": return []
        isConst, _ = constOf(arg.d)
        if isConst: return []
        pos = arg.pos
        # the argument in a hidden local first: in the blocks of the guards a field argument would
        # be the field, which is not set yet
        given = lex(scope, {type="ref",name=arg.name,pos=pos})
        hidden, hid = scope.add(".$(arg.name)", pos)
        ref = {type="ref",name=".$(arg.name)",pos=pos}
        value = lex(scope, orDefault(ref, arg.d, pos))
        local, id = scope.add(arg.name, pos)
        if isField and isField(arg): scope.names[arg.name] = Object.set(scope.names[arg.name], "field", true)
        [{type="assign",to={type="local",name=".$(arg.name)",pos=pos,at=hidden,id=hid},value=given}
         {type="assign",to={type="local",name=arg.name,pos=pos,at=local,id=id},value=value}]

    # [first, last] of the statements in a body of size terms that came from the source, after the
    # skip the compiler put first (default arguments); null for a body the compiler made itself
    sourceStatements = term, skip, size ->
        { term?synthetic }: null
        {                }: [skip + 1, size]

    # `(x = 3)`: a ( ) with nothing but an assignment. Setting a var or a field gives its value,
    # `while (line = next()):`; a new name would be gone after the `)`, so it is likely a `==`
    checkBinding = scope, term ->
        if term.body.size != 1: return null
        stm = term.body[1]
        # `(name = x -> ...)` and a class get their name this way, and nobody compares with one
        if stm?value?type == "class" or stm?value?type == "function": return null
        targets = { stm?type == "assign"      }: [stm.to]
                  { stm?type == "multiassign" }: stm.multi.map(t -> patternLeaves(t)).flatten
                  {                           }: return null
        isNew = to ->
            { to.type == "local" }: not isVarName(scope, to.name)
            {                    }: to.type != "field" and to.type != "element"
        if targets.isEmpty or not targets.all(isNew): return null
        to = targets[1]
        failAt(to.pos, "did you mean `==` on line ", "? An assignment in ( ) can only set a var, '$(to.name)' is a new name")

    lextop = scope, term, linkframe ->
        frame = { isFrame(linkframe) }: linkframe
                {                    }: null
        scope = Scope(scope, term.type != "function", term.type == "scope", false, frame)
        { term.type == "function" }:
            args, defaults = parameters(scope, term)
            body = defaults + term.body.map(stm -> lex(scope, stm))
            scope.close
            stmts = sourceStatements(term, defaults.size, body.size)
            {type="function",{scope,args,body,stmts},locals=scope.locals.toList,pos=term.pos}
        { term.type == "block" }:
            args, defaults = parameters(scope, term)
            body = defaults + term.body.map(stm -> lex(scope, stm))
            scope.close
            stmts = sourceStatements(term, defaults.size, body.size)
            {type="block",{scope,args,body,stmts},locals=scope.locals.toList,pos=term.pos}
        { term.type == "scope" }:
            checkBinding(scope, term)
            args, defaults = parameters(scope, term)
            body = defaults + term.body.map(stm -> lex(scope, stm))
            scope.close
            stmts = sourceStatements(term, defaults.size, body.size)
            {type="scope",{scope,args,body,stmts},locals=scope.locals.toList,pos=term.pos}

    # what lex does with a term, by the type of the term: a function(scope, term, name, pos)
    lexers = Map.mutable
    lex = scope, term, name(=null), pos(=null) ->
        if term == null: return "null"
        type = term?type
        if not type: return term
        fn = lexers[type]
        if fn: return fn(scope, term, name, pos)
        print "ERROR"
        print repr(term)
        throw "unknown term $(type)"

    lexers["string"] = scope, term, name, pos -> term
    lexers["stringlist"] = scope, term, name, pos ->
        data = term.data.map(s ->
            { isString(s) }: {type="string",data=s}
            { s?type == "ref" and [|"true", "false", "null", "undefined"|].has(s.name) }:
                failAt(s.pos, "'\$$(s.name)' in a string on line ", ": $(s.name) is no variable; write $(s.name), or \$(...) for an expression")
            {             }: lex(scope, s)
        )
        {type="call",target={type="global",name="_String_text", pos=term?pos},args=data, pos=term?pos}
    lexers["scope"] = scope, term, name, pos ->
        function = lextop(scope, term)
        _, fn = functions.add({name="",open=false,function=function})
        {type="call",target={type="function",function=fn}}
    lexers["function"] = scope, term, name, pos ->
        function = scope.addOpen(term, name, pos)
        if not name: closefn(function)
        {type="function",{function}}
    lexers["block"] = lexers["function"]
    lexers["class"] = scope, term, name, pos ->
        outerscope = scope
        body = term?body or []
        fargs = (term?as or []).map: arg ->
            { arg.type == "localarg" or arg.type == "varfield" }: arg
            { arg.type == "patternarg"                         }:
                failAt(arg.pos, "a class cannot take `$(patternText(arg.pattern))` on line ", " apart in its arguments; give the argument a name, and do it in the body")
            {                                                  }: plainArg(arg)
        lastRest(fargs)

        # what the class declares, all at its top: its arguments are fields, unless `local x`
        # (`var x` is a var field); `name = <function>` is a method, `name = <class>` an inner
        # class, `x = v` a field and `var x = v` a var field; `local x = v` is a local of the
        # constructor; everything else is code of the constructor
        fields = List.mutable        # its own fields, in the order declared
        members = Map.mutable     # name -> "field", "var", "method" or "class"
        varpos = Map.mutable      # var field name -> pos
        hidden = List.mutable        # inner classes
        cname = name or "<Anon>"
        isMutable = term?mutable != null
        declare = member, kind, pos ->
            if members[member]:
                hint = { kind == "method" or kind == "class" }: ""
                       {                                       }: "; use 'local $member' for a local of the constructor"
                failAt(pos, "'$member' on line ", " is already declared in class $(cname)$(hint)")
            if kind != "method": fields.add(member)
            members[member] = kind
            if kind == "var": varpos[member] = pos
        isField = arg -> arg?type == "eager" or arg?type == "varfield" or arg?type == "rest"
        fargs.each: arg ->
            { arg.type == "rest"     }: declare(arg.rest, "field", arg.pos)
            { arg.type == "eager"    }: declare(arg.name, "field", arg.pos)
            { arg.type == "varfield" }: declare(arg.name, "var", arg.pos)
        isMethod = stm -> stm?type == "assign" and stm.to.type == "local" and stm?value?type == "function"
        isInner = stm -> stm?type == "assign" and stm.to.type == "local" and stm?value?type == "class"
        isCall = stm, name -> stm?type == "call" and stm.target?type == "ref" and stm.target.name == name
        declOf = to ->
            { to.type == "local"  }: declare(to.name, "field", to.pos)
            { to.type == "newvar" }: declare(to.name, "var", to.pos)
        body.each: stm ->
            { isMethod(stm) }: declare(stm.to.name, "method", stm.to.pos)
            { isInner(stm)  }: declare(stm.to.name, "class", stm.to.pos); hidden.add(stm.to.name)
            { stm?type == "assign"      }: declOf(stm.to)
            { stm?type == "multiassign" }: stm.multi.each: t -> patternLeaves(t).each: to -> declOf(to) if to.name != "_"
        if not isMutable:
            fields.each: f ->
                if members[f] == "var":
                    how = { name }: "declare it as 'mutable class $(cname)'"
                          {      }: "use 'mutable { ... }'"
                    failAt(varpos[f], "class $(cname) has var field '$f' on line ", "; $(how)")

        # members of the classes it extends, if the compiler knows them
        inherited = Map.mutable
        body.each: stm ->
            if not isCall(stm, "extend"): continue
            t = stm.args[1]?v
            base = { t?type == "call" }: t.target
                   {                  }: t
            if base?type != "ref": continue
            r = outerscope.ref(base.name, peek=true)
            bases = ids[r?id]?members
            if bases: bases.each: k, v -> if not inherited[k]: inherited[k] = v
        all = Map.mutable
        inherited.each: k, v -> all[k] = v
        members.each: k, v -> all[k] = v

        cscope = ClassScope(outerscope, members.toMap, inherited.toMap)
        scope = Scope(cscope, false, false, true)
        args = ([{name="class",pos=term.pos}] + fargs).map(arg, n ->
            scope.addarg(arg.name, arg.pos, isField(arg)); argspec(arg))

        methods = Map.mutable
        extends = List.mutable
        classfields = Map.mutable
        inner = List.mutable

        # each argument in order: its default when it is an expression, then its field
        argfieldinit = fargs.map(arg, n ->
            d = argdefault(scope, arg, isField)
            name = arg?rest or arg.name
            f = { isField(arg) }: setfield(scope, name, lex(scope, {type="ref", pos=arg.pos, {name}}), arg.pos)
            d + [f].filter
        ).flatten

        # a constructor that can return runs in a ( ) scope of its own, so it still ends sealing
        # the object and giving it
        hasReturn = node ->
            { isList(node)                                     }: node.any(n -> hasReturn(n))
            { not isObject(node)                               }: false
            { node?type == "function" or node?type == "class" }: false
            { node?type == "ref" and node?name == "return"     }: true
            {                                                  }: Object.values(node).any(n -> hasReturn(n))
        returns = hasReturn(body)
        bscope = { returns }: Scope(scope, true, true)
                 {         }: scope

        body = body.map(stm, n ->
            # split in methods, inner classes, class properties, extends, and what is left over is
            # the constructor
            { isMethod(stm) }:
                _, fn = functions.add({name=stm.to.name, open=stm.value, scope=cscope})
                methods[stm.to.name] = fn
                continue
            { isInner(stm) }:
                value = lex(scope, stm.value, stm.to.name, stm.to.pos)
                inner.add(setfield(scope, stm.to.name, value, stm.to.pos))
                continue
            { isCall(stm, "static") or isCall(stm, "class") }:
                if stm.args.size != 1 or not stm.args[1]?n:
                    failAt(stm.pos, "'static' without a 'name = value' on line ", "")
                field = stm.args[1].n
                value = stm.args[1].v
                if value?type == "function":
                    _, fn = functions.add({name=field, open=value, scope=outerscope})
                    classfields[field] = {type="function", function=fn}
                    continue
                value = lex(outerscope, value)
                classfields[field] = value
                continue
            { isCall(stm, "extend") }:
                if stm.args.size != 1 or stm.args[1]?n:
                    failAt(stm.pos, "invalid extend specifier on line ", "")
                t = stm.args[1].v
                target = { t.type == "call" }: lex(outerscope, t.target)
                         { t.type == "ref"  }: lex(outerscope, t)
                         {                  }: failAt(stm.pos, "invalid extend specifier on line ", "")
                extends.add(target)
                cls = lex(bscope, {type="ref",pos=stm.pos,name="class"})
                ths = lex(bscope, {type="ref",pos=stm.pos,name="this"})
                names = ([null, null, null] + (t?args or [])).map: stm -> stm?n
                args = (t?args or []).map: stm -> lex(bscope, stm.v)
                spread = [false, false, false] + (t?args or []).map(arg -> isSpread(arg))
                return withSpread({type="call",target={type="global",pos=stm.pos,name="_extend"},args=[cls,ths,extends.size - 1] + args,pos=stm.pos,names=names}, spread)
            { stm?type == "assign" and (stm.to.type == "local" or stm.to.type == "newvar") }:
                # a field, or a var field
                return setfield(bscope, stm.to.name, lex(bscope, stm?value), stm.to.pos)
            { stm?type == "multiassign" }:
                return lex(bscope, Object.set(stm, {declare=true}))
            { }: null

            # otherwise just a constructor statement
            lex(bscope, stm)
        )
        # the constructor ends sealing the object, and returns it
        seal = {type="call",target={type="global",pos=term.pos,name="_seal"},args=[
            lex(scope, {type="ref",pos=term.pos,name="this"})
            lex(scope, {type="ref",pos=term.pos,name="class"})
        ],pos=term.pos}
        wrapped = { returns }: bscope.close
                               fn = {type="scope",scope=bscope,args=[],body=body,locals=bscope.locals.toList,pos=term.pos,stmts=[1, body.size]}
                               _, n = functions.add({name="",open=false,function=fn})
                               [{type="call",target={type="function",function=n}}]
                  {         }: body
        body = inner.toList + argfieldinit + wrapped + [seal]
        # the statements of the constructor, unless they run in a scope of their own (returns);
        # and the seal, so the value of the last one is what it left, not the object
        before = inner.size + argfieldinit.size
        stmts = { returns }: null
                {         }: [before + 1, before + wrapped.size + 1]
        constructor = {type="function",{scope,args,body,stmts},locals=scope.locals.toList,pos=term.pos}
        _, fn = functions.add({name="_constructor",open=false,function=constructor})
        constructor = {type="function",function=fn}

        outerscope.addOpenClass({
            methods = methods.toMap
            classfields = classfields.map(k, v -> v?function).filter
            # a method that names its own class (`add = d -> Point(x + d, y + d)`) closes the
            # class while that method is being closed: skip what is closed or closing already
            close = ->
                this.methods.each(k, v -> if functions[v]?open: closefn(v))
                this.classfields.each(v -> if functions[v]?open: closefn(v))
        }, name)

        mfill = methods.map(k, v -> [k, {type="function", function=v}])
        methods.each(k, v -> methods[k] = null)

        cfill = classfields.map(k, v -> [k, v])
        classfields.each(k, v -> classfields[k] = null)

        methods = {type="object", fill=mfill, map=methods.toMap}
        classfields = {type="object", fill=cfill, map=classfields.toMap}
        varfields = fields.filter(f -> members[f] == "var")
        data = names -> {type="list",data=names.map(n -> {type="data",data=n})}

        lastClassMembers = all.toMap
        #Test = _class("Test", mutable, _constructor, extends, fields, methods, classfields, varfields, hidden)
        {type="call",pos=term.pos,target={type="global",pos=term.pos,name="_class"},args=[
            {type="string",data=(name or "<Anon>")}
            bool(isMutable,"true","false")
            constructor
            {type="list",data=extends.toList}
            data(fields)
            methods
            classfields
            data(varfields)
            data(hidden)
        ]}
    lexers["assign"] = scope, term, name, pos ->
        { term.to.type == "local" and term.value?type == "class" and not isVarName(scope, term.to.name) }:
            # a class: its name is bound first, so its constructor can make more of it
            local, id = scope.add(term.to.name, term.to.pos)
            lastClassMembers = null
            value = lex(scope, term.value, term.to.name, term.to.pos)
            ids[id] = Object.set(ids[id], "members", lastClassMembers)
            to={type="local",name=term.to.name,pos=term.to.pos,at=local,{id}}
            {type="assign",{to,value}}
        { term.to.type == "local" }:
            lastClassMembers = null
            value = lex(scope, term.value, term.to.name, term.to.pos)
            members = { term.value?type == "class" }: lastClassMembers
            ref = scope.ref(term.to.name, peek=true)
            if ref?type == "member" and ref.var:
                # a var field of the object: `count = 0` is `this.count = 0`
                return {type="method",target=ref.target,method="_set",args=[{type="string",data=term.to.name},value],pos=term.to.pos}
            type = ids[ref?id]
            if type?type == "var" or type?stype == "var":
                return {type="vset",target=ref,{value},name=term.to.name,pos=term.to.pos}
            local, id = scope.add(term.to.name, term.to.pos)
            if members: ids[id] = Object.set(ids[id], "members", members)
            to={type="local",name=term.to.name,pos=term.to.pos,at=local,{id}}
            {type="assign",{to,value}}
        { term.to.type == "localdecl" }:
            # `local x = v`: always a new local, also where x is a member or a var
            lastClassMembers = null
            value = lex(scope, term?value, term.to.name, term.to.pos)
            members = { term.value?type == "class" }: lastClassMembers
            local, id = scope.add(term.to.name, term.to.pos)
            if members: ids[id] = Object.set(ids[id], "members", members)
            to={type="local",name=term.to.name,pos=term.to.pos,at=local,{id}}
            {type="assign",{to,value}}
        { term.to.type == "newvar" or term.to.type == "localvar" }:
            value = lex(scope, term?value)
            local, id = scope.add(term.to.name, term.to.pos, type="var")
            {type="vset",target=scope.ref(term.to.name),{value},name=term.to.name,pos=term.to.pos}
        { term.to.type == "field" }:
            value = lex(scope, term?value)
            target = lex(scope, term.to.target)
            name = {type="string",data=term.to.name}
            {type="method",target=target,method="_set",args=[name,value],pos=term.to?pos}
    lexers["multiassign"] = scope, term, name, pos ->
        # TODO perhaps function defined this way must stay open?
        value = multiValues(scope, term.multi, term.value, term.pos)
        # (declare: at the top of a class body, where names are fields)
        declared = to ->
            { not term?declare                          }: to
            { to.type == "local" and to.name == "_"     }: Object.set(to, "type", "localdecl")
            { to.type == "local" or to.type == "newvar" }: Object.set(to, "type", "declfield")
            {                                           }: to
        targets = term.multi.map(t -> patternSlots(t)).flatten.map(to -> declared(to))
        # the values are stored in locals, then those with a default get that, in order: a default sees
        # the names before it, so names are known from their turn on
        fills = List.mutable
        locals = targets.map(to ->
            { to.type == "optional" }:
                hidden = ".default$(to.pos)"
                at = scope.add(hidden, to.pos)
                value = orDefault({type="ref",name=hidden,pos=to.pos}, to.d, to.pos)
                part = declared(to.part)
                fill = { isPattern(part)          }: lex(scope, {type="multiassign",multi=[part],{value},pos=to.pos,declare=term?declare})
                       { part.type == "declfield" }: setfield(scope, part.name, lex(scope, value), part.pos)
                       {                          }: lex(scope, {type="assign",to=part,{value},pos=to.pos})
                fills.add(fill)
                return at
            { to.type == "local" }:
                ref = scope.ref(to.name, peek=true)
                if ref?type == "member" and ref.var:
                    return scope.add(".$(to.name)", to.pos) # anonymous local
                type = ids[ref?id]
                if type?type == "var" or type?stype == "var":
                    return ref
                scope.add(to.name, to.pos)
            { to.type == "localdecl" }: scope.add(to.name, to.pos)
            { to.type == "newvar" or to.type == "localvar" }:
                scope.add(to.name, to.pos, type="var")
                ref = scope.ref(to.name, peek=true)
                type = ids[ref?id]
                assert type?type == "var"
                return ref
            { to.type == "field" or to.type == "declfield" }:
                scope.add(".$(to.name)", to.pos) # anonymous local
            { to.type == "element" }: scope.add(".element", to.pos)
            {                     }:
                line, char = lineFromPos(to.pos)
                throw "assigning to '$(to.name)' is not yet supported"
        )
        var $fill = 0
        assigns = locals.map(l, n ->
            to = targets[n]
            if to.type == "optional":
                $fill += 1
                return fills[$fill]
            value = {type="local", at=locals[n]}
            if to.type == "element":
                target = settable(lex(scope, to.target), to.pos)
                return {type="method",method="set",{target},args=[lex(scope, to.key.v), value],pos=to.pos}
            name = {type="string",data=to.name}
            { to.type == "local"  }:
                if not isNumber(l): return null
                ref = scope.ref(to.name, peek=true)
                if ref?type != "member": return null
                {type="method",target=ref.target,method="_set",args=[name,value],pos=to?pos}
            { to.type == "newvar" or to.type == "localvar" or to.type == "localdecl" }: null
            { to.type == "declfield" }: setfield(scope, to.name, value, to.pos)
            { to.type == "field"  }:
                target = lex(scope, to.target)
                {type="method",target=target,method="_set",args=[name,value],pos=to?pos}
            {                     }: assert false # TODO this.x, this.y = ...
        )
        if fills.isEmpty: return {type="multiassign",{value,locals,assigns}}
        # its values are those of the names, with the defaults
        valueOf = to ->
            { to.type == "field" or to.type == "element" }: "null"
            {                                            }: lex(scope, {type="ref",name=to.name,pos=to.pos})
        results = targets.map(to, n ->
            if isNumber(locals[n]) and to.type != "optional": return [{type="local",at=locals[n]}]
            patternLeaves(to).map(leaf -> valueOf(leaf))
        ).flatten
        {type="multiassign",value=value,locals=locals,assigns=assigns.toList + [global("_values", results, term.pos)]}
    lexers["call"] = scope, term, name, pos ->
        target = lex(scope, term.target)
        spread = (term?args or []).map(arg -> isSpread(arg))
        if target?type == "global" and target.name == "assert":
            if spread.any: failAt(term.pos, "assert on line ", " cannot take `..`")
            checked = assertCall(scope, term)
            if checked: return checked
        names = (term?args or []).map: stm -> stm?n
        args = (term?args or []).map: stm -> lex(scope, stm.v)
        block = { term?block }: lex(scope, term.block)
                {            }: null
        if target?member == "class":
            # an inner class, `Cell(1)` or `Cell()`: get it, then call it
            return withSpread({type="call",{target,args,names,block},pos=term?pos}, spread)
        if target?member:
            return withSpread({type="method",target=target.target,method=target.method,{args,names,block},pos=term?pos}, spread)
        if target?type == "return" or target?type == "goto":
            t = {type="global",name=target.type,pos=term?pos}
            return withSpread({type="call",target=t,args=[target.scope]+args,names=[null]+names,{block},pos=term?pos}, [false] + spread)
        if target?type == "break" or target?type == "continue":
            t = {type="global",name=target.type, pos=term?pos}
            s = lex(scope, {type="list",data=target.scope, pos=term?pos})
            return {type="call",target=t,args=[s]+args,names=[null]+names,{block}, pos=term?pos}
        withSpread({type="call",{target,args,names,block},pos=term?pos}, spread)
    lexsuper = scope, term ->
        # super.foo(as) -> _super(this, "foo").call(this=this, method="foo", Args(as))
        this = Object.set(term.target, "name", "this")
        target = {type="call", target=Object.set(term.target, "name", "_super"), args=[{v=this},{v={type="string",data=term.method}}]}
        callargs = {type="call", target=Object.set(term.target, "name", "Args"), args=term.args}
        args = [{v=this,n="this"},{v={type="string",data=term.method},n="method"},{v=callargs}]
        lex(scope, {type="method",method="call",pos=term.pos,{target,args}})
    lexers["method"] = scope, term, name, pos ->
        if term.type == "method" and term.target?name == "super": return lexsuper(scope, term)
        target = lex(scope, term.target)
        names = (term?args or []).map: stm -> stm?n
        args = (term?args or []).map: stm -> lex(scope, stm.v)
        # `x[k] = v`: x.set(k, v) only when x can change, a List.set would give a new list
        if term?index:
            return {type="method",method="set",target=settable(target, term.pos),{args,names},block=null,pos=term.pos}
        block = { term?block }: lex(scope, term.block)
                {            }: null
        withSpread({type=term.type,method=term.method,{target,args,names,block},pos=term?pos}, (term?args or []).map(arg -> isSpread(arg)))
    lexers["safemethod"] = lexers["method"]
    lexers["async"] = scope, term, name, pos ->
        body = { term?body }: term.body
               {           }: [term.rhs]
        function = lextop(scope, {type="scope",{body},pos=term?pos})
        _, fn = functions.add({name="",open=false,function=function})
        {type="async",body={type="function",function=fn}}
    lexers["not"] = scope, term, name, pos ->
        rhs = lex(scope, term.rhs)
        {type="not", {rhs}, pos=term?pos}
    lexers["~"] = scope, term, name, pos ->
        rhs = lex(scope, term.rhs)
        {type="~", {rhs}, pos=term?pos}
    lexers["-"] = scope, term, name, pos ->
        rhs = lex(scope, term.rhs)
        {type="-", {rhs}, pos=term?pos}
    lexers["op"] = scope, term, name, pos ->
        lhs = lex(scope, term.lhs)
        rhs = lex(scope, term.rhs)
        {type="op", op=term.op, {lhs, rhs}, pos=term.pos}
    lexers["chain"] = scope, term, name, pos -> lex(scope, chained(scope, term, (both -> both)))
    lexers["check"] = scope, term, name, pos -> assertCheck(scope, term.term, term.negate, term.only)
    lexers["ref"] = scope, term, name, pos ->
        # a peek ref reads a name without closing the function or class it names: its body is
        # still compiled at the first real read, seeing the names defined until then (the
        # live editor's traces use it, see hiddenTrace in modules/live/server.tl)
        ref = { term?peek }: scope.ref(term.name, pos=term?pos, peek=true)
              {           }: scope.ref(term.name, pos=term?pos)
        if ref.type == "member": return memberCall(ref, [], [], null, term?pos)
        return ref
    lexers["varref"] = lexers["ref"]
    lexers["setfieldop"] = scope, term, name, pos ->
        postif = conditionalOpAssign(term, term.rhs.v, v -> {rhs={v=v}})
        if postif: return lex(scope, postif)
        # o.f op= v is one message to o: v first, then o.f read, changed and written holding the
        # lock of o, so no other task's call on o comes between (a scope of its own, for the hidden
        # locals): (.opvalue = v; .opassign = o; _with_lock(.opassign): .opassign._set("f", .opassign.f op .opvalue))
        pos = term.pos
        target = {type="ref",name=".opassign",{pos}}
        value = {type="ref",name=".opvalue",{pos}}
        lhs = {type="method",method=term.field,{target,pos}}
        op = {type="op",op=term.op,{lhs},rhs=value,{pos}}
        set = {type="method",method="_set",args=[{v={type="string",data=term.field}},{v=op}],{target,pos}}
        locked = {type="call",target={type="ref",name="_with_lock",{pos}},args=[{v=target}],block={type="block",body=[set],{pos}},{pos}}
        initv = {type="assign",to={type="local",name=".opvalue",{pos}},value=term.rhs.v}
        inito = {type="assign",to={type="local",name=".opassign",{pos}},value=term.target}
        lex(scope, {type="scope",body=[initv, inito, locked],{pos},synthetic=true})
    lexers["setindexop"] = scope, term, name, pos ->
        postif = conditionalOpAssign(term, term.rhs.v, v -> {rhs={v=v}})
        if postif: return lex(scope, postif)
        # x[k] op= v -> _setindexop(x, k, <op function>, v), evaluates x and k once,
        # and a missing slot (undefined) counts as null, like an unset var
        key = lex(scope, term.key.v)
        target = settable(lex(scope, term.target), term.pos)
        fn = {type="global",name=opname(term.op),pos=term.pos}
        value = lex(scope, term.rhs.v)
        {type="call",target={type="global",name="_setindexop",pos=term.pos},args=[target,key,fn,value],pos=term.pos}
    lexers["assignop"] = scope, term, name, pos ->
        postif = conditionalOpAssign(term, term.value, v -> {value=v})
        if postif: return lex(scope, postif)
        ref = scope.ref(term.to)
        if ref.type == "member":
            # `count += 1` on a var field is `this.count = this.count + 1`
            if not ref.var:
                failAt(term.pos, "cannot change '$(term.to)' on line ", ": it is a field that does not change; declare it 'var $(term.to)' to make it one that can")
            rhs = lex(scope, term.value)
            value = {type="op",op=term.op,lhs=memberCall(ref, [], [], null, term.pos),{rhs},pos=term.pos}
            return {type="method",target=ref.target,method="_set",args=[{type="string",data=term.to},value],pos=term.pos}
        if ref.type == "global":
            failAt(term.pos, "cannot change '$(term.to)' on line ", ": it is not defined; define it first with 'var $(term.to) = ...'")
        if ref?stype != "var":
            failAt(term.pos, "cannot change '$(term.to)' on line ", ": it is not a var; define it with 'var $(term.to) = ...' to change it later")
        # `x op= v` on a var is one message: v first, then one call reads x, applies the operator
        # and writes the result, so no other task's write comes between (see _opassign); it gets
        # the env that holds the var ("slotenv") and the slot in it
        value = lex(scope, term.value)
        slot = {type="slotenv",target=ref}
        fn = {type="global",name=opname(term.op),pos=term.pos}
        {type="call",target={type="global",name="_opassign",pos=term.pos},args=[slot,ref.at - 1,fn,value],pos=term.pos}
    lexers["list"] = scope, term, name, pos ->
        if (term?data or []).any(e -> e?type == "spread"):
            name = { term.type == "list" }: "__list"
                   {                     }: "__set"
            return spreadable(scope, {type="global",{name},pos=term?pos}, term.data, term?pos)
        data = (term?data or []).map(term -> lex(scope, term))
        {type=term.type,{data}, pos=term?pos}
    lexers["set"] = lexers["list"]
    # `{..o, x=1}` and `[..m, a=1]`: _object_spread(null, o, "x", 1), a null for what is to spread
    spreadPairs = scope, term ->
        args = List.mutable
        term.data.each: entry ->
            { entry?type == "spread" }: args.add("null", lex(scope, entry.v))
            { entry?names            }: entry.names.each: n -> args.add({type="data",data=n.name}, lex(scope, n))
            {                        }: args.add({type="data",data=entry.n}, lex(scope, entry.v))
        name = { term.type == "map" }: "_map_spread"
               {                    }: "_object_spread"
        global(name, args.toList, term?pos)
    lexers["object"] = scope, term, name, pos ->
        if (term?data or []).any(e -> e?type == "spread"): return spreadPairs(scope, term)
        map = Map.mutable
        fill = List.mutable
        (term?data or []).each: entry ->
            { entry?names }:
                entry.names.each(term ->
                    map[term.name] = null
                    fill.add([term.name, lex(scope, term)])
                )
            {             }:
                map[entry.n] = null
                fill.add([entry.n,lex(scope, entry.v)])
        #if fill.size == 0: return {type="data", data=map.toObject}, true
        {type=term.type, {fill, map}}
    lexers["map"] = lexers["object"]
    # guards in the condition of a guard, outside a function in it: the end of those in the bytecode
    # would be taken for the end of the guards around them
    hasGuards = node ->
        { isList(node)                            }: node.any(n -> hasGuards(n))
        { not isObject(node)                      }: false
        { node?type == "guards"                   }: true
        { ["function", "block", "scope", "class", "async"].indexOf(node?type) }: false
        {                                         }: Object.values(node).any(n -> hasGuards(n))

    lexers["guards"] = scope, term, name, pos ->
        gs = term.guards.map(guard ->
            test = guard?cond or "true"
            test = { hasGuards(test) }: {type="scope",body=[test],pos=guard.pos}
                   {                 }: test
            cond = lex(scope, test)
            function = lextop(scope,{type="block", body=guard.body, pos=guard.pos})
            _, fn = functions.add({name="",open=false,function=function})
            block = {type="function",function=fn}
            {{cond, block}}
        )
        {type="guards",guards=gs}

    # ---- the bytes: data, and the code of functions ----

    datas = List.mutable              # the literals, functions too, each as bytes
    dataIndex = Map.mutable           # a value -> its reference
    fractionIndex = Map.mutable       # the same for values with a Decimal or Float in them, by dataKey
    globalNames = List.mutable
    globalsIndex = Map.mutable

    # whether there is a Decimal or Float in v, a value of an argspec
    hasFraction = v ->
        { isList(v) }: v.any(x -> hasFraction(x))
        {           }: isDecimal(v) or isFloat(v)

    # the key of a value with a fraction: 1 and 1.0 are ==, and so are 0.5 and 0.50, but different data
    dataKey = v ->
        { isDecimal(v) }: ["Decimal", v.toString]
        { isList(v)   }: ["List"] + v.map(x -> dataKey(x))
        {             }: [_type_name(v), v]

    addData = bin ->
        _, at = datas.add(bin)
        encodeInt(at - 1)

    # a reference to value v; code: from code, where a direct literal would be an instruction
    data = v, code(=false) ->
        if isString(v):
            if v == "" and not code: return encodeLiteral(v)
            return dataIndex[v] or dataIndex.set(v, addData(encodeString(v)))
        if hasFraction(v):
            key = dataKey(v)
            ref = fractionIndex[key]
            if ref: return ref
            bin = { isList(v)    }: encodeList(v.map(x -> data(x)))
                  { isDecimal(v) }: encodeDecimal(v)
                  {              }: encodeFloat(v)
            return fractionIndex.set(key, addData(bin))
        plainData(v, code)

    # a reference to a value without a Decimal or Float in it
    plainData = v, code(=false) ->
        # most are positions in the source, too big to be a direct literal
        if isInt(v):
            if v > 0b0011_1111: return dataIndex[v] or dataIndex.set(v, addData(encodeNumber(v)))
        if not code:
            ref = encodeLiteral(v)
            if ref: return ref
        ref = dataIndex[v]
        if ref: return ref
        bin = { isInt(v)    }: encodeNumber(v)
              { isString(v) }: encodeString(v)
              { isList(v)   }: encodeList(v.map(x -> plainData(x)))
              # keys sorted: an Object keeps the order it was made in, here a MutableMap's, which
              # differs between VMs; sorted, any VM writes the same bytes
              { isObject(v) }: encodeMap(Object.keys(v).sort.map(k -> [plainData(k), plainData(Object.get(v, k))]).flatten)
              {             }: Error("don't know how to encode: $(repr(v))").throw
        dataIndex.set(v, addData(bin))

    globalData = name ->
        ref = globalsIndex[name]
        if ref: return ref
        ref = data(name)
        _, at = globalNames.add(ref)
        globalsIndex.set(name, encodeInt(at - 1))

    # ---- emit: the code of a term into out, a Buffer; pos has the position of each call in it ----

    # the start of a call: op with its number of arguments, and with names when some are named; a
    # block is an argument named so
    emitCall = term, op, size, out, pos ->
        pos.add(term?pos)
        names = term?names or []
        if term?block:
            out.write(op + 0b1_0000, encodeInt(size + 1), data(names.add("block")))
        else if names.any:
            out.write(op + 0b1_0000, encodeInt(size), data(names))
        else: out.write(op, encodeInt(size))

    emitArgs = term, out, pos ->
        (term?args or []).each: arg -> emit(arg, out, pos)
        if term?block: emit(term.block, out, pos)
        out.write(OP_INVOKE)
        pos.add(term?pos)

    # a call of the global called name, its arguments are terms
    emitGlobal = term, name, args, out, pos ->
        pos.add(term?pos, term?pos)
        out.write(OP_FCALL, encodeInt(args.size), OP_GLOBAL, globalData(name))
        args.each: arg -> emit(arg, out, pos)
        out.write(OP_INVOKE)
        pos.add(term?pos)

    emitters = Map.mutable
    emit = term, out, pos ->
        if isString(term): return out.write(OP_WORDS[term])
        if isNumber(term):
            if isInt(term) and term >= 0 and term < 27: return out.write(OP_INT, term)
            return out.write(OP_DATA, data(term, true))
        fn = emitters[term.type]
        if fn: return fn(term, out, pos)
        print "ERROR"
        print repr(term)
        throw "unknown term $(term?type), $(repr term)"

    # the code of a function as data, a reference to it: a head with its name, arguments and locals and
    # what debugging needs, then its instructions
    writeCode = fn, name, debuginfo ->
        out = Buffer.new
        pos = List.mutable
        # an OP_STMT before each statement that came from the source (fn.stmts: [first, last] in
        # fn.body), so the VM knows where statements start (tracing, breakpoints); not before what the
        # compiler adds
        stmts = fn?stmts
        fn.body.each: term, n ->
            if stmts and n >= stmts[1] and n <= stmts[2]: out.write(OP_STMT)
            emit(term, out, pos)
        out.write(OP_END)

        head = Buffer.new
        head.write(data(name))
        head.write(data(fn.args)) # TODO split up in 3 lists argnames, argdefaults, arglazy, null should be fine for any
        head.write(plainData(fn.locals))
        # mutable or not, null is fine if no mutables
        head.write(plainData(bool(fn?scope, fn?scope?localvars, null)))
        head.write(plainData(Object.set(debuginfo, {pos=pos.toList})))

        size = head.size + out.size
        if size < 32: return addData(Bytes(0b1010_0000 | size, head, out))
        addData(Bytes(0b1110_0101, encodeInt(size), head, out))

    functionData = n ->
        fn = functions[n].function
        line, char = lineFromPos(fn.pos)
        # offset is where the function starts in the source, so it can be found (_module_code_at)
        writeCode(fn, functions[n]?name or "", {{line},text="",offset=fn.pos or 0})

    emitters["data"] = term, out, pos -> out.write(OP_DATA, data(term.data, true))
    emitters["string"] = emitters["data"]
    emitters["function"] = term, out, pos -> out.write(OP_BIND, functionData(term.function))
    emitters["assign"] = term, out, pos ->
        emit(term.value, out, pos)
        out.write(OP_STORE, encodeInt(term.to.at - 1))
    emitters["vset"] = term, out, pos ->
        emit(term.value, out, pos)
        { term.target.type == "env" }: out.write(OP_EVSTORE, encodeInt(term.target.up - 1), encodeInt(term.target.at - 1))
        {                           }: out.write(OP_VSTORE, encodeInt(term.target.at - 1))
    emitters["multiassign"] = term, out, pos ->
        emit(term.value, out, pos)
        term.locals.each: l, n ->
            { isNumber(l)     }: out.write(OP_RSTORE, encodeInt(n - 1), encodeInt(l - 1))
            { l.type == "env" }: out.write(OP_EVRSTORE, encodeInt(n - 1), encodeInt(l.up - 1), encodeInt(l.at - 1))
            {                 }: out.write(OP_VRSTORE, encodeInt(n - 1), encodeInt(l.at - 1))
        term.assigns.each: a -> if a: emit(a, out, pos)
    emitters["call"] = term, out, pos ->
        emitCall(term, OP_FCALL, (term?args or []).size, out, pos)
        emit(term.target, out, pos)
        emitArgs(term, out, pos)
    emitters["method"] = term, out, pos ->
        emitCall(term, OP_MCALL, (term?args or []).size, out, pos)
        emit(term.target, out, pos)
        out.write(OP_DATA, data(term.method, true))
        emitArgs(term, out, pos)
    emitters["safemethod"] = term, out, pos ->
        emitCall(term, OP_MCALLS, (term?args or []).size, out, pos)
        emit(term.target, out, pos)
        out.write(OP_DATA, data(term.method, true))
        emitArgs(term, out, pos)
    emitters["async"] = term, out, pos -> emitGlobal(term, "_Task_new", [term.body], out, pos)
    emitters["not"] = term, out, pos -> emitGlobal(term, "not", [term.rhs], out, pos)
    emitters["~"] = term, out, pos -> emitGlobal(term, "bnot", [term.rhs], out, pos)
    emitters["-"] = term, out, pos -> emitGlobal(term, "neg", [term.rhs], out, pos)
    emitters["op"] = term, out, pos -> emitGlobal(term, opname(term.op), [term.lhs, term.rhs], out, pos)
    emitters["list"] = term, out, pos -> emitGlobal(term, "__list", term.data, out, pos)
    emitters["set"] = term, out, pos -> emitGlobal(term, "__set", term.data, out, pos)
    emitFill = term, out, pos ->
        term.fill.each: e ->
            out.write(OP_DATA, data(e[1], true))
            emit(e[2], out, pos)
        out.write(OP_INVOKE)
        pos.add(term?pos)
    emitters["object"] = term, out, pos ->
        pos.add(term?pos, term?pos)
        out.write(OP_FCALL, encodeInt(1 + term.fill.size * 2), OP_GLOBAL, globalData("__object"), OP_DATA, data(term.map.toObject, true))
        emitFill(term, out, pos)
    emitters["map"] = term, out, pos ->
        # __map(key, value, ...): keys are values, not only names
        pos.add(term?pos, term?pos)
        out.write(OP_FCALL, encodeInt(term.fill.size * 2), OP_GLOBAL, globalData("__map"))
        emitFill(term, out, pos)
    emitters["guards"] = term, out, pos ->
        term.guards.each: guard ->
            emit(guard.cond, out, pos)
            pos.add(term?pos)
            out.write(OP_CCALL, 0)
            emit(guard.block, out, pos)
            out.write(OP_INVOKE)
            pos.add(term?pos)
        out.write(OP_CERR)
    emitters["local"] = term, out, pos ->
        { term?var }: out.write(OP_VGET, encodeInt(term.at - 1))
        {          }: out.write(OP_LOCAL, encodeInt(term.at - 1))
    emitters["arg"] = term, out, pos -> out.write(OP_ARG, encodeInt(term.at - 1))
    emitters["env"] = term, out, pos ->
        { term?var }: out.write(OP_EVGET, encodeInt(term.up - 1), encodeInt(term.at - 1))
        {          }: out.write(OP_ENV, encodeInt(term.up - 1), encodeInt(term.at - 1))
    emitters["envarg"] = term, out, pos -> out.write(OP_ENVARG, encodeInt(term.up - 1), encodeInt(term.at - 1))
    emitters["slotenv"] = term, out, pos ->
        { term.target.type == "env" }: out.write(OP_EVENV, encodeInt(term.target.up - 1), encodeInt(term.target.at - 1))
        {                           }: out.write(OP_VENV, encodeInt(term.target.at - 1))
    emitters["global"] = term, out, pos ->
        pos.add(term?pos)
        out.write(OP_GLOBAL, globalData(term.name))
    emitters["args"] = term, out, pos -> out.write(OP_ARGS)
    emitters["envargs"] = term, out, pos -> out.write(OP_ENVARGS, encodeInt(term.up - 1))
    emitters["this"] = term, out, pos -> out.write(OP_THIS)
    emitters["envthis"] = term, out, pos -> out.write(OP_ENVTHIS, encodeInt(term.up - 1))

    # the main code, then all functions in it that are still open
    main = lextop(Scope(null), ast or parse(text), args.get("link", null))
    # TODO wait until stable? as closing functions might produce new functions ...
    3.times: functions.each: fn, n -> if fn.open: closefn(n)
    var info = {line=lineFromPos(main.pos),text="",offset=0,lines=lines}
    # what the frame needs that runs it: how many names the frame before it has, and the locals from there
    if main.scope.frame:
        imports = main.scope.imports.toList.flatten
        info = Object.set(info, {base=main.scope.frame.size, imports=imports})
    # (closing the functions may have added some)
    writeCode(Object.set(main, {locals=main.scope.locals.toList}), "<main>", info)
    buf = Buffer.new
    # the literals, then the globals, then main
    buf.write("tl01", encodeInt(datas.size + 1), datas[:-2], encodeList(globalNames), datas[-1])
    if args["buffer"]: return buf
    return buf.read
)

print_pos = debugger, stream ->
    pos, text = debugger.pos
    if not pos: return
    begin = (text.find('\n', pos, backward=true) or -1) + 1
    end = (text.find('\n', pos) or text.size + 1) - 1
    stream.write(text, "\n")
    stream.write(" ".times(pos - 1) + "^\n")

SimpleDebugger = debugger, stream ->
    loop:
        #catch: e -> print "oeps", e.toString
        stream.write("INPUT>\n")
        at = stream.find("\n")
        cmd = stream.readString(at).trim
        { cmd == "call" }:
            stream.write(repr(debugger.call), "\n")
        { cmd == "locals" }:
            stream.write(repr(debugger.locals), "\n")
        { cmd == "list" or cmd == "pos" }:
            stream.write(print_pos(debugger, stream), "\n")
        { cmd == "step" or cmd == "" }:
            debugger.step
            print_pos(debugger, stream)
        { cmd == "stop" }:
            debugger.detach(debugger.current)
            debugger.continue
            break

Module = m -> {
        links = -> _module_links(m)
        module = -> m
        link = ls -> Module(_module_link(m, ls))
        frame = as(=null) ->
            _module_frame(m, as, args.get("link", null))
        run = as(=null), task(=null), frame(=null) ->
            _module_run(m, as, task, frame)
        debug = stream, as(=null), frame(=null) ->
            debugger = Debugger.new
            task = Task.new
            debugger.attach(task)
            _module_run(m, as, task, frame)
            return SimpleDebugger(debugger, stream)
    }

name_from = envs, name ->
    envs.each: env ->
        { isString(env)   }: Error("cannot link using a String: '$env'").throw
        { isObject(env)   }: x = Object.get(env, name); if isDefined(x): return x
        { isFunction(env) }: x = env(name); if isDefined(x): return x
        { env             }: x = env[name]; if isDefined(x): return x
    return _unknown()

load = bytes ->
    start = time()
    bytes = { isBytes(bytes)  }: Buffer.new(bytes)
            { isBuffer(bytes) }: bytes
            {                 }: ast = parse(bytes)
                                 #print "parse", args["name"], (time() - start)
                                 buf = compile(bytes, ast, buffer=true, link=args.get("link", null))
                                 #print "compiled", args["name"], (time() - start)
                                 buf
    m = _Module_new(bytes, args["name"] or "", args.get("link", null))

    envs = args[2:]
    m = { envs.size > 0 }: links = _module_links(m).map(name -> name_from(envs, name))
                           _module_link(m, links)
        {               }: m

    #print "loaded", args["name"], "took", (time() - start).round, "seconds"
    Module(m)

_parse = text -> parse(text)

{ parse=_parse, { compile, load }, unknown = (-> _unknown())}

