; What "a function", "a class" and "a comment" are to the motions and text objects of Zed's
; Vim mode (`]m`, `af`, `if`, `ac`, `ic`, `gc`).

; A function or a method, and a test, which reads like one. Inside: its statements.
(function_declaration
  body: (block
    "{"
    (_)* @function.inside
    "}")) @function.around

(test_declaration
  body: (block
    "{"
    (_)* @function.inside
    "}")) @function.around

; A function of C has no body, and neither has a method as an interface declares it.
(function_signature) @function.around

; A struct, a union, an enum, an interface and an `extern` block. Inside: their members.
(struct_declaration
  body: (field_declaration_list
    "{"
    (_)* @class.inside
    "}")) @class.around

(union_declaration
  body: (field_declaration_list
    "{"
    (_)* @class.inside
    "}")) @class.around

(union_declaration
  body: (enum_variant_list
    "{"
    (_)* @class.inside
    "}")) @class.around

(enum_declaration
  body: (enum_variant_list
    "{"
    (_)* @class.inside
    "}")) @class.around

(interface_declaration
  body: (signature_list
    "{"
    (_)* @class.inside
    "}")) @class.around

(extern_block
  body: (declaration_list
    "{"
    (_)* @class.inside
    "}")) @class.around

; The lines of a comment that follow each other are one comment.
(comment)+ @comment.around
