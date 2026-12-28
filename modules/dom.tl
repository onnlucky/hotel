#. module: a tree of html elements and texts, as `html.parse` and `markdown.parse` give

# a DOM like api with named nodes and anonymous text nodes
# TODO add a Document too, for some meta stuff like doctype and such

# TODO use a set instead ...
selfclosing = [img=1,meta=1,link=1,hr=1,area=1,base=1,br=1,col=1,embed=1,input=1,param=1,source=1,track=1,wbr=1]
isSelfClosing = name -> return selfclosing[name] or false

blocks = [h1=1,h2=1,h3=1,h4=1,h5=1,h6=1,p=1,div=1,ul=1,ol=1,article=1,section=1,header=1,footer=1,nav=1
          figure=1,table=1,thead=1,tbody=1,tr=1,th=1,td=1,blockquote=1,pre=1,hr=1,
          error=1,script=1,style=1,doc=1,title=1,meta=1,link=1]
isBlock = name -> return blocks[name] or false

containers = [html=1,body=1,div=1,article=1,section=1,header=1,footer=1,nav=1,table=1]
isContainer = name -> return containers[name] or false

# white space as one space, also at the start and end
normalizews = text ->
    if text.trim == "": return if(text == "", "", " ")
    step1 = text.replace("\t", " ").replace("\n", " ").replace("\r", " ")
    step2 = step1.split(" ", keepempty=false).join(" ")
    l = { step1[1] <= ' '  }: step1[1]
        {                  }: ""
    r = { step1[-1] <= ' ' }: step1[-1]
        {                  }: ""
    [l, step2, r].join

# the entities of html 4: those from 160 on in order, others with their code point
entities = Map.mutable(quot='"', amp="&", lt="<", gt=">", apos="'")
"""
    nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr deg plusmn sup2 sup3 acute
    micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 iquest Agrave Aacute Acirc Atilde Auml Aring AElig
    Ccedil Egrave Eacute Ecirc Euml Igrave Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash
    Ugrave Uacute Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute
    ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc
    uuml yacute thorn yuml
    """.replace("\n", " ").split(" ", keepempty=false).each: name, i -> entities[name] = (159 + i).toChar
"""
    OElig=338 oelig=339 Scaron=352 scaron=353 Yuml=376 fnof=402 circ=710 tilde=732 Alpha=913 Beta=914 Gamma=915
    Delta=916 Epsilon=917 Zeta=918 Eta=919 Theta=920 Iota=921 Kappa=922 Lambda=923 Mu=924 Nu=925 Xi=926 Omicron=927
    Pi=928 Rho=929 Sigma=931 Tau=932 Upsilon=933 Phi=934 Chi=935 Psi=936 Omega=937 alpha=945 beta=946 gamma=947
    delta=948 epsilon=949 zeta=950 eta=951 theta=952 iota=953 kappa=954 lambda=955 mu=956 nu=957 xi=958 omicron=959
    pi=960 rho=961 sigmaf=962 sigma=963 tau=964 upsilon=965 phi=966 chi=967 psi=968 omega=969 thetasym=977 upsih=978
    piv=982 ensp=8194 emsp=8195 thinsp=8201 zwnj=8204 zwj=8205 lrm=8206 rlm=8207 ndash=8211 mdash=8212 lsquo=8216
    rsquo=8217 sbquo=8218 ldquo=8220 rdquo=8221 bdquo=8222 dagger=8224 Dagger=8225 bull=8226 hellip=8230 permil=8240
    prime=8242 Prime=8243 lsaquo=8249 rsaquo=8250 oline=8254 frasl=8260 euro=8364 image=8465 weierp=8472 real=8476
    trade=8482 alefsym=8501 larr=8592 uarr=8593 rarr=8594 darr=8595 harr=8596 crarr=8629 lArr=8656 uArr=8657
    rArr=8658 dArr=8659 hArr=8660 forall=8704 part=8706 exist=8707 empty=8709 nabla=8711 isin=8712 notin=8713
    ni=8715 prod=8719 sum=8721 minus=8722 lowast=8727 radic=8730 prop=8733 infin=8734 ang=8736 and=8743 or=8744
    cap=8745 cup=8746 int=8747 there4=8756 sim=8764 cong=8773 asymp=8776 ne=8800 equiv=8801 le=8804 ge=8805 sub=8834
    sup=8835 nsub=8836 sube=8838 supe=8839 oplus=8853 otimes=8855 perp=8869 sdot=8901 lceil=8968 rceil=8969
    lfloor=8970 rfloor=8971 lang=9001 rang=9002 loz=9674 spades=9824 clubs=9827 hearts=9829 diams=9830
    """.replace("\n", " ").split(" ", keepempty=false).each: pair ->
    name, code = ..pair.split("=")
    entities[name] = Number(code).toChar
entities["nbsp"] = " "

DECIMAL = Regex("^#[0-9]+$")
HEX = Regex("^#[xX][0-9a-fA-F]+$")

# the character of an entity, without its & and ;, or null
entity = name ->
    if entities.has(name): return entities[name]
    code = { DECIMAL.match(name) }: Number(name[2:])
           { HEX.match(name)     }: Number("0x" + name[3:])
           {                     }: return null
    if code == 160: return " "
    if code == 0 or code > 0x10FFFF or 0xD800 <= code <= 0xDFFF: return "\u{FFFD}"
    code.toChar

# html.unescape, here because html uses dom
_unescape = text ->
    parts = text.split("&", trim=false, keepempty=true)
    if parts.size == 1: return text
    parts.map(part, i ->
        if i == 1: return part
        at = part.find(";")
        # the longest is thetasym, a number can have zeros in front
        char = { at and 1 < at < 32 }: entity(part[:at - 1])
        { char }: char + part[at + 1:]
        {      }: "&" + part
    ).join

escapeAttr = v ->
    toString(v).replace("&", "&amp;").replace('"', "&quot;").replace("<", "&lt;").replace(">", "&gt;")


test "normalize whitespace":
    assert normalizews("\n\n\nhello\n\n\n") == " hello "
    assert normalizews(" hello    ") == " hello "
    assert normalizews("hello\nworld\nbye\n") == "hello world bye "

iter2 = node, fn ->
    fn(node)
    var $n = node.firstChild
    while $n:
        iter2($n, fn)
        $n = $n.next
    return null

iter = node, fn ->
    fn = fn or args["block"]
    if not fn: throw "require a block or cb"
    iter2(node, fn)

DomEntry = {
    remove = ->
        assert this.parent
        if this.parent.firstChild == this: this.parent.firstChild = this.next
        if this.parent.lastChild == this: this.parent.lastChild = this.prev
        this.parent = null
        if this.prev: this.prev.next = this.next
        if this.next: this.next.prev = this.prev
        this.prev = null
        this.next = null
        return this

    addBefore = node ->
        assert not node.parent
        assert this.parent
        node.parent = this.parent
        old = this.prev
        this.prev = node
        node.prev = old; node.next = this
        if old: old.next = node; return this
        this.parent.firstChild = node
        return this

    addAfter = node ->
        assert not node.parent
        assert this.parent
        node.parent = this.parent
        old = this.next
        this.next = node
        node.prev = this; node.next = old
        if old: old.prev = node; return this
        this.parent.lastChild = node
        return this
}

DomText = {
    class = DomEntry
    toString = -> this.text or ""
    firstChild = null
    lastChild = null
    attrs = null
}

#. object Text: a piece of text in a tree, `text` is its string
#. Text.new(text): a new one
Text = {
    new = (text ->
        _Mutable_new {
            parent = null
            prev = null
            next = null

            text = text or ""
            class = DomText
        }
    )
}

# is this a text that starts with white space: then toString adds no new line of its own before it
startsBlank = node -> node != null and node.class == DomText and node.text != "" and node.text[1] <= " "

DomNode = {
    class = DomEntry

    _add = node ->
        if not this.lastChild:
            node.parent = this
            this.firstChild = node
            this.lastChild = node
            return
        this.lastChild.addAfter(node)

    add = node ->
        if not node: return this
        if isString(node): this._add(Text.new(node)); return this
        # TODO if node"has"("each"): ...
        if isList(node): node.each(n -> this.add(n)); return this
        this._add(node)
        return this

    clear = ->
        this.firstChild = null
        this.lastChild = null
        return this

    attr = key, value ->
        if args.size == 1: return this.attrs[key]
        this.attrs[key] = value
        return this

    toString = mode ->
        # TODO hotel should provide a StringBuilder or such ... but this works
        sb = List.mutable
        if mode != "children":
            sb.add("<$(this.name)")
            this.attrs.each: k, v -> sb.add(" $k=\"$(escapeAttr(v))\"")
            if ((not this.firstChild) and isSelfClosing(this.name)):
                sb.add("/>")
                if isBlock(this.name) and not startsBlank(this.next): sb.add("\n")
                return sb.join
            sb.add(">")
            if isContainer(this.name) and not startsBlank(this.firstChild): sb.add("\n")

        var $n = this.firstChild
        while $n:
            sb.add($n)
            $n = $n.next

        if mode != "children":
            sb.add("</$(this.name)>")
            if isBlock(this.name) and not startsBlank(this.next): sb.add("\n")

        sb.join

    # think Element.textContent
    text = ->
        sb = List.mutable
        iter(this): n -> if n.class == DomText: sb.add(n.text)
        _unescape(normalizews(sb.join))

    each = fn ->
        fn = args["block"] or fn
        if not fn: throw "expect a block or function"
        var $n = this.firstChild
        var $m = $n?next
        while $n: fn($n); $n = $m; $m = $n?next
        return this

    find = sel -> sizzle.find(sel, this)
    findAll = sel -> sizzle.findAll(sel, this)
}

#. object Node: an html element; `name` is its tag, `attrs` a map of its attributes, `parent` the element around it
#. `firstChild`, `lastChild`, `next` and `prev` are the nodes in it and beside it, or null
#. Node.new(name, attrs, children): a new element
#. [attrs] a map or object of its attributes, with values as they are: `toString` escapes them
#. [children] nodes or strings to put in it
#. Node.add(node): put a node or string in the element, at the end
#. Node.clear: remove everything in the element
#. Node.attr(name, value): the value of an attribute, or set it when `value` is given
#. Node.text: all the text in the element and those in it, without tags
#. Node.each(fn): call function or block `fn(node)` for each node directly in the element
#. Node.find(selector): the first element inside this one that matches a css selector, like "div.title a"
#. Node.findAll(selector): a list of all elements inside this one that match a css selector
#. Node.toString: the element as html
#. Node.remove: take the node out of the element it is in
#. Node.addBefore(node): put a node before this one
#. Node.addAfter(node): put a node after this one
Node = {
    new = (name, attrs, children ->
        attrs = { isMutableMap(attrs) }: attrs
                { isObject(attrs)  }: Map.mutable(attrs)
                { isMap(attrs)     }: Map.mutable(attrs)
                {                  }: Map.mutable
        n = _Mutable_new {
            parent = null
            prev = null
            next = null
            firstChild = null
            lastChild = null

            name = name or ""
            attrs = attrs
            class = DomNode
        }
        if children: n.add(children)
        return n
    )
}

test "dom nodes":
    n = Node.new("div")
    p1 = Node.new("p", null, "1")
    p2 = Node.new("p", null, "2")
    p3 = Node.new("p").add(Text.new("3"))
    n.add([p1, p2, p3])
    assert n.firstChild.firstChild.text == "1"
    assert n.firstChild.next.firstChild.text == "2"
    assert n.firstChild.next.next.firstChild.text == "3"
    assert n.lastChild.firstChild.text == "3"
    assert n.lastChild.prev.firstChild.text == "2"
    assert n.lastChild.prev.prev.firstChild.text == "1"

    p4 = Node.new("crap").attr("foo", 42)
    assert p4.attr("foo") == 42
    assert p4.attrs["foo"] == 42
    p1.addAfter(p4)
    assert n.firstChild.firstChild.text == "1"
    assert n.firstChild.next.name == "crap"
    assert n.firstChild.next.next.firstChild.text == "2"
    assert n.lastChild.prev.prev.prev.firstChild.text == "1"

    p4.remove
    assert n.firstChild.firstChild.text == "1"
    assert n.firstChild.next.next.firstChild.text == "3"
    assert n.lastChild.prev.prev.firstChild.text == "1"
    assert p4.attr("foo") == 42

{{ Text, Node, _unescape }}

