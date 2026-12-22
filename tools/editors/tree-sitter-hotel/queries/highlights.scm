; Later patterns win. Where Zed has its own name for a colour, both are given:
; the common one, then the one of Zed.

(identifier) @variable
(property) @property
(number) @number
(operator) @operator
"=" @operator
(arrow) @operator
[":" "," ";" "." "::"] @punctuation.delimiter
["(" ")" "[" "]" "{" "}" "[|" "|]"] @punctuation.bracket

; calls
(call name: (identifier) @function)
(member name: (property) @function arguments: (group))

; a parameter with a default is no call: b(=null)
(call name: (identifier) @variable arguments: (group . "(" . (line . "=")))

; keys and named arguments: [a=1], {x=1}, f(name=1)
(list (line (identifier) @property . "="))
(object (line (identifier) @property . "="))
(call arguments: (group (line (identifier) @property . "=")))
(member arguments: (group (line (identifier) @property . "=")))

; name = a, b -> …
((identifier) @function
  . "="
  . [(identifier) (call) (group) (operator) ","]*
  . (arrow))
((member name: (property) @function)
  . "="
  . [(identifier) (call) (group) (operator) ","]*
  . (arrow))

; Types and constructors start with a capital
((identifier) @type (#match? @type "^[A-Z][A-Za-z0-9_]*[a-z][A-Za-z0-9_]*$"))
(call name: (identifier) @type (#match? @type "^[A-Z]"))
((identifier) @constant (#match? @constant "^[A-Z][A-Z0-9_]+$"))

((identifier) @variable.builtin @variable.special (#any-of? @variable.builtin "this" "args"))
((identifier) @boolean (#any-of? @boolean "true" "false"))
((identifier) @constant.builtin (#any-of? @constant.builtin "null" "undefined"))

((identifier) @keyword
  (#any-of? @keyword
    "if" "else" "unless" "while" "loop" "break" "continue" "return" "goto"
    "throw" "catch" "var" "local" "assert" "and" "or" "xor" "not" "isa"))
(call name: (identifier) @keyword
  (#any-of? @keyword
    "if" "unless" "while" "loop" "return" "goto" "throw" "catch" "assert"
    "and" "or" "xor" "not" "isa"))

; class Name(…), mutable class Name
((identifier) @keyword . (identifier) @type (#eq? @keyword "class"))
((identifier) @keyword . (call name: (identifier) @type) (#eq? @keyword "class"))
((identifier) @keyword . (identifier) @_class
  (#eq? @keyword "mutable") (#eq? @_class "class"))
((identifier) @keyword . (object) (#eq? @keyword "mutable"))

(string) @string
(raw_string) @string
(escape) @string.escape
(interpolation) @embedded
(interpolation ["$(" ")"] @punctuation.special)

(comment) @comment
(nested_comment) @comment
((comment) @comment.documentation @comment.doc (#match? @comment.documentation "^#\\."))
