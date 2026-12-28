test "markdown headings, paragraphs and inline formatting":
    doc = markdown.parse("""
        # Hello *world*

        This is **bold**, *italic*, `x < 1 & y`, and a [link](https://example.com).
        """)
    h1 = doc.find("h1")
    assert h1 and h1.name == "h1"
    assert h1.find("em").text == "world"
    p = doc.find("p")
    assert p.find("strong").text == "bold"
    assert p.find("code").text == "x < 1 & y"
    a = p.find("a")
    assert a.attr("href") == "https://example.com"
    assert a.attr("target") == "_blank"
    assert doc.toString("children").find("&lt;")

test "markdown fenced hotel and static code blocks":
    doc = markdown.parse("""
        ```hotel title="demo.tl" toolbar=false
        x = 1 < 2
        ```

        ```bash
        echo hi
        ```
        """)
    hotelPre = doc.find("pre.hotel")
    assert hotelPre
    assert hotelPre.attr("data-title") == "demo.tl"
    assert hotelPre.attr("data-toolbar") == "false"
    assert hotelPre.find("code").text == "x = 1 < 2"
    staticPre = doc.find("pre.static")
    assert staticPre and staticPre.find("code").attr("class") == "language-bash"

test "markdown lists, tables, blockquotes and frontmatter":
    res = markdown.parseDoc("""
        ---
        title: Demo Page
        shared: true
        ---

        > A note

        - first
        - second

        | Key | Val |
        | --- | --- |
        | `a` | 1 |
        """)
    assert res.meta["title"] == "Demo Page"
    assert res.meta["shared"] == "true"
    assert res.dom.find("blockquote").find("p").text == "A note"
    assert res.dom.findAll("li").size == 2
    assert res.dom.findAll("th").size == 2
    assert res.dom.find("tbody").find("code").text == "a"

test "markdown images and image links":
    doc = markdown.parse("""
        ![A "diagram"](img/arch.png "System overview")

        ![](icon.svg)

        [![Logo](logo.png)](https://example.com)
        """)
    imgs = doc.findAll("img")
    assert imgs.size == 3
    assert imgs[1].attr("src") == "img/arch.png"
    assert imgs[1].attr("alt") == 'A "diagram"' and imgs[1].toString.find('alt="A &quot;diagram&quot;"')
    assert imgs[1].attr("title") == "System overview"
    assert imgs[2].attr("src") == "icon.svg"
    assert imgs[2].attr("alt") == ""
    a = doc.find("a")
    assert a and a.attr("href") == "https://example.com"
    assert a.find("img").attr("src") == "logo.png"
    assert a.find("img").attr("alt") == "Logo"
