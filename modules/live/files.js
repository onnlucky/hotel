// Where the files of the live editor are kept (editor.js): a store lists, reads and writes them. There is one for the
// files of `tl --editor` (filestore.tl) and one for a WebDAV server; without any the editor has no files, only the
// text it shows. A plain script that defines one global, hotelFiles (and a node module, to test it).
//
// A store has: name, of its root; vmRoot, the directory the scripts see it as; and, with paths relative to the root
// ("" is the root, "src/a.tl" a file):
//   list(path)                          [{name, dir, size}]
//   read(path)                          {text, version}, {binary: why it is not text} or {missing: true}
//   versions(paths)                     the version of each now, null for one that is gone
//   write(path, text, version, force)   {version}, or {conflict: true} when the file is not (any more) that version
//                                       (null: there is no such file yet) and force is not set
//   mkdir(path), rename(path, to), remove(path)   remove takes a file or an empty directory
// They throw an Error that says what went wrong.
"use strict"
var hotelFiles = (() => {
  const join = (dir, name) => dir ? `${dir}/${name}` : name
  const dirOf = path => path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : ""
  const nameOf = path => path.slice(path.lastIndexOf("/") + 1)

  // bytes as text, or why they are not: saving what is no utf8 as text would damage it
  const MAX_TEXT = 5000000
  function textOf(bytes) {
    if (bytes.length > MAX_TEXT) return { binary: `too large to edit (${bytes.length} bytes)` }
    if (bytes.includes(0)) return { binary: "not a text file" }
    try { return { text: new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes) } }
    catch (e) { return { binary: "not a text file" } }
  }

  // the files of tl --editor; post(url, body) asks it, info is what it says about them (fileInfo in server.tl)
  function server(post, info) {
    const ask = async (what, body) => {
      const res = await post("/files/" + what, body)
      if (res.error) throw new Error(res.error)
      return res
    }
    return {
      name: nameOf(info.root) || "/",
      vmRoot: info.root === "/" ? "" : info.root,
      list: async path => (await ask("list", { path })).entries,
      read: path => ask("read", { path }),
      versions: async paths => (await ask("versions", { paths })).versions,
      write: (path, text, version, force = false) => ask("write", { path, text, version, force }),
      mkdir: path => ask("mkdir", { path }),
      rename: (path, to) => ask("rename", { path, to }),
      remove: path => ask("delete", { path }),
    }
  }

  // ---- WebDAV ----

  // the store in the directory base (a URL ending in /), or null when that does not support WebDAV
  async function findDav(base) {
    try {
      const r = await fetch(base, { method: "OPTIONS" })
      if (!r.ok || !r.headers.get("DAV")) return null
      const store = dav(base)
      await store.list("")
      return store
    } catch (e) { return null }
  }

  const PROPS = `<?xml version="1.0" encoding="utf-8"?><propfind xmlns="DAV:"><prop><resourcetype/><getcontentlength/><getetag/><getlastmodified/></prop></propfind>`
  const SAID = { 401: "not logged in", 403: "not allowed", 405: "not possible there", 409: "its directory does not exist", 412: "it is there already", 423: "it is locked", 507: "no space left" }

  function dav(base, parse = text => new DOMParser().parseFromString(text, "application/xml")) {
    const root = new URL(base)
    const url = path => new URL(path.split("/").map(encodeURIComponent).join("/"), root).href
    const dirUrl = path => path ? url(path) + "/" : root.href
    const ask = async (method, at, { headers = {}, body, ok = [] } = {}) => {
      const r = await fetch(at, { method, headers, body, cache: "no-store" })
      if (!r.ok && !ok.includes(r.status)) {
        throw new Error(`${method} ${decodeURIComponent(new URL(at).pathname)}: ${SAID[r.status] ?? `the server says ${r.status} ${r.statusText}`}`)
      }
      return r
    }
    // what is at a url: [{path (decoded, of the url), dir, size, version}]; null when nothing is
    const find = async (at, depth) => {
      const r = await ask("PROPFIND", at, { headers: { Depth: String(depth), "Content-Type": "application/xml" }, body: PROPS, ok: [404] })
      if (r.status === 404) return null
      const doc = parse(await r.text()), get = (e, name) => e.getElementsByTagNameNS("DAV:", name)[0]
      return [...doc.getElementsByTagNameNS("DAV:", "response")].map(e => {
        const text = name => get(e, name)?.textContent.trim() ?? ""
        return {
          path: decodeURIComponent(new URL(text("href"), at).pathname).replace(/\/$/, ""),
          dir: !!get(e, "collection"),
          size: Number(text("getcontentlength")) || 0,
          // without an ETag, what changes when the file does, as far as the server tells
          version: text("getetag") || `${text("getlastmodified")} ${text("getcontentlength")}`,
        }
      })
    }
    const versionAt = async path => { const e = (await find(url(path), 0))?.[0]; return e && !e.dir ? e.version : null }
    const list = async path => {
      const at = dirUrl(path), all = await find(at, 1)
      if (!all) throw new Error(`there is no ${path || "such directory"}`)
      const self = decodeURIComponent(new URL(at).pathname).replace(/\/$/, "")
      return all.filter(e => e.path !== self).map(({ path, dir, size }) => ({ name: nameOf(path), dir, size }))
        .sort((a, b) => a.name < b.name ? -1 : 1)
    }
    const readBytes = async path => {
      const r = await ask("GET", url(path), { ok: [404] })
      return r.status === 404 ? null : new Uint8Array(await r.arrayBuffer())
    }
    return {
      name: nameOf(decodeURIComponent(root.pathname).replace(/\/$/, "")) || root.host,
      vmRoot: "/files",
      list, readBytes,
      async read(path) {
        // the version first: if the file changes in between, saving says so
        const version = await versionAt(path)
        const bytes = version === null ? null : await readBytes(path)
        if (!bytes) return { missing: true }
        const t = textOf(bytes)
        return t.binary ? t : { text: t.text, version }
      },
      versions: paths => Promise.all(paths.map(versionAt)),
      async write(path, text, version, force = false) {
        const headers = { "Content-Type": "text/plain; charset=utf-8" }
        if (!force) {
          // not all servers look at If-Match, and a weak ETag never matches
          if (await versionAt(path) !== version) return { conflict: true }
          if (version === null) headers["If-None-Match"] = "*"
          else if (/^"/.test(version)) headers["If-Match"] = version
        }
        const r = await ask("PUT", url(path), { headers, body: text, ok: [412] })
        if (r.status === 412) return { conflict: true }
        return { version: await versionAt(path) }
      },
      mkdir: async path => { await ask("MKCOL", dirUrl(path)) },
      async rename(path, to) {
        const dir = (await find(url(path), 0))?.[0]?.dir
        await ask("MOVE", dir ? dirUrl(path) : url(path), { headers: { Destination: dir ? dirUrl(to) : url(to), Overwrite: "F" } })
      },
      async remove(path) {
        const dir = (await find(url(path), 0))?.[0]?.dir
        // DELETE takes all that is in it along
        if (dir && (await list(path)).length) throw new Error(`${path} is not empty`)
        await ask("DELETE", dir ? dirUrl(path) : url(path))
      },
    }
  }

  // all files below a directory, breadth first, at most max of them; skip(name) leaves a directory out
  async function walk(store, skip, max = 5000) {
    const files = [], dirs = [""]
    while (dirs.length && files.length < max) {
      const some = dirs.splice(0, 8)
      const lists = await Promise.all(some.map(d => store.list(d).catch(() => [])))
      lists.forEach((l, k) => l.forEach(e => {
        const path = join(some[k], e.name)
        if (!e.dir) files.push(path)
        else if (!skip(e.name)) dirs.push(path)
      }))
    }
    return files.slice(0, max)
  }

  return { server, findDav, dav, walk, join, dirOf, nameOf }
})()
if (typeof window !== "undefined") window.hotelFiles = hotelFiles
if (typeof module !== "undefined") module.exports = hotelFiles
