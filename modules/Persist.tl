#. module: objects and lists that keep their contents in a file; made with `Persist.new(filename)`

VERSION = 1
# the first line of the file
HEADER = "{persist=true,version=$VERSION}\n"

#. new(filename): open the store in a file, or make it; each change is written to the file right away
#. a line that cannot be read, as a crash can leave behind, is skipped with a warning; you can repair it by hand
#. a file that does not start as a store does throws, and is not changed
#. `store.Object.get(name)` and `store.List.get(name)` give what is stored under a name, or a new one
#. > store = Persist.new("data.txt"); user = store.Object.get("user"); user.visits = 1
new = name ->
    fd = io.File(name).open(create=true)
    ids = Map.mutable

    # does the file end in a whole line; not when the program that wrote it was cut off, or after a write that failed
    # or is still going on. Then what is written next starts a line of its own (an empty one does no harm)
    var whole = true
    record = cmd ->
        start = { whole }: ""
                {       }: "\n"
        whole = false
        fd.write(start, _to_repr(cmd), "\n")
        whole = true

    PersistObjectClass = {
        _name = "PersistObjectClass"

        _set = k, v -> this._back.set(k, v); record {set=true,id=this._id,k=k,v=v}; return v
        _get = -> this._back.get(args.msg)
    }

    PersistListClass = {
        _name = "PersistListClass"

        add = v -> _, i = this._back.add(v); record {set=true,id=this._id,k=i,v=v}; return i
        set = i, v -> this._back.set(i, v); record {set=true,id=this._id,k=i,v=v}; return v
        remove = at -> r = this._back.remove(at); record {del=true,id=this._id,k=at}; return r

        # notice these are "delegates" to the _black-ing store
        size= -> this._back.size
        get = i -> this._back.get(i)
        each= fn -> this._back.each(args["block"] or fn)
        find= fn -> this._back.find(args["block"] or fn)
        map= fn -> this._back.map(args["block"] or fn)
    }

    genid = ->
        loop:
            id = random(1_000_000_000)
            if not ids.has(id): return id

    object_new = id, silent ->
        id = id or genid()
        if not silent: record {new="Object", id=id}
        res = {_id=id, _back=Map.mutable, class=PersistObjectClass}
        ids.set(id, res)

    list_new = id, silent ->
        id = id or genid()
        if not silent: record {new="List", id=id}
        res = {_id=id, _back=List.mutable, class=PersistListClass}
        ids.set(id, res)

    revive = v ->
        if isObject(v):
            if try(v.class._name) == "PersistObjectClass": return ids[v._id]
            if try(v.class._name) == "PersistListClass": return ids[v._id]
        return v

    replay = cmd ->
        { cmd?new == "Object" }: object_new(cmd.id, true)
        { cmd?new == "List"   }: list_new(cmd.id, true)
        { cmd?set             }: ids[cmd.id]._back.set(cmd.k, revive(cmd.v))
        { cmd?del             }: ids[cmd.id]._back.remove(cmd.k)
        {                     }: Error("unknown command: $(repr cmd)").throw

    # what a line says; throws when there is anything else on it
    parse = line ->
        buf = Buffer.new(line)
        cmd = _from_repr(buf)
        assert buf.readString.trim == ""
        cmd

    # the next line, or null; the last one counts too when only its new line is missing
    nextLine = ->
        at = fd.find("\n")
        line = fd.read(at or fd.size)
        if not line or line.size == 0: return null
        whole = at != null
        line

    checkHeader = line ->
        header = try(parse(line), null)
        if not isObject(header) or not header?persist:
            Error("'$name' is not a Persist store: its first line is not $(HEADER.trim)").throw
        if header?version != VERSION:
            Error("'$name' is a Persist store of version $(header?version), this can read version $VERSION").throw

    (
        catch: e -> try(fd.close, null); throw e
        var line = nextLine()
        { line }: checkHeader(line)
        {      }: fd.write(HEADER)
        var n = 1
        var skipped = 0
        var first = null
        while (line = nextLine()):
            n += 1
            if line == Bytes("\n"): continue
            if try((replay(parse(line)); true), false): continue
            skipped += 1
            if skipped == 1: first = "$name:$n: $(repr(String(line).trim[:60]))"
        if skipped > 0:
            more = { skipped > 1 }: ", and $(skipped - 1) more"
                   {             }: ""
            log.warning("skipped a line that cannot be read, $first$more")
    )

    return {
        close = -> ids.clear; fd.close
        Object = {
            new = from ->
                object = object_new()
                if from: Map(from).each: k, v -> object._set(k, v)
                return object
            get = name ->
                object = ids[name]
                if object:
                    if object.class != PersistObjectClass: Error("item with '$name' is not an object").throw
                    return object
                object_new(name)
        }

        List = {
            new= from ->
                list = list_new()
                if from: from.each: e -> list.add(e)
                return list
            get= name ->
                list = ids[name]
                if list:
                    if list.class != PersistListClass: Error("item with '$name' is not a list")
                    return list
                list_new(name)
        }
        (#
        Var= {
            new= -> var_new()
            get= (name ->
                var = ids[name]
                if var:
                    if var.class != PersistVarClass: throw "TypeError"
                    return var
                var_new(name)
            )
        }
        #)
    }
{{ new }}

