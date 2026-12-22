; name = a, b -> …
(line
  .
  (identifier) @name
  . "="
  . [(identifier) (call) (group) (operator) ","]*
  . (arrow)) @item

; Name.method = a, b -> …
(line
  .
  (identifier) @name
  . (member) @name
  . "="
  . [(identifier) (call) (group) (operator) ","]*
  . (arrow)) @item

; class Name(…)
(line
  (identifier) @context
  .
  [(identifier) @name (call name: (identifier) @name)]
  (#eq? @context "class")) @item
