
# the couchdb module, against a server that does just enough of CouchDB: the databases "db" and "other"

docs = Map.mutable
others = Map.mutable
# what each database still has to tell on its _changes
news = ["db"=List.mutable, "other"=List.mutable]
seenPaths = List.mutable
var rev = 0
var done = false
srv = http.Server.new(null, host="127.0.0.1")
answer = conn ->
    method = conn.method
    path = conn.url.path
    seenPaths.add([method, path, conn.url.query])
    name = path.split("/")[2]
    docs = { name == "other" }: others
           {                 }: docs
    key = _urldecode(path[name.size + 3:])
    say = v ->
        conn.setHeader("Content-Type", "application/json")
        conn.write(json.toString(v))
    if path == "/$name/_changes":
        conn.write("\n")
        conn.flush
        while not done:
            while not news[name].isEmpty:
                conn.write(json.toString(news[name].remove(1)), "\n")
                conn.flush
            Task.sleep(0.01)
        return
    if path == "/$name/" and method != "POST": return say({ok=true})
    if path == "/$name/_all_docs": return say({total_rows=docs.size, rows=docs.values.toList.map(d -> {doc=d})})
    if method == "GET":
        if docs.has(key): return say(docs[key])
        conn.status = 404
        return say({error="not_found"})
    rev += 1
    id = { method == "POST" }: "new$rev"
         {                  }: key
    if method == "DELETE": docs.del(id)
    if method != "DELETE":
        body = conn.body
        data = { isObject(body) }: body
               {                }: json.parse(String(body))
        docs[id] = Object.set(data, {_id=id, _rev="$rev"})
    say({ok=true, id=id, rev="$rev"})
serving = !srv.serve(conn -> answer(conn))

db = couchdb.open("db", "127.0.0.1", srv.port)

test "get, create and change a document":
    assert db.get("a") == null
    doc = db.get("a", create={seen=1})
    assert doc.seen == 1 and docs["a"].seen == 1
    doc.seen = 2
    assert docs["a"].seen == 2
    assert db.get("a", create=true).seen == 2

test "new":
    doc = db.new({x=1})
    assert docs[doc._id].x == 1
    assert db.size == 2 and db.toList.size == 2

test "del takes a document or its key":
    db.del(db.get("a"))
    assert not docs.has("a")
    db.del(docs.keys.first)
    assert docs.isEmpty
    assert try((db.del(5); "deleted"), "threw") == "threw"

test "document keys and database names are URL-encoded to prevent path traversal":
    seenPaths.clear
    assert db.get("../otherdb/secret") == null
    db.del("../otherdb")
    doc = db.get("a/b?c=1#d", create={v=7})
    assert doc and doc.v == 7
    doc.v = 8
    assert docs["a/b?c=1#d"].v == 8
    db.del(doc)
    # every request must stay strictly under /db/<encoded-single-segment> with no raw '..' or extra '/'
    seenPaths.each: entry ->
        method, path, query = entry[1], entry[2], entry[3]
        if path == "/db/_changes": continue
        assert path.startsWith("/db/"), "path escaped /db/: $path"
        seg = path[5:]
        assert not seg.find("/"), "unencoded slash in document path: $path"
        assert not (query or "").find("c=1"), "unencoded query injection in key: $path?$query"

other = couchdb.open("other", "127.0.0.1", srv.port)

# a change by another program, which the server tells about
changeOutside = name, all, id, data ->
    rev += 1
    all[id] = Object.set(data, {_id=id, _rev="$rev"})
    news[name].add({id=id, changes=[{rev="$rev"}]})

waitFor = &ready ->
    200.times:
        if ready(): return true
        Task.sleep(0.01)
    false

test "two databases with a document of the same name":
    a = db.get("settings", create={who="db", color="blue"})
    b = other.get("settings", create={who="other", color="red"})
    assert a.who == "db" and b.who == "other"
    assert other.get("settings").who == "other" and db.toList.size == 1
    b.color = "green"
    assert others["settings"].color == "green" and docs["settings"].color == "blue"
    assert a.color == "blue"
    other.with: b.color = "white"
    assert others["settings"].color == "white" and docs["settings"].color == "blue"
    other.del(b)
    assert not others.has("settings") and docs.has("settings")
    assert a.who == "db"
    db.del(a)

test "a change in one database leaves the documents of another alone":
    a = db.get("settings", create={who="db", color="blue"})
    b = other.get("settings", create={who="other", color="red"})
    told = List.mutable
    db.onchange: told.add("db")
    other.onchange: told.add("other")
    changeOutside("other", others, "settings", {who="other", color="pink"})
    assert waitFor(told.size > 0)
    assert told.toList == ["other"]
    assert b.color == "pink" and b.who == "other"
    assert a.color == "blue" and a.who == "db"
    a.color = "black"
    assert docs["settings"].color == "black" and others["settings"].color == "pink"
    # while db is busy, the news of the other one waits for nobody
    db.with:
        changeOutside("other", others, "settings", {who="other", color="gray"})
        assert waitFor(b.color == "gray")
        a.color = "white"
    assert docs["settings"].color == "white" and a.who == "db"
    db.del(a)
    other.del(b)

done = true
db.close
other.close
serving.abort
srv.close
