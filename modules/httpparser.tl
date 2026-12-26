# http request and url parser
DEBUG=false
trace = in, &msg -> if DEBUG: print in.pos, msg()

lower = "abcdefghijklmnopqrstuvwxyz"
upper = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
numbers = "0123456789"

# TODO should be a class/object but class needs constructor and constructor needs class ...
input = text, pos, value -> {
        text= text
        pos= pos
        value= value
        item= text.code(pos) or null # past the end: nothing
        end= -> this.pos > this.text.size
        set= val -> input(this.text, this.pos, val)
        do= block -> this.set(block(this.value))
        next= val -> input(this.text, this.pos + 1, val)
        error= val -> throw this.set(val)
    }
rule = fn -> fn = args["block"] or fn; (a1, a2, a3, a4 -> (in -> in = args["block"] or in; fn(in, a1, a2, a3, a4)))

parse = parser, text ->
    out = (
        catch: e -> throw "syntax error"
        parser(input(text, 1, null))
    )
    if not out.end: throw "expected end of input"
    return out.value

pOptional = rule(in, parser ->
    trace(in, "pOptional")
    catch: e -> trace(in, "ERROR: $e"); return in.set(null)
    in = parser(in)
)
_pmany = in, parser, res ->
    trace(in, "_pmany")
    catch: e -> trace(in, "ERROR: $e"); return in.set(res)
    in = parser(in)
    goto _pmany(in, parser, res.add(in.value))

pMany = rule(in, parser ->
    trace(in, "pMany")
    _pmany(in, parser, [])
)
pManyOne = rule(in, parser ->
    trace(in, "pManyOne")
    in = parser(in)
    _pmany(in, parser, [in.value])
)
pChar = rule(in, ch ->
    trace(in, "pChar: $(in.item.toChar) == $(ch.toChar)")
    if in.item == ch: return in.next(ch)
    in.error(ch.toChar)
)
pChars = rule(in, chars ->
    trace(in, "pChars: $(in.item.toChar) in $(chars)")
    if chars.find(in.item.toChar): return in.next(in.item)
    in.error(chars)
)
pNotChars = rule(in, chars ->
    trace(in, "pNotChars: $(in.item.toChar) not in $(chars)")
    if chars.find(in.item.toChar): return in.error("not $chars")
    in.next(in.item)
)
pText = rule(in, text ->
    trace(in, "pText: $(text)")
    if in.text.startsWith(text, in.pos): return input(in.text, in.pos + text.size, text)
    in.error(text)
)

# URL PARSING
parseType = in ->
    type = pManyOne(pNotChars(":/?# \n\r"))(in).do: v -> v.toChar
    pChar(":".code)(type).set(type.value)

parseHost = in ->
    in = pOptional(pText("//"))(in)
    if not in.value:
        # TODO this is cheating ... just a bit ...
        colon = in.text.find(":", in.pos)
        slash = in.text.find("/", in.pos)
        if not colon: return in
        if slash and slash > colon: return in
    # ipv6 like http://[::ffff:173.16.102.117]:8080/ ...
    bracket = in.text.find("[", in.pos)
    slash = in.text.find("/", in.pos)
    if bracket and (not slash or bracket < slash):
        in = pManyOne(pNotChars("]?/#;& \t\n\r"))(in).do(v -> v.toChar[2:])
        return pOptional(pChar("]".code))(in).set(in.value)
    host = pManyOne(pNotChars(":/?#;& \t\n\r"))(in).do: v -> v.toChar

parsePort = in ->
    in = pChar(":".code)(in)
    port = pMany(pChars(numbers))(in).do: v -> Number(v.toChar)

parsePath = in ->
    path = pMany(pNotChars("?# \t\n\r"))(in).do: v -> v.toChar
    text = path.value
    if text.size == 0: return path.set("/")
    if text[1] != "/": return path.set("/$(text)")
    return path

parseRequestPath = in ->
    path = pMany(pNotChars("# \t\n\r"))(in).do: v -> v.toChar
    text = path.value
    if text.size == 0: return path.set("/")
    if text[1] != "/": return path.set("/$(text)")
    return path

parseQueryKeyVal = in ->
    key = pManyOne(pNotChars("=&# \t\n\r"))(in).do: v -> _urldecode(v.toChar)
    eq = pOptional(pChar("=".code))(key)
    val = pMany(pNotChars("&# \t\n\r"))(eq).do: v -> _urldecode(v.toChar)
    am = pOptional(pChar("&".code))(val)
    am.set({k=key.value,v=val.value})

parseQuery = in ->
    in = pChar("?".code)(in)
    keyval = pMany(parseQueryKeyVal)(in)
    map = Map.mutable
    keyval.value.each: o -> map.set(o.k, o.v)
    keyval.set(map)

parseFragment = in ->
    in = pChar("#".code)(in)
    fragment = pMany(pNotChars(" \r\n\t"))(in).do: v -> v.toChar

parseUrl = in ->
    trace(in, "parseUrl")
    type = pOptional(parseType)(in)
    trace(type, "TYPE: $(type.value)")
    host = pOptional(parseHost)(type)
    port = pOptional(parsePort)(host)
    path = parsePath(port)
    reqpath = parseRequestPath(port) # not a mistake!
    query = pOptional(parseQuery)(path)
    fragment = pOptional(parseFragment)(query)
    fragment.set({
        type= type.value
        host= host.value
        port= port.value
        request= reqpath.value
        fragment= fragment.value
        path= path.value
        query= query.value
    })

parseSpaces = in ->
    pManyOne(pChars("\t "))(in)

parseNewline = in ->
    trace(in, "parseNewline")
    try: return pText("\r\n")(in)
    try: return pText("\n\r")(in)
    try: return pText("\n")(in)
    pText("\r")(in)

# the rest of the line, at once as it can be long
parseLine = in ->
    past = in.text.size + 1
    end = min(in.text.find("\r", in.pos) or past, in.text.find("\n", in.pos) or past)
    if end == in.pos: return in.set("")
    input(in.text, end, in.text[in.pos:end - 1])

parseHeader = in ->
    trace(in, "parseHeader")
    key = pManyOne(pNotChars(":\r\n"))(in).do: v -> v.toChar
    colon = pChar(":".code)(key)
    sp = pOptional(parseSpaces)(colon)
    value = parseLine(sp)
    nl = parseNewline(value)
    trace(nl, "KEY: $(key.value) VALUE: $(value.value)")
    nl.set({
        key= key.value
        value= value.value
    })

createmap = ls ->
    map = Map.mutable
    # the last one counts, but lengths that differ are joined, which is no number: the other side could take
    # another one than we do
    var length = null
    ls.each: e ->
        { e.key.lower != "content-length" }: map[e.key] = e.value
        { length == null                  }: length = e.key; map[length] = e.value
        { map[length] != e.value          }: map[length] = map[length] + ", " + e.value
    return map

# not with the rules above, a form can be large
parseFormData = text ->
    map = Map.mutable
    text.split("&").each: pair ->
        eq = pair.find("=") or pair.size + 1
        if eq > 1: map[_urldecode(pair[:eq - 1])] = _urldecode(pair[eq + 1:])
    map

parseHttpRequest = in ->
    method = pManyOne(pChars(upper))(in).do: v -> v.toChar
    trace(method, "METHOD: $(method.value)")
    sp = parseSpaces(method)
    url = parseUrl(sp)
    sp = parseSpaces(url)
    http = pText("HTTP/1.")(sp)
    trace(http, "HTTP: $(http.value)")
    version = pChars(numbers)(http).do: v -> "1.$(v.toChar)"
    nl = parseNewline(version)
    headers = pMany(parseHeader)(nl)
    nl = parseNewline(headers)
    nl.set({
        method= method.value
        url= url.value
        version= version.value
        headers= createmap(headers.value)
    })

parseHttpResponse = in ->
    http = pMany(pNotChars(" \r\n"))(in)
    sp = pOptional(parseSpaces)(http)
    status = pMany(pChars(numbers))(sp).do: v -> Number(v.toChar)
    line = pMany(pNotChars("\r\n"))(status)
    nl = parseNewline(line)
    headers = pMany(parseHeader)(nl)
    nl = parseNewline(headers)
    nl.set({
        status= status.value
        headers= createmap(headers.value)
    })

test "should parse urls":
    assert parse(parseUrl, "http://www.google.com/search?q=test").query["q"] == "test"


{
    request= text -> parse(parseHttpRequest, text)
    response= text -> parse(parseHttpResponse, text)
    formdata = parseFormData
    url= text -> parse(parseUrl, text)
}

