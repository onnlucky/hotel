test "escape and unescape":
    text = "a < b & c > d &lt;"
    assert html.unescape(html.escape(text)) == text
    assert html.unescape("1&nbsp;&lt; 2") == "1 < 2"
    assert html.unescape("&amp;lt;") == "&lt;"
