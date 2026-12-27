// A small WebDAV server for one directory, to try the browser build of the live editor with files:
//   node test/webdav.mjs target/web some/project [port]
// The page is served from the first directory, in the place of the second: /index.html is the editor when the
// project has none, everything else is the project. Only for localhost, and only what the editor needs of WebDAV.
import http from "node:http"
import fs from "node:fs"
import path from "node:path"

const [web, root, port = "8020"] = process.argv.slice(2)
if (!root) { console.error("usage: node test/webdav.mjs web-directory project-directory [port]"); process.exit(1) }
const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".wasm": "application/wasm" }
const esc = s => s.replace(/&/g, "&amp;").replace(/</g, "&lt;")
const etag = s => `"${s.mtimeMs.toString(36)}-${s.size}"`
const stat = f => fs.statSync(f, { throwIfNoEntry: false })
// the file a url names, below root
const fileOf = url => {
  const f = path.join(root, path.normalize("/" + decodeURIComponent(new URL(url, "http://localhost").pathname)))
  return f.replace(/\/$/, "")
}

http.createServer(async (req, res) => {
  const say = (status, body = "", headers = {}) => { res.writeHead(status, headers); res.end(body) }
  if (!/^(localhost|127\.0\.0\.1)(:|$)/.test(req.headers.host ?? "")) return say(403)
  const chunks = []
  for await (const c of req) chunks.push(c)
  const file = fileOf(req.url), s = stat(file)
  const { "if-match": match, "if-none-match": none, destination, overwrite, depth } = req.headers
  try {
    switch (req.method) {
      case "OPTIONS": return say(200, "", { DAV: "1", Allow: "OPTIONS, GET, PUT, DELETE, PROPFIND, MKCOL, MOVE" })
      case "GET": case "HEAD": {
        const page = path.join(web, path.normalize("/" + decodeURIComponent(new URL(req.url, "http://localhost").pathname)).replace(/\/$/, "/index.html"))
        const from = s?.isFile() ? file : stat(page)?.isFile() ? page : null
        if (!from) return say(404)
        return say(200, req.method === "HEAD" ? "" : fs.readFileSync(from), { "Content-Type": TYPES[path.extname(from)] ?? "application/octet-stream", ETag: etag(stat(from)) })
      }
      case "PROPFIND": {
        if (!s) return say(404)
        const base = "/" + path.relative(root, file), one = (at, s) => `<D:response><D:href>${esc(encodeURI(at + (s.isDirectory() && at !== "/" ? "/" : "")))}</D:href><D:propstat><D:prop>`
          + (s.isDirectory() ? "<D:resourcetype><D:collection/></D:resourcetype>" : `<D:resourcetype/><D:getcontentlength>${s.size}</D:getcontentlength><D:getetag>${etag(s)}</D:getetag>`)
          + `<D:getlastmodified>${s.mtime.toUTCString()}</D:getlastmodified></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>`
        const below = depth === "1" && s.isDirectory() ? fs.readdirSync(file).map(n => one(path.posix.join(base, n), stat(path.join(file, n)))) : []
        return say(207, `<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:">${one(base, s)}${below.join("")}</D:multistatus>`, { "Content-Type": "application/xml; charset=utf-8" })
      }
      case "PUT":
        if ((none === "*" && s) || (match && (!s || etag(s) !== match))) return say(412)
        if (!stat(path.dirname(file))?.isDirectory()) return say(409)
        fs.writeFileSync(file, Buffer.concat(chunks))
        return say(s ? 204 : 201)
      case "MKCOL":
        if (s) return say(405)
        if (!stat(path.dirname(file))) return say(409)
        fs.mkdirSync(file)
        return say(201)
      case "MOVE": {
        const to = fileOf(destination)
        if (!s) return say(404)
        if (stat(to) && overwrite === "F") return say(412)
        if (!stat(path.dirname(to))) return say(409)
        fs.renameSync(file, to)
        return say(201)
      }
      case "DELETE":
        if (!s) return say(404)
        // (never more than the editor asks for: it only deletes empty directories)
        s.isDirectory() ? fs.rmdirSync(file) : fs.unlinkSync(file)
        return say(204)
    }
    say(405)
  } catch (e) { say(500, String(e.message)) }
}).listen(Number(port), "127.0.0.1", () => console.log(`http://localhost:${port}/ : ${root}`))
