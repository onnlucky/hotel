# Build website/*.md into HTML pages using modules/markdown.tl and modules/dom.tl.
#
#   ./tl website/build.tl [out_dir]      (defaults to rustvm/target/web)
#
# Pages containing ```hotel code blocks automatically include hotel.css, hotel.js, and
# Hotel.upgrade("pre.hotel", { shared: true }) so multiple code blocks on a page share one scope.
# Pages without ```hotel blocks (like reference.md) are pure HTML + CSS with no JavaScript.

io.chdir(".")
SITE = (
    file, fn, line = Task.stacktrace.get(1)
    cwd = Task.locals.cwd
    cwd = { cwd.endsWith("/.") }: cwd[:-3]
          {                    }: cwd
    { file.startsWith("/") }: dirname(file)
    {                      }: dirname("$cwd/$file")
)
HOTEL = dirname(SITE)
OUT = args.get(1, "$HOTEL/rustvm/target/web")
VER = (
    arg = args.get(2, null)
    { arg != null }: arg
    {             }: (
        verOut, verCode = io.shell("git rev-parse --short HEAD", dir=HOTEL, allowerror=true)
        { verCode == 0 }: verOut.trim
        {              }: ""
    )
)
Q = { VER != "" }: "?v=$VER"
    {           }: ""
io.mkdir(OUT, parents=true)

el = name, attrs(=null), children(=null) -> dom.Node.new(name, attrs, children)
raw = s -> dom.Text.new(s)
txt = s -> dom.Text.new(html.escape(s))
link = label, href, external(=false) ->
    attrs = Map.mutable(href=href)
    if external:
        attrs["target"] = "_blank"
        attrs["rel"] = "noopener"
    el("a", attrs, txt(label))

PAGE_CSS = """
    :root {
      --page-bg: #fbfaf7;
      --page-fg: #24292f;
      --page-muted: #6e7781;
      --page-line: #e4e1da;
      --page-panel: #f3f1ec;
      --page-accent: #0969da;
    }
    @media (prefers-color-scheme: dark) {
      :root {
        --page-bg: #16181c;
        --page-fg: #e6edf3;
        --page-muted: #8b949e;
        --page-line: #2d333b;
        --page-panel: #1e2228;
        --page-accent: #58a6ff;
      }
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      background: var(--page-bg);
      color: var(--page-fg);
      font: 15px/1.55 -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    }
    main {
      max-width: 840px;
      margin: 0 auto;
      padding: 24px 20px 64px;
    }
    main > header {
      display: flex;
      flex-wrap: wrap;
      align-items: baseline;
      justify-content: space-between;
      gap: 12px;
      padding-bottom: 14px;
      border-bottom: 1px solid var(--page-line);
      margin-bottom: 18px;
    }
    main > header h1 {
      font-size: 22px;
      margin: 0;
      font-weight: 600;
    }
    main > header nav {
      display: flex;
      gap: 16px;
      font-size: 14px;
    }
    a {
      color: var(--page-accent);
      text-decoration: none;
    }
    a:hover { text-decoration: underline; }
    h2 {
      font-size: 18px;
      margin: 34px 0 10px;
      padding-bottom: 4px;
      border-bottom: 1px solid var(--page-line);
    }
    h3 {
      font-size: 15px;
      margin: 20px 0 6px;
    }
    p { margin: 8px 0 10px; }
    img { max-width: 100%; height: auto; }
    ul, ol { margin: 8px 0 12px; padding-left: 20px; }
    li { margin: 4px 0; }
    blockquote {
      margin: 12px 0;
      padding: 2px 14px;
      border-left: 3px solid var(--page-line);
      color: var(--page-muted);
    }
    hr {
      border: none;
      border-top: 1px solid var(--page-line);
      margin: 24px 0;
    }
    code, pre.static {
      font-family: ui-monospace, Menlo, Consolas, monospace;
      font-size: 13.5px;
    }
    p code, li code, td code, th code, h2 code, h3 code {
      background: var(--page-panel);
      padding: 1px 4px;
      border-radius: 4px;
    }
    pre.static {
      background: var(--page-panel);
      border: 1px solid var(--page-line);
      border-radius: 6px;
      padding: 12px 14px;
      overflow-x: auto;
      line-height: 1.45;
      margin: 10px 0 14px;
    }
    pre.static code { background: none; padding: 0; }
    table {
      width: 100%;
      border-collapse: collapse;
      margin: 10px 0 16px;
      font-size: 14px;
    }
    th, td {
      text-align: left;
      vertical-align: top;
      padding: 6px 10px;
      border-bottom: 1px solid var(--page-line);
    }
    th {
      color: var(--page-muted);
      font-weight: 600;
      font-size: 13px;
    }
    td:first-child { white-space: nowrap; }
    footer {
      margin-top: 48px;
      padding-top: 14px;
      border-top: 1px solid var(--page-line);
      font-size: 13px;
      color: var(--page-muted);
      display: flex;
      justify-content: space-between;
      flex-wrap: wrap;
      gap: 12px;
    }
    """

renderPage = mdFile ->
    slug = mdFile[:-4]
    parsed = markdown.parseDoc(io.File("$SITE/$mdFile").readString)
    meta = parsed.meta
    content = parsed.dom

    hasLive = content.find("pre.hotel") != null
    shared = meta.get("shared", "true") != "false"
    title = meta.get("title", slug)
    heading = meta.get("heading", title)

    head = el("head", null, [
        el("meta", [charset="utf-8"]),
        el("meta", [name="viewport", content="width=device-width, initial-scale=1"]),
        el("title", null, txt(title))
    ])
    if hasLive: head.add(el("link", [rel="stylesheet", href="hotel.css$Q"]))
    head.add(el("style", null, raw("\n" + PAGE_CSS + "\n")))

    nav = el("nav")
    if slug != "reference": nav.add(link("Reference", "reference.html"))
    nav.add(link("Live editor", "./"))
    nav.add(link("GitHub", "https://github.com/onnlucky/hotel", true))

    mainEl = el("main", null, el("header", null, [
        el("h1", null, txt(heading)),
        nav
    ]))

    # move parsed markdown DOM nodes into <main>
    kids = List.mutable
    content.each: child -> kids.add(child)
    kids.each: child ->
        child.remove
        mainEl.add(child)

    footerRight = el("span")
    if slug != "reference":
        footerRight.add(link("Reference", "reference.html"))
        footerRight.add(txt(" · "))
    footerRight.add(link("Live editor", "./"))
    footerRight.add(txt(" · "))
    footerRight.add(link("github.com/onnlucky/hotel", "https://github.com/onnlucky/hotel", true))

    footerLeft = el("span")
    if meta.has("footer"):
        footerLeft.add(markdown.inline(meta["footer"]))
    else:
        footerLeft.add(txt("hotel programming language"))

    mainEl.add(el("footer", null, [footerLeft, footerRight]))

    body = el("body", null, mainEl)
    if hasLive:
        body.add(el("script", [src="hotel.js$Q"]))
        boot = { shared }: 'Hotel.upgrade("pre.hotel", { shared: true })'
               {        }: 'Hotel.upgrade("pre.hotel")'
        body.add(el("script", null, raw(boot)))

    page = el("html", [lang="en"], [head, body])
    "<!doctype html>\n" + page.toString

IMAGE_EXTS = [".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp", ".avif", ".ico"]
isImage = name ->
    low = name.lower
    IMAGE_EXTS.any(ext -> low.endsWith(ext))

mdFiles = List.mutable
io.Dir(SITE).each: name ->
    if name.endsWith(".md"): mdFiles.add(name)

built = List.mutable
mdFiles.sort.each: name ->
    outName = name[:-4] + ".html"
    io.File("$OUT/$outName").write(renderPage(name))
    built.add(outName)

copied = List.mutable
copyImages = relDir ->
    srcDir = { relDir == "" }: SITE
             {              }: "$SITE/$relDir"
    names = List.mutable
    io.Dir(srcDir).each: name ->
        if not name.startsWith("."): names.add(name)
    names.sort.each: name ->
        rel = { relDir == "" }: name
              {              }: "$relDir/$name"
        src = "$SITE/$rel"
        p = io.Path(src)
        if p.isDir:
            copyImages(rel)
        else if p.isFile and isImage(name):
            dst = "$OUT/$rel"
            io.mkdir(dirname(dst), parents=true)
            io.File(dst).write(io.File(src).read)
            copied.add(rel)

copyImages("")

imgNote = { copied.isEmpty }: ""
          {                }: "; copied $(copied.size) image$(bool(copied.size == 1, "", "s")) ($(copied.join(", ")))"
print "website: rendered $(built.size) pages ($(built.join(", ")))$imgNote"
