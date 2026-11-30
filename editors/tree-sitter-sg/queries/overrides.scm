; The places where an editor behaves differently, in the form Zed reads: inside a comment and
; inside a text a quote typed is not closed by a second one (`not_in` of the brackets in the
; language's `config.toml`). A comment goes on to the end of its line, so the end counts as
; inside it.

(comment) @comment.inclusive

[
  (string_literal)
  (interpolated_string)
  (raw_string_literal)
  (interpolated_raw_string)
  (char_literal)
] @string
