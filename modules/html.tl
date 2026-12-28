#. module: read html, and make text safe to put in it

#. unescape(text): the reverse of `escape`, for all entities of html 4 and numbers like `&#233;` too
#. `&nbsp;` becomes a space, and what is no entity stays as it is
#. > html.unescape("1 &lt; 2 caf&eacute;") == "1 < 2 café"
unescape = text -> dom._unescape(text)

words = text -> text.replace("\n", " ").split(" ", keepempty=false)

# the elements of html; their names are made lower case, others, as in xml, stay as they are
known = words("""
    !doctype a abbr address area article aside audio b base bdi bdo big blockquote body br button canvas caption
    center cite code col colgroup data datalist dd del details dfn dialog div dl dt em embed fieldset figcaption
    figure font footer form h1 h2 h3 h4 h5 h6 head header hgroup hr html i iframe img input ins kbd label legend li
    link main map mark menu meta meter nav nobr noscript object ol optgroup option output p param picture pre
    progress q rp rt ruby s samp script search section select slot small source span strike strong style sub summary
    sup table tbody td template textarea tfoot th thead time title tr track tt u ul var video wbr
    """).toSet

# elements that hold nothing, and have no end tag
void = words("!doctype area base br col embed hr img input link meta param source track wbr").toSet

# elements that hide what is around them: an end tag in a cell does not end the list its table is in
cell = ["td", "th", "caption", "table"]
# start tag -> [what it ends when that is open, what hides that]
ends = Map.mutable(
    li=[["li"], ["ul", "ol", "menu", ..cell]],
    dt=[["dt", "dd"], ["dl", ..cell]], dd=[["dt", "dd"], ["dl", ..cell]],
    option=[["option"], ["select", ..cell]], optgroup=[["option", "optgroup"], ["select", ..cell]],
    td=[["td", "th", "caption"], ["table"]], th=[["td", "th", "caption"], ["table"]],
    tr=[["tr", "caption", "colgroup"], ["table"]],
    a=[["a"], cell], button=[["button"], cell], body=[["head"], cell]
)
["thead", "tbody", "tfoot", "colgroup"].each: name ->
    ends[name] = [["thead", "tbody", "tfoot", "colgroup", "tr", "caption"], ["table"]]
words("""
    address article aside blockquote center details dialog div dl fieldset figcaption figure footer form h1 h2 h3 h4
    h5 h6 header hr main menu nav ol p pre section table ul
    """).each: name -> ends[name] = [["p"], cell]

# end tag -> what hides the element it ends, the others are hidden by a cell or table
endHidden = Map.mutable(li=["ul", "ol", "menu", ..cell], dt=["dl", ..cell], dd=["dl", ..cell])
["table", "thead", "tbody", "tfoot", "tr", "td", "th", "caption", "colgroup"].each: name -> endHidden[name] = ["table"]

# makes the tree. It keeps where in the open elements each name is, so that it never has to search them: a page can have
# thousands of elements that are not closed
build = root, tokens ->
    open = List.mutable(root)
    # name -> its places in open
    places = Map.mutable: List.mutable

    # the last place of a name, 0 if it is not open
    last = name -> { places.has(name) }: places[name].get(-1, 0)
                   {                  }: 0

    # end the elements from this place on
    endFrom = at ->
        while open.size >= at:
            places[open.pop.name].pop

    # end the outermost of these that is open and not hidden
    end = names, hidden ->
        var first = 0
        var hide = -1
        names.each: name ->
            at = last(name)
            if at == 0: continue
            if hide < 0: hide = hidden.map(last).max
            if at > hide and (first == 0 or at < first): first = at
        endFrom(first) if first > 0

    # are we around the html, head or body, where white space is no text
    between = ->
        node = open[-1]
        prev = node.lastChild
        { node == root }: prev == null or prev?name == "!doctype" or prev?name == "html"
        {              }: node.name == "html" or node.name == "head"

    add = text -> open[-1].add(text.replace("<", "&lt;"))

    tokens.each: token ->
        if token == null: continue
        if isString(token):
            if not (between() and token.trim == ""): add(token)
            continue
        lower = token.name.lower
        name = { known.has(lower) }: lower
               {                  }: token.name
        if token.type == "close":
            # </table> ends the last one, that nothing hides
            { name == "table" }: at = last(name); endFrom(at) if at > 0
            {                 }: end([name], endHidden.get(name, cell))
            continue
        rule = ends.get(name, null)
        end(rule[1], rule[2]) if rule
        # an attribute without a value has an empty one
        node = dom.Node.new(name, token.attrs)
        node.attrs.each: k, v -> node.attrs[k] = if(v == null, "", unescape(v))
        open[-1].add(node)
        if void.has(name) or token.type == "selfclose": continue
        open.add(node)
        places[name].add(open.size)
        # of a script or style, that is no html
        node.add(token.content) if token?content
    root

#. parse(text): the html as a tree of `dom.Node`; it does not have to be valid
#. end tags that are missing are added where a browser does, like that of an `li` before the next one
#. > html.parse("<p>hello</p>").find("p").text == "hello"
parse = s -> build(dom.Node.new("doc"), _xml_parse(s))

#. escape(text): replace `<`, `>`, `&`, `"` and `'`, so text can be put in html or attributes
#. > html.escape("1 < 2") == "1 &lt; 2"
escape = text ->
    text.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;").replace('"', "&quot;").replace("'", "&#39;")

{{ parse, escape, unescape }}

