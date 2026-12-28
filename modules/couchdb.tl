#. module: a client for the CouchDB database

# a simple couchdb implementation
# ```
# db = couchdb.open("dbname", "localhost", 5984)
# doc = db.get("mydata", create={exists=true,seen=0})
# assert doc.exists
# doc.seen += 1
# print doc.seen
# ```

DEBUG = false

enc = s -> _urlencode(toString(s))

query = base, url, data ->
    url = base + url
    body = { data }: json.toString(data)
           {      }: null
    method = args["method"] or "GET"
    if DEBUG: print ">", method, url, try(body[:50])
    data, res = http.send(method, url, body, contentType=args.get("contentType", null), accept="application/json")
    if DEBUG: print "<", res.status, repr(data)
    if res.status >= 300: return null, data, res.status
    return data

store = doc ->
    res = query(doc._db.base, "/", doc._back, method="POST", contentType="application/json")
    id = res.id
    assert id
    doc._db._docs[id] = doc
    doc._back["_id"] = id
    doc._back["_rev"] = res.rev

createDocument = db, key, data ->
    res, err = query(db.base, "/$(enc(key))", data, method="PUT", contentType="application/json")
    if err: return null
    id = res.id
    assert id == key
    Document(db, Object.set(data, {_id=key,_rev=res.rev}))

save = doc ->
    id = doc._id
    rev = doc._rev
    assert id and doc._db._docs[id]
    res = query(doc._db.base, "/$(enc(id))?rev=$(enc(rev))", doc._back, method="PUT")
    doc._back["_rev"] = res.rev

remove = doc ->
    id = doc._id
    rev = doc._rev
    res = query(doc._db.base, "/$(enc(id))?rev=$(enc(rev))", method="DELETE")
    # TODO check result
    doc._db._docs.del(id)
    doc._back.clear

DocumentClass = {
    _get = -> this._back.get(args.msg)
    _set = k, v ->
        if k == "_id" or k == "_rev": return v
        this._back.set(k, v)
        { _has_lock(this._db._changes) }: this._db._outs.add(this)
        {                              }: save(this)
        return v
}
Document = db, data ->
    id = data?_id
    if id: doc = db._docs[id]; if doc: return doc

    doc = {
        class = DocumentClass
        _db = db
        _back = Map.mutable(data)
    }
    { id                     }: db._docs[id] = doc
    { _has_lock(db._changes) }: db._outs.add(doc)
    {                        }: store(doc)
    return doc

isDocument = v -> isObject(v) and v isa DocumentClass

sync = db, aftercb ->
    docs, outs, changes = db._docs, db._outs, db._changes
    _with_lock(changes):
        outs.each: doc, n ->
            { doc._id }: save(doc)
            {         }: store(doc)
        outs.clear
        changes.each: change ->
            id = change.id
            rev = change.changes.first?rev
            doc = docs[id]
            if DEBUG: print "process changes>", doc?_rev, rev, doc?_rev == rev
            if not doc: continue
            if doc._rev == rev: continue
            # TODO older??
            data = query(db.base, "/$(enc(change.id))")
            if DEBUG: print "apply changes>", repr(data)
            doc._back.setAll(data)
        if DEBUG: print "SYNCED", changes.size, aftercb
        if changes.size > 0 and aftercb: aftercb()
        changes.clear

Database = dbname, host, port, create ->
    host = host or "localhost"
    port = Number(port) or 5984
    dbseg = enc(dbname)
    base = { host.startsWith("http:")  }: "$host/$dbseg"
           { host.startsWith("https:") }: "$host/$dbseg"
           {                           }: "http://$host:$port/$dbseg"
    if DEBUG: print "couchdb: $base"
    reply, err = query(base, "/", method=if(create, "PUT", "GET"))
    { reply?ok                     }: null
    { err?error == "file_exists"   }: null
    { not err                      }: null
    {                              }: Error(repr(reply or err)).throw

    var afterChangeHandler
    var synctask
    checkopen = -> if not synctask: Error("database is closed").throw
    db = {
        host = host
        port = port
        dbname = dbname
        base = base
        # its documents by id, weak, so we only ever have a single Document alive for each
        _docs = WeakValueMap.new
        # the documents to save when `with` is done, and the changes the server told about; changes is the lock of both
        _outs = IdentitySet.new
        _changes = List.mutable
        onchange = fn -> afterChangeHandler = args["block"] or fn
        new = data -> Document(this, data)
        size = -> query(base, "/_all_docs?limit=0").total_rows
        get = key ->
            checkopen()
            data, err = query(base, "/$(enc(key))")
            { data                     }: Document(this, data)
            { isObject(args["create"]) }: createDocument(this, key, args["create"])
            { args["create"]           }: createDocument(this, key, {})
            {                          }: null
        del = doc ->
            checkopen()
            { isString(doc)   }: query(base, "/$(enc(doc))", method="DELETE")
            { isDocument(doc) }: remove(doc)
            {                 }: Error("not a document or key: '$doc'").throw
            return
        each = fn ->
            checkopen()
            block = args["block"] or fn
            if not block: Error("each requires a block or function").throw
            data = query(base, "/_all_docs?include_docs=true")
            var n = 0
            loop:
                n += 1
                row = data.rows[n]
                if not row: return
                block(Document(this, row.doc), n)
        toList = ->
            checkopen()
            as = List.mutable
            this.each: d -> as.add(d)
            return as.toList
        with = fn ->
            checkopen()
            block = args["block"] or fn
            if not block: Error("with requires block or function").throw
            _with_lock(this._changes):
                block()
                sync(this)
        close = ->
            if not synctask: return
            synctask.abort
            synctask = null
        drop = ->
            checkopen()
            reply = query(base, "/", method="DELETE")
            this.close
    }

    synctask = !(
        catch: e -> print "changes>", toString(e)
        Task.current.background(true)
        stream, res = http.send("GET", "$(base)/_changes?feed=continuous&heartbeat=true&since=now", stream=true, accept="application/json")
        loop:
            line = stream.find("\n")
            line = stream.readString(line)
            if line.size <= 1: continue
            data = json.parse(line)
            if DEBUG: print "changes>", repr(data)
            db._changes.add(data)
            !sync(db, afterChangeHandler)
    )
    return db

#. open(name, host, port, create=false): connect to a database
#. [create] true to make it when it does not exist
open = name, host, port -> Database(name, host, port, args.get("create", null))
{{ open }}
