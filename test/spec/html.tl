test "escape and unescape":
    text = "a < b & c > d &lt;"
    assert html.unescape(html.escape(text)) == text
    assert html.unescape("1&nbsp;&lt; 2") == "1 < 2"
    assert html.unescape("&amp;lt;") == "&lt;"
    # quotes must also be escaped so escaped text is safe inside HTML attributes
    quoted = 'say "hi" & \'bye\' <tag>'
    esc = html.escape(quoted)
    assert not esc.find('"') and not esc.find("'"), "html.escape left quotes unescaped: $esc"
    assert html.unescape(esc) == quoted

test "dom.Node escapes attributes and unescapes entities safely":
    a = dom.Node.new("a", {title='x" onclick="alert(1)', href="https://example.com/?a=1&b=<2>"})
    rendered = a.toString
    assert not rendered.find('onclick="alert'), "attribute XSS breakout in dom.Node.toString: $rendered"
    assert rendered.find('&quot;') and rendered.find('&lt;2&gt;'), rendered
    # dom.Node.text must handle &nbsp;, &quot;, &#39;, and not double-unescape &amp;lt;
    p = dom.Node.new("p", null, "a&nbsp;b &amp;lt; &quot;c&quot; &#39;d&#39;")
    assert p.text == "a b &lt; \"c\" 'd'", "got: $(repr(p.text))"

test "html.parse handles valid html and avoids O(N^2) backtracking on malformed input":
    # regression guard: valid HTML/XML parsing still works
    doc = html.parse("<div id=\"main\" class='box'><p>hi</p><!-- note --><br/></div>")
    assert doc.find("div").attr("id") == "main"
    assert doc.find("p").text == "hi"

    # malformed unclosed tags and comments must parse in linear time, not O(N^2)
    start = time()
    html.parse("<".times(12_000))
    t1 = time() - start
    assert t1 < 0.25, "html.parse('<' x 12000) took $(t1)s (O(N^2) backtracking)"

    start = time()
    html.parse("<!--".times(6_000))
    t2 = time() - start
    assert t2 < 0.25, "html.parse('<!--' x 6000) took $(t2)s (O(N^2) backtracking)"

# the tree of a text in short: an element as name(what is in it), texts as they are
tree = text ->
    show = node ->
        if not node?name: return node.toString.trim
        inner = List.mutable
        node.each: n -> inner.add(show(n)) if n?name or n.text.trim != ""
        { inner.isEmpty }: node.name
        {               }: "$(node.name)($(inner.join(" ")))"
    res = List.mutable
    html.parse(text).each: n -> res.add(show(n)) if n?name or n.text.trim != ""
    res.join(" ")

# checks pairs of a text and its tree, and tells about all that are wrong
trees = pairs ->
    wrong = pairs.filter([text, want] -> tree(text) != want).map([text, want] -> "\n$text\n  is   $(tree(text))\n  want $want")
    assert wrong.isEmpty, wrong.join

test "elements that hold nothing":
    trees([
        ["one<br>two<br/>three", "one br two br three"],
        ["<p>a<input name=x>b<img src=y>c<hr>d</p>", "p(a input b img c) hr d"],
        ["<head><meta charset=utf-8><link rel=x><base href=y></head><body>z</body>", "head(meta link base) body(z)"],
        ["a</br>b</img>c", "a b c"],
        ["<table><colgroup><col><col></colgroup><tr><td>1</table>", "table(colgroup(col col) tr(td(1)))"]
    ])

test "lists, also in each other and without end tags":
    trees([
        ["<ul><li>a<li>b</ul>c", "ul(li(a) li(b)) c"],
        ["<ul><li>a<ul><li>b</ul><li>c</ul>", "ul(li(a ul(li(b))) li(c))"],
        ["<ul><li>a<ol><li>b<li>c</li></ol></li><li>d</li></ul>", "ul(li(a ol(li(b) li(c))) li(d))"],
        ["<ul><li><b>a<li>c</ul>", "ul(li(b(a)) li(c))"],
        ["<dl><dt>a<dd>b<dt>c<dd>d</dl>", "dl(dt(a) dd(b) dt(c) dd(d))"],
        ["<select><option>a<option selected>b</select>c", "select(option(a) option(b)) c"],
        ["<li>a<li>b", "li(a) li(b)"]
    ])

test "tables, also in each other and without end tags":
    trees([
        ["<table><tr><td>1<td>2<tr><td>3</table>4", "table(tr(td(1) td(2)) tr(td(3))) 4"],
        ["<table><tr><td>a<table><tr><td>b<td>c</table>d<td>e</table>", "table(tr(td(a table(tr(td(b) td(c))) d) td(e)))"],
        ["<table><thead><tr><th>h<tbody><tr><td>1<tfoot><tr><td>2</table>", "table(thead(tr(th(h))) tbody(tr(td(1))) tfoot(tr(td(2))))"],
        ["<table><tr><td><p>a<td>b</table>", "table(tr(td(p(a)) td(b)))"],
        # an end tag in a cell does not end what is around the table
        ["<div><table><tr><td>a</div>b</td></tr></table>c</div>d", "div(table(tr(td(a b))) c) d"],
        ["<ul><li><table><tr><td>a</li>b</table>c</ul>", "ul(li(table(tr(td(a b))) c))"]
    ])

test "a paragraph ends where a block starts":
    trees([
        ["<p>a<p>b", "p(a) p(b)"],
        ["<p>a<div>b</div>c", "p(a) div(b) c"],
        ["<p>a<ul><li>b</ul>", "p(a) ul(li(b))"],
        ["<p>a<h2>b</h2><p>c", "p(a) h2(b) p(c)"],
        ["<p>a <b>b</b> <span>c</span></p>d", "p(a b(b) span(c)) d"],
        ["<div><p>a</div><p>b", "div(p(a)) p(b)"],
        ["<p>a<table><tr><td><p>b</table>", "p(a) table(tr(td(p(b))))"]
    ])

test "end tags that are wrong or not there":
    trees([
        ["a</b>c</div>d", "a c d"],
        ["<div>a</span>b</div>c", "div(a b) c"],
        ["<div><b>a</div>c", "div(b(a)) c"],
        ["<b>1<i>2</b>3</i>", "b(1 i(2)) 3"],
        ["<a href=x>1<a href=y>2</a>3", "a(1) a(2) 3"],
        ["<div>a", "div(a)"],
        ["<html><head><title>t</title><body>a</body></html>", "html(head(title(t)) body(a))"],
        ["", ""]
    ])

test "names, and elements that are not of html":
    trees([
        ["<DIV><Span>a</SPAN></div>", "div(span(a))"],
        ["<BR><TABLE><TR><TD>a<TD>b</TABLE>", "br table(tr(td(a) td(b)))"],
        ["<Item><subItem>a</subItem><subItem/></Item>", "Item(subItem(a) subItem)"]
    ])
    doc = html.parse("<!DOCTYPE html><input disabled value=x>")
    assert doc.firstChild.name == "!doctype" and doc.lastChild.name == "input"
    assert doc.lastChild.attr("disabled") == "" and doc.lastChild.attr("value") == "x"

test "a < that starts no tag is text":
    trees([
        ["a < b and c > d", "a &lt; b and c > d"],
        ["<p>1<2, <3 and <= 4</p>", "p(1&lt;2, &lt;3 and &lt;= 4)"],
        ["<<b>a</b>", "&lt; b(a)"],
        ["a <", "a &lt;"]
    ])
    assert html.parse("<p>a < b</p>").find("p").text == "a < b"
    assert html.parse("<![CDATA[<b>]]>").text == "<b>"
    # and what is written reads back the same
    text = "a < b <i>c</i><br>d<ul><li>e<li>f</ul>"
    assert tree(html.parse(text).toString) == "doc($(tree(text)))"

test "entities":
    assert html.unescape("caf&eacute; &#233; &#xE9; &#XE9;") == "café é é é"
    assert html.unescape("&euro;5 &ndash; &hellip; &copy; &Omega;&omega; &rarr; &apos;") == "€5 – … © Ωω → '"
    assert html.unescape("a&nbsp;b&#160;c") == "a b c"
    # what is none stays, and nothing is unescaped twice
    ["AT&T", "a & b", "&nope;", "&;", "&#;", "&#x;", "&#12a;", "&", "x&amp", "?a=1&b=2;"].each: t -> assert html.unescape(t) == t
    assert html.unescape("&amp;eacute; &#38;lt;") == "&eacute; &lt;"
    assert html.unescape("&#0; &#xD800; &#x110000; &#99999999999999999999;") == "\u{FFFD} \u{FFFD} \u{FFFD} \u{FFFD}"
    assert html.parse("<p>caf&eacute;</p>").find("p").text == "café"

test "parsing takes a time that grows with the text, not faster":
    # how many times longer 8 times as much takes: 8, or 64 when it is quadratic
    texts = [
        "links and br"=(n -> "line <a href=x>go</a><br>\n".times(n)),
        "divs that do not end"=(n -> "<div>a<p>b</p>".times(n)),
        "end tags of nothing"=(n -> "<b>a</i>".times(n)),
        "end tags behind a table"=(n -> "<i>" + "<table><tr><td>".times(n) + "</i>".times(n)),
        "list items in deep lists"=(n -> "<ul><li>".times(n) + "<li>a".times(n)),
        "paragraphs in spans"=(n -> "<p>" + "<span>".times(n) + "<b>a</b></p>".times(n)),
        "entities"=(n -> "&eacute; &amp &nope; &".times(n))
    ]
    took = text -> 1.to(3).map(_ -> t = time(); html.parse(text).text; time() - t).min
    # a busy machine can make one try slow, not all
    linear = make -> 1.to(5).any(_ -> took(make(4000)) < 24 * max(took(make(500)), 0.001))
    slow = texts.filter(_, make -> not linear(make))
    assert slow.keys.toList == []

test "the space between tags is text":
    assert html.parse("<p><b>one</b> <i>two</i></p>").text == "one two"
    assert html.parse("<b>one</b>\n<br>\n<b>two</b>").text == "one two"
    assert html.parse("<ul>\n  <li>a</li>\n  <li>b</li>\n</ul>").find("ul").text == " a b "
    assert html.parse("<b>a</b><i>b</i>").text == "ab"
    assert html.parse("<p>a <b> b</b></p>").text == "a b"
    assert html.parse("<pre><b>a</b>\n  <b>b</b></pre>").toString.find("<b>a</b>\n  <b>b</b>")
    # not around html, head and body, where it says nothing
    doc = html.parse("\n<!DOCTYPE html>\n<html>\n<head>\n<title>t</title>\n</head>\n<body><p>a</p></body>\n</html>\n")
    assert doc.firstChild.name == "!doctype" and doc.firstChild.next.name == "html" and doc.lastChild.name == "html"
    assert doc.find("html").firstChild.name == "head" and doc.find("head").next.name == "body"
    assert doc.find("head").firstChild.name == "title" and doc.text == "ta"
    # writing and parsing again and again adds nothing
    once = html.parse("<div> <p>a</p> <p>b</p><ul>\n<li>c <b>d</b> <i>e</i></li></ul></div>").toString.trim
    assert html.parse(once).firstChild.toString.trim == once

test "attributes hold what they mean, not how that is written":
    a = html.parse("<a href=\"/x?a=1&amp;b=2\" title='caf&eacute; &quot;q&quot;' alt=a&lt;b>x</a>").find("a")
    assert a.attr("href") == "/x?a=1&b=2" and a.attr("title") == "café \"q\"" and a.attr("alt") == "a<b"
    assert html.parse("<a href='/x?a=1&b=2&copy=3'>x</a>").find("a").attr("href") == "/x?a=1&b=2&copy=3"
    # and are written so that they read back the same
    ["/x?a=1&b=2", "&amp;", "&lt;b&gt;", "it's \"<b>\" & more", ""].each: v ->
        text = dom.Node.new("a", {title=v}).toString
        assert html.parse(text).find("a").attr("title") == v, text
    assert dom.Node.new("a", {href="/x?a=1&b=2"}).toString == "<a href=\"/x?a=1&amp;b=2\"></a>"
    link = markdown.parse("[a](/x?a=1&b=2)").find("a")
    assert link.attr("href") == "/x?a=1&b=2" and link.toString.find("a=1&amp;b=2\"")

test "a backslash in an attribute is a backslash":
    title = text -> html.parse(text).find("a").attr("title")
    assert title("<a title=\"C:\\new\\table\\read\">x</a>") == "C:\\new\\table\\read"
    assert title("<a title='a\\\\b \\q'>x</a>") == "a\\\\b \\q"
    assert title("<a title=C:\\new>x</a>") == "C:\\new"
    # also the last one, it does not hide the quote
    doc = html.parse("<a title=\"C:\\dir\\\" id=\"i\">x</a><b title=\"y\">z</b>")
    assert doc.find("a").attr("title") == "C:\\dir\\" and doc.find("a").attr("id") == "i"
    assert doc.find("b").attr("title") == "y" and doc.text == "xz"
    ["C:\\new\\", "\\\"", "\\n", "a\nb\tc"].each: v ->
        text = dom.Node.new("a", {title=v}).toString
        assert title(text) == v, text

test "a quoted attribute can hold a >":
    doc = html.parse("<a title=\"a > b\" id='x>y'>one</a><br title=\"/>\"/><b title='<i>'>two</b>")
    assert doc.find("a").attr("title") == "a > b" and doc.find("a").attr("id") == "x>y"
    assert doc.find("br").attr("title") == "/>" and doc.find("b").attr("title") == "<i>"
    assert doc.text == "onetwo" and not doc.find("i")
    # a quote that is not closed ends at the >
    doc = html.parse("<p title=\"oops>one <b>two</b></p>")
    assert doc.find("p").attr("title") == "oops" and doc.find("b").text == "two" and doc.text == "one two"
    # also when a later quote would leave the tag without an end
    doc = html.parse("<p title=\"oops>one <b>two</b> \"three")
    assert doc.find("p").attr("title") == "oops" and doc.find("b").text == "two" and doc.text == "one two \"three"
