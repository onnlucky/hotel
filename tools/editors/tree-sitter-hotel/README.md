# tree-sitter-hotel

A [Tree-sitter](https://tree-sitter.github.io) grammar for Hotel (`.tl`), for
highlighting in any editor that uses Tree-sitter: Zed, Neovim, Helix, Emacs.

- `grammar.js`: the grammar. It reads lines of tokens and nested brackets, not
  the full syntax; that is `tools/parser/hotel.tlg`.
- `queries/highlights.scm`: which token gets which colour.
- `src/`: the parser, made by `tree-sitter generate`. Don't edit it.

Zed: `../zed/install.sh`. Other editors build the parser from `src/parser.c`
and need `queries/highlights.scm` in their own place for queries.
