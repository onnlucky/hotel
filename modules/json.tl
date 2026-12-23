#. module: read and write json

#. parse(text): the value a json text holds; objects become objects, arrays lists; throws if it is not valid
#. > json.parse("{\"a\": [1, 2.50, null]}") == {a=[1, 2.50, null]}
parse = s ->
    { isBuffer(s) }: return _json_parse(s.readString())
    {             }: return _json_parse(s.toString)

# json has only strings as keys
keyText = k -> { isString(k) }: k
               {             }: "$k"

# TODO add pretty printing and such ...
# set: the mutable values x is in, one that is in itself becomes null
into_buf = buf, x, d, set ->
    if d > 1000: Error("json is circular or too deep").throw
    { isBool(x)   }: buf.write(x.toString)
    { not x       }: buf.write("null")
    { isNumber(x) }: buf.write(x.toString)
    { isString(x) }: buf.write("\""); buf.write(x.escape(true)); buf.write("\"")
    { isList(x) or isArray(x) }:
        if isArray(x) and not set.add(x): buf.write("null"); return
        buf.write("[")
        x.each: v, n ->
            if n > 1: buf.write(",")
            into_buf(buf, v, d + 1, set)
        buf.write("]")
        set.del(x)
    { isObject(x) }:
        buf.write("{")
        Object.each(x): k, v, n ->
            if n > 1: buf.write(",")
            buf.write("\"", k.escape(true), "\"", ":")
            into_buf(buf, v, d + 1, set)
        buf.write("}")
    { isMap(x) or isHashMap(x) }:
        if isHashMap(x) and not set.add(x): buf.write("null"); return
        buf.write("{")
        x.each: k, v, n ->
            if n > 1: buf.write(",")
            buf.write("\"", keyText(k).escape(true), "\"", ":")
            into_buf(buf, v, d + 1, set)
        buf.write("}")
        set.del(x)
    { isSet(x) or isMutableSet(x) }:
        buf.write("{")
        x.each: k, n ->
            if n > 1: buf.write(",")
            buf.write("\"", keyText(k).escape(true), "\"", ":true")
        buf.write("}")
    {             }: buf.write("null")

#. toBuffer(value): the value as json, in a new `Buffer`
toBuffer = o ->
    buf = Buffer.new
    into_buf(buf, o, 0, IdentitySet.new)
    return buf
#. toBytes(value): the value as json, as utf8 `Bytes`
#. toBin(value): the old name of `toBytes`
toBytes = o -> toBuffer(o).read
toBin = toBytes
#. toString(value): the value as json; objects and maps become objects, lists arrays, sets objects with `true` values
#. > json.toString({a=[1, 2]}) == "{\"a\":[1,2]}"
toString = o -> toBuffer(o).readString

{{ parse, toBuffer, toBytes, toBin, toString }}
