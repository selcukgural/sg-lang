; The pairs an editor matches and colours. The quotes are pairs too, but take no colour of
; their own.

("(" @open
  ")" @close)

("[" @open
  "]" @close)

("{" @open
  "}" @close)

(type_arguments
  "<" @open
  ">" @close)

(type_parameter_list
  "<" @open
  ">" @close)

(source_parameters
  "<" @open
  ">" @close)

((string_literal
  "\"" @open
  "\"" @close)
  (#set! rainbow.exclude))

((interpolated_string
  "$\"" @open
  "\"" @close)
  (#set! rainbow.exclude))

((char_literal
  "'" @open
  "'" @close)
  (#set! rainbow.exclude))
