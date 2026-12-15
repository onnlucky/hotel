# Writes hotel.html: the browser build in rustvm/target/web (see build.sh) as one file.
#   python3 single.py <build dir> <vendor cache dir>
import base64, gzip, json, os, re, sys, urllib.request

out, vendor = sys.argv[1:]
page = open(os.path.join(out, "index.html")).read()

def script(js):
    assert "</script" not in js.lower() and "<!--" not in js, "cannot inline a script holding </script or <!--"
    return "<script>\n" + js + "\n</script>"

# the scripts of the page itself
for name in ["hotel.js", "graphics.js", "edits.js"]:
    tag = f'<script src="{name}"></script>'
    assert tag in page, tag
    page = page.replace(tag, script(open(os.path.join(out, name)).read()))

# the wasm and the modules: Hotel.start takes these instead of fetching them
def packed(name):
    data = gzip.compress(open(os.path.join(out, name), "rb").read(), 9, mtime=0)
    return base64.b64encode(data).decode()
embedded = script(
    "Hotel.embedded = (() => {\n"
    "  const unpack = b64 => fetch(\"data:application/octet-stream;base64,\" + b64)\n"
    "    .then(r => new Response(r.body.pipeThrough(new DecompressionStream(\"gzip\"))).arrayBuffer())\n"
    f"  return {{ wasm: unpack(\"{packed('hotel.wasm')}\"),\n"
    f"           modules: unpack(\"{packed('modules.bin')}\") }}\n"
    "})()")
tag = "<script>window.HOTEL_WASM = true</script>"
assert tag in page
page = page.replace(tag, tag + "\n" + embedded)

# CodeMirror: esm.sh answers https://esm.sh/*name@version with a module that re-exports its build
# (export * from "/*name@version/es2022/x.mjs"), which imports other packages by bare name only
m = re.search(r'<script type="importmap">\s*(\{.*?\})\s*</script>', page, re.S)
imports = json.loads(m.group(1))["imports"]
os.makedirs(vendor, exist_ok=True)

def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "hotel-build"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read().decode()

mapped = {}
for name, url in imports.items():
    cache = os.path.join(vendor, re.sub(r"[^A-Za-z0-9.@-]", "_", url.split("esm.sh/")[1]) + ".mjs")
    if not os.path.exists(cache):
        stub = get(url)
        build = re.search(r'export \* from "(/[^"]+\.mjs)"', stub)
        assert build, f"unexpected answer for {url}: {stub[:200]}"
        code = get("https://esm.sh" + build.group(1))
        assert set(re.findall(r'from "([^"]+)"', stub)) == {build.group(1)}, f"{url} re-exports more than its build"
        with open(cache, "w") as f:
            f.write(code)
    code = open(cache).read()
    # @lezer/lr reads process.env.LOG (debug output of its parser) from esm.sh's node polyfill
    code = re.sub(r'import (\S+) from "/node/process\.mjs";', r'const \1 = { env: {} };', code)
    for spec in re.findall(r'(?:from|import)\s*"([^"]+)"', code):
        assert spec in imports, f"{name} imports {spec}, which the import map does not have"
    mapped[name] = "data:text/javascript;base64," + base64.b64encode(code.encode()).decode()

importmap = json.dumps({"imports": mapped}, indent=1)
page = page[:m.start(1)] + importmap + page[m.end(1):]

dest = os.path.join(out, "hotel.html")
with open(dest, "w") as f:
    f.write(page)
print("hotel.html:", os.path.getsize(dest), "bytes")
