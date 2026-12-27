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
