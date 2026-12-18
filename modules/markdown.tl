#. module: parse Markdown into a dom tree (dom.Node / dom.Text): markdown.parse(text), markdown.parseDoc(text), markdown.toHTML(text)

esc = s -> html.escape(s)
escAttr = s -> html.escape(s).replace('"', "&quot;")

txt = s -> dom.Text.new(esc(s))
el = name, attrs(=null), children(=null) -> dom.Node.new(name, attrs, children)

# ---- inline parsing ----

# find closing delimiter (e.g. "**" or "*") starting at `from`, skipping backslash escapes
findClose = s, delim, from ->
    n = s.size
    dlen = delim.size
    var $i = from
    while $i <= n - dlen + 1:
        ch = s[$i]
        if ch == "\\":
            $i += 2
            continue
        if ch == "`":
            # skip inline code span while looking for emphasis close
            var $ticks = 0
            while $i + $ticks <= n and s[$i + $ticks] == "`": $ticks += 1
            var $j = $i + $ticks
            var $found = null
            while $j <= n - $ticks + 1:
                if s.startsWith("`".times($ticks), $j):
                    $found = $j + $ticks
                    break
                $j += 1
            if $found:
                $i = $found
                continue
        if s.startsWith(delim, $i):
            # emphasis close cannot be preceded by whitespace
            if dlen == 1 and $i > from and s[$i - 1] == " ":
                $i += 1
                continue
            return $i
        $i += 1
    null

# find matching ']' for a link label starting after '[', respecting nesting and code spans
findBracket = s, from ->
    n = s.size
    var $i = from
    var $depth = 1
    while $i <= n:
        ch = s[$i]
        if ch == "\\": $i += 2; continue
        if ch == "`":
            end = s.find("`", $i + 1)
            if end: $i = end + 1; continue
        if ch == "[": $depth += 1
        else if ch == "]":
            $depth -= 1
            if $depth == 0: return $i
        $i += 1
    null

# find matching ')' starting after '(', respecting nested parens, quotes and escapes
findParen = s, from ->
    n = s.size
    var $p = from
    var $depth = 1
    var $quote = null
    while $p <= n:
        pc = s[$p]
        if pc == "\\": $p += 2; continue
        { $quote }:
            if pc == $quote: $quote = null
        { pc == '"' or pc == "'" }:
            $quote = pc
        { pc == "(" }:
            $depth += 1
        { pc == ")" }:
            $depth -= 1
            if $depth == 0: return $p
        $p += 1
    null

# split `(url)` or `(url "title")` / `(url 'title')` into url, title
parseDest = raw ->
    t = raw.trim
    var $url = t
    var $title = null
    if t.size >= 3 and (t[-1] == '"' or t[-1] == "'"):
        q = t[-1]
        var $i = t.size - 1
        while $i >= 2:
            if t[$i] == q and t[$i - 1] != "\\":
                before = t[:$i - 1]
                if before.endsWith(" ") or before.endsWith("\t"):
                    $url = before.trim
                    $title = t[$i + 1 : -2]
                break
            $i -= 1
    if $url.size >= 2 and $url[1] == "<" and $url[-1] == ">":
        $url = $url[2 : -2]
    return $url, $title

#. inline(text): parse inline Markdown into a #List of #dom.Node and #dom.Text entries
inline = s ->
    out = List.mutable
    buf = List.mutable
    flush = ->
        if not buf.isEmpty:
            out.add(txt(buf.join))
            buf.clear
    n = s.size
    var $i = 1
    while $i <= n:
        ch = s[$i]

        # backslash escape
        if ch == "\\" and $i < n:
            next = s[$i + 1]
            if "\\`*_{}[]()#+-.!|<>".find(next):
                buf.add(next)
                $i += 2
                continue

        # inline code: `...` or ``...``
        if ch == "`":
            var $ticks = 0
            while $i + $ticks <= n and s[$i + $ticks] == "`": $ticks += 1
            delim = "`".times($ticks)
            end = s.find(delim, $i + $ticks)
            if end:
                flush()
                var $code = s[$i + $ticks : end - 1]
                if $ticks > 1 and $code.size >= 2 and $code[1] == " " and $code[-1] == " ":
                    $code = $code[2 : -2]
                out.add(el("code", null, txt($code)))
                $i = end + $ticks
                continue

        # image: ![alt](url) or ![alt](url "title")
        if ch == "!" and $i + 1 <= n and s[$i + 1] == "[":
            close = findBracket(s, $i + 2)
            if close and close < n and s[close + 1] == "(":
                urlEnd = findParen(s, close + 2)
                if urlEnd:
                    flush()
                    alt = s[$i + 2 : close - 1]
                    url, title = parseDest(s[close + 2 : urlEnd - 1])
                    attrs = Map.mutable(src=escAttr(url), alt=escAttr(alt))
                    if title != null: attrs["title"] = escAttr(title)
                    out.add(el("img", attrs))
                    $i = urlEnd + 1
                    continue

        # link: [label](url) or [label](url "title")
        if ch == "[":
            close = findBracket(s, $i + 1)
            if close and close < n and s[close + 1] == "(":
                urlEnd = findParen(s, close + 2)
                if urlEnd:
                    flush()
                    label = s[$i + 1 : close - 1]
                    url, title = parseDest(s[close + 2 : urlEnd - 1])
                    attrs = Map.mutable(href=escAttr(url))
                    if title != null: attrs["title"] = escAttr(title)
                    if url.startsWith("http://") or url.startsWith("https://"):
                        attrs["target"] = "_blank"
                        attrs["rel"] = "noopener"
                    out.add(el("a", attrs, inline(label)))
                    $i = urlEnd + 1
                    continue

        # strong: **text**
        if ch == "*" and $i + 1 <= n and s[$i + 1] == "*" and $i + 2 <= n and s[$i + 2] != " ":
            end = findClose(s, "**", $i + 2)
            if end and end > $i + 2:
                flush()
                out.add(el("strong", null, inline(s[$i + 2 : end - 1])))
                $i = end + 2
                continue

        # emphasis: *text* (not preceded by a word char, not followed by space or '*')
        if ch == "*" and $i + 1 <= n and s[$i + 1] != " " and s[$i + 1] != "*":
            end = findClose(s, "*", $i + 1)
            if end and end > $i + 1:
                flush()
                out.add(el("em", null, inline(s[$i + 1 : end - 1])))
                $i = end + 1
                continue

        buf.add(ch)
        $i += 1
    flush()
    out.toList

# ---- block helpers ----

# parse fenced code info string: `hotel title="fib.tl" toolbar=false` -> { lang, attrs }
parseFenceInfo = info ->
    s = info.trim
    if s == "": return { lang=null, attrs=Map.mutable }
    # split first token (language) from key=value pairs
    sp = s.find(" ")
    lang = { sp }: s[:sp - 1]
           {    }: s
    rest = { sp }: s[sp + 1:].trim
           {    }: ""
    attrs = Map.mutable
    var $i = 1
    while $i <= rest.size:
        while $i <= rest.size and rest[$i] == " ": $i += 1
        if $i > rest.size: break
        eq = rest.find("=", $i)
        if not eq: break
        key = rest[$i : eq - 1].trim
        $i = eq + 1
        var $val = ""
        if $i <= rest.size and (rest[$i] == '"' or rest[$i] == "'"):
            q = rest[$i]
            end = rest.find(q, $i + 1)
            if end:
                $val = rest[$i + 1 : end - 1]
                $i = end + 1
            else:
                $val = rest[$i + 1:]
                $i = rest.size + 1
        else:
            sp2 = rest.find(" ", $i)
            if sp2:
                $val = rest[$i : sp2 - 1]
                $i = sp2 + 1
            else:
                $val = rest[$i:]
                $i = rest.size + 1
        if key != "": attrs[key] = $val
    { lang=lang, attrs=attrs }

countLeading = line, ch ->
    var $n = 0
    while $n < line.size and line[$n + 1] == ch: $n += 1
    $n

isHr = line ->
    t = line.trim
    if t.size < 3: return false
    ch = t[1]
    if ch != "-" and ch != "*" and ch != "_": return false
    var $count = 0
    var $i = 1
    while $i <= t.size:
        c = t[$i]
        if c == ch: $count += 1
        else if c != " ": return false
        $i += 1
    $count >= 3

isUnordered = line ->
    t = line.trim
    t.startsWith("- ") or t.startsWith("* ")

orderedPrefix = line ->
    t = line.trim
    var $i = 1
    while $i <= t.size and t[$i] >= "0" and t[$i] <= "9": $i += 1
    if $i > 1 and $i + 1 <= t.size and t[$i] == "." and t[$i + 1] == " ": return $i + 1
    null

# split a markdown table row into trimmed cell strings, respecting escaped pipes and code spans
splitCells = line ->
    var $s = line.trim
    if $s.startsWith("|"): $s = $s[2:]
    if $s.endsWith("|") and not $s.endsWith("\\|"): $s = $s[:-2]
    cells = List.mutable
    buf = List.mutable
    var $i = 1
    var $inCode = false
    while $i <= $s.size:
        ch = $s[$i]
        if ch == "\\" and $i < $s.size and $s[$i + 1] == "|":
            buf.add("|")
            $i += 2
            continue
        if ch == "`":
            $inCode = not $inCode
            buf.add(ch)
            $i += 1
            continue
        if ch == "|" and not $inCode:
            cells.add(buf.join.trim)
            buf.clear
            $i += 1
            continue
        buf.add(ch)
        $i += 1
    cells.add(buf.join.trim)
    cells.toList

isTableSep = line ->
    t = line.trim
    if not t.find("|") or not t.find("-"): return false
    cells = splitCells(t)
    if cells.isEmpty: return false
    cells.all: c ->
        ct = c.trim
        if ct.size < 1: return false
        var $hasDash = false
        var $ok = true
        ct.each: ch ->
            if ch == "-": $hasDash = true
            else if ch != ":": $ok = false
        $ok and $hasDash

startsBlock = lines, i ->
    l = lines[i]
    t = l.trim
    if t == "": return true
    if countLeading(t, "`") >= 3: return true
    h = countLeading(t, "#")
    if h >= 1 and h <= 6 and t.size > h and t[h + 1] == " ": return true
    if isHr(l): return true
    if t.startsWith(">"): return true
    if isUnordered(l) or orderedPrefix(l): return true
    if i < lines.size and t.find("|") and isTableSep(lines[i + 1]): return true
    false

# parse lines into children of `parent` (a dom.Node)
parseBlocks = lines, parent ->
    n = lines.size
    var $i = 1
    while $i <= n:
        line = lines[$i]
        t = line.trim

        # blank line
        if t == "":
            $i += 1
            continue

        # fenced code block: ```lang key=val ...
        ticks = countLeading(t, "`")
        if ticks >= 3:
            info = parseFenceInfo(t[ticks + 1:])
            codeLines = List.mutable
            $i += 1
            while $i <= n:
                cl = lines[$i]
                ct = cl.trim
                if countLeading(ct, "`") >= ticks and ct.trim("`") == "":
                    $i += 1
                    break
                codeLines.add(cl)
                $i += 1
            codeText = codeLines.join("\n")
            preAttrs = Map.mutable
            codeAttrs = Map.mutable
            if info.lang == "hotel":
                preAttrs["class"] = "hotel"
                info.attrs.each: k, v ->
                    if k == "id" or k == "class": preAttrs[k] = escAttr(v)
                    else: preAttrs["data-$k"] = escAttr(v)
            else if info.lang:
                preAttrs["class"] = "static"
                codeAttrs["class"] = escAttr("language-$(info.lang)")
            else:
                preAttrs["class"] = "static"
            codeNode = { codeAttrs.isEmpty }: el("code", null, txt(codeText))
                       {                   }: el("code", codeAttrs, txt(codeText))
            parent.add(el("pre", preAttrs, codeNode))
            continue

        # heading: # .. ###### (optional trailing {#id})
        h = countLeading(t, "#")
        if h >= 1 and h <= 6 and t.size > h and t[h + 1] == " ":
            var $htext = t[h + 2:].trim
            attrs = Map.mutable
            # optional {#id} suffix
            if $htext.endsWith("}"):
                brace = $htext.find("{#", backward=true)
                if brace:
                    attrs["id"] = escAttr($htext[brace + 2 : -2].trim)
                    $htext = $htext[:brace - 1].trim
            node = { attrs.isEmpty }: el("h$h", null, inline($htext))
                   {               }: el("h$h", attrs, inline($htext))
            parent.add(node)
            $i += 1
            continue

        # horizontal rule
        if isHr(line):
            parent.add(el("hr"))
            $i += 1
            continue

        # table
        if $i < n and t.find("|") and isTableSep(lines[$i + 1]):
            headers = splitCells(t)
            headRow = el("tr")
            headers.each: cell -> headRow.add(el("th", null, inline(cell)))
            thead = el("thead", null, headRow)
            tbody = el("tbody")
            $i += 2
            while $i <= n:
                rl = lines[$i].trim
                if rl == "" or not rl.find("|"): break
                row = el("tr")
                splitCells(rl).each: cell -> row.add(el("td", null, inline(cell)))
                tbody.add(row)
                $i += 1
            parent.add(el("table", null, [thead, tbody]))
            continue

        # blockquote
        if t.startsWith(">"):
            qlines = List.mutable
            while $i <= n and lines[$i].trim.startsWith(">"):
                qt = lines[$i].trim
                body = { qt.startsWith("> ") }: qt[3:]
                       {                     }: qt[2:]
                qlines.add(body)
                $i += 1
            bq = el("blockquote")
            parseBlocks(qlines.toList, bq)
            parent.add(bq)
            continue

        # unordered list
        if isUnordered(line):
            ul = el("ul")
            while $i <= n and isUnordered(lines[$i]):
                itemLines = List.mutable(lines[$i].trim[3:].trim)
                $i += 1
                while $i <= n and lines[$i].trim != "" and not startsBlock(lines, $i):
                    itemLines.add(lines[$i].trim)
                    $i += 1
                ul.add(el("li", null, inline(itemLines.join(" "))))
            parent.add(ul)
            continue

        # ordered list
        if orderedPrefix(line):
            ol = el("ol")
            while $i <= n:
                pre = orderedPrefix(lines[$i])
                if not pre: break
                itemLines = List.mutable(lines[$i].trim[pre + 1:].trim)
                $i += 1
                while $i <= n and lines[$i].trim != "" and not startsBlock(lines, $i):
                    itemLines.add(lines[$i].trim)
                    $i += 1
                ol.add(el("li", null, inline(itemLines.join(" "))))
            parent.add(ol)
            continue

        # paragraph
        plines = List.mutable(t)
        $i += 1
        while $i <= n and not startsBlock(lines, $i):
            plines.add(lines[$i].trim)
            $i += 1
        parent.add(el("p", null, inline(plines.join(" "))))
    parent

# optional frontmatter delimited by `---` lines at the top of the file
splitFrontmatter = text ->
    clean = text.replace("\r\n", "\n").replace("\r", "\n")
    lines = clean.split("\n")
    meta = Map.mutable
    if lines.size >= 2 and lines[1].trim == "---":
        var $end = null
        var $i = 2
        while $i <= lines.size:
            if lines[$i].trim == "---":
                $end = $i
                break
            $i += 1
        if $end:
            2.to($end - 1): k ->
                l = lines[k]
                col = l.find(":")
                if col:
                    meta[l[:col - 1].trim] = l[col + 1:].trim
            return meta.toMap, lines[$end + 1:]
    return meta.toMap, lines

#. parseDoc(text): parse Markdown with optional `---` frontmatter; returns `{meta, dom}` where `dom` is a #dom.Node
parseDoc = text ->
    meta, lines = splitFrontmatter(text)
    root = el("doc")
    parseBlocks(lines, root)
    { meta=meta, dom=root }

#. parse(text): parse Markdown into a #dom.Node tree (skipping frontmatter if present)
parse = text -> parseDoc(text).dom

#. toHTML(text): render Markdown to HTML via #dom.Node
toHTML = text -> parse(text).toString("children")

{{ parse, parseDoc, toHTML, inline }}
