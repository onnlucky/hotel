# http request, response and url parser

HEADER_NAME = Regex("^[!#$%&'*+.^_`|~0-9a-zA-Z-]+$")
METHOD_RE = Regex("^[A-Z]+$")
STATUS_RE = Regex("^HTTP/[0-9]+\\.[0-9]+[ \t]+([0-9]{3})([ \t].*)?$")
SCHEME_RE = Regex("^([a-zA-Z][a-zA-Z0-9+.-]*)://")
PORT_RE = Regex("^[0-9]+$")

parseFormData = text ->
    map = Map.mutable
    if text.size == 0: return map
    text.split("&").each: pair ->
        eq = pair.find("=") or pair.size + 1
        if eq > 1: map[_urldecode(pair[:eq - 1])] = _urldecode(pair[eq + 1:])
    map

parseUrl = text ->
    if not isString(text) or text.size == 0: throw "syntax error"
    if text.find(" ") or text.find("\t") or text.find("\r") or text.find("\n") or text.find("\0"):
        throw "syntax error"

    hash = text.find("#")
    fragment = { hash }: text[hash + 1:]
               {      }: null
    rest = { not hash  }: text
           { hash == 1 }: ""
           {           }: text[:hash - 1]

    var type = null
    var host = null
    var port = null
    var tail = rest

    m = SCHEME_RE.match(tail)
    var hasAuthority = false
    if m:
        type = m[1]
        tail = tail[m.main.size + 1:]
        hasAuthority = true
    else:
        if tail.startsWith("//"):
            tail = tail[3:]
            hasAuthority = true

    if hasAuthority:
        s = tail.find("/")
        q = tail.find("?")
        end = { s and q }: min(s, q)
              { s       }: s
              { q       }: q
              {         }: tail.size + 1
        auth = { end == 1 }: ""
               {          }: tail[:end - 1]
        tail = { end > tail.size }: ""
               {                 }: tail[end:]
        if auth.size == 0: throw "syntax error"
        if auth.startsWith("["):
            close = auth.find("]")
            if not close or close <= 2: throw "syntax error"
            host = auth[2:close - 1]
            after = auth[close + 1:]
            if after.size > 0:
                if not after.startsWith(":"): throw "syntax error"
                p = after[2:]
                if p.size > 0:
                    if not PORT_RE.match(p): throw "syntax error"
                    port = Number(p)
        else:
            colon = auth.find(":")
            if colon:
                if colon == 1: throw "syntax error"
                host = auth[:colon - 1]
                p = auth[colon + 1:]
                if p.size > 0:
                    if not PORT_RE.match(p): throw "syntax error"
                    port = Number(p)
            else:
                host = auth

    reqpath = { tail.size == 0 }: "/"
              { tail[1] != "/" }: "/$tail"
              {                }: tail
    q = tail.find("?")
    rawPath = { not q  }: tail
              { q == 1 }: ""
              {        }: tail[:q - 1]
    path = { rawPath.size == 0 }: "/"
           { rawPath[1] != "/" }: "/$rawPath"
           {                   }: rawPath
    query = { q }: parseFormData(tail[q + 1:])
            {   }: null

    {
        type= type
        host= host
        port= port
        request= reqpath
        fragment= fragment
        path= path
        query= query
    }

parseHeaders = lines ->
    map = Map.mutable
    # differing Content-Length headers are joined so contentLength() rejects them;
    # duplicate or conflicting Transfer-Encoding headers are always joined so framing rejects them
    var clKey = null
    var teKey = null
    if lines.size > 3:
        lines[2:-3].each: line ->
            if line.find("\r") or line.find("\n"): throw "syntax error"
            colon = line.find(":")
            if not colon or colon == 1: throw "syntax error"
            key = line[:colon - 1]
            if not HEADER_NAME.match(key): throw "syntax error"
            var pos = colon + 1
            while pos <= line.size and (line[pos] == " " or line[pos] == "\t"): pos += 1
            val = { pos > line.size }: ""
                  {                 }: line[pos:]
            low = key.lower
            { low == "content-length" and clKey == null     }: clKey = key; map[clKey] = val
            { low == "content-length" and map[clKey] != val }: map[clKey] = map[clKey] + ", " + val
            { low == "content-length"                       }: null
            { low == "transfer-encoding" and teKey == null  }: teKey = key; map[teKey] = val
            { low == "transfer-encoding"                    }: map[teKey] = map[teKey] + ", " + val
            {                                               }: map[key] = val
    map

splitHead = text ->
    if not isString(text): throw "syntax error"
    lines = text.split("\r\n")
    if lines.size < 3 or lines[-1] != "" or lines[-2] != "": throw "syntax error"
    if lines[1].find("\r") or lines[1].find("\n"): throw "syntax error"
    lines

parseHttpRequest = text ->
    lines = splitHead(text)
    parts = lines[1].split(" ")
    if parts.size != 3: throw "syntax error"
    method = parts[1]
    if not METHOD_RE.match(method): throw "syntax error"
    url = parseUrl(parts[2])
    ver = parts[3]
    if not ver.startsWith("HTTP/1.") or ver.size != 8 or not PORT_RE.match(ver[8]): throw "syntax error"
    {
        method= method
        url= url
        version= "1." + ver[8]
        headers= parseHeaders(lines)
    }

parseHttpResponse = text ->
    lines = splitHead(text)
    m = STATUS_RE.match(lines[1])
    if not m: throw "syntax error"
    {
        status= Number(m[1])
        headers= parseHeaders(lines)
    }

test "should parse urls":
    assert parseUrl("http://www.google.com/search?q=test").query["q"] == "test"

{
    request= parseHttpRequest
    response= parseHttpResponse
    formdata= parseFormData
    url= parseUrl
}
