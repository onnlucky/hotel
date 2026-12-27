import { basicSetup } from "codemirror"
import { EditorView, ViewPlugin, Decoration, WidgetType, keymap, gutter, GutterMarker } from "@codemirror/view"
import { EditorState, Text, StateField, StateEffect, EditorSelection, Prec, RangeSet, ChangeSet } from "@codemirror/state"
import { StreamLanguage, syntaxHighlighting, HighlightStyle, indentUnit, indentService } from "@codemirror/language"
import { indentMore, indentLess, moveLineUp, moveLineDown, toggleComment } from "@codemirror/commands"
import { openSearchPanel, gotoLine } from "@codemirror/search"
import { acceptCompletion, closeCompletion } from "@codemirror/autocomplete"
import { tags } from "@lezer/highlight"

export async function mountEditor(opts = {}) {
const isPage = opts.mode === "page"
const isEmbed = !isPage
const session = opts.session ?? null
const sessionIndex = opts.sessionIndex ?? 0
const initialSource = opts.source ?? ""
const cleanups = []
const onWin = (ev, fn, opt) => { window.addEventListener(ev, fn, opt); cleanups.push(() => window.removeEventListener(ev, fn, opt)) }
let buildTimer = null

const mk = (tag, cls, text) => {
  const e = document.createElement(tag)
  if (cls) e.className = cls
  if (text !== undefined) e.textContent = text
  return e
}

let root, stopBar, editorParent, showPanel, fileEl = null, statsEl = null, statusEl = null
let restartEl = null, saveButton = null, upgradeEl = null, commandsButton = null, resetButton = null

if (isPage) {
  const host = opts.parent ?? document.body
  root = host.querySelector(".hotel-editor")
  stopBar = host.querySelector(".hotel-stopbar")
  editorParent = host.querySelector(".hotel-cm")
  showPanel = root.querySelector(".hotel-show")
  if (!showPanel) {
    showPanel = mk("div", "hotel-show")
    showPanel.hidden = true
    root.append(showPanel)
  }
  fileEl = host.querySelector(".hotel-file")
  statsEl = host.querySelector(".hotel-stats")
  statusEl = host.querySelector(".hotel-status")
  restartEl = host.querySelector(".hotel-restart")
  saveButton = host.querySelector(".hotel-save")
  upgradeEl = host.querySelector(".hotel-upgrade")
  commandsButton = host.querySelector(".hotel-commands")
} else {
  const showBar = opts.toolbar !== false
  root = mk("div", "hotel-editor hotel-embed" + (showBar ? "" : " no-bar"))
  if (showBar) {
    const bar = mk("div", "hotel-bar")
    if (opts.title) bar.append(mk("span", "hotel-title", opts.title))
    statsEl = mk("span", "hotel-stats", "starting")
    statusEl = mk("span", "hotel-status")
    commandsButton = mk("button", "hotel-commands", "Commands")
    commandsButton.type = "button"
    commandsButton.title = "all commands and their keys (Cmd/Ctrl-K)"
    restartEl = mk("button", "hotel-restart", "Re-run")
    restartEl.type = "button"
    restartEl.title = "run the whole script from scratch"
    resetButton = mk("button", "hotel-reset", "Reset")
    resetButton.type = "button"
    resetButton.title = "restore the original snippet"
    resetButton.disabled = true
    bar.append(statsEl, statusEl, commandsButton, restartEl, resetButton)
    root.append(bar)
  }
  stopBar = mk("div", "hotel-stopbar")
  stopBar.hidden = true
  editorParent = mk("div", "hotel-cm")
  showPanel = mk("div", "hotel-show")
  showPanel.hidden = true
  root.append(stopBar, editorParent, showPanel)
  if (opts.replace) opts.replace.replaceWith(root)
  else if (opts.parent) opts.parent.append(root)
}

let paletteEl = null
const isActive = () => isPage || root.contains(document.activeElement) || (paletteEl && paletteEl.contains(document.activeElement))


// ---- syntax highlighting: a small stream tokenizer for hotel ----
const keywords = new Set(["if", "unless", "else", "loop", "while", "return", "break", "continue",
  "goto", "throw", "catch", "var", "class", "extend", "super", "this", "and", "or", "xor", "not", "isa"])
const atoms = new Set(["true", "false", "null", "undefined"])
// state.inString: the quotes of the text the line is in: " and ' end on their line, """ and ''' at
// the line that starts with them
function token(stream, state) {
  if (state.inString) {
    const q = state.inString
    if (q.length === 3) {
      if (stream.sol() && stream.match(new RegExp("^[ \\t]*" + q))) { state.inString = null; return "string" }
      stream.skipToEnd()
      return "string"
    }
    while (!stream.eol()) {
      const ch = stream.next()
      if (ch === "\\") { stream.next(); continue }
      if (ch === q) { state.inString = null; break }
    }
    if (stream.eol()) state.inString = null
    return "string"
  }
  if (stream.eatSpace()) return null
  if (stream.match("###")) { stream.skipToEnd(); return "comment" }
  if (stream.peek() === "#") { stream.skipToEnd(); return "comment" }
  if (stream.match(/^("""|''')[ \t]*$/)) { state.inString = stream.current().trim(); return "string" }
  const q = stream.peek()
  if (q === '"' || q === "'") { stream.next(); state.inString = q; return token(stream, state) }
  if (stream.match(/^0x[0-9a-fA-F_]+|^0b[01_]+|^\d[\d_]*(\.\d[\d_]*)?(f(?![\w$]))?/)) return "number"
  if (stream.match(/^->|^\.\.|^[-+*\/%<>=!&|^~?:]+/)) return "operator"
  const word = stream.match(/^\$?[A-Za-z_][\w$]*/)
  if (word) {
    const w = word[0]
    if (keywords.has(w)) return "keyword"
    if (w === "mutable" && /^[ \t]+(class(?![\w$])|\{)/.test(stream.string.slice(stream.pos))) return "keyword"
    if (atoms.has(w)) return "atom"
    if (/^\s*(=[^=]|->)/.test(stream.string.slice(stream.pos)) && stream.start === stream.indentation()) return "def"
    return "variable"
  }
  stream.next()
  return null
}
const hotel = StreamLanguage.define({
  startState: () => ({ inString: null }),
  token,
  languageData: { commentTokens: { line: "#" }, autocomplete: (...a) => hotelComplete(...a) },
})
const hotelStyle = HighlightStyle.define([
  { tag: tags.keyword, class: "tok-keyword" },
  { tag: tags.string, class: "tok-string" },
  { tag: tags.number, class: "tok-number" },
  { tag: tags.atom, class: "tok-atom" },
  { tag: tags.comment, class: "tok-comment" },
  { tag: tags.operator, class: "tok-operator" },
  { tag: tags.definition(tags.variableName), class: "tok-definition" },
])

// ---- values: where each statement's value is shown ----
// After the last line for errors, short expressions and multiline assignments that end in a
// closing ) ] or }; on the line below when that line is empty; otherwise only in an overlay
// while the mouse is over the statement (see value overlays below). A multiline statement whose
// last line shows a value from inside it, or is in a body of it (a loop body, an `else`), shows its
// own after its first line; not an error, a print or the value of the branch that ran that shows
// inside it already (within).
// Values inside functions and blocks (traced) show after the line their statement ends on.
// An assignment of a passive value (a literal, a name, a function: nothing called, no operator)
// shows nothing, only when hovered.
const SHORT_LINE = 40
const isAssignment = text => /^\s*[^=(:>"']*?[^=!<>]=(?!=)/.test(text)
const isClosing = text => /^[)\]}]+$/.test(text.trim())

// whether the last line of a multiline statement belongs to a body inside it: a line it is indented
// under opens one, or it starts with an `else` or a guard
const opensBody = text => /(:|->)\s*(#.*)?$/.test(text)
function endsInBody(doc, first, last) {
  if (/^\s*(else(?![\w$])|\{.*\}\s*:)/.test(last.text)) return true
  let indent = last.text.search(/\S/)
  for (let n = last.number - 1; n >= first.number && indent > 0; n--) {
    const text = doc.line(n).text, at = text.search(/\S/)
    if (at < 0 || at >= indent || text[at] === "#") continue
    if (opensBody(text)) return true
    indent = at
  }
  return false
}

// guards, or an `if` with an else, on several lines: their value is that of the branch that ran
const branches = (doc, from, to) => {
  const first = doc.lineAt(from)
  return first.to < to && /^\s*(\{|if(?![\w$]))/.test(first.text) && endsInBody(doc, first, doc.lineAt(to))
}

// an undefined that is the value of a statement is almost an error: it says why, and a click on it
// shows where it came from. Inside functions and blocks it stays quiet, there it is often handled on
// the next line (its overlay says why)
const isAlmost = r => !!r.cause && !r.trace && !r.print && r.status === "ok"

// traced: the lines that show a value from inside a statement; within(from, to, result): whether
// one of those inside the statement shows its error, print or value
function placement(state, from, to, result, traced, within) {
  const doc = state.doc
  const first = doc.lineAt(from), last = doc.lineAt(to)
  if (result.passive && (result.trace || result.status === "ok")) return null
  if (result.after) return { at: last.to, kind: "after" }
  if (result.trace) return { at: last.to, kind: "end" }
  // a parse error shows on the line it is in, or that of the fix it hints (marked there, see parseErrorMarks)
  const errorLine = result.hint?.line ?? result.errorAt?.line
  if (errorLine >= first.number && errorLine <= last.number) return { at: doc.line(errorLine).to, kind: "end" }
  const assignment = isAssignment(first.text), multiline = first.number !== last.number
  const inside = multiline && endsInBody(doc, first, last)
  if (inside && within(from, to, result)) return null
  const endAt = inside || (multiline && traced.has(last.number)) ? first.to : last.to
  if (result.status !== "ok" || isAlmost(result)) return { at: endAt, kind: "end" } // errors, limits, passing asserts
  if (!assignment && last.text.length <= SHORT_LINE) return { at: endAt, kind: "end" }
  if (assignment && multiline && isClosing(last.text)) return { at: last.to, kind: "end" }
  if (last.number < doc.lines) {
    const next = doc.line(last.number + 1)
    if (next.text.trim() === "") return { at: next.from, kind: "below" }
  }
  if (!assignment && !multiline && result.value !== "null") return { at: endAt, kind: "end" }
  return null // hover only
}

// the value of each statement, as an (invisible) mark over the statement's lines, so it moves
// along with edits; the lines that show them are derived from this below. Traced values (from
// inside functions and blocks) are marks too, over their own statement
const valueMark = (result, stale) => Decoration.mark({ result, stale })
const isErrorMark = v => v.spec.result?.status === "error"
// the lines an edit touched, as [from, to] in the new document (from the start of the first line to
// the end of the last)
function touchedLines(tr) {
  const doc = tr.state.doc, touched = []
  tr.changes.iterChangedRanges((fa, ta, from, to) => touched.push([doc.lineAt(from).from, doc.lineAt(to).to]))
  return touched
}
// whether the code at pos (its first non-space from there) is in a line comment: after a # on its
// line that is not in a string or an inline (# comment #). A statement made into a comment has no
// value anymore, so it is dropped right away instead of kept as stale. (Text typed at the start of
// a value's mark goes before it, so the # is usually just before pos)
function commentedAt(doc, pos) {
  const line = doc.lineAt(pos), text = line.text
  let stop = pos - line.from
  while (stop < text.length && /\s/.test(text[stop])) stop++
  for (let i = 0, inString = false; i <= stop && i < text.length; i++) {
    const ch = text[i]
    if (inString) {
      if (ch === "\\") i++
      else if (ch === '"') inString = false
    } else if (ch === '"') inString = true
    else if (ch === "'") i = closingQuote(text, i)
    else if (ch === "#") {
      if (text[i - 1] !== "(") return true
      const close = text.indexOf("#)", i + 1)
      if (close < 0) return true
      i = close + 1
    }
  }
  return false
}
const setResults = StateEffect.define()
const results = StateField.define({
  create: () => Decoration.none,
  update(values, tr) {
    values = values.map(tr.changes)
    if (tr.docChanged) {
      // values from the edited statement down are out of date until the server answers; an error
      // of the statement being edited goes at once (the run after the edit shows it if it stays)
      const doc = tr.state.doc, touched = touchedLines(tr)
      let edited = doc.length
      tr.changes.iterChangedRanges((a, b, from) => { edited = Math.min(edited, doc.lineAt(from).from) })
      const ranges = []
      values.between(0, doc.length, (from, to, v) => {
        if (to >= edited && commentedAt(doc, from)) return
        if (isErrorMark(v) && touched.some(([a, b]) => from <= b && to >= a)) return
        ranges.push(valueMark(v.spec.result, v.spec.stale || to >= edited).range(from, to))
      })
      values = Decoration.set(ranges, true)
    }
    for (const e of tr.effects) if (e.is(setResults)) values = e.value
    return values
  },
})

// how much room there is for what is drawn after a line: {width} from where the text of a line
// starts to the right edge of the editor, {char} the width of a character, {em} of the font size.
// Measured by measureRoom, null until then
const setRoom = StateEffect.define()
const room = StateField.define({
  create: () => null,
  update(r, tr) {
    for (const e of tr.effects) if (e.is(setRoom)) r = e.value
    return r
  },
})
// (the scroller is watched too: with lines wider than it, codemirror sees no change when it resizes;
// a new room also refits the parameters after the run pickers, see fitArgs)
const measureRoom = ViewPlugin.fromClass(class {
  constructor(view) {
    this.view = view
    this.resized = new ResizeObserver(() => this.schedule())
    this.resized.observe(view.scrollDOM)
    this.schedule()
  }
  destroy() { this.resized.disconnect() }
  update(u) { if (u.geometryChanged) this.schedule() }
  schedule() {
    this.view.requestMeasure({
      key: this,
      read: view => {
        const line = view.contentDOM.querySelector(".cm-line")
        if (!line) return null
        const scroller = view.scrollDOM, box = scroller.getBoundingClientRect()
        const left = line.getBoundingClientRect().left + (parseFloat(getComputedStyle(line).paddingLeft) || 0) - box.left + scroller.scrollLeft
        return { width: Math.floor(scroller.clientWidth - left), char: view.defaultCharacterWidth, em: parseFloat(getComputedStyle(line).fontSize) || 13 }
      },
      write: (r, view) => {
        const had = view.state.field(room)
        if (!r || (had && had.width === r.width && had.char === r.char && had.em === r.em)) return
        // not while the view measures: right after
        setTimeout(() => view.dispatch({ effects: setRoom.of(r) }))
      },
    })
  }
})

// the values a return returned or a body or statement ends in (when it is several, or a return),
// `1, [2, 3]`, in at most room characters. A value that does not
// fit shows as much as fits, at least 3 characters, and an ellipsis; when not even that fits, the
// values before it end in `, …`, or `…`, or give up their last characters to an ellipsis: what
// shows always says when there is more
function fitValues(values, room) {
  const full = values.join(", ")
  if (full.length <= room) return full
  let out = ""
  for (let i = 0; i < values.length; i++) {
    const sep = i ? ", " : "", v = values[i]
    if (out.length + sep.length + v.length <= room) { out += sep + v; continue }
    const fits = room - out.length - sep.length - 1
    if (fits >= 3) return out + sep + v.slice(0, fits) + "\u2026"
    if (i && out.length + 3 <= room) return out + ", \u2026"
    if (out.length + 1 <= room) return out + "\u2026"
    return out.slice(0, Math.max(0, room - 1)) + "\u2026"
  }
  return out
}
// the characters left for a value drawn after line (`→  ` and the margin before it taken off)
function roomAfter(r, line) {
  if (!r) return Infinity
  return Math.floor((r.width - 2.5 * r.em) / r.char) - 1 - line.text.length - 3
}

// a line decoration (class + data-value) on the line where a value shows; CSS draws the text.
// One value per line: a statement's own value wins over traced ones, the outermost traced one
// (starting first) over those inside it, but an error over a value; but what a print inside it
// printed wins over a statement that has no value, or shows what it printed last
// (`xs.each: x -> print x`): that one is from the picked run
const rankOf = (r, printed) => r.unrun ? 3 : r.trace ? (r.status === "error" ? 0.5 : 1) : printed && r.status === "ok" && (r.print || r.value === "null") ? 2 : 0
const valueLines = EditorView.decorations.compute([results, "doc", room], state => {
  const doc = state.doc, traced = new Set(), printed = new Set(), owned = new Set(), lines = new Map()
  state.field(results).between(0, doc.length, (from, to, v) => {
    const r = v.spec.result
    if (r.trace) {
      traced.add(doc.lineAt(to).number)
      if (r.print && !r.unrun) printed.add(doc.lineAt(to).number)
    } else if (!r.passive && !r.print && r.value !== "null" && !branches(doc, from, to)) {
      const a = doc.lineAt(from).number, b = doc.lineAt(to).number
      for (let n = a; n <= b; n++) owned.add(n)
    }
  })
  // whether a line inside a statement shows its error (see errorJump), what its last print site
  // printed, or the value of the branch that ran: one that is drawn, so the statements themselves come
  // after what is inside them
  const within = (from, to, r) => [...lines.values()].some(l => l.from >= from && l.from <= to && !l.r.unrun &&
    (r.print ? l.r.print?.site === r.print.site
      : r.status !== "ok" ? l.r.jump?.stop === r.from
      : !l.r.print && l.r.value === r.value && branches(doc, from, to)))
  const draw = own => state.field(results).between(0, doc.length, (from, to, v) => {
    const r = v.spec.result
    if (own === !!r.trace) return
    if (r.trace && r.inline && !r.print && r.status === "ok" && owned.has(doc.lineAt(to).number)) return
    const p = placement(state, from, to, r, traced, within)
    if (!p) return
    const line = doc.lineAt(p.at).from, rank = rankOf(r, printed.has(doc.lineAt(p.at).number)), had = lines.get(line)
    if (had && (had.rank < rank || (had.rank === rank && had.from <= from))) return
    const status = (r.trace ? "trace" + (r.status === "error" ? ` live-error${r.origin ? "" : " live-passed"}` : r.status === "pass" ? " live-pass" : "") : r.status) +
      (r.print ? " live-print" : "") + (r.unrun ? " live-unrun" : "")
    const stack = r.stack?.length && !v.spec.stale && !stopped && !focused
    const errVal = r.errVal && r.id && !v.spec.stale && !stopped && !focused
    // an error inside a function or block: it stops at it (or picks its frame when stopped there),
    // or focuses on the run that threw it when it was caught
    const jump = r.jump && !v.spec.stale && !focused && (r.jump.stop ? !stopped || stopped.from === r.jump.stop : !stopped) ? r.jump : null
    // an error of several lines (a deadlock: a line for each task) shows its first line here, all
    // of them when hovered
    const almost = isAlmost(r)
    const text = almost ? `${r.value}: ${r.cause}` : (r.status === "error" || r.status === "paused") && !r.print && (r.value ?? "").includes("\n") ? r.value.split("\n")[0] + " \u2026" : r.value
    const value = r.values && p.kind === "end" ? fitValues(r.values, roomAfter(state.field(room), doc.lineAt(p.at))) : text ?? ""
    // several values: the ones after the first are dimmed (the `→  ` or `↳  ` before it is 3 wide)
    const multi = r.values?.length > 1 && !r.print && (p.kind === "end" || p.kind === "below") &&
      value.startsWith(r.values[0] + ", ")
    // what a function returns (a return, or the value of its last statement): its own sign
    const ret = r.ret && r.status === "ok" && !r.print && p.kind === "end"
    const cls = `live-${p.kind} live-${status}${v.spec.stale ? " live-stale" : ""}${stack || jump || errVal ? " live-stack" : ""}${multi ? " live-multi" : ""}${ret ? " live-return" : ""}${almost ? " live-almost" : ""}`
    const attributes = { "data-value": value }
    if (multi) attributes.style = `--first: ${3 + [...r.values[0]].length}ch`
    if (p.kind === "after") attributes.style = `--indent: ${r.col ?? 0}`
    if (stack) { attributes["data-stmt"] = String(r.from); attributes.title = "click to see what led to this error" }
    else if (errVal && !jump) { attributes["data-error-id"] = String(r.id); attributes.title = almost ? "click to see where this undefined came from" : "click to inspect this error's stack" }
    if (r.trace && r.status === "error") {
      const what = r.origin ? "thrown here" : "the call here threw it"
      attributes.title = !jump ? what : jump.stop ? `${what}: click to see what led to it` : `${what}, and caught: click to focus on this run, to run it again`
      if (jump?.stop) { attributes["data-stmt"] = String(jump.stop); attributes["data-frame"] = String(jump.frame) }
      if (jump?.focus) attributes["data-focus"] = JSON.stringify(jump.focus)
    }
    lines.set(line, { rank, from, r, deco: Decoration.line({ class: cls, attributes, statement: { from, to, value: v } }).range(line) })
  })
  draw(false)
  draw(true)
  return Decoration.set([...lines.values()].map(l => l.deco), true)
})

// the innermost statement (from, to and its value mark) that contains pos, if any
function statementAt(state, pos) {
  let found = null
  state.field(results).between(pos, pos, (from, to, value) => {
    if (value.spec.result.after) return
    if (from <= pos && pos <= to && (!found || from > found.from || (from === found.from && to < found.to))) found = { from, to, value }
  })
  return found
}

// the statement whose value is drawn on line (see valueLines), as statementAt gives it, or null
function statementDrawn(state, line) {
  for (const set of state.facet(EditorView.decorations)) {
    if (typeof set === "function") continue
    let found = null
    set.between(line.from, line.from, (from, to, d) => { if (from === line.from && d.spec.statement) found = d.spec.statement })
    if (found) return found.value.spec.result.after ? null : found
  }
  return null
}

// the innermost statement around line: starting before it and ending at or after it
function statementAround(state, line) {
  let found = null
  state.field(results).between(line.from, line.to, (from, to, value) => {
    if (value.spec.result.after) return
    if (from < line.from && to >= line.to && (!found || from > found.from || (from === found.from && to < found.to))) found = { from, to, value }
  })
  return found
}

// whether line is in a function or block that starts at or after `from` (and before line)
function inBody(state, from, line) {
  const at = line.from + /^\s*/.exec(line.text)[0].length
  let found = false
  state.field(scopes).between(from, line.from, (start, to, d) => {
    if (!found && d.spec.name === undefined && start >= from && start < line.from && encloses(state.doc, start, at)) found = true
  })
  return found
}

// ---- runs: which run of a function or block shows its values ----
// The server keeps the first three and the last three runs of every body (a function, block,
// guard or ( ) scope). The header picks one for all of them, the numbers after a multiline body's
// first line pick one for that body.
let runChoice = "last"
const bodyChoices = new Map() // body key -> choice, overriding runChoice; a choice is a name or {n}
const CHOICES = [["first", "first"], ["second", "second"], ["third", "third"], ["thirdLast", "third last"],
  ["secondLast", "second last"], ["last", "last"]]
const runNumber = (choice, count) => Math.min(count, Math.max(1, typeof choice === "object" ? choice.n :
  { first: 1, second: 2, third: 3, thirdLast: count - 2, secondLast: count - 1, last: count }[choice]))
const bodyKey = (doc, b) => `${doc.line(b.line).text.trim()}@${b.col}`
const bodyChoice = (doc, b) => bodyChoices.get(bodyKey(doc, b)) ?? runChoice

// the runs a body has, as [choice, run number], without repeating a number
function runOptions(count) {
  const seen = new Set(), res = []
  for (const [choice] of CHOICES) {
    const n = runNumber(choice, count)
    if (count < 1 || seen.has(n)) continue
    seen.add(n)
    res.push([choice, n])
  }
  return res
}

// threw are the numbers of the kept runs that threw an error: their numbers are red, and the first
// MORE_THREW of them that are not among the first and last three show between those
const MORE_THREW = 3
// args are the parameters of the run that shows, [{name, value}], drawn after the numbers as far as
// there is room (see fitArgs)
// stopped at an error, span is the runs that can be picked: null for a body on the stack (its frame
// picks the run), else the numbers of its kept runs that are part of the error (see spanRuns);
// fixed: the run cannot be picked here (the frame, or the focus, picks it). focus is what focusing
// on the run that shows needs, {path, body} (see enterFocus), on marks the focused body. elsewhere
// is for a body that did not run in the run that shows: the runs around it that it ran in (see
// ranIn), [{label, title, picks: [[body key, n]]}], shown when hovering `not run`
class RunsWidget extends WidgetType {
  constructor(key, count, selected, args, span, fixed, focus, threw, elsewhere) {
    super(); this.key = key; this.count = count; this.selected = selected; this.args = args; this.stopped = !!stopped; this.span = span ?? null
    this.fixed = !!fixed; this.focus = focus ?? null; this.on = !!(focus && focused && focused.body === focus.body)
    this.threw = threw ?? []
    this.elsewhere = elsewhere ?? []
  }
  eq(o) {
    return o.key === this.key && o.count === this.count && o.selected === this.selected && o.stopped === this.stopped &&
      String(o.span) === String(this.span) && o.fixed === this.fixed && o.on === this.on &&
      JSON.stringify(o.focus) === JSON.stringify(this.focus) && String(o.threw) === String(this.threw) &&
      JSON.stringify(o.elsewhere) === JSON.stringify(this.elsewhere) &&
      o.args.length === this.args.length && o.args.every((a, i) => a.name === this.args[i].name && a.value === this.args[i].value)
  }
  toDOM() {
    const wrap = el("span", "runs")
    wrap.title = this.count ? `ran ${this.count} time${this.count === 1 ? "" : "s"}; showing run ${this.selected}` : "did not run"
    wrap.append(el("span", "runs-count", this.count ? `${this.count}×` : "not run"))
    if (!this.count && this.elsewhere.length) {
      const leave = this.elsewhere[0].leave
      wrap.title = "did not run in the run that shows; the numbers pick a run around it that it ran in" +
        (leave ? ", outside the focus: picking one leaves focus" : "")
      const more = el("span", "runs-elsewhere" + (leave ? " leave" : ""), leave ? "ran outside focus " : "ran in ")
      for (const e of this.elsewhere) {
        const b = el("button", "", leave ? `${e.label} \u2197` : e.label)
        b.title = e.title
        b.onmousedown = ev => { ev.preventDefault(); ev.stopPropagation() }
        b.onclick = () => {
          for (const [key, n] of e.picks) bodyChoices.set(key, { n })
          if (e.leave) exitFocus()
          else showRuns()
        }
        more.append(b)
      }
      wrap.append(more)
      return wrap
    }
    // stopped at an error the frame picks the run of a body on the stack (in the gutter): no buttons;
    // the other bodies pick from their runs that are part of the error
    this.withFocus(wrap)
    if (this.count > 1 && (this.fixed || (this.span && this.span.length < 2))) {
      wrap.title += this.on ? " (the run focused on, as it runs now)" : this.span ? " (the only run of it kept that led to the error)"
        : focused ? " (the run the focused run is in)" : " (the run of the picked frame)"
      wrap.append(el("span", "runs-count", `run ${this.selected}`))
      return this.withArgs(wrap)
    }
    if (this.span && this.count > 1) {
      wrap.title += " (the runs of it kept that led to the error)"
      let prev = 0
      for (const n of this.span) {
        if (n > prev + 1) wrap.append(el("span", "runs-gap", "…"))
        prev = n
        const b = this.runButton(n, `show run ${n}`)
        b.onclick = () => { stopped.choices.set(this.key, n); showRuns() }
        wrap.append(b)
      }
      return this.withArgs(wrap)
    }
    if (this.count < 2) return this.withArgs(wrap)
    let prev = 0
    const options = runOptions(this.count)
    // a run picked by number (from the print log) shows between the others, as do the first runs
    // that threw an error (MORE_THREW of them)
    const more = this.threw.filter(n => !options.some(o => o[1] === n)).slice(0, MORE_THREW)
    if (this.selected && !options.some(o => o[1] === this.selected) && !more.includes(this.selected)) more.push(this.selected)
    for (const n of more) options.push([{ n }, n])
    options.sort((a, b) => a[1] - b[1])
    for (const [choice, n] of options) {
      if (n > prev + 1) wrap.append(el("span", "runs-gap", "…"))
      prev = n
      const b = this.runButton(n, typeof choice === "object" ? `show run ${n}` : `show the ${CHOICES.find(c => c[0] === choice)[1]} run`)
      b.onclick = () => { bodyChoices.set(this.key, choice); showRuns() }
      wrap.append(b)
    }
    return this.withArgs(wrap)
  }
  // the button that picks run n; red when that run threw an error
  runButton(n, title) {
    const threw = this.threw.includes(n)
    const b = el("button", (n === this.selected ? "on" : "") + (threw ? " threw" : ""), String(n))
    b.title = title + (threw ? " (it threw an error)" : "")
    b.onmousedown = e => { e.preventDefault(); e.stopPropagation() }
    return b
  }
  // ◎ focuses on the run that shows: it replays up to it, and runs it again as it is edited
  withFocus(wrap) {
    if (!this.focus || !this.count) return
    const b = el("button", "runs-focus" + (this.on ? " on" : ""), "\u25ce")
    b.title = this.on ? "Focused on this run \u00b7 Esc to run all"
      : `Focus on run ${this.selected}: run it again as you edit it, with the same arguments, same environment`
    b.onmousedown = e => { e.preventDefault(); e.stopPropagation() }
    b.onclick = () => { if (!this.on) enterFocus(this.focus.path, this.focus.body) }
    wrap.append(b)
  }
  withArgs(wrap) {
    if (!this.args.length) return wrap
    const args = el("span", "runs-args")
    args.argList = this.args
    args.title = this.args.map(a => `${a.name} = ${a.value}`).join("\n")
    wrap.append(args)
    return wrap
  }
  ignoreEvent() { return true }
}

// `name = value, ...` in at most room characters: an argument shows when all of its value fits, or
// at least 3 characters of it and an ellipsis (then nothing after it). As [[name, value]]
function argsText(args, room) {
  const parts = []
  let used = 0
  for (const a of args) {
    const sep = parts.length ? 2 : 0, head = a.name.length + 3
    if (used + sep + head + a.value.length <= room) {
      parts.push([a.name, a.value])
      used += sep + head + a.value.length
      continue
    }
    const fits = room - used - sep - head - 1
    if (fits >= 3) parts.push([a.name, a.value.slice(0, fits) + "\u2026"])
    break
  }
  return parts
}

// fill in the parameters after the run pickers, in the room left before the right edge of the
// editor (and the value drawn after the line, if any)
let argCharWidth = null
const fitArgs = ViewPlugin.fromClass(class {
  constructor(view) { this.view = view; this.schedule() }
  update(u) { if (u.docChanged || u.viewportChanged || u.geometryChanged || u.transactions.some(t => t.effects.length)) this.schedule() }
  schedule() {
    this.view.requestMeasure({
      key: this,
      read: view => {
        const spans = [...view.contentDOM.querySelectorAll(".runs-args")]
        if (!spans.length) return []
        if (argCharWidth === null) {
          const c = document.createElement("canvas").getContext("2d")
          c.font = getComputedStyle(spans[0]).font
          argCharWidth = c.measureText("0000000000").width / 10 || 7
        }
        const box = view.scrollDOM.getBoundingClientRect(), right = box.left + view.scrollDOM.clientWidth - view.defaultCharacterWidth
        return spans.map(span => {
          let end = right
          const line = span.closest(".cm-line")
          if (line?.classList.contains("live-end")) {
            const em = parseFloat(getComputedStyle(line).fontSize) || 13
            end -= 2.5 * em + ((line.dataset.value ?? "").length + 3) * view.defaultCharacterWidth
          }
          return { span, room: Math.floor((end - span.getBoundingClientRect().left) / argCharWidth) }
        })
      },
      write: fits => {
        for (const { span, room } of fits) {
          const parts = argsText(span.argList, room), key = JSON.stringify(parts)
          if (span.dataset.shown === key) continue
          span.dataset.shown = key
          span.replaceChildren()
          parts.forEach(([name, value], i) => {
            if (i) span.append(", ")
            span.append(el("span", "arg-name", `${name} = `), value)
          })
        }
      },
    })
  }
})

const setRunWidgets = StateEffect.define()
const runWidgets = StateField.define({
  create: () => Decoration.none,
  update(widgets, tr) {
    widgets = widgets.map(tr.changes)
    if (tr.docChanged) {
      const doc = tr.state.doc
      widgets = widgets.update({ filter: from => !commentedAt(doc, doc.lineAt(from).from) })
    }
    for (const e of tr.effects) if (e.is(setRunWidgets)) widgets = e.value
    return widgets
  },
  provide: f => EditorView.decorations.from(f),
})

// the run of body b that is picked from its runs (tally), or null; stopped at an error, the run of
// the frame for a body on the stack (see stopPicks), else the last of its runs in the span of the
// picked frame, or the one picked from those, and none if it has no run in the span
// Focused, the bodies on the path to the focused run show the run on it, the focused body its re-run;
// inside that run (inFocus) and the functions it called (rerun) pick their runs as usual
function pickedRun(doc, b, tally, inFocus) {
  if (!tally || !tally.count) return null
  if (focused && !inFocus && !tally.rerun) {
    const n = focused.picks.get(b.id)
    return n === undefined ? null : tally.runs.find(r => r.n === n) ?? null
  }
  if (stopped) {
    const n = stopped.picks.get(b.id)
    if (n !== undefined) return tally.runs.find(r => r.n === n) ?? null
    const runs = spanRuns(tally)
    const chosen = stopped.choices.get(bodyKey(doc, b))
    return runs.find(r => r.n === chosen) ?? runs[runs.length - 1] ?? null
  }
  const n = runNumber(bodyChoice(doc, b), tally.count)
  // a run picked by number (`ran in`, the print log) that is not kept any more: as the header picks
  return tally.runs.find(r => r.n === n) ?? tally.runs.find(r => r.n === runNumber(runChoice, tally.count)) ?? null
}

// visit(body, tally, run, path, inFocus, ups) every body that shows: those not inside another one, and
// in the picked run of each, the bodies inside it, with their runs during that run (a block inside a
// function shows what it did in the picked call of the function); path [[body, n]] to the run that
// shows, inFocus if it is inside the focused run (or a run of a function it called), ups the bodies
// around it [{b, tally, free}], outermost first, free if another run of it can be picked in focus.
// Focused, a body that did not run shows when the body around it shows (`not run`), not at the top
function eachShown(doc, traced, visit) {
  if (!traced) return
  const inside = new Map() // parent id -> bodies
  for (const b of traced.bodies) {
    if (!inside.has(b.parent)) inside.set(b.parent, [])
    inside.get(b.parent).push(b)
  }
  const walk = (parent, tallies, path, inFocus, ups) => {
    for (const b of inside.get(parent) ?? []) {
      if (b.line < 1 || b.line > doc.lines) continue
      const tally = tallies.find(t => t.body === b.id) ?? null
      const run = pickedRun(doc, b, tally, inFocus)
      if (stopped && !run && !stopped.picks.has(b.id)) continue
      if (focused && !run && !inFocus && !focused.picks.has(b.id) && !ups.length) continue
      const here = run ? [...path, [b.id, run.n]] : path
      visit(b, tally, run, here, inFocus, ups)
      // inside the focused run, and inside the runs of the functions it called (rerun), the bodies
      // pick their runs as usual
      if (run) walk(b.id, run.children, here, inFocus || focused?.body === b.id || !!(focused && tally?.rerun),
        [...ups, { b, tally, free: !focused || inFocus || !!tally?.rerun }])
    }
  }
  walk(0, traced.runs, [], false, [])
}

// what clicking an error inside a run (of body b, at path [[body, n]]) does: when the run is on the
// stack of a statement that failed, at the line of the error, it stops at that error with the frame
// of this run picked {stop, frame}; else (it was caught) it focuses on the run of the function
// it is in {focus: {path, body}}, so it runs again and shows how it threw
function errorJump(res, b, path, v) {
  const key = JSON.stringify(path)
  for (const r of res.results) {
    const f = r.stack?.find(f => f.inFile && f.body === b.id && f.line >= v.line && f.line <= v.end && JSON.stringify(f.path) === key)
    if (f) return { stop: r.from, frame: f.n }
  }
  const bodies = res.traced?.bodies ?? []
  let i = path.length - 1
  while (i > 0 && !bodies.find(x => x.id === path[i][0])?.fn) i--
  return { focus: { path: path.slice(0, i + 1), body: path[i][0] } }
}

// where the statements that ran end; what shows below it is kept until those statements run
const ranTo = (doc, res) => res.results.reduce((end, r) => r.line >= 1 && r.line <= doc.lines ? doc.line(r.line).to : end, -1)

// fresh values for the statements that ran (and the values inside them, from the picked runs);
// older (stale) values below them are kept until those statements run again
function valuesFor(state, res) {
  const doc = state.doc
  const ranges = []
  const end = ranTo(doc, res)
  for (const r of res.results) {
    if (r.status === "skipped") continue
    if (r.from < 1 || r.line < r.from || r.line > doc.lines) continue
    const from = doc.line(r.from).from, to = doc.line(r.line).to
    // an error of what is being typed waits (see holdErrors): what showed stays
    if (r.held) state.field(results).between(from, to, (f, t, v) => { ranges.push(v.range(f, t)) })
    else if (to > from) ranges.push(valueMark(r, false).range(from, to))
  }
  const printing = new Set() // print sites that show what they printed
  for (const r of res.results) if (r.print) printing.add(r.print.site)
  eachShown(doc, res.traced, (b, tally, run, path, inFocus) => {
    if (!run) return
    const label = tally.count > 1 ? `run ${run.n} of ${tally.count}` : ""
    for (const v of run.values) {
      if (v.hidden || v.line < 1 || v.end < v.line || v.end > doc.lines) continue
      const line = doc.line(v.line), from = line.from + Math.min(v.col, line.length), to = doc.line(v.end).to
      if (v.error) {
        const jump = inFocus || tally.rerun ? null : errorJump(res, b, path, v)
        if (to > from) ranges.push(valueMark({ status: "error", value: v.value, id: v.id, open: false, trace: true, label, origin: v.origin, jump }, false).range(from, to))
        continue
      }
      if (v.print) printing.add(v.print.site)
      // what a function returns, on the empty line below it: the mark is over the line break before
      // that line (an empty line has no text to mark)
      if (v.after) {
        if (v.line < 2 || doc.line(v.line).text.trim() !== "") continue
        ranges.push(valueMark({ status: "ok", value: v.value, id: v.id, open: v.open, trace: true, label, values: v.values ?? null, ret: true, after: true,
          col: v.col }, false).range(doc.line(v.line - 1).to, line.from))
        continue
      }
      if (to > from) ranges.push(valueMark({ status: v.assert ? "pass" : "ok", value: v.value, id: v.id, open: v.open, errVal: !!v.errVal, cause: v.cause ?? null, trace: true, inline: !!b.inline, label, print: v.print ?? null, passive: v.passive,
        values: v.values ?? null, ret: !!v.ret }, false).range(from, to))
    }
  })
  // a print that ran, but not in the run that shows (inside an `if`, say): it says how often it
  // printed, and opens the print log at its first line
  for (const p of stopped || focused ? [] : res.traced?.prints ?? []) {
    if (printing.has(p.site) || p.line < 1 || p.end < p.line || p.end > doc.lines) continue
    const line = doc.line(p.line), from = line.from + Math.min(p.col, line.length), to = doc.line(p.end).to
    const value = `printed ${p.count}\u00d7, not in this run`
    const print = { site: p.site, seq: p.first, current: false }
    if (to > from) ranges.push(valueMark({ status: "ok", value, trace: true, unrun: true, label: `printed ${p.count}\u00d7`, print }, false).range(from, to))
  }
  // (out of date while the run goes on, see BUDGET)
  if (!stopped && !focused && !stopsBelow(res)) state.field(results).between(end + 1, doc.length, (from, to, v) => {
    if (from > end) ranges.push(res.more && !v.spec.stale ? valueMark(v.spec.result, true).range(from, to) : v.range(from, to))
  })
  return Decoration.set(ranges, true)
}

// where body b ran, when it did not run in the run that shows: the kept runs of the nearest body
// around it (ups, see eachShown) that b ran in, during one of them, as [[body, n]] from that body
// down to the one b is in (a run of b's parent, or a run of its grandparent and a run of the
// parent in that, …), at most RAN_IN of them, and free: whether those can be picked in focus (else
// picking them leaves focus). The server keeps the first three runs a body ran in (see ran_in
// in src/trace.rs), besides the first three and the last three
const RAN_IN = 5
function ranIn(b, ups) {
  for (let i = ups.length - 1; i >= 0; i--) {
    const below = ups.slice(i + 1).map(u => u.b.id), found = []
    // the first path down from run r of the outer body, through the bodies below, to a run b is in
    const search = (tallies, k, path) => {
      if (k === below.length) return tallies.find(t => t.body === b.id)?.count ? path : null
      for (const r of [...tallies.find(t => t.body === below[k])?.runs ?? []].sort((x, y) => x.n - y.n)) {
        const p = search(r.children, k + 1, [...path, [below[k], r.n]])
        if (p) return p
      }
      return null
    }
    for (const r of [...ups[i].tally?.runs ?? []].sort((x, y) => x.n - y.n)) {
      const p = search(r.children, 0, [[ups[i].b.id, r.n]])
      if (p) found.push(p)
      if (found.length >= RAN_IN) break
    }
    if (found.length) return { paths: found, free: ups[i].free }
  }
  return { paths: [], free: true }
}

// the run pickers, after the first line of each multiline body
function runWidgetsFor(state, res) {
  const doc = state.doc, ranges = []
  const bodies = new Map((res.traced?.bodies ?? []).map(x => [x.id, x]))
  const describe = x => `the ${x.cls ? "class" : x.fn ? "function" : "block"} on line ${x.line}`
  eachShown(doc, res.traced, (b, tally, run, path, inFocus, ups) => {
    if (b.inline) return
    // not run in the run that shows: the runs around it it did run in, to pick from; focused, those
    // outside the focus leave it (they are runs as they were before focusing)
    const found = tally?.count || stopped ? { paths: [] } : ranIn(b, ups)
    const leave = !!focused && !found.free
    const elsewhere = found.paths.map(p => ({
      label: p.map(([, n]) => n).join("\u203a"), leave,
      title: (leave ? "leave focus and show " : "show ") + p.map(([id, n]) => `run ${n} of ${describe(bodies.get(id))}`).join(", in it ") +
        ", where this ran" + (leave ? " (as it ran before focusing)" : ""),
      picks: p.map(([id, n]) => [bodyKey(doc, bodies.get(id)), n]),
    }))
    const args = run ? run.values.filter(v => v.param).sort((x, y) => x.line - y.line || x.col - y.col).map(v => ({ name: v.name, value: v.value })) : []
    const span = stopped && !stopped.picks.has(b.id) ? spanRuns(tally).map(r => r.n) : null
    const fixed = (stopped && stopped.picks.has(b.id)) || (focused && !inFocus && !tally?.rerun)
    const focus = run && !inFocus && !tally?.rerun ? { path, body: b.id } : null
    const threw = tally ? tally.runs.filter(r => r.threw).map(r => r.n) : []
    const widget = new RunsWidget(bodyKey(doc, b), tally ? tally.count : 0, run ? run.n : 0, args, span, fixed, focus, threw, elsewhere)
    ranges.push(Decoration.widget({ widget, side: 1 }).range(doc.line(b.line).to))
  })
  const end = ranTo(doc, res)
  if (!stopped && !focused && !stopsBelow(res)) state.field(runWidgets).between(end + 1, doc.length, (from, to, v) => { if (from > end) ranges.push(v.range(from)) })
  return Decoration.set(ranges, true)
}

// the last answer of the server, and the document it was for
let shown = null
function showRuns() {
  if (!shown || shown.doc !== view.state.doc) return // edited since: the next run shows the pick
  view.dispatch({ effects: [setResults.of(valuesFor(view.state, shown.res)), setRunWidgets.of(runWidgetsFor(view.state, shown.res)),
    setScopes.of(scopesFor(view.state, shown.res)), ...stopEffects(view.state)] })
  showStopBar()
}
// which run every function and block shows (the palette picks it; the numbers after one pick its own)
function chooseRuns(choice) { runChoice = choice; bodyChoices.clear(); showRuns() }

// what the overlays show, marked in the code (the overlays plugin sets them)
const setRefs = StateEffect.define()
const refs = StateField.define({
  create: () => Decoration.none,
  update(d, tr) {
    d = d.map(tr.changes)
    for (const e of tr.effects) if (e.is(setRefs)) d = e.value
    return d
  },
  provide: f => EditorView.decorations.from(f),
})

// show the run a line of the print log was printed in: pick that run of the body the print is in,
// and of every body around it; then bring the print into view and flash it
const setFlash = StateEffect.define()
const flashed = StateField.define({
  create: () => Decoration.none,
  update(d, tr) {
    d = d.map(tr.changes)
    for (const e of tr.effects) if (e.is(setFlash)) d = e.value
    return d
  },
  provide: f => EditorView.decorations.from(f),
})
let flashTimer = null
function showPrintRun(l) {
  if (!shown || shown.doc !== view.state.doc) return
  const doc = view.state.doc, bodies = new Map(shown.res.traced.bodies.map(b => [b.id, b]))
  for (const [id, n] of l.path) {
    const b = bodies.get(id)
    if (b && b.line >= 1 && b.line <= doc.lines) bodyChoices.set(bodyKey(doc, b), { n })
  }
  showRuns()
  const site = (shown.res.traced.prints ?? []).find(p => p.site === l.site)
  if (!site || site.line < 1 || site.line > doc.lines) return
  const line = doc.line(site.line), effects = [setFlash.of(Decoration.set([Decoration.line({ class: "live-flash" }).range(line.from)]))]
  const c = view.coordsAtPos(line.from), box = view.scrollDOM.getBoundingClientRect()
  if (!c || c.top < box.top || c.bottom > box.bottom) effects.push(EditorView.scrollIntoView(line.from, { y: "center" }))
  view.dispatch({ effects })
  clearTimeout(flashTimer)
  flashTimer = setTimeout(() => view.dispatch({ effects: setFlash.of(Decoration.none) }), 1500)
}

// ---- stopped at an error ----
// Clicking the value of a statement that failed stops there: the statements below it are undone
// (the server puts back what they changed, and pauses the tasks of all statements), and the editor
// shows what led to the error: the frames of its stack are numbered in the gutter, from the outermost
// in the script (1) to where it threw (the highest), and the call each frame was at is marked. Every
// function and block on the stack shows the run that was going on in the picked frame (the one where
// it threw, until another is picked), the bodies those runs are in show the runs around them, and
// nothing else shows: no other bodies, no statements below. Hovering a name in a frame shows the
// value it had when it threw. Escape or the bar's close button goes back to running all; editing
// focuses on a call on the stack as when paused (see focusPausedEdit), or runs all when it has none.
// stopped: {from, line, value, status, stack, frame, picks, span, choices}, stack as the server sends it (see
// stackFor in server.tl), frame the number of the picked frame, picks body id -> run number
// Besides the runs of the stack, every body shows its last run that is part of the error: that
// started inside the run of the outermost frame, and before the picked frame called the next one
// (the loops in a function that threw, a function they called earlier); span {from, until} are run
// numbers (seq, as they started), choices body key -> run number picked from those (see RunsWidget)
let stopped = null

function stopSpan(stack, k) {
  const frames = stack.filter(f => f.inFile && f.n <= k && f.seq != null)
  const from = Math.min(...frames.map(f => f.seq))
  const top = stack.find(f => f.inFile && f.n === k)
  return { from: Number.isFinite(from) ? from : Infinity, until: top?.until ?? Infinity }
}
// the kept runs of a body (tally) in the span, in order
const spanRuns = tally => !tally ? [] :
  tally.runs.filter(r => r.seq != null && r.seq >= stopped.span.from && r.seq < stopped.span.until).sort((a, b) => a.n - b.n)
function stopAt(base, k) {
  return { ...base, frame: k, picks: stopPicks(base.stack, k), span: stopSpan(base.stack, k), choices: new Map() }
}

// the runs to show for picked frame k: those of the frames from the outermost up to it, and the runs
// around them (path); the frames further in are calls made inside frame k, they do not show
function stopPicks(stack, k) {
  const picks = new Map()
  const frames = stack.filter(f => f.inFile && f.n <= k).sort((a, b) => a.n - b.n)
  for (const f of frames) for (const [body, n] of f.path) picks.set(body, n)
  return picks
}
const topFrame = stack => Math.max(0, ...stack.filter(f => f.inFile).map(f => f.n))

// stop at the error of statement result r, at frame k (where it threw when not given)
function enterStop(r, k) {
  if (!r?.stack?.length) return
  clearTimeout(editTimer)
  // a deadlock: the state after it is not what it was (the task that got the error let go of its
  // locks, the others went on), so its statement runs again up to where it happens, and stops
  // there as at a breakpoint, all its tasks paused
  if (r.deadlock) {
    if (focused) focused = null
    stepping = true
    view.plugin(overlays)?.cancelHover()
    run("break", r.from, null, false, null, null, true)
    return
  }
  k = k ?? topFrame(r.stack)
  stopped = stopAt({ from: r.from, line: r.line, value: r.value, status: r.status, stack: r.stack }, k)
  view.plugin(overlays)?.cancelHover()
  showRuns()
  run("error", r.from)
}

function exitStop(rerun) {
  if (!stopped) return
  if (stopped.caughtValue && session) { session.exitValueError(); return }
  const wasCaught = !!stopped.caughtValue
  stopped = null
  showRuns()
  if (wasCaught) showStopBar()
  else if (rerun) run("all")
}

function applyValueError(res, isOwner = true) {
  let { stack, from, line, traced, tasks } = res
  if (session) {
    const off = session.offset(sessionIndex), lines = view.state.doc.lines
    const inBlock = l => l >= off + 1 && l <= off + lines
    const mapStack = s => s?.map(f => {
      if (!f.inFile) return { ...f, inBlock: false }
      if (inBlock(f.line)) return { ...f, line: f.line - off, inBlock: true }
      return { ...f, line: session.localLine(f.line), inBlock: false }
    })
    stack = mapStack(stack)
    from = Math.max(1, Math.min(lines, from - off))
    line = Math.max(1, Math.min(lines, line - off))
    if (traced) traced = shiftRunResult({ results: [], traced }, off, lines).traced
    if (tasks) tasks = tasks.map(t => ({ ...t, stack: mapStack(t.stack) }))
  }
  if (traced && shown) shown = { doc: shown.doc, res: { ...shown.res, traced } }
  if (focused) focused = null
  const taskIndex = tasks ? Math.max(0, tasks.findIndex(t => t.threw && t.stack?.some(f => f.inFile))) : -1
  const initialStack = (taskIndex >= 0 ? tasks[taskIndex].stack : null) ?? stack
  const k = topFrame(initialStack)
  stopped = stopAt({ from, line, value: res.value, status: "error", stack: initialStack, caughtValue: true, undef: !!res.undef, showBar: isOwner, tasks, taskIndex }, k)
  showRuns()
  showStopBar()
  if (!session) {
    const f = initialStack.find(x => x.inFile && x.inBlock !== false && x.n === k), doc = view.state.doc
    if (f && f.line >= 1 && f.line <= doc.lines) {
      const l = doc.line(f.line), c = view.coordsAtPos(l.from), box = view.scrollDOM.getBoundingClientRect()
      if (!c || c.top < box.top || c.bottom > box.bottom) view.dispatch({ effects: EditorView.scrollIntoView(l.from, { y: "center" }) })
    }
  }
}

// inspect the stack of an Error / DeadlockError value (caught, or from task.result)
async function enterValueError(id) {
  if (!shown || !id) return
  clearTimeout(editTimer)
  view.plugin(overlays)?.cancelHover()
  const source = session ? session.fullSource() : view.state.doc.toString()
  const res = await post("/error", { id, source }).catch(e => ({ error: String(e) }))
  if (res.error || !res.stack?.length) {
    setStatus(res.error ?? "this error has no stack in the script", { kind: "bad" })
    return
  }
  if (session) session.showValueError(sessionIndex, res)
  else applyValueError(res, true)
}

function syncDeadlockTask(idx) {
  if (!stopped?.tasks?.[idx]?.stack?.length) return
  const s = stopped.tasks[idx].stack
  const k = topFrame(s)
  stopped = stopAt({ ...stopped, stack: s, taskIndex: idx }, k)
  showRuns()
  showStopBar()
  if (!session) {
    const f = s.find(x => x.inFile && x.inBlock !== false && x.n === k), doc = view.state.doc
    if (f && f.line >= 1 && f.line <= doc.lines) {
      const l = doc.line(f.line), c = view.coordsAtPos(l.from), box = view.scrollDOM.getBoundingClientRect()
      if (!c || c.top < box.top || c.bottom > box.bottom) view.dispatch({ effects: EditorView.scrollIntoView(l.from, { y: "center" }) })
    }
  }
}

function pickDeadlockTask(idx) {
  if (session && stopped?.caughtValue) session.pickDeadlockTask(idx)
  else syncDeadlockTask(idx)
}

function syncFrame(n) {
  if (!stopped) return
  stopped = stopAt(stopped, n)
  showRuns()
  const f = stopped.stack.find(f => f.inFile && f.inBlock !== false && f.n === n), doc = view.state.doc
  if (!f || f.line < 1 || f.line > doc.lines) return
  const line = doc.line(f.line), c = view.coordsAtPos(line.from), box = view.scrollDOM.getBoundingClientRect()
  if (!c || c.top < box.top || c.bottom > box.bottom) view.dispatch({ effects: EditorView.scrollIntoView(line.from, { y: "center" }) })
}

function pickFrame(n) {
  if (session && stopped?.caughtValue) session.pickFrame(n)
  else syncFrame(n)
}

// where the call a frame was at is in the text of its line: the server gives where the call starts
// (the name of a function, the `(` of its arguments, the `.` of a method, an operator): the name and
// its arguments, the method and its arguments, or the operator
function callExtent(text, col) {
  const W = /[\w$]/, c = text[col] ?? ""
  const args = b => { if (text[b] === "(" || text[b] === "[") { const e = closing(text, b); return e < 0 ? text.length : e } return b }
  if (c === "(" || c === "[") {
    let a = col
    while (a > 0 && W.test(text[a - 1])) a--
    return [a, args(col)]
  }
  if (c === "." || c === "?") {
    let b = col + 1
    while (b < text.length && W.test(text[b])) b++
    return [col, args(b)]
  }
  if (W.test(c)) {
    let b = col
    while (b < text.length && W.test(text[b])) b++
    return [col, args(b)]
  }
  let b = col
  while (b < text.length && /[^\w\s$()\[\]"':,]/.test(text[b])) b++
  return [col, Math.max(b, col + 1)]
}

class FramesMarker extends GutterMarker {
  constructor(ns, current, top) { super(); this.ns = ns; this.current = current; this.top = top }
  eq(o) { return o.ns.join() === this.ns.join() && o.current === this.current && o.top === this.top }
  toDOM() {
    const wrap = el("span", "frame-marks")
    // many frames on one line (recursion): the first, the picked one, the last
    let ns = this.ns
    if (ns.length > 4) ns = [...new Set([ns[0], this.current, ns[ns.length - 1]].filter(n => ns.includes(n)))].sort((a, b) => a - b)
    let prev = null
    for (const n of ns) {
      if (prev !== null && this.ns.indexOf(n) > this.ns.indexOf(prev) + 1) wrap.append(el("span", "frame-gap", "\u2026"))
      prev = n
      const b = el("button", "frame-mark" + (n === this.current ? " on" : ""), String(n))
      b.title = n === this.top ? (paused ? `frame ${n}: paused here` : `frame ${n}: where it threw`) : `frame ${n} of ${this.top}`
      b.onmousedown = e => { e.preventDefault(); e.stopPropagation() }
      b.onclick = () => pickFrame(n)
      wrap.append(b)
    }
    return wrap
  }
}
const setFrameMarks = StateEffect.define()
const frameMarks = StateField.define({
  create: () => ({ gutter: RangeSet.empty, code: Decoration.none }),
  update(m, tr) {
    if (tr.docChanged) m = { gutter: m.gutter.map(tr.changes), code: m.code.map(tr.changes) }
    for (const e of tr.effects) if (e.is(setFrameMarks)) m = e.value
    return m
  },
  provide: f => EditorView.decorations.from(f, m => m.code),
})
const framesGutter = gutter({ class: "cm-frames-gutter", markers: v => v.state.field(frameMarks).gutter })

// the marks of the frames, for setFrameMarks
function stopEffects(state) {
  if (!stopped) return [setFrameMarks.of({ gutter: RangeSet.empty, code: Decoration.none })]
  const doc = state.doc, byLine = new Map(), code = [], top = topFrame(stopped.stack)
  for (const f of stopped.stack) {
    if (!f.inFile || f.inBlock === false || f.line < 1 || f.line > doc.lines) continue
    if (!byLine.has(f.line)) byLine.set(f.line, [])
    byLine.get(f.line).push(f.n)
    const line = doc.line(f.line), [a, b] = callExtent(line.text, f.col)
    const on = f.n === stopped.frame
    if (on) code.push(Decoration.line({ class: "live-frame-line" }).range(line.from))
    if (b > a) code.push(Decoration.mark({ class: on ? "live-frame-on" : "live-frame" }).range(line.from + a, line.from + Math.min(b, line.length)))
  }
  const gutterMarks = [...byLine].sort((x, y) => x[0] - y[0])
    .map(([l, ns]) => new FramesMarker(ns.sort((a, b) => a - b), stopped.frame, top).range(doc.line(l).from))
  return [setFrameMarks.of({ gutter: RangeSet.of(gutterMarks, true), code: Decoration.set(code, true) })]
}

// the bar above the editor: the error, the frames from the outermost to where it threw (those in
// modules shown, not to pick), and how to go back
function showStopBar() {
  const showStopped = stopped && stopped.showBar !== false
  const quota = !stopped && !focused ? shown?.res.quotaStop : null
  stopBar.hidden = !showStopped && !focused && !quota
  stopBar.classList.toggle("quota", !!quota)
  stopBar.classList.toggle("almost", !!showStopped && !!stopped.undef && !focused)
  stopBar.hidden = stopBar.hidden && !paused
  stopBar.classList.toggle("paused", !!paused && !focused)
  // focused from a pause the bar keeps its height, so the code does not move
  stopBar.style.minHeight = focused?.barHeight ? `${focused.barHeight}px` : ""
  if (focused) return showFocusBar()
  if (paused) return showBreakBar()
  if (quota) return showQuotaBar(quota)
  if (!showStopped) return stopBar.replaceChildren()
  const firstLine = (stopped.value ?? "").split("\n")[0]
  const parts = [el("span", "stop-msg", stopped.undef ? firstLine : `\u2717 ${firstLine}`)]
  parts[0].title = stopped.undef ? "the frames it came through, from the statement to where it was made" : stopped.value?.includes("\n") ? stopped.value : "the code shows the values as they were when it threw; pick a frame to see its call"
  if (stopped.tasks?.length > 1) {
    stopped.tasks.forEach((t, idx) => {
      if (!t.stack?.some(f => f.inFile)) return
      const tb = el("button", "stop-task" + (idx === stopped.taskIndex ? " on" : ""), t.name + (t.threw ? " \u2717" : ""))
      tb.title = t.text
      tb.onmousedown = e => e.preventDefault()
      tb.onclick = () => pickDeadlockTask(idx)
      parts.push(tb)
    })
  }
  frameButtons(parts)
  const f = focusButton()
  if (f) parts.push(f)
  const hint = stopped.caughtValue ? "Esc to close" : "Esc to run all"
  const closeTitle = stopped.caughtValue ? "close stack view (Escape)" : "run all statements again (Escape)"
  fillStopBar(parts, [el("span", "stop-hint", hint), closeButton(closeTitle, () => exitStop(!stopped.caughtValue))])
}
// the frames of the stack, from the outermost, to pick one
function frameButtons(parts) {
  let frames = [...stopped.stack].reverse()
  // paused, the frames outside the script (of map, each, in init.tl) are one …
  if (paused) frames = frames.filter((f, i) => f.inFile || f.gap || frames[i - 1]?.inFile !== false)
    .map(f => f.inFile || f.gap ? f : { gap: "", outside: true })
  frames.forEach((f, i) => {
    if (i) parts.push(el("span", "stop-sep", "\u203a"))
    if (f.outside) return parts.push(el("span", "stop-outside", "\u2026"))
    if (f.gap) return parts.push(el("span", "stop-outside", `\u2026 ${f.gap} frames`))
    if (!f.inFile) return parts.push(el("span", "stop-outside", `${f.function || "\u03bb"} (${f.file}:${f.fline})`))
    const b = el("button", "stop-frame" + (f.n === stopped.frame ? " on" : ""), `${f.n} ${f.function && f.function !== "<main>" ? f.function : f.n === 1 ? "statement" : "\u03bb"}:${f.line}`)
    b.title = f.locals?.length ? f.locals.map(l => `${l.name} = ${l.value}`).join("\n") : `line ${f.line}`
    b.onmousedown = e => e.preventDefault()
    b.onclick = () => pickFrame(f.n)
    parts.push(b)
  })
}
// the button that focuses on the function of the picked frame (or around it)
function focusButton() {
  const f = focusFrame()
  if (!f) return null
  const name = f.function && f.function !== "<main>" ? f.function : "\u03bb"
  const b = el("button", "stop-focus", `\u25ce focus ${name}`)
  b.title = `Run this call of ${name} to its end, and again as you edit it, with the same arguments, same environment`
  b.onmousedown = e => e.preventDefault()
  b.onclick = () => enterFocus(f.path, f.body)
  return b
}

// ---- breakpoints: run to a line, then step ----
// The ▸ in the gutter (it shows on hover) runs the script up to that line: the statements above it
// as always, then on until a run of the function or block the line is in gets there (a line of a
// top-level statement: in front of it). Everything that ran so far shows traced as always, as for
// an error: the frames of the stack in the gutter and the bar, each with the run it is in. From
// there the bar steps: over (to the next line here, or where this run returns to), into (the next
// call that starts, anywhere), out (where this run returns to), continue (to the line again), and
// focuses on the function of the picked frame (see focus). Into and over also stop at the end of a
// function, after its last statement, and at a return: kind "end" or "return", what it returns in
// returns. An edit in a function on the stack focuses on its call (see focusPausedEdit); Escape or ×
// run all again.
// paused: the server's brk while paused {line, col, kind, returns, statement, from, depth, asked,
// atEnd}: where it stopped, in front of a statement (kind "statement", col where it starts), or
// after the last statement of a function or at a return (kind "end" or "return", returns what it
// returns), in the run of a call depth deep; asked the line asked for, whose statement may start
// further down (or the end of the function or block above it).
// The line asked for stays a breakpoint (the field breakpoint, its position as the text is edited)
// when the run ends or stepping stops: Re-run runs to it again, clicking its dot or Escape removes it
let paused = null, stepping = false

const setBreakpoint = StateEffect.define()
const breakpoint = StateField.define({
  create: () => null,
  update(pos, tr) {
    for (const e of tr.effects) if (e.is(setBreakpoint)) return e.value
    return pos === null || !tr.docChanged ? pos : tr.state.doc.lineAt(tr.changes.mapPos(pos, -1)).from
  },
})
const breakpointLine = state => {
  const pos = state.field(breakpoint)
  return pos === null ? null : state.doc.lineAt(pos).number
}
function setBreakpointAt(line) {
  view.dispatch({ effects: setBreakpoint.of(line ? view.state.doc.line(line).from : null) })
  view.dispatch({ effects: breakEffects(view.state) })
}

function runTo(line, fresh) {
  clearTimeout(editTimer)
  if (focused) { focused = null }
  stepping = true
  setBreakpointAt(line)
  if (paused) showStopBar()
  run("break", line, null, fresh)
}
function removeBreakpoint() {
  setBreakpointAt(null)
  if (paused) exitBreak()
  else setStatus("breakpoint removed")
}
function step(how) {
  if (!paused || stepping) return
  clearTimeout(editTimer)
  stepping = true
  showStopBar()
  run("step", paused.asked, how)
}
function exitBreak() {
  if (!paused) return
  paused = null
  stopped = null
  run("all")
}

function showBreakBar() {
  const p = paused
  // at the end of a function, or a return: what it is about to return
  const ret = p.kind === "end" || p.kind === "return"
  const fn = ret ? focusFrame() : null, name = fn?.function && fn.function !== "<main>" ? fn.function : "\u03bb"
  const deadlock = p.kind === "deadlock"
  const msg = p.atEnd ? "paused at the end" : ret ? `\u21b5 ${name} returns ${p.returns}` :
    deadlock ? `deadlock at line ${p.line}: all tasks as they were then` : `paused before line ${p.line}`
  // the buttons first, so they stay where they are as the message changes
  const steps = el("span", "steps")
  steps.append(el("span", "stop-msg", "\u23f8"))
  const button = (label, how, title) => {
    const b = el("button", "step", label)
    b.title = title
    b.disabled = stepping
    b.onmousedown = e => e.preventDefault()
    b.onclick = () => step(how)
    steps.append(b)
  }
  button("\u21b7 over", "over", "to the next line of this run, its end (what it returns), or where it returns to (F10)")
  button("\u2193 into", "in", "to the next call that starts, or the next line, or the end of this run (F11)")
  button("\u2191 out", "out", "on until this run returns (Shift-F11)")
  button("\u25b6 continue", "continue", deadlock ? "on: this task gets the DeadlockError (F8)" : `on to line ${p.asked} again, or the end (F8)`)
  const text = el("span", "stop-msg", msg)
  text.title = ret ? `${p.kind === "end" ? `its last line (${p.line})` : `the return on line ${p.line}`} ran: this call of ${name} returns ${p.returns} when stepping on`
    : deadlock ? "the statement ran again up to where its tasks wait for each other: this task would wait for itself. The tasks are paused as they were then; values another task holds show with a lock. Stepping on throws the DeadlockError in this task"
    : "what ran so far shows as always; step on from here, or focus on a function to run it to its end as you edit it"
  const parts = [steps, text]
  const f = focusButton()
  if (f) parts.push(f)
  if (stopped) frameButtons(parts)
  fillStopBar(parts, [el("span", "stop-hint", "Esc to run all"), closeButton("stop stepping, run all statements again (Escape)", exitBreak)])
}

class BreakMarker extends GutterMarker {
  constructor(kind) { super(); this.kind = kind }
  eq(o) { return o.kind === this.kind }
  toDOM() {
    const m = el("span", "break-mark " + (this.kind === "ret" ? "at ret" : this.kind), this.kind === "at" ? "\u279c" : this.kind === "ret" ? "\u21b5" : this.kind === "asked" ? "\u25cf" : "\u25b8")
    m.title = this.kind === "at" ? "paused here" : this.kind === "ret" ? "paused after this line: the run returns what it gave" : this.kind === "asked" ? "breakpoint: Re-run stops here again; click to remove it (and run all)" : "run to here: stop in front of this line each time it is about to run, and step from there"
    return m
  }
}
const breakHint = new BreakMarker("hint"), breakAsked = new BreakMarker("asked"), breakAt = new BreakMarker("at"), breakRet = new BreakMarker("ret")
const setBreakMarks = StateEffect.define()
const breakMarks = StateField.define({
  create: () => ({ gutter: RangeSet.empty, code: Decoration.none }),
  update(m, tr) {
    if (tr.docChanged) m = { gutter: m.gutter.map(tr.changes), code: m.code.map(tr.changes) }
    for (const e of tr.effects) if (e.is(setBreakMarks)) m = e.value
    return m
  },
  provide: f => EditorView.decorations.from(f, m => m.code),
})
function breakEffects(state) {
  const doc = state.doc, none = { gutter: RangeSet.empty, code: Decoration.none }
  const asked = breakpointLine(state)
  if (!paused && !asked) return [setBreakMarks.of(none)]
  const marks = [], code = [], ok = l => l >= 1 && l <= doc.lines
  const at = !paused || paused.atEnd ? null : paused.line
  if (ok(asked) && asked !== at) marks.push(breakAsked.range(doc.line(asked).from))
  if (at && ok(at)) {
    marks.push((paused.kind === "end" || paused.kind === "return" ? breakRet : breakAt).range(doc.line(at).from))
    code.push(Decoration.line({ class: "live-paused-line" }).range(doc.line(at).from))
  }
  marks.sort((a, b) => a.from - b.from)
  return [setBreakMarks.of({ gutter: RangeSet.of(marks), code: Decoration.set(code) })]
}
const breakGutter = gutter({
  class: "cm-break-gutter",
  markers: v => v.state.field(breakMarks).gutter,
  lineMarker: (v, line, others) => others.length ? null : breakHint,
  initialSpacer: () => breakAt,
  domEventHandlers: {
    mousedown(v, line) {
      const n = v.state.doc.lineAt(line.from).number
      if (n === breakpointLine(v.state)) removeBreakpoint()
      else runTo(n)
      return true
    },
  },
})
onWin("keydown", e => {
  if (!paused || focused || !isActive()) return
  const how = e.key === "F10" ? "over" : e.key === "F11" ? (e.shiftKey ? "out" : "in") : e.key === "F8" ? "continue" : null
  if (!how) return
  e.preventDefault()
  step(how)
})
// the bar's parts: main on the left (wrapping), end on the right
function fillStopBar(main, end = []) {
  stopBar.replaceChildren(el("div", "stop-main"), el("div", "stop-end"))
  stopBar.firstChild.append(...main)
  stopBar.lastChild.append(...end)
}
function closeButton(title, onclick) {
  const close = el("button", "stop-close", "\u00d7")
  close.title = title
  close.onmousedown = e => e.preventDefault()
  close.onclick = onclick
  return close
}
onWin("keydown", e => {
  if (e.key !== "Escape" || !isActive()) return
  if (focused) exitFocus()
  else if (paused) exitBreak()
  else if (stopped) exitStop(true)
  else if (breakpointLine(view.state)) removeBreakpoint()
})

// A statement that ran out of quota or time stops the run: the statements below it do not run (each
// could take as long again). The bar says so, and lets the user add 5 seconds to keep running.
const calls = n => n >= 1e9 && n % 1e8 === 0 ? `${n / 1e9}G` : n >= 1e6 && n % 1e5 === 0 ? `${n / 1e6}M` : n >= 1e3 && n % 100 === 0 ? `${n / 1e3}k` : String(n)
const seconds = t => `${+t.toFixed(3)} s`
function showQuotaBar(q) {
  const below = shown.res.total - shown.res.results.length
  const time = q.what === "time"
  const extra = q.extra ?? 5
  const msg = time ? `\u2717 out of time on line ${q.line}, after running ${seconds(q.time)}` : `\u2717 out of quota on line ${q.line}, after ${calls(q.quota)} calls`
  const parts = [el("span", "stop-msg", msg)]
  const more = el("button", "quota-more", `add ${extra} seconds`)
  more.title = q.resumable
    ? `continue from where it paused, for ${extra} more seconds`
    : `run it again, and the statements below it, with ${extra} more seconds`
  more.onmousedown = e => e.preventDefault()
  more.onclick = () => {
    clearTimeout(editTimer)
    more.disabled = true
    more.textContent = `running for ${extra} more seconds\u2026`
    run("moreQuota")
  }
  parts.push(more)
  fillStopBar(parts, below ? [el("span", "stop-hint", `${below === 1 ? "the statement" : `the ${below} statements`} below it did not run`)] : [])
}

// ---- focus: one run, run again as it is edited ----
// Focusing on a run of a function or block (its ◎, or the focus button when stopped at an error)
// replays the script up to where that run starts, then runs it again, from that state and with the
// arguments it got, every time it is edited, showing the new run in place of the old: the runs it
// is in show the run it is in, the functions it calls show what they did in it, nothing below runs.
// Escape (or the bar's ×) ends it: the script runs from the top again.
// focused: {path, body, picks, pos, name, result, changes}: path [[body, n]] to the run, as traced has
// it; picks body -> n of it; pos where the body starts in the document (it moves with edits); result
// what the last run of it gave {status, value, id, open}; changes the edits since focusing (from the
// text the server focused on), sent with each re-run: every function the call runs uses its code
// as edited, the rest of the script runs again only when focus ends
let focused = null

// the frame to focus on when stopped at an error: the nearest function at or around the picked frame
function focusFrame() {
  if (!stopped) return null
  const bodies = shown?.res.traced?.bodies ?? []
  const frames = stopped.stack.filter(f => f.inFile && f.inBlock !== false && f.body != null && f.n <= stopped.frame).sort((a, b) => b.n - a.n)
  return frames.find(f => bodies.find(b => b.id === f.body)?.fn) ?? frames[0] ?? null
}

// from a stop (paused, or at an error) the runs of the frames on its stack keep showing, up to the
// innermost frame the run at path is (or is in): its callers. The frames that frame called do not,
// the run goes its own way now (a frame's path is its own run, starting at a top-level body)
function focusPicks(path) {
  const picks = new Map()
  const frames = (stopped?.stack ?? []).filter(f => f.inFile && f.path?.length)
  const within = fp => fp.length <= path.length && fp.every(([b, n], i) => path[i][0] === b && path[i][1] === n)
  const k = Math.max(0, ...frames.filter(f => within(f.path)).map(f => f.n))
  for (const f of frames) if (f.n <= k) for (const [id, n] of f.path) picks.set(id, n)
  for (const [id, n] of path) picks.set(id, n)
  return picks
}

function enterFocus(path, body) {
  const b = shown?.res.traced?.bodies.find(x => x.id === body)
  if (!b || !path?.length) return
  const doc = view.state.doc
  clearTimeout(editTimer)
  const picks = focusPicks(path)
  stopped = null
  const header = doc.line(b.line).text.trim()
  focused = { path, body, picks, pos: doc.line(b.line).from + b.col,
    name: header.length > 40 ? header.slice(0, 39) + "\u2026" : header, result: null, changes: ChangeSet.empty(doc.length) }
  view.plugin(overlays)?.cancelHover()
  view.dispatch({ effects: setFocusAt.of(focused.pos) })
  showStopBar()
  run("focus")
}

// where the focused function or block starts, kept in the state so it moves with edits as they
// happen; the gutter marks it and the lines indented below it (while focused is set)
const setFocusAt = StateEffect.define()
const focusAt = StateField.define({
  create: () => null,
  update(at, tr) {
    for (const e of tr.effects) if (e.is(setFocusAt)) return e.value
    return at === null ? null : tr.changes.mapPos(at)
  },
})
class FocusMark extends GutterMarker { get elementClass() { return "live-focus-line" } }
const focusMark = new FocusMark()
let focusMarksMemo = null
function focusMarks(state) {
  const at = state.field(focusAt)
  if (!focused || at === null) return RangeSet.empty
  if (focusMarksMemo?.doc === state.doc && focusMarksMemo.at === at) return focusMarksMemo.marks
  const doc = state.doc, start = doc.lineAt(Math.min(at, doc.length))
  const [, end] = bodyLines(doc, start.number)
  const marks = []
  for (let n = start.number; n <= end; n++) marks.push(focusMark.range(doc.line(n).from))
  focusMarksMemo = { doc, at, marks: RangeSet.of(marks) }
  return focusMarksMemo.marks
}
const focusGutter = gutter({ class: "cm-focus-gutter", markers: v => focusMarks(v.state) })

// Editing while paused, or stopped at an error, focuses on the call of the innermost function on
// the stack the edit is in (its first line and the lines indented below it): the script replays up
// to where that call started, so what it changed is put back, and it runs again as now written with
// the arguments it got, as focus does. The runs of the other frames on the stack keep showing,
// nothing scrolls. An edit outside those functions focuses on the innermost one; with no function
// on the stack (an error in a top-level statement) it runs all again, as always.
function bodyLines(doc, line) {
  const indent = t => /^\s*/.exec(t)[0].length, base = indent(doc.line(line).text)
  let end = line
  for (let n = line + 1; n <= doc.lines; n++) {
    const t = doc.line(n).text
    if (t.trim() === "") continue
    if (indent(t) <= base) break
    end = n
  }
  return [line, end]
}
function pausedEditFrame(u) {
  if (focused || !stopped || shown?.doc !== u.startState.doc) return null
  const doc = u.startState.doc, bodies = shown.res.traced?.bodies ?? []
  const lines = []
  u.changes.iterChangedRanges((fromA, toA) => lines.push(doc.lineAt(fromA).number, doc.lineAt(toA).number))
  const frames = stopped.stack.filter(f => f.inFile && f.body != null && f.path?.length).sort((a, b) => b.n - a.n)
  // an edit outside the functions on the stack (one they call, the top level) focuses on the
  // innermost: it runs again with the code as edited, the rest when focus ends
  let inner = null
  for (const f of frames) {
    const b = bodies.find(x => x.id === f.body)
    if (!b?.fn || b.line < 1 || b.line > doc.lines) continue
    const [from, to] = bodyLines(doc, b.line)
    if (lines.every(l => l >= from && l <= to)) return { frame: f, body: b }
    inner ??= { frame: f, body: b, from, to }
  }
  if (inner && lines.every(l => l < inner.from || l > inner.to)) return { frame: inner.frame, body: inner.body }
  return null
}
function focusPausedEdit({ frame, body: b }, u) {
  const old = u.startState.doc, oldPos = old.line(b.line).from + b.col
  const picks = focusPicks(frame.path)
  const header = old.line(b.line).text.trim()
  focused = { path: frame.path, body: frame.body, picks, pos: u.changes.mapPos(oldPos),
    name: header.length > 40 ? header.slice(0, 39) + "\u2026" : header, result: null,
    barHeight: stopBar.hidden ? 0 : stopBar.offsetHeight, changes: u.changes }
  clearTimeout(editTimer)
  setTimeout(() => {
    view.plugin(overlays)?.cancelHover()
    view.dispatch({ effects: setFocusAt.of(focused.pos) })
    // focus on the call as it ran (the text before the edit), then run it as now written
    run("focus", 1, null, false, { doc: old, pos: oldPos })
    editTimer = setTimeout(() => run("focusEdit"), EDIT_DELAY)
  })
}

function exitFocus() {
  if (!focused) return
  focused = null
  showStopBar()
  run("all")
}

function showFocusBar() {
  const r = focused.result, n = focused.path[focused.path.length - 1][1]
  const parts = [el("span", "focus-name", `\u25ce ${focused.name}`), el("span", "stop-hint-inline", `run ${n}`)]
  if (r) parts.push(el("span", r.status === "ok" ? "focus-value" : "stop-msg", r.status === "ok" ? `\u21b5 ${r.value}` : `\u2717 ${r.value}`))
  else parts.push(el("span", "stop-hint-inline", "replaying\u2026"))
  fillStopBar(parts, [el("span", "stop-hint", "Editing re-runs only this call, with the code as edited \u00b7 Esc to run all"),
    closeButton("stop focusing, run all statements again (Escape)", () => exitFocus())])
}

// a click on the value of a statement that failed (drawn after its line) stops at its error; on an
// error inside a function or block it stops there with the frame of that run picked (or picks it,
// when stopped there already), or focuses on the run when the error was caught
const stopClicks = EditorView.domEventHandlers({
  mousedown(e, view) {
    const line = e.target.closest?.(".cm-line.live-stack")
    if (!line || focused || !shown) return false
    const pos = view.posAtDOM(line), end = view.coordsAtPos(view.state.doc.lineAt(pos).to, -1)
    if (!end || e.clientX <= end.right + 4) return false
    const d = line.dataset
    // an error value (caught Error / DeadlockError, or from task.result)
    if (d.errorId) {
      if (stopped) return false
      e.preventDefault()
      enterValueError(Number(d.errorId))
      return true
    }
    // an error inside a function or block (see errorJump)
    if (d.focus) {
      if (stopped) return false
      const f = JSON.parse(d.focus)
      e.preventDefault()
      enterFocus(f.path, f.body)
      return true
    }
    if (stopped) {
      if (!d.frame || String(stopped.from) !== d.stmt) return false
      e.preventDefault()
      pickFrame(Number(d.frame))
      return true
    }
    const r = shown.res.results.find(x => String(x.from) === d.stmt)
    if (!r) return false
    e.preventDefault()
    enterStop(r, d.frame ? Number(d.frame) : null)
    return true
  },
})

// ---- cached io: what a statement's values depend on from earlier runs ----
// The server does outside effects (reading files, sockets, running commands, the time) once and
// replays them when a statement runs again, and draws the same random numbers again. A mark in the
// gutter says so for a statement, and the Restart button stands out: it reads and draws fresh.
class CachedMarker extends GutterMarker {
  constructor(effects) { super(); this.effects = effects }
  eq(other) { return other.effects.replayed === this.effects.replayed && other.effects.random === this.effects.random }
  toDOM() {
    const e = this.effects, el = document.createElement("span"), why = []
    el.className = "cached-mark"
    el.textContent = e.replayed ? "\u27f2" : "\u2684"
    if (e.replayed) why.push(`${e.replayed === 1 ? "1 read or command" : `${e.replayed} reads or commands`} replayed from an earlier run, not done again`)
    if (e.random) why.push("random numbers drawn as in an earlier run")
    el.title = why.join("; ") + ". Restart reads and draws fresh."
    return el
  }
}
const setCached = StateEffect.define()
const cachedMarks = StateField.define({
  create: () => RangeSet.empty,
  update(marks, tr) {
    marks = marks.map(tr.changes)
    for (const e of tr.effects) if (e.is(setCached)) marks = e.value
    return marks
  },
})
// the lines below a statement that returned from the script (as `tl` ends the script there) or
// ran out of quota did not run: they are dimmed, and their old values are dropped
const stopsBelow = res => res.quotaStop || res.returned
const setNotRun = StateEffect.define()
const notRunLines = StateField.define({
  create: () => Decoration.none,
  update(lines, tr) {
    lines = lines.map(tr.changes)
    for (const e of tr.effects) if (e.is(setNotRun)) lines = e.value
    return lines
  },
  provide: f => EditorView.decorations.from(f),
})
function notRunFor(state, res) {
  const stop = stopsBelow(res), doc = state.doc
  // a run that stopped short of the end (up to the statement being edited) keeps what was dimmed
  if (!stop && res.results.length < res.total) return state.field(notRunLines)
  const ranges = []
  // (statements that did not run as only the tests do)
  for (const r of res.results) if (r.status === "skipped") for (let n = r.from; n <= r.line && n <= doc.lines; n++) ranges.push(notRunLine.range(doc.line(n).from))
  if (!stop || stop.line < 1 || stop.line >= doc.lines) return Decoration.set(ranges)
  // (the blank lines right after it may show its value)
  let first = stop.line + 1
  while (first <= doc.lines && doc.line(first).text.trim() === "") first++
  for (let n = first; n <= doc.lines; n++) ranges.push(notRunLine.range(doc.line(n).from))
  return Decoration.set(ranges)
}
const notRunLine = Decoration.line({ class: "live-notrun" })

// where a parse error is: the character marked (a mark at the end of its line when it is past it);
// or, when inserting something there makes it parse (a missing `->`, `:`, `,` or closing bracket,
// see repairHint in server.tl), that shown where it is missing; those below the statements that
// ran are kept until they run again, as values are
class ParseErrorEnd extends WidgetType {
  toDOM() { const s = document.createElement("span"); s.className = "live-parse-error-end"; return s }
  eq() { return true }
}
// the hint: what to insert, its spaces plain and the rest marked; a click inserts it (which drops
// the hint, as any edit of its line does, see parseErrorMarks). It is drawn after the cursor at its place (side 1), so a cursor at the end of
// the line stays before it, and what is typed there goes before it
class ParseHint extends WidgetType {
  constructor(text) { super(); this.text = text }
  toDOM(view) {
    const s = document.createElement("span"), lead = /^\s*/.exec(this.text)[0], mark = document.createElement("span")
    s.className = "live-parse-hint"
    s.title = `missing ${this.text.trim()}? click to insert it`
    mark.textContent = this.text.slice(lead.length)
    s.append(lead, mark)
    s.onmousedown = e => {
      e.preventDefault(); e.stopPropagation()
      const pos = view.posAtDOM(s)
      // the cursor goes there first, so undoing the insert leaves it there
      view.dispatch({ selection: { anchor: pos } })
      view.dispatch({ changes: { from: pos, insert: this.text }, selection: { anchor: pos + this.text.length },
        userEvent: "input.complete" })
      view.focus()
    }
    return s
  }
  eq(o) { return o.text === this.text }
}
const parseErrorMark = Decoration.mark({ class: "live-parse-error" })
const parseErrorEnd = Decoration.widget({ widget: new ParseErrorEnd(), side: 1 })
const setParseErrors = StateEffect.define()
const parseErrorMarks = StateField.define({
  create: () => Decoration.none,
  update(marks, tr) {
    marks = marks.map(tr.changes)
    if (tr.docChanged) {
      // an edit (typing, a cut, undo or redo) takes those off the lines it touches at once (a mark
      // over text it removed is gone already, a widget would stay); the run after it puts back what
      // is still wrong. All of the statement the edit is in (its error's value mark spans it): a
      // bracket never closed may show lines away from where it is typed
      const touched = touchedLines(tr), lines = [...touched]
      tr.startState.field(results).map(tr.changes).between(0, tr.state.doc.length, (from, to, v) => {
        if (isErrorMark(v) && touched.some(([a, b]) => from <= b && to >= a)) lines.push([from, to])
      })
      marks = marks.update({ filter: (from, to) => !lines.some(([a, b]) => from <= b && to >= a) })
    }
    for (const e of tr.effects) if (e.is(setParseErrors)) marks = e.value
    return marks
  },
  provide: f => EditorView.decorations.from(f),
})
function parseErrorsFor(state, res) {
  const doc = state.doc, ranges = []
  let end = ranTo(doc, res)
  for (const r of res.results) {
    if (r.held) continue
    // the parser may stop past the statement, at the comments and blank lines after it, or at the
    // end of the file (a bracket never closed): that shows at the end of the statement
    const past = p => p && r.line >= 1 && r.line <= doc.lines && p.line > r.line
    const h = r.hint
    if (h && h.line >= 1 && h.line <= doc.lines) {
      // (where inserting it makes it parse, also past the statement)
      const line = doc.line(h.line), pos = line.from + Math.min(Math.max(0, h.col - 1), line.length)
      ranges.push(Decoration.widget({ widget: new ParseHint(h.insert), side: 1, hint: true }).range(pos))
      end = Math.max(end, pos)
      continue
    }
    const at = r.errorAt
    if (!at || at.line < 1 || (at.line > doc.lines && !past(at))) continue
    const line = past(at) ? doc.line(r.line) : doc.line(at.line)
    const pos = past(at) ? line.to : Math.min(line.from + Math.max(0, at.col - 1), line.to)
    // at a character: that is marked; at the end of the line, also before spaces there: a spot
    if (line.text.slice(pos - line.from).trim() !== "") ranges.push(parseErrorMark.range(pos, pos + 1))
    else ranges.push(parseErrorEnd.range(pos))
    end = Math.max(end, pos)
  }
  // those of the statements below the ones that ran stay (not where this run put one)
  if (!stopsBelow(res)) state.field(parseErrorMarks).between(end + 1, doc.length, (from, to, m) => { if (from > end) ranges.push(m.range(from, to)) })
  return Decoration.set(ranges, true)
}

const cachedGutter = gutter({ class: "cm-cached-gutter", markers: v => v.state.field(cachedMarks) })

// marks for the statements that ran; those below them are kept until they run again
function cachedFor(state, res) {
  const doc = state.doc, ranges = [], end = ranTo(doc, res)
  for (const r of res.results) {
    if (!r.effects || r.from < 1 || r.from > doc.lines) continue
    ranges.push(new CachedMarker(r.effects).range(doc.line(r.from).from))
  }
  if (!stopsBelow(res)) state.field(cachedMarks).between(end + 1, doc.length, (from, to, m) => { if (from > end) ranges.push(m.range(from)) })
  return RangeSet.of(ranges, true)
}

// the Re-run button stands out while values depend on replayed io or repeated random numbers, and
// the stats under the file say which
let cachedWhy = ""
function showCached() {
  let io = 0, random = 0
  view.state.field(cachedMarks).between(0, view.state.doc.length, (from, to, m) => { io += m.effects.replayed; random += m.effects.random })
  cachedWhy = io && random ? "cached io, random" : io ? "cached io" : random ? "cached random" : ""
  if (restartEl) {
    restartEl.classList.toggle("cached", io > 0 || random > 0)
    restartEl.title = (cachedWhy ? `values use ${cachedWhy}: ` : "") + "run the whole script from scratch, reading files and drawing random numbers fresh"
  }
}

// ---- the bar: stats under the file, a status message in the middle ----
function showStats(text) {
  if (!statsEl) return
  statsEl.replaceChildren(text, ...cachedWhy ? [" \u00b7 ", el("span", "stats-cached", cachedWhy)] : [])
  statsEl.title = statsEl.textContent
}
// a message goes after a while (or on a click), a sticky one stays until another replaces it;
// kind "note" (a hint) or "bad" (something is wrong) colours it
let statusTimer = null
function setStatus(text, { sticky = false, kind = "", ms = 8000 } = {}) {
  clearTimeout(statusTimer)
  if (!statusEl) return
  statusEl.textContent = text ?? ""
  statusEl.className = "hotel-status" + (text && kind ? " " + kind : "")
  statusEl.title = text ? text + " (click to hide)" : ""
  if (text && !sticky) statusTimer = setTimeout(() => setStatus(""), ms)
}
if (statusEl) statusEl.onclick = () => setStatus("")
let unreachable = false

// ---- talking to the server ----
// the server is `tl --editor` over http, or, in the browser build (web/build.sh), the
// hotel VM in this page: the same server.tl, asked through hotel.js. There the scratch text starts
// from what this browser kept of it (see keep), or in a browser that kept nothing, from the demo
// (modules/live/demo.tl, which build.sh puts in the modules); the file system is in memory
// `?demo=actors` opens another demo, modules/live/actors.tl, as a file of its own (/home/actors.tl):
// what this browser kept of it, else the demo as it is, leaving the scratch text alone
const useWasm = session ? true : (isEmbed ? opts.wasm !== false : Boolean(opts.wasm ?? window.HOTEL_WASM))
const wasmUrl = typeof opts.wasm === "string" || opts.wasm instanceof WebAssembly.Module || opts.wasm instanceof ArrayBuffer ? opts.wasm : undefined
const SCRATCH_PATH = "/home/.tlscratch.tl"
const DEMO = isPage && useWasm && /^[a-z]+$/.exec(new URLSearchParams(location.search).get("demo") ?? "")?.[0]
const DEMO_PATH = DEMO && `/home/${DEMO}.tl`
const EMBED_PATH = opts.file ?? "/home/snippet.tl"
let wasm = session ? session.wasm : null
if (useWasm && !session) {
  let startArgs, startFiles
  if (isEmbed) {
    const kept = opts.storageKey ? (() => { try { return localStorage.getItem(opts.storageKey) } catch (e) { return null } })() : null
    startArgs = ["--editor", EMBED_PATH]
    startFiles = { [EMBED_PATH]: kept ?? initialSource }
  } else {
    startArgs = DEMO ? ["--editor", DEMO_PATH] : ["--editor"]
    startFiles = DEMO
      ? { [DEMO_PATH]: localStorage.getItem("tleditor:" + DEMO_PATH) ?? (vm => vm.getFile(`/modules/live/${DEMO}.tl`) ?? "") }
      : { [SCRATCH_PATH]: localStorage.getItem("tleditor:" + SCRATCH_PATH) ?? (vm => vm.getFile("/modules/live/demo.tl") ?? "") }
  }
  wasm = await Hotel.start({ wasm: wasmUrl, modules: opts.modules, args: startArgs, files: startFiles })
}
if (wasm && !session) {
  wasm.onoutput = text => console.log(text)
  wasm.ondone = result => console.error("the hotel VM stopped:", result)
}
// what the server answers to url, given body (or nothing: a GET), as parsed json
const ask = (url, body, signal) => {
  if (session) {
    if (url === "/source") return Promise.resolve({ source: initialSource, file: null, path: "/home/notebook.tl" })
    if (body && (url === "/complete" || url === "/value" || url === "/eval" || url === "/doc")) {
      body = { ...body, source: session.fullSource(), line: body.line + session.offset(sessionIndex),
        ...(body.locals ? { locals: body.locals.map(l => l.line ? { ...l, line: l.line + session.offset(sessionIndex) } : l) } : {}),
        ...(body.defLine ? { defLine: body.defLine + session.offset(sessionIndex) } : {}) }
    }
  }
  return wasm
    ? wasm.request(url, body === undefined ? "" : JSON.stringify(body)).then(JSON.parse)
    : fetch(url, body === undefined ? { signal } : { method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body), signal }).then(r => {
        if (!r.ok) throw Object.assign(new Error(`${url} failed: ${r.status}`), { answered: true })
        return r.json()
      })
}
const post = (url, body) => ask(url, body)

let latest = 0 // only the newest request may update the editor
// A run of everything ("all", "restart", "moreQuota") answers after a budget of BUDGET ms with what
// ran so far (more, see run in server.tl): that shows, and the page asks for the rest at once, with
// twice the budget each time (up to MAX_BUDGET), until all ran or the text changes. So the edited
// statement shows soon after typing, also with slow statements below it
const BUDGET = 50, MAX_BUDGET = 1000
// old {doc, pos}: run on the text as it was (doc), focused on the body starting at pos in it (see
// focusPausedEdit); its result is not shown, the text has changed since. more {budget, started}:
// goes on with a run that answered with more
async function run(mode, at, how, fresh, old, more, deadlock) {
  if (current.plain) return
  const doc = old?.doc ?? view.state.doc
  const line = at ?? doc.lineAt(view.state.selection.main.head).number
  const breaking = mode === "break" || mode === "step"
  // any other run goes back from being stopped at an error (the server resumes, and runs all), or
  // from being paused at a breakpoint
  if (!breaking && paused) { paused = null; stepping = false; root.classList.remove("paused"); view.dispatch({ effects: breakEffects(view.state) }) }
  if (mode !== "error" && !breaking && stopped) { stopped = null; showStopBar() }
  const focusing = mode === "focus" || mode === "focusEdit"
  if (!focusing && focused) { focused = null; showStopBar() }
  const extra = {}
  if (focusing) {
    if (!focused) return
    const pos = old?.pos ?? focused.pos, l = doc.lineAt(Math.min(pos, doc.length))
    Object.assign(extra, { line: l.number, col: pos - l.from, path: focused.path, body: focused.body })
    if (mode === "focusEdit") extra.changes = focused.changes.toJSON()
  }
  if (how) extra.how = how
  if (fresh) extra.fresh = true
  if (deadlock) extra.deadlock = true
  if (session) return session.run(sessionIndex, mode, line, extra, more, deadlock)
  extra.keep = seenIds()
  Object.assign(extra, runExtra())
  const seq = ++latest
  const budget = more?.budget ?? BUDGET
  if (mode === "all" || mode === "restart" || mode === "moreQuota") extra.budget = budget
  if (!more) showStats(mode === "moreQuota" ? "running for 5 more seconds\u2026" : "running\u2026")
  const started = more?.started ?? performance.now()
  let res
  try {
    res = await post("/run", { source: doc.toString(), line, mode, ...extra })
    // (in the browser a request that failed answers {error})
    if (res.error) throw Object.assign(new Error(res.error), { answered: true })
  } catch (e) {
    if (seq === latest) {
      unreachable = true
      showStats("not run")
      setStatus(e.answered ? "a fault in the editor: it failed to run this script (what tl printed says more)"
        : "disconnected: the server is not reachable, is tl still running?", { sticky: true, kind: "bad" })
    }
    return
  }
  if (unreachable) { unreachable = false; setStatus("") }
  if (breaking && (seq !== latest || res.stale)) { stepping = false; if (seq === latest) showStopBar(); return }
  if (seq !== latest || res.stale) return
  if (view.state.doc !== doc) return // edited meanwhile, a newer run is on its way
  if (res.outside) { stoppedOutside(res.outside); return }
  applyRun(res, doc, mode, line, started, deadlock, seq, budget, at)
  if (extra.auto && (res.results ?? []).some(r => r.tasks?.running)) watchOutside()
}

function applyRun(res, doc, mode, line, started, deadlock, seq, budget, at) {
  const breaking = mode === "break" || mode === "step"
  const focusing = mode === "focus" || mode === "focusEdit"
  if (!focusing) holdErrors(res)
  shown = { doc, res }
  valueCache.clear()
  docCache.clear()
  if (focusing && focused) {
    if (res.focus) focused.result = res.focus
    else focused = null
  }
  if (mode === "error" && stopped) {
    // the stack again, now that the statements below are undone (the values of its locals)
    const r = res.results.find(x => x.from === stopped.from && x.stack?.length)
    if (r) {
      const k = Math.min(stopped.frame, topFrame(r.stack))
      stopped = stopAt({ ...stopped, value: r.value, stack: r.stack }, k)
    } else stopped = null
  }
  if (breaking) {
    const was = paused
    paused = res.brk ?? null
    stepping = false
    const r = paused && res.results.find(x => x.from === paused.from && x.stack?.length)
    stopped = r ? stopAt({ from: r.from, line: r.line, value: r.value, status: r.status, stack: r.stack }, topFrame(r.stack)) : null
    root.classList.toggle("paused", !!paused)
    const keep = "; the breakpoint stays: Re-run stops there again (click its dot or Escape to remove it)"
    if (!paused && deadlock) setStatus("run again, it did not get to the deadlock", { kind: "bad", ms: 12000 })
    else if (!paused && was?.kind === "deadlock") setStatus("went on: the task got the DeadlockError", { ms: 8000 })
    else if (!paused) setStatus((mode === "break" ? `line ${line} did not run` : "ran to the end") + keep, { kind: mode === "break" ? "bad" : undefined, ms: 12000 })
    else setStatus("")
    if (paused && paused.line >= 1 && paused.line <= doc.lines) {
      const l = doc.line(paused.line), c = view.coordsAtPos(l.from), box = view.scrollDOM.getBoundingClientRect()
      if (!c || c.top < box.top || c.bottom > box.bottom) view.dispatch({ effects: EditorView.scrollIntoView(l.from, { y: "center" }) })
    }
    if (was && !paused) view.plugin(overlays)?.cancelHover()
  }
  view.dispatch({ effects: [setResults.of(valuesFor(view.state, res)), setRunWidgets.of(runWidgetsFor(view.state, res)),
    setSeen.of(seenFor(view.state, res)), setScopes.of(scopesFor(view.state, res)), setCached.of(cachedFor(view.state, res)), setNotRun.of(notRunFor(view.state, res)), setParseErrors.of(parseErrorsFor(view.state, res)), ...stopEffects(view.state), ...breakEffects(view.state)] })
  showCached()
  showStopBar()
  renderShowPanel(res)
  const ms = Math.round(performance.now() - started)
  let tasksStarted = 0, tasksRunning = 0
  for (const r of res.results ?? []) {
    if (r.tasks) { tasksStarted += r.tasks.started || 0; tasksRunning += r.tasks.running || 0 }
  }
  const tasksText = tasksRunning > 0 && tasksStarted > tasksRunning
    ? `, ${tasksRunning} of ${tasksStarted} tasks running`
    : tasksRunning > 0
      ? `, ${tasksRunning} ${tasksRunning === 1 ? "task" : "tasks"} running`
      : tasksStarted > 0
        ? `, ${tasksStarted} ${tasksStarted === 1 ? "task" : "tasks"}`
        : ""
  if (res.focusError) setStatus(`cannot focus: ${res.focusError}`, { kind: "bad" })
  if (res.more) {
    showStats(`running\u2026 ${res.results.length} of ${res.total} statements${tasksText}, ${ms} ms`)
    if (!session) {
      // (a turn for the page first: it draws what came, and takes what was typed meanwhile)
      setTimeout(() => { if (seq === latest && view.state.doc === doc) run("all", at, null, false, null, { budget: Math.min(budget * 2, MAX_BUDGET), started }) })
    }
    return
  }
  const tests = res.results.filter(r => r.test), passed = tests.filter(r => r.status === "pass").length
  showStats(focusing && focused || paused ? `${ms} ms`
    : isPage && current.mode === "tests" ? `${passed} of ${tests.length} tests passed${tasksText}, ${ms} ms`
    : res.returned ? `returned on line ${res.returned.line}, ${res.results.length} of ${res.total} statements${tasksText}, ${ms} ms`
    : `${res.results.length} of ${res.total} statements${tasksText}, ${ms} ms`)
}

// run everything again RUN_DELAY ms after the last edit (a run in the page takes a few ms; the
// statements above the edit are not run again, their results are kept, see runUpTo in server.tl);
// a focused run (focusEdit) runs again EDIT_DELAY ms after it
const RUN_DELAY = 300, EDIT_DELAY = 150
let editTimer = null

// An error that comes from what is being typed is most likely just not finished yet: it shows only
// once nothing was edited for HOLD_ERROR ms, or the cursor leaves the line. Until then its statement
// keeps what it showed (stale), and the rest of the run shows at once. An error a statement already
// showed (and was not edited) shows at once
const HOLD_ERROR = 1000
let lastEdit = 0, heldLine = 0, heldTimer = null
function holdErrors(res) {
  clearTimeout(heldTimer); heldTimer = null; heldLine = 0
  const wait = lastEdit + HOLD_ERROR - Date.now()
  if (wait <= 0) return
  const doc = view.state.doc, shownNow = view.state.field(results)
  const showing = r => {
    if (r.from < 1 || r.from > doc.lines) return false
    let same = false
    shownNow.between(doc.line(r.from).from, doc.line(r.from).from, (f, t, v) => { if (isErrorMark(v) && v.spec.result.value === r.value) same = true })
    return same
  }
  let any = false
  res.results = res.results.map(r => r.status === "error" && !showing(r) ? (any = true, { ...r, held: true }) : r)
  if (!any) return
  heldLine = doc.lineAt(view.state.selection.main.head).number
  heldTimer = setTimeout(releaseErrors, wait)
}
function releaseErrors() {
  clearTimeout(heldTimer); heldTimer = null; heldLine = 0
  if (!shown || shown.doc !== view.state.doc) return // edited since: the next run decides
  shown.res.results = shown.res.results.map(r => r.held ? { ...r, held: false } : r)
  view.dispatch({ effects: [setResults.of(valuesFor(view.state, shown.res)), setParseErrors.of(parseErrorsFor(view.state, shown.res))] })
}
function scheduleRuns() {
  if (isPage && current.mode === "manual") { showStats("edited, not run"); return }
  asked = false
  clearTimeout(editTimer)
  editTimer = setTimeout(() => run("all"), RUN_DELAY)
}

// ---- value overlays ----
// Resting the mouse on a name, or on the start or end of a line (for its statement), opens an overlay
// with the value as a tree and the docs of the name, next to the mouse (below the line, or above it when it fits there and not below,
// so it does not cover what is hovered), to copy it (as text, hotel code or json) or pin it. With
// Cmd (Ctrl) down it opens at once and follows the mouse. Moving into it keeps it open; any click in
// it but on copy (or copy as) pins it, and still does what it was on. Pinned, it stays attached to its
// statement while editing and scrolling, follows the value when the statement reruns and keeps
// what was expanded; it can be dragged by its header and has a close button.

// true when it is on the clipboard
async function copyText(text) {
  try { await navigator.clipboard.writeText(text); return true } catch (e) {}
  // fallback for browsers that refuse the clipboard api
  const area = el("textarea")
  area.value = text
  area.style.position = "fixed"; area.style.opacity = "0"
  document.body.append(area)
  area.select()
  let ok = false
  try { ok = document.execCommand("copy") } catch (e) {}
  area.remove()
  return ok
}

const el = (tag, cls, text) => {
  const e = document.createElement(tag)
  if (cls) e.className = cls
  if (text !== undefined) e.textContent = text
  return e
}

// how long a new value of an overlay may load before it replaces the one that shows (see render)
const SWAP_WAIT = 250
// how long an overlay's value is out of date before it dims (see showStale)
const STALE_WAIT = 300
// when all of promises have settled, also those added to it meanwhile (by what settled)
async function settled(promises) {
  for (let n = 0; n < promises.length;) {
    const some = promises.slice(n)
    n = promises.length
    await Promise.allSettled(some)
  }
}

// the preview of an Image or Canvas (see atomText in server.tl), `~` when it changed since
const isDrawing = value => typeof value === "string" && /^~?<(Image|Canvas) \d+x\d+>$/.test(value)

// draw an Image ({width, height, rgba: its pixels in base64}) on canvas, scale times its size, sharp
// on screens with more pixels per css pixel; sets the size of the canvas
function drawImage(canvas, image, scale) {
  const pixels = document.createElement("canvas")
  pixels.width = image.width
  pixels.height = image.height
  const data = Uint8ClampedArray.from(atob(image.rgba), c => c.charCodeAt(0))
  pixels.getContext("2d").putImageData(new ImageData(data, image.width, image.height), 0, 0)
  const ratio = window.devicePixelRatio || 1
  canvas.width = Math.max(1, Math.round(image.width * scale * ratio))
  canvas.height = Math.max(1, Math.round(image.height * scale * ratio))
  canvas.style.width = image.width * scale + "px"
  canvas.style.height = image.height * scale + "px"
  const ctx = canvas.getContext("2d")
  ctx.imageSmoothingEnabled = scale * ratio < 1 // pixels drawn larger stay sharp, smaller ones blend
  ctx.drawImage(pixels, 0, 0, image.width * scale * ratio, image.height * scale * ratio)
}

// the scale to show a drawing at: as it is when it fits in max by max css pixels, else smaller; a
// small one (an Image of a few pixels) larger, up to min pixels wide or high
function fitDrawing(drawing, max, min) {
  const big = Math.max(drawing.width, drawing.height)
  if (big > max) return max / big
  if (min && big < min) return Math.max(1, Math.floor(min / big))
  return 1
}

class ValueOverlay {
  constructor(manager, pinned) {
    this.manager = manager
    this.pinned = pinned
    this.anchor = -1             // start of the statement, mapped through edits
    this.result = null
    this.expanded = new Set([""]) // paths of open nodes, the root is open by default
    this.dx = 0; this.dy = 0     // where it is, relative to where its anchor is drawn
    this.place = null            // to be put next to the mouse: {x, top, bottom} of the hovered line
    this.renders = 0
    this.variable = null         // the name, for the value of a variable (anchor is where it starts)
    this.traced = false          // shows a value from inside a function or block
    this.docName = null          // the name, for only the docs of a name without a value (anchor is where it starts)
    this.docs = null             // the docs that show, see docsAt
    this.line = false            // a line without a value of its own (anchor is its first non-space)

    this.dom = el("div", "overlay")
    const head = el("div", "overlay-head")
    this.title = el("span", "overlay-title")
    // copy: the value as text; the menu next to it copies it as hotel code or as json
    this.copyButton = el("button", "overlay-button", "copy")
    this.copyButton.title = "copy the value"
    this.copyButton.onclick = () => this.copy("text")
    this.moreButton = el("button", "overlay-button overlay-more", "\u25be")
    this.moreButton.title = "copy as\u2026"
    this.moreButton.onclick = () => { this.menu.hidden = !this.menu.hidden }
    this.menu = el("div", "overlay-menu")
    this.menu.hidden = true
    for (const [format, label] of [["hotel", "Copy as hotel code"], ["json", "Copy as JSON"]]) {
      const item = el("button", "overlay-menu-item", label)
      item.onclick = () => { this.menu.hidden = true; this.copy(format) }
      this.menu.append(item)
    }
    this.hint = el("span", "overlay-hint", "click to pin")
    this.closeButton = el("button", "overlay-button", "\u00d7")
    this.closeButton.title = "close"
    this.closeButton.onclick = () => manager.close(this)
    head.append(this.title, this.hint, this.copyButton, this.moreButton, this.closeButton)
    for (const b of [this.copyButton, this.moreButton, this.closeButton, ...this.menu.children]) {
      b.onmousedown = e => e.preventDefault() // keep focus (and scroll) in the editor
    }
    this.body = el("div", "overlay-body")
    this.body.onclick = () => { this.menu.hidden = true }
    this.docBox = el("div", "overlay-docs")
    this.docBox.hidden = true
    this.dom.append(head, this.menu, this.body, this.docBox)
    // any click pins it (before what the click does, so the header can be dragged right away),
    // except copying: that leaves a hover overlay a hover overlay
    const copying = [this.copyButton, this.moreButton, this.menu]
    this.dom.addEventListener("mousedown", e => {
      if (!this.pinned && !copying.some(c => c.contains(e.target)) && !e.target.closest?.(".overlay-stack")) manager.pin(this)
    }, true)
    this.dom.onmousedown = e => e.stopPropagation() // keep the editor from starting a selection
    this.dom.onmouseenter = () => { manager.keepHover(this); manager.setActive(this) }
    this.dom.onmouseleave = () => { manager.setActive(null); if (this === manager.hover) manager.leaveHover() }
    head.onmousedown = e => this.drag(e)
    this.updateHead()
  }

  key() { return `${this.variable ? "v" : this.docName ? "d" : this.line ? "l" : "s"}:${this.anchor}` }

  // the docs of its name, below the value if it has one; those that show stay while new ones load
  syncDocs(state) {
    if (!this.variable && !this.docName) return
    const docs = docsAt(state, this.anchor, this.variable ? this.result : null)
    if (docs === undefined) return
    if (docs !== this.docs) {
      this.docs = docs
      const rows = (docs?.docs ?? []).map(d => { const box = el("div", "overlay-doc"); box.append(...docRows(d)); return box })
      if (docs?.guess) {
        rows.unshift(el("div", "overlay-guess", rows.length > 1 ? "its type is not known here; one of" : "its type is not known here; probably"))
        if (docs.more) rows.push(el("div", "overlay-guess", `\u2026 ${docs.more} more`))
      }
      if (docs?.old) rows.unshift(el("div", "overlay-guess", "by its type in another run"))
      this.docBox.replaceChildren(...rows)
      this.docBox.hidden = !docs
    }
  }

  updateHead() {
    this.dom.classList.toggle("pinned", this.pinned)
    this.hint.hidden = this.pinned
  }

  set(result, stale, title) {
    this.title.textContent = title
    this.stale = stale
    if (result !== this.result) { this.result = result; this.render() }
    this.showStale()
  }

  // dimmed while stale, but only once it was for STALE_WAIT ms (a rerun that answers soon does not
  // blink it), and not while a new value is built aside: that changes it when it shows (see render)
  showStale() {
    if (this.swapping) return
    if (!this.stale) { clearTimeout(this.staleTimer); this.staleTimer = null; this.dom.classList.remove("stale") }
    else if (!this.dom.classList.contains("stale") && !this.staleTimer) {
      this.staleTimer = setTimeout(() => {
        this.staleTimer = null
        if (this.stale && !this.swapping) this.dom.classList.add("stale")
      }, STALE_WAIT)
    }
  }

  render() {
    const r = this.result, render = ++this.renders
    this.swapping = false
    this.moreButton.hidden = !r.id || !!r.print // errors and asserts only have their text
    this.copyButton.title = r.print ? "copy all output" : "copy the value"
    if (r.print) return this.renderPrints(r.print, render)
    // a new value replaces the one that shows in one go: it is built aside, and shows once the nodes
    // that were open and its drawing have loaded (or after SWAP_WAIT ms), so on a rerun a pinned
    // overlay does not collapse to its first row and grow back, or show its drawing twice
    const pending = []
    const content = this.node(null, r.value ?? "", r.open ? r.id : null, "", r.status, render, pending, r.errVal ? r.id : null, r.cause)
    const holder = r.id && isDrawing(r.value) ? content.appendChild(el("div")) : null
    if (holder) pending.push(this.renderDrawing(r.id, render, holder))
    let shown = false
    const show = () => {
      if (shown || render !== this.renders) return
      shown = true
      // a drawing that has not come yet: the last one stays in its place (dimmed) until it does
      if (holder && !holder.firstChild && this.drawing) { this.drawing.style.opacity = "0.5"; holder.append(this.drawing) }
      if (!holder) this.drawing = null
      this.body.replaceChildren(content)
      this.swapping = false
      this.showStale()
      this.manager.measure()
    }
    if (!this.body.firstChild) return show() // nothing showed yet: at once, what loads comes as it does
    this.swapping = true
    setTimeout(show, SWAP_WAIT)
    settled(pending).then(show)
  }

  // an Image or Canvas: drawn below its value in holder, a Canvas as it was then
  async renderDrawing(id, render, holder) {
    const res = await post("/drawing", { id })
    if (render !== this.renders) return // the value changed meanwhile
    if (res.error) {
      this.drawing = null
      holder.replaceChildren(el("div", "row unrun", res.error))
    } else {
      const canvas = el("canvas", "drawing")
      try {
        // a Canvas of the script (the browser build): drawn by the VM as it was then
        if (res.canvas !== undefined) {
          if (!wasm || !wasm.showCanvas(res.canvas, res.upto, canvas)) throw new Error("the canvas is gone")
          const scale = fitDrawing(res, 440, 120)
          canvas.style.width = res.width * scale + "px"
          canvas.style.height = res.height * scale + "px"
        } else drawImage(canvas, res, fitDrawing(res, 440, 120))
      }
      catch (e) { holder.replaceChildren(el("div", "row error", "cannot draw: " + e.message)); return }
      this.drawing = canvas
      holder.replaceChildren(canvas)
      // a Canvas still being drawn on (an animation) shows as it is now, drawn again each frame it
      // changed while it shows. A new value is built aside (see render), so it may show only a while
      // after this
      if (res.canvas !== undefined) {
        let shown = wasm.canvasVersion(res.canvas), seen = false
        const since = performance.now()
        const follow = () => {
          if (render !== this.renders) return
          if (!canvas.isConnected) {
            if (!seen && performance.now() - since < 5000) requestAnimationFrame(follow)
            return
          }
          seen = true
          const now = wasm.canvasVersion(res.canvas)
          if (now < 0) return
          if (now !== shown && !wasm.showCanvas(res.canvas, null, canvas)) return
          shown = now
          requestAnimationFrame(follow)
        }
        requestAnimationFrame(follow)
      }
    }
    this.manager.measure()
  }

  // what print printed: all output of the script, a line per call of print in the order they ran;
  // the lines of this print are highlighted, the one it shows (from the picked run) the most
  async renderPrints(print, render) {
    this.printed = null
    const res = await post("/prints", { seq: print.seq })
    if (render !== this.renders) return // the value changed meanwhile
    this.printed = res
    const log = el("div", "print-log")
    const more = n => el("div", "print-more", `… ${n} line${n === 1 ? "" : "s"}`)
    if (res.before) log.append(more(res.before))
    let current = null
    for (const l of res.lines) {
      if (l.gap) { log.append(more(l.gap)); continue }
      const line = el("div", "print-line", l.text === "" ? " " : l.text)
      if (l.site !== null && l.site === print.site) line.classList.add("site")
      if (l.seq === print.seq) { if (print.current !== false) line.classList.add("current"); current = line }
      if (l.kept && l.path?.length) {
        line.classList.add("jump")
        line.title = "show the run that printed this"
        line.onclick = () => showPrintRun(l)
      }
      log.append(line)
    }
    if (res.after) log.append(more(res.after))
    this.body.replaceChildren(log)
    this.manager.measure()
    // show the current line, with some lines of context above it
    if (current) this.body.scrollTop = Math.max(0, current.offsetTop - this.body.offsetTop - this.body.clientHeight / 3)
  }

  async copy(format) {
    const r = this.result
    if (r.print && this.printed) {
      const ok = await copyText(this.printed.lines.filter(l => !l.gap).map(l => l.text + "\n").join(""))
      return this.flash(ok ? "copied" : "copy failed")
    }
    let text = r.value ?? ""
    if (r.id) {
      const res = await post("/copy", { id: r.id, format })
      if (res.error) return this.flash(res.error)
      text = res.text
    }
    if (!await copyText(text)) return this.flash("copy failed")
    this.flash(format === "text" ? "copied" : `copied ${format === "json" ? "JSON" : "code"}`)
  }

  flash(message) {
    this.copyButton.textContent = message
    clearTimeout(this.flashTimer)
    this.flashTimer = setTimeout(() => { this.copyButton.textContent = "copy" }, 1200)
  }

  // one row of the tree; containers open lazily, and reopen after a rerun if they were open (adding
  // that to pending, when given)
  node(key, value, id, path, status, render, pending, errId = null, cause = null) {
    const wrap = el("div")
    const row = el("div", `row ${status ?? ""}`)
    const twisty = el("span", "tw", id ? "▸" : "")
    row.append(twisty)
    if (key !== null) row.append(el("span", "key", key + ": "))
    // an error of several lines: a row for each (a deadlock: a line for each task)
    const lines = (status === "error" || status === "paused") && !id && typeof value === "string" ? value.split("\n") : [value]
    row.append(el("span", "val", lines[0]))
    if (cause) row.append(el("span", "cause", `: ${cause}`))
    if (errId) {
      const btn = el("button", "overlay-button overlay-stack", "stack")
      btn.title = cause ? "show where this undefined came from" : "inspect this error's stack in the editor"
      btn.onmousedown = e => { e.preventDefault(); e.stopPropagation() }
      btn.onclick = e => { e.stopPropagation(); enterValueError(errId) }
      row.append(btn)
    }
    wrap.append(row)
    for (const line of lines.slice(1)) {
      const more = el("div", `row ${status}`)
      more.append(el("span", "tw", ""), el("span", "val", line))
      wrap.append(more)
    }
    if (!id) return wrap
    let kids = null
    const open = async () => {
      twisty.textContent = "▾"
      this.expanded.add(path)
      if (kids) { kids.hidden = false; return }
      kids = el("div", "node")
      wrap.append(kids)
      const res = await post("/inspect", { id })
      if (render !== this.renders) return // the value changed meanwhile
      for (const c of res.children) kids.append(this.node(c.key, c.value, c.id, path + "\u0000" + c.key, null, render, pending, c.errVal ? c.id : null))
      this.manager.measure()
    }
    const close = () => { twisty.textContent = "▸"; this.expanded.delete(path); kids.hidden = true; this.manager.measure() }
    row.onclick = () => kids && !kids.hidden ? close() : open()
    row.classList.add("open-able")
    if (this.expanded.has(path)) pending ? pending.push(open()) : open()
    return wrap
  }

  drag(e) {
    if (!this.pinned || e.target.closest("button")) return
    e.preventDefault()
    const start = { x: e.clientX - this.dx, y: e.clientY - this.dy }
    const move = m => { this.dx = m.clientX - start.x; this.dy = m.clientY - start.y; this.manager.measure() }
    const up = () => { window.removeEventListener("mousemove", move); window.removeEventListener("mouseup", up) }
    window.addEventListener("mousemove", move)
    window.addEventListener("mouseup", up)
  }
}

// ---- show() panel: docked per-editor inspector (or just its drawing) ----
let showRenderId = 0
const showOpened = new Set()

async function renderShowDrawing(id, render, holder, maxW, maxH) {
  const res = await post("/drawing", { id }).catch(e => ({ error: String(e) }))
  if (render !== showRenderId) return
  if (res.error) {
    holder.replaceChildren(el("div", "row unrun", res.error))
    return
  }
  const canvas = el("canvas", "drawing")
  try {
    if (res.canvas !== undefined) {
      if (!wasm || !wasm.showCanvas(res.canvas, res.upto, canvas)) throw new Error("the canvas is gone")
      const scale = fitDrawing(res, maxW, maxH)
      canvas.style.width = res.width * scale + "px"
      canvas.style.height = res.height * scale + "px"
    } else drawImage(canvas, res, fitDrawing(res, maxW, maxH))
  } catch (e) {
    holder.replaceChildren(el("div", "row error", "cannot draw: " + e.message))
    return
  }
  holder.replaceChildren(canvas)
  if (res.canvas !== undefined) {
    let shownVer = wasm.canvasVersion(res.canvas), seen = false
    const since = performance.now()
    const follow = () => {
      if (render !== showRenderId) return
      if (!canvas.isConnected) {
        if (!seen && performance.now() - since < 5000) requestAnimationFrame(follow)
        return
      }
      seen = true
      const now = wasm.canvasVersion(res.canvas)
      if (now < 0) return
      if (now !== shownVer && !wasm.showCanvas(res.canvas, null, canvas)) return
      shownVer = now
      requestAnimationFrame(follow)
    }
    requestAnimationFrame(follow)
  }
}

function renderShowNode(key, value, id, path, render, pending, errId = null) {
  const wrap = el("div")
  const row = el("div", "row")
  const twisty = el("span", "tw", id ? "▸" : "")
  row.append(twisty)
  if (key !== null) row.append(el("span", "key", key + ": "))
  row.append(el("span", "val", value))
  if (errId) {
    const btn = el("button", "overlay-button overlay-stack", "stack")
    btn.title = "inspect this error's stack in the editor"
    btn.onmousedown = e => { e.preventDefault(); e.stopPropagation() }
    btn.onclick = e => { e.stopPropagation(); enterValueError(errId) }
    row.append(btn)
  }
  wrap.append(row)
  if (!id) return wrap
  let kids = null
  const open = async () => {
    twisty.textContent = "▾"
    showOpened.add(path)
    if (kids) { kids.hidden = false; return }
    kids = el("div", "node")
    wrap.append(kids)
    const res = await post("/inspect", { id }).catch(() => ({ children: [] }))
    if (render !== showRenderId) return
    for (const c of res.children ?? []) {
      kids.append(renderShowNode(c.key, c.value, c.id, path + "\u0000" + c.key, render, pending, c.errVal ? c.id : null))
    }
  }
  const close = () => {
    twisty.textContent = "▸"
    showOpened.delete(path)
    if (kids) kids.hidden = true
  }
  row.onclick = () => kids && !kids.hidden ? close() : open()
  row.classList.add("open-able")
  if (showOpened.has(path)) {
    const p = open()
    if (pending) pending.push(p)
  }
  return wrap
}

function renderShowPanel(res) {
  const items = []
  let dropped = 0
  for (const r of res?.results ?? []) {
    if (!r.shows) continue
    for (const it of r.shows.items ?? []) items.push(it)
    dropped += r.shows.dropped ?? 0
  }
  if (items.length === 0) {
    showRenderId++
    showPanel.hidden = true
    showPanel.replaceChildren()
    showPanel.classList.remove("graphic-only", "multi")
    root.classList.remove("has-show")
    return
  }
  const render = ++showRenderId
  const pending = []
  const frag = document.createDocumentFragment()
  const singleGraphic = items.length === 1 && dropped === 0 && items[0].drawing && items[0].id
  if (singleGraphic) {
    const box = el("div", "hotel-show-graphic")
    pending.push(renderShowDrawing(items[0].id, render, box, 640, 420))
    frag.append(box)
  } else if (items.length === 1 && dropped === 0) {
    const it = items[0]
    frag.append(renderShowNode(null, it.value ?? "", it.open ? it.id : null, "single", render, pending, it.errVal ? it.id : null))
  } else {
    items.forEach((it, idx) => {
      const entry = el("div", "show-item")
      entry.append(renderShowNode(null, it.value ?? "", it.open ? it.id : null, `i:${idx}`, render, pending, it.errVal ? it.id : null))
      if (it.drawing && it.id) {
        const holder = el("div")
        entry.append(holder)
        pending.push(renderShowDrawing(it.id, render, holder, 440, 200))
      }
      frag.append(entry)
    })
    if (dropped > 0) frag.append(el("div", "row unrun", `\u2026 ${dropped} more`))
  }
  let swapped = false
  const commit = () => {
    if (swapped || render !== showRenderId) return
    swapped = true
    showPanel.classList.toggle("graphic-only", !!singleGraphic)
    showPanel.classList.toggle("multi", !singleGraphic && (items.length > 1 || dropped > 0))
    showPanel.replaceChildren(frag)
    showPanel.hidden = false
    root.classList.add("has-show")
  }
  if (!pending.length) return commit()
  setTimeout(commit, SWAP_WAIT)
  settled(pending).then(commit)
}

// ---- variables: resting the mouse on a name shows its value ----
// Inside a function or block, from the run that shows (its locals and parameters); at the top, from
// the statements above. A pinned one follows the run as it is switched, and says when that run has
// no value for it.
const NOT_IN_RUN = { status: "unrun", value: "not in this run" }
// the same for a name that had a value in other runs, with the types it had (one object for each
// text, so an overlay sees that it did not change)
const notInRun = new Map()
function notInRunBut(types) {
  if (!types?.length) return NOT_IN_RUN
  const value = `not in this run (${types.join(" or ")} in another run)`
  if (!notInRun.has(value)) notInRun.set(value, { status: "unrun", value })
  return notInRun.get(value)
}
// a line in a function or block that is not traced (a statement with a block, the call that ends
// a function, a guard, a multiple assignment)
const NO_VALUE = { status: "unrun", value: "no value of its own" }
const LOADING = { status: "", value: "\u2026" }
const WORD = /[\w$]/

// the end (after the closing bracket) of the ( or [ at i, or -1
function closing(text, i) {
  for (let depth = 0; i < text.length; i++) {
    const c = text[i]
    if (c === '"') { i = text.indexOf('"', i + 1); if (i < 0) return -1 }
    else if (c === "'") i = closingQuote(text, i)
    else if (c === "(" || c === "[") depth++
    else if ((c === ")" || c === "]") && --depth === 0) return i + 1
  }
  return -1
}

// the name or member at pos, not in a string or comment: {from, to, at, end, name, text, root,
// member}. A name is a variable (text is the name); a name after . or ? is a member of what is
// before it (`l.size`, `m["x"].keys`, with the arguments of a call: `xs.filter(x -> x > 1)`), text
// the whole expression from..to. at..end is the hovered name, root the name the expression starts
// with (or null for `"abc".size`). A member called with what the hover cannot give it, a block
// (`xs.each: ...`) or arguments without parens (`fork.grab id: ...`), is not run: it shows the value
// it is called on instead (from..to and text are that receiver, owner the member's name); so does one
// with arguments that go on on the next line. What it is called on may start on a line above
// (`).map(y -> y)`).
// receiver is the text before the . of a member. Keywords only count when asked for (they have docs)
function exprAt(state, pos, words = false) {
  const line = state.doc.lineAt(pos), text = line.text
  let a = pos - line.from, b = a
  while (a > 0 && WORD.test(text[a - 1])) a--
  while (b < text.length && WORD.test(text[b])) b++
  if (a === b) return null
  const name = text.slice(a, b)
  if (!/^[$A-Za-z_]/.test(name) || (!words && (keywords.has(name) || atoms.has(name)))) return null
  const lex = lexical(text.slice(0, a))
  if (lex.comment || lex.string !== undefined) return null
  const at = line.from + a, end = line.from + b
  if (text[a - 1] !== "." && text[a - 1] !== "?") return { from: at, to: end, at, end, name, text: name, root: name, member: false }
  const receiver = receiverBefore(text, a - 1) ?? receiverBefore(state.sliceDoc(Math.max(0, at - 5000), at - 1), Math.min(at, 5000) - 1)
  if (!receiver) return null
  let stop = b
  if (text[b] === "(" || text[b] === "[") stop = closing(text, b)
  const start = a - 1 - receiver.length
  const root = /^[$A-Za-z_][\w$]*/.exec(receiver)?.[0] ?? null
  const rest = text.slice(stop)
  if (stop < 0 || /^\s*:/.test(rest) || (stop === b && ARGUMENT.test(rest)))
    return { from: line.from + start, to: line.from + a - 1, at, end, name, text: receiver, root, member: true, owner: name, receiver }
  return { from: line.from + start, to: line.from + stop, at, end, name, text: receiver + text.slice(a - 1, stop), root, member: true, receiver }
}
// what follows a member called with arguments without parens: a space, then something that starts
// an argument (a name that is no operator, a literal, a bracket, `!`)
const ARGUMENT = /^[ \t]+(?!(?:and|or|xor|isa|if|unless|else)\b)[\w$"'([{!]/

// what the mouse at pos can show the value of: an exprAt with {local} (the root is a local of the
// functions and blocks around it) or {top} (a name the script defines at the top); a member also has
// the locals at it, and may start with a literal or a bracket instead of a name
function variableAt(state, pos) {
  const e = exprAt(state, pos)
  if (!e) return null
  const locals = localsAt(state, e.member ? e.from + 1 : e.to)
  const local = e.root && locals.find(l => l.name === e.root)
  if (local) return { ...e, local, locals }
  if (e.root && shown?.res.names?.includes(e.root)) return { ...e, top: true, locals }
  if (e.member && (!e.root || /^[\["'(0-9]/.test(e.text))) return { ...e, locals }
  return null
}

// values asked from the server, by key; cleared by every answer of /run (values may have changed)
const valueCache = new Map()
function fetchValue(key, url, req) {
  const had = valueCache.get(key)
  if (had) return had
  valueCache.set(key, LOADING)
  post(url, req).then(r => {
    valueCache.set(key, r.found ? { status: r.status ?? "ok", value: r.value, id: r.id, open: r.open, errVal: !!r.errVal, cause: r.cause } : { status: "unrun", value: "not defined here" })
    view.plugin(overlays)?.refresh()
  }, () => valueCache.delete(key))
  return LOADING
}

// ---- docs of the name the mouse is on ----
// Asked from the server (/doc), which finds them by the value the name (or what it is a member of)
// has, see docOf in server.tl; kept until the next run or edit. undefined while they load, null when
// there are none, else {docs: [{key, sig, text}], guess, more}
const docCache = new Map()
// result is what the overlay shows, if any: for a member called with a block (`xs.map: ..`) that is the
// value it is called on, which tells its type better than its text does
function docsAt(state, at, result = null) {
  const e = exprAt(state, at, true)
  if (!e || e.at !== at) return null
  if (e.owner && result === LOADING) return undefined
  const receiverId = e.owner && result?.id && result.status === "ok" ? result.id : null
  const line = state.doc.lineAt(at).number
  // the line that defines the name, for one that has no value (it did not run)
  const n = e.member ? null : nameAtPos(state, at)
  const def = n && !n.key.startsWith("global:") ? sameName(state, n).filter(m => m.def) : []
  const defAt = def.findLast(m => m.from <= at) ?? def[0]
  const defLine = defAt ? state.doc.lineAt(defAt.from).number : null
  const key = `${line}:${defLine}:${receiverId}:${e.receiver ?? ""}:${e.name}`
  if (docCache.has(key)) return docCache.get(key)
  docCache.set(key, undefined)
  const locals = localsAt(state, at).map(({ types, label, ...l }) => l)
  post("/doc", { name: e.name, receiver: e.receiver ?? null, receiverId, line, defLine, source: state.doc.toString(), locals }).then(r => {
    docCache.set(key, r.docs?.length ? r : null)
    view.plugin(overlays)?.refresh()
  }, () => docCache.delete(key))
  return undefined
}

// the value the run already has for member expression v: when v is all of a statement (or of a
// value inside a function or block), or all that is assigned to one name, it is that statement's
// value; hovering it then shows that value instead of running the expression again, which could
// take long, change things or give something else
function statementValue(state, v) {
  const s = statementAt(state, v.from)
  const r = s?.value.spec.result
  if (!r || r.unrun || r.print || s.value.spec.stale) return null
  const before = state.doc.sliceString(s.from, v.from), after = state.doc.sliceString(v.to, s.to)
  if (!/^\s*((var\s+)?[$A-Za-z_][\w$]*\s*=\s*)?$/.test(before) || !/^\s*(#.*)?$/.test(after)) return null
  return r
}

// what the overlay of variable or member o shows now: {result, label, at, end, title}, or null when
// it is gone. Its anchor is where the hovered name starts
function variableResult(state, o) {
  const v = variableAt(state, o.anchor)
  if (!v || v.at !== o.anchor || v.name !== o.variable) return null
  const label = v.local?.label ?? ""
  const text = v.text.length > 48 ? v.text.slice(0, 45) + "..." : v.text
  const title = v.owner ? `${text}, the owner of .${v.owner}` : text
  const found = result => ({ result, label, at: v.at, end: v.end, title })
  if (v.local && !v.local.id) return found(v.member ? NOT_IN_RUN : notInRunBut(v.local.types))
  const line = state.doc.lineAt(v.from).number
  if (!v.member) {
    if (v.local) return found(fetchValue(`id:${v.local.id}`, "/value", { id: v.local.id }))
    return found(fetchValue(`top:${line}:${v.name}`, "/value", { name: v.name, line, source: state.doc.toString() }))
  }
  const known = statementValue(state, v)
  if (known) return found(known)
  const locals = v.locals.filter(l => l.id).map(l => ({ name: l.name, id: l.id }))
  const key = `eval:${line}:${v.text}:${locals.map(l => `${l.name}=${l.id}`).join(",")}`
  return found(fetchValue(key, "/eval", { text: v.text, line, source: state.doc.toString(), locals }))
}

// Hover intent: an overlay only opens once the mouse rests on a name or the start or end of a line:
// briefly on an element (a name), longer on a statement of one line, longest on one of more
// lines (moving over code to get to a name does not open the statements on the way). Once one
// opened the hover is warm: resting very briefly opens the next one, also after one closed, until
// Escape (or typing), a click outside an overlay, scrolling, or moving far away makes it cold again.
// An overlay closes shortly after the mouse leaves what it shows, unless the mouse moves into it. With Cmd (Ctrl on other systems) down there is no waiting: it opens at once
// and follows the mouse while that stays on what it shows (or close to it on the same line); leaving
// the line closes it, and the next thing hovered opens at once. The mouse goes through it then, so
// moving down hovers the lines below it. Scrolling, typing, clicking or Escape closes it.
const HOVER = {
  rest: 6,      // px the mouse may drift and still count as resting
  // ms of rest before an overlay opens, by what is hovered: cold, and warm (once one opened)
  cold: { element: 300, line: 650, multi: 1100 },
  warm: { element: 50, line: 90, multi: 150 },
  far: 300,     // px from where hovering last happened that makes it cold
  leave: 250,   // ms grace when the mouse leaves what it shows, e.g. to move into the overlay
  gap: 4,       // px between the hovered line and the overlay
  margin: 20,   // px left of the text, over the gutter, that are the start of a line
  edge: 3,      // px of the first and last name of a line that are its start and end
  stick: 14,    // px the mouse may move off what it shows, on its line, with Cmd, and keep the overlay
}
const MAC = /Mac|iP(hone|ad|od)/.test(navigator.platform)
const MOD_KEY = MAC ? "Meta" : "Control"
const isMod = e => MAC ? e.metaKey : e.ctrlKey

const overlays = ViewPlugin.fromClass(class {
  constructor(view) {
    this.view = view
    this.pins = []
    this.hover = null
    this.restTimer = this.hideTimer = null
    this.restPoint = null  // where the mouse started resting
    this.mouse = null      // where the mouse is over the editor (not over an overlay), or null
    this.lastHit = null    // where the mouse last was on what the overlay shows, with Cmd down
    this.mod = false       // Cmd (Ctrl) is down
    this.active = null     // the pinned overlay the mouse is on
    this.refsShown = ""    // the marks of what the overlays show, as last set
    this.warm = false      // an overlay opened since the hover went cold
    this.warmAt = null     // where hovering last happened, while warm
    this.onScroll = () => { this.cancelHover(); if (isEmbed && this.pins.length) this.measure() }
    // an overlay that changes size (its value loads, a node opens) may need another place
    this.resized = new ResizeObserver(() => this.measure())
    // a click outside the overlays makes the hover cold (clicks in the editor do too, see below)
    this.onWindowDown = e => { if (!e.target.closest?.(".overlay")) this.cancelHover() }
    window.addEventListener("mousedown", this.onWindowDown, { capture: true })
    this.onKey = e => {
      if (e.key === MOD_KEY) { this.setMod(true); if (this.mouse) this.follow(this.mouse); return }
      if (!["Shift", "Control", "Alt", "Meta"].includes(e.key)) this.cancelHover()
    }
    this.onKeyUp = e => { if (e.key === MOD_KEY) this.setMod(false) }
    this.onBlur = () => this.setMod(false)
    // with Cmd down the hover overlay closes whenever the mouse is in it, however it got there (a
    // fast move skips the pixels between, and may land outside the text); before the editor sees
    // the move, so it then opens what is under the mouse
    this.onWindowMove = e => {
      if (!this.hover || !isMod(e)) return
      const r = this.hover.dom.getBoundingClientRect()
      if (e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom) {
        this.hideHover()
        this.lastHit = null
      }
    }
    window.addEventListener("mousemove", this.onWindowMove, { capture: true, passive: true })
    view.scrollDOM.addEventListener("scroll", this.onScroll, { passive: true })
    // on the scroller, not the text: part of the gutter is the start of a line too
    this.onMove = e => this.mouseMoved(e)
    this.onLeave = () => this.leaveHover()
    view.scrollDOM.addEventListener("mousemove", this.onMove)
    view.scrollDOM.addEventListener("mouseleave", this.onLeave)
    window.addEventListener("keydown", this.onKey)
    window.addEventListener("keyup", this.onKeyUp)
    window.addEventListener("blur", this.onBlur)
  }

  all() { return this.hover ? [...this.pins, this.hover] : this.pins }

  update(u) {
    if (u.docChanged) {
      docCache.clear()
      for (const o of this.all()) o.anchor = u.changes.mapPos(o.anchor, 1)
    }
    this.sync()
    if (u.docChanged || u.viewportChanged || u.geometryChanged || u.transactions.some(t => t.effects.length)) this.measure()
  }

  // attach every overlay to the current value of its statement; drop those whose statement is gone
  sync() {
    const state = this.view.state
    for (const o of this.all()) {
      if (o.variable) {
        const v = variableResult(state, o)
        if (!v) {
          // a pinned one stays while its name is still there: the run may not have got to it yet (a
          // run answers in parts), or the text does not parse halfway through typing; it shows its
          // last value, dimmed, until a run has it again. Only when the name goes does it close
          const e = o.pinned && o.result && exprAt(state, o.anchor)
          if (e && e.at === o.anchor && e.name === o.variable) {
            o.range = [e.at, e.end]
            o.set(o.result, true, o.title.textContent)
            continue
          }
          o.pinned ? this.close(o) : this.hideHover(); continue
        }
        o.range = [v.at, v.end]
        // while the new value loads, what shows stays as it is, so it does not flicker on a rerun
        const keep = v.result === LOADING && o.result && o.result !== LOADING
        o.set(keep ? o.result : v.result, keep && o.dom.classList.contains("stale"), v.label ? `${v.title} \u00b7 ${v.label}` : v.title)
        continue
      }
      if (o.docName) {
        const e = exprAt(state, o.anchor, true)
        if (!e || e.at !== o.anchor || e.name !== o.docName || docsAt(state, e.at) === null) { o.pinned ? this.close(o) : this.hideHover(); continue }
        o.range = [e.at, e.end]
        o.set(NO_VALUE, false, o.docName)
        continue
      }
      const text = state.doc.lineAt(o.anchor).text.trim()
      const title = text.length > 48 ? text.slice(0, 45) + "..." : text
      if (o.line) {
        if (!text) { o.pinned ? this.close(o) : this.hideHover(); continue }
        o.range = [o.anchor, state.doc.lineAt(o.anchor).to]
        o.set(NO_VALUE, false, title)
        continue
      }
      const s = statementAt(state, o.anchor)
      if (!s) { o.pinned ? this.close(o) : this.hideHover(); continue }
      const own = s.from === o.anchor && s.value.spec.result.trace
      if (own) o.traced = true
      // a value from inside a function or block that the run that shows does not have
      if (o.traced && !own) { o.range = [o.anchor, state.doc.lineAt(o.anchor).to]; o.set(NOT_IN_RUN, false, title); continue }
      o.anchor = s.from
      const first = state.doc.lineAt(s.from) // marked from the start of its line (`if x: foo(x)`)
      o.range = [first.from + /^\s*/.exec(first.text)[0].length, s.to]
      const label = s.value.spec.result.label
      o.set(s.value.spec.result, s.value.spec.stale, label ? `${title} \u00b7 ${label}` : title)
    }
    for (const o of this.all()) {
      o.syncDocs(state)
      o.dom.classList.toggle("only-docs", !!o.docName)
    }
    this.showRefs()
  }

  refresh() { this.sync(); this.measure() }

  setActive(o) {
    this.active = o
    this.showRefs()
  }

  // mark in the code what each overlay shows: the hover one (and the pinned one the mouse is on)
  // highlighted, the other pinned ones underlined. Set by a transaction of its own, after this one
  showRefs() {
    const doc = this.view.state.doc, marks = []
    for (const o of this.all()) {
      if (!o.range || !o.dom.isConnected) continue
      const from = Math.max(0, Math.min(o.range[0], doc.length)), to = Math.max(from, Math.min(o.range[1], doc.length))
      if (to > from) marks.push({ from, to, cls: o === this.hover || o === this.active ? "cm-ref" : "cm-ref-pin" })
    }
    marks.sort((a, b) => a.from - b.from || a.to - b.to)
    const sig = marks.map(m => `${m.from}-${m.to}-${m.cls}`).join(",")
    if (sig === this.refsShown) return
    this.refsShown = sig
    queueMicrotask(() => {
      if (this.refsShown !== sig) return
      this.view.dispatch({ effects: setRefs.of(Decoration.set(marks.map(m => Decoration.mark({ class: m.cls }).range(m.from, m.to)), true)) })
    })
  }

  add(o, anchor) {
    o.anchor = anchor
    // invisible (so not under the mouse) until measure has placed it: an overlay the mouse enters
    // stays where it is, and one shown at its anchor first would cover the line it is for
    o.dom.style.visibility = "hidden"
    ;(isEmbed ? root : this.view.scrollDOM).append(o.dom)
    this.resized.observe(o.dom)
    this.sync()
    this.measure()
  }

  // put o next to mouse point p: below or above the line p is on (measure does it, again whenever
  // it changes size, as its value loads or a drawing comes in, until it is pinned or the mouse is
  // in it). The line is kept in document coordinates, x as the mouse was
  placeAt(o, p) {
    const block = this.view.lineBlockAtHeight(p.y - this.view.documentTop)
    o.place = { x: p.x, top: block.top, bottom: block.bottom }
  }

  // every overlay at its offset (dx, dy) from where its anchor is drawn, so it moves along with
  // the text; one that is placed next to the mouse gets its offset from there: below the hovered
  // line when it fits, else above it when it fits there, else where there is the most room, with
  // its body made short enough to fit; starting a little left of the mouse
  measure() {
    this.view.requestMeasure({
      key: this,
      read: view => {
        const host = isEmbed ? root : view.scrollDOM, box = host.getBoundingClientRect()
        const toX = cx => cx - box.left + host.scrollLeft, toY = cy => cy - box.top + host.scrollTop
        const contentLeft = toX(view.contentDOM.getBoundingClientRect().left)
        // what of the editor shows, in the window
        const shownTop = isEmbed ? 4 : Math.max(box.top, 0) + 4
        const shownBottom = isEmbed ? window.innerHeight - 4 : Math.min(box.bottom, window.innerHeight) - 4
        const maxRight = isEmbed ? toX(window.innerWidth - 8) : host.scrollLeft + host.clientWidth - 8
        return this.all().map(o => {
          const a = o.anchor >= 0 && o.anchor <= view.state.doc.length && view.coordsAtPos(o.anchor, 1)
          if (!a) return null
          const ax = toX(a.left), ay = toY(a.top)
          let bodyMax, up
          if (o.place && o !== this.active) {
            const p = o.place, lineTop = p.top + view.documentTop, lineBottom = p.bottom + view.documentTop
            // the height it would have unconstrained: its body as high as its css allows
            const chrome = o.dom.offsetHeight - o.body.offsetHeight
            const h = chrome + Math.min(o.body.scrollHeight, window.innerHeight * 0.6, 480) // as .overlay-body allows
            const below = shownBottom - lineBottom - HOVER.gap, above = lineTop - HOVER.gap - shownTop
            up = h > below && (h <= above || above > below)
            const room = up ? above : below
            bodyMax = h > room ? Math.max(room - chrome, 3 * view.defaultLineHeight) : null
            const height = bodyMax === null ? h : chrome + bodyMax
            const y = up ? toY(lineTop) - HOVER.gap - height : toY(lineBottom) + HOVER.gap
            const w = o.dom.offsetWidth
            const x = Math.max(contentLeft, Math.min(toX(p.x) - 16, maxRight - w))
            o.dx = x - ax; o.dy = y - ay
          }
          return { o, x: ax + o.dx, y: ay + o.dy, bodyMax, up }
        })
      },
      write: positions => {
        for (const o of this.all()) o.dom.style.display = "none"
        for (const p of positions) {
          if (!p) continue
          p.o.dom.style.display = ""
          p.o.dom.style.visibility = p.o.docName && !p.o.docs ? "hidden" : "" // until its docs loaded
          p.o.dom.style.left = p.x + "px"
          p.o.dom.style.top = p.y + "px"
          if (p.up === undefined) continue
          p.o.body.style.maxHeight = p.bodyMax === null ? "" : p.bodyMax + "px"
          p.o.dom.classList.toggle("up", p.up)
        }
      },
    })
  }

  // Cmd down: the hover overlay lets the mouse through (it only shows); up: it can be moved into
  setMod(on) {
    this.mod = on
    this.hover?.dom.classList.toggle("passthrough", on)
  }

  // pinned it stays where it is and as wide as it is: only the hint goes, and the buttons stay
  // under the mouse (pinning happens on mousedown, the click has to land on the button pressed)
  pin(o) {
    if (o === this.hover) { this.hover = null; clearTimeout(this.hideTimer); this.hideTimer = null }
    o.place = null
    o.dom.style.minWidth = o.dom.getBoundingClientRect().width + "px"
    o.dom.classList.remove("passthrough")
    o.pinned = true
    o.updateHead()
    this.pins.push(o)
    this.measure()
    this.showRefs()
  }

  close(o) {
    o.dom.remove()
    this.resized.unobserve(o.dom)
    this.pins = this.pins.filter(p => p !== o)
    if (this.active === o) this.active = null
    this.showRefs()
  }

  // what is under point p: {key, anchor, variable, docName, line, kind}, or null.
  // - On a name: that variable or member, or only its docs when it has no value of its own (`print`,
  //   `io.File`, a function that did not run). Between names there is nothing.
  // - Before the first name of a line (the indent and part of the margin too) or after its last one
  //   (the value drawn after it too): the statement of the line. Inside a function or block a line
  //   without a value of its own (a statement with a block, the call that ends a function) still is
  //   that line, never the function around it. A continuation line of a multiline statement is that
  //   statement.
  // - On an empty line showing the value of the statement above it (`↳ 42`): that statement.
  hoverTarget(p) {
    // over a run picker or ◎ the mouse is after the button, not the value
    if (document.elementFromPoint(p.x, p.y)?.closest(".runs button")) return null
    const pos = this.view.posAtCoords(p, false)
    if (pos === null) return null
    const state = this.view.state, doc = state.doc, line = doc.lineAt(pos)
    const block = this.view.lineBlockAt(line.from), y = p.y - this.view.documentTop
    if (y < block.top || y > block.bottom) return null // below the last line
    const statement = s => s && this.unpinned({ key: `s:${s.from}`, anchor: s.from, variable: null,
      kind: doc.lineAt(s.from).number === doc.lineAt(s.to).number ? "line" : "multi" })
    const span = this.lineSpan(line)
    if (!span) {
      return this.inMargin(p) && p.x <= this.belowRight(line) ? statement(statementDrawn(state, line)) : null
    }
    const names = this.namesOn(line)
    if (!names.length && /^\s*#/.test(line.text)) return null // only a comment
    const left = names.length ? this.view.coordsAtPos(names[0].at, 1)?.left : Infinity
    const right = names.length ? this.view.coordsAtPos(names.at(-1).end, -1)?.right : -Infinity
    const starts = p.x < left + HOVER.edge, ends = p.x > right - HOVER.edge
    if (!starts && !ends) {
      const e = names.find(n => this.isOver(p, n.at, n.end))
      if (!e) return null
      if (variableAt(state, e.at)) return this.unpinned({ key: `v:${e.at}`, anchor: e.at, variable: e.name, kind: "element" })
      if (docsAt(state, e.at) === null) return null
      return this.unpinned({ key: `d:${e.at}`, anchor: e.at, variable: null, docName: e.name, kind: "element" })
    }
    if (!this.inMargin(p) || p.x > span.right + 2 * this.view.defaultCharacterWidth) return null
    const drawn = statementDrawn(state, line)
    if (drawn) return statement(drawn)
    const around = statementAround(state, line)
    if (around && !inBody(state, around.from, line)) return statement(around) // a continuation line
    // the first on the line, the outermost of those starting there
    let first = null
    state.field(results).between(line.from, line.to, (from, to, value) => {
      if (value.spec.result.after) return
      if (from >= line.from && from <= line.to && (!first || from < first.from || (from === first.from && to > first.to))) first = { from, to, value }
    })
    if (first) return statement(first)
    const at = line.from + /^\s*/.exec(line.text)[0].length
    return this.unpinned({ key: `l:${at}`, anchor: at, variable: null, line: true, kind: "line" })
  }
  isOver(p, from, to) {
    const a = this.view.coordsAtPos(from, 1), b = this.view.coordsAtPos(to, -1)
    return !!a && !!b && p.x >= a.left - 1 && p.x <= b.right + 1 && p.y >= a.top && p.y <= a.bottom
  }
  // right of where the margin starts that belongs to the lines (the rest of the gutter is not)
  inMargin(p) { return p.x >= this.view.contentDOM.getBoundingClientRect().left - HOVER.margin }
  // the names and keywords on line (not in strings or comments), as exprAt gives them
  namesOn(line) {
    const names = []
    for (const m of line.text.matchAll(/[\w$]+/g)) {
      const e = exprAt(this.view.state, line.from + m.index, true)
      if (e && !atoms.has(e.name)) names.push(e)
    }
    return names
  }
  unpinned(target) { return this.pins.some(o => o.key() === target.key) ? null : target }

  // where line is drawn, from its first non-space to the end of what shows after it (its value, the
  // run pickers): {left, right}; null for an empty line
  lineSpan(line) {
    const indent = /^\s*/.exec(line.text)[0].length
    if (indent === line.text.length) return null
    const a = this.view.coordsAtPos(line.from + indent, 1), b = this.view.coordsAtPos(line.to, -1)
    if (!a || !b) return null
    let right = b.right
    const dom = this.lineDom(line)
    if (dom) {
      const r = document.createRange()
      r.selectNodeContents(dom)
      right = Math.max(right, r.getBoundingClientRect().right)
      // the value after it is drawn by CSS (::after), so not measurable: about this wide
      if (dom.classList.contains("live-end")) {
        const em = parseFloat(getComputedStyle(dom).fontSize) || 13
        right += 2.5 * em + ((dom.dataset.value ?? "").length + 3) * this.view.defaultCharacterWidth
      }
    }
    return { left: a.left, right }
  }
  // the right of the value drawn on an empty line below a statement (`↳ 42`)
  belowRight(line) {
    const dom = this.lineDom(line)
    if (!dom) return -Infinity
    return dom.getBoundingClientRect().left + 6 + ((dom.dataset.value ?? "").length + 4) * this.view.defaultCharacterWidth
  }
  lineDom(line) {
    const { node } = this.view.domAtPos(line.from)
    return (node.nodeType === 3 ? node.parentElement : node)?.closest?.(".cm-line") ?? null
  }

  mouseMoved(e) {
    // over an overlay nothing else opens; over the hover overlay it stays open, over a pinned one
    // it closes as when leaving what it shows
    if (e.target.closest?.(".overlay")) {
      this.mouse = null
      clearTimeout(this.restTimer)
      this.restPoint = null
      if (this.hover && this.hover.dom.contains(e.target)) { this.clearHide(); this.warmAt = { x: e.clientX, y: e.clientY } }
      else this.scheduleHide()
      return
    }
    const p = { x: e.clientX, y: e.clientY }
    this.mouse = p
    if (isMod(e) !== this.mod) this.setMod(isMod(e))
    if (this.mod) return this.follow(p)
    const target = this.hoverTarget(p)
    if (this.hover) {
      if (target?.key === this.hover.key()) { this.clearHide(); this.warmAt = p }
      else this.scheduleHide()
    }
    if (this.warm && this.warmAt && Math.hypot(p.x - this.warmAt.x, p.y - this.warmAt.y) > HOVER.far) this.warm = false
    if (this.restPoint && Math.hypot(p.x - this.restPoint.x, p.y - this.restPoint.y) <= HOVER.rest) return
    // moved: wait for the mouse to come to rest here, as long as what is under it asks
    this.restPoint = p
    clearTimeout(this.restTimer)
    if (!target) return
    const wait = (this.warm ? HOVER.warm : HOVER.cold)[target.kind]
    this.restTimer = setTimeout(() => this.rested(p), wait)
  }

  rested(p) {
    const target = this.hoverTarget(p)
    if ((target?.key ?? null) === (this.hover ? this.hover.key() : null)) return
    this.hideHover()
    if (target) this.open(target, p)
  }

  // with Cmd down: show what is under p at once, and move its overlay along with the mouse; a little
  // off it on the same line (not onto something else) the overlay stays, off the line it goes
  follow(p) {
    clearTimeout(this.restTimer)
    this.restPoint = null
    const target = this.hoverTarget(p)
    if (target && this.hover && target.key === this.hover.key()) {
      this.clearHide()
      this.lastHit = p
      this.placeAt(this.hover, p)
      return this.measure()
    }
    const lineOf = q => this.view.lineBlockAtHeight(q.y - this.view.documentTop).from
    const near = this.hover && this.lastHit && Math.abs(p.x - this.lastHit.x) <= HOVER.stick && lineOf(p) === lineOf(this.lastHit)
    if (near && !target) return
    this.hideHover()
    if (!target) return
    this.open(target, p)
    this.lastHit = p
  }

  open(target, p) {
    this.hover = new ValueOverlay(this, false)
    this.hover.variable = target.variable
    this.hover.line = !!target.line
    this.hover.docName = target.docName ?? null
    this.hover.dom.classList.toggle("passthrough", this.mod)
    this.placeAt(this.hover, p)
    this.add(this.hover, target.anchor)
    this.warm = true
    this.warmAt = p
  }

  keepHover(o) {
    if (o !== this.hover) return
    this.clearHide()
    clearTimeout(this.restTimer)
  }
  leaveHover() {
    clearTimeout(this.restTimer)
    this.restPoint = null
    this.mouse = null
    this.scheduleHide()
  }
  // the hover overlay closes shortly, unless the mouse comes back to it (or what it shows)
  scheduleHide() {
    if (!this.hover || this.hideTimer) return
    this.hideTimer = setTimeout(() => { this.hideTimer = null; this.hideHover() }, HOVER.leave)
  }
  clearHide() {
    clearTimeout(this.hideTimer)
    this.hideTimer = null
  }
  hideHover() {
    this.clearHide()
    if (!this.hover) return
    this.hover.dom.remove()
    this.resized.unobserve(this.hover.dom)
    this.hover = null
    this.showRefs()
  }
  // close the hover overlay and go cold: the next one needs the mouse to rest a while again
  cancelHover() {
    clearTimeout(this.restTimer)
    this.restPoint = null
    this.hideHover()
    this.warm = false
  }

  destroy() {
    for (const o of this.all()) o.dom.remove()
    this.resized.disconnect()
    this.view.scrollDOM.removeEventListener("scroll", this.onScroll)
    this.view.scrollDOM.removeEventListener("mousemove", this.onMove)
    this.view.scrollDOM.removeEventListener("mouseleave", this.onLeave)
    window.removeEventListener("keydown", this.onKey)
    window.removeEventListener("keyup", this.onKeyUp)
    window.removeEventListener("blur", this.onBlur)
    window.removeEventListener("mousemove", this.onWindowMove, { capture: true })
    window.removeEventListener("mousedown", this.onWindowDown, { capture: true })
  }
}, {
  eventHandlers: {
    mousedown() { this.cancelHover() },
    wheel() { this.cancelHover() },
  },
})

// ---- completion ----
// Names (`Ha`), members (`m.`, `m["x"].`) and keys (`m["`) come from the server (/complete), which
// looks at the values of the statements above the cursor without running any code. Inside a
// function or block the page sends its locals: the names its bodies define above the cursor, with
// their values from the run that shows (`scopes` keeps where those bodies and names are, through
// edits). Docs (/docs) are loaded once and shown next to the list.

// where the bodies of the last run are (their first character), and the names they define, with
// the id of their value in the run that shows; not drawn, only kept in step with edits
const setScopes = StateEffect.define()
const scopes = StateField.define({
  create: () => Decoration.none,
  update(set, tr) {
    set = set.map(tr.changes)
    for (const e of tr.effects) if (e.is(setScopes)) set = e.value
    return set
  },
})

function scopesFor(state, res) {
  const doc = state.doc, ranges = [], values = new Map() // body id -> name -> value id
  const labels = new Map() // body id -> which run shows
  eachShown(doc, res.traced, (b, tally, run) => {
    if (!run) return
    labels.set(b.id, tally.count > 1 ? `run ${run.n} of ${tally.count}` : "")
    const named = new Map()
    for (const v of [...run.values].sort((x, y) => x.line - y.line || x.col - y.col)) if (v.name) named.set(v.name, v.id)
    values.set(b.id, named)
  })
  // stopped at an error: the locals of a frame are what they were when it threw; in a method, the
  // names of the class around it are the fields of the object it runs on (its this), whatever run
  // of the class shows
  if (stopped) {
    const bodies = new Map((res.traced?.bodies ?? []).map(b => [b.id, b]))
    for (const f of [...stopped.stack].filter(f => f.inFile && f.body !== null && f.n <= stopped.frame).sort((a, b) => a.n - b.n)) {
      const named = values.get(f.body)
      if (named) for (const l of f.locals ?? []) named.set(l.name, l.id)
      if (!f.this?.length) continue
      // a method is a body of the scope around its class (parent 0 at the top), so its class is the
      // innermost class body around where it starts
      let fn = bodies.get(f.body)
      while (fn && bodies.has(fn.parent)) fn = bodies.get(fn.parent)
      if (!fn || fn.line < 1 || fn.line > doc.lines) continue
      const fnAt = Math.min(doc.line(fn.line).from + fn.col, doc.line(fn.line).to)
      let cls = null
      for (const b of bodies.values()) {
        if (!b.cls || b.line < 1 || b.line > doc.lines || b.line >= fn.line) continue
        const bAt = Math.min(doc.line(b.line).from + b.col, doc.line(b.line).to)
        if (encloses(doc, bAt, fnAt) && (!cls || b.line > cls.line)) cls = b
      }
      if (!cls) continue
      if (!values.has(cls.id)) values.set(cls.id, new Map())
      for (const l of f.this) values.get(cls.id).set(l.name, l.id)
      labels.set(cls.id, "this")
    }
  }
  const at = (line, col) => {
    if (line < 1 || line > doc.lines) return -1
    const l = doc.line(line)
    return Math.min(l.from + col, l.to)
  }
  const starts = []
  for (const b of res.traced?.bodies ?? []) {
    const from = at(b.line, b.col)
    if (from < 0 || from >= doc.length) continue
    starts.push(from)
    ranges.push(Decoration.mark({ body: b.id }).range(from, from + 1))
    for (const n of b.names ?? []) {
      const p = at(n.line, n.col)
      if (p < 0 || p >= doc.length) continue
      ranges.push(Decoration.mark({ body: b.id, name: n.name, id: values.get(b.id)?.get(n.name) ?? null, label: labels.get(b.id) ?? null }).range(p, p + 1))
    }
  }
  // a statement that failed before it was traced (a half-typed `v.` does not parse) keeps the
  // bodies and names of its last traced run, so its locals still complete while it is typed
  for (const r of res.results) {
    if (r.status === "ok" || r.from < 1 || r.line < r.from || r.line > doc.lines) continue
    const from = doc.line(r.from).from, to = doc.line(r.line).to
    if (starts.some(p => p >= from && p <= to)) continue
    state.field(scopes).between(from, to, (f, t, d) => { if (f >= from && f <= to) ranges.push(d.range(f, t)) })
  }
  return Decoration.set(ranges, true)
}

// ---- the types names had ----
// A name in a function or block without a value in the run that shows can still have docs and
// completions: seenTypes keeps, for each place a name is defined, a value of each type it had (its id), at
// most MAX_TYPES, the last first: from all runs the server gave, and from runs before. It moves along
// with edits; one whose text was removed and put back (cut and paste, undo) is found again by its
// path, the names of the functions around it. text is its line when it had that value: when the line
// changed since, the server believes the code first (param: a parameter, its value is not on its line)
const MAX_TYPES = 3
const setSeen = StateEffect.define()
const seenTypes = StateField.define({
  create: () => Decoration.none,
  update(set, tr) {
    set = set.map(tr.changes)
    for (const e of tr.effects) if (e.is(setSeen)) set = e.value
    return set
  },
})
let seenByPath = new Map() // path -> {name, types: [{type, id}], text, param}

function seenFor(state, res) {
  const doc = state.doc, byBody = new Map() // body id -> name -> {types, param}
  const collect = tallies => {
    for (const t of tallies ?? []) for (const run of t.runs ?? []) {
      if (!byBody.has(t.body)) byBody.set(t.body, new Map())
      const names = byBody.get(t.body)
      for (const v of run.values) {
        if (!v.name || !v.type || !v.id) continue
        const had = names.get(v.name)?.types ?? []
        names.set(v.name, { types: distinctTypes([{ type: v.type, id: v.id }, ...had]), param: !!v.param })
      }
      collect(run.children)
    }
  }
  collect(res.traced?.runs)
  const old = new Map()
  state.field(seenTypes).between(0, doc.length, (from, to, d) => {
    if (doc.sliceString(from, to) === d.spec.name) old.set(from, d.spec)
  })
  const bodies = new Map((res.traced?.bodies ?? []).map(b => [b.id, b]))
  const pathOf = b => {
    const path = []
    for (; b; b = bodies.get(b.parent)) {
      const head = b.line >= 1 && b.line <= doc.lines ? doc.line(b.line).text : ""
      path.unshift(/^\s*(?:(?:static|local|var|mutable|class)\s+)*([\w$]*)/.exec(head)[1])
    }
    return path.join("/")
  }
  for (const b of bodies.values()) {
    const path = pathOf(b)
    for (const n of b.names ?? []) {
      if (n.line < 1 || n.line > doc.lines) continue
      const line = doc.line(n.line), text = line.text.trim()
      let from = line.from + n.col
      if (doc.sliceString(from, from + n.name.length) !== n.name) continue
      const key = `${path}/${n.name}`, had = old.get(from) ?? seenByPath.get(key), now = byBody.get(b.id)?.get(n.name)
      if (!now && !had) continue
      // seen now: with what it was before, unless the line says something else now
      const spec = !now ? had : { name: n.name, text, param: now.param,
        types: distinctTypes(had && (now.param || had.text === text) ? [...now.types, ...had.types] : now.types) }
      old.set(from, spec)
      seenByPath.delete(key)
      seenByPath.set(key, spec)
    }
  }
  while (seenByPath.size > 1000) seenByPath.delete(seenByPath.keys().next().value)
  return Decoration.set([...old].map(([from, spec]) => Decoration.mark(spec).range(from, from + spec.name.length)), true)
}
const distinctTypes = types => types.filter((t, i) => types.findIndex(o => o.type === t.type) === i).slice(0, MAX_TYPES)

// the ids of all values kept for their type, which the server keeps when it restarts
function seenIds() {
  const ids = new Set()
  for (const s of seenByPath.values()) for (const t of s.types) ids.add(t.id)
  view.state.field(seenTypes).between(0, view.state.doc.length, (from, to, d) => { for (const t of d.spec.types) ids.add(t.id) })
  return [...ids]
}

// whether the body starting at `at` contains pos: on the same line, or every line up to pos is
// indented deeper than the line the body starts on
function encloses(doc, at, pos) {
  const start = doc.lineAt(at), end = doc.lineAt(pos)
  if (start.number === end.number) return true
  const indent = t => /^\s*/.exec(t)[0].length, base = indent(start.text)
  for (let n = start.number + 1; n <= end.number; n++) {
    const text = n === end.number ? end.text.slice(0, pos - end.from) : doc.line(n).text
    if (text.trim() === "") { if (n === end.number && text.length <= base) return false; continue }
    if (indent(text) <= base) return false
  }
  return true
}

// the locals at pos, innermost first: [{name, id, label}]; id is null when the body defining it did
// not run in the run that shows (label is null then), it has seen then, the ids of values it had in
// other runs, their types, line where it is defined, and changed when that line was edited since
function localsAt(state, pos) {
  const doc = state.doc, starts = new Map(), names = []
  state.field(scopes).between(0, pos, (from, to, d) => {
    const s = d.spec
    if (s.name === undefined) starts.set(s.body, from)
    else if (from < pos) names.push({ from, ...s })
  })
  const inside = new Set([...starts].filter(([id, at]) => at < pos && encloses(doc, at, pos)).map(([id]) => id))
  const seen = new Set(), res = []
  names.filter(n => inside.has(n.body))
    .sort((a, b) => starts.get(b.body) - starts.get(a.body) || b.from - a.from)
    .forEach(n => { if (!seen.has(n.name)) { seen.add(n.name); res.push({ name: n.name, id: n.id, label: n.label, at: n.from }) } })
  return res.map(({ at, ...l }) => {
    if (l.id) return l
    const line = doc.lineAt(at)
    let had = null
    state.field(seenTypes).between(at, at, (from, to, d) => { if (from === at && d.spec.name === l.name) had = d.spec })
    return { ...l, line: line.number, seen: had?.types.map(t => t.id) ?? [], types: had?.types.map(t => t.type) ?? [],
      changed: !!had && !had.param && had.text !== line.text.trim() }
  })
}

// where the 'text' that starts at text[i] ends: its closing quote, or text.length if it has none
function closingQuote(text, i) {
  for (i++; i < text.length && text[i] !== "'"; i++) if (text[i] === "\\") i++
  return i
}

// what the text before the cursor (on its line) ends in: in a comment, or in a string (and where
// that string starts)
function lexical(text) {
  for (let i = 0; i < text.length; i++) {
    const ch = text[i]
    if (ch === '"') {
      const start = i
      for (i++; i < text.length && text[i] !== '"'; i++) if (text[i] === "\\") i++
      if (i >= text.length) return { string: start }
    } else if (ch === "'") {
      const start = i
      i = closingQuote(text, i)
      if (i >= text.length) return { string: start }
    }
    else if (ch === "#") {
      if (text[i - 1] !== "(") return { comment: true }
      const close = text.indexOf("#)", i + 1)
      if (close < 0) return { comment: true }
      i = close + 1
    }
  }
  return {}
}

// the expression that ends at text[end]: `m`, `m["x"]`, `io.File("a").readString`, `(a + b)`
function receiverBefore(text, end) {
  let i = end
  while (i > 0) {
    const ch = text[i - 1]
    if (/[\w$@.?]/.test(ch)) { i--; continue }
    if (ch === ")" || ch === "]") {
      let depth = 0, j = i - 1
      for (; j >= 0; j--) {
        const c = text[j]
        if (c === '"') { j = text.lastIndexOf('"', j - 1); if (j < 0) return null }
        else if (c === ")" || c === "]") depth++
        else if ((c === "(" || c === "[") && --depth === 0) break
      }
      if (j < 0) return null
      i = j
      continue
    }
    if (ch === '"') { const j = text.lastIndexOf('"', i - 2); if (j < 0) return null; i = j; continue }
    if (ch === "'") { const j = text.lastIndexOf("'", i - 2); if (j < 0) return null; i = j; continue }
    break
  }
  const receiver = text.slice(i, end)
  return /^[\w$@("'\[{]/.test(receiver) ? receiver : null
}

// the doc index and the options for global names, modules and keywords, loaded once
let loading = null
const loadDocs = () => loading ??= ask("/docs").catch(() => { loading = null; return { docs: {}, globals: [] } })

let docsLoaded = {} // key -> [signature, text]
let globalOptions = []
// the {key, sig, text} of doc: a key of the index, or that already (what the script defines)
const docEntry = doc => typeof doc !== "string" ? doc ?? null
  : docsLoaded[doc] ? { key: doc, sig: docsLoaded[doc][0], text: docsLoaded[doc][1] } : null
const docRows = d => d.text ? [el("div", "cm-doc-sig", d.key + d.sig), el("div", "cm-doc-text", d.text)] : [el("div", "cm-doc-sig", d.key + d.sig)]
function docInfo(doc, detail) {
  return () => {
    const d = docEntry(doc)
    if (!d && !detail) return null
    const box = el("div")
    if (d) box.append(...docRows(d))
    if (detail) box.append(el("div", "cm-doc-value", detail))
    return box
  }
}

async function hotelComplete(ctx) {
  const line = ctx.state.doc.lineAt(ctx.pos)
  const before = line.text.slice(0, ctx.pos - line.from)
  const where = lexical(before)
  if (where.comment) return null
  let req, from, validFor
  const word = /[\w$@]*$/.exec(before)[0]
  if (where.string !== undefined) {
    // a key: m["ke
    const q = where.string
    if (before[q - 1] !== "[") return null
    const receiver = receiverBefore(before, q - 1)
    if (!receiver) return null
    req = { kind: "key", receiver }
    from = line.from + q + 1
    validFor = /^[^"\\$]*$/
  } else {
    if (/^\d/.test(word)) return null // a number, like 1.5
    from = ctx.pos - word.length
    const head = before.slice(0, before.length - word.length)
    if (/[^.]\.$|\?$/.test(head) || head === ".") {
      const receiver = receiverBefore(head, head.length - 1)
      if (!receiver) return null
      if (/^[\d_]+$/.test(receiver) && !ctx.explicit) return null // 1. is usually a number being typed
      req = { kind: "member", receiver }
    } else {
      if (!word && !ctx.explicit) return null
      req = { kind: "name" }
    }
    // names starting with _ are internal: only listed once _ is typed
    const hide = !word.startsWith("_")
    validFor = text => /^[\w$@]*$/.test(text) && !(hide && text.startsWith("_"))
    req.hide = hide
  }
  const abort = new AbortController()
  ctx.addEventListener("abort", () => abort.abort())
  let res
  try {
    const body = { ...req, source: ctx.state.doc.toString(), line: line.number, locals: localsAt(ctx.state, ctx.pos).map(({ types, label, ...l }) => l) }
    let loaded
    ;[res, loaded] = await Promise.all([
      ask("/complete", body, abort.signal),
      loadDocs(),
    ])
    docsLoaded = loaded.docs
    globalOptions = loaded.globals
  } catch (e) {
    return null
  }
  if (ctx.aborted || !res.options) return null
  // the script's names shadow the globals of the same name
  const own = new Set(res.options.map(o => o.label))
  const all = req.kind === "name" ? res.options.concat(globalOptions.filter(o => !own.has(o.label))) : res.options
  const options = all
    .filter(o => !(req.hide && o.label.startsWith("_")))
    .map(o => {
      const sig = docEntry(o.doc)?.sig ?? ""
      const option = { label: o.label, type: o.type, boost: o.boost, detail: o.detail ?? (sig || undefined) }
      if (req.kind === "key") option.apply = o.label.replace(/[\\"$]/g, c => "\\" + c)
      if (o.doc || o.detail) option.info = docInfo(o.doc, o.detail)
      return option
    })
  if (options.length === 0) return null
  return { from, options, validFor }
}

// ---- names: what each name in the code refers to ----
// A pass over the text (not the parser, so it also works while a line is half typed). It finds the
// scopes: the file, the body of every function and block (after `->` or `:`, on its line or on the
// lines indented below it) and every `( )` that is not a call. In each it finds the names defined
// (`x = `, `var x`, `a, var b = `, parameters), and for every other name the scope that defines it:
// the innermost one around it that defines it before it, else one that defines it after it (a
// function using a name defined below it), else it is global (`print`, a module). The fields of a
// class or object (`len = ->` in a class, `{x=1}`, `this.x` parameters) and members (`p.len`,
// `this.x`) are told apart by their name only: `.size` is every `.size` and every field `size`.
// analyzeNames(text) gives [{from, to, name, key, def}] in order; names with the same key are the
// same variable (or member).
const NAME_KEYWORDS = new Set(["if", "unless", "else", "loop", "while", "return", "break", "continue",
  "goto", "throw", "catch", "var", "class", "extend", "super", "this", "and", "or", "xor", "not", "isa",
  "true", "false", "null", "undefined", "assert"])

function nameTokens(text) {
  const toks = [], n = text.length
  const NAME = /[$@A-Za-z_][$@A-Za-z_0-9]*/y, NUM = /0x[0-9a-fA-F_]+|0b[01_]+|\d[\d_]*(\.\d[\d_]*)?/y
  const CHAR = /'(\\.|[^'\\\n])*'/y, OP = /\/\.|==|=|[-+*\/%<>!&|^~]+=?/y
  let i = 0, line = 0
  const modes = [] // "string", or a number: the open parens of a $( ) in a string
  const at = (re, p) => { re.lastIndex = p; return re.exec(text) }
  while (i < n) {
    const ch = text[i]
    const inText = modes.length ? modes[modes.length - 1] : null
    if (inText === "string" || inText === '"""') {
      if (ch === "\\") { i += 2; continue }
      if (ch === "\n") {
        line++
        const close = inText === '"""' && /^[ \t]*"""/.exec(text.slice(i + 1, i + 200))
        if (close) { modes.pop(); i += 1 + close[0].length; continue }
      }
      if (ch === '"' && inText === "string") { modes.pop(); i++; continue }
      if (ch === "$" && text[i + 1] === "$") { i += 2; continue }
      if (ch === "$" && text[i + 1] === "(") {
        toks.push({ t: "open", v: "(", from: i + 1, to: i + 2, line })
        modes.push(0); i += 2; continue
      }
      if (ch === "$") {
        const m = at(NAME, i + 1)
        if (m) { toks.push({ t: "name", v: m[0], from: i + 1, to: i + 1 + m[0].length, line, interp: true }); i += 1 + m[0].length; continue }
      }
      i++; continue
    }
    if (ch === "\n") { line++; i++; continue }
    if (ch === " " || ch === "\t" || ch === "\r") { i++; continue }
    if (text.startsWith("###", i)) { // up to a line starting with ###
      const end = /\n[ \t]*###/g; end.lastIndex = i + 3
      const m = end.exec(text), stop = m ? m.index + m[0].length : n
      for (let j = i; j < stop; j++) if (text[j] === "\n") line++
      i = stop; continue
    }
    if (ch === "(" && text[i + 1] === "#") { // (# inline, nested #)
      let depth = 0
      for (; i < n; i++) {
        if (text[i] === "\n") line++
        if (text[i] === "(" && text[i + 1] === "#") { depth++; i++ }
        else if (text[i] === "#" && text[i + 1] === ")") { i++; if (--depth === 0) { i++; break } }
      }
      continue
    }
    if (ch === "#") { while (i < n && text[i] !== "\n") i++; continue }
    if (text.startsWith('"""', i)) { toks.push({ t: "str", v: '"""', from: i, to: i + 3, line }); modes.push('"""'); i += 3; continue }
    if (text.startsWith("'''", i)) { // a text of several lines without $, up to a line starting with '''
      const q = "'''", end = new RegExp("\\n[ \\t]*" + q, "g"); end.lastIndex = i + 3
      const m = end.exec(text), stop = m ? m.index + m[0].length : n
      toks.push({ t: "str", v: text.slice(i, stop), from: i, to: stop, line })
      for (let j = i; j < stop; j++) if (text[j] === "\n") line++
      i = stop; continue
    }
    if (ch === '"') { toks.push({ t: "str", v: '"', from: i, to: i + 1, line }); modes.push("string"); i++; continue }
    const top = modes.length ? modes[modes.length - 1] : null
    if (ch === "(" || ch === "[" || ch === "{") {
      if (typeof top === "number" && ch === "(") modes[modes.length - 1]++
      const v = ch === "[" && text[i + 1] === "|" ? "[|" : ch
      toks.push({ t: "open", v, from: i, to: i + v.length, line }); i += v.length; continue
    }
    if (ch === "|" && text[i + 1] === "]") { toks.push({ t: "close", v: "|]", from: i, to: i + 2, line }); i += 2; continue }
    if (ch === ")" || ch === "]" || ch === "}") {
      toks.push({ t: "close", v: ch, from: i, to: i + 1, line }); i++
      if (typeof top === "number" && ch === ")") { if (top === 0) modes.pop(); else modes[modes.length - 1] = top - 1 }
      continue
    }
    if (ch === "-" && text[i + 1] === ">") { toks.push({ t: "arrow", v: "->", from: i, to: i + 2, line }); i += 2; continue }
    if (",;:.?".includes(ch)) { toks.push({ t: ch, v: ch, from: i, to: i + 1, line }); i++; continue }
    let m
    if ((m = at(NAME, i))) { toks.push({ t: "name", v: m[0], from: i, to: i + m[0].length, line }); i += m[0].length; continue }
    if ((m = at(NUM, i))) { toks.push({ t: "num", v: m[0], from: i, to: i + m[0].length, line }); i += m[0].length; continue }
    if (ch === "'" && (m = at(CHAR, i))) { toks.push({ t: "str", v: m[0], from: i, to: i + m[0].length, line }); i += m[0].length; continue }
    if ((m = at(OP, i))) { toks.push({ t: "op", v: m[0], from: i, to: i + m[0].length, line }); i += m[0].length; continue }
    i++
  }
  return toks
}

function analyzeNames(text) {
  const toks = nameTokens(text)
  const indents = text.split("\n").map(l => /^[ \t]*/.exec(l)[0].length)
  toks.forEach((t, k) => { t.k = k })
  const isName = t => t && t.t === "name" && t.v[0] !== "@" &&
    (!NAME_KEYWORDS.has(t.v) || (t.v === "class" && toks[t.k + 1]?.t !== "name"))
  const is = (t, type, v) => t && t.t === type && (v === undefined || t.v === v)

  // matching brackets, for guards (`{ c }:`) and defaults (`x(=1)`)
  const match = new Map(), open = []
  toks.forEach((t, i) => {
    if (t.t === "open") open.push(i)
    else if (t.t === "close" && open.length) match.set(open.pop(), i)
  })

  // parameters `a, &b, c(=1), this.d ->` starting at j: {arrow, params: [{i, field}]} or null
  function fargs(j) {
    const params = []
    for (;;) {
      if (is(toks[j], "name", "var") && is(toks[j + 1], "name", "this") && is(toks[j + 2], ".") && toks[j + 3]?.t === "name") { params.push({ i: j + 3, field: true }); j += 4 }
      else if (is(toks[j], "name", "this") && is(toks[j + 1], ".") && toks[j + 2]?.t === "name") { params.push({ i: j + 2, field: true }); j += 3 }
      else if (is(toks[j], "op") && /^(&&?|\*)$/.test(toks[j].v) && isName(toks[j + 1])) { params.push({ i: j + 1 }); j += 2 }
      else if (isName(toks[j])) { params.push({ i: j }); j++ }
      else return null
      while (is(toks[j], "open", "(") && toks[j].from === toks[j - 1].to && (is(toks[j + 1], "op", "=") || toks[j + 1]?.v?.[0] === "@")) {
        if (!match.has(j)) return null
        j = match.get(j) + 1
      }
      if (is(toks[j], "arrow")) return { arrow: j, params }
      if (!is(toks[j], ",")) return null
      j++
    }
  }

  const scopes = [{ parent: -1 }]
  const newScope = parent => { scopes.push({ parent }); return scopes.length - 1 }
  const names = [] // {from, to, name, scope, def, member}
  const add = (t, scope, def, member) => names.push({ from: t.from, to: t.to, name: t.v, scope, def, member })
  // frames: {kind: "body" | "(" | "[" | "{", scope, indent, inline, members, call, guard}
  const stack = [{ kind: "body", scope: 0, indent: -1, inline: false }]
  const top = () => stack[stack.length - 1]
  const done = new Set() // tokens already taken (parameters, names defined)
  const arrows = new Map() // index of -> : the parameters before it
  let start = true // at the start of a statement
  let item = false // at the start of an item in a [ ], a call or { }
  let line = -1

  for (let i = 0; i < toks.length; i++) {
    const t = toks[i], prev = toks[i - 1], next = toks[i + 1]
    if (t.line !== line) {
      // a new line: leave the bodies (and brackets left open) it is not indented into
      line = t.line
      const indent = indents[t.line]
      while (stack.length > 1) {
        const f = top()
        if (f.kind === "body" ? f.indent < indent : (f.indent < indent || t.t === "close")) break
        stack.pop()
      }
      const f = top()
      start = f.kind === "body" || (f.kind === "(" && !f.call)
      item = !start
    }
    const f = top()
    const wasStart = start, wasItem = item
    start = item = false

    if (t.t === "open") {
      const frame = { kind: t.v === "[|" ? "[" : t.v, scope: f.scope, indent: indents[t.line] }
      if (t.v === "(") {
        frame.call = !!prev && prev.to === t.from && (prev.t === "name" || prev.t === "close" || prev.t === "str")
        if (!frame.call) { frame.scope = newScope(f.scope); start = true } else item = true
      } else if (t.v === "{") {
        const close = match.get(i)
        frame.guard = close !== undefined && is(toks[close + 1], ":")
        frame.members = !frame.guard
        // a class: { this.x -> body }, its body defines fields
        frame.classArrow = is(toks[i + 1], "arrow") ? i + 1 : fargs(i + 1)?.arrow
        item = frame.members
      } else item = true
      stack.push(frame)
      continue
    }
    if (t.t === "close") {
      const want = { ")": "(", "]": "[", "|]": "[", "}": "{" }[t.v]
      const at = stack.findLastIndex((s, k) => k > 0 && s.kind === want)
      if (at > 0) stack.length = at
      continue
    }
    if (t.t === "arrow" || t.t === ":") {
      if (t.t === ":" && f.kind === "[" && !is(prev, "close", "}")) continue // a slice xs[1:2]
      const scope = newScope(f.scope)
      for (const p of arrows.get(i) ?? []) add(toks[p.i], scope, true, p.field)
      // a body on the lines below (indented deeper), or starting on this line: then the lines
      // below that start where its first statement starts are part of it too
      const endsLine = !next || next.line !== t.line
      const indent = endsLine ? indents[t.line] : next.from - text.lastIndexOf("\n", next.from - 1) - 2
      stack.push({ kind: "body", scope, indent, members: f.kind === "{" && f.classArrow === i })
      start = true
      continue
    }
    if (t.t === ";") { start = f.kind === "body" || (f.kind === "(" && !f.call); continue }
    if (t.t === ",") { item = f.kind !== "body"; continue }

    if (done.has(i)) continue
    // a member: p.len, o?name
    if (t.t === "name" && (is(prev, ".") || is(prev, "?")) && prev.to === t.from) { if (!NAME_KEYWORDS.has(t.v)) add(t, -1, false, true); continue }
    // parameters, up to the -> they are for
    if ((t.t === "name" && (isName(t) || t.v === "this" || t.v === "var")) || (t.t === "op" && /^(&&?|\*)$/.test(t.v))) {
      const a = fargs(i)
      if (a) {
        if (!arrows.has(a.arrow)) arrows.set(a.arrow, a.params)
        for (const p of a.params) done.add(p.i)
        continue
      }
    }
    if (t.t !== "name") continue
    // names defined: `x = `, `var x`, `a, var b = `, `class name = ` (in a class)
    if (wasStart && (f.kind === "body" || f.kind === "(")) {
      let j = i, defined = []
      if (t.v === "class" && f.members && isName(next)) j = i + 1
      for (;;) {
        if (is(toks[j], "name", "var") && isName(toks[j + 1])) j++
        if (!isName(toks[j])) { defined = null; break }
        defined.push(j++)
        if (is(toks[j], ",")) { j++; continue }
        if (is(toks[j], "op", "=")) break
        if (toks[i].v === "var" && defined.length === 1 && j === i + 2) break // `var x` alone
        defined = null; break
      }
      if (defined) {
        for (const d of defined) { done.add(d); add(toks[d], f.members ? -1 : f.scope, true, !!f.members) }
        continue
      }
    }
    if (!isName(t)) continue
    // an item in a call, list or object: `f(y=2)`, `[a=1]` are not names, `{x=1}` defines a field
    if (wasItem && is(next, "op", "=")) {
      if (f.kind === "{" && f.members) add(t, -1, true, true)
      continue
    }
    add(t, f.scope, false, false)
  }

  // which name each refers to
  const defs = new Map() // scope -> name -> [from]
  for (const n of names) {
    if (!n.def || n.member) continue
    if (!defs.has(n.scope)) defs.set(n.scope, new Map())
    const m = defs.get(n.scope)
    if (!m.has(n.name)) m.set(n.name, [])
    m.get(n.name).push(n.from)
  }
  const resolve = n => {
    if (n.member) return "." + n.name
    if (n.def) return n.scope + ":" + n.name
    for (let s = n.scope; s >= 0; s = scopes[s].parent) if (defs.get(s)?.get(n.name)?.some(p => p < n.from)) return s + ":" + n.name
    for (let s = n.scope; s >= 0; s = scopes[s].parent) if (defs.get(s)?.has(n.name)) return s + ":" + n.name
    return "global:" + n.name
  }
  return names.sort((a, b) => a.from - b.from).map(n => ({ from: n.from, to: n.to, name: n.name, key: resolve(n), def: n.def }))
}

// the names of a document, worked out once per version of it
const namesCache = new WeakMap()
function namesOf(doc) {
  let r = namesCache.get(doc)
  if (!r) { r = analyzeNames(doc.toString()); namesCache.set(doc, r) }
  return r
}
const nameAtPos = (state, pos) => namesOf(state.doc).find(n => n.from <= pos && pos <= n.to) ?? null
const sameName = (state, n) => namesOf(state.doc).filter(m => m.key === n.key)
const keyLabel = n => n.key.startsWith(".") ? n.key : n.name

// all names that are the name the cursor is on are highlighted, where they are defined more so
const nameMarksFor = state => {
  const sel = state.selection.main
  const n = nameAtPos(state, sel.head)
  if (!n || (!sel.empty && (sel.from !== n.from || sel.to !== n.to))) return Decoration.none
  return Decoration.set(sameName(state, n).map(m => Decoration.mark({ class: m.def ? "live-name live-name-def" : "live-name" }).range(m.from, m.to)))
}
const nameMarks = StateField.define({
  create: nameMarksFor,
  update: (d, tr) => tr.docChanged || tr.selection ? nameMarksFor(tr.state) : d,
  provide: f => EditorView.decorations.from(f),
})

// where name n is defined: the last definition above it (a variable defined again, `x = x + 1`),
// else the first; on a definition, the next one (so repeating goes through all of them). A member
// goes to the next field of that name after it
function definitionOf(state, n) {
  const defs = sameName(state, n).filter(m => m.def)
  if (defs.length === 0) return null
  if (n.def || n.key.startsWith(".")) return defs.find(m => m.from > n.from) ?? defs[0]
  return defs.filter(m => m.from < n.from).pop() ?? defs[0]
}
function jumpToDefinition(view, pos) {
  const n = nameAtPos(view.state, pos)
  if (!n) { setStatus("not on a name"); return false }
  const d = definitionOf(view.state, n)
  if (!d) {
    setStatus(n.key.startsWith(".") ? `no field ${n.name} defined in this file` : `${n.name} is not defined in this file`)
    return true
  }
  if (d.from === n.from) setStatus(`${keyLabel(n)} is defined only here`)
  const c = view.coordsAtPos(d.from), box = view.scrollDOM.getBoundingClientRect()
  const visible = c && c.top >= box.top && c.bottom <= box.bottom
  view.dispatch({ selection: EditorSelection.cursor(d.from),
    effects: visible ? [] : [EditorView.scrollIntoView(d.from, { y: "center" })], userEvent: "select" })
  view.focus()
  return true
}
// renaming: all names that are the one at the cursor are selected, so typing replaces them all
// (Escape goes back to one cursor). Only names this file defines; a member is every member and
// field of that name (`.size` also selects `xs.size` of a list)
function selectSameNames(view) {
  const pos = view.state.selection.main.head, n = nameAtPos(view.state, pos)
  if (!n) { setStatus("not on a name"); return true }
  const all = sameName(view.state, n)
  if (!all.some(m => m.def)) { setStatus(`${keyLabel(n)} is not defined in this file, not renaming it`); return true }
  const main = all.findIndex(m => m.from <= pos && pos <= m.to)
  view.dispatch({ selection: EditorSelection.create(all.map(m => EditorSelection.range(m.from, m.to)), main), userEvent: "select" })
  setStatus(`renaming ${all.length}× ${keyLabel(n)}: type the new name, Escape when done`)
  return true
}

// Cmd (Ctrl) down over a name that is defined in this file underlines it, as a link to its
// definition; Cmd-click goes there
const setNameLink = StateEffect.define()
const nameLink = StateField.define({
  create: () => Decoration.none,
  update(d, tr) {
    if (tr.docChanged) d = Decoration.none
    for (const e of tr.effects) if (e.is(setNameLink)) d = e.value
    return d
  },
  provide: f => EditorView.decorations.from(f),
})
const nameUnder = (view, e) => {
  const pos = view.posAtCoords({ x: e.clientX, y: e.clientY }, false)
  if (pos === null) return null
  const n = nameAtPos(view.state, pos)
  if (!n) return null
  const a = view.coordsAtPos(n.from, 1), b = view.coordsAtPos(n.to, -1)
  return a && b && e.clientX >= a.left - 1 && e.clientX <= b.right + 1 ? n : null
}
const nameLinks = ViewPlugin.fromClass(class {
  constructor(view) {
    this.view = view
    this.mouse = null
    this.shown = null
    this.onKey = e => { if (e.key === MOD_KEY) this.check(e.type === "keydown") }
    this.onBlur = () => this.check(false)
    window.addEventListener("keydown", this.onKey)
    window.addEventListener("keyup", this.onKey)
    window.addEventListener("blur", this.onBlur)
  }
  destroy() {
    window.removeEventListener("keydown", this.onKey)
    window.removeEventListener("keyup", this.onKey)
    window.removeEventListener("blur", this.onBlur)
  }
  check(mod) {
    const n = mod && this.mouse ? nameUnder(this.view, this.mouse) : null
    const d = n && definitionOf(this.view.state, n)
    const key = d ? `${n.from}:${n.to}` : null
    if (key === this.shown) return
    this.shown = key
    this.view.dispatch({ effects: setNameLink.of(d ? Decoration.set([Decoration.mark({ class: "live-name-link" }).range(n.from, n.to)]) : Decoration.none) })
  }
}, {
  eventHandlers: {
    mousemove(e) { this.mouse = { clientX: e.clientX, clientY: e.clientY }; this.check(isMod(e)) },
    mouseleave() { this.mouse = null; this.check(false) },
    mousedown(e, view) {
      if (e.button !== 0 || !isMod(e) || e.shiftKey || e.altKey) return false
      const n = nameUnder(view, e)
      if (!n) return false // Cmd-click elsewhere adds a cursor
      e.preventDefault()
      jumpToDefinition(view, n.from)
      return true
    },
  },
})

// Cmd-Up/Down move the lines of the selection (as they are, not indented again), Cmd-I goes to the
// definition of the name at the cursor, Cmd-J joins lines. Cmd-R (rename) is taken on the window,
// so that it never reloads the page, see below
const nameKeys = Prec.highest(keymap.of([
  { key: "Mod-ArrowUp", run: moveLineUp },
  { key: "Mod-ArrowDown", run: moveLineDown },
  { key: "Mod-i", run: view => { lastNav = "definition"; return jumpToDefinition(view, view.state.selection.main.head) || true } },
  { key: "Mod-j", run: joinLines },
]))

// ---- brackets and quotes ----

// the brackets of text: see scanBrackets in edits.js
const OPENS = { ")": "(", "]": "[", "}": "{" }
const scanBrackets = hotelEdits.scanBrackets
// how wrong the brackets and quotes of a line are: the ones not closed, and not opened
const bracketScore = text => { const s = scanBrackets(text); return s.unmatched + s.open.length }

// typing ( [ { or " inserts its closing one too only when that makes the brackets of the line better,
// not when the line already has the one that closes it (`test.foo` -> `test(10).foo` pairs,
// `test"` -> `"test"` does not). Not before a name, number or opening bracket: that is about to be
// wrapped. Typing a closing one over the same one skips it when that is better than inserting it.
// With a selection, it is wrapped
const PAIRS = { "(": ")", "[": "]", "{": "}", '"': '"' }
const VALUE_START = /[\w$@"'(\[{]/
function typeBracket(state, range, ch) {
  const line = state.doc.lineAt(range.head), col = range.head - line.from, text = line.text
  const before = text.slice(0, col), after = text.slice(col)
  if (!range.empty) {
    if (!PAIRS[ch]) return null
    return { changes: [{ from: range.from, insert: ch }, { from: range.to, insert: PAIRS[ch] }],
      range: EditorSelection.range(range.anchor + 1, range.head + 1) }
  }
  const alone = { changes: { from: range.head, insert: ch }, range: EditorSelection.cursor(range.head + 1) }
  const next = after[0] ?? "", prev = before[before.length - 1] ?? ""
  const inString = scanBrackets(before).open.at(-1)?.ch === '"'
  // (a " after it that ends the string it is in starts nothing: `"$(|"` pairs; and a " typed in a
  // string wraps nothing, it splits it: `"hello |world"` gets two, as 4 quotes are better than 3)
  const wraps = inString && (ch === '"' || next === '"') ? false : VALUE_START.test(next)
  const options = []
  if (next === ch && (OPENS[ch] || (ch === '"' && inString)))
    options.push({ score: bracketScore(text), edit: { range: EditorSelection.cursor(range.head + 1) } })
  options.push({ score: bracketScore(before + ch + after), edit: alone })
  if (PAIRS[ch] && !wraps && !(ch === '"' && !inString && /[\w$@]/.test(prev)))
    options.push({ score: bracketScore(before + ch + PAIRS[ch] + after), edit: {
      changes: { from: range.head, insert: ch + PAIRS[ch] }, range: EditorSelection.cursor(range.head + 1) } })
  // the best one; on a tie the first: skipping, then inserting it alone
  return options.reduce((a, b) => b.score < a.score ? b : a).edit
}
const bracketInput = Prec.highest(EditorView.inputHandler.of((view, from, to, text) => {
  if (text.length !== 1 || !(PAIRS[text] || OPENS[text] || text === "'") || view.composing || view.state.readOnly) return false
  const sel = view.state.selection.main
  if (from !== sel.from || to !== sel.to) return false
  const changes = view.state.changeByRange(range => typeBracket(view.state, range, text) ?? {
    changes: { from: range.from, to: range.to, insert: text }, range: EditorSelection.cursor(range.from + 1) })
  view.dispatch(changes, { scrollIntoView: true, userEvent: "input.type" })
  return true
}))

// Cmd-J joins the line with the next one that is not empty (or the lines of the selection), with
// what fits between them: nothing after an opening bracket or before a closing one or a `.`, a
// space in an expression that goes on, else, as when they were separate lines, `, ` between the
// elements of a list or the arguments of a call, `; ` between statements. Line comments go to the
// end, joined into one
function joinSeparator(left, right, deeper, inside) {
  if (/^([)\]},;]|\.(?!\d))/.test(right) || /[(\[{.]$/.test(left)) return ""
  if (/([-+*\/%<>=!&|^~,;:?]|\b(and|or|xor|not|isa))$/.test(left)) return " "
  if (/^([+*\/%<>=&|^?:]|(and|or|xor|isa|else)\b)/.test(right)) return " "
  if (inside?.ch === '"') return " "
  // in brackets lines are elements, whatever their indent; unless the brackets hold a block
  // (`f(xs.map: x ->` ...), then they are statements
  if (inside && !/->|:\s*\n/.test(inside.text)) return ", "
  // a line indented deeper goes on with the statement above it
  return deeper ? " " : "; "
}
const indentOf = text => /^\s*/.exec(text)[0]
function joinLines(view) {
  const { state } = view, doc = state.doc
  const nextFilled = n => { while (n <= doc.lines && !doc.line(n).text.trim()) n++; return n <= doc.lines ? n : null }
  const changes = [], cursors = []
  let done = 0 // the last line joined, to not join lines twice for cursors on the same lines
  for (const range of state.selection.ranges) {
    const first = doc.lineAt(range.from).number
    if (first <= done) continue
    let last = range.empty ? null : doc.lineAt(range.to).number
    if (last === first) last = null
    // where the statement the line is in starts: the last line above it that is not indented
    let start = first
    while (start > 1 && (indentOf(doc.line(start).text).length > 0 || !doc.line(start).text.trim()) && first - start < 1000) start--
    const prefix = doc.sliceString(doc.line(start).from, doc.line(first).from)
    const firstText = doc.line(first).text
    const indent = indentOf(firstText)
    let leftIndent = indent.length // of the line joined last
    const split = t => { const c = scanBrackets(t).comment; return c < 0 ? [t, ""] : [t.slice(0, c), t.slice(c)] }
    let [code, comment] = split(firstText)
    code = code.trim(); comment = comment.trim()
    let at = indent.length + code.length, n = first, joined = 0
    for (;;) {
      const r = nextFilled(n + 1)
      if (r === null || (last !== null && r > last && joined > 0)) break
      if (last === null && joined > 0) break
      const rightText = doc.line(r).text
      let [rc, rcom] = split(rightText)
      rc = rc.trim(); rcom = rcom.trim()
      let sep = ""
      if (code && rc) {
        const s = scanBrackets(prefix + indent + code)
        const top = s.open.at(-1)
        const inside = top && { ch: top.ch, text: (prefix + indent + code).slice(top.at) }
        sep = joinSeparator(code, rc, indentOf(rightText).length > leftIndent, inside)
      }
      if (rc) { at = indent.length + code.length + sep.length; code = code + sep + rc }
      if (rcom && comment) {
        if (!rc) at = indent.length + code.length + (code ? 1 : 0) + comment.length + 1
        comment = comment + " " + rcom.replace(/^\(?#+\s*/, "")
      } else if (rcom) comment = rcom
      leftIndent = indentOf(rightText).length
      n = r; joined++
    }
    if (!joined) continue
    const insert = indent + code + (comment ? (code ? " " : "") + comment : "")
    changes.push({ from: doc.line(first).from, to: doc.line(n).to, insert })
    cursors.push({ from: doc.line(first).from, at })
    done = n
  }
  if (!changes.length) return true
  const set = state.changes(changes)
  view.dispatch({ changes: set, selection: EditorSelection.create(cursors.map(c => EditorSelection.cursor(set.mapPos(c.from, -1) + c.at))),
    scrollIntoView: true, userEvent: "input.join" })
  return true
}

// ---- the editor ----

// Tab inserts spaces up to the next multiple of 4 (or indents the selected lines), Shift-Tab
// dedents; without this the browser moves focus out of the editor
const INDENT = 4
const tabKeys = Prec.high(keymap.of([
  { key: "Tab", run: acceptCompletion }, // with the completion list open, Tab takes the selected one
  { key: "Tab", run: view => {
    if (view.state.selection.ranges.some(r => !r.empty)) return indentMore(view)
    view.dispatch(view.state.changeByRange(range => {
      const column = range.head - view.state.doc.lineAt(range.head).from
      const spaces = " ".repeat(INDENT - column % INDENT)
      return { changes: { from: range.head, insert: spaces }, range: EditorSelection.cursor(range.head + spaces.length) }
    }), { scrollIntoView: true, userEvent: "input" })
    return true
  } },
  { key: "Shift-Tab", run: indentLess },
]))
// Enter indents the new line: one step more after a line that ends in `:` or `->` (comments
// aside) or in an opening bracket, and on the first line break in a bracket opened on that line
// (`xs = [1, 2,`); a `(` that is no call with something after it lines up with that (`v = (catch:
// e -> 0` then `risky())`). Before a closing bracket it is the indentation of the line that opened
// it; otherwise the line keeps the indentation of the one above. Strings and comments do not count
function hotelIndent(cx, pos) {
  const doc = cx.state.doc
  let before, after
  if (cx.simulatedBreak === pos) { before = doc.sliceString(0, pos); after = cx.textAfterPos(pos) }
  else { // indenting a line that is there (pos at its start)
    const line = doc.lineAt(pos)
    if (line.number === 1) return 0
    before = doc.sliceString(0, line.from - 1); after = line.text.trimStart()
  }
  const lines = before.split("\n"), last = lines.length - 1
  const indentOf = n => /^ */.exec(lines[n])[0].length
  const indent = indentOf(last)
  const toks = nameTokens(before)
  const open = [] // the brackets left open: their token and its index
  toks.forEach((t, k) => {
    if (t.t === "open") open.push(k)
    else if (t.t === "close") open.pop()
  })
  const top = open.length ? toks[open.at(-1)] : null
  if (top && /^(\)|\]|\}|\|\])/.test(after)) return indentOf(top.line)
  const t = toks.at(-1)
  if (!t || t.line !== last) return indent // an empty line, or only a comment
  if (t.t === ":" || t.t === "arrow" || t.t === "open") return indent + INDENT
  if (top && top.line === last) {
    const k = open.at(-1), prev = toks[k - 1], next = toks[k + 1]
    const call = prev && prev.to === top.from && (prev.t === "name" || prev.t === "close" || prev.t === "str")
    if (top.v === "(" && !call && next) return next.from - (before.lastIndexOf("\n", next.from - 1) + 1)
    return indent + INDENT
  }
  return indent
}

// only Tab takes a completion: Enter at the end of a line means a new line, also when the list is
// open (or just popped open), so it closes the list and goes on as Enter (ahead of the completion
// keymap of basicSetup, which takes the selected one on Enter)
const enterKeys = Prec.highest(keymap.of([
  // run now, from what was edited; what the script read before stays (Re-run reads again)
  { key: "Mod-Enter", run: () => { if (isPage) runNow(); return isPage } },
  { key: "Enter", run: view => { closeCompletion(view); return false } },
]))

const modKey = k => MAC ? "⌘" + k : "Ctrl-" + k

// ---- the open files ----
// The page has several files open and shows one (current). A doc: {path in the store, or null for a text that is not
// in there (the scratch file, a demo); vm: its path as scripts see it; name; state: the EditorState, while another
// file shows; scroll; saved: the text as saved; version: of that, see files.js; eol; plain: no hotel code, it does
// not run; mode, chosen: when it runs, see below}
const loaded = await ask("/source")
// where the files are: those of tl --editor; for the browser build, the directory this page is in, when that
// supports WebDAV; or null, and then there is no list of files and nothing to save to
const store = !isPage || DEMO ? null
  : wasm ? await hotelFiles.findDav(new URL(".", location.href).href)
    : loaded.files ? hotelFiles.server(post, loaded.files) : null
const { join, dirOf, nameOf } = hotelFiles
const vmPathOf = p => `${store.vmRoot}/${p}`
const mount = () => { if (store && wasm) wasm.mount(store.vmRoot, { list: store.list, read: store.readBytes }) }
mount()

const isHotel = name => /\.(tl|tlg)$/.test(name) || !/\./.test(name)
function newDoc(props, text) {
  return { path: null, state: null, scroll: null, version: null, eol: "\n", mode: null, chosen: false, stale: false, plain: false,
    saved: Text.of(text.split(/\r\n?|\n/)), ...props }
}
const firstDoc = newDoc({ vm: loaded.path, name: loaded.file ? nameOf(loaded.file) : "scratch" }, loaded.source)
let current = firstDoc
const docs = [firstDoc] // in the order they were opened
const textNow = d => d === current ? view.state.doc : d.state?.doc ?? d.saved
const isDirty = d => !!d.path && (d.version === null || !textNow(d).eq(d.saved))
const isScratch = d => !d.path && d.vm === (loaded.scratchPath ?? SCRATCH_PATH)

// ---- when the script runs ----
// auto: as it opens and on every edit. tests: then only its tests run (see $tests in server.tl). manual: only when
// asked. A file with tests starts in tests, any other in auto. Nobody asked for those runs, so they may not change
// anything outside the script (server.tl stops one that is about to, `auto` in the request); then all it did is
// undone and the file goes to manual. A mode the user chose stays (kept in this browser), and is not stopped so; the
// scratch file always is auto
const MODES = { auto: "Auto", tests: "Tests", manual: "Manual" }
const MODE_KEPT = "tleditor-mode:"
const hasTests = doc => { for (const l of doc.iterLines()) if (/^test(\s*\(|\s+["'])/.test(l)) return true; return false }
function startMode(d) {
  if (d.mode) return
  let kept = null
  if (isPage && d.path) try { kept = localStorage.getItem(MODE_KEPT + d.vm) } catch (e) {}
  if (MODES[kept]) { d.mode = kept; d.chosen = true }
  else if (!d.path) { d.mode = "auto"; d.chosen = true }
  else d.mode = hasTests(textNow(d)) ? "tests" : "auto"
}
let asked = false // the last run was started by the user, not by opening or editing
function setMode(mode) {
  if (current.plain) return
  current.mode = mode; current.chosen = true
  if (current.path) try { localStorage.setItem(MODE_KEPT + current.vm, mode) } catch (e) {}
  showMode()
  if (mode === "manual") { clearTimeout(editTimer); setStatus(`runs only on Re-run or ${modKey("Enter")}`) }
  else { setStatus(""); run("all") }
}
// a run that was about to change something outside: nothing ran, and nothing will until asked
function stoppedOutside(o) {
  clearTimeout(editTimer)
  current.mode = "manual"; current.chosen = false
  clearResults("not run")
  showMode()
  setStatus(`not run: ${o.line ? `line ${o.line}` : "it"} would ${o.what}. Now in manual: ${modKey("Enter")} runs it`, { sticky: true, kind: "note" })
}
function clearResults(stats) {
  const res = { results: [], total: 0, traced: { bodies: [], runs: [], prints: [] }, names: [] }
  shown = null; paused = null; stopped = null; focused = null; stepping = false
  valueCache.clear(); docCache.clear()
  root.classList.remove("paused")
  view.dispatch({ effects: [setResults.of(Decoration.none), setRunWidgets.of(runWidgetsFor(view.state, res)), setSeen.of(Decoration.none),
    setScopes.of(Decoration.none), setCached.of(cachedFor(view.state, res)), setNotRun.of(Decoration.none), setParseErrors.of(Decoration.none), ...stopEffects(view.state)] })
  showCached(); showStopBar(); renderShowPanel(res)
  showStats(stats)
}
// what a run says about the open files (see run)
function runExtra(mode) {
  if (!isPage) return {}
  const unsaved = {}
  for (const d of docs) if (d !== current && isDirty(d)) unsaved[d.vm] = textNow(d).toString()
  return { path: current.vm, unsaved, tests: current.mode === "tests", auto: !asked && !current.chosen }
}
// a task that a run left behind can still be stopped later: look for a while
let outsideTimer = null
function watchOutside(n = 0) {
  clearTimeout(outsideTimer)
  const d = current, seq = latest
  if (n < 20) outsideTimer = setTimeout(async () => {
    const o = (await post("/outside", {}).catch(() => null))?.outside
    if (d !== current || seq !== latest) return
    if (o) stoppedOutside({ what: o, line: null })
    else watchOutside(n + 1)
  }, 500)
}
// the button that says when it runs, before Re-run
const modeEl = isPage ? el("select", "hotel-mode") : null
if (modeEl) {
  modeEl.title = "when the script runs: Auto on every edit, Tests only the tests on every edit, Manual when you ask"
  for (const [value, text] of Object.entries(MODES)) { const o = el("option", "", text); o.value = value; modeEl.append(o) }
  modeEl.onchange = () => { setMode(modeEl.value); view.focus() }
  restartEl?.before(modeEl)
}
function showMode() {
  if (!modeEl) return
  modeEl.value = current.mode ?? "auto"
  modeEl.hidden = current.plain
  if (restartEl) restartEl.hidden = current.plain
}

// ---- what this browser keeps ----
// What is typed and not saved is kept in the browser, under `tleditor:<path as scripts see it>`, with when
// (`:time`) and the version it changes (`:version`), to get it back after closing without saving: opening the file
// shows it again. The scratch file is always kept, in the browser build that is all there is. A minute after
// starting, what was kept more than a month ago is removed
const KEPT = "tleditor:", KEPT_DAYS = 30
const keptKey = d => KEPT + (store && wasm && d.path ? location.pathname + ":" : "") + d.vm
function forget(d) { for (const end of ["", ":time", ":version"]) localStorage.removeItem(keptKey(d) + end) }
function keep(d = current) {
  if (!isPage && !opts.storageKey) return
  try {
    if (!isPage) { localStorage.setItem(opts.storageKey, view.state.doc.toString()); return }
    if (d.path && !isDirty(d)) { forget(d); return }
    localStorage.setItem(keptKey(d), textNow(d).toString())
    localStorage.setItem(keptKey(d) + ":time", new Date().toISOString())
    if (d.path) localStorage.setItem(keptKey(d) + ":version", d.version ?? "")
    // (saved to its file as it runs)
    else if (isScratch(d) && d.mode === "manual" && !wasm) post("/scratch", { source: textNow(d).toString() }).catch(() => {})
  } catch (e) { /* storage full or off: only the file keeps it */ }
}
let keepTimer = null
const keepSoon = () => { clearTimeout(keepTimer); keepTimer = setTimeout(keep, 300) }
function pruneKept() {
  const old = Date.now() - KEPT_DAYS * 24 * 3600 * 1000
  for (const key of Object.keys(localStorage)) {
    if (!key.startsWith(KEPT) || /:(time|version)$/.test(key)) continue
    const at = Date.parse(localStorage.getItem(key + ":time"))
    if (!(at >= old)) for (const end of ["", ":time", ":version"]) localStorage.removeItem(key + end)
  }
}
// the text kept for d that is not in its file, or null; d gets the version that text changes, so saving it over a
// file that changed since says so
function takeKept(d) {
  let kept = null
  try { kept = localStorage.getItem(keptKey(d)) } catch (e) {}
  if (kept === null) return null
  if (kept === d.saved.toString()) { forget(d); return null }
  const at = new Date(localStorage.getItem(keptKey(d) + ":time") ?? 0), version = localStorage.getItem(keptKey(d) + ":version")
  const other = version !== null && version !== (d.version ?? "")
  if (other) d.version = version || null
  setStatus(`${d.name} has your unsaved edits of ${at.toLocaleString()}${other ? ", the file changed since" : ""}; Revert goes back to the file`, { kind: "note", ms: 15000 })
  return kept
}

// closing or reloading the page with unsaved changes to a file asks first (the scratch file is
// saved as you type). Browsers only allow their own question here: leave (discard) or stay (to save)
if (isPage) onWin("beforeunload", e => {
  keep()
  if (!docs.some(isDirty)) return
  for (const d of docs) if (isDirty(d)) keep(d)
  if (!leaving) { e.preventDefault(); e.returnValue = "" }
})
let leaving = false // the page reloads itself, what is not saved is kept

function showFile() {
  if (resetButton) resetButton.disabled = view.state.doc.toString() === initialSource
  if (!isPage) return
  const d = current, dirty = isDirty(d)
  // the name only, the path is in its title (a long one would push the name out of view)
  if (fileEl) {
    fileEl.textContent = d.name + (dirty ? " \u2022" : "")
    fileEl.title = d.path ?? (isScratch(d) && !wasm ? "not saved to a file yet, it is kept in ~/.tlscratch.tl" : "kept in this browser")
  }
  if (saveButton) saveButton.textContent = d.path ? "Save" : "Save as\u2026"
  document.title = `${d.path ?? d.name} \u2013 hotel`
  if (dirty !== d.shownDirty) { d.shownDirty = dirty; showFiles() }
}

// a question over the page: with value (a text) an input to change it. Gives the text (true without one), or null
function question(title, { value = null, ok = "OK", select } = {}) {
  return new Promise(resolve => {
    const box = el("form", "hotel-palette hotel-ask"), input = value === null ? null : el("input")
    const buttons = el("div", "ask-buttons"), no = el("button", "", "Cancel"), yes = el("button", "ask-ok", ok)
    no.type = "button"
    buttons.append(no, yes)
    box.append(el("div", "ask-title", title), ...input ? [input] : [], buttons)
    document.body.append(box)
    const done = v => { box.remove(); view.focus(); resolve(v) }
    box.onsubmit = e => { e.preventDefault(); done(input ? input.value.trim() || null : true) }
    no.onclick = () => done(null)
    box.addEventListener("keydown", e => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); done(null) } })
    if (input) {
      input.value = value; input.spellcheck = false; input.setAttribute("aria-label", title)
      input.focus()
      const at = value.lastIndexOf("/") + 1, dot = value.lastIndexOf(".")
      input.setSelectionRange(select === "end" ? value.length : at, dot > at ? dot : value.length)
    } else yes.focus()
  })
}
// does something with files, and says it when that fails
async function trying(what, work) {
  try { return await work() }
  catch (e) { setStatus(`${what}: ${e.message ?? e}`, { kind: "bad", sticky: true }); return undefined }
}

const cleanPath = p => p.split("/").map(s => s.trim()).filter(s => s && s !== ".").join("/")
const toFile = d => { const t = textNow(d).toString(); return d.eol === "\n" ? t : t.replace(/\n/g, d.eol) }

// save d; true when it is
async function saveDoc(d, force = false) {
  const text = textNow(d)
  const res = await trying(`${d.name} is not saved`, () => store.write(d.path, toFile(d), d.version, force))
  if (!res) return false
  if (res.conflict) {
    const how = await question(`${d.path} ${d.version === null ? "exists already" : "was changed by something else since you opened it"}. Replace that by what is here?`, { ok: "Replace" })
    return how ? saveDoc(d, true) : false
  }
  const had = d.version
  d.saved = text; d.version = res.version; d.stale = false
  if (wasm) wasm.putFile(d.vm, toFile(d))
  keep(d)
  if (had === null) listAgain(dirOf(d.path))
  // it can have its first test now, or no longer any
  if (!d.chosen && d.mode !== "manual" && !d.plain) {
    const mode = hasTests(text) ? "tests" : "auto"
    if (mode !== d.mode) { d.mode = mode; if (d === current) { showMode(); run("all") } }
  }
  showFile(); showFiles()
  return true
}
async function save() {
  if (isEmbed) {
    if (opts.storageKey) { keep(); setStatus("kept in this browser") }
    else setStatus("edits run live automatically")
    return
  }
  if (!store) { keep(); setStatus("kept in this browser"); return }
  if (!current.path) return saveAs()
  const d = current
  if (await saveDoc(d)) setStatus(`saved ${d.path}`)
}
async function saveAll() {
  let n = 0
  for (const d of docs.filter(isDirty)) { if (!await saveDoc(d)) return; n++ }
  setStatus(n ? `saved ${n} file${n === 1 ? "" : "s"}` : "all files are saved")
}
async function saveAs() {
  const from = current
  let path = await question(`Save as, in ${store.name}`, { value: from.path ?? join(newDir(), "script.tl") })
  if (!path || !(path = cleanPath(path))) return
  if (path === from.path) return save()
  const open = docs.find(d => d.path === path)
  if (open) { setStatus(`${path} is open already, save there or close it`, { kind: "bad" }); return }
  const d = newDoc({ path, vm: vmPathOf(path), name: nameOf(path), eol: from.eol, plain: !isHotel(path) }, "")
  d.saved = view.state.doc
  if (!await saveDoc(d)) return
  docs.push(d)
  showDoc(d)
  setStatus(`saved ${path}`)
}
// back to the file as it is now, dropping what was not saved
async function revert(d = current) {
  if (!d.path) return
  const res = await trying(`cannot revert ${d.name}`, () => store.read(d.path))
  if (!res) return
  if (res.text === undefined) { setStatus(`${d.path} ${res.missing ? "is no longer there" : `is ${res.binary}`}`, { kind: "bad" }); return }
  takeText(d, res)
  setStatus(`${d.path} as it was saved`)
}
// d gets the text of its file (undo still goes back)
function takeText(d, res) {
  const now = textNow(d), text = Text.of(res.text.split(/\r\n?|\n/))
  d.saved = text; d.version = res.version; d.stale = false
  if (!now.eq(text)) {
    // only what differs, so the cursor and the values above and below stay
    const a = now.toString(), b = text.toString()
    let from = 0, end = 0
    while (from < a.length && from < b.length && a[from] === b[from]) from++
    while (end < a.length - from && end < b.length - from && a[a.length - 1 - end] === b[b.length - 1 - end]) end++
    const changes = { from, to: a.length - end, insert: b.slice(from, b.length - end) }
    if (d === current) view.dispatch({ changes })
    else if (d.state) d.state = d.state.update({ changes }).state
  }
  if (wasm) wasm.putFile(d.vm, res.text)
  keep(d)
  showFile(); showFiles()
}
function download() {
  const a = el("a")
  a.href = URL.createObjectURL(new Blob([toFile(current)], { type: "text/plain" }))
  a.download = /\./.test(current.name) ? current.name : current.name + ".tl"
  a.click()
  setTimeout(() => URL.revokeObjectURL(a.href), 10000)
}

// ---- opening and showing files ----
async function openFile(path) {
  let d = docs.find(d => d.path === path)
  if (!d) {
    const res = await trying(`cannot open ${path}`, () => store.read(path))
    if (!res) return false
    if (res.binary) { setStatus(`${path}: ${res.binary}`, { kind: "note" }); return false }
    d = docs.find(d => d.path === path) // clicked twice
    if (!d) {
      if (res.missing) { setStatus(`${path} is not there`, { kind: "bad" }); return false }
      d = newDoc({ path, vm: vmPathOf(path), name: nameOf(path), version: res.version, plain: !isHotel(path),
        eol: /\r\n/.test(res.text) && !/(^|[^\r])\n/.test(res.text) ? "\r\n" : "\n" }, res.text)
      docs.push(d)
    }
  }
  showDoc(d)
  return true
}
const stateFor = d => {
  const kept = d.path ? takeKept(d) : null
  return EditorState.create({ doc: kept ?? d.saved, extensions: d.plain ? plainExtensions : hotelExtensions })
}
function showDoc(d) {
  if (d === current) { view.focus(); return }
  clearTimeout(editTimer); clearTimeout(outsideTimer); clearTimeout(heldTimer)
  if (docs.includes(current)) {
    keep()
    // (its values are those of a run that is over once another file runs)
    clearResults("")
    current.state = view.state
    current.scroll = view.scrollSnapshot()
  }
  latest++ // what the runs of the other file answer is not for this one
  setStatus("")
  current = d
  heldLine = 0; asked = false
  seenByPath = new Map()
  view.setState(d.state ?? stateFor(d))
  d.state = null
  if (d.scroll) view.dispatch({ effects: d.scroll })
  setCodeCh()
  startMode(d)
  showMode(); showFile(); showFiles()
  if (store) history.replaceState(null, "", d.path ? "#" + d.path.split("/").map(encodeURIComponent).join("/") : location.pathname + location.search)
  startDoc()
  view.focus()
}
// run it as it shows, if it does that by itself
function startDoc() {
  if (current.plain) { showStats(""); return }
  if (current.mode !== "manual") { run("all"); return }
  showStats("not run")
  // what the server knows the names of the script by is of this file from now on
  post("/run", { source: "", switch: true, mode: "all", path: current.vm }).catch(() => {})
}
async function closeDoc(d) {
  if (isDirty(d) && !await question(`Close ${d.name} without saving?`, { ok: "Close" })) return
  if (d.path) try { forget(d) } catch (e) {}
  const at = docs.indexOf(d)
  docs.splice(at, 1)
  if (d === current) showDoc(docs[Math.max(0, at - 1)])
  showFiles()
}
// text of the scratch file this browser kept that is not in it: the server was gone while it was typed, or the file
// was changed elsewhere since (then this is older), so it asks
async function offerKept(d) {
  let kept = null, at = null
  try { kept = localStorage.getItem(keptKey(d)); at = new Date(localStorage.getItem(keptKey(d) + ":time") ?? 0) } catch (e) {}
  if (kept === null || kept === d.saved.toString() || current !== d) return
  if (await question(`This browser kept another text of the scratch file, of ${at.toLocaleString()}. Replace the scratch file by that?`, { ok: "Replace" }))
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: kept } })
  else forget(d)
}

// files changed by something else (an editor, git): one without unsaved edits shows the new text, any other is marked,
// and saving it asks
let checking = false
async function checkFiles() {
  const open = docs.filter(d => d.path && d.version !== null)
  if (checking || document.hidden || !open.length) return
  checking = true
  try {
    const before = open.map(d => d.version), now = await store.versions(open.map(d => d.path))
    let changed = false
    for (const [i, d] of open.entries()) {
      if (d.version !== before[i] || now[i] === before[i]) continue // the same, or saved meanwhile
      if (now[i] === null) {
        d.version = null
        setStatus(`${d.path} was deleted, saving makes it again`, { kind: "bad", ms: 15000 })
      } else if (isDirty(d)) {
        if (!d.stale) setStatus(`${d.path} was changed by something else, and has unsaved edits here`, { kind: "bad", ms: 15000 })
        d.stale = true
      } else {
        const res = await store.read(d.path)
        if (res.text !== undefined && !isDirty(d)) { takeText(d, res); changed ||= d !== current }
      }
      showFile(); showFiles()
    }
    // the script can use a file that changed
    if (changed && !current.plain && current.mode !== "manual") run("all")
  } catch (e) { /* not reachable now */ }
  checking = false
}
if (store) {
  const timer = setInterval(checkFiles, wasm ? 10000 : 2000)
  cleanups.push(() => clearInterval(timer))
  onWin("focus", () => { checkFiles(); if (!filesEl.hidden) listAgain() })
}

// ---- the list of files ----
// at the left: the open files, and below them those in the store, a directory at a time
const FILES_KEPT = "tleditor-files:"
const SKIPPED = name => /^(\.git|\.hg|\.svn|node_modules|target)$/.test(name)
const filesEl = el("aside", "hotel-files"), filesButton = el("button", "hotel-files-button", "Files")
const names = new Map() // directory -> its entries
const opened = new Set([""]) // directories that show what is in them
filesEl.hidden = true
if (store) {
  // (the page has the editor in its body; the files go next to it)
  const main = el("div", "hotel-main")
  root.before(main)
  main.append(filesEl, root)
  filesButton.title = `the files in ${store.name} (${modKey("B")})`
  filesButton.onmousedown = e => e.preventDefault()
  filesButton.onclick = () => toggleFiles()
  document.querySelector(".hotel-page header")?.prepend(filesButton)
}
function toggleFiles(on = filesEl.hidden, remember = true) {
  filesEl.hidden = !on
  filesButton.classList.toggle("on", on)
  if (remember) try { localStorage.setItem(FILES_KEPT + location.pathname, on ? "open" : "closed") } catch (e) {}
  if (on) { showFiles(); listAgain() }
}
// list a directory again, or all that show
async function listAgain(dir) {
  if (!store) return
  allFiles = null
  if (filesEl.hidden) return
  const dirs = dir === undefined ? [...opened] : [dir]
  await Promise.all(dirs.map(async d => {
    try { names.set(d, await store.list(d)) }
    catch (e) {
      names.delete(d)
      if (d) opened.delete(d)
      else setStatus(`cannot list the files: ${e.message ?? e}`, { kind: "bad" })
    }
  }))
  showFiles()
}
// where a new file goes: next to the one that shows
const newDir = () => current.path ? dirOf(current.path) : ""
function fileRow(cls, depth, name, click, buttons = []) {
  const row = el("div", "file-row " + cls), text = el("button", "file-name", name)
  text.style.paddingLeft = `${10 + depth * 12}px`
  text.onclick = click
  row.append(text, ...buttons.map(([label, title, run]) => {
    const b = el("button", "file-do", label)
    b.title = title; b.setAttribute("aria-label", title)
    b.onclick = e => { e.stopPropagation(); run() }
    return b
  }))
  return row
}
function showFiles() {
  if (!store || filesEl.hidden) return
  const top = filesEl.scrollTop, rows = []
  rows.push(el("div", "files-head", "Open"))
  for (const d of docs) {
    const dirty = isDirty(d)
    const row = fileRow("open" + (d === current ? " current" : "") + (dirty ? " dirty" : "") + (d.stale ? " stale" : ""), 0, d.name, () => showDoc(d),
      d.path ? [...dirty ? [["\u2193", `save ${d.path}`, async () => { if (await saveDoc(d)) setStatus(`saved ${d.path}`) }]] : [], ["\u00d7", `close ${d.path}`, () => closeDoc(d)]] : [])
    row.title = (d.path ?? "not in a file") + (d.stale ? ": changed by something else, and here" : dirty ? ": not saved" : "")
    rows.push(row)
  }
  const head = el("div", "files-head", store.name)
  for (const [label, title, run] of [["+", "new file", () => newFile("")], ["+/", "new directory", () => newFolder("")], ["\u21bb", "list the files again", () => listAgain()]]) {
    const b = el("button", "file-do", label)
    b.title = title; b.setAttribute("aria-label", title); b.onclick = run
    head.append(b)
  }
  rows.push(head)
  const add = (dir, depth) => {
    const all = names.get(dir)
    if (!all) return
    for (const e of [...all.filter(e => e.dir), ...all.filter(e => !e.dir)]) {
      const path = join(dir, e.name)
      const both = [["\u270e", `rename ${path}`, () => renameFile(path)], ["\u00d7", `delete ${path}`, () => deleteFile(path, e.dir)]]
      if (!e.dir) {
        const d = docs.find(d => d.path === path)
        rows.push(fileRow("file" + (d === current ? " current" : "") + (d && isDirty(d) ? " dirty" : ""), depth, e.name, () => openFile(path), both))
        continue
      }
      const on = opened.has(path)
      rows.push(fileRow("dir", depth, (on ? "\u25be " : "\u25b8 ") + e.name, () => {
        if (on) { opened.delete(path); showFiles() }
        else { opened.add(path); names.has(path) && showFiles(); listAgain(path) }
      }, [["+", `new file in ${path}`, () => newFile(path)], ...both]))
      if (on) add(path, depth + 1)
    }
  }
  add("", 0)
  filesEl.replaceChildren(...rows)
  filesEl.scrollTop = top
}
const showIn = dir => { for (let d = dir; d; d = dirOf(d)) opened.add(d) }
async function newFile(dir = newDir()) {
  let path = await question("New file", { value: dir ? dir + "/" : "", select: "end" })
  if (!path || !(path = cleanPath(path))) return
  const res = await trying(`cannot make ${path}`, () => store.write(path, "", null))
  if (!res) return
  if (res.conflict) setStatus(`${path} exists already`, { kind: "note" })
  showIn(dirOf(path))
  if (wasm) mount()
  await openFile(path)
  listAgain()
}
async function newFolder(dir = newDir()) {
  let path = await question("New directory", { value: dir ? dir + "/" : "", select: "end" })
  if (!path || !(path = cleanPath(path))) return
  if (await trying(`cannot make ${path}`, async () => { await store.mkdir(path); return true })) { showIn(path); listAgain() }
}
async function renameFile(path = current.path) {
  let to = await question(`Rename ${path}`, { value: path, ok: "Rename" })
  if (!to || !(to = cleanPath(to)) || to === path) return
  if (!await trying(`cannot rename ${path}`, async () => { await store.rename(path, to); return true })) return
  // the open files that were it, or in it
  let moved = false
  for (const d of docs) {
    if (!d.path || (d.path !== path && !d.path.startsWith(path + "/"))) continue
    try { forget(d) } catch (e) {}
    d.path = to + d.path.slice(path.length)
    d.vm = vmPathOf(d.path); d.name = nameOf(d.path)
    // the version can go with where it is, on a server
    if (!isDirty(d)) d.version = (await store.versions([d.path]).catch(() => [d.version]))[0]
    moved ||= d === current
    keep(d)
  }
  if (wasm) mount()
  if (moved) {
    history.replaceState(null, "", "#" + current.path.split("/").map(encodeURIComponent).join("/"))
    startDoc()
  }
  showIn(dirOf(to))
  showFile(); showFiles(); listAgain()
  setStatus(`renamed to ${to}`)
}
async function deleteFile(path = current.path, dir = false) {
  if (!await question(`Delete ${path}? It cannot be undone.`, { ok: "Delete" })) return
  if (!await trying(`cannot delete ${path}`, async () => { await store.remove(path); return true })) return
  if (wasm) mount()
  const d = docs.find(d => d.path === path)
  if (d) { d.saved = textNow(d); d.version ??= ""; await closeDoc(d) }
  listAgain()
  setStatus(`deleted ${path}`)
}
// open a file by (a part of) its name, in the palette
let allFiles = null
async function pickFile() {
  openPalette([])
  paletteInput.placeholder = "looking for files\u2026"
  allFiles ??= await hotelFiles.walk(store, SKIPPED)
  if (paletteEl.hidden) return
  const here = docs.map(d => d.path).filter(p => p && p !== current.path).reverse()
  const all = [...here, ...allFiles.filter(p => !here.includes(p))]
  paletteInput.placeholder = "a part of the name of a file"
  palettePicks = all.map(path => ({ id: path, title: path, run: () => openFile(path) }))
  showPalette()
}

// save, have the server replace itself with a fresh tl (same binary, file and port, see reload in
// server.tl), and reload the page once the new one answers: for working on the editor or tl itself.
// The server's boot id tells the new one from the old one, so no guessing how long a restart takes
// a new tl or a changed editor (or module) shows a button to save and reload: polled every second
if (upgradeEl) {
  upgradeEl.onmousedown = e => e.preventDefault()
  upgradeEl.onclick = () => saveAndReload()
}
if (isPage && !wasm && upgradeEl) buildTimer = setInterval(async () => {
  const res = await fetch("/build").then(r => r.ok ? r.json() : null).catch(() => null)
  if (!res) return // not reachable, or reloading
  const n = res.changed.length
  upgradeEl.hidden = !n
  upgradeEl.title = n ? `tl or the editor changed (${res.changed.slice(0, 3).join(", ")}${n > 3 ? ` and ${n - 3} more` : ""}): reload the editor to upgrade (what is not saved is kept)` : ""
}, 1000)
// the browser build served by web/dev.tl, which builds it again when a source changes: the
// page knows its build (HOTEL_BUILD), dev.json says the newest, what changed in each build since,
// and whether one is building or failed
if (isPage && wasm && window.HOTEL_BUILD && upgradeEl) {
  let failed = null
  buildTimer = setInterval(async () => {
    const res = await fetch("dev.json", { cache: "no-store" }).then(r => r.ok ? r.json() : null).catch(() => null)
    if (!res) return // dev.tl stopped, or restarting
    const files = [...new Set(res.changes.filter(([id]) => +id > +window.HOTEL_BUILD).flatMap(([, f]) => f))]
    const n = files.length
    upgradeEl.hidden = !res.build || res.build === window.HOTEL_BUILD
    upgradeEl.title = `a new build${n ? ` (${files.slice(0, 3).join(", ")}${n > 3 ? ` and ${n - 3} more` : ""})` : ""}: keep the text in this browser and reload`
    if (res.state === "failed" && res.error !== failed) setStatus(`the build failed (dev.tl says more): ${res.summary}`, { sticky: true, kind: "bad" })
    else if (res.state !== "failed" && failed) setStatus("")
    failed = res.state === "failed" ? res.error : null
  }, 1000)
  onWin("pagehide", () => clearInterval(buildTimer))
}
async function saveAndReload() {
  for (const d of docs) if (isDirty(d) || !d.path) keep(d)
  if (wasm) { leaving = true; location.reload(); return }
  const boot = await fetch("/boot").then(r => r.text()).catch(() => null)
  const res = await post("/reload", { scratch: docs.filter(isScratch).map(d => textNow(d).toString())[0] }).catch(e => ({ error: String(e) }))
  if (!res.reloading) { setStatus(`save and reload: ${res.error ?? "the server did not reload"}`); return }
  leaving = true
  setStatus("reloading the editor\u2026")
  const until = Date.now() + 15000
  while (Date.now() < until) {
    await new Promise(r => setTimeout(r, 250))
    const now = await fetch("/boot").then(r => r.ok ? r.text() : null).catch(() => null)
    if (now && now !== boot) { location.reload(); return }
  }
  leaving = false
  setStatus("the editor did not come back: see the terminal where tl runs")
}
const hotelExtensions = [
    enterKeys,
    basicSetup,
    tabKeys,
    nameKeys,
    bracketInput,
    nameMarks,
    nameLink,
    nameLinks,
    scopes, seenTypes,
    indentUnit.of(" ".repeat(INDENT)),
    indentService.of(hotelIndent),
    hotel,
    syntaxHighlighting(hotelStyle),
    results,
    room,
    measureRoom,
    valueLines,
    flashed,
    refs,
    cachedMarks,
    notRunLines,
    parseErrorMarks,
    cachedGutter,
    focusAt,
    runWidgets,
    fitArgs,
    frameMarks,
    breakpoint,
    breakMarks,
    breakGutter,
    framesGutter,
    focusGutter,
    stopClicks,
    overlays,
    EditorView.updateListener.of(u => {
      if (heldLine && !u.docChanged && u.selectionSet && u.state.doc.lineAt(u.state.selection.main.head).number !== heldLine) releaseErrors()
      if (!u.docChanged) return
      if (u.transactions.some(t => t.isUserEvent("input") || t.isUserEvent("delete") || t.isUserEvent("undo") || t.isUserEvent("redo"))) lastEdit = Date.now()
      if (focused) {
        // the focused run runs again as written now
        focused.pos = u.changes.mapPos(focused.pos)
        focused.changes = focused.changes.compose(u.changes)
        showFile()
        keepSoon()
        clearTimeout(editTimer)
        editTimer = setTimeout(() => run("focusEdit"), EDIT_DELAY)
        return
      }
      const pf = pausedEditFrame(u)
      if (pf) {
        focusPausedEdit(pf, u)
        showFile()
        keepSoon()
        return
      }
      if (stopped) exitStop(false) // the edit runs again
      showFile()
      keepSoon()
      scheduleRuns()
    }),
]
// a file that is no hotel code: only its text (the fields are there as commands look at them, and stay empty)
const plainExtensions = [
  enterKeys, basicSetup, tabKeys, indentUnit.of(" ".repeat(INDENT)), results, runWidgets, seenTypes, scopes, cachedMarks, notRunLines, parseErrorMarks,
  EditorView.updateListener.of(u => { if (u.docChanged) { showFile(); keepSoon() } }),
]
const view = new EditorView({ parent: editorParent, state: EditorState.create({ doc: loaded.source, extensions: hotelExtensions }) })
// the width of a character of the code, for what shows at an indentation (see .live-after)
const setCodeCh = () => view.dom.style.setProperty("--code-ch", `${view.defaultCharacterWidth}px`)
setCodeCh()
if (isEmbed) {
  if (opts.minHeight) view.scrollDOM.style.minHeight = typeof opts.minHeight === "number" ? `${opts.minHeight}px` : opts.minHeight
  if (opts.maxHeight) view.scrollDOM.style.maxHeight = typeof opts.maxHeight === "number" ? `${opts.maxHeight}px` : opts.maxHeight
}
document.fonts?.ready.then(() => { view.requestMeasure(); setTimeout(setCodeCh, 50) })
function restart() {
  if (current.plain) return
  clearTimeout(editTimer); stopped = null; focused = null
  asked = true
  mount() // read the files again too
  const line = breakpointLine(view.state)
  if (line) runTo(line, true)
  else run("restart")
}
function reset() {
  if (view.state.doc.toString() === initialSource) return
  view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: initialSource } })
  showFile()
  restart()
}
function runNow() {
  if (current.plain) return
  clearTimeout(editTimer)
  asked = true
  setStatus("")
  run("all")
}
if (restartEl) restartEl.onclick = restart
if (resetButton) resetButton.onclick = reset
if (saveButton) saveButton.onclick = save
// Cmd-S saves wherever the focus is (also in an overlay), instead of the browser saving the page
onWin("keydown", e => {
  if (!isActive()) return
  if (!isMod(e) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "s") return
  e.preventDefault(); e.stopPropagation()
  save()
}, { capture: true })
// Cmd-R renames wherever the focus is, instead of the browser reloading the page (Shift-Cmd-R
// still does). Safari reloads anyway, so Ctrl-R (also on a Mac) and F2 rename too
onWin("keydown", e => {
  if (!isActive()) return
  const plainF2 = e.key === "F2" && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey
  const r = e.key.toLowerCase() === "r" && (isMod(e) || e.ctrlKey) && !e.altKey && !e.shiftKey
  if (!plainF2 && !r) return
  e.preventDefault(); e.stopPropagation()
  view.focus()
  if (!current.plain) selectSameNames(view)
}, { capture: true })
// browsers show only their own text when leaving a page with unsaved changes, so after Safari
// reloaded (Cmd-R does, the page cannot stop it) a hint says how to rename instead
const SAFARI = /^((?!chrome|chromium|android|crios|fxios|edg).)*safari/i.test(navigator.userAgent)
if (isPage && SAFARI && performance.getEntriesByType("navigation")[0]?.type === "reload") {
  setStatus("Safari reloads on Cmd-R: rename with Ctrl-R or F2", { kind: "note", ms: 15 * 1000 })
}
// ---- commands: the palette (Cmd-K) ----

// every command, also those that do not apply where the cursor is (dimmed, saying why). keys: what to
// type in the palette to run it at once (Cmd-K j n goes to the next use of the name at the cursor),
// shortcut: its own key. Cmd-. runs the last command that went somewhere (nav) again, so after
// Cmd-K j n, Cmd-. goes on to the use after that; the palette then shows it first, as "Repeat: …" with keys "."
const nameHere = state => nameAtPos(state, state.selection.main.head)
const notOnName = "the cursor is not on a name"
const needsFile = () => current.path ? null : "this text is not in a file yet"
const needsDefinition = state => { const n = nameHere(state); return !n ? notOnName : definitionOf(state, n) ? null : `${keyLabel(n)} is not defined in this file` }
const needsUses = state => { const n = nameHere(state); return !n ? notOnName : sameName(state, n).length > 1 ? null : `${keyLabel(n)} is used only here` }
const needsErrors = state => errorLines(state).length ? null : "there are no errors"
const needsClipboard = () => navigator.clipboard?.readText ? null : "this browser does not let the page read the clipboard"
const COMMANDS = [
  ...(isPage
    ? [
        // without a place for files there is nothing to save to
        ...(store ? [
          { id: "save", title: "Save", keys: "ss", shortcut: modKey("S"), any: true, run: () => save() },
          { id: "saveAs", title: "Save as…", keys: "sn", any: true, run: () => saveAs() },
          { id: "saveAll", title: "Save all files", keys: "sa", any: true, when: () => docs.some(isDirty) ? null : "all files are saved", run: () => saveAll() },
          { id: "revert", title: "Revert to the saved file", keys: "sr", any: true, when: () => needsFile() ?? (isDirty(current) ? null : "it is as it was saved"), run: () => revert() },
          { id: "openFile", title: "Open a file by name…", keys: "oo", shortcut: modKey("P"), any: true, run: () => pickFile() },
          { id: "newFile", title: "New file…", keys: "on", any: true, run: () => newFile() },
          { id: "newFolder", title: "New directory…", keys: "od", any: true, run: () => newFolder() },
          { id: "renameFile", title: "Rename the file…", keys: "or", any: true, when: () => needsFile(), run: () => renameFile() },
          { id: "deleteFile", title: "Delete the file…", keys: "ox", any: true, when: () => needsFile(), run: () => deleteFile() },
          { id: "closeFile", title: "Close the file", keys: "oc", any: true, when: () => needsFile(), run: () => closeDoc(current) },
          { id: "files", title: () => filesEl.hidden ? "Show the files" : "Hide the files", keys: "of", shortcut: modKey("B"), any: true, run: () => toggleFiles() },
        ] : [{ id: "download", title: "Download the text as a file", keys: "sd", any: true, run: () => download() }]),
        { id: "run", title: "Run what changed", keys: "ru", shortcut: modKey("Enter"), run: () => runNow() },
        ...Object.keys(MODES).map(m => ({ id: "mode-" + m, title: { auto: "Run on every edit", tests: "Run only the tests on every edit", manual: "Run only when asked" }[m],
          keys: { auto: "ra", tests: "rt", manual: "rm" }[m], when: () => current.mode === m && current.chosen ? "it does" : null, run: () => setMode(m) })),
      ]
    : [
        { id: "reset", title: "Reset to original snippet", keys: "rs", when: () => view.state.doc.toString() === initialSource ? "nothing changed" : null, run: () => reset() },
      ]),
  { id: "restart", title: "Re-run: run the whole script from scratch", keys: "rr", run: () => restart() },
  { id: "rename", title: "Rename the name at the cursor", keys: "rn", shortcut: modKey("R"), when: needsDefinition, run: selectSameNames },
  { id: "format", title: state => state.selection.main.empty ? "Format the file" : "Format the selected lines", keys: "fm", run: formatCode },
  { id: "paste", title: "Paste", keys: "pp", shortcut: modKey("V"), when: needsClipboard, run: view => pasteFromClipboard(view, "plain") },
  { id: "pasteIndent", title: "Paste and indent", keys: "pi", when: needsClipboard, run: view => pasteFromClipboard(view, "indent") },
  { id: "pasteTranslate", title: "Paste and translate from Python, JavaScript, Rust or Go", keys: "pt", when: needsClipboard, run: view => pasteFromClipboard(view, "translate") },
  { id: "definition", title: "Jump to definition", keys: "jd", shortcut: modKey("I"), nav: true, when: needsDefinition, run: view => jumpToDefinition(view, view.state.selection.main.head) },
  { id: "nextUse", title: "Jump to next use", keys: "jn", nav: true, when: needsUses, run: view => jumpUse(view, 1) },
  { id: "prevUse", title: "Jump to previous use", keys: "jp", nav: true, when: needsUses, run: view => jumpUse(view, -1) },
  { id: "nextError", title: "Jump to next error", keys: "je", nav: true, when: needsErrors, run: view => jumpError(view, 1) },
  { id: "prevError", title: "Jump to previous error", keys: "jE", nav: true, when: needsErrors, run: view => jumpError(view, -1) },
  { id: "join", title: "Join lines", keys: "jl", shortcut: modKey("J"), run: joinLines },
  { id: "comment", title: "Comment or uncomment lines", keys: "tc", shortcut: modKey("/"), run: toggleComment },
  { id: "up", title: "Move lines up", keys: "mu", shortcut: modKey("↑"), run: moveLineUp },
  { id: "down", title: "Move lines down", keys: "md", shortcut: modKey("↓"), run: moveLineDown },
  { id: "find", title: "Find and replace", keys: "fr", shortcut: modKey("F"), run: openSearchPanel },
  { id: "line", title: "Go to line", keys: "gl", shortcut: MAC ? "⌥⌘G" : "Ctrl-Alt-G", run: gotoLine },
  ...[["first", "vf"], ["second", "vs"], ["secondLast", "vp"], ["last", "vl"]].map(([choice, keys]) => ({
    id: "runs-" + choice, title: `Show the ${CHOICES.find(c => c[0] === choice)[1]} run of every function and block`, keys,
    when: () => runChoice === choice && !bodyChoices.size ? "it shows that run already" : null, run: () => chooseRuns(choice) })),
]
const titleOf = (c, state) => typeof c.title === "function" ? c.title(state) : c.title
let lastNav = null // the id of the last command that went somewhere, for Cmd-.
// the palette's first entry once something went somewhere: "." does it again, as Cmd-. does
function repeatCommand() {
  const c = lastNav && COMMANDS.find(c => c.id === lastNav)
  return c && { id: "repeat", title: state => "Repeat: " + titleOf(c, state), keys: ".", shortcut: modKey("."), when: c.when, run: c.run }
}
const PLAIN = new Set(["paste", "join", "up", "down", "find", "line"]) // those for a file that is no hotel code, besides any
let palettePicks = null // what to choose from instead of the commands (see pickFile)
const commandsNow = () => {
  if (palettePicks) return palettePicks
  if (current.plain) return COMMANDS.filter(c => c.any || PLAIN.has(c.id))
  const r = repeatCommand()
  return r ? [r, ...COMMANDS] : COMMANDS
}
function runCommand(c) {
  const why = c.when?.(view.state)
  if (why) { setStatus(`${titleOf(c, view.state)}: ${why}`); return }
  view.focus()
  if (c.nav) lastNav = c.id
  c.run(view)
}

// the cursor to pos, scrolling only when it is not in view
function goTo(view, pos) {
  const c = view.coordsAtPos(pos), box = view.scrollDOM.getBoundingClientRect()
  const visible = c && c.top >= box.top && c.bottom <= box.bottom
  view.dispatch({ selection: EditorSelection.cursor(pos), effects: visible ? [] : [EditorView.scrollIntoView(pos, { y: "center" })], userEvent: "select" })
  view.focus()
}
// the next (dir 1) or previous (-1) use of the name at the cursor, round to the first or last; the
// cursor keeps its place in the name
function jumpUse(view, dir) {
  const state = view.state, pos = state.selection.main.head, n = nameAtPos(state, pos)
  if (!n) { setStatus(notOnName); return true }
  const all = sameName(state, n)
  const k = all.findIndex(m => m.from === n.from), next = all[(k + dir + all.length) % all.length]
  goTo(view, Math.min(next.to, next.from + (pos - n.from)))
  setStatus(`${keyLabel(n)}: ${(k + dir + all.length) % all.length + 1} of ${all.length}${next.def ? ", defined here" : ""}`)
  return true
}
// the lines with an error: statements that failed, where errors inside functions were thrown, parse errors
function errorLines(state) {
  const doc = state.doc, lines = new Set()
  state.field(results).between(0, doc.length, (from, to, v) => {
    const r = v.spec.result
    if (v.spec.stale || r.unrun) return
    const at = r.hint?.line ?? r.errorAt?.line
    if (at >= 1 && at <= doc.lines) lines.add(at)
    else if ((r.status === "error" || r.status === "limit" || r.status === "fail") && !r.trace) lines.add(doc.lineAt(from).number)
    else if (r.trace && r.status === "error" && r.origin) lines.add(doc.lineAt(to).number)
  })
  return [...lines].sort((a, b) => a - b)
}
function jumpError(view, dir) {
  const lines = errorLines(view.state), here = view.state.doc.lineAt(view.state.selection.main.head).number
  if (!lines.length) { setStatus("there are no errors"); return true }
  const at = dir > 0 ? lines.find(l => l > here) ?? lines[0] : lines.findLast(l => l < here) ?? lines[lines.length - 1]
  const line = view.state.doc.line(at)
  goTo(view, line.from + indentOf(line.text).length)
  setStatus(`error ${lines.indexOf(at) + 1} of ${lines.length}`)
  return true
}

// formats the file, or the lines of the selection with the bodies of the statements in them (see
// format in edits.js)
function formatCode(view) {
  const { state } = view, doc = state.doc, sel = state.selection.main
  let from = 1, to = doc.lines
  if (!sel.empty) {
    from = doc.lineAt(sel.from).number
    to = doc.lineAt(sel.to).number
    if (to > from && sel.to === doc.line(to).from) to--
    const selected = to, code = []
    for (let l = from; l <= to; l++) if (hotelEdits.codeOf(doc.line(l).text).trim()) code.push(indentOf(doc.line(l).text).length)
    const least = code.length ? Math.min(...code) : 0
    while (to < doc.lines && (!doc.line(to + 1).text.trim() || indentOf(doc.line(to + 1).text).length > least)) to++
    while (to > selected && !doc.line(to).text.trim()) to--
  }
  const r = hotelEdits.format(doc.toString(), from, to)
  if (r.error) { setStatus(`not formatted: ${r.error}`); return true }
  const changes = []
  r.lines.forEach((text, i) => {
    const line = doc.line(i + 1)
    if (text === null) changes.push({ from: line.from, to: Math.min(doc.length, line.to + 1) })
    else if (text !== line.text) changes.push({ from: line.from, to: line.to, insert: text })
  })
  if (!changes.length) { setStatus("nothing to format"); return true }
  view.dispatch({ changes, userEvent: "input.format" })
  setStatus(`formatted ${changes.length} line${changes.length === 1 ? "" : "s"}`)
  return true
}

// pasting from the clipboard: as it is, re-indented to where it goes, or translated to hotel first.
// Re-indented, its lines keep their indentation relative to each other, the first goes where the
// cursor is: at the indentation typed before it, or after the text on the line, or at the start of
// an empty line one level deeper than a line above it that ends in `:` or `->`, else as deep as the
// lines around it (the shallower of the two; at the end of the file, at the top level)
function expectedIndent(state, lineNumber) {
  const doc = state.doc, code = l => hotelEdits.codeOf(doc.line(l).text)
  let above = lineNumber - 1, below = lineNumber + 1
  while (above >= 1 && !code(above).trim()) above--
  while (below <= doc.lines && !code(below).trim()) below++
  if (above < 1) return ""
  const indent = indentOf(doc.line(above).text)
  if (hotelEdits.opensBody(code(above))) return indent + " ".repeat(INDENT)
  if (below > doc.lines) return ""
  const next = indentOf(doc.line(below).text)
  return next.length < indent.length ? next : indent
}
function pasteIndented(view, text) {
  const { state } = view, sel = state.selection.main, line = state.doc.lineAt(sel.from)
  const before = line.text.slice(0, sel.from - line.from)
  let from = sel.from, indent, inline = false
  if (before.trim()) { inline = true; indent = indentOf(line.text) }
  else { from = line.from; indent = before.length ? before : expectedIndent(state, line.number) }
  let insert = hotelEdits.reindent(text, indent, inline)
  const end = from + insert.length
  // whole lines (ending in a line break): what was after the cursor keeps its indentation
  if (!inline && before.length && insert.endsWith("\n") && state.doc.sliceString(sel.to, line.to).trim()) insert += before
  view.dispatch({ changes: { from, to: sel.to, insert }, selection: EditorSelection.cursor(end), scrollIntoView: true, userEvent: "input.paste" })
}
async function pasteFromClipboard(view, how) {
  let text
  try { text = await navigator.clipboard.readText() } // (called right away, within the key press or click)
  catch (e) { setStatus(`could not read the clipboard: ${e.message ?? e}`); return }
  if (!text) { setStatus("the clipboard has no text"); return }
  if (how === "plain") { view.dispatch(view.state.replaceSelection(text), { scrollIntoView: true, userEvent: "input.paste" }); return }
  if (how === "translate") {
    let r = null
    try { r = hotelEdits.translate(text) } catch (e) { console.error(e) }
    if (r) { pasteIndented(view, r.text); setStatus(`translated from ${r.lang}: a start, check it`); return }
    setStatus("not Python, JavaScript, Rust or Go, as far as I can tell: pasted as it is, indented")
  }
  pasteIndented(view, text)
}

// the palette: typing filters the commands by their title, or runs one when it is its keys
paletteEl = document.createElement("div")
paletteEl.className = "hotel-palette"
paletteEl.hidden = true
paletteEl.innerHTML = `<input placeholder="a command, or its keys" autocomplete="off" spellcheck="false" aria-label="command"><div class="hotel-palette-list" role="listbox"></div>`
document.body.append(paletteEl)
const paletteInput = paletteEl.querySelector("input"), paletteList = paletteEl.querySelector(".hotel-palette-list")
let paletteFrom = null, paletteItems = [], paletteAt = 0
const fuzzy = (q, text) => { let i = 0; for (const ch of text.toLowerCase()) if (ch === q[i]) i++; return i === q.length }
function openPalette(picks = null) {
  palettePicks = picks
  paletteInput.placeholder = "a command, or its keys"
  paletteFrom = view.state
  paletteInput.value = ""
  paletteEl.hidden = false
  showPalette()
  paletteInput.focus()
}
function closePalette(refocus = true) {
  if (paletteEl.hidden) return
  paletteEl.hidden = true
  if (refocus) view.focus()
}
function showPalette() {
  const q = paletteInput.value.trim(), lower = q.toLowerCase().replace(/\s+/g, "")
  const all = commandsNow().map(c => ({ c, title: titleOf(c, paletteFrom), why: c.when?.(paletteFrom) ?? null }))
  const byKeys = q ? all.filter(it => it.c.keys?.startsWith(q)) : []
  paletteItems = [...byKeys, ...all.filter(it => !byKeys.includes(it) && (!lower || fuzzy(lower, it.title)))]
  if (palettePicks && lower) {
    // files: those with the text in their name first, then in their path
    const rank = it => { const p = it.title.toLowerCase(); return nameOf(p).startsWith(lower) ? 0 : nameOf(p).includes(lower) ? 1 : p.includes(lower) ? 2 : 3 }
    paletteItems.sort((a, b) => rank(a) - rank(b))
  }
  if (palettePicks) paletteItems = paletteItems.slice(0, 200)
  paletteAt = Math.max(0, paletteItems.findIndex(it => !it.why))
  paletteList.replaceChildren(...paletteItems.map((it, k) => {
    const row = el("div", "palette-item" + (it.why ? " off" : ""))
    row.setAttribute("role", "option")
    row.title = it.why ?? ""
    const keys = el("span", "palette-keys")
    for (const [i, ch] of [...(it.c.keys ?? "")].entries()) keys.append(el("kbd", byKeys.includes(it) && i < q.length ? "typed" : "", ch))
    row.append(el("span", "palette-title", it.title), el("span", "palette-why", it.why ?? ""), keys, el("span", "palette-shortcut", it.c.shortcut ?? ""))
    row.onmousedown = e => e.preventDefault() // the input keeps the focus
    row.onmousemove = () => { if (paletteAt !== k) { paletteAt = k; markPalette() } }
    row.onclick = () => choose(it.c)
    return row
  }))
  if (!paletteItems.length) paletteList.append(el("div", "palette-empty", palettePicks ? "no file like that" : "no command like that"))
  markPalette()
}
function markPalette() {
  ;[...paletteList.children].forEach((row, k) => row.classList.toggle("on", k === paletteAt))
  paletteList.children[paletteAt]?.scrollIntoView({ block: "nearest" })
}
function choose(c) { closePalette(); runCommand(c) }
paletteInput.addEventListener("input", () => {
  const exact = commandsNow().find(c => c.keys === paletteInput.value.trim())
  if (exact) choose(exact)
  else showPalette()
})
paletteInput.addEventListener("keydown", e => {
  if (e.key === "Escape") { e.preventDefault(); closePalette() }
  else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    e.preventDefault()
    if (paletteItems.length) { paletteAt = (paletteAt + (e.key === "ArrowDown" ? 1 : -1) + paletteItems.length) % paletteItems.length; markPalette() }
  } else if (e.key === "Enter") { e.preventDefault(); const it = paletteItems[paletteAt]; if (it) choose(it.c) }
})
paletteInput.addEventListener("blur", () => closePalette(false))
// the button toggles; pressing it must not take the focus, or the input's blur would close the
// palette first and the click open it again
if (commandsButton) {
  commandsButton.onmousedown = e => e.preventDefault()
  commandsButton.onclick = () => paletteEl.hidden ? openPalette() : closePalette()
}
// Cmd-K opens (or closes) the palette, Cmd-. repeats the last jump, wherever the focus is
onWin("keydown", e => {
  if (!isActive()) return
  if (!isMod(e) || e.altKey || e.shiftKey) return
  if (store && e.key.toLowerCase() === "p") { e.preventDefault(); e.stopPropagation(); pickFile(); return }
  if (store && e.key.toLowerCase() === "b") { e.preventDefault(); e.stopPropagation(); toggleFiles(); return }
  if (e.key.toLowerCase() === "k") {
    e.preventDefault(); e.stopPropagation()
    if (paletteEl.hidden) openPalette()
    else closePalette()
  } else if (e.key === ".") {
    e.preventDefault(); e.stopPropagation()
    const c = COMMANDS.find(c => c.id === lastNav)
    if (c) { closePalette(false); runCommand(c) }
    else setStatus(`${modKey(".")} repeats the last jump (to a definition, a use or an error): there was none yet`)
  }
}, { capture: true })

startMode(firstDoc)
showMode()
showFile()
showRuns()
if (opts.autofocus ?? isPage) view.focus()
if (session) {
  session.register(sessionIndex, {
    getDoc: () => view.state.doc,
    seenIds,
    applyRun,
    applyValueError,
    syncFrame,
    syncDeadlockTask,
    syncExitStop() {
      if (!stopped) return
      stopped = null
      showRuns()
      showStopBar()
    },
    showStats,
    setStatus,
    clearStop() {
      if (paused) { paused = null; stepping = false; root.classList.remove("paused"); view.dispatch({ effects: breakEffects(view.state) }) }
      if (stopped) { stopped = null; showRuns(); showStopBar() }
      if (focused) { focused = null; showStopBar() }
    },
  })
} else if (!store) {
  run("restart")
} else {
  // the file in the address (after a reload), else the one tl was started with
  let kept = null
  try { kept = localStorage.getItem(FILES_KEPT + location.pathname) } catch (e) {}
  const at = decodeURIComponent(location.hash.slice(1)), start = loaded.files?.start
  showIn(dirOf(at || start || ""))
  toggleFiles(kept ? kept === "open" : !!loaded.files?.open, false)
  if (start) {
    // that is what the page shows now: it becomes the doc of the file
    const res = await store.read(start).catch(() => null)
    Object.assign(firstDoc, { path: start, vm: vmPathOf(start), name: nameOf(start), version: res?.version ?? null, plain: !isHotel(start), mode: null, chosen: false,
      eol: res?.text && /\r\n/.test(res.text) && !/(^|[^\r])\n/.test(res.text) ? "\r\n" : "\n" })
    view.setState(stateFor(firstDoc))
    startMode(firstDoc); showMode(); showFile(); showFiles()
    // the scratch file is always there
    docs.unshift(newDoc({ vm: loaded.scratchPath, name: "scratch" }, loaded.scratchSource))
  }
  if (!at || at === start || !await openFile(at)) { if (current.plain || current.mode === "manual") startDoc(); else run("restart") }
  showFiles()
  if (!wasm && isScratch(current)) offerKept(current)
}
if (isPage) {
  const pruneTimer = setTimeout(pruneKept, 60 * 1000)
  cleanups.push(() => clearTimeout(pruneTimer))
}

return {
  root,
  view,
  vm: wasm,
  getSource: () => view.state.doc.toString(),
  setSource(src) {
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: src } })
  },
  run: () => restart(),
  reset: () => reset(),
  destroy() {
    clearTimeout(editTimer); clearTimeout(keepTimer); clearTimeout(statusTimer); clearTimeout(outsideTimer)
    if (buildTimer) clearInterval(buildTimer)
    for (const fn of cleanups) fn()
    view.destroy()
    paletteEl.remove()
    if (!session) wasm?.stop?.()
  },
}
}

// Shift a /run response from a combined multi-block script to one block's local lines [off+1..off+lines]
function shiftRunResult(res, off, lines) {
  const start = off + 1, end = off + lines
  const inBlock = l => l >= start && l <= end
  const shiftStack = stack => stack?.map(f =>
    f.inFile && inBlock(f.line) ? { ...f, line: f.line - off } : { ...f, inFile: false }
  )
  // a message that names a line, as {said, value}: [before, line, after] (see saidAt in server.tl)
  const shiftSaid = said => {
    if (!said || !inBlock(said[1])) return {}
    const s = [said[0], said[1] - off, said[2]]
    return { said: s, value: s.join("") }
  }
  const results = (res.results ?? []).filter(r => r.from >= start && r.line <= end).map(r => ({
    ...r,
    from: r.from - off,
    line: r.line - off,
    ...shiftSaid(r.said),
    errorAt: r.errorAt && inBlock(r.errorAt.line) ? { ...r.errorAt, line: r.errorAt.line - off } : null,
    hint: r.hint && inBlock(r.hint.line) ? { ...r.hint, line: r.hint.line - off } : null,
    stack: shiftStack(r.stack),
  }))
  const shiftValues = vals => vals.map(v => ({ ...v, line: v.line - off, end: v.end - off }))
  const shiftTallies = tallies => (tallies ?? []).map(t => ({
    ...t,
    runs: (t.runs ?? []).map(r => ({ ...r, values: shiftValues(r.values ?? []), children: shiftTallies(r.children) })),
  }))
  const traced = res.traced ? {
    bodies: (res.traced.bodies ?? []).filter(b => inBlock(b.line)).map(b => ({
      ...b, line: b.line - off, end: b.end !== undefined ? b.end - off : b.end,
      names: (b.names ?? []).map(n => ({ ...n, line: n.line - off })),
    })),
    runs: shiftTallies(res.traced.runs),
    prints: (res.traced.prints ?? []).filter(p => inBlock(p.line)).map(p => ({ ...p, line: p.line - off, end: p.end - off })),
  } : null
  const quotaStop = res.quotaStop && inBlock(res.quotaStop.line) ? { ...res.quotaStop, line: res.quotaStop.line - off } : null
  const returned = res.returned && inBlock(res.returned.line) ? { ...res.returned, line: res.returned.line - off } : null
  const brk = res.brk && inBlock(res.brk.line) ? { ...res.brk, line: res.brk.line - off, from: res.brk.from ? res.brk.from - off : res.brk.from } : null
  const focus = res.focus ? { ...res.focus, ...shiftSaid(res.focus.said) } : res.focus
  return { ...res, results, total: results.length, traced, quotaStop, returned, brk, focus }
}

// One shared Hotel VM coordinating several editors on the same page as one scope
async function createSharedSession(sources, opts = {}) {
  const wasmUrl = typeof opts.wasm === "string" || opts.wasm instanceof WebAssembly.Module || opts.wasm instanceof ArrayBuffer ? opts.wasm : undefined
  const combined = sources.join("\n\n")
  const wasm = await Hotel.start({
    wasm: wasmUrl,
    modules: opts.modules,
    args: ["--editor", "/home/notebook.tl"],
    files: { "/home/notebook.tl": combined },
  })
  wasm.onoutput = text => console.log(text)
  wasm.ondone = result => console.error("the hotel VM stopped:", result)
  const BUDGET = 50, MAX_BUDGET = 1000
  const session = {
    wasm,
    blocks: new Array(sources.length),
    latest: 0,
    register(index, b) { this.blocks[index] = b },
    offset(index) {
      let off = 0
      for (let i = 0; i < index; i++) off += this.blocks[i].getDoc().lines + 1
      return off
    },
    localLine(globalLine) {
      let off = 0
      for (let i = 0; i < this.blocks.length; i++) {
        const len = this.blocks[i].getDoc().lines
        if (globalLine >= off + 1 && globalLine <= off + len) return globalLine - off
        off += len + 1
      }
      return globalLine
    },
    showValueError(ownerIndex, res) {
      for (let i = 0; i < this.blocks.length; i++) this.blocks[i].applyValueError(res, i === ownerIndex)
    },
    pickFrame(n) {
      for (const b of this.blocks) b.syncFrame(n)
    },
    pickDeadlockTask(idx) {
      for (const b of this.blocks) b.syncDeadlockTask(idx)
    },
    exitValueError() {
      for (const b of this.blocks) b.syncExitStop()
    },
    fullSource() { return this.blocks.map(b => b.getDoc().toString()).join("\n\n") },
    async run(triggerIndex, mode, localLine, extra = {}, more = null, deadlock = false) {
      const seq = ++this.latest
      const docs = this.blocks.map(b => b.getDoc())
      const source = docs.map(d => d.toString()).join("\n\n")
      const off = this.offset(triggerIndex)
      const globalLine = localLine + off
      const reqExtra = { ...extra, keep: this.blocks.flatMap(b => b.seenIds()) }
      if (reqExtra.line !== undefined) reqExtra.line += off
      const budget = more?.budget ?? BUDGET
      if (mode === "all" || mode === "restart" || mode === "moreQuota") reqExtra.budget = budget
      if (!more) {
        for (let i = 0; i < this.blocks.length; i++) {
          if (i !== triggerIndex) this.blocks[i].clearStop()
          this.blocks[i].showStats(mode === "moreQuota" ? "running for 5 more seconds\u2026" : "running\u2026")
        }
      }
      const started = more?.started ?? performance.now()
      let res
      try {
        res = await wasm.request("/run", JSON.stringify({ source, line: globalLine, mode, ...reqExtra })).then(JSON.parse)
        if (res.error) throw new Error(res.error)
      } catch (e) {
        console.error(e)
        if (seq === this.latest) {
          this.failed = true
          for (const b of this.blocks) { b.showStats("not run"); b.setStatus("VM error", { sticky: true, kind: "bad" }) }
        }
        return
      }
      if (this.failed) { this.failed = false; for (const b of this.blocks) b.setStatus("") }
      if (seq !== this.latest || res.stale) return
      if (this.blocks.some((b, i) => b.getDoc() !== docs[i])) return
      for (let i = 0; i < this.blocks.length; i++) {
        const bOff = this.offset(i)
        const localRes = shiftRunResult(res, bOff, docs[i].lines)
        this.blocks[i].applyRun(localRes, docs[i], i === triggerIndex ? mode : "all", i === triggerIndex ? localLine : 1, started, deadlock, seq, budget, localLine)
      }
      if (res.more) {
        setTimeout(() => {
          if (seq === this.latest && !this.blocks.some((b, i) => b.getDoc() !== docs[i])) {
            this.run(triggerIndex, "all", localLine, {}, { budget: Math.min(budget * 2, MAX_BUDGET), started })
          }
        })
      }
    },
  }
  return session
}

// Strip one leading/trailing blank line and common leading indentation from an HTML <pre>/<code> block
export function dedent(text) {
  let s = text.replace(/\r\n?/g, "\n")
  s = s.replace(/^[ \t]*\n/, "").replace(/\n[ \t]*$/, "")
  const lines = s.split("\n")
  let min = Infinity
  for (const l of lines) {
    if (!l.trim()) continue
    const n = /^[ \t]*/.exec(l)[0].length
    if (n < min) min = n
  }
  if (min > 0 && min < Infinity) return lines.map(l => l.slice(min)).join("\n")
  return s
}

function upgradeSpec(target, opts) {
  let replace = target
  if (target.tagName === "CODE" && target.parentElement?.tagName === "PRE" && target.parentElement.children.length === 1) {
    replace = target.parentElement
  }
  const source = opts.source ?? dedent(target.textContent ?? "")
  const ds = { ...replace.dataset, ...target.dataset }
  const merged = {
    mode: "embed",
    replace,
    source,
    title: opts.title ?? ds.title ?? undefined,
    toolbar: opts.toolbar ?? (ds.toolbar === "false" ? false : undefined),
    minHeight: opts.minHeight ?? ds.minHeight ?? undefined,
    maxHeight: opts.maxHeight ?? ds.maxHeight ?? undefined,
    storageKey: opts.storageKey ?? ds.storageKey ?? undefined,
    ...opts,
  }
  merged.replace = replace
  merged.source = source
  return merged
}

// Upgrade a DOM element (e.g. <pre><code>...</code></pre>), NodeList, array, or CSS selector into
// one or more live Hotel editors whose initial code comes from the element's text content.
// With { shared: true }, all upgraded elements share one VM and one scope (notebook style).
export async function upgrade(target, opts = {}) {
  if (typeof target === "string") {
    return upgrade(document.querySelectorAll(target), opts)
  }
  if (target && typeof target[Symbol.iterator] === "function" && !(target instanceof Element)) {
    const list = [...target]
    if (!list.length) return []
    if (opts.shared && list.length > 1) {
      const specs = list.map(el => upgradeSpec(el, opts))
      const session = await createSharedSession(specs.map(s => s.source), opts)
      const handles = await Promise.all(specs.map((s, i) => mountEditor({ ...s, session, sessionIndex: i })))
      session.run(0, "restart", 1)
      return handles
    }
    return Promise.all(list.map(el => upgrade(el, opts)))
  }
  if (!(target instanceof Element)) throw new Error("Hotel.upgrade expects an Element, NodeList, or CSS selector")
  return mountEditor(upgradeSpec(target, opts))
}
