// Hotel for tree-sitter, for highlighting only. The real grammar is
// tools/parser/hotel.tlg; this one reads lines of tokens and nested brackets,
// so it takes any code, also half typed. Keywords are plain identifiers, as
// they are in Hotel: queries/highlights.scm picks them out by name.

const sepLines = $ => repeat(choice($.line, $._newline));

module.exports = grammar({
  name: 'hotel',

  extras: _ => [/[ \t\r]/],

  rules: {
    source_file: sepLines,

    line: $ => prec.right(repeat1($._item)),
    _newline: _ => '\n',

    _item: $ => choice(
      $.comment,
      $.nested_comment,
      $.string,
      $.raw_string,
      $.number,
      $.call,
      $.identifier,
      $.member,
      $.group,
      $.set,
      $.list,
      $.object,
      $.arrow,
      $.operator,
      '=', ':', ',', ';',
    ),

    // "# line", or "###" up to a line that starts with "###"
    comment: _ => token(choice(
      /#[^\n]*/,
      prec(1, /###[^\n]*(\n[ \t]*([^ \t\n#][^\n]*|##?([^#\n][^\n]*)?)?)*\n[ \t]*###/),
    )),

    // (# these (# nest #) #)
    nested_comment: $ => seq(
      '(#',
      repeat(choice(
        $.nested_comment,
        $._nested_text,
      )),
      token.immediate('#)'),
    ),
    _nested_text: _ => token.immediate(prec(-1, /[^#(]+|[#(]/)),

    // "a $name $(expr)", and """ up to a line that starts with """
    string: $ => choice(
      seq(
        '"',
        repeat(choice($._text, $.escape, $.interpolation)),
        token.immediate('"'),
      ),
      seq(
        '"""',
        repeat(choice($._text, $._text_newline, $._text_quote, $.escape, $.interpolation)),
        $._text_end,
      ),
    ),
    _text: _ => token.immediate(prec(1, /[^"\\$\n]+|\$/)),
    _text_newline: _ => token.immediate(/\n[ \t]*/),
    _text_quote: _ => token.immediate('"'),
    _text_end: _ => token.immediate(prec(2, /\n[ \t]*"""/)),

    raw_string: $ => choice(
      seq(
        "'",
        repeat(choice(token.immediate(prec(1, /[^'\\\n]+/)), alias($.escape_raw, $.escape))),
        token.immediate("'"),
      ),
      seq(
        "'''",
        repeat(choice(
          token.immediate(prec(1, /[^'\\\n]+/)),
          token.immediate(/\n[ \t]*/),
          token.immediate("'"),
          alias($.escape_raw, $.escape),
        )),
        token.immediate(prec(2, /\n[ \t]*'''/)),
      ),
    ),

    escape: _ => token.immediate(prec(2, /\\u\{[0-9a-fA-F]+\}|\\u[0-9a-fA-F]{4}|\\[^\n]|\$\$/)),
    escape_raw: _ => token.immediate(prec(2, /\\u\{[0-9a-fA-F]+\}|\\u[0-9a-fA-F]{4}|\\[^\n]/)),

    // a $name ends at the next $
    interpolation: $ => choice(
      token.immediate(prec(2, /\$[@a-zA-Z_][@a-zA-Z_0-9]*/)),
      seq(token.immediate(prec(2, '$(')), sepLines($), ')'),
    ),

    number: _ => token(choice(
      /0x[0-9a-fA-F_]+/,
      /0b[01_]+/,
      /[0-9][0-9_]*(\.[0-9][0-9_]*)?f?/,
    )),

    identifier: _ => /[$@a-zA-Z_][$@a-zA-Z_0-9]*/,

    // name(…) without a space
    call: $ => seq(
      field('name', $.identifier),
      field('arguments', alias($._arguments, $.group)),
    ),
    // .name  .name(…)  ::name  .+(…)
    member: $ => prec.right(seq(
      choice('.', '::'),
      optional(field('name', alias($.identifier, $.property))),
      optional(field('arguments', alias($._arguments, $.group))),
    )),
    _arguments: $ => seq(alias(token.immediate('('), '('), sepLines($), ')'),

    group: $ => seq('(', sepLines($), ')'),
    set: $ => seq('[|', sepLines($), '|]'),
    list: $ => seq('[', sepLines($), ']'),
    object: $ => seq('{', sepLines($), '}'),

    arrow: _ => '->',
    operator: _ => token(prec(-1, choice(
      /[-+*\/%~|&^<>!?]=?/,
      '**', '**=', '//', '//=', '/.', '/.=',
      '<<', '<<=', '>>', '>>=', '>>>', '>>>=',
      '==', '!=', '&&',
      /[^\s\w"'#(){}\[\],;:=.$@]/,
    ))),
  },
});
