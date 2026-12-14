// Raw string delimiter exceeding the 16-character limit (17 chars) and unterminated string
const char* bad_delim = R"0123456789ABCDEFG(hello)0123456789ABCDEFG";
const char* bad_unclosed = "unclosed literal
;
