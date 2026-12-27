# The files the live editor shows and saves: those in one directory, the root. A path is relative to it,
# with a / between its parts and none at the start; "" is the root itself.
# The page has a counterpart per kind of store (see "where files are kept" in editor.js): this one is behind
# /files/... of `tl --editor`, the other is a WebDAV server.
#
# Every text read has a version, a hash of what is in the file (mtime is in whole seconds, two saves in one second
# would look the same). A write says which version it changes, and does nothing when the file is another by now.

# directories that are not listed
SKIP_DIRS = [|".git", ".hg", ".svn", "node_modules"|]
MAX_TEXT = 5_000_000 # bytes, larger files are not opened

partsOf = path -> path.split("/", keepempty=false)
# a path without . and .. and double slashes
clean = path ->
    out = List.mutable
    partsOf(path).each: p ->
        { p == "."  }: null
        { p == ".." }: out.pop if out.size > 0
        {           }: out.add(p)
    { path.startsWith("/") }: "/" + out.join("/")
    {                      }: out.join("/")

versionOf = bytes -> crypto.sha256(bytes).toHex

class Store(root):
    # where a path of the page is, never above the root
    full = path ->
        if not isString(path): throw "no path"
        if path.startsWith("/") or partsOf(path).any(p -> p == ".."): throw "'$path' is not in this directory"
        { path == "" }: root
        {            }: "$root/$path"
    # the path of the page for an absolute one, or null when it is not in the root
    relative = file ->
        { file.startsWith("$root/") }: file[root.size + 2:]
        {                           }: null

    list = req ->
        dir = full(req.path)
        names = List.mutable
        io.Dir(dir).each: n -> if n != "." and n != "..": names.add(n)
        entries = names.sort.map: n ->
            stat = _Path_stat("$dir/$n")
            isDir = stat.mode & _Stat_IFMT == _Stat_IFDIR
            if isDir and SKIP_DIRS.has(n): continue
            {name=n, dir=isDir, size=stat.size}
        {entries=entries.toList}

    contents = path ->
        file = full(path)
        if not io.Path(file).isFile: return null
        io.File(file).read or Bytes()

    # {text, version}, or {binary} for what is no text (saving that as text would damage it), or {missing}
    read = req ->
        bytes = contents(req.path)
        if bytes == null: return {missing=true}
        if bytes.size > MAX_TEXT: return {binary="too large to edit ($(bytes.size) bytes)"}
        text = String(bytes)
        if bytes.find(0) or text.toBytes != bytes: return {binary="not a text file"}
        {text=text, version=versionOf(bytes)}

    # the versions of several files, null for one that is not there
    versions = req -> {versions=req.paths.map(p ->
        bytes = contents(p)
        bytes != null and versionOf(bytes) or null).toList}

    # version: the one the text was read as, null for a new file; with force it is replaced whatever it is
    write = req ->
        bytes = req.text.toBytes
        had = contents(req.path)
        now = { had == null }: null
              {             }: versionOf(had)
        if not (req?force or false) and now != req.version and now != versionOf(bytes): return {conflict=true, version=now}
        io.File(full(req.path)).write(bytes)
        {version=versionOf(bytes)}

    mkdir = req ->
        io.mkdir(full(req.path))
        {ok=true}

    rename = req ->
        to = full(req.to)
        if req.path == "" or req.to == "": throw "cannot rename this directory"
        if io.Path(to).exists: throw "$(req.to) already exists"
        _io_rename(full(req.path), to)
        {ok=true}

    # a file, or a directory that is empty
    delete = req ->
        if req.path == "": throw "cannot delete this directory"
        p = io.Path(full(req.path))
        if p.isDir: p.delete
        else: p.unlink
        {ok=true}

# the answer to a request /files/<what>, {error} when it failed, null for one it does not know
answer = store, what, req ->
    catch: e -> return {error=try(e.msg, toString(e))}
    { what == "list"     }: store.list(req)
    { what == "read"     }: store.read(req)
    { what == "versions" }: store.versions(req)
    { what == "write"    }: store.write(req)
    { what == "mkdir"    }: store.mkdir(req)
    { what == "rename"   }: store.rename(req)
    { what == "delete"   }: store.delete(req)
    {                    }: null

{{ Store, answer, clean }}
