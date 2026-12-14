// lex-03: All 6 C++17 digraphs, all 11 alternative tokens, <:: rule, .* and ->*.

%:define DIGRAPH_PASTE(a, b) a %:%: b
%:define DIGRAPH_STR_IMPL(x) %:x
%:define DIGRAPH_STR(x) DIGRAPH_STR_IMPL(x)

struct GlobalTag <%
    int value;
%>;

template <typename T>
struct TagWrap <%
    T inner;
%>;

// <:: followed by non-':' and non-'>' must lex as '<' followed by '::' (N4659 lex.pptoken/3.2).
TagWrap<::GlobalTag> global_wrapped_tag<% <% 10 %> %>;

struct MemberProbe <%
    int x = 1;
    int y = 2;
    int read() const <% return x + y; %>
%>;

int test_digraphs_and_alt_ops(int a, int b) <%
    int DIGRAPH_PASTE(arr_, pair)<:2:> = <% a, b %>;
    const char* name = DIGRAPH_STR(DIGRAPH_PASTE(DIG_, OK));
    (void)name;

    int mask = (a bitand 0x0F) bitor (b xor 0x55);
    mask and_eq 0xFF;
    mask or_eq 0x01;
    mask xor_eq 0x10;
    mask = compl mask;

    if ((a > 0 and b > 0) or (not (a not_eq b))) <%
        arr_pair<:0:> = mask;
    %>

    MemberProbe obj;
    MemberProbe* ptr = &obj;
    int MemberProbe::* mptr = &MemberProbe::y;
    int (MemberProbe::* fnptr)() const = &MemberProbe::read;

    return arr_pair<:0:> + (obj.*mptr) + (ptr->*fnptr)();
%>
