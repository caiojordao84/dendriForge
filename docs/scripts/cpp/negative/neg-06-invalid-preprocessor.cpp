// Unclosed #if conditional and directive not at start of logical line
int x = 5; #define BAD_MIDLINE 1
#if 1
int dangling = 2;
