// Text transforms for the live editor (index.html): scanning the brackets of hotel code, formatting
// it, re-indenting pasted code, and a best-effort translation of Python, JavaScript, Rust and Go into
// hotel. A plain script that defines one global, hotelEdits (and a node module, to test it).
//
// The translation is syntax only: braces become indentation, functions `name = a, b ->`, blocks
// `:`, anonymous functions `->`, literals hotel's; it knows no APIs (except print), and leaves
// indexing, mutability of collections and such to be fixed by hand.
"use strict"
var hotelEdits = (() => {
  const INDENT = 4
  const spaces = n => " ".repeat(Math.max(0, n))
  const leading = s => /^[ \t]*/.exec(s)[0].length

  // ---- the brackets of hotel code ----

  // the brackets of text (a line, or more): code, strings with their $( ) parts, 'text' (no $), # and
  // (# #) comments. open: the brackets still open at the end, as {ch, at} ('"' for a string, "$(" for
  // a $( ) in one), unmatched: the closing brackets that close nothing, comment: where the last line
  // comment starts (-1 if none)
  const OPENS = { ")": "(", "]": "[", "}": "{" }
  function scanBrackets(text) {
    const open = []
    let unmatched = 0, comment = -1
    for (let i = 0; i < text.length; i++) {
      const ch = text[i], top = open.length ? open[open.length - 1].ch : null
      if (top === '"') {
        if (ch === "\\") i++
        else if (ch === '"') open.pop()
        else if (ch === "$" && text[i + 1] === "$") i++
        else if (ch === "$" && text[i + 1] === "(") { open.push({ ch: "$(", at: i }); i++ }
        continue
      }
      const triple = text.startsWith('"""', i) ? '"""' : text.startsWith("'''", i) ? "'''" : null
      if (triple) { // a text of several lines, up to a line starting with the same quotes
        const end = new RegExp("\\n[ \\t]*" + triple, "g"); end.lastIndex = i + 3
        const m = end.exec(text)
        if (!m) { open.push({ ch: '"', at: i }); break }
        i = m.index + m[0].length - 1
      }
      else if (ch === '"') open.push({ ch, at: i })
      else if (ch === "'") { const m = /'(\\.|[^'\\\n])*'/y; m.lastIndex = i; if (m.exec(text)) i = m.lastIndex - 1 }
      else if (ch === "(" && text[i + 1] === "#") {
        const close = text.indexOf("#)", i + 2), eol = text.indexOf("\n", i)
        if (close >= 0 && (eol < 0 || close < eol)) { i = close + 1; continue }
        comment = i
        if (eol < 0) break
        i = eol
      } else if (ch === "#") {
        comment = i
        const eol = text.indexOf("\n", i)
        if (eol < 0) break
        i = eol
      } else if (ch === "(" || ch === "[" || ch === "{") open.push({ ch, at: i })
      else if (OPENS[ch]) {
        const want = OPENS[ch]
        // close the bracket it belongs to, the ones open inside it count as not closed (but not
        // past the start of a string: that ) is just unmatched)
        let j = open.length - 1
        while (j >= 0 && open[j].ch !== want && !(want === "(" && open[j].ch === "$(") && open[j].ch !== '"') j--
        if (j < 0 || open[j].ch === '"') { unmatched++; continue }
        unmatched += open.length - 1 - j
        open.length = j
      }
    }
    return { open, unmatched, comment }
  }

  // the code of a line without its comment, trimmed at the end
  const codeOf = line => { const c = scanBrackets(line).comment; return (c < 0 ? line : line.slice(0, c)).trimEnd() }
  // whether code (of a line) ends in what starts a body on the lines below it: `:` or `->`
  const opensBody = code => /(:|->)$/.test(code.trimEnd())

  // ---- formatting ----

  // lines inside a ### comment ### are kept as they are, so are the lines of a """ or ''' text
  // (their indentation is part of the text) up to and with the line of its closing quotes
  function verbatimLines(lines) {
    let inBlock = false, inText = null
    return lines.map(l => {
      const t = l.trim()
      if (inText) { if (t.startsWith(inText)) inText = null; return true }
      if (inBlock) { if (t.includes("###")) inBlock = false; return true }
      const opens = !t.startsWith("#") && /("""|''')$/.exec(codeOf(l))
      if (opens) { inText = opens[1]; return false }
      if (t.startsWith("###")) { if (!t.slice(3).includes("###")) inBlock = true; return true }
      return false
    })
  }
  // how lines are nested, from their indents (null for lines that do not count): for each, which line
  // it is inside of and whether it is deeper, as deep or less deep than the one before. Formatting
  // must not change this
  function structure(indents) {
    const sig = [], stack = []
    let prev = null
    indents.forEach((ind, i) => {
      if (ind === null) return
      while (stack.length && indents[stack[stack.length - 1]] >= ind) stack.pop()
      sig.push(`${i}:${stack.length ? stack[stack.length - 1] : -1}:${prev === null ? 0 : Math.sign(ind - indents[prev])}`)
      stack.push(i); prev = i
    })
    return sig.join(",")
  }
  // the parts of a line: code, and the rest (strings, chars, comments) as they are
  function segments(text) {
    const parts = []
    let code = "", i = 0
    const rest = s => { if (code) parts.push({ code: true, text: code }); code = ""; parts.push({ code: false, text: s }) }
    while (i < text.length) {
      const ch = text[i]
      if (ch === '"') {
        let j = i + 1, depth = 0
        for (; j < text.length; j++) {
          const c = text[j]
          if (c === "\\") { j++; continue }
          if (depth === 0 && c === '"') break
          if (c === "$" && text[j + 1] === "(") { depth++; j++ } else if (depth && c === "(") depth++
          else if (depth && c === ")") depth--
        }
        rest(text.slice(i, j + 1)); i = j + 1; continue
      }
      if (ch === "'") { const re = /'(\\.|[^'\\\n])*'/y; re.lastIndex = i; const m = re.exec(text); if (m) { rest(m[0]); i = re.lastIndex; continue } }
      if (ch === "(" && text[i + 1] === "#") {
        const close = text.indexOf("#)", i + 2)
        const end = close < 0 ? text.length : close + 2
        rest(text.slice(i, end)); i = end; continue
      }
      if (ch === "#") { rest(text.slice(i)); break }
      code += ch; i++
    }
    if (code) parts.push({ code: true, text: code })
    return parts
  }
  // spacing in a line of code: `a, b`, `x -> y`, and around the = of an assignment (statement says
  // the line is a statement, not the inside of a list or call)
  function tidy(text, statement) {
    const parts = segments(text)
    parts.forEach((p, k) => {
      if (!p.code) return
      let t = p.text
      t = t.replace(/\s+,/g, ",").replace(/,(?=[^\s,)\]])/g, ", ")
      if (t.endsWith(",") && k + 1 < parts.length) t += " "
      t = t.replace(/([^\s(\-=<])->/g, "$1 ->").replace(/->(?=[^\s)])/g, "-> ")
      if (statement && k === 0)
        t = t.replace(/^((?:var\s+)?[\w$.]+(?:\s*,\s*(?:var\s+)?[\w$]+)*)\s*(\/\/|\*\*|<<|>>>|>>|[-+*\/%&|^])?=(?![=>])\s*/,
          (m, names, op) => `${names.replace(/\s*,\s*/g, ", ")} ${op ?? ""}= `)
      p.text = t
    })
    return parts.map(p => p.text).join("").trimEnd()
  }
  // formats lines from to to (1-based, inclusive) of text: indents bodies by 4 (lines that go on
  // with the line above keep their place relative to it), spaces after commas, around -> and the =
  // of assignments, no spaces at the end of lines, at most two empty lines in a row. Returns
  // {lines}: the new text of every line of text, null for a line that goes, or {error} when that
  // would change how the lines are nested
  function format(text, from = 1, to = Infinity) {
    const lines = text.split("\n"), keep = verbatimLines(lines)
    const inRange = i => i + 1 >= from && i + 1 <= to
    const isCode = i => !keep[i] && codeOf(lines[i]).trim() !== ""
    const old = lines.map((l, i) => isCode(i) ? leading(l) : null)
    const nu = old.slice(), statement = old.map(() => false)
    const stack = [{ old: 0, nu: 0, statement: true }]
    let prev = -1
    for (let i = 0; i < lines.length; i++) {
      if (old[i] === null) continue
      const ind = old[i]
      while (stack.length > 1 && stack[stack.length - 1].old > ind) stack.pop()
      const top = stack[stack.length - 1]
      let n = top.nu
      if (top.old < ind) {
        const body = prev >= 0 && opensBody(codeOf(lines[prev]))
        n = body ? top.nu + INDENT : top.nu + (ind - top.old)
        stack.push({ old: ind, nu: n, statement: body })
      }
      const level = stack[stack.length - 1]
      if (!inRange(i)) { n = ind; level.nu = ind }
      nu[i] = n; statement[i] = level.statement; prev = i
    }
    if (structure(old) !== structure(nu)) return { error: "formatting would change how the lines are nested" }
    const out = lines.slice()
    let blanks = 0
    for (let i = 0; i < lines.length; i++) {
      if (!inRange(i)) { blanks = lines[i].trim() ? 0 : blanks + 1; continue }
      if (keep[i]) { blanks = 0; continue }
      const text = lines[i].trim()
      if (!text) { out[i] = ++blanks > 2 ? null : ""; continue }
      blanks = 0
      let ind = nu[i]
      if (old[i] === null) {
        // a comment line: as the code line after it when it was at its indent, else as the one before
        const next = old.findIndex((o, j) => j > i && o !== null), before = old.findLastIndex((o, j) => j < i && o !== null)
        const c = leading(lines[i])
        ind = next >= 0 && old[next] === c ? nu[next] : before >= 0 ? c + nu[before] - old[before] : c
      }
      // a line the next one goes on from keeps its spacing (that may line things up)
      const next = old.findIndex((o, j) => j > i && o !== null)
      const goesOn = old[i] !== null && next >= 0 && old[next] > old[i] && !opensBody(codeOf(lines[i]))
      out[i] = spaces(ind) + (goesOn || old[i] === null ? text : tidy(text, statement[i]))
    }
    return { lines: out }
  }

  // ---- pasting ----

  // text re-indented for pasting at indent: its lines keep their indentation relative to each other.
  // inline: the first line goes after text on the line, so it is not indented. A first line without
  // indentation above indented ones was copied from the middle of a line: it counts as one level less
  // than them when it starts a body or opens a bracket, else as deep
  function reindent(text, indent, inline) {
    const lines = text.replace(/\r\n?/g, "\n").split("\n")
      .map(l => l.replace(/^[ \t]+/, w => w.replace(/\t/g, spaces(INDENT))))
    const rest = lines.slice(1).filter(l => l.trim())
    const minRest = rest.length ? Math.min(...rest.map(leading)) : 0
    let first = leading(lines[0])
    if (first === 0 && rest.length && minRest > 0 && lines[0].trim())
      first = opensBody(codeOf(lines[0])) || /[(\[{]$/.test(codeOf(lines[0])) ? Math.max(0, minRest - INDENT) : minRest
    const base = rest.length ? Math.min(first, minRest) : first
    return lines.map((l, i) => {
      if (i === 0) return inline ? l.trimStart() : indent + spaces(first - base) + l.trimStart()
      return l.trim() ? indent + spaces(leading(l) - base) + l.trim() : ""
    }).join("\n")
  }

  // ---- translating Python, JavaScript, Rust and Go ----

  // which of the languages text looks like the most: {lang, score}, or null if none
  function detect(text) {
    const score = { python: 0, javascript: 0, rust: 0, go: 0 }
    const add = (lang, re, w = 1) => { const m = text.match(re); if (m) score[lang] += m.length * w }
    add("python", /^\s*def \w+\s*\(.*\)\s*(->.*)?:[ \t]*(#.*)?$/gm, 4)
    add("python", /^\s*(elif|if|while|for|with|try|except|else)\b[^{\n]*:[ \t]*(#.*)?$/gm, 2)
    add("python", /\bself\./g, 2)
    add("python", /^\s*(from \S+ )?import \w[\w.]*(\s+as\s+\w+)?\s*$/gm, 2)
    add("python", /\b(None|True|False|elif|lambda|nonlocal)\b/g, 2)
    add("python", /^\s*#/gm, 0.5)
    add("javascript", /\bfunction\b/g, 3)
    add("javascript", /\b(const|let|var)\s+[\w${[]/g, 2)
    add("javascript", /===|!==|=>/g, 2)
    add("javascript", /\bconsole\.\w+\(/g, 4)
    add("javascript", /\b(document|window|require|export|undefined|async|await|typeof)\b/g, 2)
    add("rust", /\bfn\s+\w+/g, 4)
    add("rust", /\blet\s+mut\b/g, 4)
    add("rust", /\b(impl|pub|struct|enum|trait|match|mut|usize|isize|i32|i64|u8|u32|u64|f64)\b/g, 2)
    add("rust", /\b\w+!\s*[(\[{]/g, 3)
    add("rust", /&(mut\s+)?self\b|::|->\s*[A-Z&(]/g, 2)
    add("go", /\bfunc\b/g, 4)
    add("go", /:=/g, 3)
    add("go", /^package\s+\w+/gm, 6)
    add("go", /\bfmt\.\w+/g, 4)
    add("go", /\b(range|nil|chan|defer|go)\b/g, 2)
    add("go", /\[\][\w*]+\{?/g, 2)
    // hotel itself: `name = a, b ->`, `xs.each: x ->`, `[a=1]`
    const hotel = (text.match(/(=|:)\s*([\w$]+(\(=[^)]*\))?\s*,\s*)*[\w$]*\s*->/g) || []).length * 3
    let best = null
    for (const lang in score) if (!best || score[lang] > score[best]) best = lang
    if (score[best] < 3 || score[best] <= hotel) return null
    return { lang: best, score: score[best] }
  }

  // tokens: {k: kind, v: text, sp: space before, col}. Kinds: id, num, str (hotel text already), op,
  // cm (comment text), cmb (a comment of several lines, v the lines), mac (rust macro name), attr
  // (rust #[...], dropped), eol, nl (a line break inside brackets), h (hotel text made here)
  const tok = (k, v, sp) => ({ k, v, sp: !!sp })
  const H = (v, sp) => tok("h", v, sp)
  const OPS = ["...", "..=", "**=", "//=", ">>>=", "<<=", ">>=", "===", "!==", ">>>", "->", "=>", "::", ":=",
    "==", "!=", "<=", ">=", "&&", "||", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "**",
    "//", "<<", ">>", "?.", "??", ".."].sort((a, b) => b.length - a.length)
  const RUST_SUFFIX = /(i8|i16|i32|i64|i128|isize|u8|u16|u32|u64|u128|usize|f32|f64)$/

  // a character of a string literal as hotel writes it
  const hotelChar = ch => ch === '"' ? '\\"' : ch === "$" ? "\\$" : ch === "\n" ? "\\n" : ch === "\t" ? "\\t" : ch
  // the escape \e of a quoted string as hotel writes it
  const hotelEscape = e => e === "'" || e === "`" ? e : e === "\n" ? "" : e === "$" ? "\\$" : "\\" + e
  // an interpolated expression: $name when that is unambiguous, else $(expr)
  const interpolate = (e, next) => /^[A-Za-z_]\w*$/.test(e) && !/^[\w$.(\[]/.test(next) ? "$" + e : `$(${e})`
  const hotelString = parts => '"' + parts.map((p, k) => p.lit !== undefined ? p.lit : interpolate(p.expr, parts[k + 1]?.lit ?? "")).join("") + '"'

  function lex(src, lang) {
    const toks = [], n = src.length
    let i = 0, sp = false, col0 = 0, start = 0
    const push = (k, v, extra) => { const t = { k, v, sp, col: start - col0, ...extra }; toks.push(t); sp = false; return t }
    const prevSig = () => { for (let j = toks.length - 1; j >= 0; j--) if (toks[j].k !== "cm") return toks[j]; return null }
    // the expression in an interpolation, from j (after its opening brace) to its closing brace
    const interpolation = (j, close) => {
      let depth = 0, k = j
      for (; k < n; k++) {
        const c = src[k]
        if (c === '"' || c === "'") { const q = c; k++; while (k < n && src[k] !== q) { if (src[k] === "\\") k++; k++ } continue }
        if (c === "(" || c === "[" || c === "{") depth++
        else if (c === ")" || c === "]") depth--
        else if (c === close && depth === 0) break
        else if (c === "}") depth--
      }
      return k
    }
    // a quoted string from j (its first character) to the quote q; raw: backslashes are themselves;
    // f: {expr} interpolates (python f-strings), dollar: ${expr} does (javascript templates)
    const quoted = (j, q, { raw, f, dollar } = {}) => {
      const parts = []
      let lit = ""
      while (j < n && !src.startsWith(q, j)) {
        const ch = src[j]
        if (ch === "\\" && raw) { lit += "\\\\"; j++; continue }
        if (ch === "\\") { lit += hotelEscape(src[j + 1] ?? ""); j += 2; continue }
        if (f && (ch === "{" || ch === "}") && src[j + 1] === ch) { lit += ch; j += 2; continue }
        if ((f && ch === "{") || (dollar && ch === "$" && src[j + 1] === "{")) {
          const from = j + (f ? 1 : 2), end = interpolation(from, "}")
          let e = src.slice(from, end)
          if (f) e = e.replace(/(![rsa])?(:[^\]})]*)?$/, "").replace(/=$/, "") // !r, :spec, = of python f-strings
          parts.push({ lit }, { expr: exprText(e, lang) }); lit = ""
          j = end + 1; continue
        }
        lit += hotelChar(ch); j++
      }
      parts.push({ lit })
      return { end: j + q.length, v: hotelString(parts) }
    }
    while (i < n) {
      const c = src[i]
      start = i
      if (c === "\n") { push("eol", "\n"); i++; col0 = i; continue }
      if (c === " " || c === "\t" || c === "\r" || c === "\f") { i++; sp = true; continue }
      if (lang === "python" && c === "\\" && src[i + 1] === "\n") { i += 2; col0 = i; sp = true; continue }
      // comments
      if ((lang === "python" && c === "#") || (lang !== "python" && src.startsWith("//", i))) {
        let e = src.indexOf("\n", i)
        if (e < 0) e = n
        push("cm", src.slice(i, e).replace(/^(#|\/\/)\/?!?\s?/, "").trimEnd())
        i = e; continue
      }
      if (lang !== "python" && src.startsWith("/*", i)) {
        let e = src.indexOf("*/", i + 2)
        if (e < 0) e = n
        const lines = src.slice(i + 2, e).replace(/^\*/, "").split("\n").map(l => l.replace(/^\s*\* ?/, "").trimEnd())
        while (lines.length && !lines[0].trim()) lines.shift()
        while (lines.length && !lines[lines.length - 1].trim()) lines.pop()
        if (lines.length > 1) push("cmb", lines)
        else push("cm", (lines[0] ?? "").trim(), { inline: true })
        i = e + 2; continue
      }
      if (lang === "rust" && c === "#" && (src[i + 1] === "[" || src.startsWith("#![", i))) {
        let j = src.indexOf("[", i), depth = 0
        for (; j < n; j++) { if (src[j] === "[") depth++; else if (src[j] === "]" && --depth === 0) break }
        push("attr", src.slice(i, j + 1)); i = j + 1; continue
      }
      // strings
      let m
      if (lang === "python" && (m = /^([rRbBuUfF]{0,2})('''|"""|'|")/.exec(src.slice(i, i + 5)))) {
        const s = quoted(i + m[0].length, m[2], { raw: /r/i.test(m[1]), f: /f/i.test(m[1]) })
        push("str", s.v, { triple: m[2].length === 3 }); i = s.end; continue
      }
      if (lang === "javascript" && (c === '"' || c === "'" || c === "`")) {
        const s = quoted(i + 1, c, { dollar: c === "`" })
        push("str", s.v); i = s.end; continue
      }
      if (lang === "rust" && (m = /^(b?r(#*)")/.exec(src.slice(i, i + 12)))) {
        const s = quoted(i + m[0].length, '"' + m[2], { raw: true })
        push("str", s.v); i = s.end; continue
      }
      if ((lang === "rust" || lang === "go") && (c === '"' || (c === "b" && src[i + 1] === '"' && lang === "rust"))) {
        const s = quoted(i + (c === "b" ? 2 : 1), '"')
        push("str", s.v); i = s.end; continue
      }
      if (lang === "go" && c === "`") {
        const s = quoted(i + 1, "`", { raw: true })
        push("str", s.v); i = s.end; continue
      }
      if ((lang === "rust" || lang === "go") && c === "'") {
        if ((m = /^'(\\u\{[0-9a-fA-F]+\}|\\.|[^'\\])'/.exec(src.slice(i, i + 12)))) { push("str", m[0]); i += m[0].length; continue }
        if (lang === "rust" && (m = /^'\w+/.exec(src.slice(i)))) { push("life", m[0]); i += m[0].length; continue }
      }
      // javascript regular expressions: a / where a value starts
      if (lang === "javascript" && c === "/") {
        const p = prevSig()
        if (!p || p.k === "eol" || (p.k === "op" && !")]}".includes(p.v)) || (p.k === "id" && /^(return|typeof|case|in|of)$/.test(p.v))) {
          let j = i + 1, cls = false
          for (; j < n && src[j] !== "\n"; j++) {
            if (src[j] === "\\") { j++; continue }
            if (src[j] === "[") cls = true
            else if (src[j] === "]") cls = false
            else if (src[j] === "/" && !cls) break
          }
          if (src[j] === "/") {
            const body = src.slice(i + 1, j).replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\$/g, "\\$")
            while (/[a-z]/.test(src[j + 1] ?? "")) j++
            push("str", `Regex("${body}")`); i = j + 1; continue
          }
        }
      }
      // numbers
      if ((m = /^(0[xX][0-9a-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|\d[\d_]*(\.\d[\d_]*)?([eE][+-]?\d+)?)([a-zA-Z]\w*)?/.exec(src.slice(i, i + 64))) && /\d/.test(c)) {
        let v = m[1]
        if (/^0[oO]/.test(v)) v = String(parseInt(v.slice(2).replace(/_/g, ""), 8))
        let suffix = m[4] ?? ""
        if (suffix && !(lang === "rust" && RUST_SUFFIX.test(suffix)) && !(suffix === "n" && lang === "javascript") && !/^[jJlL]$/.test(suffix)) {
          // 1e5 is matched above; anything else glued on is not a suffix (0x1f stays whole)
          suffix = ""
        }
        if (lang === "rust" && /^\d+$/.test(v) && /^f(32|64)$/.test(suffix)) v += ".0"
        push("num", v); i += m[1].length + suffix.length; continue
      }
      if ((m = /^[A-Za-z_$][\w$]*/.exec(src.slice(i, i + 256)))) {
        i += m[0].length
        if (lang === "rust" && src[i] === "!" && src[i + 1] !== "=") { push("mac", m[0]); i++; continue }
        push("id", m[0]); continue
      }
      const op = OPS.find(o => src.startsWith(o, i))
      if (op) { push("op", op); i += op.length; continue }
      push("op", c); i++
    }
    return toks
  }

  // ---- token helpers ----
  const isOp = (t, v) => !!t && t.k === "op" && (v === undefined || (Array.isArray(v) ? v.includes(t.v) : t.v === v))
  const isId = (t, v) => !!t && t.k === "id" && (v === undefined || (Array.isArray(v) ? v.includes(t.v) : t.v === v))
  const OPEN = { "(": ")", "[": "]", "{": "}" }
  const opens = t => !!t && (t.k === "op" || t.k === "h") && t.v in OPEN
  const closes = t => !!t && (t.k === "op" || t.k === "h") && (t.v === ")" || t.v === "]" || t.v === "}")
  // the index of the bracket that closes the one at i, -1 if none
  function closeOf(ts, i) {
    let d = 0
    for (let j = i; j < ts.length; j++) {
      if (opens(ts[j])) d++
      else if (closes(ts[j]) && --d === 0) return j
    }
    return -1
  }
  // the index of the bracket that opens the one closing at i
  function openOf(ts, i) {
    let d = 0
    for (let j = i; j >= 0; j--) {
      if (closes(ts[j])) d++
      else if (opens(ts[j]) && --d === 0) return j
    }
    return -1
  }
  // the first index from `from` at bracket depth 0 for which pred holds, -1 if none
  function findTop(ts, pred, from = 0) {
    let d = 0
    for (let j = from; j < ts.length; j++) {
      if (d === 0 && pred(ts[j], j)) return j
      if (opens(ts[j])) d++
      else if (closes(ts[j])) { if (--d < 0) return -1 }
    }
    return -1
  }
  // ts split at the tokens (at depth 0) for which pred holds
  function splitTop(ts, pred) {
    const parts = [[]]
    let d = 0
    for (const t of ts) {
      if (d === 0 && pred(t)) { parts.push([]); continue }
      if (opens(t)) d++
      else if (closes(t)) d--
      parts[parts.length - 1].push(t)
    }
    return parts
  }
  const commas = ts => splitTop(ts, t => isOp(t, ","))
  const noNl = ts => ts.filter(t => t.k !== "nl")
  const withSp = (ts, sp = true) => ts.length ? [{ ...ts[0], sp }, ...ts.slice(1)] : ts
  // tokens joined into a list with ", "
  const joinList = parts => parts.flatMap((p, k) => k ? [H(",", false), ...withSp(p)] : withSp(p, false))
  // whether t ends a value (so what follows it is not the start of one)
  const endsValue = t => !!t && (t.k === "id" || t.k === "num" || t.k === "str" || t.k === "h" && /[\w"')\]}]$/.test(t.v) || isOp(t, [")", "]", "}"]))
  const KEYWORDS = new Set(["return", "throw", "in", "of", "and", "or", "not", "if", "else", "case", "yield", "await", "typeof", "is", "raise", "assert"])
  const startsValue = prev => !prev || !endsValue(prev) || (prev.k === "id" && KEYWORDS.has(prev.v))

  // hotel text of tokens; indent is the line's, for the lines it breaks into (nl tokens)
  function str(ts, indent = 0) {
    let out = "", depth = 0, nl = false
    for (const t of ts) {
      if (t.k === "nl") { nl = true; continue }
      if (t.k === "attr" || t.k === "life") continue
      let v = t.k === "cm" ? (t.inline ? `(# ${t.v} #)` : "# " + t.v) : t.v
      if (nl && out) {
        out = out.trimEnd() + "\n" + spaces(indent + INDENT * (closes(t) ? Math.max(0, depth - 1) : Math.max(1, depth)))
        nl = false
      } else if (out && (t.sp || (/[\w$"']$/.test(out) && /^[\w$"]/.test(v)))) out += " "
      out += v
      if (opens(t)) depth++
      else if (closes(t)) depth = Math.max(0, depth - 1)
    }
    return out
  }

  // ---- expressions ----

  // the end of the expression starting at i: the first , ; or closing bracket at its depth (or stop)
  const exprEnd = (ts, i, stop) => { const e = findTop(ts, t => isOp(t, [",", ";"]) || closes(t) || (stop && stop(t)), i); return e < 0 ? ts.length : e }
  // the start of the expression ending before i: after the first , ; = or opening bracket at its
  // depth, or a keyword that starts a value
  function exprStart(ts, i, ctx) {
    let d = 0
    for (let j = i - 1; j >= 0; j--) {
      const t = ts[j]
      if (closes(t)) { d++; continue }
      if (opens(t)) { if (d === 0) return j + 1; d--; continue }
      if (d > 0) continue
      if (isOp(t, [",", ";", "=", "+=", "-=", "*=", "/=", ":=", "=>", "->", "?"]) || (t.k === "h" && /(^|[^=!<>])=$|->$|:$/.test(t.v))) return j + 1
      if (isOp(t, ":") && ctx.lang === "python") return j + 1
      if (isId(t, ["return", "yield", "throw", "raise", "assert", "else", "in", "lambda"])) return j + 1
    }
    return 0
  }
  // a parenthesized expression when it is not a simple one (a name, call, member, index or literal)
  const wrap = ts => {
    const simple = findTop(ts, t => (t.k === "op" && !isOp(t, [".", "?.", "::", "(", ")", "[", "]", "{", "}"])) || isId(t, ["and", "or", "not", "if", "else", "is", "in"]) || (t.k === "h" && /\s/.test(t.v)), 0) < 0
    return simple ? ts : [H("("), ...withSp(ts, false), H(")")]
  }
  // the parameters of a function, as hotel writes them: names, `b(=2)` for defaults, without types,
  // and without self (methods, see dropSelf)
  function params(ts, ctx, dropSelf) {
    const out = []
    for (let p of commas(noNl(ts))) {
      if (!p.length) continue
      p = p.filter(t => !isId(t, "mut") && t.k !== "life")
      if (ctx.lang === "python" && p.length === 1 && isOp(p[0], ["*", "/"])) continue
      // the rest of the arguments: `...xs` (javascript), `*xs` (python), `xs ...T` (go)
      const rest = p.length > 1 && (isOp(p[0], { javascript: "...", python: "*" }[ctx.lang] ?? "") || (ctx.lang === "go" && isOp(p[1], "...")))
      if (rest) { const r = p[0].k === "id" ? p[0] : p[1]; if (r.k === "id") { out.push([H(".."), H(r.v)]); continue } }
      if (ctx.lang !== "python") while (p.length > 1 && isOp(p[0], ["&", "*", "&&"])) p = p.slice(1)
      const pat = isOp(p[0], ["[", "(", "{"]) && pattern(ctx.lang === "javascript" || ctx.lang === "python" ? p : p.slice(0, closeOf(p, 0) + 1), ctx)
      if (pat) { out.push(pat); continue }
      const name = p[0]
      if (!name || name.k !== "id") { out.push(expr(p, ctx)); continue }
      if (dropSelf && out.length === 0 && /^(self|this)$/.test(name.v)) continue
      const eq = findTop(p, t => isOp(t, "="))
      out.push(eq >= 0 ? [H(name.v), H("(="), ...withSp(expr(p.slice(eq + 1), ctx), false), H(")")] : [H(name.v)])
    }
    return out
  }
  // `...xs` (javascript), `*xs` and `**m` (python) and `xs...` (go) give the elements of xs: `..xs`
  function spreads(ts, ctx) {
    const L = ctx.lang
    if (L === "rust") return ts
    const starts = k => { let p = k - 1; while (ts[p]?.k === "nl") p--; return p < 0 || isOp(ts[p], ["(", "[", "{", ","]) || isId(ts[p], "return") }
    if (L === "go") {
      for (let i = 1; i < ts.length; i++) {
        if (!isOp(ts[i], "...") || !(i === ts.length - 1 || isOp(ts[i + 1], ")"))) continue
        let from = i
        while (from > 0 && !isOp(ts[from - 1], ["(", ","])) from = closes(ts[from - 1]) ? openOf(ts, from - 1) : from - 1
        if (from < 0 || from === i) continue
        ts = [...ts.slice(0, from), H("..", ts[from].sp), ...withSp(ts.slice(from, i), false), ...ts.slice(i + 1)]
      }
      return ts
    }
    return ts.map((t, k) => (L === "javascript" ? isOp(t, "...") : isOp(t, ["*", "**"]) && k + 1 < ts.length) && starts(k) ? { ...H("..", t.sp), dict: t.v === "**" } : t)
  }
  // what takes a value apart: `[a, b]`, `(a, b)` and in javascript `{a, b: x = 1}`, as the hotel pattern;
  // null when hotel has none for it
  function pattern(ts, ctx) {
    ts = noNl(ts).filter(t => !isId(t, "mut") && !isId(t, "ref"))
    while (ctx.lang === "rust" && isOp(ts[0], "&")) ts = ts.slice(1)
    // `a = 1`: a default, `a(=1)`
    const eq = ctx.lang === "javascript" ? findTop(ts, t => isOp(t, "=")) : -1
    if (eq > 0) {
      const to = pattern(ts.slice(0, eq), ctx)
      return to && [...to, H("(="), ...withSp(expr(ts.slice(eq + 1), ctx), false), H(")")]
    }
    if (!ts.length || findTop(ts, t => isOp(t, ["=", ":"])) >= 0) return null
    if (isOp(ts[0], ["...", "*"]) && ts.length === 2) return [H(".."), H(ts[1].v)]
    if (!isOp(ts[0], ["[", "(", "{"]) || closeOf(ts, 0) !== ts.length - 1) return expr(ts, ctx)
    const parts = commas(ts.slice(1, -1)).filter(p => p.length)
    if (!isOp(ts[0], "{")) {
      // javascript leaves out what it skips: [a, , b]
      const all = ctx.lang === "javascript" ? commas(ts.slice(1, -1)) : parts
      if (all.length && !all[all.length - 1].length) all.pop()
      const ps = all.map(p => p.length ? pattern(p, ctx) : [H("_")])
      return ps.includes(null) ? null : [H("["), ...withSp(joinList(ps), false), H("]")]
    }
    if (ctx.lang !== "javascript") return null
    if (parts.every(p => p[0].k === "id" && (p.length === 1 || isOp(p[1], "=")))) {
      const ps = parts.map(p => pattern(p, ctx))
      return ps.includes(null) ? null : [H("{{"), ...withSp(joinList(ps), false), H("}}")]
    }
    const fs = parts.map(p => {
      const key = p[0]
      if (key.k !== "id" || (p.length > 1 && !isOp(p[1], [":", "="]))) return null
      const to = pattern(isOp(p[1], ":") ? p.slice(2) : p, ctx)
      return to && [H(key.v + "="), ...withSp(to, false)]
    })
    return fs.includes(null) ? null : [H("{"), ...withSp(joinList(fs), false), H("}")]
  }
  const paramList = (ps, sp = true) => ps.length ? withSp(joinList(ps), sp) : []
  // `a, b ->` of a function (or `->` without parameters)
  const arrow = (ps, sp = true) => ps.length ? [...paramList(ps, sp), H("->", true)] : [H("->", sp)]

  // rust and go format strings: the string with the arguments interpolated in its {} or %v
  function formatString(ts, ctx) {
    const args = commas(noNl(ts))
    const f = args.shift()
    if (!f || f.length !== 1 || f[0].k !== "str") return null
    const vals = args.map(a => str(expr(a, ctx)))
    let next = 0
    const take = name => { if (name !== undefined && name !== "" && /^\d+$/.test(name)) return vals[+name]; return name ? exprText(name, ctx.lang) : vals[next++] }
    let s = f[0].v.slice(1, -1)
    if (ctx.lang === "rust") {
      s = s.replace(/\{\{|\}\}|\{([\w.]*)(:[^}]*)?\}/g, (m, name) => m === "{{" ? "{" : m === "}}" ? "}" : "\u0000" + (take(name) ?? "") + "\u0001")
    } else {
      s = s.replace(/%%|%[-+ #0]*\d*(\.\d+)?[a-zA-Z]/g, m => m === "%%" ? "%" : "\u0000" + (vals[next++] ?? "") + "\u0001").replace(/\\n$/, "")
    }
    return '"' + s.replace(/\u0000(.*?)\u0001/g, (m, e, at, all) => interpolate(e, all.slice(at + m.length))) + '"'
  }

  // the lambdas, arrow functions and closures in ts, as hotel functions: `(a, b -> body)`
  function lambdas(ts, ctx) {
    for (let i = 0; i < ts.length; i++) {
      const t = ts[i]
      let from = -1, ps = null, body = -1
      if (ctx.lang === "javascript" && isOp(t, "=>")) {
        const p = ts[i - 1]
        if (isOp(p, ")")) { from = openOf(ts, i - 1); ps = ts.slice(from + 1, i - 1) }
        else if (p && p.k === "id") { from = i - 1; ps = [p] }
        else continue
        if (isId(ts[from - 1], "async")) from--
        body = i + 1
      } else if (ctx.lang === "python" && isId(t, "lambda")) {
        const colon = findTop(ts, u => isOp(u, ":"), i + 1)
        if (colon < 0) continue
        from = i; ps = ts.slice(i + 1, colon); body = colon + 1
      } else if (ctx.lang === "rust" && (isOp(t, "|") || isOp(t, "||")) && startsValue(ts[i - 1]) || (ctx.lang === "rust" && isId(t, "move") && (isOp(ts[i + 1], "|") || isOp(ts[i + 1], "||")))) {
        from = i
        let j = isId(t, "move") ? i + 1 : i
        if (isOp(ts[j], "||")) { ps = []; body = j + 1 }
        else {
          const close = ts.findIndex((u, k) => k > j && isOp(u, "|"))
          if (close < 0) continue
          ps = ts.slice(j + 1, close); body = close + 1
        }
        if (isOp(ts[body], "->")) { body = findTop(ts, u => isOp(u, "{"), body); if (body < 0) continue }
      } else continue
      const end = exprEnd(ts, body, ctx.lang === "python" ? u => isId(u, "for") : null)
      let b = ts.slice(body, end)
      // a block body ({ ... } on one line) gives its value: the last statement
      if (b.length && isOp(b[0], "{") && closeOf(b, 0) === b.length - 1) {
        const stmts = splitTop(b.slice(1, -1), u => isOp(u, ";")).filter(s => s.length)
        b = stmts.length ? stmts[stmts.length - 1] : [H("null")]
        if (isId(b[0], "return")) b = b.slice(1)
      }
      const fn = [...arrow(params(ps, ctx), false), ...withSp(expr(b, ctx))]
      // the whole value of an assignment needs no parentheses: `f = x -> x * 2`
      const whole = end === ts.length && (from === 0 || isOp(ts[from - 1], "=") || isOp(ts[from - 1], ":="))
      // the only argument of a call needs none either: `xs.map(x -> x * 2)`
      const sole = isOp(ts[from - 1], "(") && isOp(ts[end], ")") && endsValue(ts[from - 2])
      const out = whole ? withSp(fn, true) : sole ? withSp(fn, false) : [H("(", ts[from]?.sp), ...fn, H(")")]
      ts = [...ts.slice(0, from), ...out, ...ts.slice(end)]
      i = from + out.length - 1
    }
    return ts
  }

  // rust macros: println! format! vec! assert! assert_eq! panic!; others become calls
  function macros(ts, ctx) {
    for (let i = 0; i < ts.length; i++) {
      const t = ts[i]
      if (t.k !== "mac") continue
      const close = closeOf(ts, i + 1)
      if (close < 0) continue
      const inner = ts.slice(i + 2, close)
      let out
      if (/^(e?println|e?print)$/.test(t.v)) out = [H("print", t.sp), H("(" + (formatString(inner, ctx) ?? str(expr(inner, ctx))) + ")")]
      else if (t.v === "format") out = [H(formatString(inner, ctx) ?? "(" + str(expr(inner, ctx)) + ")", t.sp)]
      else if (t.v === "vec") out = [H("[", t.sp), ...withSp(expr(inner, ctx), false), H("]")]
      else if (t.v === "assert") out = [H("assert", t.sp), ...withSp(expr(commas(inner)[0], ctx))]
      else if (t.v === "assert_eq" || t.v === "assert_ne") {
        const [a, b] = commas(inner)
        out = [H("assert", t.sp), ...withSp(expr(a, ctx)), H(t.v === "assert_eq" ? "==" : "!=", true), ...withSp(expr(b ?? [], ctx))]
      } else if (/^(panic|unreachable|todo|unimplemented)$/.test(t.v)) out = [H("throw", t.sp), H(formatString(inner, ctx) ?? `"${t.v}"`, true)]
      else out = [H(t.v, t.sp), H("("), ...withSp(expr(inner, ctx), false), H(")")]
      ts = [...ts.slice(0, i), ...out, ...ts.slice(close + 1)]
      i += out.length - 1
    }
    return ts
  }

  // a `key: value` entry of a literal as `key=value`; shorthand `a` as `a=a`
  function entry(e, ctx, shorthand) {
    e = noNl(e)
    const colon = findTop(e, t => isOp(t, ":"))
    if (colon < 0) return shorthand && e[0]?.v !== ".." && e.length === 1 && e[0].k === "id" ? [H(e[0].v + "=" + e[0].v)] : expr(e, ctx)
    const key = e.slice(0, colon)
    const k = key.length === 1 && (key[0].k === "id" || key[0].k === "str" || key[0].k === "num") ? key[0].v : "(" + str(expr(key, ctx)) + ")"
    return [H(k + "="), ...withSp(expr(e.slice(colon + 1), ctx), false)]
  }
  // the elements of a literal, with the line breaks it had
  const elements = (inner, f) => {
    const parts = commas(inner).filter(p => noNl(p).length)
    return parts.flatMap((p, k) => {
      const broke = p.length && p[0].k === "nl"
      const out = withSp(f(p), k > 0 && !broke)
      return k ? [H(","), ...(broke ? [tok("nl")] : []), ...out] : [...(broke ? [tok("nl")] : []), ...out]
    }).concat(inner.length && inner[inner.length - 1].k === "nl" ? [tok("nl")] : [])
  }

  // literals: dicts, sets, objects, struct and composite literals, list comprehensions, tuples
  function literals(ts, ctx) {
    const L = ctx.lang
    for (let i = 0; i < ts.length; i++) {
      const t = ts[i]
      if (!isOp(t, ["{", "[", "("])) continue
      const close = closeOf(ts, i)
      if (close < 0) continue
      const inner = ts.slice(i + 1, close)
      let from = i, out = null
      // python comprehensions: [e for v in s if c] (and (e for ...) as the argument of a call)
      const forAt = L === "python" && !isOp(t, "{") ? findTop(inner, u => isId(u, "for")) : -1
      if (forAt > 0 && (isOp(t, "[") || (isOp(t, "(") && endsValue(ts[i - 1])))) {
        const inAt = findTop(inner, u => isId(u, "in"), forAt + 1)
        const ifAt = findTop(inner, u => isId(u, "if"), inAt + 1)
        if (inAt > 0 && findTop(inner, u => isId(u, "for"), forAt + 1) < 0) {
          const v = commas(noNl(inner.slice(forAt + 1, inAt))).map(p => p.filter(u => !isOp(u, ["(", ")"])))
          const e = expr(noNl(inner.slice(0, forAt)), ctx), s = expr(noNl(inner.slice(inAt + 1, ifAt < 0 ? inner.length : ifAt)), ctx)
          const own = /^enumerate\(|\.items\(\)$/.test(str(noNl(inner.slice(inAt + 1, ifAt < 0 ? inner.length : ifAt))))
          const vs = v.map(p => [H(str(p))]), ps = vs.length > 1 && !own ? [[H("["), ...withSp(joinList(vs), false), H("]")]] : vs
          const same = v.length === 1 && str(e) === str(v[0])
          let c = wrap(s)
          if (ifAt > 0) c = [...c, H(".filter("), ...arrow(ps, false), ...withSp(expr(noNl(inner.slice(ifAt + 1)), ctx)), H(")")]
          if (!same || ifAt < 0) c = [...c, H(".map("), ...arrow(ps, false), ...withSp(e), H(")")]
          out = isOp(t, "[") ? withSp(c, t.sp) : [H("(", false), ...withSp(c, false), H(")")]
        }
      } else if (isOp(t, "{") && L === "python") {
        const parts = commas(noNl(inner)).filter(p => p.length)
        if (!parts.length) out = [H("[=]", t.sp)]
        // {**d, "x": 1}: the spreads are ".." by now, only a set or dict with a pair or `**` gets here
        else if (parts.every(p => p[0].v === ".." && p[0].dict)) out = [H("[=, ", t.sp), ...elements(inner, p => expr(p, ctx)), H("]")]
        else if (parts.some(p => p[0].dict || findTop(p, u => isOp(u, ":")) >= 0)) out = [H("[", t.sp), ...elements(inner, p => entry(p, ctx)), H("]")]
        else out = [H("[|", t.sp), ...elements(inner, p => expr(p, ctx)), H("|]")]
      } else if (isOp(t, "{") && L === "javascript") {
        const parts = commas(noNl(inner)).filter(p => p.length)
        const spread = p => p[0].v === ".."
        const named = parts.every(p => spread(p) || (p[0].k === "id" && (p.length === 1 || isOp(p[1], ":"))))
        if (!parts.length) out = [H("[=]", t.sp)]
        else if (parts.every(p => p.length === 1 && p[0].k === "id")) out = [H("{{", t.sp), ...elements(inner, p => expr(p, ctx)), H("}}")]
        else out = [H(named ? "{" : "[", t.sp), ...elements(inner, p => entry(p, ctx, true)), H(named ? "}" : "]")]
      } else if (isOp(t, "{") && L === "rust" && ts[i - 1]?.k === "id" && /^[A-Z]/.test(ts[i - 1].v)) {
        // Point { x: 1, y } -> Point(x=1, y=y)
        from = i - 1
        const name = ts[i - 1].v === "Self" && ctx.className ? ctx.className : ts[i - 1].v
        out = [H(name, ts[i - 1].sp), H("("), ...elements(inner, p => entry(p, ctx, true)), H(")")]
      } else if (isOp(t, "{") && L === "go") {
        // the type before it: []T, [n]T, map[K]V, T, pkg.T (and an & before it)
        let j = i - 1
        if (j >= 0 && ts[j].k === "id") { j--; while (j >= 1 && isOp(ts[j], ".") && ts[j - 1].k === "id") j -= 2 }
        while (j >= 0 && isOp(ts[j], "*")) j--
        const typeEnd = j
        // [] or [n] or map[K] in front of an element type
        while (j >= 0 && isOp(ts[j], "]")) {
          const o = openOf(ts, j)
          if (o < 0) break
          j = o - 1
          if (isId(ts[j], "map")) j--
        }
        from = j + 1
        const type = ts.slice(from, i), elem = typeEnd < i - 1 || true ? ts.slice(typeEnd + 1, i) : []
        if (isOp(ts[from - 1], "&")) from--
        const isMap = type.some(u => isId(u, "map")), isList = type.length && isOp(type[0], "[") && !isMap
        const sub = { ...ctx, goElem: isList && elem.length === 1 && elem[0].k === "id" && /^[A-Z]/.test(elem[0].v) ? elem[0].v : null }
        const untyped = !type.length
        if (isMap || (untyped && !ctx.goElem && findTop(inner, u => isOp(u, ":")) >= 0)) out = [H("[", t.sp), ...elements(inner, p => entry(p, sub)), H("]")]
        else if (isList || (untyped && !ctx.goElem)) out = [H("[", ts[from]?.sp), ...elements(inner, p => expr(p, sub)), H("]")]
        else {
          const name = untyped ? ctx.goElem : str(type)
          out = [H(name, ts[from]?.sp), H("("), ...elements(inner, p => entry(p, sub)), H(")")]
        }
      } else if (isOp(t, "(") && (L === "python" || L === "rust") && startsValue(ts[i - 1]) && findTop(inner, u => isOp(u, ",")) >= 0) {
        // a tuple: (a, b) -> [a, b]
        out = [H("[", t.sp), ...elements(inner, p => expr(p, ctx)), H("]")]
      }
      if (!out) continue
      ts = [...ts.slice(0, from), ...out, ...ts.slice(close + 1)]
      i = from + out.length - 1
    }
    return ts
  }

  // conditional expressions: `c ? a : b` and `a if c else b`, as guards `({ c }: a` / `{ }: b)`
  function conditionals(ts, ctx) {
    for (let i = 0; i < ts.length; i++) {
      const t = ts[i]
      let c, a, b, from, end
      if (ctx.lang === "javascript" && isOp(t, "?")) {
        const colon = findTop(ts, u => isOp(u, ":"), i + 1)
        if (colon < 0) continue
        from = exprStart(ts, i, ctx); end = exprEnd(ts, colon + 1)
        c = ts.slice(from, i); a = ts.slice(i + 1, colon); b = ts.slice(colon + 1, end)
      } else if (ctx.lang === "python" && isId(t, "if") && i > 0 && !isId(ts[i - 1], "else") && endsValue(ts[i - 1])) {
        const els = findTop(ts, u => isId(u, "else"), i + 1)
        if (els < 0) continue
        from = exprStart(ts, i, ctx); end = exprEnd(ts, els + 1, u => isId(u, "for"))
        a = ts.slice(from, i); c = ts.slice(i + 1, els); b = ts.slice(els + 1, end)
      } else continue
      const out = [H("({", ts[from]?.sp), ...withSp(expr(noNl(c), ctx)), H("}:", true), ...withSp(expr(noNl(a), ctx)), tok("nl"),
        H("{ }:"), ...withSp(expr(noNl(b), ctx)), H(")")]
      ts = [...ts.slice(0, from), ...out, ...ts.slice(end)]
      i = from + out.length - 1
    }
    return ts
  }

  // the operand (a name, literal, call, member or index) that ends before i / starts at i
  const isAtom = t => t && (t.k === "id" || t.k === "num" || t.k === "str" || t.k === "h") && !(t.k === "id" && KEYWORDS.has(t.v))
  function operandBefore(ts, i) {
    let j = i - 1
    for (;;) {
      if (j < 0) return 0
      if (closes(ts[j])) { j = openOf(ts, j) - 1; if (j < 0) return 0; if (isAtom(ts[j]) || closes(ts[j])) continue; return j + 1 }
      if (isAtom(ts[j])) { if (isOp(ts[j - 1], [".", "?."])) { j -= 2; continue } return j }
      return j + 1
    }
  }
  function operandAfter(ts, i) {
    let j = i
    if (opens(ts[j])) j = closeOf(ts, j) + 1
    else if (isAtom(ts[j])) j++
    else return i
    for (;;) {
      if (opens(ts[j]) && !isOp(ts[j], "{")) { j = closeOf(ts, j) + 1; if (j === 0) return ts.length; continue }
      if (isOp(ts[j], [".", "?."]) && isAtom(ts[j + 1])) { j += 2; continue }
      return j
    }
  }
  // `a in b` and `a not in b` (python, and javascript `k in o`): `b.has(a)`
  function containment(ts, ctx) {
    for (let i = 1; i < ts.length; i++) {
      if (!isId(ts[i], "in")) continue
      const not = ctx.lang === "python" && isId(ts[i - 1], "not")
      const from = operandBefore(ts, not ? i - 1 : i), end = operandAfter(ts, i + 1)
      if (from >= (not ? i - 1 : i) || end <= i + 1) continue
      const a = ts.slice(from, not ? i - 1 : i), b = ts.slice(i + 1, end)
      const out = [...(not ? [H("not", ts[from].sp)] : []), ...withSp(wrap(b), not || ts[from].sp), H(".has("), ...withSp(a, false), H(")")]
      ts = [...ts.slice(0, from), ...out, ...ts.slice(end)]
      i = from + out.length - 1
    }
    return ts
  }

  // python chained comparisons: hotel has those that go one way, others (`a < b > c`, `a != b != c`) are
  // `a < b and b > c`
  const COMPARE = ["<", "<=", ">", ">=", "==", "!="]
  function chains(ts) {
    const out = []
    let seg = []
    const flush = () => {
      const at = []
      seg.forEach((t, k) => { if (isOp(t, COMPARE)) at.push(k) })
      const oneWay = way => at.every(k => isOp(seg[k], way))
      if (at.length < 2 || oneWay(["<", "<=", "=="]) || oneWay([">", ">=", "=="])) { out.push(...seg); seg = []; return }
      const parts = [], ops = []
      let from = 0
      for (const k of at) { parts.push(seg.slice(from, k)); ops.push(seg[k]); from = k + 1 }
      parts.push(seg.slice(from))
      ops.forEach((op, k) => {
        if (k) out.push(H("and", true), ...withSp(parts[k]))
        else out.push(...parts[0])
        out.push(op, ...withSp(parts[k + 1]))
      })
      seg = []
    }
    for (let i = 0; i < ts.length; i++) {
      const t = ts[i]
      if (opens(t)) {
        const c = closeOf(ts, i)
        if (c > i) { seg.push(t, ...chains(ts.slice(i + 1, c)), ts[c]); i = c; continue }
      }
      if (isId(t, ["and", "or", "not", "if", "else", "lambda", "for", "in"]) || isOp(t, [",", ":"]) || t.k === "nl") { flush(); out.push(t); continue }
      seg.push(t)
    }
    flush()
    return out
  }

  // the operators, names and words that are written differently
  function words(ts, ctx) {
    const L = ctx.lang, out = []
    for (let i = 0; i < ts.length; i++) {
      const t = ts[i], prev = out[out.length - 1], next = ts[i + 1]
      const h = (v, sp = t.sp) => out.push(H(v, sp))
      if (t.k === "op") {
        if (t.v === "===" || t.v === "!==") { h(t.v.slice(0, 2)); continue }
        if (t.v === "&&") { h("and", true); if (next) ts[i + 1] = { ...next, sp: true }; continue }
        if (t.v === "||" || t.v === "??") { h("or", true); if (next) ts[i + 1] = { ...next, sp: true }; continue }
        if (t.v === "?.") { h("?", false); continue }
        if (t.v === "::") {
          if (isOp(next, "<")) { const c = closeAngle(ts, i + 1); if (c > 0) { i = c; if (isOp(ts[i + 1], "::")) i++; else continue } }
          h(".", false); continue
        }
        if (t.v === "!" && !isOp(next, "=")) { h("not"); if (next) ts[i + 1] = { ...next, sp: true }; continue }
        // rust and go: & &mut * in front of a value (references and pointers) go
        if ((L === "rust" || L === "go") && (t.v === "&" || t.v === "*") && startsValue(prev)) {
          if (isId(next, "mut")) i++
          if (ts[i + 1]) ts[i + 1] = { ...ts[i + 1], sp: t.sp }
          continue
        }
        // rust: the ? that passes errors on goes
        if (L === "rust" && t.v === "?" && endsValue(prev)) continue
        // go: x.(T) type assertions go
        if (L === "go" && t.v === "." && isOp(next, "(")) { const c = closeOf(ts, i + 1); if (c > 0) { i = c; continue } }
      }
      if (t.k === "id") {
        const v = t.v
        if (L === "python") {
          if (v === "None") { h("null"); continue }
          if (v === "True" || v === "False") { h(v.toLowerCase()); continue }
          if (v === "self") { h("this"); continue }
          if (v === "is") { if (isId(next, "not")) { i++; h("!=") } else h("=="); continue }
        }
        if (L === "javascript") {
          if (v === "new" || v === "await" || v === "async" || v === "void") { if (next) ts[i + 1] = { ...next, sp: t.sp }; continue }
          if (v === "instanceof") { h("isa"); continue }
          if (v === "console" && isOp(next, ".") && /^(log|error|info|warn|debug)$/.test(ts[i + 2]?.v)) { h("print"); i += 2; continue }
        }
        if (L === "go") {
          if (v === "nil") { h("null"); continue }
          if (v === "fmt" && isOp(next, ".") && /^(Print|Println|Printf|Sprintf|Sprint|Sprintln)$/.test(ts[i + 2]?.v) && isOp(ts[i + 3], "(")) {
            const c = closeOf(ts, i + 3), f = ts[i + 2].v, inner = ts.slice(i + 4, c)
            const s = /f$/.test(f) ? formatString(inner, ctx) : null
            if (/^Sprint/.test(f)) h(s ?? "(" + str(expr(inner, ctx)) + ")")
            else { h("print"); out.push(H("(" + (s ?? str(expr(inner, ctx))) + ")")) }
            i = c; continue
          }
          if (v === "go" && i === 0 && next) { h("!"); ts[i + 1] = { ...next, sp: false }; continue }
        }
        if (L === "rust") {
          if (v === "self") { h("this"); continue }
          if (v === "Self") { h(ctx.className ?? "Self"); continue }
          if (v === "None") { h("null"); continue }
          if (v === "as" && endsValue(prev)) {
            // `x as u64`: the type goes
            i++
            while (ts[i + 1] && (isOp(ts[i + 1], "::") || (isOp(ts[i], "::") && ts[i + 1].k === "id"))) i++
            if (isOp(ts[i + 1], "<")) i = Math.max(i, closeAngle(ts, i + 1))
            continue
          }
          if (v === "move" || v === "mut" && startsValue(prev)) continue
        }
      }
      out.push(t)
    }
    return out
  }
  // the > that closes the < at i (rust generics), -1 if there is none on this line
  function closeAngle(ts, i) {
    let d = 0
    for (let j = i; j < ts.length; j++) {
      if (isOp(ts[j], "<")) d++
      else if (isOp(ts[j], ">")) { if (--d === 0) return j }
      else if (isOp(ts[j], ">>")) { d -= 2; if (d <= 0) return j }
      else if (!(ts[j].k === "id" || isOp(ts[j], [",", "::", "&", "'", "[", "]", ";"]) || ts[j].k === "life" || ts[j].k === "num")) return -1
    }
    return -1
  }
  // trailing commas go (hotel has none)
  const trailingCommas = ts => ts.filter((t, i) => {
    if (!isOp(t, ",") && !(t.k === "h" && t.v === ",")) return true
    let j = i + 1
    while (ts[j] && ts[j].k === "nl") j++
    return !(ts[j] && closes(ts[j]))
  })

  // an expression, as hotel writes it
  function expr(ts, ctx) {
    if (!ts || !ts.length) return []
    ts = ts.filter(t => t.k !== "attr")
    ts = macros(ts, ctx)
    ts = spreads(ts, ctx)
    ts = lambdas(ts, ctx)
    ts = literals(ts, ctx)
    if (ctx.lang === "python") ts = chains(ts)
    ts = conditionals(ts, ctx)
    if (ctx.lang === "python" || ctx.lang === "javascript") ts = containment(ts, ctx)
    ts = words(ts, ctx)
    return trailingCommas(ts)
  }
  // the hotel text of an expression in source text (the inside of an interpolation)
  function exprText(src, lang) {
    const ts = lex(src.trim(), lang).filter(t => t.k !== "eol" && t.k !== "cm")
    return str(expr(ts, { lang }))
  }

  // ---- statements and blocks ----

  // nodes: {toks, kids (null, or the statements of its body), cm (comment at its end), end (a line
  // after its body: "}" or ")"), after (tokens on the line after its body), blank, lines (comment
  // lines), align (columns the line is indented by on top of its indentation)}

  function pyTree(toks) {
    const lines = []
    let cur = [], depth = 0, cm = null, indent = 0
    const flush = () => {
      if (cur.length || cm !== null) lines.push({ indent, toks: cur, cm })
      else lines.push({ blank: true })
      cur = []; cm = null
    }
    for (const t of toks) {
      if (t.k === "eol") { if (depth > 0) { if (cur.length) cur.push(tok("nl")) } else flush(); continue }
      if (t.k === "cm") { if (!cur.length && cm === null) indent = t.col; cm = cm === null ? t.v : cm + " " + t.v; continue }
      if (!cur.length && cm === null) indent = t.col
      if (isOp(t, ["(", "[", "{"])) depth++
      else if (isOp(t, [")", "]", "}"])) depth = Math.max(0, depth - 1)
      cur.push(t)
    }
    flush()
    const root = { kids: [] }, stack = [{ indent: -1, node: root }]
    let blanks = 0
    for (const l of lines) {
      if (l.blank) { blanks++; continue }
      while (stack[stack.length - 1].indent >= l.indent) stack.pop()
      const parent = stack[stack.length - 1].node
      parent.kids ??= []
      if (blanks && parent.kids.length) parent.kids.push({ blank: true })
      blanks = 0
      // a docstring: a comment
      let node = l.toks.length === 1 && l.toks[0].k === "str" && l.toks[0].triple
        ? { lines: l.toks[0].v.slice(1, -1).split("\\n").map(s => s.trim()).filter((s, k, all) => s || (k > 0 && k < all.length - 1)) }
        : { toks: l.toks, cm: l.cm, kids: null }
      // `if x: return 1` is `if x:` with a body of one line
      if (isId(l.toks[0], ["if", "elif", "else", "for", "while", "def", "class", "with", "try", "except", "finally"])) {
        const colon = findTop(l.toks, (t, k) => isOp(t, ":") && !isId(l.toks[k - 1], "lambda") && findTop(l.toks.slice(0, k), u => isId(u, "lambda")) < 0)
        if (colon > 0 && colon < l.toks.length - 1) node = { toks: l.toks.slice(0, colon + 1), cm: null, kids: [{ toks: l.toks.slice(colon + 1), cm: l.cm, kids: null }] }
      }
      parent.kids.push(node)
      stack.push({ indent: l.indent, node })
    }
    return root
  }

  const BLOCK_WORDS = {
    javascript: ["if", "else", "for", "while", "do", "try", "catch", "finally", "switch", "function", "class"],
    rust: ["if", "else", "for", "while", "loop", "match", "fn", "impl", "struct", "enum", "trait", "mod", "unsafe", "union"],
    go: ["if", "else", "for", "switch", "select", "func", "struct", "interface"],
  }
  function braceTree(toks, lang) {
    const root = { kids: [] }, frames = [{ node: root }]
    let cur = [], brackets = [], cm = null, eols = 0, cont = null
    const body = () => frames[frames.length - 1].node.kids
    const frame = () => frames[frames.length - 1]
    const end = () => {
      while (cur.length && isOp(cur[cur.length - 1], ";")) cur.pop()
      if (cont) { if (cur.length) cont.after = cur; if (cm !== null) cont.cm = cm; cont = null }
      else if (cur.length) body().push({ toks: cur, cm, kids: null })
      else if (cm !== null) body().push({ toks: [], cm })
      cur = []; cm = null; brackets = []
    }
    // the part of cur after the innermost bracket still open
    const segment = () => {
      let d = 0
      for (let j = cur.length - 1; j >= 0; j--) {
        if (closes(cur[j])) d++
        else if (opens(cur[j])) { if (d === 0) return cur.slice(j + 1); d-- }
      }
      return cur
    }
    const isBlock = t => {
      const prev = cur[cur.length - 1]
      if (!prev) return true
      if (isOp(prev, "=>")) return true
      if (lang === "go" && !t.sp && (prev.k === "id" || isOp(prev, ["]", "}"]))) return false
      if (lang === "javascript" && (isOp(prev, ")") || isId(prev, ["else", "try", "finally", "do"]))) return true
      const seg = segment()
      if (lang === "rust" && isOp(prev, "|")) return true
      if (lang === "rust" && seg.some(u => isOp(u, "->")) && seg.some(u => isOp(u, "|"))) return true
      return seg.some(u => u.k === "id" && BLOCK_WORDS[lang].includes(u.v))
    }
    // whether the statement goes on after a line break, from what ends it or starts the next line
    const goesOn = j => {
      const last = cur[cur.length - 1]
      let k = j + 1
      while (toks[k] && (toks[k].k === "eol" || toks[k].k === "cm")) k++
      const next = toks[k]
      if (frame().match && isOp(last, ",")) return false
      if (last && last.k === "op" && !isOp(last, [")", "]", "}", "++", "--", ";"]) && !(isOp(last, ":") && (frame().cases || isId(cur[0], ["case", "default"])))) return true
      if (next && next.k === "op" && [".", "?.", "&&", "||", "+", "*", "/", "?", "|", "=", "==", "!=", "<", ">", "<=", ">="].includes(next.v) && !(frame().match && next.v === "|")) return true
      return false
    }
    for (let j = 0; j < toks.length; j++) {
      const t = toks[j]
      if (t.k === "eol") {
        if (brackets.length) { if (cur.length) cur.push(tok("nl")); continue }
        if (!cur.length) { if (cm !== null) end(); if (++eols === 2 && body().length && !body()[body().length - 1].blank) body().push({ blank: true }); continue }
        if (goesOn(j)) {
          let k = j + 1
          while (toks[k] && (toks[k].k === "eol" || toks[k].k === "cm")) k++
          if (!isOp(toks[k], [".", "?."])) cur.push(tok("nl"))
          else toks[k] = { ...toks[k], sp: false }
          continue
        }
        end(); eols = 1; continue
      }
      eols = 0
      if (t.k === "cm") { if (!cur.length && !cont) { cm = t.v; end() } else cm = cm === null ? t.v : cm + " " + t.v; continue }
      if (t.k === "cmb") { end(); body().push({ lines: t.v }); continue }
      if (isOp(t, ";") && !brackets.length) {
        if (lang === "go" && isId(cur[0], ["for", "if", "switch"])) { cur.push(t); continue }
        end(); continue
      }
      if (isOp(t, ",") && !brackets.length && frame().match) { end(); continue }
      // `case x:` and `default:` end where their : is
      if (isOp(t, ":") && !brackets.length && frame().cases && isId(cur[0], ["case", "default"]) && findTop(cur, u => isOp(u, "?")) < 0) {
        cur.push(t); end(); continue
      }
      if (isOp(t, "{")) {
        if (isBlock(t)) {
          if (cont) cont = null
          const node = { toks: cur, cm: null, kids: [], open: brackets.slice() }
          body().push(node)
          const seg = segment()
          frames.push({ node, match: seg.some(u => isId(u, "match")), cases: seg.some(u => isId(u, ["switch", "select"])) })
          cur = []; brackets = []; cm = null
          continue
        }
        brackets.push("{"); cur.push(t); continue
      }
      if (isOp(t, "}") && !brackets.length) {
        end()
        if (frames.length > 1) {
          const { node } = frames.pop()
          brackets = node.open.slice()
          if (brackets.length) cont = node
        }
        continue
      }
      if (isOp(t, ["(", "[", "{"])) brackets.push(t.v)
      else if (isOp(t, [")", "]", "}"])) brackets.pop()
      cur.push(t)
      if (cont && !brackets.length && isOp(t, ")")) { /* the call the block was passed to ends */ }
    }
    end()
    while (frames.length > 1) frames.pop()
    return root
  }

  // ---- statements ----

  const node = (toks, kids = null, extra = {}) => ({ toks, kids, ...extra })
  const comment = text => ({ toks: [], cm: text })
  const srcText = ts => str(ts.map(t => t.k === "nl" ? { ...t, k: "h", v: " " } : t)).replace(/\s+/g, " ")

  // `name = value` (or `var name = value`)
  const assign = (names, value, isVar) => [...(isVar ? [H("var")] : []), ...withSp(names, isVar), H("=", true), ...withSp(value)]

  // the tokens of the statement ts starts (declarations and such), as hotel writes them
  const statementToks = (ts, ctx) => simple({ toks: ts }, ctx)[0]?.toks ?? expr(ts, ctx)
  // `a, b = x, y` assigns at once, in hotel too
  const several = (lhs, rhs, ctx) => {
    const ls = commas(noNl(lhs)), rs = commas(noNl(rhs))
    if (ls.length < 2 || rs.length !== ls.length) return null
    return assign(joinList(ls.map(p => pattern(p, ctx) ?? expr(p, ctx))), joinList(rs.map(p => expr(p, ctx))))
  }

  // a statement that is not a block, as hotel nodes
  function simple(n, ctx) {
    let ts = n.toks.filter(t => t.k !== "attr")
    const L = ctx.lang, first = ts[0]
    if (!ts.length) return [n]
    const keep = toks => [{ ...n, toks }]
    const commented = () => [{ toks: [], cm: srcText(n.toks) + (n.cm ? " " + n.cm : "") }]
    // imports and the like become comments
    if (L === "python" && isId(first, ["import", "from"]) && ts.length > 1) return commented()
    if (L === "javascript" && isId(first, "import") && !isOp(ts[1], "(")) return commented()
    if (L === "rust" && isId(first, ["use", "extern", "mod"])) return commented()
    if (L === "go" && isId(first, ["package", "import"])) return commented()
    if (L === "python" && isOp(first, "@")) return commented()
    if (L === "python" && isId(first, ["pass", "global", "nonlocal"]) && (ts.length === 1 || !isOp(ts[1], ["=", "("]))) return n.cm ? [comment(n.cm)] : []
    if (L === "javascript" && ts.length === 1 && first.k === "str" && /^"use strict"$/.test(first.v)) return []
    if (L === "javascript" && isId(first, "export")) { ts = ts.slice(isId(ts[1], "default") ? 2 : 1); return simple({ ...n, toks: ts }, ctx) }
    if ((L === "rust" || L === "go") && isId(first, "pub")) return simple({ ...n, toks: ts.slice(1) }, ctx)
    if (L === "python" && isId(first, "raise")) return keep([H("throw"), ...withSp(expr(ts.slice(1), ctx))])
    if (L === "python" && first.k === "id" && isOp(ts[1], ":")) {
      // x: int = 0
      const eq = findTop(ts, t => isOp(t, "="))
      return keep(assign([H(first.v)], eq > 0 ? expr(ts.slice(eq + 1), ctx) : [H("null")], eq < 0))
    }
    // x++ and x--
    if (ts.length >= 2 && isOp(ts[ts.length - 1], ["++", "--"]) && findTop(ts.slice(0, -1), t => t.k === "op" && !isOp(t, ".")) < 0)
      return keep([...expr(ts.slice(0, -1), ctx), H(ts[ts.length - 1].v[0] + "=", true), H("1", true)])
    if (ts.length >= 2 && isOp(first, ["++", "--"])) return keep([...withSp(expr(ts.slice(1), ctx), false), H(first.v[0] + "=", true), H("1", true)])
    // declarations
    if ((L === "javascript" && isId(first, ["const", "let", "var"])) || (L === "go" && isId(first, ["var", "const"])) ||
        (L === "rust" && isId(first, ["let", "const", "static"]))) {
      let rest = ts.slice(1)
      if (L === "rust" && isId(rest[0], "mut")) rest = rest.slice(1)
      if (L === "go" && isOp(rest[0], "(") && closeOf(rest, 0) === rest.length - 1)
        return splitTop(rest.slice(1, -1), t => t.k === "nl").filter(d => d.length).flatMap(d => declaration(d, { toks: d }, ctx))
      // go: var ( ... ) is several
      const decls = L === "javascript" || L === "go" ? commasAtDecl(rest, L) : [rest]
      return decls.flatMap(d => declaration(d, n, ctx))
    }
    if (L === "go") {
      const at = findTop(ts, t => isOp(t, ":="))
      if (at > 0) return keep(several(ts.slice(0, at), ts.slice(at + 1), ctx) ?? assign(expr(ts.slice(0, at), ctx), expr(ts.slice(at + 1), ctx)))
    }
    if (L !== "javascript") {
      const at = findTop(ts, t => isOp(t, "="))
      const s = at > 0 && several(ts.slice(0, at), ts.slice(at + 1), ctx)
      if (s) return keep(s)
      // python takes a list apart: `[a, b] = xs`; a function of the script gives several values
      // (`return a, b`), which `a, b = f()` takes
      if (L === "python" && at > 0 && findTop(ts, t => isOp(t, "="), at + 1) < 0) {
        const value = ts.slice(at + 1), own = value[0]?.k === "id" && isOp(value[1], "(") && closeOf(value, 1) === value.length - 1
        const lhs = commas(ts.slice(0, at)), one = lhs.length === 1 && isOp(lhs[0][0], ["(", "["]) && closeOf(ts, 0) === at - 1
        const inner = one ? commas(ts.slice(1, at - 1)) : lhs
        if ((one || lhs.length > 1) && !(own && !inner.some(p => isOp(p[0], ["*", "(", "["])))) {
          const to = inner.map(p => pattern(p, ctx))
          if (!to.includes(null)) return keep(assign([H("["), ...withSp(joinList(to), false), H("]")], expr(value, ctx)))
        }
      }
    }
    // print(a, b) -> print a, b
    if (isId(first, "print") || (L === "javascript" && isId(first, "console")) || (L === "go" && isId(first, "fmt")) || (L === "rust" && first.k === "mac")) {
      const e = expr(ts, ctx)
      if (e.length >= 2 && e[0].v === "print") {
        const m = e.length === 2 && e[1].k === "h" && /^\((.*)\)$/s.exec(e[1].v)
        if (m && m[1] && !/^\w+=/.test(m[1])) return keep([H("print"), H(m[1], true)])
        if (isOp(e[1], "(") && closeOf(e, 1) === e.length - 1 && e.length > 3 && findTop(e.slice(2, -1), t => t.k === "op" && t.v === "=" ) < 0)
          return keep([H("print"), ...withSp(e.slice(2, -1))])
      }
      return keep(e)
    }
    // javascript and rust destructuring: [a, b] = x and (a, b) = x
    const eq = findTop(ts, t => isOp(t, "="))
    if (eq > 0 && isOp(first, ["[", "("]) && closeOf(ts, 0) === eq - 1) {
      const value = noNl(ts.slice(eq + 1))
      const s = isOp(value[0], first.v) && closeOf(value, 0) === value.length - 1 && several(ts.slice(1, eq - 1), value.slice(1, -1), ctx)
      if (s) return keep(s)
      const to = L !== "python" && pattern(ts.slice(0, eq), ctx)
      if (to) return keep(assign(to, expr(value, ctx)))
      return keep(assign(joinList(commas(ts.slice(1, eq - 1)).map(p => expr(p, ctx))), expr(ts.slice(eq + 1), ctx)))
    }
    return keep(expr(ts, ctx))
  }
  // go and javascript declarations separated by commas: `let a = 1, b = 2`, but not `var a, b = f()`
  function commasAtDecl(ts, L) {
    const parts = commas(ts)
    if (parts.length > 1 && parts.every(p => findTop(p, t => isOp(t, "=")) >= 0)) return parts
    return [ts]
  }
  function declaration(d, n, ctx) {
    const L = ctx.lang
    const eq = findTop(d, t => isOp(t, "="))
    let names = eq >= 0 ? d.slice(0, eq) : d
    // without the type: `x: i32` (rust), `x int` / `a, b int` (go)
    if (L === "rust") { const c = findTop(names, t => isOp(t, ":")); if (c >= 0) names = names.slice(0, c) }
    if (L === "go") names = joinList(commas(names).map(p => p.slice(0, 1)))
    names = names.filter(t => !isId(t, "mut"))
    let target
    // destructuring: [a, b] = x, (a, b) = x and {a, b} = o are patterns in hotel too; with what those
    // do not have ({[key]: a}), {a, b} = o becomes `a = o.a` ...
    if (names.length && eq >= 0 && isOp(names[0], ["[", "(", "{"]) && closeOf(names, 0) === names.length - 1) {
      const value = noNl(d.slice(eq + 1))
      const s = isOp(value[0], names[0].v) && !isOp(value[0], "{") && closeOf(value, 0) === value.length - 1 && several(names.slice(1, -1), value.slice(1, -1), ctx)
      const to = !s && pattern(names, ctx)
      if (s || to) return [{ ...n, toks: s || assign(to, expr(d.slice(eq + 1), ctx)), cm: n.cm }]
    }
    if (names.length && isOp(names[0], "{") && eq >= 0 && L === "javascript") {
      const o = expr(d.slice(eq + 1), ctx), simpleO = o.length === 1
      if (simpleO) {
        return commas(names.slice(1, -1)).filter(p => p.length).map(p => {
          const c = findTop(p, t => isOp(t, ":"))
          const key = p[0].v, local = c >= 0 ? str(p.slice(c + 1)) : key
          return node(assign([H(local)], [H(str(o) + "." + key)]))
        })
      }
    }
    if (names.length && isOp(names[0], ["[", "("]) && closeOf(names, 0) === names.length - 1) {
      const value = noNl(d.slice(eq + 1))
      if (eq >= 0 && isOp(value[0], "(") && closeOf(value, 0) === value.length - 1) {
        const s = several(names.slice(1, -1), value.slice(1, -1), ctx)
        if (s) return [{ ...n, toks: s, cm: n.cm }]
      }
      target = joinList(commas(names.slice(1, -1)).map(p => expr(p, ctx)))
    }
    else target = expr(names, ctx)
    if (eq < 0) return commas(target).filter(p => p.length).map((p, k) => ({ ...n, toks: assign(withSp(p, false), [H("null")], true), cm: k ? null : n.cm }))
    return [{ ...n, toks: assign(target, expr(d.slice(eq + 1), ctx)), cm: n.cm }]
  }

  // ---- blocks ----

  // a header with its body: `if c:`, `f = a ->`, `xs.each: x ->`
  const header = (ts, n, kids, extra = {}) => ({ cm: n.cm, toks: ts, kids, ...extra })
  // a guard `{ c }:` (`{ }:` without c), with its body on its line when that is one statement
  const guard = (c, kids, cm) => {
    const g = c && c.length ? [H("{"), ...withSp(c), H("}:", true)] : [H("{ }:")]
    if (kids && kids.length === 1 && kids[0].toks && !kids[0].kids && !kids[0].end && kids[0].toks.length) return node([...g, ...withSp(kids[0].toks)], null, { cm: kids[0].cm ?? cm })
    return node(g, kids && kids.length ? kids : [node([H("null")])], { cm })
  }
  // the fields of a rust struct or go struct type, from the lines of its body
  const fieldsOf = kids => kids.flatMap(k => k.toks ? commas(noNl(k.toks)).map(p => p.filter(t => !isId(t, "pub"))[0]?.v) : []).filter(v => v && /^[A-Za-z_]/.test(v))
  // the name of the type of a rust impl: `impl X`, `impl<T> X<T>`, `impl Trait for X`
  const implName = ts => {
    const forAt = ts.findIndex(t => isId(t, "for"))
    let rest = forAt > 0 ? ts.slice(forAt + 1) : ts.slice(1)
    if (isOp(rest[0], "<")) rest = rest.slice(Math.max(1, closeAngle(rest, 0) + 1))
    return rest.find(t => t.k === "id")?.v
  }
  // javascript bodies without braces: `if (c) return 1` is `if (c) { return 1 }`
  function inlineBody(n) {
    const ts = n.toks
    if (!ts || n.kids || !ts.length) return null
    let c = -1
    if (isId(ts[0], ["if", "while", "for"]) && isOp(ts[1], "(")) c = closeOf(ts, 1)
    else if (isId(ts[0], "else") && isId(ts[1], "if") && isOp(ts[2], "(")) c = closeOf(ts, 2)
    else if (isId(ts[0], "else") && ts.length > 1) c = 0
    if (c < 0 || c >= ts.length - 1) return null
    return { toks: ts.slice(0, c + 1), kids: [{ toks: ts.slice(c + 1), cm: n.cm }] }
  }
  // the condition of `if (c)` / `if c`: without parentheses around all of it
  const cond = (ts, ctx) => {
    ts = noNl(ts)
    if (isOp(ts[0], "(") && closeOf(ts, 0) === ts.length - 1) ts = ts.slice(1, -1)
    return withSp(expr(ts, ctx))
  }

  // the loops of the languages, as hotel loops: `a.to(b): i ->`, `xs.each: x ->`, `while c:`
  function counting(v, from, to, inclusive, ctx) {
    const a = expr(from, ctx), b = expr(to, ctx)
    let end
    if (inclusive) end = b
    else if (b.length === 1 && /^\d+$/.test(b[0].v)) end = [H(String(BigInt(b[0].v.replace(/_/g, "")) - 1n))]
    else end = [...b, H("-", true), H("1", true)]
    const start = a.length === 1 && /^\d/.test(a[0].v) ? a : wrap(a)
    return [...withSp(start, false), H(".to("), ...withSp(end, false), H("):"), ...arrow([[H(v)]])]
  }
  function eachLoop(vars, over, ctx) {
    over = noNl(over)
    // xs.iter().enumerate(), enumerate(xs), d.items(), &xs, xs.iter()
    let swap = false
    const ov = str(over)
    let m
    if (ctx.lang === "python" && (m = /^enumerate\((.*)\)$/s.exec(ov))) { over = lex(m[1], "python").filter(t => t.k !== "eol"); swap = true }
    else if (ctx.lang === "python" && /\.items\(\)$/.test(ov)) over = over.slice(0, -4)
    else if (ctx.lang === "rust" && /\.iter(_mut)?\(\)\.enumerate\(\)$/.test(ov)) { over = over.slice(0, -8); swap = true }
    else if (ctx.lang === "rust" && /\.(iter|iter_mut|into_iter|chars)\(\)$/.test(ov) && !/\.chars\(\)$/.test(ov)) over = over.slice(0, -4)
    else if (ctx.lang === "javascript" && (m = /^Object\.entries\((.*)\)$/s.exec(ov))) { over = lex(m[1], "javascript").filter(t => t.k !== "eol"); swap = null }
    else if (ctx.lang === "python" || ctx.lang === "rust" || ctx.lang === "javascript") swap = undefined
    let ps = vars.map(v => pattern(v, ctx) ?? [H(str(v))])
    if (swap && ps.length === 2) ps = [ps[1], ps[0]]
    // the elements are lists: `for a, b in pairs` takes them apart
    if (swap === undefined && ps.length > 1) {
      ps = [[H("["), ...withSp(joinList(ps), false), H("]")]]
    }
    return { toks: [...withSp(wrap(expr(over, ctx)), false), H(".each:"), ...arrow(ps)] }
  }
  // the loop variables: `a, b`, `(a, b)`, `[a, b]`
  const loopVars = ts => {
    ts = noNl(ts).filter(t => !isId(t, ["const", "let", "var", "mut"]) && !isOp(t, "&"))
    if (isOp(ts[0], ["(", "["]) && closeOf(ts, 0) === ts.length - 1) ts = ts.slice(1, -1)
    return commas(ts).filter(p => p.length)
  }

  // a node with a body, as hotel nodes. K() gives its body translated (n.kids is the body as it is).
  // Returns null when this is not a header it knows: then it is kept, as an expression with a block
  function blockNode(n, K, ctx, sibs) {
    const L = ctx.lang
    let ts = n.toks.filter(t => t.k !== "attr")
    if (L === "python" && isOp(ts[ts.length - 1], ":")) ts = ts.slice(0, -1)
    if (ts.length === 1 && isId(ts[0], "unsafe")) return { flatten: K() }
    // modifiers that change nothing here
    for (;;) {
      if (isId(ts[0], "pub") && isOp(ts[1], "(")) { ts = ts.slice(closeOf(ts, 1) + 1); continue }
      if (ts.length > 1 && isId(ts[0], ["pub", "async", "export", "unsafe", "default", "extern"]) && !isOp(ts[1], ["(", "=", ":"])) { ts = ts.slice(1); continue }
      if (ts.length > 1 && L === "rust" && isId(ts[0], "const") && isId(ts[1], ["fn", "unsafe", "async"])) { ts = ts.slice(1); continue }
      if (L === "rust" && ts[0]?.k === "str" && isId(ts[1], "fn")) { ts = ts.slice(1); continue } // extern "C" fn
      break
    }
    const first = ts[0]
    const fn = (name, ps, dropSelf, isStatic) => header([...(isStatic ? [H("static")] : []), H(name, isStatic), H("=", true), ...arrow(params(ps, ctx, dropSelf))], n, K())
    if (!ts.length) return { flatten: K() } // a bare block
    // functions
    if ((L === "python" && isId(first, "def")) || (L === "javascript" && isId(first, "function") && ts[1]?.k === "id") || (L === "rust" && isId(first, "fn"))) {
      const open = ts.findIndex(t => isOp(t, "("))
      const ps = ts.slice(open + 1, closeOf(ts, open))
      const isStatic = L === "rust" && ctx.inImpl && !ps.some(t => isId(t, "self"))
      return fn(ts[1].v, ps, L !== "javascript", isStatic)
    }
    if (L === "go" && isId(first, "func") && (ts[1]?.k === "id" || isOp(ts[1], "("))) {
      let k = 1, receiver = null
      if (isOp(ts[1], "(")) { const c = closeOf(ts, 1); receiver = ts.slice(2, c); k = c + 1 }
      if (ts[k]?.k !== "id") return null
      const open = k + 1, r = fn(ts[k].v, ts.slice(open + 1, closeOf(ts, open)))
      if (receiver) {
        // a method: merged into the class of its receiver type, the receiver is this
        r.method = receiver.filter(t => t.k === "id").pop()?.v
        r.receiver = receiver[0]?.k === "id" && receiver.length > 1 ? receiver[0].v : null
      }
      return r
    }
    // rust: if as a value (`let y = if c {`), a chain of guards
    const ifAt = L === "rust" ? findTop(ts, t => isId(t, "if")) : -1
    if (ifAt > 0 && !isId(ts[ifAt + 1], "let")) {
      const guards = [guard(cond(ts.slice(ifAt + 1), ctx), K(), n.cm)]
      for (let s = sibs.next(); s && s.toks && isId(s.toks[0], "else"); s = sibs.next()) {
        sibs.skip()
        guards.push(guard(isId(s.toks[1], "if") ? cond(s.toks.slice(2), ctx) : null, s.kidsDone, s.cm))
      }
      return { guards, at: ifAt }
    }
    // conditions and loops
    if (isId(first, "if") && !(L === "rust" && isId(ts[1], "let"))) {
      if (L === "go") {
        const semi = findTop(ts, t => isOp(t, ";"))
        if (semi > 0) return { pre: simple({ toks: ts.slice(1, semi) }, ctx), node: header([H("if"), ...cond(ts.slice(semi + 1), ctx), H(":")], n, K()) }
      }
      return header([H("if"), ...cond(ts.slice(1), ctx), H(":")], n, K())
    }
    if ((L === "python" && isId(first, "elif")) || (isId(first, "else") && isId(ts[1], "if"))) {
      return header([H("else"), H("if", true), ...cond(ts.slice(L === "python" && isId(first, "elif") ? 1 : 2), ctx), H(":")], n, K())
    }
    if (isId(first, "else") && ts.length === 1) return header([H("else:")], n, K())
    if (isId(first, "while") && !(L === "rust" && isId(ts[1], "let"))) return header([H("while"), ...cond(ts.slice(1), ctx), H(":")], n, K())
    if (isId(first, "loop") && ts.length === 1) return header([H("loop:")], n, K())
    if (isId(first, "for")) return forLoop(ts, n, K(), ctx)
    if (L === "javascript" && isId(first, "do") && ts.length === 1) {
      // do { } while (c): a loop that breaks at its end
      const w = sibs.next()
      if (w && isId(w.toks?.[0], "while") && !w.kids) {
        sibs.skip()
        return header([H("loop:")], n, [...K(), node([H("if"), H("not", true), ...withSp(wrap(cond(w.toks.slice(1), ctx))), H(":"), H("break", true)])])
      }
      return header([H("loop:")], n, K())
    }
    if (L === "python" && isId(first, "with")) {
      const as = findTop(ts, t => isId(t, "as"))
      const pre = as > 0 ? [node(assign([H(str(ts.slice(as + 1)))], expr(ts.slice(1, as), ctx)))] : [node(expr(ts.slice(1), ctx))]
      return { flatten: [...pre, ...K()] }
    }
    // try / except / catch / finally: a ( ) scope that catches
    if (isId(first, "try") && ts.length === 1) {
      const handlers = [], after = []
      for (let s = sibs.next(); s && s.toks; s = sibs.next()) {
        const h = s.toks
        if (isId(h[0], ["except", "catch"])) {
          sibs.skip()
          let v = "e"
          if (L === "python") { const as = findTop(h, t => isId(t, "as")); if (as > 0) v = h[as + 1].v }
          else if (isOp(h[1], "(")) v = h[2]?.v ?? "e"
          const what = L === "python" ? h.slice(1).filter(t => !isOp(t, ":")) : []
          const as = what.findIndex(t => isId(t, "as"))
          const kind = as >= 0 ? what.slice(0, as) : what
          handlers.push(header([H("catch:"), ...arrow([[H(v)]])], { cm: kind.length ? "except " + srcText(kind) : s.cm }, s.kidsDone))
        } else if (isId(h[0], "finally")) { sibs.skip(); after.push(comment("finally:"), ...s.kidsDone) }
        else if (isId(h[0], "else") && h.length <= 2 && L === "python" && handlers.length) { sibs.skip(); after.push(comment("else (when nothing was thrown):"), ...s.kidsDone) }
        else break
      }
      return { flatten: [header([H("(")], n, [...handlers, ...K()], { end: ")" }), ...after] }
    }
    // switch and match: guards (the cases are the body as it is)
    const choiceAt = L === "python" ? -1 : findTop(ts, t => isId(t, ["switch", "match"]))
    if (choiceAt >= 0) return { guards: choice(ts.slice(choiceAt), n.kids, ctx), at: choiceAt }
    // classes
    if ((L === "python" || L === "javascript") && isId(first, "class")) return classNode(ts, n, K(), ctx)
    if (L === "rust" && isId(first, "struct")) return { struct: ts[1].v, fields: fieldsOf(n.kids) }
    if (L === "go" && isId(first, "type") && isId(ts[2], "struct")) return { struct: ts[1].v, fields: fieldsOf(n.kids) }
    if (L === "rust" && isId(first, "impl")) return { impl: implName(ts), kids: K() }
    if ((L === "rust" && isId(first, ["enum", "trait"])) || (L === "go" && isId(first, "type"))) return { flatten: [comment(srcText(ts) + " { ... }")] }
    return null
  }

  function forLoop(ts, n, kids, ctx) {
    const L = ctx.lang
    if (L === "python" || L === "rust") {
      const inAt = findTop(ts, t => isId(t, "in"))
      const vars = loopVars(ts.slice(1, inAt)), over = noNl(ts.slice(inAt + 1))
      let m
      if (L === "python" && vars.length === 1 && isId(over[0], "range") && isOp(over[1], "(") && closeOf(over, 1) === over.length - 1) {
        const args = commas(over.slice(2, -1))
        if (args.length === 1) return header(counting(str(vars[0]), [H("0")], args[0], false, ctx), n, kids)
        if (args.length === 2) return header(counting(str(vars[0]), args[0], args[1], false, ctx), n, kids)
      }
      if (L === "rust" && vars.length === 1) {
        let o = over
        if (isOp(o[0], "(") && closeOf(o, 0) === o.length - 1) o = o.slice(1, -1)
        const r = findTop(o, t => isOp(t, ["..", "..="]))
        if (r > 0) return header(counting(str(vars[0]), o.slice(0, r), o.slice(r + 1), o[r].v === "..=", ctx), n, kids)
      }
      const e = eachLoop(vars, over, ctx)
      return header(e.toks, n, kids)
    }
    if (L === "javascript") {
      const inner = ts.slice(2, closeOf(ts, 1))
      const of = findTop(inner, t => isId(t, ["of", "in"]))
      if (of > 0) {
        const e = isId(inner[of], "in") ? eachLoop(loopVars(inner.slice(0, of)), [...inner.slice(of + 1), H(".keys")], ctx) : eachLoop(loopVars(inner.slice(0, of)), inner.slice(of + 1), ctx)
        return header(e.toks, n, kids)
      }
      return cFor(splitTop(inner, t => isOp(t, ";")), n, kids, ctx)
    }
    // go
    const rest = ts.slice(1)
    if (!rest.length) return header([H("loop:")], n, kids)
    const range = findTop(rest, t => isId(t, "range"))
    if (range >= 0) {
      const lhs = rest.slice(0, Math.max(0, range - 1)).filter(t => !isOp(t, [":=", "="]))
      let vars = commas(lhs).filter(p => p.length)
      if (vars.length === 2) vars = isId(vars[0][0], "_") ? [vars[1]] : [vars[1], vars[0]]
      else if (vars.length === 1) vars = [[H("_")], vars[0]]
      return header([...withSp(wrap(expr(rest.slice(range + 1), ctx)), false), H(".each:"), ...arrow(vars.map(v => [H(str(v))]))], n, kids)
    }
    const parts = splitTop(rest, t => isOp(t, ";"))
    if (parts.length === 3) return cFor(parts, n, kids, ctx)
    return header([H("while"), ...cond(rest, ctx), H(":")], n, kids)
  }
  // for (init; cond; step): counting when it is `i = a; i < b; i++`, else a while loop
  function cFor([init, c, step], n, kids, ctx) {
    const L = ctx.lang
    init = noNl(init).filter(t => !isId(t, ["let", "var", "const"])); c = noNl(c); step = noNl(step)
    const eq = findTop(init, t => isOp(t, ["=", ":="]))
    const v = eq === 1 ? init[0].v : null
    const up = v && (str(step) === v + "++" || str(step) === "++" + v || str(step).replace(/\s/g, "") === v + "+=1")
    if (up && c.length > 2 && isId(c[0], v) && isOp(c[1], ["<", "<="])) return { flatten: [header(counting(v, init.slice(eq + 1), c.slice(2), c[1].v === "<=", ctx), n, kids)] }
    const pre = init.length ? simple({ toks: L === "go" ? init : [H("let"), ...withSp(init)] }, { ...ctx, lang: L === "go" ? "go" : "javascript" }) : []
    const stepNode = step.length ? simple({ toks: step }, ctx) : []
    return { flatten: [...pre, header([H("while"), ...withSp(c.length ? expr(c, ctx) : [H("true")]), H(":")], n, [...kids, ...stepNode])] }
  }

  // switch / match: a chain of guards `{ x == 1 }: ...`, `{ }: ...`; kids are the cases or arms as
  // they are (`case 1:` and the statements after it, `1 | 2 => value`)
  function choice(ts, kids, ctx) {
    const L = ctx.lang
    let subject = noNl(ts.slice(1))
    if (L === "go") { const semi = findTop(subject, t => isOp(t, ";")); if (semi >= 0) subject = subject.slice(semi + 1) }
    if (isOp(subject[0], "(") && closeOf(subject, 0) === subject.length - 1) subject = subject.slice(1, -1)
    const x = expr(subject, ctx)
    const either = parts => parts.flatMap((p, k) => k ? [H("or", true), ...withSp(p)] : p)
    const test = pat => {
      pat = noNl(pat)
      if (isId(pat[0], "_") && pat.length === 1) return []
      return either(splitTop(pat, t => isOp(t, "|")).map(a => {
        const r = findTop(a, t => isOp(t, ["..=", ".."]))
        if (r > 0 && x.length) return [...x, H(">=", true), ...withSp(expr(a.slice(0, r), ctx)), H("and", true), ...withSp(x), H(a[r].v === "..=" ? "<=" : "<", true), ...withSp(expr(a.slice(r + 1), ctx))]
        return x.length ? [...x, H("==", true), ...withSp(expr(a, ctx))] : expr(a, ctx)
      }))
    }
    const out = []
    if (L === "rust") {
      for (const k of kids ?? []) {
        const at = k.toks ? findTop(k.toks, t => isOp(t, "=>")) : -1
        if (at < 0) { out.push(k.toks ? { ...k, toks: expr(k.toks, ctx), kids: k.kids && block(k.kids, ctx) } : k); continue }
        let pat = k.toks.slice(0, at), when = null
        const g = findTop(pat, t => isId(t, "if"))
        if (g > 0) { when = pat.slice(g + 1); pat = pat.slice(0, g) }
        let c = test(pat)
        if (when) c = c.length ? [...c, H("and", true), ...withSp(expr(when, ctx))] : expr(when, ctx)
        const value = k.toks.slice(at + 1)
        out.push(guard(c, value.length ? [node(expr(value, ctx))] : block(k.kids ?? [], ctx), k.cm))
      }
      return out
    }
    // case a, b: ... / default: ...
    let arm = null
    const arms = []
    for (const k of kids ?? []) {
      if (k.toks && isId(k.toks[0], ["case", "default"])) {
        const t = isOp(k.toks[k.toks.length - 1], ":") ? k.toks.slice(0, -1) : k.toks
        const pats = isId(t[0], "default") ? null : commas(t.slice(1))
        if (arm && !arm.kids.length && pats && arm.pats) { arm.pats.push(...pats); continue } // case 1: case 2: share
        arm = { pats, kids: [], cm: k.cm }
        arms.push(arm)
        continue
      }
      if (!arm) { arms.push({ other: k }); continue }
      if (k.toks && isId(k.toks[0], ["break", "fallthrough"]) && k.toks.length === 1) continue
      arm.kids.push(k)
    }
    for (const a of arms) {
      if (a.other) { out.push(a.other); continue }
      const c = a.pats ? either(a.pats.map(p => x.length ? [...x, H("==", true), ...withSp(expr(p, ctx))] : expr(p, ctx))) : null
      out.push(guard(c, block(a.kids, ctx), a.cm))
    }
    return out
  }

  // classes: `class Name(a, b): ...`
  function classNode(ts, n, kids, ctx) {
    const L = ctx.lang
    const name = ts[1].v
    let base = null
    if (L === "python" && isOp(ts[2], "(")) base = ts.slice(3, closeOf(ts, 2)).filter(t => t.k === "id" && t.v !== "object")[0]?.v ?? null
    if (L === "javascript" && isId(ts[2], "extends")) base = ts[3]?.v
    return makeClass(name, base, kids, ctx)
  }
  // a class from its translated body: constructor parameters it keeps (`this.x = x`) are fields, the
  // others `local x`; its other `this.y = v` declare fields `y = v` and its locals are `local z = v`;
  // fields assigned in methods or deeper in the constructor are var fields
  function makeClass(name, base, kids, ctx, fields = null) {
    let ps = fields ? fields.map(f => ({ v: f, field: true })) : []
    const body = base ? [node([H("extend"), H(base, true)])] : []
    const decls = new Map() // field name -> the statement declaring it
    const setsOf = ts => /^this\.([\w$]+) = /.exec(str(ts))?.[1]
    const declare = (k, f) => {
      const at = k.toks.findIndex(t => t.v === "=")
      const d = { ...k, toks: [H(f), ...k.toks.slice(at)] }
      decls.set(f, d)
      return d
    }
    for (const k of kids) {
      if (k.ctor) {
        const ctorParams = k.ctorParams
        const taken = new Set()
        const rest = []
        for (const s of k.kids ?? []) {
          const m = s.toks && /^this\.([\w$]+) = ([\w$]+)$/.exec(str(s.toks))
          if (m && m[1] === m[2] && !taken.has(m[1]) && ctorParams.some(p => p.replace(/\(=.*$/, "") === m[1])) { taken.add(m[1]); continue }
          rest.push(s)
        }
        ps = ctorParams.map(p => ({ v: p, field: taken.has(p.replace(/\(=.*$/, "")) }))
        for (const s of rest) {
          if (!s.toks || s.kids) { body.push(s); continue }
          const f = setsOf(s.toks)
          // `this.y = v`: a field, declared once
          if (f && !decls.has(f) && !ps.some(p => p.field && p.v.replace(/\(=.*$/, "") === f)) { body.push(declare(s, f)); continue }
          // `z = v` and `var z = v`: a local of the constructor
          if (/^(var )?[\w$]+ = /.test(str(s.toks))) { body.push({ ...s, toks: [H("local"), ...withSp(s.toks)] }); continue }
          body.push(s)
        }
        continue
      }
      // `x = 1` in the class body: a python class attribute is static, a javascript field a field
      const a = k.toks && !k.kids && !k.toks.some(t => t.v === "->") && /^([\w$]+) = /.exec(str(k.toks))
      if (a && ctx.lang === "python") { body.push({ ...k, toks: [H("static"), ...withSp(k.toks)] }); continue }
      if (a && ctx.lang === "javascript") { decls.set(a[1], k); body.push(k); continue }
      body.push(k)
    }
    // fields assigned in methods, in blocks of the constructor, or set twice are var fields
    const assigned = new Set()
    const visit = ns => ns.forEach(k => { if (k.toks) { const m = /^this\.([\w$]+) ([-+*\/%&|^]|\/\/|\*\*|<<|>>)?= /.exec(str(k.toks)); if (m) assigned.add(m[1]) } if (k.kids) visit(k.kids) })
    body.forEach(k => { if (k.kids) visit(k.kids); else if (k.toks && setsOf(k.toks)) assigned.add(setsOf(k.toks)) })
    let hasVar = false
    for (const p of ps) if (p.field && assigned.has(p.v.replace(/\(=.*$/, ""))) { p.v = "var " + p.v; assigned.delete(p.v.replace(/^var |\(=.*$/g, "")); hasVar = true }
    for (const [f, d] of decls) if (assigned.has(f)) { d.toks = [H("var"), ...withSp(d.toks)]; assigned.delete(f); hasVar = true }
    const vars = [...assigned].map(f => node([H("var"), H(f, true), H("=", true), H("null", true)]))
    if (vars.length) hasVar = true
    body.splice(base ? 1 : 0, 0, ...vars)
    const params = ps.map(p => [H(p.field ? p.v : "local " + p.v)])
    const head = [...(hasVar ? [H("mutable"), H("class", true)] : [H("class")]), H(name, true), ...(params.length ? [H("("), ...paramList(params, false), H(")")] : [])]
    if (!body.length) return { node: node(head) }
    return { node: node([...head, H(":")], body) }
  }

  // the statements of a body, translated
  function block(kids, ctx) {
    const out = []
    const classes = new Map() // rust structs and go types, for their impls and methods
    const classFor = name => {
      let c = classes.get(name)
      if (!c) { c = { fields: [], methods: [] }; classes.set(name, c); out.push({ classOf: name }) }
      return c
    }
    const inline = s => s && ctx.lang === "javascript" ? inlineBody(s) ?? s : s
    for (let i = 0; i < (kids?.length ?? 0); i++) {
      const n = inline(kids[i])
      if (n.blank || n.lines || !n.toks) { out.push(n); continue }
      if (!n.kids) {
        // javascript class bodies: fields, methods are blocks
        if (ctx.inClass && ctx.lang === "javascript" && n.toks.length >= 3 && n.toks[0].k === "id" && isOp(n.toks[1], "=")) {
          out.push({ ...n, toks: assign([H(n.toks[0].v)], expr(n.toks.slice(2), ctx)) }); continue
        }
        out.push(...simple(n, ctx))
        continue
      }
      // a block: its own statements first (methods of classes know their class)
      const head = n.toks.filter(t => t.k !== "attr")
      const sub = { ...ctx, inClass: false, inImpl: ctx.inClass && ctx.lang === "rust" }
      if (isId(head[0], "class")) { sub.inClass = true; sub.className = head[1]?.v }
      if (ctx.lang === "rust" && isId(head[0], "impl")) { sub.inClass = true; sub.className = implName(head) }
      // a method: `name(args) {` in a javascript class, `def __init__(self)` in python
      if (ctx.inClass && ctx.lang === "javascript" && !isId(head[0], ["function", "if", "for", "while", "switch", "try"])) {
        let ts = head, isStatic = false
        if (isId(ts[0], "static")) { isStatic = true; ts = ts.slice(1) }
        if (isId(ts[0], ["get", "set"]) && ts[1]?.k === "id") ts = ts.slice(1)
        if (isId(ts[0], "async")) ts = ts.slice(1)
        if (isOp(ts[0], "*")) ts = ts.slice(1)
        if (ts[0]?.k === "id" && isOp(ts[1], "(")) {
          const ps = ts.slice(2, closeOf(ts, 1))
          const body = block(n.kids, { ...ctx, inClass: false })
          if (ts[0].v === "constructor") { out.push({ ctor: true, ctorParams: params(ps, ctx).map(p => str(p)), kids: body }); continue }
          out.push(header([...(isStatic ? [H("static")] : []), H(ts[0].v, isStatic), H("=", true), ...arrow(params(ps, ctx))], n, body))
          continue
        }
      }
      if (ctx.inClass && ctx.lang === "python" && isId(head[0], "def") && isId(head[1], "__init__")) {
        const open = head.findIndex(t => isOp(t, "("))
        out.push({ ctor: true, ctorParams: params(head.slice(open + 1, closeOf(head, open)), ctx, true).map(p => str(p)), kids: block(n.kids, sub) })
        continue
      }
      let done = null
      const K = () => done ??= block(n.kids, sub)
      const sibs = {
        next: () => {
          const s = inline(kids[i + 1])
          if (s && s.kids && !s.kidsDone) s.kidsDone = block(s.kids, { ...ctx, inClass: false })
          return s
        },
        skip: () => { i++ },
      }
      const r = blockNode(n, K, sub, sibs)
      if (!r) { out.push(blockExpr(n, K(), ctx)); continue } // an arrow function or closure passed to a call
      if (r.flatten) out.push(...r.flatten)
      else if (r.pre) out.push(...r.pre, r.node)
      else if (r.guards) out.push(...guardsAt(r.guards, head, r.at, ctx))
      else if (r.struct) classFor(r.struct).fields.push(...r.fields)
      else if (r.impl) classFor(r.impl).methods.push(...r.kids)
      else if (r.method) classFor(r.method).methods.push(replaceName(r, r.receiver, "this"))
      else if (r.node) out.push(r.node)
      else out.push(r)
    }
    // rust structs with their impls, go types with their methods
    return out.flatMap(k => k.classOf ? [makeClass(k.classOf, null, classes.get(k.classOf).methods, ctx, classes.get(k.classOf).fields).node] : [k])
  }
  // name replaced by another in all statements of r (a go receiver becomes this)
  function replaceName(r, from, to) {
    if (!from) return r
    const re = new RegExp(`(^|[^\\w$.])${from.replace(/\$/g, "\\$")}(?=[^\\w$]|$)`, "g")
    const fix = n => ({ ...n, toks: n.toks ? n.toks.map(t => t.k === "h" || t.k === "id" ? { ...t, v: t.v.replace(re, `$1${to}`) } : t) : n.toks, kids: n.kids ? n.kids.map(fix) : n.kids })
    return fix(r)
  }

  // the guards of a switch or match; when it is a value (`let y = match x {`) the first goes on
  // that line, the others line up under it
  function guardsAt(guards, ts, at, ctx) {
    const before = at > 0 ? ts.slice(0, at) : []
    if (!before.length) return guards
    const lhs = simple({ toks: [...before, H("__value__", true)] }, ctx)[0].toks
    const prefix = str(lhs).replace(/__value__$/, "")
    return guards.map((g, k) => k === 0 ? { ...g, toks: [H(prefix), ...g.toks], kidsAlign: prefix.length } : { ...g, align: prefix.length })
  }

  // an expression whose last part is a block: `xs.forEach((x) => {`, `foo(function (a) {`, `|x| {`
  function blockExpr(n, kids, ctx) {
    const L = ctx.lang
    let ts = n.toks.filter(t => t.k !== "attr"), ps = null, from = -1
    const last = ts[ts.length - 1]
    if (L === "javascript" && isOp(last, "=>")) {
      const p = ts[ts.length - 2]
      if (isOp(p, ")")) { from = openOf(ts, ts.length - 2); ps = ts.slice(from + 1, ts.length - 2) }
      else if (p?.k === "id") { from = ts.length - 2; ps = [p] }
      if (isId(ts[from - 1], "async")) from--
    } else if (L === "javascript" && isOp(last, ")")) {
      const o = openOf(ts, ts.length - 1)
      if (isId(ts[o - 1], "function")) { from = o - 1; ps = ts.slice(o + 1, ts.length - 1); if (isId(ts[from - 1], "async")) from-- }
      else if (ts[o - 1]?.k === "id" && isId(ts[o - 2], "function")) { from = o - 2; ps = ts.slice(o + 1, ts.length - 1) }
    } else if (L === "rust") {
      let e = ts.length - 1
      if (findTop(ts, t => isOp(t, "->")) >= 0 && !isOp(last, "|")) e = ts.findLastIndex(t => isOp(t, "->")) - 1
      if (isOp(ts[e], "|")) { const o = ts.findLastIndex((t, k) => k < e && isOp(t, "|")); from = o; ps = ts.slice(o + 1, e) }
      else if (isOp(ts[e], "||")) { from = e; ps = [] }
      if (isId(ts[from - 1], "move")) from--
    } else if (L === "go") {
      const f = ts.findLastIndex(t => isId(t, "func"))
      if (f >= 0 && isOp(ts[f + 1], "(")) { from = f; ps = ts.slice(f + 2, closeOf(ts, f + 1)) }
    }
    if (from < 0) {
      // something else with a block: kept, with a colon
      return header([...expr(ts, ctx), H(":")], n, kids, { after: n.after ? expr(n.after, ctx) : undefined })
    }
    let before = ts.slice(0, from)
    const fnArrow = arrow(params(ps ?? [], ctx))
    let after = n.after ? noNl(n.after) : null
    // an argument of a call: the call takes it as a block (`xs.each: x ->`, other arguments move into
    // its parentheses: `setTimeout(100): ->`), or when the expression goes on after the call, the
    // function spans lines in its parentheses (`xs.map(x ->` ... `).sum`)
    if (before.length && isOp(before[before.length - 1], ["(", ","]) && after && after.length) {
      const close = findTop(after, t => isOp(t, ")"))
      if (close >= 0) {
        const wasOpen = isOp(before[before.length - 1], "(")
        const more = isOp(after[0], ",") ? after.slice(1, close) : []
        let rest = after.slice(close + 1)
        while (rest.length && isOp(rest[rest.length - 1], ";")) rest = rest.slice(0, -1)
        if (!rest.length) {
          const callee = before.slice(0, -1)
          const call = wasOpen ? (more.length ? [...callee, H("("), ...withSp(more, false), H(")")] : callee)
            : [...callee, ...(more.length ? [H(","), ...withSp(more)] : []), H(")")]
          return header([...statementToks(call, ctx), H(":"), ...fnArrow], n, kids)
        }
        return header([...statementToks(before, ctx), ...withSp(fnArrow, !wasOpen)], n, kids, { end: ")" + (more.length ? ", " + str(expr(more, ctx)) + ")" : ""), after: expr(rest, ctx) })
      }
    }
    // the value of a declaration or assignment: `const f = (a) => {`, `let f = |x| {`
    const asStatement = simple({ toks: [...before, H("__fn__", true)] }, ctx)[0]?.toks ?? []
    const s = str(asStatement)
    if (/__fn__$/.test(s)) return header([H(s.replace(/\s*__fn__$/, "")), ...fnArrow], n, kids, { after: after?.length ? expr(after, ctx) : undefined })
    return header([...expr(before, ctx), ...withSp(fnArrow, true)], n, kids, { after: after?.length ? expr(after, ctx) : undefined })
  }

  // ---- mutable variables ----

  // names assigned again in a body inside the one that first assigns them need `var` there
  // (`total = 0` then `for x in xs: total += x`); the first assignment becomes `var`
  function markVars(nodes, ctx) {
    const scope = (body, depth, defs) => {
      for (const n of body) {
        if (!n.toks || n.ctor) continue
        const s = str(n.toks)
        const m = /^(?:local )?(var )?([\w$]+(?:, (?:var )?[\w$]+)*) (\/\/|\*\*|<<|>>|[-+*\/%&|^])?= /.exec(s)
        if (m && !/->$/.test(s.trim()) || (m && n.kids)) {
          for (const name of m[2].split(", ").map(x => x.replace(/^var /, ""))) {
            const d = defs.get(name)
            if (!d) { if (!m[3]) defs.set(name, { node: n, depth, isVar: !!m[1] }) }
            else if (depth > d.depth || m[3] && depth >= d.depth && d.depth >= 0) d.mutable = true
          }
        }
        if (n.kids) {
          // a function starts a scope of its own (python functions cannot assign names around them)
          const isFn = /^[\w$]+ = .*->$/.test(s) || /^(?:mutable )?class /.test(s)
          if (isFn && ctx.lang === "python") scope(n.kids, 0, new Map())
          else scope(n.kids, depth + 1, isFn ? new Map([...defs].map(([k, v]) => [k, v])) : defs)
        }
      }
    }
    const defs = new Map()
    scope(nodes, 0, defs)
    // `var` goes in front of the name in what is assigned: `a, var b = ...`
    const mark = ds => {
      for (const [name, d] of ds) {
        if (!d.mutable || d.isVar) continue
        const ts = d.node.toks, eq = ts.findIndex(t => (t.k === "op" || t.k === "h") && /^(\/\/|\*\*|<<|>>|[-+*\/%&|^])?=$/.test(t.v))
        if (eq < 0) continue
        const lhs = str(ts.slice(0, eq)).replace(new RegExp(`(^local |^|, )(${name.replace(/\$/g, "\\$")})$|(^local |^|, )(${name.replace(/\$/g, "\\$")})(?=,)`), (m, a, b, c, e) => `${a ?? c}var ${b ?? e}`)
        d.node.toks = [H(lhs), ...ts.slice(eq)]
        d.isVar = true
      }
    }
    mark(defs)
    // functions: their own scopes, marked as they go
    const walk = body => body.forEach(n => {
      if (!n.kids) return
      const s = n.toks ? str(n.toks) : ""
      if (/->$/.test(s) && /^([\w$]+ = |(?:mutable )?class )/.test(s) || /^(?:mutable )?class [\w$]+\b.*:$/.test(s)) { const ds = new Map(); scope(n.kids, 0, ds); mark(ds) }
      walk(n.kids)
    })
    walk(nodes)
  }

  // ---- writing it out ----

  function emit(nodes, indent, out = []) {
    for (const n of nodes) {
      if (n.blank) { if (out.length && out[out.length - 1] !== "") out.push(""); continue }
      if (n.lines) { for (const l of n.lines) out.push(spaces(indent) + ("# " + l).trimEnd()); continue }
      if (!n.toks) continue
      const pad = spaces(indent + (n.align ?? 0))
      const text = str(n.toks, indent + (n.align ?? 0))
      const cm = n.cm ? "# " + n.cm : ""
      if (!text) { if (cm) out.push(pad + cm); continue }
      out.push(pad + text + (cm ? "  " + cm : ""))
      if (n.kids) {
        const before = out.length
        emit(n.kids, indent + (n.align ?? n.kidsAlign ?? 0) + INDENT, out)
        if (out.length === before && n.toks.length) out.push(spaces(indent + (n.align ?? n.kidsAlign ?? 0) + INDENT) + "null")
      }
      if (n.end) out.push(spaces(indent) + n.end + (n.after ? str(n.after, indent) : ""))
      else if (n.after && n.after.length) out.push(spaces(indent) + str(n.after, indent))
    }
    return out
  }

  // source in lang (python, javascript, rust or go; detected when not given) as hotel code
  function translate(source, lang) {
    lang = lang || detect(source)?.lang
    if (!lang) return null
    const toks = lex(source.replace(/\r\n?/g, "\n"), lang)
    const tree = lang === "python" ? pyTree(toks) : braceTree(toks, lang)
    const ctx = { lang }
    const nodes = block(tree.kids ?? [], ctx)
    markVars(nodes, ctx)
    const out = emit(nodes, 0)
    while (out.length && out[out.length - 1] === "") out.pop()
    while (out.length && out[0] === "") out.shift()
    return { lang, text: out.join("\n") + (/\n\s*$/.test(source) ? "\n" : "") }
  }

  return { scanBrackets, codeOf, opensBody, format, reindent, detect, translate, INDENT }
})()
if (typeof window !== "undefined") window.hotelEdits = hotelEdits
if (typeof module !== "undefined") module.exports = hotelEdits
