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
    { v == null  }: return 0b1100_0000 | 0
    { v == false }: return 0b1100_0000 | 1
    { v == true  }: return 0b1100_0000 | 2
    { v == ""    }: return 0b1100_0000 | 3
    { v == []    }: return 0b1100_0000 | 4
    { v == {}    }: return 0b1100_0000 | 5
    { v == -2    }: return 0b1100_0000 | 6
    { v == -1    }: return 0b1100_0000 | 7
    { isInt(v) and v >= 0 and v <= 0b0011_1111 - 8 }: return 0b1100_0000 | (8 + v)
    {            }: return null

encodeInt = i ->
    assert i >= 0
    if i >>  0 < 1 << 7: return i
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

encodeList = l ->
    if l.size < 32:
        buf = Buffer.new(0b0010_0000 | l.size)
        l.each: e -> buf.write(e)
        return buf.read
    buf = Buffer.new(0b1110_0001, encodeInt(l.size))
    l.each: e -> buf.write(e)
    return buf.read

encodeMap = m ->
    size = m.size >> 1
    assert size * 2 == m.size
    if size < 32:
        buf = Buffer.new(0b0110_0000 | size)
        m.each: e -> buf.write(e)
        return buf.read
    buf = Buffer.new(0b1110_0011, encodeInt(size))
    m.each: e -> buf.write(e)
    return buf.read

writeCode = mod, c, scope ->
    buf = Buffer.new
    var $pc = 0
    calls = List.mutable
    loop:
        op = c.code[($pc += 1)]
        { op == "end"    }: # end
            buf.write(0)
            break
        { op == "system" }: # system call, references a string
            buf.write(0b1100_0000 + 5)
            buf.write(mod.data(c.code[($pc += 1)]))
        { op == "data"   }: # a reference module data
            buf.write(0b1100_0000 + 6)
            buf.write(mod.data(c.code[($pc += 1)], true))
        { op == "global" }: # a reference to the linked list (a string)
            calls.add(c.code[($pc += 1)])
            buf.write(0b1100_0000 + 7)
            buf.write(mod.global(c.code[($pc += 1)]))
        { op == "bind"   }: # bind a body into a closure, references bytecode stored in module data
            buf.write(0b1100_0000 + 16)
            buf.write(mod.code(c.code[($pc += 1)]))
        { op == "true"   }: buf.write(0b1100_0000 + 0)
        { op == "false"  }: buf.write(0b1100_0000 + 1)
        { op == "null"   }: buf.write(0b1100_0000 + 2)
        { op == "undef"  }: buf.write(0b1100_0000 + 3)
        { op == "int"    }: buf.write(0b1100_0000 + 4); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "envarg" }: buf.write(0b1100_0000 + 8); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "env"    }: buf.write(0b1100_0000 + 9); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "arg"    }: buf.write(0b1100_0000 + 10); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "local"  }: buf.write(0b1100_0000 + 11); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "args"   }: buf.write(0b1100_0000 + 12)
        { op == "envargs"}: buf.write(0b1100_0000 + 13); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "this"   }: buf.write(0b1100_0000 + 14)
        { op == "envthis"}: buf.write(0b1100_0000 + 15); buf.write(encodeInt(c.code[($pc += 1)]))

        { op == "store"  }: buf.write(0b1100_0000 + 17); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "rstore" }: buf.write(0b1100_0000 + 18); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "invoke" }: buf.write(0b1100_0000 + 19); calls.add(c.code[($pc += 1)])
        { op == "cerr"   }: buf.write(0b1100_0000 + 20)
        { op == "stmt"   }: buf.write(0b1100_0000 + 27)
        { op == "venv"   }: buf.write(0b1100_0000 + 28); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "evenv"  }: buf.write(0b1100_0000 + 29); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)]))

        { op == "vget"    }: buf.write(0b1100_0000 + 21); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "vstore"  }: buf.write(0b1100_0000 + 22); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "vrstore" }: buf.write(0b1100_0000 + 23); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "evget"   }: buf.write(0b1100_0000 + 24); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "evstore" }: buf.write(0b1100_0000 + 25); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "evrstore"}: buf.write(0b1100_0000 + 26); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(encodeInt(c.code[($pc += 1)]))

        { op == "mcall"  }: calls.add(c.code[($pc += 1)]); buf.write(0b1110_0000 + 0); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "mcalls" }: calls.add(c.code[($pc += 1)]); buf.write(0b1110_1000 + 0); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "fcall"  }: calls.add(c.code[($pc += 1)]); buf.write(0b1110_0000 + 1); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "bcall"  }: calls.add(c.code[($pc += 1)]); buf.write(0b1110_0000 + 2); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "ccall"  }: calls.add(c.code[($pc += 1)]); buf.write(0b1110_0000 + 3); buf.write(encodeInt(c.code[($pc += 1)]))
        { op == "mcalln" }: calls.add(c.code[($pc += 1)]); buf.write(0b1111_0000 + 0); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(mod.data(c.code[($pc += 1)].ns))
        { op == "mcallns"}: calls.add(c.code[($pc += 1)]); buf.write(0b1111_1000 + 0); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(mod.data(c.code[($pc += 1)].ns))
        { op == "fcalln" }: calls.add(c.code[($pc += 1)]); buf.write(0b1111_0000 + 1); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(mod.data(c.code[($pc += 1)].ns))
        { op == "bcalln" }: calls.add(c.code[($pc += 1)]); buf.write(0b1111_0000 + 2); buf.write(encodeInt(c.code[($pc += 1)])); buf.write(mod.data(c.code[($pc += 1)].ns))

        {                }: throw "unknown op: $op $(repr(op))"

    head = Buffer.new
    head.write(mod.data(c.name))
    head.write(mod.data(c.argspecs)) # TODO split up in 3 lists argnames, argdefaults, arglazy, null should be fine for any
    head.write(mod.data(c.locals))
    { scope }:
        head.write(mod.data(scope?localvars)) # mutable or not, null is fine if no mutables
    {       }:
        head.write(mod.data(null))
    debuginfo = Object.set(c.debuginfo or {}, {pos=calls.toList})
    head.write(mod.data(debuginfo))

    if head.size + buf.size < 32: return Bytes(0b1010_0000 | (head.size + buf.size), head, buf)
    return Bytes(0b1110_0101, encodeInt(head.size + buf.size), head, buf)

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
    ids = List.mutable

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
            if this.locals[-1] == name and this.names[name]?fn:
                ref = this.names[name]
                return ref.at, ref.id
            _, id = ids.add({{name,type},at=List.mutable(pos)})
            _, at = this.locals.add(name)
            this.names[name] = {arg=false,{at,id,type}}
            return at, id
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
            found = this.names[name]
            ref = { found?field and level }: null
                  {                       }: found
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
    # block: args and this are those of the parent; returns: return ends this scope (a function,
    # or a ( ) scope, which is a block otherwise)
    Scope = parent, block(=null), returns(=null), ctor -> {
        class = ScopeClass
        {parent, block, returns}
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

    # `assert condition, message...` as `_assert(code, check, "message ...")`: it throws unless check is
    # null, and evaluates the message only then. Null for what the native assert reports itself.
    # The check keeps both sides of a comparison, so a failing assert shows them, each evaluated once.
    COMPARISONS = [|"==", "!=", "<", "<=", ">", ">="|]
    assertCall = scope, term ->
        given = (term?args or []).filter(a -> not a?n)
        code = (term?args or []).find(a -> a?n == "string")
        if term?block or given.isEmpty or not code: return null
        wrong = what ->
            line, char = lineFromPos(term.pos)
            throw "assert on line $line $what"
        first = given[1].v
        messages = given[2:].map(a -> a.v)
        if messages.size > 0 and (first?type == "string" or first?type == "stringlist"):
            wrong("starts with a text, which is always true: the condition goes first, then the message")
        messages.each: m ->
            if m == "true" or m == "false" or m?type == "not" or (m?type == "op" and (COMPARISONS.has(m.op) or [|"and", "or", "xor", "isa"|].has(m.op))):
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
            line, char = lineFromPos(arg.pos)
            kind = { arg.type == "localarg" }: "local"
                   {                        }: "var"
            throw "'$kind $(arg.name)' on line $line: only a class has '$kind' arguments"
        arg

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
        if not hasDefault(arg):
            if arg?type == "lazy": return [arg.name, null, true]
            return [arg.name]
        isConst, value = constOf(arg.d)
        lazy = arg?type == "lazy"
        if lazy and not isConst:
            line, char = lineFromPos(arg.pos)
            throw "the default of lazy argument '$(arg.name)' on line $line must be a literal"
        # undefined has no literal in code: the 4th element says a missing argument is undefined
        if not isConst or isUndefined(value): return [arg.name, null, lazy, true]
        if lazy: return [arg.name, value, true]
        [arg.name, value]

    # the defaults that are expressions: `x = (if isUndefined(x): default else: x)` as a new local
    # that hides the argument, so `y(=x * 2)` sees the arguments before it; isField tells which
    # arguments of a constructor are fields, the local then is that field in functions inside it
    argdefaults = scope, fargs -> fargs.map(arg -> argdefault(scope, arg) or []).flatten
    argdefault = scope, arg, isField ->
        if not hasDefault(arg) or arg?type == "lazy": return []
        isConst, _ = constOf(arg.d)
        if isConst: return []
        pos = arg.pos
        # the argument in a hidden local first: in the blocks of the guards a field argument would
        # be the field, which is not set yet
        given = lex(scope, {type="ref",name=arg.name,pos=pos})
        hidden, hid = scope.add(".$(arg.name)", pos)
        ref = {type="ref",name=".$(arg.name)",pos=pos}
        missing = {type="call",target={type="ref",name="isUndefined",pos=pos},args=[{v=ref}],pos=pos}
        value = lex(scope, {type="guards",pos=pos,guards=[{cond=missing,body=[arg.d],pos=pos}, {body=[ref],pos=pos}]})
        local, id = scope.add(arg.name, pos)
        if isField and isField(arg): scope.names[arg.name] = Object.set(scope.names[arg.name], "field", true)
        [{type="assign",to={type="local",name=".$(arg.name)",pos=pos,at=hidden,id=hid},value=given}
         {type="assign",to={type="local",name=arg.name,pos=pos,at=local,id=id},value=value}]

    # [first, last] of the statements in a body of size terms that came from the source, after the
    # skip the compiler put first (default arguments); null for a body the compiler made itself
    sourceStatements = term, skip, size ->
        { term?synthetic }: null
        {                }: [skip + 1, size]

    lextop = scope, term, linkframe ->
        scope = Scope(scope, term.type != "function", term.type == "scope")
        if isFrame(linkframe):
            var $at = 0
            loop:
                value, name, type, pos = linkframe.get(($at += 1))
                if not name: break
                _, id = scope.add(name, pos, type=type)
                # a class from before: its members, for the classes that extend it
                if isUserClass(value): ids[id] = Object.set(ids[id], "members", _class_members(value).toMap)
        { term.type == "function" }:
            args = (term?as or []).map(arg, n -> scope.addarg(plainArg(arg).name, arg.pos); argspec(arg))
            defaults = argdefaults(scope, term?as or [])
            body = defaults + term.body.map(stm -> lex(scope, stm))
            scope.close
            stmts = sourceStatements(term, defaults.size, body.size)
            {type="function",{scope,args,body,stmts},locals=scope.locals.toList,pos=term.pos}
        { term.type == "block" }:
            args = (term?as or []).map(arg, n -> scope.addarg(plainArg(arg).name, arg.pos); argspec(arg))
            defaults = argdefaults(scope, term?as or [])
            body = defaults + term.body.map(stm -> lex(scope, stm))
            scope.close
            stmts = sourceStatements(term, defaults.size, body.size)
            {type="block",{scope,args,body,stmts},locals=scope.locals.toList,pos=term.pos}
        { term.type == "scope" }:
            args = (term?as or []).map(arg, n -> scope.addarg(plainArg(arg).name, arg.pos); argspec(arg))
            defaults = argdefaults(scope, term?as or [])
            body = defaults + term.body.map(stm -> lex(scope, stm))
            scope.close
            stmts = sourceStatements(term, defaults.size, body.size)
            {type="scope",{scope,args,body,stmts},locals=scope.locals.toList,pos=term.pos}

    lex = scope, term, name(=null), pos(=null) ->
        { term == null              }: "null"
        { not term?type             }: term
        { term.type == "string"     }: term
        { term.type == "stringlist" }:
            data = term.data.map(s ->
                { isString(s) }: {type="string",data=s}
                { s?type == "ref" and [|"true", "false", "null", "undefined"|].has(s.name) }:
                    line, _ = lineFromPos(s.pos)
                    throw "'\$$(s.name)' in a string on line $line: $(s.name) is no variable; write $(s.name), or \$(...) for an expression"
                {             }: lex(scope, s)
            )
            {type="call",target={type="global",name="_String_text", pos=term?pos},args=data, pos=term?pos}
        { term.type == "scope" }:
            function = lextop(scope, term)
            _, fn = functions.add({name="",open=false,function=function})
            {type="call",target={type="function",function=fn}}
        { term.type == "function" or term.type == "block" }:
            function = scope.addOpen(term, name, pos)
            if not name: closefn(function)
            {type="function",{function}}
        { term.type == "class" }:
            outerscope = scope
            body = term?body or []
            fargs = term?as or []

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
                    line, char = lineFromPos(pos)
                    hint = { kind == "method" or kind == "class" }: ""
                           {                                       }: "; use 'local $member' for a local of the constructor"
                    throw "'$member' on line $line is already declared in class $(cname)$(hint)"
                if kind != "method": fields.add(member)
                members[member] = kind
                if kind == "var": varpos[member] = pos
            isField = arg -> arg?type == "eager" or arg?type == "varfield"
            fargs.each: arg ->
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
                { stm?type == "multiassign" }: stm.multi.each(declOf)
            if not isMutable:
                fields.each: f ->
                    if members[f] == "var":
                        line, char = lineFromPos(varpos[f])
                        how = { name }: "declare it as 'mutable class $(cname)'"
                              {      }: "use 'mutable { ... }'"
                        throw "class $(cname) has var field '$f' on line $line; $(how)"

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
                f = { isField(arg) }: setfield(scope, arg.name, lex(scope, {type="ref", pos=arg.pos, name=arg.name}), arg.pos)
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
                        line, char = lineFromPos(stm.pos)
                        throw "'static' without a 'name = value' on line $line"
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
                        line, char = lineFromPos(stm.pos)
                        throw "invalid extend specifier on line $line"
                    t = stm.args[1].v
                    target = { t.type == "call" }: lex(outerscope, t.target)
                             { t.type == "ref"  }: lex(outerscope, t)
                             {                  }: line, char = lineFromPos(stm.pos)
                                                   throw "invalid extend specifier on line $line"
                    extends.add(target)
                    cls = lex(bscope, {type="ref",pos=stm.pos,name="class"})
                    ths = lex(bscope, {type="ref",pos=stm.pos,name="this"})
                    names = ([null, null, null] + (t?args or [])).map: stm -> stm?n
                    args = (t?args or []).map: stm -> lex(bscope, stm.v)
                    return {type="call",target={type="global",pos=stm.pos,name="_extend"},args=[cls,ths,extends.size - 1] + args,pos=stm.pos,names=names}
                { stm?type == "assign" and (stm.to.type == "local" or stm.to.type == "newvar") }:
                    # a field, or a var field
                    return setfield(bscope, stm.to.name, lex(bscope, stm?value), stm.to.pos)
                { stm?type == "multiassign" }:
                    multi = stm.multi.map: to ->
                        { to.type == "local" or to.type == "newvar" }: Object.set(to, "type", "declfield")
                        {                                           }: to
                    return lex(bscope, Object.set(stm, "multi", multi))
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
        { term.type == "assign" }:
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
        { term.type == "multiassign" }:
            # TODO perhaps function defined this way must stay open?
            value = lex(scope, term.value)
            locals = term.multi.map(to ->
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
                {                     }:
                    line, char = lineFromPos(to.pos)
                    throw "assigning to '$(to.name)' is not yet supported"
            )
            assigns = locals.map(l, n ->
                to = term.multi[n]
                value = {type="local", at=locals[n]}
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
            {type="multiassign",{value,locals,assigns}}
        { term.type == "call" }:
            target = lex(scope, term.target)
            if target?type == "global" and target.name == "assert":
                checked = assertCall(scope, term)
                if checked: return checked
            names = (term?args or []).map: stm -> stm?n
            args = (term?args or []).map: stm -> lex(scope, stm.v)
            block = { term?block }: lex(scope, term.block)
                    {            }: null
            if target?member == "class":
                # an inner class, `Cell(1)` or `Cell()`: get it, then call it
                return {type="call",{target,args,names,block},pos=term?pos}
            if target?member:
                return {type="method",target=target.target,method=target.method,{args,names,block},pos=term?pos}
            if target?type == "return" or target?type == "goto":
                t = {type="global",name=target.type,pos=term?pos}
                return {type="call",target=t,args=[target.scope]+args,names=[null]+names,{block},pos=term?pos}
            if target?type == "break" or target?type == "continue":
                t = {type="global",name=target.type, pos=term?pos}
                s = lex(scope, {type="list",data=target.scope, pos=term?pos})
                return {type="call",target=t,args=[s]+args,names=[null]+names,{block}, pos=term?pos}
            {type="call",{target,args,names,block},pos=term?pos}
        { term.type == "method" and term.target?name == "super" }:
            # super.foo(as) -> _super(this, "foo").call(this=this, method="foo", Args(as))
            this = Object.set(term.target, "name", "this")
            target = {type="call", target=Object.set(term.target, "name", "_super"), args=[{v=this},{v={type="string",data=term.method}}]}
            callargs = {type="call", target=Object.set(term.target, "name", "Args"), args=term.args}
            args = [{v=this,n="this"},{v={type="string",data=term.method},n="method"},{v=callargs}]
            lex(scope, {type="method",method="call",pos=term.pos,{target,args}})
        { term.type == "method" or term.type == "safemethod" }:
            target = lex(scope, term.target)
            names = (term?args or []).map: stm -> stm?n
            args = (term?args or []).map: stm -> lex(scope, stm.v)
            # `x[k] = v`: x.set(k, v) only when x can change, a List.set would give a new list
            if term?index:
                return {type="method",method="set",target=settable(target, term.pos),{args,names},block=null,pos=term.pos}
            block = { term?block }: lex(scope, term.block)
                    {            }: null
            {type=term.type,method=term.method,{target,args,names,block},pos=term?pos}
        { term.type == "async" }:
            body = { term?body }: term.body
                   {           }: [term.rhs]
            function = lextop(scope, {type="scope",{body},pos=term?pos})
            _, fn = functions.add({name="",open=false,function=function})
            {type="async",body={type="function",function=fn}}
        { term.type == "not" }:
            rhs = lex(scope, term.rhs)
            {type="not", {rhs}, pos=term?pos}
        { term.type == "~" }:
            rhs = lex(scope, term.rhs)
            {type="~", {rhs}, pos=term?pos}
        { term.type == "-" }:
            rhs = lex(scope, term.rhs)
            {type="-", {rhs}, pos=term?pos}
        { term.type == "op"  }:
            lhs = lex(scope, term.lhs)
            rhs = lex(scope, term.rhs)
            {type="op", op=term.op, {lhs, rhs}, pos=term.pos}
        { term.type == "ref" or term.type == "varref" }:
            # a peek ref reads a name without closing the function or class it names: its body is
            # still compiled at the first real read, seeing the names defined until then (the
            # live editor's traces use it, see hiddenTrace in modules/live/server.tl)
            ref = { term?peek }: scope.ref(term.name, pos=term?pos, peek=true)
                  {           }: scope.ref(term.name, pos=term?pos)
            if ref.type == "member": return memberCall(ref, [], [], null, term?pos)
            return ref
        { term.type == "setfieldop" }:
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
        { term.type == "setindexop" }:
            postif = conditionalOpAssign(term, term.rhs.v, v -> {rhs={v=v}})
            if postif: return lex(scope, postif)
            # x[k] op= v -> _setindexop(x, k, <op function>, v), evaluates x and k once,
            # and a missing slot (undefined) counts as null, like an unset var
            key = lex(scope, term.key.v)
            target = settable(lex(scope, term.target), term.pos)
            fn = {type="global",name=opname(term.op),pos=term.pos}
            value = lex(scope, term.rhs.v)
            {type="call",target={type="global",name="_setindexop",pos=term.pos},args=[target,key,fn,value],pos=term.pos}
        { term.type == "assignop" }:
            postif = conditionalOpAssign(term, term.value, v -> {value=v})
            if postif: return lex(scope, postif)
            ref = scope.ref(term.to)
            if ref.type == "member":
                # `count += 1` on a var field is `this.count = this.count + 1`
                if not ref.var:
                    line, char = lineFromPos(term.pos)
                    throw "cannot change '$(term.to)' on line $line: it is a field that does not change; declare it 'var $(term.to)' to make it one that can"
                rhs = lex(scope, term.value)
                value = {type="op",op=term.op,lhs=memberCall(ref, [], [], null, term.pos),{rhs},pos=term.pos}
                return {type="method",target=ref.target,method="_set",args=[{type="string",data=term.to},value],pos=term.pos}
            if ref.type == "global":
                line, char = lineFromPos(term.pos)
                throw "cannot change '$(term.to)' on line $line: it is not defined; define it first with 'var $(term.to) = ...'"
            if ref?stype != "var":
                line, char = lineFromPos(term.pos)
                throw "cannot change '$(term.to)' on line $line: it is not a var; define it with 'var $(term.to) = ...' to change it later"
            # `x op= v` on a var is one message: v first, then one call reads x, applies the operator
            # and writes the result, so no other task's write comes between (see _opassign); it gets
            # the env that holds the var ("slotenv") and the slot in it
            value = lex(scope, term.value)
            slot = {type="slotenv",target=ref}
            fn = {type="global",name=opname(term.op),pos=term.pos}
            {type="call",target={type="global",name="_opassign",pos=term.pos},args=[slot,ref.at - 1,fn,value],pos=term.pos}
        { term.type == "list" or term.type == "set" }:
            data = (term?data or []).map(term -> lex(scope, term))
            {type=term.type,{data}, pos=term?pos}
        { term.type == "object" or term.type == "map" }:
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
        { term.type == "guards" }:
            gs = term.guards.map(guard ->
                cond = lex(scope, (guard?cond or "true"))
                function = lextop(scope,{type="block", body=guard.body, pos=guard.pos})
                _, fn = functions.add({name="",open=false,function=function})
                block = {type="function",function=fn}
                {{cond, block}}
            )
            {type="guards",guards=gs}
        { }:
            print "ERROR"
            print repr(term)
            throw "unknown term $(term.type)"

    emit = term ->
        { term == "undefined" }: ["undef"]
        { term == "null"      }: ["null"]
        { term == "false"     }: ["false"]
        { term == "true"      }: ["true"]
        { isNumber(term) }:
            { isFloat(term) or isDecimal(term) }: ["data", term]
            { term < 0      }: ["data", term]
            { term >= 2^25  }: ["data", term]
            {               }: ["int", term]
        { term.type == "string"   }: ["data", term.data]
        { term.type == "data"     }: ["data", term.data]
        { term.type == "function" }: ["bind", term.function]
        { term.type == "system"   }: ["system", term.name]
        { term.type == "assign"   }: emit(term.value) + ["store", term.to.at - 1]
        { term.type == "vset"     }:
            { term.target.type == "env" }: emit(term.value) + ["evstore", term.target.up - 1, term.target.at - 1]
            {                           }: emit(term.value) + ["vstore", term.target.at - 1]
        { term.type == "multiassign" }:
            v = emit(term.value)
            ls = term.locals.map(l, n ->
                { isNumber(l)     }: ["rstore", n - 1, l - 1]
                { l.type == "env" }: ["evrstore", n - 1, l.up - 1, l.at - 1]
                {                 }: ["vrstore", n - 1, l.at - 1]
            ).flatten
            as = term.assigns.filter.map(a -> emit(a)).flatten
            v + ls + as
        { term.type == "field" }:
            ["mcall", term?pos, 0, "this", "data", term.name, "invoke", term?pos]
        { term.type == "call" }:
            target = emit(term.target)
            args = (term?args or []).map(arg -> emit(arg))
            if term?block:
                names = term.names.add("block")
                args = args.add(emit(term.block))
                return ["fcalln", term?pos, args.size, {ns=names}] + target + args + ["invoke", term?pos]
            if try(term.names.filter.size > 0):
                return ["fcalln", term?pos, args.size, {ns=term.names}] + target + args + ["invoke", term?pos]
            ["fcall", term?pos, args.size] + target + args + ["invoke", term?pos]
        { term.type == "method" or term.type == "safemethod" }:
            target = emit(term.target)
            args = (term?args or []).map(arg -> emit(arg))
            s = bool(term.type == "safemethod", "s", "")
            if term?block:
                names = term.names.add("block")
                args = args.add(emit(term.block))
                return ["mcalln$s", term?pos, args.size, {ns=names}] + target + ["data", term.method] + args + ["invoke", term?pos]
            if try(term.names.filter.size > 0):
                return ["mcalln$s", term?pos, args.size, {ns=term.names}] + target + ["data", term.method] + args + ["invoke", term?pos]
            ["mcall$s", term?pos, args.size] + target + ["data", term.method] + args + ["invoke", term?pos]
        { term.type == "async" }:
            body = emit(term.body)
            ["fcall", term?pos, 1, "global", term?pos, "_Task_new", body, "invoke", term?pos]
        { term.type == "not" }:
            rhs = emit(term.rhs)
            ["fcall", term?pos, 1, "global", term?pos, "not", rhs, "invoke", term?pos]
        { term.type == "~" }:
            rhs = emit(term.rhs)
            ["fcall", term?pos, 1, "global", term?pos, "bnot", rhs, "invoke", term?pos]
        { term.type == "-" }:
            rhs = emit(term.rhs)
            ["fcall", term?pos, 1, "global", term?pos, "neg", rhs, "invoke", term?pos]
        { term.type == "op"  }:
            lhs = emit(term.lhs)
            rhs = emit(term.rhs)
            ["fcall", term?pos, 2, "global", term?pos, opname(term.op), lhs, rhs, "invoke", term?pos]
        { term.type == "guards" }:
            term.guards.map(term ->
                [emit(term.cond), "ccall", term?pos, 0, emit(term.block), "invoke", term?pos]
            ).flatten + ["cerr"]
        { term.type == "local"  }:
            { term?var }: ["vget", term.at - 1]
            {          }: ["local", term.at - 1]
        { term.type == "arg"    }: ["arg", term.at - 1]
        { term.type == "env"    }:
            { term?var }: ["evget", term.up - 1, term.at - 1]
            {          }: ["env", term.up - 1, term.at - 1]
        { term.type == "envarg" }: ["envarg", term.up - 1, term.at - 1]
        { term.type == "slotenv" }:
            { term.target.type == "env" }: ["evenv", term.target.up - 1, term.target.at - 1]
            {                           }: ["venv", term.target.at - 1]
        { term.type == "global" }: ["global", term?pos, term.name]
        { term.type == "args"   }: ["args"]
        { term.type == "envargs"}: ["envargs", term.up - 1]
        { term.type == "this"   }: ["this"]
        { term.type == "envthis"}: ["envthis", term.up - 1]
        { term.type == "list" }:
            elements = term.data.map(entry -> emit(entry))
            ["fcall", term?pos, elements.size, "global", term?pos, "__list"] + elements + ["invoke", term?pos]
        { term.type == "set" }:
            elements = term.data.map(entry -> emit(entry))
            ["fcall", term?pos, elements.size, "global", term?pos, "__set"] + elements + ["invoke", term?pos]
        { term.type == "object" }:
            fill = term.fill.map(e -> ["data", e[1]] + emit(e[2]))
            ["fcall", term?pos, 1 + fill.size * 2, "global", term?pos, "__object", "data", term.map.toObject] + fill + ["invoke", term?pos]
        { term.type == "map" }:
            # __map(key, value, ...): keys are values, not only names
            fill = term.fill.map(e -> ["data", e[1]] + emit(e[2]))
            ["fcall", term?pos, fill.size * 2, "global", term?pos, "__map"] + fill + ["invoke", term?pos]
        { term.type == "class" }:
            ["fcall", term?pos, 2, "global", term?pos, "_bless", emit(term.methods), emit(term.class), "invoke", term?pos]
        { }:
            print "ERROR"
            print repr(term)
            throw "unknown term $(term?type), $(repr term)"

    # an OP_STMT before each statement that came from the source (fn.stmts: [first, last] in fn.body),
    # so the VM knows where statements start (tracing, breakpoints); not before what the compiler adds
    emittop = fn, name ->
        stmts = fn?stmts
        code = fn.body.map(term, n ->
            if stmts and n >= stmts[1] and n <= stmts[2]: return ["stmt"] + emit(term)
            emit(term)
        ).flatten
        {{code},name=(fn?name or name or ""),locals=fn.locals,args=fn.args,pos=fn.pos,scope=fn?scope}

    parseemit = text, ast, linkframe ->
        ast = { ast }: ast
              {     }: parse(text)
        ast = lextop(Scope(null), ast, linkframe)
        # TODO wait until stable? as closing functions might produce new functions ...
        functions.each: fn, n -> if fn.open: closefn(n)
        functions.each: fn, n -> if fn.open: closefn(n)
        functions.each: fn, n -> if fn.open: closefn(n)
        #functions.each: fn, n -> print "fn $n:", repr(fn)
        #print "fn 0:", repr(ast)
        functions.each: fn, n -> functions[n] = emittop(fn.function, fn.name)
        main = emittop(ast, "<main>")
        return main, functions

    # cache the position to line information for a little bit
    lines = (
        var $at = 0
        lines = List.mutable
        loop:
            $at = text.find('\n', $at + 1)
            if not $at:
                lines.add(text.size)
                break
            if $at: lines.add($at)
        lines.toList
    )

    lineFromPos = pos ->
        var $min = 1
        var $max = lines.size
        while $min < $max:
            mid = ($min + $max) // 2
            { lines[mid] < pos }: $min = mid + 1
            {                  }: $max = mid
        return $min, pos - $min

    # the key of a value in dataIndex: values that are == but of another type, like 1 and 1.0 or
    # 99 and 'c', are different data
    dataKey = v ->
        { isDecimal(v) }: ["Decimal", v.toString] # 0.5 and 0.50 are == but print differently
        { isList(v)   }: ["List"] + v.map(x -> dataKey(x))
        { isObject(v) }: ["Object"] + Object.keys(v).sort.map(k -> [k, dataKey(Object.get(v, k))])
        {             }: [_type_name(v), v]
    builder_new = functions -> {
        functions = functions
        datas = List.mutable
        dataIndex = Map.mutable
        globals = List.mutable
        globalsIndex = Map.mutable
        functions = Map.mutable
        data = v, code ->
            if not code and not isFloat(v) and not isDecimal(v):
                ref = encodeLiteral v
                if ref: return ref
            key = dataKey(v)
            ref = this.dataIndex[key]
            if ref: return ref
            bin = { isList(v)   }: encodeList(v.map(v -> this.data(v)))
                  # keys sorted: an Object keeps the order it was made in, here a MutableMap's, which
                  # differs between VMs; sorted, any VM writes the same bytes
                  { isObject(v) }: encodeMap(Object.keys(v).sort.map(k -> [this.data(k), this.data(Object.get(v, k))]).flatten)
                  { isString(v) }: encodeString(v)
                  { isFloat(v)  }: encodeFloat(v)
                  { isDecimal(v) }: encodeDecimal(v)
                  { isNumber(v) }: encodeNumber(v)
                  {             }: Error("don't know how to encode: $(repr(v))").throw
            _, at = this.datas.add(bin)
            #print "data", at, repr(v)
            this.dataIndex[key] = encodeInt(at - 1)
        global = v ->
            assert isString(v)
            ref = this.globalsIndex[v]
            if ref: return ref
            ref = this.data(v)
            _, at = this.globals.add(ref)
            this.globalsIndex[v] = encodeInt(at - 1)
        function = name, code, locals, argspecs, debuginfo, scope ->
            code = code.add("end")
            #print "code:", name, debuginfo.line, repr(code)[:20]
            bin = writeCode(this, {{name, locals, argspecs, code, debuginfo}}, scope)
            _, at = this.datas.add(bin)
            #print "function", at, name
            this.functions[name] = encodeInt(at - 1)
        code = v ->
            fn = functions[v]
            # offset is where the function starts in the source, so it can be found (_module_code_at)
            return this.function(fn.name, fn.code, fn.locals, fn.args, {line=lineFromPos(fn.pos),text="",offset=fn.pos or 0,pos=[]}, fn?scope)
        create = ->
            buf = Buffer.new
            buf.write("tl01")
            buf.write(encodeInt(this.datas.size + 1))
            this.datas[:-2].each: v -> buf.write(v)
            buf.write(encodeList(this.globals)) # then globals
            buf.write(this.datas[-1]) # then main
            return buf
    }

    compilemain = main, function ->
        name = main?name or "<main>"
        locals = main?locals or []
        argspec = main?args or []
        text = main?text or ""
        pos = main?pos or []

        builder = builder_new(functions)
        builder.function(name, main.code, locals, argspec, {line=lineFromPos(main.pos),text=text,offset=0,pos=[],lines=lines}, main?scope)
        builder.create

    main, functions2 = parseemit(text, ast, args.get("link", null))
    buf = compilemain(main, functions2)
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
    m = _Module_new(bytes, args["name"] or "")

    envs = args[2:]
    m = { envs.size > 0 }: links = _module_links(m).map(name -> name_from(envs, name))
                           _module_link(m, links)
        {               }: m

    #print "loaded", args["name"], "took", (time() - start).round, "seconds"
    Module(m)

_parse = text -> parse(text)

{ parse=_parse, { compile, load }, unknown = (-> _unknown())}

