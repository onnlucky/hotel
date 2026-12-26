# Late links, for code that is compiled a statement at a time: in the live editor and the repl.
#
# In a file a function sees the names defined after it, up to where it is first used: only then the
# compiler closes it (see ScopeClass.ref in modules/compiler.tl). Compiled a statement at a time a
# name defined below is a global that is not there (or another one, as `gcd`). So a statement that
# defines one function or class stays open here until a later one uses it, and the links of its module
# get the values of the names defined in between. The names of vars are left out: a link holds a value.

NO_NAMES = [=]

# the name a parsed statement defines, when that is all it does and it is a function or class, or null
definedName = ast ->
    stm = { ast.body.size == 1 }: ast.body[1]
          {                    }: null
    { isObject(stm) and stm?type == "assign" and stm.to.type == "local" and (stm.value?type == "function" or stm.value?type == "class") }: stm.to.name
    {}: null

# compile a statement on top of the frame prev and load it; name is its definedName, module the name
# of its module, lookup(name) gives a global or undefined, forward has names defined below it that it
# sees; place gets where an error of the compiler is (see compile). Gives the module as compiler.load does, and its link:
# {name, id, module, links, known, uses, forward, used}: id is the name of the module, known what its
# links are without the names defined below, uses all names it reads, used whether it was used (keep)
load = text, ast, name, prev, module, lookup, forward(=NO_NAMES), place(=null) ->
    uses = Set.mutable
    buf = compiler.compile(text, ast, buffer=true, link=prev, used=uses, place=place)
    known = Map.mutable
    linkOf = n ->
        v = lookup(n)
        if isDefined(v): known[n] = v
        { forward.has(n) }: forward[n]
        {                }: v
    loaded = compiler.load(buf, name=module, link=prev, linkOf)
    links = loaded.links
    return loaded, {name=name, id=module, module=loaded.module, links=links, known=known.toMap, uses=uses.toSet | links.toSet, forward=forward, used=false}

relink = d ->
    _env["_module_link"](d.module, d.links.map(n ->
        { d.forward.has(n) }: d.forward[n]
        { d.known.has(n)   }: d.known[n]
        {                  }: compiler.unknown()
    ).toList)

# the names a statement added to the frame before it, with their values; none when there is no frame
# (the first statement failed: it has what was before it)
newNames = frame, prev ->
    if not isFrame(frame): return NO_NAMES
    names = Map.mutable
    var $i = { isFrame(prev) }: prev.size
             {               }: 0
    while $i < frame.size:
        $i += 1
        v, name, type = frame.get($i)
        if name and type != "var" and isDefined(v): names[toString(name)] = v
    names.toMap

# The definitions that are open. With keep a used one still gets the names it did not find: in the
# repl one calls a function, sees what is not known, and defines that. (keep has no default:
# `latelink.Links()` is `latelink.Links`, the class.)
class Links(keep):
    open = Map.mutable                 # name -> link
    wanted = Map.mutable: Set.mutable  # name -> the definitions with that in their links (also closed ones)

    # a statement is about to run (or ran): close what it uses, and what that uses; gives those closed
    use = link ->
        closed = List.mutable
        if link.name: return []
        todo = List.mutable
        todo.addAll(link.uses.toList)
        while todo.size > 0 and open.size > 0:
            d = open.get(todo.pop, null)
            if not d or d.used: continue
            { keep }: open[d.name] = Object.set(d, {used=true})
            {      }: open.del(d.name)
            closed.add(d)
            todo.addAll(d.uses.toList)
            todo.addAll(d.forward.keys.toList)
        closed.toList

    # a statement ran: open definitions see the names it added to the frame prev. Gives what undo
    # needs: {names, relinked (those that got a name, as they were), replaced, opened (its own name)}
    define = link, frame, prev ->
        names = newNames(frame, prev)
        relinked = List.mutable
        names.each: n, v ->
            if not wanted.has(n): continue
            wanted[n].each: name ->
                d = open.get(name, null)
                if not d or not d.links.has(n): continue
                if d.used and (d.known.has(n) or d.forward.has(n)): continue
                relinked.add(d)
                open[name] = Object.set(d, {forward=d.forward.set(n, v)})
                relink(open[name])
        opened = { link.name and names.has(link.name) }: link.name
                 {                                    }: null
        replaced = opened and open.get(opened, null)
        if opened:
            open[opened] = link
            link.links.each: n -> wanted[n].add(opened)
        {names=names, relinked=relinked.toList, replaced=replaced, opened=opened}

    # undo what the last define did, closed is what use gave before it
    undo = done, closed ->
        if done.opened: open.del(done.opened)
        if done.replaced: open[done.opened] = done.replaced
        done.relinked.reverse.each: d -> open[d.name] = d; relink(d)
        closed.each: d -> open[d.name] = d

# a global, or a module, which this loads; undefined when there is none
globalOf = name ->
    v = _env[name]
    if isDefined(v): return v
    catch: e ->
        if isObject(e) and try(e.msg.startsWith("'$name' is not known"), false): return undefined
        throw e
    name.eval

# A repl: run(code) runs it on top of what ran before, and gives its value and frame. extern has more
# names for it (an object or map)
class Session(extern):
    links = Links(true)
    lookup = name ->
        v = { isObject(extern) }: Object.get(extern, name)
            {                  }: extern[name]
        if isDefined(v): return v
        globalOf(name)
    run = code, prev ->
        ast = compiler.parse(code)
        loaded, link = load(code, ast, definedName(ast), prev, "<eval>", n -> lookup(n))
        frame = loaded.frame(link=prev)
        links.use(link)
        res = frame.run
        links.define(link, frame, prev)
        return res, frame

{{ load, definedName, Links, Session, NO_NAMES }}
