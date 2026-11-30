// The external scanner of the SG grammar: the two things the generated lexer cannot do.
//
// 1. The line end that ends a statement. The grammar asks for `_newline` only where a
//    statement, a member or an arm can end, so a line end inside `( )` or after an operator
//    is never asked for and stays white space. What is left for the scanner is the rule of
//    the compiler's lexer that needs to look ahead: when the next line that holds anything
//    starts with a dot (and not with `..`), the statement goes on, and no line end is given.
//
// 2. Raw texts, `"""..."""` and `$"""..."""`. They open with three quotes or more and close
//    with as many, which a regular expression cannot count. A raw text without `$` is one
//    token. One with `$` is given piece by piece (`_raw_string_start`, `_raw_string_content`,
//    `_raw_string_end`), since `{value}` between the pieces is read by the grammar; the count
//    of its quotes is kept in the state, in a stack, because a value inside it may hold
//    another raw text.
//
// The scanner uses nothing of the C library but the allocator tree-sitter hands it, so that
// it also compiles to WebAssembly as editors build it.

#include "tree_sitter/alloc.h"
#include "tree_sitter/parser.h"

enum TokenType {
    NEWLINE,
    RAW_STRING_LITERAL,
    RAW_STRING_START,
    RAW_STRING_CONTENT,
    RAW_STRING_END,
    ERROR_SENTINEL,
};

// How deep raw texts with values may nest. One inside another is already rare.
#define MAX_DEPTH 8
#define MAX_QUOTES 255

typedef struct {
    uint8_t depth;
    // The count of quotes each open `$"""` was opened with, innermost last.
    uint8_t quotes[MAX_DEPTH];
} Scanner;

void *tree_sitter_sg_external_scanner_create(void) {
    return ts_calloc(1, sizeof(Scanner));
}

void tree_sitter_sg_external_scanner_destroy(void *payload) {
    ts_free(payload);
}

unsigned tree_sitter_sg_external_scanner_serialize(void *payload, char *buffer) {
    Scanner *scanner = (Scanner *)payload;
    buffer[0] = (char)scanner->depth;
    for (unsigned i = 0; i < scanner->depth; i++) {
        buffer[1 + i] = (char)scanner->quotes[i];
    }
    return 1 + scanner->depth;
}

void tree_sitter_sg_external_scanner_deserialize(void *payload, const char *buffer, unsigned length) {
    Scanner *scanner = (Scanner *)payload;
    scanner->depth = 0;
    if (length == 0) {
        return;
    }
    unsigned depth = (uint8_t)buffer[0];
    if (depth > MAX_DEPTH || depth + 1 > length) {
        return;
    }
    scanner->depth = (uint8_t)depth;
    for (unsigned i = 0; i < depth; i++) {
        scanner->quotes[i] = (uint8_t)buffer[1 + i];
    }
}

// Reads the quotes that stand here, at most `limit` of them, and gives their count.
static unsigned quotes_here(TSLexer *lexer, unsigned limit) {
    unsigned count = 0;
    while (lexer->lookahead == '"' && count < limit) {
        lexer->advance(lexer, false);
        count++;
    }
    return count;
}

// The lexer stands on a line end that the grammar can take as the end of a statement. It is
// one unless the next line that holds anything starts with a dot.
static bool scan_newline(TSLexer *lexer) {
    lexer->advance(lexer, false);
    lexer->mark_end(lexer);
    for (;;) {
        int32_t c = lexer->lookahead;
        if (c == ' ' || c == '\t' || c == '\r' || c == '\n') {
            lexer->advance(lexer, false);
        } else if (c == '/') {
            lexer->advance(lexer, false);
            if (lexer->lookahead != '/') {
                break;
            }
            while (!lexer->eof(lexer) && lexer->lookahead != '\n') {
                lexer->advance(lexer, false);
            }
        } else if (c == '.') {
            lexer->advance(lexer, false);
            if (lexer->lookahead != '.') {
                // `.name` on the next line: a chain of calls written one a line.
                return false;
            }
            break;
        } else {
            break;
        }
    }
    lexer->result_symbol = NEWLINE;
    return true;
}

// `"""..."""`: the lexer stands on the first quote. The text ends at the first run of as
// many quotes as opened it.
static bool scan_raw_literal(TSLexer *lexer) {
    unsigned quotes = quotes_here(lexer, MAX_QUOTES);
    if (quotes < 3) {
        return false;
    }
    while (!lexer->eof(lexer)) {
        if (lexer->lookahead != '"') {
            lexer->advance(lexer, false);
        } else if (quotes_here(lexer, quotes) == quotes) {
            lexer->mark_end(lexer);
            lexer->result_symbol = RAW_STRING_LITERAL;
            return true;
        }
    }
    return false;
}

// `$"""`: the lexer stands on the `$`.
static bool scan_raw_start(Scanner *scanner, TSLexer *lexer) {
    lexer->advance(lexer, false);
    unsigned quotes = quotes_here(lexer, MAX_QUOTES);
    if (quotes < 3 || scanner->depth == MAX_DEPTH) {
        return false;
    }
    scanner->quotes[scanner->depth++] = (uint8_t)quotes;
    lexer->mark_end(lexer);
    lexer->result_symbol = RAW_STRING_START;
    return true;
}

// Inside `$"""..."""`: the text up to the next `{`, `}` or the closing quotes, or the closing
// quotes themselves. `{{`, `}}` and `{value}` are left to the grammar.
static bool scan_raw_body(Scanner *scanner, TSLexer *lexer, const bool *valid_symbols) {
    unsigned quotes = scanner->quotes[scanner->depth - 1];
    bool has_content = false;
    for (;;) {
        lexer->mark_end(lexer);
        if (lexer->eof(lexer)) {
            break;
        }
        int32_t c = lexer->lookahead;
        if (c == '{' || c == '}') {
            break;
        }
        if (c != '"') {
            lexer->advance(lexer, false);
            has_content = true;
            continue;
        }
        if (quotes_here(lexer, quotes) < quotes) {
            // Fewer quotes than opened the text are part of it.
            has_content = true;
            continue;
        }
        if (has_content) {
            // The text before the closing quotes; they are read on the next call.
            break;
        }
        if (!valid_symbols[RAW_STRING_END]) {
            return false;
        }
        lexer->mark_end(lexer);
        scanner->depth--;
        lexer->result_symbol = RAW_STRING_END;
        return true;
    }
    if (!has_content || !valid_symbols[RAW_STRING_CONTENT]) {
        return false;
    }
    lexer->result_symbol = RAW_STRING_CONTENT;
    return true;
}

bool tree_sitter_sg_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid_symbols) {
    Scanner *scanner = (Scanner *)payload;
    // While the parser recovers from an error it offers every token; the pieces of a raw text
    // are then not given, since nothing says that the lexer stands inside one.
    bool recovering = valid_symbols[ERROR_SENTINEL];

    if (!recovering && scanner->depth > 0 && (valid_symbols[RAW_STRING_CONTENT] || valid_symbols[RAW_STRING_END])) {
        return scan_raw_body(scanner, lexer, valid_symbols);
    }

    for (;;) {
        int32_t c = lexer->lookahead;
        if (c == ' ' || c == '\t' || c == '\r') {
            lexer->advance(lexer, true);
        } else if (c == '\n') {
            if (valid_symbols[NEWLINE]) {
                return scan_newline(lexer);
            }
            lexer->advance(lexer, true);
        } else {
            break;
        }
    }

    if (lexer->lookahead == '"' && valid_symbols[RAW_STRING_LITERAL]) {
        return scan_raw_literal(lexer);
    }
    if (lexer->lookahead == '$' && valid_symbols[RAW_STRING_START]) {
        return scan_raw_start(scanner, lexer);
    }
    return false;
}
