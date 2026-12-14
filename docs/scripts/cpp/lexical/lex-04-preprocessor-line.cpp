// lex-04: Preprocessor #line, computed #include MACRO, and macro rescanning.

#define LEX_STDINT_HEADER <stdint.h>
#include LEX_STDINT_HEADER

#line 120 "virtual_controller.cpp"
uint32_t g_line_number_probe = __LINE__;
const char* g_file_name_probe = __FILE__;

#if 1
#  if defined(CTRL_NOT_DEFINED_ABC)
static_assert(false, "inactive inner branch");
#  else
constexpr uint8_t LEX_NESTED_OK = 1U;
#  endif
#endif

static_assert(LEX_NESTED_OK == 1U, "nested conditional failed");
