
# the couchdb module, against a server that does just enough of CouchDB: one database "db"

docs = Map.mutable
var rev = 0
var done = false
srv = http.Server.new(null, host="127.0.0.1")
answer = conn ->
    method = conn.method
    path = conn.url.path
    key = path[5:]
    say = v ->
        conn.setHeader("Content-Type", "application/json")
        conn.write(json.toString(v))
    if path == "/db/_changes":
        conn.write("\n")
        conn.flush
        while not done: Task.sleep(0.05)
        return
    if path == "/db/" and method != "POST": return say({ok=true})
    if path == "/db/_all_docs": return say({total_rows=docs.size, rows=docs.values.toList.map(d -> {doc=d})})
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

done = true
db.close
serving.abort
srv.close
