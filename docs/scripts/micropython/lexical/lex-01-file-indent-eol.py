# -*- coding: utf-8 -*-
# Leading verbatim comment (BOM + CRLF + coding cookie)

def check_layout(flag):
    # Comment inside function separated by blank line
    if flag:
        items = (
            10 + 20 +
            30
        )
        joined = 1 + \
                 2  # inline comment after line continuation
        return items+ joined
    return 0