// lex-01: UTF-8 BOM + CRLF + \v + \f + comment splice + no trailing newline
intlex_vtab = 1;
intlex_ff = 2;
// single-line comment spliced across next line \
THIS_TOKEN_IS_STILL_IN_THE_COMMENT_NOT_CODE
int lex_eof_no_nl = 3;