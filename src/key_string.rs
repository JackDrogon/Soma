unsafe extern "C" {
    unsafe fn tolower(__c: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn wctomb(
        __s: *mut ::core::ffi::c_char,
        __wchar: wchar_t,
    ) -> ::core::ffi::c_int;
    unsafe fn memcpy(
        __dest: *mut ::core::ffi::c_void,
        __src: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    unsafe fn strcasecmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn strlcat(
        __dest: *mut ::core::ffi::c_char,
        __src: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> usize;
    unsafe fn snprintf(
        __s: *mut ::core::ffi::c_char,
        __maxlen: size_t,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn sscanf(
        __s: *const ::core::ffi::c_char,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn free(__ptr: *mut ::core::ffi::c_void);
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn utf8_from_data(_: *const utf8_data, _: *mut utf8_char) -> utf8_state;
    unsafe fn utf8_to_data(_: utf8_char, _: *mut utf8_data);
    unsafe fn utf8_open(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn utf8_append(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn utf8_fromcstr(_: *const ::core::ffi::c_char) -> *mut utf8_data;
}
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_int = ::core::ffi::c_uint;
pub type u_char = __u_char;
pub type u_int = __u_int;
pub type size_t = usize;
pub type wchar_t = ::libc::wchar_t;
pub type key_code = ::core::ffi::c_ulonglong;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct utf8_data {
    pub data: [u_char; 32],
    pub have: u_char,
    pub size: u_char,
    pub width: u_char,
}
pub type utf8_char = u_int;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct key_code_type(pub ::core::ffi::c_uint);
impl key_code_type {
    pub const KEYC_TYPE_UNICODE: Self = Self(0);
    pub const KEYC_TYPE_USER: Self = Self(1);
    pub const KEYC_TYPE_FUNCTION: Self = Self(2);
    pub const KEYC_TYPE_MOUSEMOVE: Self = Self(3);
    pub const KEYC_TYPE_MOUSEDOWN: Self = Self(4);
    pub const KEYC_TYPE_MOUSEUP: Self = Self(5);
    pub const KEYC_TYPE_MOUSEDRAG: Self = Self(6);
    pub const KEYC_TYPE_MOUSEDRAGEND: Self = Self(7);
    pub const KEYC_TYPE_WHEELDOWN: Self = Self(8);
    pub const KEYC_TYPE_WHEELUP: Self = Self(9);
    pub const KEYC_TYPE_SECONDCLICK: Self = Self(10);
    pub const KEYC_TYPE_DOUBLECLICK: Self = Self(11);
    pub const KEYC_TYPE_TRIPLECLICK: Self = Self(12);
    pub const KEYC_TYPE_NOTYPE: Self = Self(13);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed {
    pub const C0_NUL: Self = Self(0);
    pub const C0_SOH: Self = Self(1);
    pub const C0_STX: Self = Self(2);
    pub const C0_ETX: Self = Self(3);
    pub const C0_EOT: Self = Self(4);
    pub const C0_ENQ: Self = Self(5);
    pub const C0_ASC: Self = Self(6);
    pub const C0_BEL: Self = Self(7);
    pub const C0_BS: Self = Self(8);
    pub const C0_HT: Self = Self(9);
    pub const C0_LF: Self = Self(10);
    pub const C0_VT: Self = Self(11);
    pub const C0_FF: Self = Self(12);
    pub const C0_CR: Self = Self(13);
    pub const C0_SO: Self = Self(14);
    pub const C0_SI: Self = Self(15);
    pub const C0_DLE: Self = Self(16);
    pub const C0_DC1: Self = Self(17);
    pub const C0_DC2: Self = Self(18);
    pub const C0_DC3: Self = Self(19);
    pub const C0_DC4: Self = Self(20);
    pub const C0_NAK: Self = Self(21);
    pub const C0_SYN: Self = Self(22);
    pub const C0_ETB: Self = Self(23);
    pub const C0_CAN: Self = Self(24);
    pub const C0_EM: Self = Self(25);
    pub const C0_SUB: Self = Self(26);
    pub const C0_ESC: Self = Self(27);
    pub const C0_FS: Self = Self(28);
    pub const C0_GS: Self = Self(29);
    pub const C0_RS: Self = Self(30);
    pub const C0_US: Self = Self(31);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_0(pub ::core::ffi::c_ulong);
impl C2Rust_Unnamed_0 {
    pub const KEYC_USER: Self = Self(4294967296);
    pub const KEYC_NONE: Self = Self(8589934592);
    pub const KEYC_UNKNOWN: Self = Self(8589934593);
    pub const KEYC_FOCUS_IN: Self = Self(8589934594);
    pub const KEYC_FOCUS_OUT: Self = Self(8589934595);
    pub const KEYC_ANY: Self = Self(8589934596);
    pub const KEYC_PASTE_START: Self = Self(8589934597);
    pub const KEYC_PASTE_END: Self = Self(8589934598);
    pub const KEYC_BSPACE: Self = Self(8589934599);
    pub const KEYC_F1: Self = Self(8589934600);
    pub const KEYC_F2: Self = Self(8589934601);
    pub const KEYC_F3: Self = Self(8589934602);
    pub const KEYC_F4: Self = Self(8589934603);
    pub const KEYC_F5: Self = Self(8589934604);
    pub const KEYC_F6: Self = Self(8589934605);
    pub const KEYC_F7: Self = Self(8589934606);
    pub const KEYC_F8: Self = Self(8589934607);
    pub const KEYC_F9: Self = Self(8589934608);
    pub const KEYC_F10: Self = Self(8589934609);
    pub const KEYC_F11: Self = Self(8589934610);
    pub const KEYC_F12: Self = Self(8589934611);
    pub const KEYC_IC: Self = Self(8589934612);
    pub const KEYC_DC: Self = Self(8589934613);
    pub const KEYC_HOME: Self = Self(8589934614);
    pub const KEYC_END: Self = Self(8589934615);
    pub const KEYC_NPAGE: Self = Self(8589934616);
    pub const KEYC_PPAGE: Self = Self(8589934617);
    pub const KEYC_BTAB: Self = Self(8589934618);
    pub const KEYC_UP: Self = Self(8589934619);
    pub const KEYC_DOWN: Self = Self(8589934620);
    pub const KEYC_LEFT: Self = Self(8589934621);
    pub const KEYC_RIGHT: Self = Self(8589934622);
    pub const KEYC_KP_SLASH: Self = Self(8589934623);
    pub const KEYC_KP_STAR: Self = Self(8589934624);
    pub const KEYC_KP_MINUS: Self = Self(8589934625);
    pub const KEYC_KP_SEVEN: Self = Self(8589934626);
    pub const KEYC_KP_EIGHT: Self = Self(8589934627);
    pub const KEYC_KP_NINE: Self = Self(8589934628);
    pub const KEYC_KP_PLUS: Self = Self(8589934629);
    pub const KEYC_KP_FOUR: Self = Self(8589934630);
    pub const KEYC_KP_FIVE: Self = Self(8589934631);
    pub const KEYC_KP_SIX: Self = Self(8589934632);
    pub const KEYC_KP_ONE: Self = Self(8589934633);
    pub const KEYC_KP_TWO: Self = Self(8589934634);
    pub const KEYC_KP_THREE: Self = Self(8589934635);
    pub const KEYC_KP_ENTER: Self = Self(8589934636);
    pub const KEYC_KP_ZERO: Self = Self(8589934637);
    pub const KEYC_KP_PERIOD: Self = Self(8589934638);
    pub const KEYC_REPORT_DARK_THEME: Self = Self(8589934639);
    pub const KEYC_REPORT_LIGHT_THEME: Self = Self(8589934640);
    pub const KEYC_MOUSE: Self = Self(8589934641);
    pub const KEYC_DRAGGING: Self = Self(8589934642);
    pub const KEYC_DOUBLECLICK: Self = Self(8589934643);
    pub const KEYC_MOUSEMOVE_PANE: Self = Self(12884901888);
    pub const KEYC_MOUSEMOVE1_PANE: Self = Self(12884902144);
    pub const KEYC_MOUSEMOVE2_PANE: Self = Self(12884902400);
    pub const KEYC_MOUSEMOVE3_PANE: Self = Self(12884902656);
    pub const KEYC_MOUSEMOVE6_PANE: Self = Self(12884903424);
    pub const KEYC_MOUSEMOVE7_PANE: Self = Self(12884903680);
    pub const KEYC_MOUSEMOVE8_PANE: Self = Self(12884903936);
    pub const KEYC_MOUSEMOVE9_PANE: Self = Self(12884904192);
    pub const KEYC_MOUSEMOVE10_PANE: Self = Self(12884904448);
    pub const KEYC_MOUSEMOVE11_PANE: Self = Self(12884904704);
    pub const KEYC_MOUSEMOVE_STATUS: Self = Self(12884901889);
    pub const KEYC_MOUSEMOVE1_STATUS: Self = Self(12884902145);
    pub const KEYC_MOUSEMOVE2_STATUS: Self = Self(12884902401);
    pub const KEYC_MOUSEMOVE3_STATUS: Self = Self(12884902657);
    pub const KEYC_MOUSEMOVE6_STATUS: Self = Self(12884903425);
    pub const KEYC_MOUSEMOVE7_STATUS: Self = Self(12884903681);
    pub const KEYC_MOUSEMOVE8_STATUS: Self = Self(12884903937);
    pub const KEYC_MOUSEMOVE9_STATUS: Self = Self(12884904193);
    pub const KEYC_MOUSEMOVE10_STATUS: Self = Self(12884904449);
    pub const KEYC_MOUSEMOVE11_STATUS: Self = Self(12884904705);
    pub const KEYC_MOUSEMOVE_STATUS_LEFT: Self = Self(12884901890);
    pub const KEYC_MOUSEMOVE1_STATUS_LEFT: Self = Self(12884902146);
    pub const KEYC_MOUSEMOVE2_STATUS_LEFT: Self = Self(12884902402);
    pub const KEYC_MOUSEMOVE3_STATUS_LEFT: Self = Self(12884902658);
    pub const KEYC_MOUSEMOVE6_STATUS_LEFT: Self = Self(12884903426);
    pub const KEYC_MOUSEMOVE7_STATUS_LEFT: Self = Self(12884903682);
    pub const KEYC_MOUSEMOVE8_STATUS_LEFT: Self = Self(12884903938);
    pub const KEYC_MOUSEMOVE9_STATUS_LEFT: Self = Self(12884904194);
    pub const KEYC_MOUSEMOVE10_STATUS_LEFT: Self = Self(12884904450);
    pub const KEYC_MOUSEMOVE11_STATUS_LEFT: Self = Self(12884904706);
    pub const KEYC_MOUSEMOVE_STATUS_RIGHT: Self = Self(12884901891);
    pub const KEYC_MOUSEMOVE1_STATUS_RIGHT: Self = Self(12884902147);
    pub const KEYC_MOUSEMOVE2_STATUS_RIGHT: Self = Self(12884902403);
    pub const KEYC_MOUSEMOVE3_STATUS_RIGHT: Self = Self(12884902659);
    pub const KEYC_MOUSEMOVE6_STATUS_RIGHT: Self = Self(12884903427);
    pub const KEYC_MOUSEMOVE7_STATUS_RIGHT: Self = Self(12884903683);
    pub const KEYC_MOUSEMOVE8_STATUS_RIGHT: Self = Self(12884903939);
    pub const KEYC_MOUSEMOVE9_STATUS_RIGHT: Self = Self(12884904195);
    pub const KEYC_MOUSEMOVE10_STATUS_RIGHT: Self = Self(12884904451);
    pub const KEYC_MOUSEMOVE11_STATUS_RIGHT: Self = Self(12884904707);
    pub const KEYC_MOUSEMOVE_STATUS_DEFAULT: Self = Self(12884901892);
    pub const KEYC_MOUSEMOVE1_STATUS_DEFAULT: Self = Self(12884902148);
    pub const KEYC_MOUSEMOVE2_STATUS_DEFAULT: Self = Self(12884902404);
    pub const KEYC_MOUSEMOVE3_STATUS_DEFAULT: Self = Self(12884902660);
    pub const KEYC_MOUSEMOVE6_STATUS_DEFAULT: Self = Self(12884903428);
    pub const KEYC_MOUSEMOVE7_STATUS_DEFAULT: Self = Self(12884903684);
    pub const KEYC_MOUSEMOVE8_STATUS_DEFAULT: Self = Self(12884903940);
    pub const KEYC_MOUSEMOVE9_STATUS_DEFAULT: Self = Self(12884904196);
    pub const KEYC_MOUSEMOVE10_STATUS_DEFAULT: Self = Self(12884904452);
    pub const KEYC_MOUSEMOVE11_STATUS_DEFAULT: Self = Self(12884904708);
    pub const KEYC_MOUSEMOVE_BORDER: Self = Self(12884901893);
    pub const KEYC_MOUSEMOVE1_BORDER: Self = Self(12884902149);
    pub const KEYC_MOUSEMOVE2_BORDER: Self = Self(12884902405);
    pub const KEYC_MOUSEMOVE3_BORDER: Self = Self(12884902661);
    pub const KEYC_MOUSEMOVE6_BORDER: Self = Self(12884903429);
    pub const KEYC_MOUSEMOVE7_BORDER: Self = Self(12884903685);
    pub const KEYC_MOUSEMOVE8_BORDER: Self = Self(12884903941);
    pub const KEYC_MOUSEMOVE9_BORDER: Self = Self(12884904197);
    pub const KEYC_MOUSEMOVE10_BORDER: Self = Self(12884904453);
    pub const KEYC_MOUSEMOVE11_BORDER: Self = Self(12884904709);
    pub const KEYC_MOUSEMOVE_SCROLLBAR_UP: Self = Self(12884901894);
    pub const KEYC_MOUSEMOVE1_SCROLLBAR_UP: Self = Self(12884902150);
    pub const KEYC_MOUSEMOVE2_SCROLLBAR_UP: Self = Self(12884902406);
    pub const KEYC_MOUSEMOVE3_SCROLLBAR_UP: Self = Self(12884902662);
    pub const KEYC_MOUSEMOVE6_SCROLLBAR_UP: Self = Self(12884903430);
    pub const KEYC_MOUSEMOVE7_SCROLLBAR_UP: Self = Self(12884903686);
    pub const KEYC_MOUSEMOVE8_SCROLLBAR_UP: Self = Self(12884903942);
    pub const KEYC_MOUSEMOVE9_SCROLLBAR_UP: Self = Self(12884904198);
    pub const KEYC_MOUSEMOVE10_SCROLLBAR_UP: Self = Self(12884904454);
    pub const KEYC_MOUSEMOVE11_SCROLLBAR_UP: Self = Self(12884904710);
    pub const KEYC_MOUSEMOVE_SCROLLBAR_SLIDER: Self = Self(12884901895);
    pub const KEYC_MOUSEMOVE1_SCROLLBAR_SLIDER: Self = Self(12884902151);
    pub const KEYC_MOUSEMOVE2_SCROLLBAR_SLIDER: Self = Self(12884902407);
    pub const KEYC_MOUSEMOVE3_SCROLLBAR_SLIDER: Self = Self(12884902663);
    pub const KEYC_MOUSEMOVE6_SCROLLBAR_SLIDER: Self = Self(12884903431);
    pub const KEYC_MOUSEMOVE7_SCROLLBAR_SLIDER: Self = Self(12884903687);
    pub const KEYC_MOUSEMOVE8_SCROLLBAR_SLIDER: Self = Self(12884903943);
    pub const KEYC_MOUSEMOVE9_SCROLLBAR_SLIDER: Self = Self(12884904199);
    pub const KEYC_MOUSEMOVE10_SCROLLBAR_SLIDER: Self = Self(12884904455);
    pub const KEYC_MOUSEMOVE11_SCROLLBAR_SLIDER: Self = Self(12884904711);
    pub const KEYC_MOUSEMOVE_SCROLLBAR_DOWN: Self = Self(12884901896);
    pub const KEYC_MOUSEMOVE1_SCROLLBAR_DOWN: Self = Self(12884902152);
    pub const KEYC_MOUSEMOVE2_SCROLLBAR_DOWN: Self = Self(12884902408);
    pub const KEYC_MOUSEMOVE3_SCROLLBAR_DOWN: Self = Self(12884902664);
    pub const KEYC_MOUSEMOVE6_SCROLLBAR_DOWN: Self = Self(12884903432);
    pub const KEYC_MOUSEMOVE7_SCROLLBAR_DOWN: Self = Self(12884903688);
    pub const KEYC_MOUSEMOVE8_SCROLLBAR_DOWN: Self = Self(12884903944);
    pub const KEYC_MOUSEMOVE9_SCROLLBAR_DOWN: Self = Self(12884904200);
    pub const KEYC_MOUSEMOVE10_SCROLLBAR_DOWN: Self = Self(12884904456);
    pub const KEYC_MOUSEMOVE11_SCROLLBAR_DOWN: Self = Self(12884904712);
    pub const KEYC_MOUSEMOVE_EMPTY: Self = Self(12884901897);
    pub const KEYC_MOUSEMOVE1_EMPTY: Self = Self(12884902153);
    pub const KEYC_MOUSEMOVE2_EMPTY: Self = Self(12884902409);
    pub const KEYC_MOUSEMOVE3_EMPTY: Self = Self(12884902665);
    pub const KEYC_MOUSEMOVE6_EMPTY: Self = Self(12884903433);
    pub const KEYC_MOUSEMOVE7_EMPTY: Self = Self(12884903689);
    pub const KEYC_MOUSEMOVE8_EMPTY: Self = Self(12884903945);
    pub const KEYC_MOUSEMOVE9_EMPTY: Self = Self(12884904201);
    pub const KEYC_MOUSEMOVE10_EMPTY: Self = Self(12884904457);
    pub const KEYC_MOUSEMOVE11_EMPTY: Self = Self(12884904713);
    pub const KEYC_MOUSEMOVE_CONTROL0: Self = Self(12884901898);
    pub const KEYC_MOUSEMOVE1_CONTROL0: Self = Self(12884902154);
    pub const KEYC_MOUSEMOVE2_CONTROL0: Self = Self(12884902410);
    pub const KEYC_MOUSEMOVE3_CONTROL0: Self = Self(12884902666);
    pub const KEYC_MOUSEMOVE6_CONTROL0: Self = Self(12884903434);
    pub const KEYC_MOUSEMOVE7_CONTROL0: Self = Self(12884903690);
    pub const KEYC_MOUSEMOVE8_CONTROL0: Self = Self(12884903946);
    pub const KEYC_MOUSEMOVE9_CONTROL0: Self = Self(12884904202);
    pub const KEYC_MOUSEMOVE10_CONTROL0: Self = Self(12884904458);
    pub const KEYC_MOUSEMOVE11_CONTROL0: Self = Self(12884904714);
    pub const KEYC_MOUSEMOVE_CONTROL1: Self = Self(12884901899);
    pub const KEYC_MOUSEMOVE1_CONTROL1: Self = Self(12884902155);
    pub const KEYC_MOUSEMOVE2_CONTROL1: Self = Self(12884902411);
    pub const KEYC_MOUSEMOVE3_CONTROL1: Self = Self(12884902667);
    pub const KEYC_MOUSEMOVE6_CONTROL1: Self = Self(12884903435);
    pub const KEYC_MOUSEMOVE7_CONTROL1: Self = Self(12884903691);
    pub const KEYC_MOUSEMOVE8_CONTROL1: Self = Self(12884903947);
    pub const KEYC_MOUSEMOVE9_CONTROL1: Self = Self(12884904203);
    pub const KEYC_MOUSEMOVE10_CONTROL1: Self = Self(12884904459);
    pub const KEYC_MOUSEMOVE11_CONTROL1: Self = Self(12884904715);
    pub const KEYC_MOUSEMOVE_CONTROL2: Self = Self(12884901900);
    pub const KEYC_MOUSEMOVE1_CONTROL2: Self = Self(12884902156);
    pub const KEYC_MOUSEMOVE2_CONTROL2: Self = Self(12884902412);
    pub const KEYC_MOUSEMOVE3_CONTROL2: Self = Self(12884902668);
    pub const KEYC_MOUSEMOVE6_CONTROL2: Self = Self(12884903436);
    pub const KEYC_MOUSEMOVE7_CONTROL2: Self = Self(12884903692);
    pub const KEYC_MOUSEMOVE8_CONTROL2: Self = Self(12884903948);
    pub const KEYC_MOUSEMOVE9_CONTROL2: Self = Self(12884904204);
    pub const KEYC_MOUSEMOVE10_CONTROL2: Self = Self(12884904460);
    pub const KEYC_MOUSEMOVE11_CONTROL2: Self = Self(12884904716);
    pub const KEYC_MOUSEMOVE_CONTROL3: Self = Self(12884901901);
    pub const KEYC_MOUSEMOVE1_CONTROL3: Self = Self(12884902157);
    pub const KEYC_MOUSEMOVE2_CONTROL3: Self = Self(12884902413);
    pub const KEYC_MOUSEMOVE3_CONTROL3: Self = Self(12884902669);
    pub const KEYC_MOUSEMOVE6_CONTROL3: Self = Self(12884903437);
    pub const KEYC_MOUSEMOVE7_CONTROL3: Self = Self(12884903693);
    pub const KEYC_MOUSEMOVE8_CONTROL3: Self = Self(12884903949);
    pub const KEYC_MOUSEMOVE9_CONTROL3: Self = Self(12884904205);
    pub const KEYC_MOUSEMOVE10_CONTROL3: Self = Self(12884904461);
    pub const KEYC_MOUSEMOVE11_CONTROL3: Self = Self(12884904717);
    pub const KEYC_MOUSEMOVE_CONTROL4: Self = Self(12884901902);
    pub const KEYC_MOUSEMOVE1_CONTROL4: Self = Self(12884902158);
    pub const KEYC_MOUSEMOVE2_CONTROL4: Self = Self(12884902414);
    pub const KEYC_MOUSEMOVE3_CONTROL4: Self = Self(12884902670);
    pub const KEYC_MOUSEMOVE6_CONTROL4: Self = Self(12884903438);
    pub const KEYC_MOUSEMOVE7_CONTROL4: Self = Self(12884903694);
    pub const KEYC_MOUSEMOVE8_CONTROL4: Self = Self(12884903950);
    pub const KEYC_MOUSEMOVE9_CONTROL4: Self = Self(12884904206);
    pub const KEYC_MOUSEMOVE10_CONTROL4: Self = Self(12884904462);
    pub const KEYC_MOUSEMOVE11_CONTROL4: Self = Self(12884904718);
    pub const KEYC_MOUSEMOVE_CONTROL5: Self = Self(12884901903);
    pub const KEYC_MOUSEMOVE1_CONTROL5: Self = Self(12884902159);
    pub const KEYC_MOUSEMOVE2_CONTROL5: Self = Self(12884902415);
    pub const KEYC_MOUSEMOVE3_CONTROL5: Self = Self(12884902671);
    pub const KEYC_MOUSEMOVE6_CONTROL5: Self = Self(12884903439);
    pub const KEYC_MOUSEMOVE7_CONTROL5: Self = Self(12884903695);
    pub const KEYC_MOUSEMOVE8_CONTROL5: Self = Self(12884903951);
    pub const KEYC_MOUSEMOVE9_CONTROL5: Self = Self(12884904207);
    pub const KEYC_MOUSEMOVE10_CONTROL5: Self = Self(12884904463);
    pub const KEYC_MOUSEMOVE11_CONTROL5: Self = Self(12884904719);
    pub const KEYC_MOUSEMOVE_CONTROL6: Self = Self(12884901904);
    pub const KEYC_MOUSEMOVE1_CONTROL6: Self = Self(12884902160);
    pub const KEYC_MOUSEMOVE2_CONTROL6: Self = Self(12884902416);
    pub const KEYC_MOUSEMOVE3_CONTROL6: Self = Self(12884902672);
    pub const KEYC_MOUSEMOVE6_CONTROL6: Self = Self(12884903440);
    pub const KEYC_MOUSEMOVE7_CONTROL6: Self = Self(12884903696);
    pub const KEYC_MOUSEMOVE8_CONTROL6: Self = Self(12884903952);
    pub const KEYC_MOUSEMOVE9_CONTROL6: Self = Self(12884904208);
    pub const KEYC_MOUSEMOVE10_CONTROL6: Self = Self(12884904464);
    pub const KEYC_MOUSEMOVE11_CONTROL6: Self = Self(12884904720);
    pub const KEYC_MOUSEMOVE_CONTROL7: Self = Self(12884901905);
    pub const KEYC_MOUSEMOVE1_CONTROL7: Self = Self(12884902161);
    pub const KEYC_MOUSEMOVE2_CONTROL7: Self = Self(12884902417);
    pub const KEYC_MOUSEMOVE3_CONTROL7: Self = Self(12884902673);
    pub const KEYC_MOUSEMOVE6_CONTROL7: Self = Self(12884903441);
    pub const KEYC_MOUSEMOVE7_CONTROL7: Self = Self(12884903697);
    pub const KEYC_MOUSEMOVE8_CONTROL7: Self = Self(12884903953);
    pub const KEYC_MOUSEMOVE9_CONTROL7: Self = Self(12884904209);
    pub const KEYC_MOUSEMOVE10_CONTROL7: Self = Self(12884904465);
    pub const KEYC_MOUSEMOVE11_CONTROL7: Self = Self(12884904721);
    pub const KEYC_MOUSEMOVE_CONTROL8: Self = Self(12884901906);
    pub const KEYC_MOUSEMOVE1_CONTROL8: Self = Self(12884902162);
    pub const KEYC_MOUSEMOVE2_CONTROL8: Self = Self(12884902418);
    pub const KEYC_MOUSEMOVE3_CONTROL8: Self = Self(12884902674);
    pub const KEYC_MOUSEMOVE6_CONTROL8: Self = Self(12884903442);
    pub const KEYC_MOUSEMOVE7_CONTROL8: Self = Self(12884903698);
    pub const KEYC_MOUSEMOVE8_CONTROL8: Self = Self(12884903954);
    pub const KEYC_MOUSEMOVE9_CONTROL8: Self = Self(12884904210);
    pub const KEYC_MOUSEMOVE10_CONTROL8: Self = Self(12884904466);
    pub const KEYC_MOUSEMOVE11_CONTROL8: Self = Self(12884904722);
    pub const KEYC_MOUSEMOVE_CONTROL9: Self = Self(12884901907);
    pub const KEYC_MOUSEMOVE1_CONTROL9: Self = Self(12884902163);
    pub const KEYC_MOUSEMOVE2_CONTROL9: Self = Self(12884902419);
    pub const KEYC_MOUSEMOVE3_CONTROL9: Self = Self(12884902675);
    pub const KEYC_MOUSEMOVE6_CONTROL9: Self = Self(12884903443);
    pub const KEYC_MOUSEMOVE7_CONTROL9: Self = Self(12884903699);
    pub const KEYC_MOUSEMOVE8_CONTROL9: Self = Self(12884903955);
    pub const KEYC_MOUSEMOVE9_CONTROL9: Self = Self(12884904211);
    pub const KEYC_MOUSEMOVE10_CONTROL9: Self = Self(12884904467);
    pub const KEYC_MOUSEMOVE11_CONTROL9: Self = Self(12884904723);
    pub const KEYC_WHEELDOWN_PANE: Self = Self(34359738368);
    pub const KEYC_WHEELDOWN1_PANE: Self = Self(34359738624);
    pub const KEYC_WHEELDOWN2_PANE: Self = Self(34359738880);
    pub const KEYC_WHEELDOWN3_PANE: Self = Self(34359739136);
    pub const KEYC_WHEELDOWN6_PANE: Self = Self(34359739904);
    pub const KEYC_WHEELDOWN7_PANE: Self = Self(34359740160);
    pub const KEYC_WHEELDOWN8_PANE: Self = Self(34359740416);
    pub const KEYC_WHEELDOWN9_PANE: Self = Self(34359740672);
    pub const KEYC_WHEELDOWN10_PANE: Self = Self(34359740928);
    pub const KEYC_WHEELDOWN11_PANE: Self = Self(34359741184);
    pub const KEYC_WHEELDOWN_STATUS: Self = Self(34359738369);
    pub const KEYC_WHEELDOWN1_STATUS: Self = Self(34359738625);
    pub const KEYC_WHEELDOWN2_STATUS: Self = Self(34359738881);
    pub const KEYC_WHEELDOWN3_STATUS: Self = Self(34359739137);
    pub const KEYC_WHEELDOWN6_STATUS: Self = Self(34359739905);
    pub const KEYC_WHEELDOWN7_STATUS: Self = Self(34359740161);
    pub const KEYC_WHEELDOWN8_STATUS: Self = Self(34359740417);
    pub const KEYC_WHEELDOWN9_STATUS: Self = Self(34359740673);
    pub const KEYC_WHEELDOWN10_STATUS: Self = Self(34359740929);
    pub const KEYC_WHEELDOWN11_STATUS: Self = Self(34359741185);
    pub const KEYC_WHEELDOWN_STATUS_LEFT: Self = Self(34359738370);
    pub const KEYC_WHEELDOWN1_STATUS_LEFT: Self = Self(34359738626);
    pub const KEYC_WHEELDOWN2_STATUS_LEFT: Self = Self(34359738882);
    pub const KEYC_WHEELDOWN3_STATUS_LEFT: Self = Self(34359739138);
    pub const KEYC_WHEELDOWN6_STATUS_LEFT: Self = Self(34359739906);
    pub const KEYC_WHEELDOWN7_STATUS_LEFT: Self = Self(34359740162);
    pub const KEYC_WHEELDOWN8_STATUS_LEFT: Self = Self(34359740418);
    pub const KEYC_WHEELDOWN9_STATUS_LEFT: Self = Self(34359740674);
    pub const KEYC_WHEELDOWN10_STATUS_LEFT: Self = Self(34359740930);
    pub const KEYC_WHEELDOWN11_STATUS_LEFT: Self = Self(34359741186);
    pub const KEYC_WHEELDOWN_STATUS_RIGHT: Self = Self(34359738371);
    pub const KEYC_WHEELDOWN1_STATUS_RIGHT: Self = Self(34359738627);
    pub const KEYC_WHEELDOWN2_STATUS_RIGHT: Self = Self(34359738883);
    pub const KEYC_WHEELDOWN3_STATUS_RIGHT: Self = Self(34359739139);
    pub const KEYC_WHEELDOWN6_STATUS_RIGHT: Self = Self(34359739907);
    pub const KEYC_WHEELDOWN7_STATUS_RIGHT: Self = Self(34359740163);
    pub const KEYC_WHEELDOWN8_STATUS_RIGHT: Self = Self(34359740419);
    pub const KEYC_WHEELDOWN9_STATUS_RIGHT: Self = Self(34359740675);
    pub const KEYC_WHEELDOWN10_STATUS_RIGHT: Self = Self(34359740931);
    pub const KEYC_WHEELDOWN11_STATUS_RIGHT: Self = Self(34359741187);
    pub const KEYC_WHEELDOWN_STATUS_DEFAULT: Self = Self(34359738372);
    pub const KEYC_WHEELDOWN1_STATUS_DEFAULT: Self = Self(34359738628);
    pub const KEYC_WHEELDOWN2_STATUS_DEFAULT: Self = Self(34359738884);
    pub const KEYC_WHEELDOWN3_STATUS_DEFAULT: Self = Self(34359739140);
    pub const KEYC_WHEELDOWN6_STATUS_DEFAULT: Self = Self(34359739908);
    pub const KEYC_WHEELDOWN7_STATUS_DEFAULT: Self = Self(34359740164);
    pub const KEYC_WHEELDOWN8_STATUS_DEFAULT: Self = Self(34359740420);
    pub const KEYC_WHEELDOWN9_STATUS_DEFAULT: Self = Self(34359740676);
    pub const KEYC_WHEELDOWN10_STATUS_DEFAULT: Self = Self(34359740932);
    pub const KEYC_WHEELDOWN11_STATUS_DEFAULT: Self = Self(34359741188);
    pub const KEYC_WHEELDOWN_BORDER: Self = Self(34359738373);
    pub const KEYC_WHEELDOWN1_BORDER: Self = Self(34359738629);
    pub const KEYC_WHEELDOWN2_BORDER: Self = Self(34359738885);
    pub const KEYC_WHEELDOWN3_BORDER: Self = Self(34359739141);
    pub const KEYC_WHEELDOWN6_BORDER: Self = Self(34359739909);
    pub const KEYC_WHEELDOWN7_BORDER: Self = Self(34359740165);
    pub const KEYC_WHEELDOWN8_BORDER: Self = Self(34359740421);
    pub const KEYC_WHEELDOWN9_BORDER: Self = Self(34359740677);
    pub const KEYC_WHEELDOWN10_BORDER: Self = Self(34359740933);
    pub const KEYC_WHEELDOWN11_BORDER: Self = Self(34359741189);
    pub const KEYC_WHEELDOWN_SCROLLBAR_UP: Self = Self(34359738374);
    pub const KEYC_WHEELDOWN1_SCROLLBAR_UP: Self = Self(34359738630);
    pub const KEYC_WHEELDOWN2_SCROLLBAR_UP: Self = Self(34359738886);
    pub const KEYC_WHEELDOWN3_SCROLLBAR_UP: Self = Self(34359739142);
    pub const KEYC_WHEELDOWN6_SCROLLBAR_UP: Self = Self(34359739910);
    pub const KEYC_WHEELDOWN7_SCROLLBAR_UP: Self = Self(34359740166);
    pub const KEYC_WHEELDOWN8_SCROLLBAR_UP: Self = Self(34359740422);
    pub const KEYC_WHEELDOWN9_SCROLLBAR_UP: Self = Self(34359740678);
    pub const KEYC_WHEELDOWN10_SCROLLBAR_UP: Self = Self(34359740934);
    pub const KEYC_WHEELDOWN11_SCROLLBAR_UP: Self = Self(34359741190);
    pub const KEYC_WHEELDOWN_SCROLLBAR_SLIDER: Self = Self(34359738375);
    pub const KEYC_WHEELDOWN1_SCROLLBAR_SLIDER: Self = Self(34359738631);
    pub const KEYC_WHEELDOWN2_SCROLLBAR_SLIDER: Self = Self(34359738887);
    pub const KEYC_WHEELDOWN3_SCROLLBAR_SLIDER: Self = Self(34359739143);
    pub const KEYC_WHEELDOWN6_SCROLLBAR_SLIDER: Self = Self(34359739911);
    pub const KEYC_WHEELDOWN7_SCROLLBAR_SLIDER: Self = Self(34359740167);
    pub const KEYC_WHEELDOWN8_SCROLLBAR_SLIDER: Self = Self(34359740423);
    pub const KEYC_WHEELDOWN9_SCROLLBAR_SLIDER: Self = Self(34359740679);
    pub const KEYC_WHEELDOWN10_SCROLLBAR_SLIDER: Self = Self(34359740935);
    pub const KEYC_WHEELDOWN11_SCROLLBAR_SLIDER: Self = Self(34359741191);
    pub const KEYC_WHEELDOWN_SCROLLBAR_DOWN: Self = Self(34359738376);
    pub const KEYC_WHEELDOWN1_SCROLLBAR_DOWN: Self = Self(34359738632);
    pub const KEYC_WHEELDOWN2_SCROLLBAR_DOWN: Self = Self(34359738888);
    pub const KEYC_WHEELDOWN3_SCROLLBAR_DOWN: Self = Self(34359739144);
    pub const KEYC_WHEELDOWN6_SCROLLBAR_DOWN: Self = Self(34359739912);
    pub const KEYC_WHEELDOWN7_SCROLLBAR_DOWN: Self = Self(34359740168);
    pub const KEYC_WHEELDOWN8_SCROLLBAR_DOWN: Self = Self(34359740424);
    pub const KEYC_WHEELDOWN9_SCROLLBAR_DOWN: Self = Self(34359740680);
    pub const KEYC_WHEELDOWN10_SCROLLBAR_DOWN: Self = Self(34359740936);
    pub const KEYC_WHEELDOWN11_SCROLLBAR_DOWN: Self = Self(34359741192);
    pub const KEYC_WHEELDOWN_EMPTY: Self = Self(34359738377);
    pub const KEYC_WHEELDOWN1_EMPTY: Self = Self(34359738633);
    pub const KEYC_WHEELDOWN2_EMPTY: Self = Self(34359738889);
    pub const KEYC_WHEELDOWN3_EMPTY: Self = Self(34359739145);
    pub const KEYC_WHEELDOWN6_EMPTY: Self = Self(34359739913);
    pub const KEYC_WHEELDOWN7_EMPTY: Self = Self(34359740169);
    pub const KEYC_WHEELDOWN8_EMPTY: Self = Self(34359740425);
    pub const KEYC_WHEELDOWN9_EMPTY: Self = Self(34359740681);
    pub const KEYC_WHEELDOWN10_EMPTY: Self = Self(34359740937);
    pub const KEYC_WHEELDOWN11_EMPTY: Self = Self(34359741193);
    pub const KEYC_WHEELDOWN_CONTROL0: Self = Self(34359738378);
    pub const KEYC_WHEELDOWN1_CONTROL0: Self = Self(34359738634);
    pub const KEYC_WHEELDOWN2_CONTROL0: Self = Self(34359738890);
    pub const KEYC_WHEELDOWN3_CONTROL0: Self = Self(34359739146);
    pub const KEYC_WHEELDOWN6_CONTROL0: Self = Self(34359739914);
    pub const KEYC_WHEELDOWN7_CONTROL0: Self = Self(34359740170);
    pub const KEYC_WHEELDOWN8_CONTROL0: Self = Self(34359740426);
    pub const KEYC_WHEELDOWN9_CONTROL0: Self = Self(34359740682);
    pub const KEYC_WHEELDOWN10_CONTROL0: Self = Self(34359740938);
    pub const KEYC_WHEELDOWN11_CONTROL0: Self = Self(34359741194);
    pub const KEYC_WHEELDOWN_CONTROL1: Self = Self(34359738379);
    pub const KEYC_WHEELDOWN1_CONTROL1: Self = Self(34359738635);
    pub const KEYC_WHEELDOWN2_CONTROL1: Self = Self(34359738891);
    pub const KEYC_WHEELDOWN3_CONTROL1: Self = Self(34359739147);
    pub const KEYC_WHEELDOWN6_CONTROL1: Self = Self(34359739915);
    pub const KEYC_WHEELDOWN7_CONTROL1: Self = Self(34359740171);
    pub const KEYC_WHEELDOWN8_CONTROL1: Self = Self(34359740427);
    pub const KEYC_WHEELDOWN9_CONTROL1: Self = Self(34359740683);
    pub const KEYC_WHEELDOWN10_CONTROL1: Self = Self(34359740939);
    pub const KEYC_WHEELDOWN11_CONTROL1: Self = Self(34359741195);
    pub const KEYC_WHEELDOWN_CONTROL2: Self = Self(34359738380);
    pub const KEYC_WHEELDOWN1_CONTROL2: Self = Self(34359738636);
    pub const KEYC_WHEELDOWN2_CONTROL2: Self = Self(34359738892);
    pub const KEYC_WHEELDOWN3_CONTROL2: Self = Self(34359739148);
    pub const KEYC_WHEELDOWN6_CONTROL2: Self = Self(34359739916);
    pub const KEYC_WHEELDOWN7_CONTROL2: Self = Self(34359740172);
    pub const KEYC_WHEELDOWN8_CONTROL2: Self = Self(34359740428);
    pub const KEYC_WHEELDOWN9_CONTROL2: Self = Self(34359740684);
    pub const KEYC_WHEELDOWN10_CONTROL2: Self = Self(34359740940);
    pub const KEYC_WHEELDOWN11_CONTROL2: Self = Self(34359741196);
    pub const KEYC_WHEELDOWN_CONTROL3: Self = Self(34359738381);
    pub const KEYC_WHEELDOWN1_CONTROL3: Self = Self(34359738637);
    pub const KEYC_WHEELDOWN2_CONTROL3: Self = Self(34359738893);
    pub const KEYC_WHEELDOWN3_CONTROL3: Self = Self(34359739149);
    pub const KEYC_WHEELDOWN6_CONTROL3: Self = Self(34359739917);
    pub const KEYC_WHEELDOWN7_CONTROL3: Self = Self(34359740173);
    pub const KEYC_WHEELDOWN8_CONTROL3: Self = Self(34359740429);
    pub const KEYC_WHEELDOWN9_CONTROL3: Self = Self(34359740685);
    pub const KEYC_WHEELDOWN10_CONTROL3: Self = Self(34359740941);
    pub const KEYC_WHEELDOWN11_CONTROL3: Self = Self(34359741197);
    pub const KEYC_WHEELDOWN_CONTROL4: Self = Self(34359738382);
    pub const KEYC_WHEELDOWN1_CONTROL4: Self = Self(34359738638);
    pub const KEYC_WHEELDOWN2_CONTROL4: Self = Self(34359738894);
    pub const KEYC_WHEELDOWN3_CONTROL4: Self = Self(34359739150);
    pub const KEYC_WHEELDOWN6_CONTROL4: Self = Self(34359739918);
    pub const KEYC_WHEELDOWN7_CONTROL4: Self = Self(34359740174);
    pub const KEYC_WHEELDOWN8_CONTROL4: Self = Self(34359740430);
    pub const KEYC_WHEELDOWN9_CONTROL4: Self = Self(34359740686);
    pub const KEYC_WHEELDOWN10_CONTROL4: Self = Self(34359740942);
    pub const KEYC_WHEELDOWN11_CONTROL4: Self = Self(34359741198);
    pub const KEYC_WHEELDOWN_CONTROL5: Self = Self(34359738383);
    pub const KEYC_WHEELDOWN1_CONTROL5: Self = Self(34359738639);
    pub const KEYC_WHEELDOWN2_CONTROL5: Self = Self(34359738895);
    pub const KEYC_WHEELDOWN3_CONTROL5: Self = Self(34359739151);
    pub const KEYC_WHEELDOWN6_CONTROL5: Self = Self(34359739919);
    pub const KEYC_WHEELDOWN7_CONTROL5: Self = Self(34359740175);
    pub const KEYC_WHEELDOWN8_CONTROL5: Self = Self(34359740431);
    pub const KEYC_WHEELDOWN9_CONTROL5: Self = Self(34359740687);
    pub const KEYC_WHEELDOWN10_CONTROL5: Self = Self(34359740943);
    pub const KEYC_WHEELDOWN11_CONTROL5: Self = Self(34359741199);
    pub const KEYC_WHEELDOWN_CONTROL6: Self = Self(34359738384);
    pub const KEYC_WHEELDOWN1_CONTROL6: Self = Self(34359738640);
    pub const KEYC_WHEELDOWN2_CONTROL6: Self = Self(34359738896);
    pub const KEYC_WHEELDOWN3_CONTROL6: Self = Self(34359739152);
    pub const KEYC_WHEELDOWN6_CONTROL6: Self = Self(34359739920);
    pub const KEYC_WHEELDOWN7_CONTROL6: Self = Self(34359740176);
    pub const KEYC_WHEELDOWN8_CONTROL6: Self = Self(34359740432);
    pub const KEYC_WHEELDOWN9_CONTROL6: Self = Self(34359740688);
    pub const KEYC_WHEELDOWN10_CONTROL6: Self = Self(34359740944);
    pub const KEYC_WHEELDOWN11_CONTROL6: Self = Self(34359741200);
    pub const KEYC_WHEELDOWN_CONTROL7: Self = Self(34359738385);
    pub const KEYC_WHEELDOWN1_CONTROL7: Self = Self(34359738641);
    pub const KEYC_WHEELDOWN2_CONTROL7: Self = Self(34359738897);
    pub const KEYC_WHEELDOWN3_CONTROL7: Self = Self(34359739153);
    pub const KEYC_WHEELDOWN6_CONTROL7: Self = Self(34359739921);
    pub const KEYC_WHEELDOWN7_CONTROL7: Self = Self(34359740177);
    pub const KEYC_WHEELDOWN8_CONTROL7: Self = Self(34359740433);
    pub const KEYC_WHEELDOWN9_CONTROL7: Self = Self(34359740689);
    pub const KEYC_WHEELDOWN10_CONTROL7: Self = Self(34359740945);
    pub const KEYC_WHEELDOWN11_CONTROL7: Self = Self(34359741201);
    pub const KEYC_WHEELDOWN_CONTROL8: Self = Self(34359738386);
    pub const KEYC_WHEELDOWN1_CONTROL8: Self = Self(34359738642);
    pub const KEYC_WHEELDOWN2_CONTROL8: Self = Self(34359738898);
    pub const KEYC_WHEELDOWN3_CONTROL8: Self = Self(34359739154);
    pub const KEYC_WHEELDOWN6_CONTROL8: Self = Self(34359739922);
    pub const KEYC_WHEELDOWN7_CONTROL8: Self = Self(34359740178);
    pub const KEYC_WHEELDOWN8_CONTROL8: Self = Self(34359740434);
    pub const KEYC_WHEELDOWN9_CONTROL8: Self = Self(34359740690);
    pub const KEYC_WHEELDOWN10_CONTROL8: Self = Self(34359740946);
    pub const KEYC_WHEELDOWN11_CONTROL8: Self = Self(34359741202);
    pub const KEYC_WHEELDOWN_CONTROL9: Self = Self(34359738387);
    pub const KEYC_WHEELDOWN1_CONTROL9: Self = Self(34359738643);
    pub const KEYC_WHEELDOWN2_CONTROL9: Self = Self(34359738899);
    pub const KEYC_WHEELDOWN3_CONTROL9: Self = Self(34359739155);
    pub const KEYC_WHEELDOWN6_CONTROL9: Self = Self(34359739923);
    pub const KEYC_WHEELDOWN7_CONTROL9: Self = Self(34359740179);
    pub const KEYC_WHEELDOWN8_CONTROL9: Self = Self(34359740435);
    pub const KEYC_WHEELDOWN9_CONTROL9: Self = Self(34359740691);
    pub const KEYC_WHEELDOWN10_CONTROL9: Self = Self(34359740947);
    pub const KEYC_WHEELDOWN11_CONTROL9: Self = Self(34359741203);
    pub const KEYC_WHEELUP_PANE: Self = Self(38654705664);
    pub const KEYC_WHEELUP1_PANE: Self = Self(38654705920);
    pub const KEYC_WHEELUP2_PANE: Self = Self(38654706176);
    pub const KEYC_WHEELUP3_PANE: Self = Self(38654706432);
    pub const KEYC_WHEELUP6_PANE: Self = Self(38654707200);
    pub const KEYC_WHEELUP7_PANE: Self = Self(38654707456);
    pub const KEYC_WHEELUP8_PANE: Self = Self(38654707712);
    pub const KEYC_WHEELUP9_PANE: Self = Self(38654707968);
    pub const KEYC_WHEELUP10_PANE: Self = Self(38654708224);
    pub const KEYC_WHEELUP11_PANE: Self = Self(38654708480);
    pub const KEYC_WHEELUP_STATUS: Self = Self(38654705665);
    pub const KEYC_WHEELUP1_STATUS: Self = Self(38654705921);
    pub const KEYC_WHEELUP2_STATUS: Self = Self(38654706177);
    pub const KEYC_WHEELUP3_STATUS: Self = Self(38654706433);
    pub const KEYC_WHEELUP6_STATUS: Self = Self(38654707201);
    pub const KEYC_WHEELUP7_STATUS: Self = Self(38654707457);
    pub const KEYC_WHEELUP8_STATUS: Self = Self(38654707713);
    pub const KEYC_WHEELUP9_STATUS: Self = Self(38654707969);
    pub const KEYC_WHEELUP10_STATUS: Self = Self(38654708225);
    pub const KEYC_WHEELUP11_STATUS: Self = Self(38654708481);
    pub const KEYC_WHEELUP_STATUS_LEFT: Self = Self(38654705666);
    pub const KEYC_WHEELUP1_STATUS_LEFT: Self = Self(38654705922);
    pub const KEYC_WHEELUP2_STATUS_LEFT: Self = Self(38654706178);
    pub const KEYC_WHEELUP3_STATUS_LEFT: Self = Self(38654706434);
    pub const KEYC_WHEELUP6_STATUS_LEFT: Self = Self(38654707202);
    pub const KEYC_WHEELUP7_STATUS_LEFT: Self = Self(38654707458);
    pub const KEYC_WHEELUP8_STATUS_LEFT: Self = Self(38654707714);
    pub const KEYC_WHEELUP9_STATUS_LEFT: Self = Self(38654707970);
    pub const KEYC_WHEELUP10_STATUS_LEFT: Self = Self(38654708226);
    pub const KEYC_WHEELUP11_STATUS_LEFT: Self = Self(38654708482);
    pub const KEYC_WHEELUP_STATUS_RIGHT: Self = Self(38654705667);
    pub const KEYC_WHEELUP1_STATUS_RIGHT: Self = Self(38654705923);
    pub const KEYC_WHEELUP2_STATUS_RIGHT: Self = Self(38654706179);
    pub const KEYC_WHEELUP3_STATUS_RIGHT: Self = Self(38654706435);
    pub const KEYC_WHEELUP6_STATUS_RIGHT: Self = Self(38654707203);
    pub const KEYC_WHEELUP7_STATUS_RIGHT: Self = Self(38654707459);
    pub const KEYC_WHEELUP8_STATUS_RIGHT: Self = Self(38654707715);
    pub const KEYC_WHEELUP9_STATUS_RIGHT: Self = Self(38654707971);
    pub const KEYC_WHEELUP10_STATUS_RIGHT: Self = Self(38654708227);
    pub const KEYC_WHEELUP11_STATUS_RIGHT: Self = Self(38654708483);
    pub const KEYC_WHEELUP_STATUS_DEFAULT: Self = Self(38654705668);
    pub const KEYC_WHEELUP1_STATUS_DEFAULT: Self = Self(38654705924);
    pub const KEYC_WHEELUP2_STATUS_DEFAULT: Self = Self(38654706180);
    pub const KEYC_WHEELUP3_STATUS_DEFAULT: Self = Self(38654706436);
    pub const KEYC_WHEELUP6_STATUS_DEFAULT: Self = Self(38654707204);
    pub const KEYC_WHEELUP7_STATUS_DEFAULT: Self = Self(38654707460);
    pub const KEYC_WHEELUP8_STATUS_DEFAULT: Self = Self(38654707716);
    pub const KEYC_WHEELUP9_STATUS_DEFAULT: Self = Self(38654707972);
    pub const KEYC_WHEELUP10_STATUS_DEFAULT: Self = Self(38654708228);
    pub const KEYC_WHEELUP11_STATUS_DEFAULT: Self = Self(38654708484);
    pub const KEYC_WHEELUP_BORDER: Self = Self(38654705669);
    pub const KEYC_WHEELUP1_BORDER: Self = Self(38654705925);
    pub const KEYC_WHEELUP2_BORDER: Self = Self(38654706181);
    pub const KEYC_WHEELUP3_BORDER: Self = Self(38654706437);
    pub const KEYC_WHEELUP6_BORDER: Self = Self(38654707205);
    pub const KEYC_WHEELUP7_BORDER: Self = Self(38654707461);
    pub const KEYC_WHEELUP8_BORDER: Self = Self(38654707717);
    pub const KEYC_WHEELUP9_BORDER: Self = Self(38654707973);
    pub const KEYC_WHEELUP10_BORDER: Self = Self(38654708229);
    pub const KEYC_WHEELUP11_BORDER: Self = Self(38654708485);
    pub const KEYC_WHEELUP_SCROLLBAR_UP: Self = Self(38654705670);
    pub const KEYC_WHEELUP1_SCROLLBAR_UP: Self = Self(38654705926);
    pub const KEYC_WHEELUP2_SCROLLBAR_UP: Self = Self(38654706182);
    pub const KEYC_WHEELUP3_SCROLLBAR_UP: Self = Self(38654706438);
    pub const KEYC_WHEELUP6_SCROLLBAR_UP: Self = Self(38654707206);
    pub const KEYC_WHEELUP7_SCROLLBAR_UP: Self = Self(38654707462);
    pub const KEYC_WHEELUP8_SCROLLBAR_UP: Self = Self(38654707718);
    pub const KEYC_WHEELUP9_SCROLLBAR_UP: Self = Self(38654707974);
    pub const KEYC_WHEELUP10_SCROLLBAR_UP: Self = Self(38654708230);
    pub const KEYC_WHEELUP11_SCROLLBAR_UP: Self = Self(38654708486);
    pub const KEYC_WHEELUP_SCROLLBAR_SLIDER: Self = Self(38654705671);
    pub const KEYC_WHEELUP1_SCROLLBAR_SLIDER: Self = Self(38654705927);
    pub const KEYC_WHEELUP2_SCROLLBAR_SLIDER: Self = Self(38654706183);
    pub const KEYC_WHEELUP3_SCROLLBAR_SLIDER: Self = Self(38654706439);
    pub const KEYC_WHEELUP6_SCROLLBAR_SLIDER: Self = Self(38654707207);
    pub const KEYC_WHEELUP7_SCROLLBAR_SLIDER: Self = Self(38654707463);
    pub const KEYC_WHEELUP8_SCROLLBAR_SLIDER: Self = Self(38654707719);
    pub const KEYC_WHEELUP9_SCROLLBAR_SLIDER: Self = Self(38654707975);
    pub const KEYC_WHEELUP10_SCROLLBAR_SLIDER: Self = Self(38654708231);
    pub const KEYC_WHEELUP11_SCROLLBAR_SLIDER: Self = Self(38654708487);
    pub const KEYC_WHEELUP_SCROLLBAR_DOWN: Self = Self(38654705672);
    pub const KEYC_WHEELUP1_SCROLLBAR_DOWN: Self = Self(38654705928);
    pub const KEYC_WHEELUP2_SCROLLBAR_DOWN: Self = Self(38654706184);
    pub const KEYC_WHEELUP3_SCROLLBAR_DOWN: Self = Self(38654706440);
    pub const KEYC_WHEELUP6_SCROLLBAR_DOWN: Self = Self(38654707208);
    pub const KEYC_WHEELUP7_SCROLLBAR_DOWN: Self = Self(38654707464);
    pub const KEYC_WHEELUP8_SCROLLBAR_DOWN: Self = Self(38654707720);
    pub const KEYC_WHEELUP9_SCROLLBAR_DOWN: Self = Self(38654707976);
    pub const KEYC_WHEELUP10_SCROLLBAR_DOWN: Self = Self(38654708232);
    pub const KEYC_WHEELUP11_SCROLLBAR_DOWN: Self = Self(38654708488);
    pub const KEYC_WHEELUP_EMPTY: Self = Self(38654705673);
    pub const KEYC_WHEELUP1_EMPTY: Self = Self(38654705929);
    pub const KEYC_WHEELUP2_EMPTY: Self = Self(38654706185);
    pub const KEYC_WHEELUP3_EMPTY: Self = Self(38654706441);
    pub const KEYC_WHEELUP6_EMPTY: Self = Self(38654707209);
    pub const KEYC_WHEELUP7_EMPTY: Self = Self(38654707465);
    pub const KEYC_WHEELUP8_EMPTY: Self = Self(38654707721);
    pub const KEYC_WHEELUP9_EMPTY: Self = Self(38654707977);
    pub const KEYC_WHEELUP10_EMPTY: Self = Self(38654708233);
    pub const KEYC_WHEELUP11_EMPTY: Self = Self(38654708489);
    pub const KEYC_WHEELUP_CONTROL0: Self = Self(38654705674);
    pub const KEYC_WHEELUP1_CONTROL0: Self = Self(38654705930);
    pub const KEYC_WHEELUP2_CONTROL0: Self = Self(38654706186);
    pub const KEYC_WHEELUP3_CONTROL0: Self = Self(38654706442);
    pub const KEYC_WHEELUP6_CONTROL0: Self = Self(38654707210);
    pub const KEYC_WHEELUP7_CONTROL0: Self = Self(38654707466);
    pub const KEYC_WHEELUP8_CONTROL0: Self = Self(38654707722);
    pub const KEYC_WHEELUP9_CONTROL0: Self = Self(38654707978);
    pub const KEYC_WHEELUP10_CONTROL0: Self = Self(38654708234);
    pub const KEYC_WHEELUP11_CONTROL0: Self = Self(38654708490);
    pub const KEYC_WHEELUP_CONTROL1: Self = Self(38654705675);
    pub const KEYC_WHEELUP1_CONTROL1: Self = Self(38654705931);
    pub const KEYC_WHEELUP2_CONTROL1: Self = Self(38654706187);
    pub const KEYC_WHEELUP3_CONTROL1: Self = Self(38654706443);
    pub const KEYC_WHEELUP6_CONTROL1: Self = Self(38654707211);
    pub const KEYC_WHEELUP7_CONTROL1: Self = Self(38654707467);
    pub const KEYC_WHEELUP8_CONTROL1: Self = Self(38654707723);
    pub const KEYC_WHEELUP9_CONTROL1: Self = Self(38654707979);
    pub const KEYC_WHEELUP10_CONTROL1: Self = Self(38654708235);
    pub const KEYC_WHEELUP11_CONTROL1: Self = Self(38654708491);
    pub const KEYC_WHEELUP_CONTROL2: Self = Self(38654705676);
    pub const KEYC_WHEELUP1_CONTROL2: Self = Self(38654705932);
    pub const KEYC_WHEELUP2_CONTROL2: Self = Self(38654706188);
    pub const KEYC_WHEELUP3_CONTROL2: Self = Self(38654706444);
    pub const KEYC_WHEELUP6_CONTROL2: Self = Self(38654707212);
    pub const KEYC_WHEELUP7_CONTROL2: Self = Self(38654707468);
    pub const KEYC_WHEELUP8_CONTROL2: Self = Self(38654707724);
    pub const KEYC_WHEELUP9_CONTROL2: Self = Self(38654707980);
    pub const KEYC_WHEELUP10_CONTROL2: Self = Self(38654708236);
    pub const KEYC_WHEELUP11_CONTROL2: Self = Self(38654708492);
    pub const KEYC_WHEELUP_CONTROL3: Self = Self(38654705677);
    pub const KEYC_WHEELUP1_CONTROL3: Self = Self(38654705933);
    pub const KEYC_WHEELUP2_CONTROL3: Self = Self(38654706189);
    pub const KEYC_WHEELUP3_CONTROL3: Self = Self(38654706445);
    pub const KEYC_WHEELUP6_CONTROL3: Self = Self(38654707213);
    pub const KEYC_WHEELUP7_CONTROL3: Self = Self(38654707469);
    pub const KEYC_WHEELUP8_CONTROL3: Self = Self(38654707725);
    pub const KEYC_WHEELUP9_CONTROL3: Self = Self(38654707981);
    pub const KEYC_WHEELUP10_CONTROL3: Self = Self(38654708237);
    pub const KEYC_WHEELUP11_CONTROL3: Self = Self(38654708493);
    pub const KEYC_WHEELUP_CONTROL4: Self = Self(38654705678);
    pub const KEYC_WHEELUP1_CONTROL4: Self = Self(38654705934);
    pub const KEYC_WHEELUP2_CONTROL4: Self = Self(38654706190);
    pub const KEYC_WHEELUP3_CONTROL4: Self = Self(38654706446);
    pub const KEYC_WHEELUP6_CONTROL4: Self = Self(38654707214);
    pub const KEYC_WHEELUP7_CONTROL4: Self = Self(38654707470);
    pub const KEYC_WHEELUP8_CONTROL4: Self = Self(38654707726);
    pub const KEYC_WHEELUP9_CONTROL4: Self = Self(38654707982);
    pub const KEYC_WHEELUP10_CONTROL4: Self = Self(38654708238);
    pub const KEYC_WHEELUP11_CONTROL4: Self = Self(38654708494);
    pub const KEYC_WHEELUP_CONTROL5: Self = Self(38654705679);
    pub const KEYC_WHEELUP1_CONTROL5: Self = Self(38654705935);
    pub const KEYC_WHEELUP2_CONTROL5: Self = Self(38654706191);
    pub const KEYC_WHEELUP3_CONTROL5: Self = Self(38654706447);
    pub const KEYC_WHEELUP6_CONTROL5: Self = Self(38654707215);
    pub const KEYC_WHEELUP7_CONTROL5: Self = Self(38654707471);
    pub const KEYC_WHEELUP8_CONTROL5: Self = Self(38654707727);
    pub const KEYC_WHEELUP9_CONTROL5: Self = Self(38654707983);
    pub const KEYC_WHEELUP10_CONTROL5: Self = Self(38654708239);
    pub const KEYC_WHEELUP11_CONTROL5: Self = Self(38654708495);
    pub const KEYC_WHEELUP_CONTROL6: Self = Self(38654705680);
    pub const KEYC_WHEELUP1_CONTROL6: Self = Self(38654705936);
    pub const KEYC_WHEELUP2_CONTROL6: Self = Self(38654706192);
    pub const KEYC_WHEELUP3_CONTROL6: Self = Self(38654706448);
    pub const KEYC_WHEELUP6_CONTROL6: Self = Self(38654707216);
    pub const KEYC_WHEELUP7_CONTROL6: Self = Self(38654707472);
    pub const KEYC_WHEELUP8_CONTROL6: Self = Self(38654707728);
    pub const KEYC_WHEELUP9_CONTROL6: Self = Self(38654707984);
    pub const KEYC_WHEELUP10_CONTROL6: Self = Self(38654708240);
    pub const KEYC_WHEELUP11_CONTROL6: Self = Self(38654708496);
    pub const KEYC_WHEELUP_CONTROL7: Self = Self(38654705681);
    pub const KEYC_WHEELUP1_CONTROL7: Self = Self(38654705937);
    pub const KEYC_WHEELUP2_CONTROL7: Self = Self(38654706193);
    pub const KEYC_WHEELUP3_CONTROL7: Self = Self(38654706449);
    pub const KEYC_WHEELUP6_CONTROL7: Self = Self(38654707217);
    pub const KEYC_WHEELUP7_CONTROL7: Self = Self(38654707473);
    pub const KEYC_WHEELUP8_CONTROL7: Self = Self(38654707729);
    pub const KEYC_WHEELUP9_CONTROL7: Self = Self(38654707985);
    pub const KEYC_WHEELUP10_CONTROL7: Self = Self(38654708241);
    pub const KEYC_WHEELUP11_CONTROL7: Self = Self(38654708497);
    pub const KEYC_WHEELUP_CONTROL8: Self = Self(38654705682);
    pub const KEYC_WHEELUP1_CONTROL8: Self = Self(38654705938);
    pub const KEYC_WHEELUP2_CONTROL8: Self = Self(38654706194);
    pub const KEYC_WHEELUP3_CONTROL8: Self = Self(38654706450);
    pub const KEYC_WHEELUP6_CONTROL8: Self = Self(38654707218);
    pub const KEYC_WHEELUP7_CONTROL8: Self = Self(38654707474);
    pub const KEYC_WHEELUP8_CONTROL8: Self = Self(38654707730);
    pub const KEYC_WHEELUP9_CONTROL8: Self = Self(38654707986);
    pub const KEYC_WHEELUP10_CONTROL8: Self = Self(38654708242);
    pub const KEYC_WHEELUP11_CONTROL8: Self = Self(38654708498);
    pub const KEYC_WHEELUP_CONTROL9: Self = Self(38654705683);
    pub const KEYC_WHEELUP1_CONTROL9: Self = Self(38654705939);
    pub const KEYC_WHEELUP2_CONTROL9: Self = Self(38654706195);
    pub const KEYC_WHEELUP3_CONTROL9: Self = Self(38654706451);
    pub const KEYC_WHEELUP6_CONTROL9: Self = Self(38654707219);
    pub const KEYC_WHEELUP7_CONTROL9: Self = Self(38654707475);
    pub const KEYC_WHEELUP8_CONTROL9: Self = Self(38654707731);
    pub const KEYC_WHEELUP9_CONTROL9: Self = Self(38654707987);
    pub const KEYC_WHEELUP10_CONTROL9: Self = Self(38654708243);
    pub const KEYC_WHEELUP11_CONTROL9: Self = Self(38654708499);
    pub const KEYC_MOUSEDOWN_PANE: Self = Self(17179869184);
    pub const KEYC_MOUSEDOWN1_PANE: Self = Self(17179869440);
    pub const KEYC_MOUSEDOWN2_PANE: Self = Self(17179869696);
    pub const KEYC_MOUSEDOWN3_PANE: Self = Self(17179869952);
    pub const KEYC_MOUSEDOWN6_PANE: Self = Self(17179870720);
    pub const KEYC_MOUSEDOWN7_PANE: Self = Self(17179870976);
    pub const KEYC_MOUSEDOWN8_PANE: Self = Self(17179871232);
    pub const KEYC_MOUSEDOWN9_PANE: Self = Self(17179871488);
    pub const KEYC_MOUSEDOWN10_PANE: Self = Self(17179871744);
    pub const KEYC_MOUSEDOWN11_PANE: Self = Self(17179872000);
    pub const KEYC_MOUSEDOWN_STATUS: Self = Self(17179869185);
    pub const KEYC_MOUSEDOWN1_STATUS: Self = Self(17179869441);
    pub const KEYC_MOUSEDOWN2_STATUS: Self = Self(17179869697);
    pub const KEYC_MOUSEDOWN3_STATUS: Self = Self(17179869953);
    pub const KEYC_MOUSEDOWN6_STATUS: Self = Self(17179870721);
    pub const KEYC_MOUSEDOWN7_STATUS: Self = Self(17179870977);
    pub const KEYC_MOUSEDOWN8_STATUS: Self = Self(17179871233);
    pub const KEYC_MOUSEDOWN9_STATUS: Self = Self(17179871489);
    pub const KEYC_MOUSEDOWN10_STATUS: Self = Self(17179871745);
    pub const KEYC_MOUSEDOWN11_STATUS: Self = Self(17179872001);
    pub const KEYC_MOUSEDOWN_STATUS_LEFT: Self = Self(17179869186);
    pub const KEYC_MOUSEDOWN1_STATUS_LEFT: Self = Self(17179869442);
    pub const KEYC_MOUSEDOWN2_STATUS_LEFT: Self = Self(17179869698);
    pub const KEYC_MOUSEDOWN3_STATUS_LEFT: Self = Self(17179869954);
    pub const KEYC_MOUSEDOWN6_STATUS_LEFT: Self = Self(17179870722);
    pub const KEYC_MOUSEDOWN7_STATUS_LEFT: Self = Self(17179870978);
    pub const KEYC_MOUSEDOWN8_STATUS_LEFT: Self = Self(17179871234);
    pub const KEYC_MOUSEDOWN9_STATUS_LEFT: Self = Self(17179871490);
    pub const KEYC_MOUSEDOWN10_STATUS_LEFT: Self = Self(17179871746);
    pub const KEYC_MOUSEDOWN11_STATUS_LEFT: Self = Self(17179872002);
    pub const KEYC_MOUSEDOWN_STATUS_RIGHT: Self = Self(17179869187);
    pub const KEYC_MOUSEDOWN1_STATUS_RIGHT: Self = Self(17179869443);
    pub const KEYC_MOUSEDOWN2_STATUS_RIGHT: Self = Self(17179869699);
    pub const KEYC_MOUSEDOWN3_STATUS_RIGHT: Self = Self(17179869955);
    pub const KEYC_MOUSEDOWN6_STATUS_RIGHT: Self = Self(17179870723);
    pub const KEYC_MOUSEDOWN7_STATUS_RIGHT: Self = Self(17179870979);
    pub const KEYC_MOUSEDOWN8_STATUS_RIGHT: Self = Self(17179871235);
    pub const KEYC_MOUSEDOWN9_STATUS_RIGHT: Self = Self(17179871491);
    pub const KEYC_MOUSEDOWN10_STATUS_RIGHT: Self = Self(17179871747);
    pub const KEYC_MOUSEDOWN11_STATUS_RIGHT: Self = Self(17179872003);
    pub const KEYC_MOUSEDOWN_STATUS_DEFAULT: Self = Self(17179869188);
    pub const KEYC_MOUSEDOWN1_STATUS_DEFAULT: Self = Self(17179869444);
    pub const KEYC_MOUSEDOWN2_STATUS_DEFAULT: Self = Self(17179869700);
    pub const KEYC_MOUSEDOWN3_STATUS_DEFAULT: Self = Self(17179869956);
    pub const KEYC_MOUSEDOWN6_STATUS_DEFAULT: Self = Self(17179870724);
    pub const KEYC_MOUSEDOWN7_STATUS_DEFAULT: Self = Self(17179870980);
    pub const KEYC_MOUSEDOWN8_STATUS_DEFAULT: Self = Self(17179871236);
    pub const KEYC_MOUSEDOWN9_STATUS_DEFAULT: Self = Self(17179871492);
    pub const KEYC_MOUSEDOWN10_STATUS_DEFAULT: Self = Self(17179871748);
    pub const KEYC_MOUSEDOWN11_STATUS_DEFAULT: Self = Self(17179872004);
    pub const KEYC_MOUSEDOWN_BORDER: Self = Self(17179869189);
    pub const KEYC_MOUSEDOWN1_BORDER: Self = Self(17179869445);
    pub const KEYC_MOUSEDOWN2_BORDER: Self = Self(17179869701);
    pub const KEYC_MOUSEDOWN3_BORDER: Self = Self(17179869957);
    pub const KEYC_MOUSEDOWN6_BORDER: Self = Self(17179870725);
    pub const KEYC_MOUSEDOWN7_BORDER: Self = Self(17179870981);
    pub const KEYC_MOUSEDOWN8_BORDER: Self = Self(17179871237);
    pub const KEYC_MOUSEDOWN9_BORDER: Self = Self(17179871493);
    pub const KEYC_MOUSEDOWN10_BORDER: Self = Self(17179871749);
    pub const KEYC_MOUSEDOWN11_BORDER: Self = Self(17179872005);
    pub const KEYC_MOUSEDOWN_SCROLLBAR_UP: Self = Self(17179869190);
    pub const KEYC_MOUSEDOWN1_SCROLLBAR_UP: Self = Self(17179869446);
    pub const KEYC_MOUSEDOWN2_SCROLLBAR_UP: Self = Self(17179869702);
    pub const KEYC_MOUSEDOWN3_SCROLLBAR_UP: Self = Self(17179869958);
    pub const KEYC_MOUSEDOWN6_SCROLLBAR_UP: Self = Self(17179870726);
    pub const KEYC_MOUSEDOWN7_SCROLLBAR_UP: Self = Self(17179870982);
    pub const KEYC_MOUSEDOWN8_SCROLLBAR_UP: Self = Self(17179871238);
    pub const KEYC_MOUSEDOWN9_SCROLLBAR_UP: Self = Self(17179871494);
    pub const KEYC_MOUSEDOWN10_SCROLLBAR_UP: Self = Self(17179871750);
    pub const KEYC_MOUSEDOWN11_SCROLLBAR_UP: Self = Self(17179872006);
    pub const KEYC_MOUSEDOWN_SCROLLBAR_SLIDER: Self = Self(17179869191);
    pub const KEYC_MOUSEDOWN1_SCROLLBAR_SLIDER: Self = Self(17179869447);
    pub const KEYC_MOUSEDOWN2_SCROLLBAR_SLIDER: Self = Self(17179869703);
    pub const KEYC_MOUSEDOWN3_SCROLLBAR_SLIDER: Self = Self(17179869959);
    pub const KEYC_MOUSEDOWN6_SCROLLBAR_SLIDER: Self = Self(17179870727);
    pub const KEYC_MOUSEDOWN7_SCROLLBAR_SLIDER: Self = Self(17179870983);
    pub const KEYC_MOUSEDOWN8_SCROLLBAR_SLIDER: Self = Self(17179871239);
    pub const KEYC_MOUSEDOWN9_SCROLLBAR_SLIDER: Self = Self(17179871495);
    pub const KEYC_MOUSEDOWN10_SCROLLBAR_SLIDER: Self = Self(17179871751);
    pub const KEYC_MOUSEDOWN11_SCROLLBAR_SLIDER: Self = Self(17179872007);
    pub const KEYC_MOUSEDOWN_SCROLLBAR_DOWN: Self = Self(17179869192);
    pub const KEYC_MOUSEDOWN1_SCROLLBAR_DOWN: Self = Self(17179869448);
    pub const KEYC_MOUSEDOWN2_SCROLLBAR_DOWN: Self = Self(17179869704);
    pub const KEYC_MOUSEDOWN3_SCROLLBAR_DOWN: Self = Self(17179869960);
    pub const KEYC_MOUSEDOWN6_SCROLLBAR_DOWN: Self = Self(17179870728);
    pub const KEYC_MOUSEDOWN7_SCROLLBAR_DOWN: Self = Self(17179870984);
    pub const KEYC_MOUSEDOWN8_SCROLLBAR_DOWN: Self = Self(17179871240);
    pub const KEYC_MOUSEDOWN9_SCROLLBAR_DOWN: Self = Self(17179871496);
    pub const KEYC_MOUSEDOWN10_SCROLLBAR_DOWN: Self = Self(17179871752);
    pub const KEYC_MOUSEDOWN11_SCROLLBAR_DOWN: Self = Self(17179872008);
    pub const KEYC_MOUSEDOWN_EMPTY: Self = Self(17179869193);
    pub const KEYC_MOUSEDOWN1_EMPTY: Self = Self(17179869449);
    pub const KEYC_MOUSEDOWN2_EMPTY: Self = Self(17179869705);
    pub const KEYC_MOUSEDOWN3_EMPTY: Self = Self(17179869961);
    pub const KEYC_MOUSEDOWN6_EMPTY: Self = Self(17179870729);
    pub const KEYC_MOUSEDOWN7_EMPTY: Self = Self(17179870985);
    pub const KEYC_MOUSEDOWN8_EMPTY: Self = Self(17179871241);
    pub const KEYC_MOUSEDOWN9_EMPTY: Self = Self(17179871497);
    pub const KEYC_MOUSEDOWN10_EMPTY: Self = Self(17179871753);
    pub const KEYC_MOUSEDOWN11_EMPTY: Self = Self(17179872009);
    pub const KEYC_MOUSEDOWN_CONTROL0: Self = Self(17179869194);
    pub const KEYC_MOUSEDOWN1_CONTROL0: Self = Self(17179869450);
    pub const KEYC_MOUSEDOWN2_CONTROL0: Self = Self(17179869706);
    pub const KEYC_MOUSEDOWN3_CONTROL0: Self = Self(17179869962);
    pub const KEYC_MOUSEDOWN6_CONTROL0: Self = Self(17179870730);
    pub const KEYC_MOUSEDOWN7_CONTROL0: Self = Self(17179870986);
    pub const KEYC_MOUSEDOWN8_CONTROL0: Self = Self(17179871242);
    pub const KEYC_MOUSEDOWN9_CONTROL0: Self = Self(17179871498);
    pub const KEYC_MOUSEDOWN10_CONTROL0: Self = Self(17179871754);
    pub const KEYC_MOUSEDOWN11_CONTROL0: Self = Self(17179872010);
    pub const KEYC_MOUSEDOWN_CONTROL1: Self = Self(17179869195);
    pub const KEYC_MOUSEDOWN1_CONTROL1: Self = Self(17179869451);
    pub const KEYC_MOUSEDOWN2_CONTROL1: Self = Self(17179869707);
    pub const KEYC_MOUSEDOWN3_CONTROL1: Self = Self(17179869963);
    pub const KEYC_MOUSEDOWN6_CONTROL1: Self = Self(17179870731);
    pub const KEYC_MOUSEDOWN7_CONTROL1: Self = Self(17179870987);
    pub const KEYC_MOUSEDOWN8_CONTROL1: Self = Self(17179871243);
    pub const KEYC_MOUSEDOWN9_CONTROL1: Self = Self(17179871499);
    pub const KEYC_MOUSEDOWN10_CONTROL1: Self = Self(17179871755);
    pub const KEYC_MOUSEDOWN11_CONTROL1: Self = Self(17179872011);
    pub const KEYC_MOUSEDOWN_CONTROL2: Self = Self(17179869196);
    pub const KEYC_MOUSEDOWN1_CONTROL2: Self = Self(17179869452);
    pub const KEYC_MOUSEDOWN2_CONTROL2: Self = Self(17179869708);
    pub const KEYC_MOUSEDOWN3_CONTROL2: Self = Self(17179869964);
    pub const KEYC_MOUSEDOWN6_CONTROL2: Self = Self(17179870732);
    pub const KEYC_MOUSEDOWN7_CONTROL2: Self = Self(17179870988);
    pub const KEYC_MOUSEDOWN8_CONTROL2: Self = Self(17179871244);
    pub const KEYC_MOUSEDOWN9_CONTROL2: Self = Self(17179871500);
    pub const KEYC_MOUSEDOWN10_CONTROL2: Self = Self(17179871756);
    pub const KEYC_MOUSEDOWN11_CONTROL2: Self = Self(17179872012);
    pub const KEYC_MOUSEDOWN_CONTROL3: Self = Self(17179869197);
    pub const KEYC_MOUSEDOWN1_CONTROL3: Self = Self(17179869453);
    pub const KEYC_MOUSEDOWN2_CONTROL3: Self = Self(17179869709);
    pub const KEYC_MOUSEDOWN3_CONTROL3: Self = Self(17179869965);
    pub const KEYC_MOUSEDOWN6_CONTROL3: Self = Self(17179870733);
    pub const KEYC_MOUSEDOWN7_CONTROL3: Self = Self(17179870989);
    pub const KEYC_MOUSEDOWN8_CONTROL3: Self = Self(17179871245);
    pub const KEYC_MOUSEDOWN9_CONTROL3: Self = Self(17179871501);
    pub const KEYC_MOUSEDOWN10_CONTROL3: Self = Self(17179871757);
    pub const KEYC_MOUSEDOWN11_CONTROL3: Self = Self(17179872013);
    pub const KEYC_MOUSEDOWN_CONTROL4: Self = Self(17179869198);
    pub const KEYC_MOUSEDOWN1_CONTROL4: Self = Self(17179869454);
    pub const KEYC_MOUSEDOWN2_CONTROL4: Self = Self(17179869710);
    pub const KEYC_MOUSEDOWN3_CONTROL4: Self = Self(17179869966);
    pub const KEYC_MOUSEDOWN6_CONTROL4: Self = Self(17179870734);
    pub const KEYC_MOUSEDOWN7_CONTROL4: Self = Self(17179870990);
    pub const KEYC_MOUSEDOWN8_CONTROL4: Self = Self(17179871246);
    pub const KEYC_MOUSEDOWN9_CONTROL4: Self = Self(17179871502);
    pub const KEYC_MOUSEDOWN10_CONTROL4: Self = Self(17179871758);
    pub const KEYC_MOUSEDOWN11_CONTROL4: Self = Self(17179872014);
    pub const KEYC_MOUSEDOWN_CONTROL5: Self = Self(17179869199);
    pub const KEYC_MOUSEDOWN1_CONTROL5: Self = Self(17179869455);
    pub const KEYC_MOUSEDOWN2_CONTROL5: Self = Self(17179869711);
    pub const KEYC_MOUSEDOWN3_CONTROL5: Self = Self(17179869967);
    pub const KEYC_MOUSEDOWN6_CONTROL5: Self = Self(17179870735);
    pub const KEYC_MOUSEDOWN7_CONTROL5: Self = Self(17179870991);
    pub const KEYC_MOUSEDOWN8_CONTROL5: Self = Self(17179871247);
    pub const KEYC_MOUSEDOWN9_CONTROL5: Self = Self(17179871503);
    pub const KEYC_MOUSEDOWN10_CONTROL5: Self = Self(17179871759);
    pub const KEYC_MOUSEDOWN11_CONTROL5: Self = Self(17179872015);
    pub const KEYC_MOUSEDOWN_CONTROL6: Self = Self(17179869200);
    pub const KEYC_MOUSEDOWN1_CONTROL6: Self = Self(17179869456);
    pub const KEYC_MOUSEDOWN2_CONTROL6: Self = Self(17179869712);
    pub const KEYC_MOUSEDOWN3_CONTROL6: Self = Self(17179869968);
    pub const KEYC_MOUSEDOWN6_CONTROL6: Self = Self(17179870736);
    pub const KEYC_MOUSEDOWN7_CONTROL6: Self = Self(17179870992);
    pub const KEYC_MOUSEDOWN8_CONTROL6: Self = Self(17179871248);
    pub const KEYC_MOUSEDOWN9_CONTROL6: Self = Self(17179871504);
    pub const KEYC_MOUSEDOWN10_CONTROL6: Self = Self(17179871760);
    pub const KEYC_MOUSEDOWN11_CONTROL6: Self = Self(17179872016);
    pub const KEYC_MOUSEDOWN_CONTROL7: Self = Self(17179869201);
    pub const KEYC_MOUSEDOWN1_CONTROL7: Self = Self(17179869457);
    pub const KEYC_MOUSEDOWN2_CONTROL7: Self = Self(17179869713);
    pub const KEYC_MOUSEDOWN3_CONTROL7: Self = Self(17179869969);
    pub const KEYC_MOUSEDOWN6_CONTROL7: Self = Self(17179870737);
    pub const KEYC_MOUSEDOWN7_CONTROL7: Self = Self(17179870993);
    pub const KEYC_MOUSEDOWN8_CONTROL7: Self = Self(17179871249);
    pub const KEYC_MOUSEDOWN9_CONTROL7: Self = Self(17179871505);
    pub const KEYC_MOUSEDOWN10_CONTROL7: Self = Self(17179871761);
    pub const KEYC_MOUSEDOWN11_CONTROL7: Self = Self(17179872017);
    pub const KEYC_MOUSEDOWN_CONTROL8: Self = Self(17179869202);
    pub const KEYC_MOUSEDOWN1_CONTROL8: Self = Self(17179869458);
    pub const KEYC_MOUSEDOWN2_CONTROL8: Self = Self(17179869714);
    pub const KEYC_MOUSEDOWN3_CONTROL8: Self = Self(17179869970);
    pub const KEYC_MOUSEDOWN6_CONTROL8: Self = Self(17179870738);
    pub const KEYC_MOUSEDOWN7_CONTROL8: Self = Self(17179870994);
    pub const KEYC_MOUSEDOWN8_CONTROL8: Self = Self(17179871250);
    pub const KEYC_MOUSEDOWN9_CONTROL8: Self = Self(17179871506);
    pub const KEYC_MOUSEDOWN10_CONTROL8: Self = Self(17179871762);
    pub const KEYC_MOUSEDOWN11_CONTROL8: Self = Self(17179872018);
    pub const KEYC_MOUSEDOWN_CONTROL9: Self = Self(17179869203);
    pub const KEYC_MOUSEDOWN1_CONTROL9: Self = Self(17179869459);
    pub const KEYC_MOUSEDOWN2_CONTROL9: Self = Self(17179869715);
    pub const KEYC_MOUSEDOWN3_CONTROL9: Self = Self(17179869971);
    pub const KEYC_MOUSEDOWN6_CONTROL9: Self = Self(17179870739);
    pub const KEYC_MOUSEDOWN7_CONTROL9: Self = Self(17179870995);
    pub const KEYC_MOUSEDOWN8_CONTROL9: Self = Self(17179871251);
    pub const KEYC_MOUSEDOWN9_CONTROL9: Self = Self(17179871507);
    pub const KEYC_MOUSEDOWN10_CONTROL9: Self = Self(17179871763);
    pub const KEYC_MOUSEDOWN11_CONTROL9: Self = Self(17179872019);
    pub const KEYC_MOUSEUP_PANE: Self = Self(21474836480);
    pub const KEYC_MOUSEUP1_PANE: Self = Self(21474836736);
    pub const KEYC_MOUSEUP2_PANE: Self = Self(21474836992);
    pub const KEYC_MOUSEUP3_PANE: Self = Self(21474837248);
    pub const KEYC_MOUSEUP6_PANE: Self = Self(21474838016);
    pub const KEYC_MOUSEUP7_PANE: Self = Self(21474838272);
    pub const KEYC_MOUSEUP8_PANE: Self = Self(21474838528);
    pub const KEYC_MOUSEUP9_PANE: Self = Self(21474838784);
    pub const KEYC_MOUSEUP10_PANE: Self = Self(21474839040);
    pub const KEYC_MOUSEUP11_PANE: Self = Self(21474839296);
    pub const KEYC_MOUSEUP_STATUS: Self = Self(21474836481);
    pub const KEYC_MOUSEUP1_STATUS: Self = Self(21474836737);
    pub const KEYC_MOUSEUP2_STATUS: Self = Self(21474836993);
    pub const KEYC_MOUSEUP3_STATUS: Self = Self(21474837249);
    pub const KEYC_MOUSEUP6_STATUS: Self = Self(21474838017);
    pub const KEYC_MOUSEUP7_STATUS: Self = Self(21474838273);
    pub const KEYC_MOUSEUP8_STATUS: Self = Self(21474838529);
    pub const KEYC_MOUSEUP9_STATUS: Self = Self(21474838785);
    pub const KEYC_MOUSEUP10_STATUS: Self = Self(21474839041);
    pub const KEYC_MOUSEUP11_STATUS: Self = Self(21474839297);
    pub const KEYC_MOUSEUP_STATUS_LEFT: Self = Self(21474836482);
    pub const KEYC_MOUSEUP1_STATUS_LEFT: Self = Self(21474836738);
    pub const KEYC_MOUSEUP2_STATUS_LEFT: Self = Self(21474836994);
    pub const KEYC_MOUSEUP3_STATUS_LEFT: Self = Self(21474837250);
    pub const KEYC_MOUSEUP6_STATUS_LEFT: Self = Self(21474838018);
    pub const KEYC_MOUSEUP7_STATUS_LEFT: Self = Self(21474838274);
    pub const KEYC_MOUSEUP8_STATUS_LEFT: Self = Self(21474838530);
    pub const KEYC_MOUSEUP9_STATUS_LEFT: Self = Self(21474838786);
    pub const KEYC_MOUSEUP10_STATUS_LEFT: Self = Self(21474839042);
    pub const KEYC_MOUSEUP11_STATUS_LEFT: Self = Self(21474839298);
    pub const KEYC_MOUSEUP_STATUS_RIGHT: Self = Self(21474836483);
    pub const KEYC_MOUSEUP1_STATUS_RIGHT: Self = Self(21474836739);
    pub const KEYC_MOUSEUP2_STATUS_RIGHT: Self = Self(21474836995);
    pub const KEYC_MOUSEUP3_STATUS_RIGHT: Self = Self(21474837251);
    pub const KEYC_MOUSEUP6_STATUS_RIGHT: Self = Self(21474838019);
    pub const KEYC_MOUSEUP7_STATUS_RIGHT: Self = Self(21474838275);
    pub const KEYC_MOUSEUP8_STATUS_RIGHT: Self = Self(21474838531);
    pub const KEYC_MOUSEUP9_STATUS_RIGHT: Self = Self(21474838787);
    pub const KEYC_MOUSEUP10_STATUS_RIGHT: Self = Self(21474839043);
    pub const KEYC_MOUSEUP11_STATUS_RIGHT: Self = Self(21474839299);
    pub const KEYC_MOUSEUP_STATUS_DEFAULT: Self = Self(21474836484);
    pub const KEYC_MOUSEUP1_STATUS_DEFAULT: Self = Self(21474836740);
    pub const KEYC_MOUSEUP2_STATUS_DEFAULT: Self = Self(21474836996);
    pub const KEYC_MOUSEUP3_STATUS_DEFAULT: Self = Self(21474837252);
    pub const KEYC_MOUSEUP6_STATUS_DEFAULT: Self = Self(21474838020);
    pub const KEYC_MOUSEUP7_STATUS_DEFAULT: Self = Self(21474838276);
    pub const KEYC_MOUSEUP8_STATUS_DEFAULT: Self = Self(21474838532);
    pub const KEYC_MOUSEUP9_STATUS_DEFAULT: Self = Self(21474838788);
    pub const KEYC_MOUSEUP10_STATUS_DEFAULT: Self = Self(21474839044);
    pub const KEYC_MOUSEUP11_STATUS_DEFAULT: Self = Self(21474839300);
    pub const KEYC_MOUSEUP_BORDER: Self = Self(21474836485);
    pub const KEYC_MOUSEUP1_BORDER: Self = Self(21474836741);
    pub const KEYC_MOUSEUP2_BORDER: Self = Self(21474836997);
    pub const KEYC_MOUSEUP3_BORDER: Self = Self(21474837253);
    pub const KEYC_MOUSEUP6_BORDER: Self = Self(21474838021);
    pub const KEYC_MOUSEUP7_BORDER: Self = Self(21474838277);
    pub const KEYC_MOUSEUP8_BORDER: Self = Self(21474838533);
    pub const KEYC_MOUSEUP9_BORDER: Self = Self(21474838789);
    pub const KEYC_MOUSEUP10_BORDER: Self = Self(21474839045);
    pub const KEYC_MOUSEUP11_BORDER: Self = Self(21474839301);
    pub const KEYC_MOUSEUP_SCROLLBAR_UP: Self = Self(21474836486);
    pub const KEYC_MOUSEUP1_SCROLLBAR_UP: Self = Self(21474836742);
    pub const KEYC_MOUSEUP2_SCROLLBAR_UP: Self = Self(21474836998);
    pub const KEYC_MOUSEUP3_SCROLLBAR_UP: Self = Self(21474837254);
    pub const KEYC_MOUSEUP6_SCROLLBAR_UP: Self = Self(21474838022);
    pub const KEYC_MOUSEUP7_SCROLLBAR_UP: Self = Self(21474838278);
    pub const KEYC_MOUSEUP8_SCROLLBAR_UP: Self = Self(21474838534);
    pub const KEYC_MOUSEUP9_SCROLLBAR_UP: Self = Self(21474838790);
    pub const KEYC_MOUSEUP10_SCROLLBAR_UP: Self = Self(21474839046);
    pub const KEYC_MOUSEUP11_SCROLLBAR_UP: Self = Self(21474839302);
    pub const KEYC_MOUSEUP_SCROLLBAR_SLIDER: Self = Self(21474836487);
    pub const KEYC_MOUSEUP1_SCROLLBAR_SLIDER: Self = Self(21474836743);
    pub const KEYC_MOUSEUP2_SCROLLBAR_SLIDER: Self = Self(21474836999);
    pub const KEYC_MOUSEUP3_SCROLLBAR_SLIDER: Self = Self(21474837255);
    pub const KEYC_MOUSEUP6_SCROLLBAR_SLIDER: Self = Self(21474838023);
    pub const KEYC_MOUSEUP7_SCROLLBAR_SLIDER: Self = Self(21474838279);
    pub const KEYC_MOUSEUP8_SCROLLBAR_SLIDER: Self = Self(21474838535);
    pub const KEYC_MOUSEUP9_SCROLLBAR_SLIDER: Self = Self(21474838791);
    pub const KEYC_MOUSEUP10_SCROLLBAR_SLIDER: Self = Self(21474839047);
    pub const KEYC_MOUSEUP11_SCROLLBAR_SLIDER: Self = Self(21474839303);
    pub const KEYC_MOUSEUP_SCROLLBAR_DOWN: Self = Self(21474836488);
    pub const KEYC_MOUSEUP1_SCROLLBAR_DOWN: Self = Self(21474836744);
    pub const KEYC_MOUSEUP2_SCROLLBAR_DOWN: Self = Self(21474837000);
    pub const KEYC_MOUSEUP3_SCROLLBAR_DOWN: Self = Self(21474837256);
    pub const KEYC_MOUSEUP6_SCROLLBAR_DOWN: Self = Self(21474838024);
    pub const KEYC_MOUSEUP7_SCROLLBAR_DOWN: Self = Self(21474838280);
    pub const KEYC_MOUSEUP8_SCROLLBAR_DOWN: Self = Self(21474838536);
    pub const KEYC_MOUSEUP9_SCROLLBAR_DOWN: Self = Self(21474838792);
    pub const KEYC_MOUSEUP10_SCROLLBAR_DOWN: Self = Self(21474839048);
    pub const KEYC_MOUSEUP11_SCROLLBAR_DOWN: Self = Self(21474839304);
    pub const KEYC_MOUSEUP_EMPTY: Self = Self(21474836489);
    pub const KEYC_MOUSEUP1_EMPTY: Self = Self(21474836745);
    pub const KEYC_MOUSEUP2_EMPTY: Self = Self(21474837001);
    pub const KEYC_MOUSEUP3_EMPTY: Self = Self(21474837257);
    pub const KEYC_MOUSEUP6_EMPTY: Self = Self(21474838025);
    pub const KEYC_MOUSEUP7_EMPTY: Self = Self(21474838281);
    pub const KEYC_MOUSEUP8_EMPTY: Self = Self(21474838537);
    pub const KEYC_MOUSEUP9_EMPTY: Self = Self(21474838793);
    pub const KEYC_MOUSEUP10_EMPTY: Self = Self(21474839049);
    pub const KEYC_MOUSEUP11_EMPTY: Self = Self(21474839305);
    pub const KEYC_MOUSEUP_CONTROL0: Self = Self(21474836490);
    pub const KEYC_MOUSEUP1_CONTROL0: Self = Self(21474836746);
    pub const KEYC_MOUSEUP2_CONTROL0: Self = Self(21474837002);
    pub const KEYC_MOUSEUP3_CONTROL0: Self = Self(21474837258);
    pub const KEYC_MOUSEUP6_CONTROL0: Self = Self(21474838026);
    pub const KEYC_MOUSEUP7_CONTROL0: Self = Self(21474838282);
    pub const KEYC_MOUSEUP8_CONTROL0: Self = Self(21474838538);
    pub const KEYC_MOUSEUP9_CONTROL0: Self = Self(21474838794);
    pub const KEYC_MOUSEUP10_CONTROL0: Self = Self(21474839050);
    pub const KEYC_MOUSEUP11_CONTROL0: Self = Self(21474839306);
    pub const KEYC_MOUSEUP_CONTROL1: Self = Self(21474836491);
    pub const KEYC_MOUSEUP1_CONTROL1: Self = Self(21474836747);
    pub const KEYC_MOUSEUP2_CONTROL1: Self = Self(21474837003);
    pub const KEYC_MOUSEUP3_CONTROL1: Self = Self(21474837259);
    pub const KEYC_MOUSEUP6_CONTROL1: Self = Self(21474838027);
    pub const KEYC_MOUSEUP7_CONTROL1: Self = Self(21474838283);
    pub const KEYC_MOUSEUP8_CONTROL1: Self = Self(21474838539);
    pub const KEYC_MOUSEUP9_CONTROL1: Self = Self(21474838795);
    pub const KEYC_MOUSEUP10_CONTROL1: Self = Self(21474839051);
    pub const KEYC_MOUSEUP11_CONTROL1: Self = Self(21474839307);
    pub const KEYC_MOUSEUP_CONTROL2: Self = Self(21474836492);
    pub const KEYC_MOUSEUP1_CONTROL2: Self = Self(21474836748);
    pub const KEYC_MOUSEUP2_CONTROL2: Self = Self(21474837004);
    pub const KEYC_MOUSEUP3_CONTROL2: Self = Self(21474837260);
    pub const KEYC_MOUSEUP6_CONTROL2: Self = Self(21474838028);
    pub const KEYC_MOUSEUP7_CONTROL2: Self = Self(21474838284);
    pub const KEYC_MOUSEUP8_CONTROL2: Self = Self(21474838540);
    pub const KEYC_MOUSEUP9_CONTROL2: Self = Self(21474838796);
    pub const KEYC_MOUSEUP10_CONTROL2: Self = Self(21474839052);
    pub const KEYC_MOUSEUP11_CONTROL2: Self = Self(21474839308);
    pub const KEYC_MOUSEUP_CONTROL3: Self = Self(21474836493);
    pub const KEYC_MOUSEUP1_CONTROL3: Self = Self(21474836749);
    pub const KEYC_MOUSEUP2_CONTROL3: Self = Self(21474837005);
    pub const KEYC_MOUSEUP3_CONTROL3: Self = Self(21474837261);
    pub const KEYC_MOUSEUP6_CONTROL3: Self = Self(21474838029);
    pub const KEYC_MOUSEUP7_CONTROL3: Self = Self(21474838285);
    pub const KEYC_MOUSEUP8_CONTROL3: Self = Self(21474838541);
    pub const KEYC_MOUSEUP9_CONTROL3: Self = Self(21474838797);
    pub const KEYC_MOUSEUP10_CONTROL3: Self = Self(21474839053);
    pub const KEYC_MOUSEUP11_CONTROL3: Self = Self(21474839309);
    pub const KEYC_MOUSEUP_CONTROL4: Self = Self(21474836494);
    pub const KEYC_MOUSEUP1_CONTROL4: Self = Self(21474836750);
    pub const KEYC_MOUSEUP2_CONTROL4: Self = Self(21474837006);
    pub const KEYC_MOUSEUP3_CONTROL4: Self = Self(21474837262);
    pub const KEYC_MOUSEUP6_CONTROL4: Self = Self(21474838030);
    pub const KEYC_MOUSEUP7_CONTROL4: Self = Self(21474838286);
    pub const KEYC_MOUSEUP8_CONTROL4: Self = Self(21474838542);
    pub const KEYC_MOUSEUP9_CONTROL4: Self = Self(21474838798);
    pub const KEYC_MOUSEUP10_CONTROL4: Self = Self(21474839054);
    pub const KEYC_MOUSEUP11_CONTROL4: Self = Self(21474839310);
    pub const KEYC_MOUSEUP_CONTROL5: Self = Self(21474836495);
    pub const KEYC_MOUSEUP1_CONTROL5: Self = Self(21474836751);
    pub const KEYC_MOUSEUP2_CONTROL5: Self = Self(21474837007);
    pub const KEYC_MOUSEUP3_CONTROL5: Self = Self(21474837263);
    pub const KEYC_MOUSEUP6_CONTROL5: Self = Self(21474838031);
    pub const KEYC_MOUSEUP7_CONTROL5: Self = Self(21474838287);
    pub const KEYC_MOUSEUP8_CONTROL5: Self = Self(21474838543);
    pub const KEYC_MOUSEUP9_CONTROL5: Self = Self(21474838799);
    pub const KEYC_MOUSEUP10_CONTROL5: Self = Self(21474839055);
    pub const KEYC_MOUSEUP11_CONTROL5: Self = Self(21474839311);
    pub const KEYC_MOUSEUP_CONTROL6: Self = Self(21474836496);
    pub const KEYC_MOUSEUP1_CONTROL6: Self = Self(21474836752);
    pub const KEYC_MOUSEUP2_CONTROL6: Self = Self(21474837008);
    pub const KEYC_MOUSEUP3_CONTROL6: Self = Self(21474837264);
    pub const KEYC_MOUSEUP6_CONTROL6: Self = Self(21474838032);
    pub const KEYC_MOUSEUP7_CONTROL6: Self = Self(21474838288);
    pub const KEYC_MOUSEUP8_CONTROL6: Self = Self(21474838544);
    pub const KEYC_MOUSEUP9_CONTROL6: Self = Self(21474838800);
    pub const KEYC_MOUSEUP10_CONTROL6: Self = Self(21474839056);
    pub const KEYC_MOUSEUP11_CONTROL6: Self = Self(21474839312);
    pub const KEYC_MOUSEUP_CONTROL7: Self = Self(21474836497);
    pub const KEYC_MOUSEUP1_CONTROL7: Self = Self(21474836753);
    pub const KEYC_MOUSEUP2_CONTROL7: Self = Self(21474837009);
    pub const KEYC_MOUSEUP3_CONTROL7: Self = Self(21474837265);
    pub const KEYC_MOUSEUP6_CONTROL7: Self = Self(21474838033);
    pub const KEYC_MOUSEUP7_CONTROL7: Self = Self(21474838289);
    pub const KEYC_MOUSEUP8_CONTROL7: Self = Self(21474838545);
    pub const KEYC_MOUSEUP9_CONTROL7: Self = Self(21474838801);
    pub const KEYC_MOUSEUP10_CONTROL7: Self = Self(21474839057);
    pub const KEYC_MOUSEUP11_CONTROL7: Self = Self(21474839313);
    pub const KEYC_MOUSEUP_CONTROL8: Self = Self(21474836498);
    pub const KEYC_MOUSEUP1_CONTROL8: Self = Self(21474836754);
    pub const KEYC_MOUSEUP2_CONTROL8: Self = Self(21474837010);
    pub const KEYC_MOUSEUP3_CONTROL8: Self = Self(21474837266);
    pub const KEYC_MOUSEUP6_CONTROL8: Self = Self(21474838034);
    pub const KEYC_MOUSEUP7_CONTROL8: Self = Self(21474838290);
    pub const KEYC_MOUSEUP8_CONTROL8: Self = Self(21474838546);
    pub const KEYC_MOUSEUP9_CONTROL8: Self = Self(21474838802);
    pub const KEYC_MOUSEUP10_CONTROL8: Self = Self(21474839058);
    pub const KEYC_MOUSEUP11_CONTROL8: Self = Self(21474839314);
    pub const KEYC_MOUSEUP_CONTROL9: Self = Self(21474836499);
    pub const KEYC_MOUSEUP1_CONTROL9: Self = Self(21474836755);
    pub const KEYC_MOUSEUP2_CONTROL9: Self = Self(21474837011);
    pub const KEYC_MOUSEUP3_CONTROL9: Self = Self(21474837267);
    pub const KEYC_MOUSEUP6_CONTROL9: Self = Self(21474838035);
    pub const KEYC_MOUSEUP7_CONTROL9: Self = Self(21474838291);
    pub const KEYC_MOUSEUP8_CONTROL9: Self = Self(21474838547);
    pub const KEYC_MOUSEUP9_CONTROL9: Self = Self(21474838803);
    pub const KEYC_MOUSEUP10_CONTROL9: Self = Self(21474839059);
    pub const KEYC_MOUSEUP11_CONTROL9: Self = Self(21474839315);
    pub const KEYC_MOUSEDRAG_PANE: Self = Self(25769803776);
    pub const KEYC_MOUSEDRAG1_PANE: Self = Self(25769804032);
    pub const KEYC_MOUSEDRAG2_PANE: Self = Self(25769804288);
    pub const KEYC_MOUSEDRAG3_PANE: Self = Self(25769804544);
    pub const KEYC_MOUSEDRAG6_PANE: Self = Self(25769805312);
    pub const KEYC_MOUSEDRAG7_PANE: Self = Self(25769805568);
    pub const KEYC_MOUSEDRAG8_PANE: Self = Self(25769805824);
    pub const KEYC_MOUSEDRAG9_PANE: Self = Self(25769806080);
    pub const KEYC_MOUSEDRAG10_PANE: Self = Self(25769806336);
    pub const KEYC_MOUSEDRAG11_PANE: Self = Self(25769806592);
    pub const KEYC_MOUSEDRAG_STATUS: Self = Self(25769803777);
    pub const KEYC_MOUSEDRAG1_STATUS: Self = Self(25769804033);
    pub const KEYC_MOUSEDRAG2_STATUS: Self = Self(25769804289);
    pub const KEYC_MOUSEDRAG3_STATUS: Self = Self(25769804545);
    pub const KEYC_MOUSEDRAG6_STATUS: Self = Self(25769805313);
    pub const KEYC_MOUSEDRAG7_STATUS: Self = Self(25769805569);
    pub const KEYC_MOUSEDRAG8_STATUS: Self = Self(25769805825);
    pub const KEYC_MOUSEDRAG9_STATUS: Self = Self(25769806081);
    pub const KEYC_MOUSEDRAG10_STATUS: Self = Self(25769806337);
    pub const KEYC_MOUSEDRAG11_STATUS: Self = Self(25769806593);
    pub const KEYC_MOUSEDRAG_STATUS_LEFT: Self = Self(25769803778);
    pub const KEYC_MOUSEDRAG1_STATUS_LEFT: Self = Self(25769804034);
    pub const KEYC_MOUSEDRAG2_STATUS_LEFT: Self = Self(25769804290);
    pub const KEYC_MOUSEDRAG3_STATUS_LEFT: Self = Self(25769804546);
    pub const KEYC_MOUSEDRAG6_STATUS_LEFT: Self = Self(25769805314);
    pub const KEYC_MOUSEDRAG7_STATUS_LEFT: Self = Self(25769805570);
    pub const KEYC_MOUSEDRAG8_STATUS_LEFT: Self = Self(25769805826);
    pub const KEYC_MOUSEDRAG9_STATUS_LEFT: Self = Self(25769806082);
    pub const KEYC_MOUSEDRAG10_STATUS_LEFT: Self = Self(25769806338);
    pub const KEYC_MOUSEDRAG11_STATUS_LEFT: Self = Self(25769806594);
    pub const KEYC_MOUSEDRAG_STATUS_RIGHT: Self = Self(25769803779);
    pub const KEYC_MOUSEDRAG1_STATUS_RIGHT: Self = Self(25769804035);
    pub const KEYC_MOUSEDRAG2_STATUS_RIGHT: Self = Self(25769804291);
    pub const KEYC_MOUSEDRAG3_STATUS_RIGHT: Self = Self(25769804547);
    pub const KEYC_MOUSEDRAG6_STATUS_RIGHT: Self = Self(25769805315);
    pub const KEYC_MOUSEDRAG7_STATUS_RIGHT: Self = Self(25769805571);
    pub const KEYC_MOUSEDRAG8_STATUS_RIGHT: Self = Self(25769805827);
    pub const KEYC_MOUSEDRAG9_STATUS_RIGHT: Self = Self(25769806083);
    pub const KEYC_MOUSEDRAG10_STATUS_RIGHT: Self = Self(25769806339);
    pub const KEYC_MOUSEDRAG11_STATUS_RIGHT: Self = Self(25769806595);
    pub const KEYC_MOUSEDRAG_STATUS_DEFAULT: Self = Self(25769803780);
    pub const KEYC_MOUSEDRAG1_STATUS_DEFAULT: Self = Self(25769804036);
    pub const KEYC_MOUSEDRAG2_STATUS_DEFAULT: Self = Self(25769804292);
    pub const KEYC_MOUSEDRAG3_STATUS_DEFAULT: Self = Self(25769804548);
    pub const KEYC_MOUSEDRAG6_STATUS_DEFAULT: Self = Self(25769805316);
    pub const KEYC_MOUSEDRAG7_STATUS_DEFAULT: Self = Self(25769805572);
    pub const KEYC_MOUSEDRAG8_STATUS_DEFAULT: Self = Self(25769805828);
    pub const KEYC_MOUSEDRAG9_STATUS_DEFAULT: Self = Self(25769806084);
    pub const KEYC_MOUSEDRAG10_STATUS_DEFAULT: Self = Self(25769806340);
    pub const KEYC_MOUSEDRAG11_STATUS_DEFAULT: Self = Self(25769806596);
    pub const KEYC_MOUSEDRAG_BORDER: Self = Self(25769803781);
    pub const KEYC_MOUSEDRAG1_BORDER: Self = Self(25769804037);
    pub const KEYC_MOUSEDRAG2_BORDER: Self = Self(25769804293);
    pub const KEYC_MOUSEDRAG3_BORDER: Self = Self(25769804549);
    pub const KEYC_MOUSEDRAG6_BORDER: Self = Self(25769805317);
    pub const KEYC_MOUSEDRAG7_BORDER: Self = Self(25769805573);
    pub const KEYC_MOUSEDRAG8_BORDER: Self = Self(25769805829);
    pub const KEYC_MOUSEDRAG9_BORDER: Self = Self(25769806085);
    pub const KEYC_MOUSEDRAG10_BORDER: Self = Self(25769806341);
    pub const KEYC_MOUSEDRAG11_BORDER: Self = Self(25769806597);
    pub const KEYC_MOUSEDRAG_SCROLLBAR_UP: Self = Self(25769803782);
    pub const KEYC_MOUSEDRAG1_SCROLLBAR_UP: Self = Self(25769804038);
    pub const KEYC_MOUSEDRAG2_SCROLLBAR_UP: Self = Self(25769804294);
    pub const KEYC_MOUSEDRAG3_SCROLLBAR_UP: Self = Self(25769804550);
    pub const KEYC_MOUSEDRAG6_SCROLLBAR_UP: Self = Self(25769805318);
    pub const KEYC_MOUSEDRAG7_SCROLLBAR_UP: Self = Self(25769805574);
    pub const KEYC_MOUSEDRAG8_SCROLLBAR_UP: Self = Self(25769805830);
    pub const KEYC_MOUSEDRAG9_SCROLLBAR_UP: Self = Self(25769806086);
    pub const KEYC_MOUSEDRAG10_SCROLLBAR_UP: Self = Self(25769806342);
    pub const KEYC_MOUSEDRAG11_SCROLLBAR_UP: Self = Self(25769806598);
    pub const KEYC_MOUSEDRAG_SCROLLBAR_SLIDER: Self = Self(25769803783);
    pub const KEYC_MOUSEDRAG1_SCROLLBAR_SLIDER: Self = Self(25769804039);
    pub const KEYC_MOUSEDRAG2_SCROLLBAR_SLIDER: Self = Self(25769804295);
    pub const KEYC_MOUSEDRAG3_SCROLLBAR_SLIDER: Self = Self(25769804551);
    pub const KEYC_MOUSEDRAG6_SCROLLBAR_SLIDER: Self = Self(25769805319);
    pub const KEYC_MOUSEDRAG7_SCROLLBAR_SLIDER: Self = Self(25769805575);
    pub const KEYC_MOUSEDRAG8_SCROLLBAR_SLIDER: Self = Self(25769805831);
    pub const KEYC_MOUSEDRAG9_SCROLLBAR_SLIDER: Self = Self(25769806087);
    pub const KEYC_MOUSEDRAG10_SCROLLBAR_SLIDER: Self = Self(25769806343);
    pub const KEYC_MOUSEDRAG11_SCROLLBAR_SLIDER: Self = Self(25769806599);
    pub const KEYC_MOUSEDRAG_SCROLLBAR_DOWN: Self = Self(25769803784);
    pub const KEYC_MOUSEDRAG1_SCROLLBAR_DOWN: Self = Self(25769804040);
    pub const KEYC_MOUSEDRAG2_SCROLLBAR_DOWN: Self = Self(25769804296);
    pub const KEYC_MOUSEDRAG3_SCROLLBAR_DOWN: Self = Self(25769804552);
    pub const KEYC_MOUSEDRAG6_SCROLLBAR_DOWN: Self = Self(25769805320);
    pub const KEYC_MOUSEDRAG7_SCROLLBAR_DOWN: Self = Self(25769805576);
    pub const KEYC_MOUSEDRAG8_SCROLLBAR_DOWN: Self = Self(25769805832);
    pub const KEYC_MOUSEDRAG9_SCROLLBAR_DOWN: Self = Self(25769806088);
    pub const KEYC_MOUSEDRAG10_SCROLLBAR_DOWN: Self = Self(25769806344);
    pub const KEYC_MOUSEDRAG11_SCROLLBAR_DOWN: Self = Self(25769806600);
    pub const KEYC_MOUSEDRAG_EMPTY: Self = Self(25769803785);
    pub const KEYC_MOUSEDRAG1_EMPTY: Self = Self(25769804041);
    pub const KEYC_MOUSEDRAG2_EMPTY: Self = Self(25769804297);
    pub const KEYC_MOUSEDRAG3_EMPTY: Self = Self(25769804553);
    pub const KEYC_MOUSEDRAG6_EMPTY: Self = Self(25769805321);
    pub const KEYC_MOUSEDRAG7_EMPTY: Self = Self(25769805577);
    pub const KEYC_MOUSEDRAG8_EMPTY: Self = Self(25769805833);
    pub const KEYC_MOUSEDRAG9_EMPTY: Self = Self(25769806089);
    pub const KEYC_MOUSEDRAG10_EMPTY: Self = Self(25769806345);
    pub const KEYC_MOUSEDRAG11_EMPTY: Self = Self(25769806601);
    pub const KEYC_MOUSEDRAG_CONTROL0: Self = Self(25769803786);
    pub const KEYC_MOUSEDRAG1_CONTROL0: Self = Self(25769804042);
    pub const KEYC_MOUSEDRAG2_CONTROL0: Self = Self(25769804298);
    pub const KEYC_MOUSEDRAG3_CONTROL0: Self = Self(25769804554);
    pub const KEYC_MOUSEDRAG6_CONTROL0: Self = Self(25769805322);
    pub const KEYC_MOUSEDRAG7_CONTROL0: Self = Self(25769805578);
    pub const KEYC_MOUSEDRAG8_CONTROL0: Self = Self(25769805834);
    pub const KEYC_MOUSEDRAG9_CONTROL0: Self = Self(25769806090);
    pub const KEYC_MOUSEDRAG10_CONTROL0: Self = Self(25769806346);
    pub const KEYC_MOUSEDRAG11_CONTROL0: Self = Self(25769806602);
    pub const KEYC_MOUSEDRAG_CONTROL1: Self = Self(25769803787);
    pub const KEYC_MOUSEDRAG1_CONTROL1: Self = Self(25769804043);
    pub const KEYC_MOUSEDRAG2_CONTROL1: Self = Self(25769804299);
    pub const KEYC_MOUSEDRAG3_CONTROL1: Self = Self(25769804555);
    pub const KEYC_MOUSEDRAG6_CONTROL1: Self = Self(25769805323);
    pub const KEYC_MOUSEDRAG7_CONTROL1: Self = Self(25769805579);
    pub const KEYC_MOUSEDRAG8_CONTROL1: Self = Self(25769805835);
    pub const KEYC_MOUSEDRAG9_CONTROL1: Self = Self(25769806091);
    pub const KEYC_MOUSEDRAG10_CONTROL1: Self = Self(25769806347);
    pub const KEYC_MOUSEDRAG11_CONTROL1: Self = Self(25769806603);
    pub const KEYC_MOUSEDRAG_CONTROL2: Self = Self(25769803788);
    pub const KEYC_MOUSEDRAG1_CONTROL2: Self = Self(25769804044);
    pub const KEYC_MOUSEDRAG2_CONTROL2: Self = Self(25769804300);
    pub const KEYC_MOUSEDRAG3_CONTROL2: Self = Self(25769804556);
    pub const KEYC_MOUSEDRAG6_CONTROL2: Self = Self(25769805324);
    pub const KEYC_MOUSEDRAG7_CONTROL2: Self = Self(25769805580);
    pub const KEYC_MOUSEDRAG8_CONTROL2: Self = Self(25769805836);
    pub const KEYC_MOUSEDRAG9_CONTROL2: Self = Self(25769806092);
    pub const KEYC_MOUSEDRAG10_CONTROL2: Self = Self(25769806348);
    pub const KEYC_MOUSEDRAG11_CONTROL2: Self = Self(25769806604);
    pub const KEYC_MOUSEDRAG_CONTROL3: Self = Self(25769803789);
    pub const KEYC_MOUSEDRAG1_CONTROL3: Self = Self(25769804045);
    pub const KEYC_MOUSEDRAG2_CONTROL3: Self = Self(25769804301);
    pub const KEYC_MOUSEDRAG3_CONTROL3: Self = Self(25769804557);
    pub const KEYC_MOUSEDRAG6_CONTROL3: Self = Self(25769805325);
    pub const KEYC_MOUSEDRAG7_CONTROL3: Self = Self(25769805581);
    pub const KEYC_MOUSEDRAG8_CONTROL3: Self = Self(25769805837);
    pub const KEYC_MOUSEDRAG9_CONTROL3: Self = Self(25769806093);
    pub const KEYC_MOUSEDRAG10_CONTROL3: Self = Self(25769806349);
    pub const KEYC_MOUSEDRAG11_CONTROL3: Self = Self(25769806605);
    pub const KEYC_MOUSEDRAG_CONTROL4: Self = Self(25769803790);
    pub const KEYC_MOUSEDRAG1_CONTROL4: Self = Self(25769804046);
    pub const KEYC_MOUSEDRAG2_CONTROL4: Self = Self(25769804302);
    pub const KEYC_MOUSEDRAG3_CONTROL4: Self = Self(25769804558);
    pub const KEYC_MOUSEDRAG6_CONTROL4: Self = Self(25769805326);
    pub const KEYC_MOUSEDRAG7_CONTROL4: Self = Self(25769805582);
    pub const KEYC_MOUSEDRAG8_CONTROL4: Self = Self(25769805838);
    pub const KEYC_MOUSEDRAG9_CONTROL4: Self = Self(25769806094);
    pub const KEYC_MOUSEDRAG10_CONTROL4: Self = Self(25769806350);
    pub const KEYC_MOUSEDRAG11_CONTROL4: Self = Self(25769806606);
    pub const KEYC_MOUSEDRAG_CONTROL5: Self = Self(25769803791);
    pub const KEYC_MOUSEDRAG1_CONTROL5: Self = Self(25769804047);
    pub const KEYC_MOUSEDRAG2_CONTROL5: Self = Self(25769804303);
    pub const KEYC_MOUSEDRAG3_CONTROL5: Self = Self(25769804559);
    pub const KEYC_MOUSEDRAG6_CONTROL5: Self = Self(25769805327);
    pub const KEYC_MOUSEDRAG7_CONTROL5: Self = Self(25769805583);
    pub const KEYC_MOUSEDRAG8_CONTROL5: Self = Self(25769805839);
    pub const KEYC_MOUSEDRAG9_CONTROL5: Self = Self(25769806095);
    pub const KEYC_MOUSEDRAG10_CONTROL5: Self = Self(25769806351);
    pub const KEYC_MOUSEDRAG11_CONTROL5: Self = Self(25769806607);
    pub const KEYC_MOUSEDRAG_CONTROL6: Self = Self(25769803792);
    pub const KEYC_MOUSEDRAG1_CONTROL6: Self = Self(25769804048);
    pub const KEYC_MOUSEDRAG2_CONTROL6: Self = Self(25769804304);
    pub const KEYC_MOUSEDRAG3_CONTROL6: Self = Self(25769804560);
    pub const KEYC_MOUSEDRAG6_CONTROL6: Self = Self(25769805328);
    pub const KEYC_MOUSEDRAG7_CONTROL6: Self = Self(25769805584);
    pub const KEYC_MOUSEDRAG8_CONTROL6: Self = Self(25769805840);
    pub const KEYC_MOUSEDRAG9_CONTROL6: Self = Self(25769806096);
    pub const KEYC_MOUSEDRAG10_CONTROL6: Self = Self(25769806352);
    pub const KEYC_MOUSEDRAG11_CONTROL6: Self = Self(25769806608);
    pub const KEYC_MOUSEDRAG_CONTROL7: Self = Self(25769803793);
    pub const KEYC_MOUSEDRAG1_CONTROL7: Self = Self(25769804049);
    pub const KEYC_MOUSEDRAG2_CONTROL7: Self = Self(25769804305);
    pub const KEYC_MOUSEDRAG3_CONTROL7: Self = Self(25769804561);
    pub const KEYC_MOUSEDRAG6_CONTROL7: Self = Self(25769805329);
    pub const KEYC_MOUSEDRAG7_CONTROL7: Self = Self(25769805585);
    pub const KEYC_MOUSEDRAG8_CONTROL7: Self = Self(25769805841);
    pub const KEYC_MOUSEDRAG9_CONTROL7: Self = Self(25769806097);
    pub const KEYC_MOUSEDRAG10_CONTROL7: Self = Self(25769806353);
    pub const KEYC_MOUSEDRAG11_CONTROL7: Self = Self(25769806609);
    pub const KEYC_MOUSEDRAG_CONTROL8: Self = Self(25769803794);
    pub const KEYC_MOUSEDRAG1_CONTROL8: Self = Self(25769804050);
    pub const KEYC_MOUSEDRAG2_CONTROL8: Self = Self(25769804306);
    pub const KEYC_MOUSEDRAG3_CONTROL8: Self = Self(25769804562);
    pub const KEYC_MOUSEDRAG6_CONTROL8: Self = Self(25769805330);
    pub const KEYC_MOUSEDRAG7_CONTROL8: Self = Self(25769805586);
    pub const KEYC_MOUSEDRAG8_CONTROL8: Self = Self(25769805842);
    pub const KEYC_MOUSEDRAG9_CONTROL8: Self = Self(25769806098);
    pub const KEYC_MOUSEDRAG10_CONTROL8: Self = Self(25769806354);
    pub const KEYC_MOUSEDRAG11_CONTROL8: Self = Self(25769806610);
    pub const KEYC_MOUSEDRAG_CONTROL9: Self = Self(25769803795);
    pub const KEYC_MOUSEDRAG1_CONTROL9: Self = Self(25769804051);
    pub const KEYC_MOUSEDRAG2_CONTROL9: Self = Self(25769804307);
    pub const KEYC_MOUSEDRAG3_CONTROL9: Self = Self(25769804563);
    pub const KEYC_MOUSEDRAG6_CONTROL9: Self = Self(25769805331);
    pub const KEYC_MOUSEDRAG7_CONTROL9: Self = Self(25769805587);
    pub const KEYC_MOUSEDRAG8_CONTROL9: Self = Self(25769805843);
    pub const KEYC_MOUSEDRAG9_CONTROL9: Self = Self(25769806099);
    pub const KEYC_MOUSEDRAG10_CONTROL9: Self = Self(25769806355);
    pub const KEYC_MOUSEDRAG11_CONTROL9: Self = Self(25769806611);
    pub const KEYC_MOUSEDRAGEND_PANE: Self = Self(30064771072);
    pub const KEYC_MOUSEDRAGEND1_PANE: Self = Self(30064771328);
    pub const KEYC_MOUSEDRAGEND2_PANE: Self = Self(30064771584);
    pub const KEYC_MOUSEDRAGEND3_PANE: Self = Self(30064771840);
    pub const KEYC_MOUSEDRAGEND6_PANE: Self = Self(30064772608);
    pub const KEYC_MOUSEDRAGEND7_PANE: Self = Self(30064772864);
    pub const KEYC_MOUSEDRAGEND8_PANE: Self = Self(30064773120);
    pub const KEYC_MOUSEDRAGEND9_PANE: Self = Self(30064773376);
    pub const KEYC_MOUSEDRAGEND10_PANE: Self = Self(30064773632);
    pub const KEYC_MOUSEDRAGEND11_PANE: Self = Self(30064773888);
    pub const KEYC_MOUSEDRAGEND_STATUS: Self = Self(30064771073);
    pub const KEYC_MOUSEDRAGEND1_STATUS: Self = Self(30064771329);
    pub const KEYC_MOUSEDRAGEND2_STATUS: Self = Self(30064771585);
    pub const KEYC_MOUSEDRAGEND3_STATUS: Self = Self(30064771841);
    pub const KEYC_MOUSEDRAGEND6_STATUS: Self = Self(30064772609);
    pub const KEYC_MOUSEDRAGEND7_STATUS: Self = Self(30064772865);
    pub const KEYC_MOUSEDRAGEND8_STATUS: Self = Self(30064773121);
    pub const KEYC_MOUSEDRAGEND9_STATUS: Self = Self(30064773377);
    pub const KEYC_MOUSEDRAGEND10_STATUS: Self = Self(30064773633);
    pub const KEYC_MOUSEDRAGEND11_STATUS: Self = Self(30064773889);
    pub const KEYC_MOUSEDRAGEND_STATUS_LEFT: Self = Self(30064771074);
    pub const KEYC_MOUSEDRAGEND1_STATUS_LEFT: Self = Self(30064771330);
    pub const KEYC_MOUSEDRAGEND2_STATUS_LEFT: Self = Self(30064771586);
    pub const KEYC_MOUSEDRAGEND3_STATUS_LEFT: Self = Self(30064771842);
    pub const KEYC_MOUSEDRAGEND6_STATUS_LEFT: Self = Self(30064772610);
    pub const KEYC_MOUSEDRAGEND7_STATUS_LEFT: Self = Self(30064772866);
    pub const KEYC_MOUSEDRAGEND8_STATUS_LEFT: Self = Self(30064773122);
    pub const KEYC_MOUSEDRAGEND9_STATUS_LEFT: Self = Self(30064773378);
    pub const KEYC_MOUSEDRAGEND10_STATUS_LEFT: Self = Self(30064773634);
    pub const KEYC_MOUSEDRAGEND11_STATUS_LEFT: Self = Self(30064773890);
    pub const KEYC_MOUSEDRAGEND_STATUS_RIGHT: Self = Self(30064771075);
    pub const KEYC_MOUSEDRAGEND1_STATUS_RIGHT: Self = Self(30064771331);
    pub const KEYC_MOUSEDRAGEND2_STATUS_RIGHT: Self = Self(30064771587);
    pub const KEYC_MOUSEDRAGEND3_STATUS_RIGHT: Self = Self(30064771843);
    pub const KEYC_MOUSEDRAGEND6_STATUS_RIGHT: Self = Self(30064772611);
    pub const KEYC_MOUSEDRAGEND7_STATUS_RIGHT: Self = Self(30064772867);
    pub const KEYC_MOUSEDRAGEND8_STATUS_RIGHT: Self = Self(30064773123);
    pub const KEYC_MOUSEDRAGEND9_STATUS_RIGHT: Self = Self(30064773379);
    pub const KEYC_MOUSEDRAGEND10_STATUS_RIGHT: Self = Self(30064773635);
    pub const KEYC_MOUSEDRAGEND11_STATUS_RIGHT: Self = Self(30064773891);
    pub const KEYC_MOUSEDRAGEND_STATUS_DEFAULT: Self = Self(30064771076);
    pub const KEYC_MOUSEDRAGEND1_STATUS_DEFAULT: Self = Self(30064771332);
    pub const KEYC_MOUSEDRAGEND2_STATUS_DEFAULT: Self = Self(30064771588);
    pub const KEYC_MOUSEDRAGEND3_STATUS_DEFAULT: Self = Self(30064771844);
    pub const KEYC_MOUSEDRAGEND6_STATUS_DEFAULT: Self = Self(30064772612);
    pub const KEYC_MOUSEDRAGEND7_STATUS_DEFAULT: Self = Self(30064772868);
    pub const KEYC_MOUSEDRAGEND8_STATUS_DEFAULT: Self = Self(30064773124);
    pub const KEYC_MOUSEDRAGEND9_STATUS_DEFAULT: Self = Self(30064773380);
    pub const KEYC_MOUSEDRAGEND10_STATUS_DEFAULT: Self = Self(30064773636);
    pub const KEYC_MOUSEDRAGEND11_STATUS_DEFAULT: Self = Self(30064773892);
    pub const KEYC_MOUSEDRAGEND_BORDER: Self = Self(30064771077);
    pub const KEYC_MOUSEDRAGEND1_BORDER: Self = Self(30064771333);
    pub const KEYC_MOUSEDRAGEND2_BORDER: Self = Self(30064771589);
    pub const KEYC_MOUSEDRAGEND3_BORDER: Self = Self(30064771845);
    pub const KEYC_MOUSEDRAGEND6_BORDER: Self = Self(30064772613);
    pub const KEYC_MOUSEDRAGEND7_BORDER: Self = Self(30064772869);
    pub const KEYC_MOUSEDRAGEND8_BORDER: Self = Self(30064773125);
    pub const KEYC_MOUSEDRAGEND9_BORDER: Self = Self(30064773381);
    pub const KEYC_MOUSEDRAGEND10_BORDER: Self = Self(30064773637);
    pub const KEYC_MOUSEDRAGEND11_BORDER: Self = Self(30064773893);
    pub const KEYC_MOUSEDRAGEND_SCROLLBAR_UP: Self = Self(30064771078);
    pub const KEYC_MOUSEDRAGEND1_SCROLLBAR_UP: Self = Self(30064771334);
    pub const KEYC_MOUSEDRAGEND2_SCROLLBAR_UP: Self = Self(30064771590);
    pub const KEYC_MOUSEDRAGEND3_SCROLLBAR_UP: Self = Self(30064771846);
    pub const KEYC_MOUSEDRAGEND6_SCROLLBAR_UP: Self = Self(30064772614);
    pub const KEYC_MOUSEDRAGEND7_SCROLLBAR_UP: Self = Self(30064772870);
    pub const KEYC_MOUSEDRAGEND8_SCROLLBAR_UP: Self = Self(30064773126);
    pub const KEYC_MOUSEDRAGEND9_SCROLLBAR_UP: Self = Self(30064773382);
    pub const KEYC_MOUSEDRAGEND10_SCROLLBAR_UP: Self = Self(30064773638);
    pub const KEYC_MOUSEDRAGEND11_SCROLLBAR_UP: Self = Self(30064773894);
    pub const KEYC_MOUSEDRAGEND_SCROLLBAR_SLIDER: Self = Self(30064771079);
    pub const KEYC_MOUSEDRAGEND1_SCROLLBAR_SLIDER: Self = Self(30064771335);
    pub const KEYC_MOUSEDRAGEND2_SCROLLBAR_SLIDER: Self = Self(30064771591);
    pub const KEYC_MOUSEDRAGEND3_SCROLLBAR_SLIDER: Self = Self(30064771847);
    pub const KEYC_MOUSEDRAGEND6_SCROLLBAR_SLIDER: Self = Self(30064772615);
    pub const KEYC_MOUSEDRAGEND7_SCROLLBAR_SLIDER: Self = Self(30064772871);
    pub const KEYC_MOUSEDRAGEND8_SCROLLBAR_SLIDER: Self = Self(30064773127);
    pub const KEYC_MOUSEDRAGEND9_SCROLLBAR_SLIDER: Self = Self(30064773383);
    pub const KEYC_MOUSEDRAGEND10_SCROLLBAR_SLIDER: Self = Self(30064773639);
    pub const KEYC_MOUSEDRAGEND11_SCROLLBAR_SLIDER: Self = Self(30064773895);
    pub const KEYC_MOUSEDRAGEND_SCROLLBAR_DOWN: Self = Self(30064771080);
    pub const KEYC_MOUSEDRAGEND1_SCROLLBAR_DOWN: Self = Self(30064771336);
    pub const KEYC_MOUSEDRAGEND2_SCROLLBAR_DOWN: Self = Self(30064771592);
    pub const KEYC_MOUSEDRAGEND3_SCROLLBAR_DOWN: Self = Self(30064771848);
    pub const KEYC_MOUSEDRAGEND6_SCROLLBAR_DOWN: Self = Self(30064772616);
    pub const KEYC_MOUSEDRAGEND7_SCROLLBAR_DOWN: Self = Self(30064772872);
    pub const KEYC_MOUSEDRAGEND8_SCROLLBAR_DOWN: Self = Self(30064773128);
    pub const KEYC_MOUSEDRAGEND9_SCROLLBAR_DOWN: Self = Self(30064773384);
    pub const KEYC_MOUSEDRAGEND10_SCROLLBAR_DOWN: Self = Self(30064773640);
    pub const KEYC_MOUSEDRAGEND11_SCROLLBAR_DOWN: Self = Self(30064773896);
    pub const KEYC_MOUSEDRAGEND_EMPTY: Self = Self(30064771081);
    pub const KEYC_MOUSEDRAGEND1_EMPTY: Self = Self(30064771337);
    pub const KEYC_MOUSEDRAGEND2_EMPTY: Self = Self(30064771593);
    pub const KEYC_MOUSEDRAGEND3_EMPTY: Self = Self(30064771849);
    pub const KEYC_MOUSEDRAGEND6_EMPTY: Self = Self(30064772617);
    pub const KEYC_MOUSEDRAGEND7_EMPTY: Self = Self(30064772873);
    pub const KEYC_MOUSEDRAGEND8_EMPTY: Self = Self(30064773129);
    pub const KEYC_MOUSEDRAGEND9_EMPTY: Self = Self(30064773385);
    pub const KEYC_MOUSEDRAGEND10_EMPTY: Self = Self(30064773641);
    pub const KEYC_MOUSEDRAGEND11_EMPTY: Self = Self(30064773897);
    pub const KEYC_MOUSEDRAGEND_CONTROL0: Self = Self(30064771082);
    pub const KEYC_MOUSEDRAGEND1_CONTROL0: Self = Self(30064771338);
    pub const KEYC_MOUSEDRAGEND2_CONTROL0: Self = Self(30064771594);
    pub const KEYC_MOUSEDRAGEND3_CONTROL0: Self = Self(30064771850);
    pub const KEYC_MOUSEDRAGEND6_CONTROL0: Self = Self(30064772618);
    pub const KEYC_MOUSEDRAGEND7_CONTROL0: Self = Self(30064772874);
    pub const KEYC_MOUSEDRAGEND8_CONTROL0: Self = Self(30064773130);
    pub const KEYC_MOUSEDRAGEND9_CONTROL0: Self = Self(30064773386);
    pub const KEYC_MOUSEDRAGEND10_CONTROL0: Self = Self(30064773642);
    pub const KEYC_MOUSEDRAGEND11_CONTROL0: Self = Self(30064773898);
    pub const KEYC_MOUSEDRAGEND_CONTROL1: Self = Self(30064771083);
    pub const KEYC_MOUSEDRAGEND1_CONTROL1: Self = Self(30064771339);
    pub const KEYC_MOUSEDRAGEND2_CONTROL1: Self = Self(30064771595);
    pub const KEYC_MOUSEDRAGEND3_CONTROL1: Self = Self(30064771851);
    pub const KEYC_MOUSEDRAGEND6_CONTROL1: Self = Self(30064772619);
    pub const KEYC_MOUSEDRAGEND7_CONTROL1: Self = Self(30064772875);
    pub const KEYC_MOUSEDRAGEND8_CONTROL1: Self = Self(30064773131);
    pub const KEYC_MOUSEDRAGEND9_CONTROL1: Self = Self(30064773387);
    pub const KEYC_MOUSEDRAGEND10_CONTROL1: Self = Self(30064773643);
    pub const KEYC_MOUSEDRAGEND11_CONTROL1: Self = Self(30064773899);
    pub const KEYC_MOUSEDRAGEND_CONTROL2: Self = Self(30064771084);
    pub const KEYC_MOUSEDRAGEND1_CONTROL2: Self = Self(30064771340);
    pub const KEYC_MOUSEDRAGEND2_CONTROL2: Self = Self(30064771596);
    pub const KEYC_MOUSEDRAGEND3_CONTROL2: Self = Self(30064771852);
    pub const KEYC_MOUSEDRAGEND6_CONTROL2: Self = Self(30064772620);
    pub const KEYC_MOUSEDRAGEND7_CONTROL2: Self = Self(30064772876);
    pub const KEYC_MOUSEDRAGEND8_CONTROL2: Self = Self(30064773132);
    pub const KEYC_MOUSEDRAGEND9_CONTROL2: Self = Self(30064773388);
    pub const KEYC_MOUSEDRAGEND10_CONTROL2: Self = Self(30064773644);
    pub const KEYC_MOUSEDRAGEND11_CONTROL2: Self = Self(30064773900);
    pub const KEYC_MOUSEDRAGEND_CONTROL3: Self = Self(30064771085);
    pub const KEYC_MOUSEDRAGEND1_CONTROL3: Self = Self(30064771341);
    pub const KEYC_MOUSEDRAGEND2_CONTROL3: Self = Self(30064771597);
    pub const KEYC_MOUSEDRAGEND3_CONTROL3: Self = Self(30064771853);
    pub const KEYC_MOUSEDRAGEND6_CONTROL3: Self = Self(30064772621);
    pub const KEYC_MOUSEDRAGEND7_CONTROL3: Self = Self(30064772877);
    pub const KEYC_MOUSEDRAGEND8_CONTROL3: Self = Self(30064773133);
    pub const KEYC_MOUSEDRAGEND9_CONTROL3: Self = Self(30064773389);
    pub const KEYC_MOUSEDRAGEND10_CONTROL3: Self = Self(30064773645);
    pub const KEYC_MOUSEDRAGEND11_CONTROL3: Self = Self(30064773901);
    pub const KEYC_MOUSEDRAGEND_CONTROL4: Self = Self(30064771086);
    pub const KEYC_MOUSEDRAGEND1_CONTROL4: Self = Self(30064771342);
    pub const KEYC_MOUSEDRAGEND2_CONTROL4: Self = Self(30064771598);
    pub const KEYC_MOUSEDRAGEND3_CONTROL4: Self = Self(30064771854);
    pub const KEYC_MOUSEDRAGEND6_CONTROL4: Self = Self(30064772622);
    pub const KEYC_MOUSEDRAGEND7_CONTROL4: Self = Self(30064772878);
    pub const KEYC_MOUSEDRAGEND8_CONTROL4: Self = Self(30064773134);
    pub const KEYC_MOUSEDRAGEND9_CONTROL4: Self = Self(30064773390);
    pub const KEYC_MOUSEDRAGEND10_CONTROL4: Self = Self(30064773646);
    pub const KEYC_MOUSEDRAGEND11_CONTROL4: Self = Self(30064773902);
    pub const KEYC_MOUSEDRAGEND_CONTROL5: Self = Self(30064771087);
    pub const KEYC_MOUSEDRAGEND1_CONTROL5: Self = Self(30064771343);
    pub const KEYC_MOUSEDRAGEND2_CONTROL5: Self = Self(30064771599);
    pub const KEYC_MOUSEDRAGEND3_CONTROL5: Self = Self(30064771855);
    pub const KEYC_MOUSEDRAGEND6_CONTROL5: Self = Self(30064772623);
    pub const KEYC_MOUSEDRAGEND7_CONTROL5: Self = Self(30064772879);
    pub const KEYC_MOUSEDRAGEND8_CONTROL5: Self = Self(30064773135);
    pub const KEYC_MOUSEDRAGEND9_CONTROL5: Self = Self(30064773391);
    pub const KEYC_MOUSEDRAGEND10_CONTROL5: Self = Self(30064773647);
    pub const KEYC_MOUSEDRAGEND11_CONTROL5: Self = Self(30064773903);
    pub const KEYC_MOUSEDRAGEND_CONTROL6: Self = Self(30064771088);
    pub const KEYC_MOUSEDRAGEND1_CONTROL6: Self = Self(30064771344);
    pub const KEYC_MOUSEDRAGEND2_CONTROL6: Self = Self(30064771600);
    pub const KEYC_MOUSEDRAGEND3_CONTROL6: Self = Self(30064771856);
    pub const KEYC_MOUSEDRAGEND6_CONTROL6: Self = Self(30064772624);
    pub const KEYC_MOUSEDRAGEND7_CONTROL6: Self = Self(30064772880);
    pub const KEYC_MOUSEDRAGEND8_CONTROL6: Self = Self(30064773136);
    pub const KEYC_MOUSEDRAGEND9_CONTROL6: Self = Self(30064773392);
    pub const KEYC_MOUSEDRAGEND10_CONTROL6: Self = Self(30064773648);
    pub const KEYC_MOUSEDRAGEND11_CONTROL6: Self = Self(30064773904);
    pub const KEYC_MOUSEDRAGEND_CONTROL7: Self = Self(30064771089);
    pub const KEYC_MOUSEDRAGEND1_CONTROL7: Self = Self(30064771345);
    pub const KEYC_MOUSEDRAGEND2_CONTROL7: Self = Self(30064771601);
    pub const KEYC_MOUSEDRAGEND3_CONTROL7: Self = Self(30064771857);
    pub const KEYC_MOUSEDRAGEND6_CONTROL7: Self = Self(30064772625);
    pub const KEYC_MOUSEDRAGEND7_CONTROL7: Self = Self(30064772881);
    pub const KEYC_MOUSEDRAGEND8_CONTROL7: Self = Self(30064773137);
    pub const KEYC_MOUSEDRAGEND9_CONTROL7: Self = Self(30064773393);
    pub const KEYC_MOUSEDRAGEND10_CONTROL7: Self = Self(30064773649);
    pub const KEYC_MOUSEDRAGEND11_CONTROL7: Self = Self(30064773905);
    pub const KEYC_MOUSEDRAGEND_CONTROL8: Self = Self(30064771090);
    pub const KEYC_MOUSEDRAGEND1_CONTROL8: Self = Self(30064771346);
    pub const KEYC_MOUSEDRAGEND2_CONTROL8: Self = Self(30064771602);
    pub const KEYC_MOUSEDRAGEND3_CONTROL8: Self = Self(30064771858);
    pub const KEYC_MOUSEDRAGEND6_CONTROL8: Self = Self(30064772626);
    pub const KEYC_MOUSEDRAGEND7_CONTROL8: Self = Self(30064772882);
    pub const KEYC_MOUSEDRAGEND8_CONTROL8: Self = Self(30064773138);
    pub const KEYC_MOUSEDRAGEND9_CONTROL8: Self = Self(30064773394);
    pub const KEYC_MOUSEDRAGEND10_CONTROL8: Self = Self(30064773650);
    pub const KEYC_MOUSEDRAGEND11_CONTROL8: Self = Self(30064773906);
    pub const KEYC_MOUSEDRAGEND_CONTROL9: Self = Self(30064771091);
    pub const KEYC_MOUSEDRAGEND1_CONTROL9: Self = Self(30064771347);
    pub const KEYC_MOUSEDRAGEND2_CONTROL9: Self = Self(30064771603);
    pub const KEYC_MOUSEDRAGEND3_CONTROL9: Self = Self(30064771859);
    pub const KEYC_MOUSEDRAGEND6_CONTROL9: Self = Self(30064772627);
    pub const KEYC_MOUSEDRAGEND7_CONTROL9: Self = Self(30064772883);
    pub const KEYC_MOUSEDRAGEND8_CONTROL9: Self = Self(30064773139);
    pub const KEYC_MOUSEDRAGEND9_CONTROL9: Self = Self(30064773395);
    pub const KEYC_MOUSEDRAGEND10_CONTROL9: Self = Self(30064773651);
    pub const KEYC_MOUSEDRAGEND11_CONTROL9: Self = Self(30064773907);
    pub const KEYC_SECONDCLICK_PANE: Self = Self(42949672960);
    pub const KEYC_SECONDCLICK1_PANE: Self = Self(42949673216);
    pub const KEYC_SECONDCLICK2_PANE: Self = Self(42949673472);
    pub const KEYC_SECONDCLICK3_PANE: Self = Self(42949673728);
    pub const KEYC_SECONDCLICK6_PANE: Self = Self(42949674496);
    pub const KEYC_SECONDCLICK7_PANE: Self = Self(42949674752);
    pub const KEYC_SECONDCLICK8_PANE: Self = Self(42949675008);
    pub const KEYC_SECONDCLICK9_PANE: Self = Self(42949675264);
    pub const KEYC_SECONDCLICK10_PANE: Self = Self(42949675520);
    pub const KEYC_SECONDCLICK11_PANE: Self = Self(42949675776);
    pub const KEYC_SECONDCLICK_STATUS: Self = Self(42949672961);
    pub const KEYC_SECONDCLICK1_STATUS: Self = Self(42949673217);
    pub const KEYC_SECONDCLICK2_STATUS: Self = Self(42949673473);
    pub const KEYC_SECONDCLICK3_STATUS: Self = Self(42949673729);
    pub const KEYC_SECONDCLICK6_STATUS: Self = Self(42949674497);
    pub const KEYC_SECONDCLICK7_STATUS: Self = Self(42949674753);
    pub const KEYC_SECONDCLICK8_STATUS: Self = Self(42949675009);
    pub const KEYC_SECONDCLICK9_STATUS: Self = Self(42949675265);
    pub const KEYC_SECONDCLICK10_STATUS: Self = Self(42949675521);
    pub const KEYC_SECONDCLICK11_STATUS: Self = Self(42949675777);
    pub const KEYC_SECONDCLICK_STATUS_LEFT: Self = Self(42949672962);
    pub const KEYC_SECONDCLICK1_STATUS_LEFT: Self = Self(42949673218);
    pub const KEYC_SECONDCLICK2_STATUS_LEFT: Self = Self(42949673474);
    pub const KEYC_SECONDCLICK3_STATUS_LEFT: Self = Self(42949673730);
    pub const KEYC_SECONDCLICK6_STATUS_LEFT: Self = Self(42949674498);
    pub const KEYC_SECONDCLICK7_STATUS_LEFT: Self = Self(42949674754);
    pub const KEYC_SECONDCLICK8_STATUS_LEFT: Self = Self(42949675010);
    pub const KEYC_SECONDCLICK9_STATUS_LEFT: Self = Self(42949675266);
    pub const KEYC_SECONDCLICK10_STATUS_LEFT: Self = Self(42949675522);
    pub const KEYC_SECONDCLICK11_STATUS_LEFT: Self = Self(42949675778);
    pub const KEYC_SECONDCLICK_STATUS_RIGHT: Self = Self(42949672963);
    pub const KEYC_SECONDCLICK1_STATUS_RIGHT: Self = Self(42949673219);
    pub const KEYC_SECONDCLICK2_STATUS_RIGHT: Self = Self(42949673475);
    pub const KEYC_SECONDCLICK3_STATUS_RIGHT: Self = Self(42949673731);
    pub const KEYC_SECONDCLICK6_STATUS_RIGHT: Self = Self(42949674499);
    pub const KEYC_SECONDCLICK7_STATUS_RIGHT: Self = Self(42949674755);
    pub const KEYC_SECONDCLICK8_STATUS_RIGHT: Self = Self(42949675011);
    pub const KEYC_SECONDCLICK9_STATUS_RIGHT: Self = Self(42949675267);
    pub const KEYC_SECONDCLICK10_STATUS_RIGHT: Self = Self(42949675523);
    pub const KEYC_SECONDCLICK11_STATUS_RIGHT: Self = Self(42949675779);
    pub const KEYC_SECONDCLICK_STATUS_DEFAULT: Self = Self(42949672964);
    pub const KEYC_SECONDCLICK1_STATUS_DEFAULT: Self = Self(42949673220);
    pub const KEYC_SECONDCLICK2_STATUS_DEFAULT: Self = Self(42949673476);
    pub const KEYC_SECONDCLICK3_STATUS_DEFAULT: Self = Self(42949673732);
    pub const KEYC_SECONDCLICK6_STATUS_DEFAULT: Self = Self(42949674500);
    pub const KEYC_SECONDCLICK7_STATUS_DEFAULT: Self = Self(42949674756);
    pub const KEYC_SECONDCLICK8_STATUS_DEFAULT: Self = Self(42949675012);
    pub const KEYC_SECONDCLICK9_STATUS_DEFAULT: Self = Self(42949675268);
    pub const KEYC_SECONDCLICK10_STATUS_DEFAULT: Self = Self(42949675524);
    pub const KEYC_SECONDCLICK11_STATUS_DEFAULT: Self = Self(42949675780);
    pub const KEYC_SECONDCLICK_BORDER: Self = Self(42949672965);
    pub const KEYC_SECONDCLICK1_BORDER: Self = Self(42949673221);
    pub const KEYC_SECONDCLICK2_BORDER: Self = Self(42949673477);
    pub const KEYC_SECONDCLICK3_BORDER: Self = Self(42949673733);
    pub const KEYC_SECONDCLICK6_BORDER: Self = Self(42949674501);
    pub const KEYC_SECONDCLICK7_BORDER: Self = Self(42949674757);
    pub const KEYC_SECONDCLICK8_BORDER: Self = Self(42949675013);
    pub const KEYC_SECONDCLICK9_BORDER: Self = Self(42949675269);
    pub const KEYC_SECONDCLICK10_BORDER: Self = Self(42949675525);
    pub const KEYC_SECONDCLICK11_BORDER: Self = Self(42949675781);
    pub const KEYC_SECONDCLICK_SCROLLBAR_UP: Self = Self(42949672966);
    pub const KEYC_SECONDCLICK1_SCROLLBAR_UP: Self = Self(42949673222);
    pub const KEYC_SECONDCLICK2_SCROLLBAR_UP: Self = Self(42949673478);
    pub const KEYC_SECONDCLICK3_SCROLLBAR_UP: Self = Self(42949673734);
    pub const KEYC_SECONDCLICK6_SCROLLBAR_UP: Self = Self(42949674502);
    pub const KEYC_SECONDCLICK7_SCROLLBAR_UP: Self = Self(42949674758);
    pub const KEYC_SECONDCLICK8_SCROLLBAR_UP: Self = Self(42949675014);
    pub const KEYC_SECONDCLICK9_SCROLLBAR_UP: Self = Self(42949675270);
    pub const KEYC_SECONDCLICK10_SCROLLBAR_UP: Self = Self(42949675526);
    pub const KEYC_SECONDCLICK11_SCROLLBAR_UP: Self = Self(42949675782);
    pub const KEYC_SECONDCLICK_SCROLLBAR_SLIDER: Self = Self(42949672967);
    pub const KEYC_SECONDCLICK1_SCROLLBAR_SLIDER: Self = Self(42949673223);
    pub const KEYC_SECONDCLICK2_SCROLLBAR_SLIDER: Self = Self(42949673479);
    pub const KEYC_SECONDCLICK3_SCROLLBAR_SLIDER: Self = Self(42949673735);
    pub const KEYC_SECONDCLICK6_SCROLLBAR_SLIDER: Self = Self(42949674503);
    pub const KEYC_SECONDCLICK7_SCROLLBAR_SLIDER: Self = Self(42949674759);
    pub const KEYC_SECONDCLICK8_SCROLLBAR_SLIDER: Self = Self(42949675015);
    pub const KEYC_SECONDCLICK9_SCROLLBAR_SLIDER: Self = Self(42949675271);
    pub const KEYC_SECONDCLICK10_SCROLLBAR_SLIDER: Self = Self(42949675527);
    pub const KEYC_SECONDCLICK11_SCROLLBAR_SLIDER: Self = Self(42949675783);
    pub const KEYC_SECONDCLICK_SCROLLBAR_DOWN: Self = Self(42949672968);
    pub const KEYC_SECONDCLICK1_SCROLLBAR_DOWN: Self = Self(42949673224);
    pub const KEYC_SECONDCLICK2_SCROLLBAR_DOWN: Self = Self(42949673480);
    pub const KEYC_SECONDCLICK3_SCROLLBAR_DOWN: Self = Self(42949673736);
    pub const KEYC_SECONDCLICK6_SCROLLBAR_DOWN: Self = Self(42949674504);
    pub const KEYC_SECONDCLICK7_SCROLLBAR_DOWN: Self = Self(42949674760);
    pub const KEYC_SECONDCLICK8_SCROLLBAR_DOWN: Self = Self(42949675016);
    pub const KEYC_SECONDCLICK9_SCROLLBAR_DOWN: Self = Self(42949675272);
    pub const KEYC_SECONDCLICK10_SCROLLBAR_DOWN: Self = Self(42949675528);
    pub const KEYC_SECONDCLICK11_SCROLLBAR_DOWN: Self = Self(42949675784);
    pub const KEYC_SECONDCLICK_EMPTY: Self = Self(42949672969);
    pub const KEYC_SECONDCLICK1_EMPTY: Self = Self(42949673225);
    pub const KEYC_SECONDCLICK2_EMPTY: Self = Self(42949673481);
    pub const KEYC_SECONDCLICK3_EMPTY: Self = Self(42949673737);
    pub const KEYC_SECONDCLICK6_EMPTY: Self = Self(42949674505);
    pub const KEYC_SECONDCLICK7_EMPTY: Self = Self(42949674761);
    pub const KEYC_SECONDCLICK8_EMPTY: Self = Self(42949675017);
    pub const KEYC_SECONDCLICK9_EMPTY: Self = Self(42949675273);
    pub const KEYC_SECONDCLICK10_EMPTY: Self = Self(42949675529);
    pub const KEYC_SECONDCLICK11_EMPTY: Self = Self(42949675785);
    pub const KEYC_SECONDCLICK_CONTROL0: Self = Self(42949672970);
    pub const KEYC_SECONDCLICK1_CONTROL0: Self = Self(42949673226);
    pub const KEYC_SECONDCLICK2_CONTROL0: Self = Self(42949673482);
    pub const KEYC_SECONDCLICK3_CONTROL0: Self = Self(42949673738);
    pub const KEYC_SECONDCLICK6_CONTROL0: Self = Self(42949674506);
    pub const KEYC_SECONDCLICK7_CONTROL0: Self = Self(42949674762);
    pub const KEYC_SECONDCLICK8_CONTROL0: Self = Self(42949675018);
    pub const KEYC_SECONDCLICK9_CONTROL0: Self = Self(42949675274);
    pub const KEYC_SECONDCLICK10_CONTROL0: Self = Self(42949675530);
    pub const KEYC_SECONDCLICK11_CONTROL0: Self = Self(42949675786);
    pub const KEYC_SECONDCLICK_CONTROL1: Self = Self(42949672971);
    pub const KEYC_SECONDCLICK1_CONTROL1: Self = Self(42949673227);
    pub const KEYC_SECONDCLICK2_CONTROL1: Self = Self(42949673483);
    pub const KEYC_SECONDCLICK3_CONTROL1: Self = Self(42949673739);
    pub const KEYC_SECONDCLICK6_CONTROL1: Self = Self(42949674507);
    pub const KEYC_SECONDCLICK7_CONTROL1: Self = Self(42949674763);
    pub const KEYC_SECONDCLICK8_CONTROL1: Self = Self(42949675019);
    pub const KEYC_SECONDCLICK9_CONTROL1: Self = Self(42949675275);
    pub const KEYC_SECONDCLICK10_CONTROL1: Self = Self(42949675531);
    pub const KEYC_SECONDCLICK11_CONTROL1: Self = Self(42949675787);
    pub const KEYC_SECONDCLICK_CONTROL2: Self = Self(42949672972);
    pub const KEYC_SECONDCLICK1_CONTROL2: Self = Self(42949673228);
    pub const KEYC_SECONDCLICK2_CONTROL2: Self = Self(42949673484);
    pub const KEYC_SECONDCLICK3_CONTROL2: Self = Self(42949673740);
    pub const KEYC_SECONDCLICK6_CONTROL2: Self = Self(42949674508);
    pub const KEYC_SECONDCLICK7_CONTROL2: Self = Self(42949674764);
    pub const KEYC_SECONDCLICK8_CONTROL2: Self = Self(42949675020);
    pub const KEYC_SECONDCLICK9_CONTROL2: Self = Self(42949675276);
    pub const KEYC_SECONDCLICK10_CONTROL2: Self = Self(42949675532);
    pub const KEYC_SECONDCLICK11_CONTROL2: Self = Self(42949675788);
    pub const KEYC_SECONDCLICK_CONTROL3: Self = Self(42949672973);
    pub const KEYC_SECONDCLICK1_CONTROL3: Self = Self(42949673229);
    pub const KEYC_SECONDCLICK2_CONTROL3: Self = Self(42949673485);
    pub const KEYC_SECONDCLICK3_CONTROL3: Self = Self(42949673741);
    pub const KEYC_SECONDCLICK6_CONTROL3: Self = Self(42949674509);
    pub const KEYC_SECONDCLICK7_CONTROL3: Self = Self(42949674765);
    pub const KEYC_SECONDCLICK8_CONTROL3: Self = Self(42949675021);
    pub const KEYC_SECONDCLICK9_CONTROL3: Self = Self(42949675277);
    pub const KEYC_SECONDCLICK10_CONTROL3: Self = Self(42949675533);
    pub const KEYC_SECONDCLICK11_CONTROL3: Self = Self(42949675789);
    pub const KEYC_SECONDCLICK_CONTROL4: Self = Self(42949672974);
    pub const KEYC_SECONDCLICK1_CONTROL4: Self = Self(42949673230);
    pub const KEYC_SECONDCLICK2_CONTROL4: Self = Self(42949673486);
    pub const KEYC_SECONDCLICK3_CONTROL4: Self = Self(42949673742);
    pub const KEYC_SECONDCLICK6_CONTROL4: Self = Self(42949674510);
    pub const KEYC_SECONDCLICK7_CONTROL4: Self = Self(42949674766);
    pub const KEYC_SECONDCLICK8_CONTROL4: Self = Self(42949675022);
    pub const KEYC_SECONDCLICK9_CONTROL4: Self = Self(42949675278);
    pub const KEYC_SECONDCLICK10_CONTROL4: Self = Self(42949675534);
    pub const KEYC_SECONDCLICK11_CONTROL4: Self = Self(42949675790);
    pub const KEYC_SECONDCLICK_CONTROL5: Self = Self(42949672975);
    pub const KEYC_SECONDCLICK1_CONTROL5: Self = Self(42949673231);
    pub const KEYC_SECONDCLICK2_CONTROL5: Self = Self(42949673487);
    pub const KEYC_SECONDCLICK3_CONTROL5: Self = Self(42949673743);
    pub const KEYC_SECONDCLICK6_CONTROL5: Self = Self(42949674511);
    pub const KEYC_SECONDCLICK7_CONTROL5: Self = Self(42949674767);
    pub const KEYC_SECONDCLICK8_CONTROL5: Self = Self(42949675023);
    pub const KEYC_SECONDCLICK9_CONTROL5: Self = Self(42949675279);
    pub const KEYC_SECONDCLICK10_CONTROL5: Self = Self(42949675535);
    pub const KEYC_SECONDCLICK11_CONTROL5: Self = Self(42949675791);
    pub const KEYC_SECONDCLICK_CONTROL6: Self = Self(42949672976);
    pub const KEYC_SECONDCLICK1_CONTROL6: Self = Self(42949673232);
    pub const KEYC_SECONDCLICK2_CONTROL6: Self = Self(42949673488);
    pub const KEYC_SECONDCLICK3_CONTROL6: Self = Self(42949673744);
    pub const KEYC_SECONDCLICK6_CONTROL6: Self = Self(42949674512);
    pub const KEYC_SECONDCLICK7_CONTROL6: Self = Self(42949674768);
    pub const KEYC_SECONDCLICK8_CONTROL6: Self = Self(42949675024);
    pub const KEYC_SECONDCLICK9_CONTROL6: Self = Self(42949675280);
    pub const KEYC_SECONDCLICK10_CONTROL6: Self = Self(42949675536);
    pub const KEYC_SECONDCLICK11_CONTROL6: Self = Self(42949675792);
    pub const KEYC_SECONDCLICK_CONTROL7: Self = Self(42949672977);
    pub const KEYC_SECONDCLICK1_CONTROL7: Self = Self(42949673233);
    pub const KEYC_SECONDCLICK2_CONTROL7: Self = Self(42949673489);
    pub const KEYC_SECONDCLICK3_CONTROL7: Self = Self(42949673745);
    pub const KEYC_SECONDCLICK6_CONTROL7: Self = Self(42949674513);
    pub const KEYC_SECONDCLICK7_CONTROL7: Self = Self(42949674769);
    pub const KEYC_SECONDCLICK8_CONTROL7: Self = Self(42949675025);
    pub const KEYC_SECONDCLICK9_CONTROL7: Self = Self(42949675281);
    pub const KEYC_SECONDCLICK10_CONTROL7: Self = Self(42949675537);
    pub const KEYC_SECONDCLICK11_CONTROL7: Self = Self(42949675793);
    pub const KEYC_SECONDCLICK_CONTROL8: Self = Self(42949672978);
    pub const KEYC_SECONDCLICK1_CONTROL8: Self = Self(42949673234);
    pub const KEYC_SECONDCLICK2_CONTROL8: Self = Self(42949673490);
    pub const KEYC_SECONDCLICK3_CONTROL8: Self = Self(42949673746);
    pub const KEYC_SECONDCLICK6_CONTROL8: Self = Self(42949674514);
    pub const KEYC_SECONDCLICK7_CONTROL8: Self = Self(42949674770);
    pub const KEYC_SECONDCLICK8_CONTROL8: Self = Self(42949675026);
    pub const KEYC_SECONDCLICK9_CONTROL8: Self = Self(42949675282);
    pub const KEYC_SECONDCLICK10_CONTROL8: Self = Self(42949675538);
    pub const KEYC_SECONDCLICK11_CONTROL8: Self = Self(42949675794);
    pub const KEYC_SECONDCLICK_CONTROL9: Self = Self(42949672979);
    pub const KEYC_SECONDCLICK1_CONTROL9: Self = Self(42949673235);
    pub const KEYC_SECONDCLICK2_CONTROL9: Self = Self(42949673491);
    pub const KEYC_SECONDCLICK3_CONTROL9: Self = Self(42949673747);
    pub const KEYC_SECONDCLICK6_CONTROL9: Self = Self(42949674515);
    pub const KEYC_SECONDCLICK7_CONTROL9: Self = Self(42949674771);
    pub const KEYC_SECONDCLICK8_CONTROL9: Self = Self(42949675027);
    pub const KEYC_SECONDCLICK9_CONTROL9: Self = Self(42949675283);
    pub const KEYC_SECONDCLICK10_CONTROL9: Self = Self(42949675539);
    pub const KEYC_SECONDCLICK11_CONTROL9: Self = Self(42949675795);
    pub const KEYC_DOUBLECLICK_PANE: Self = Self(47244640256);
    pub const KEYC_DOUBLECLICK1_PANE: Self = Self(47244640512);
    pub const KEYC_DOUBLECLICK2_PANE: Self = Self(47244640768);
    pub const KEYC_DOUBLECLICK3_PANE: Self = Self(47244641024);
    pub const KEYC_DOUBLECLICK6_PANE: Self = Self(47244641792);
    pub const KEYC_DOUBLECLICK7_PANE: Self = Self(47244642048);
    pub const KEYC_DOUBLECLICK8_PANE: Self = Self(47244642304);
    pub const KEYC_DOUBLECLICK9_PANE: Self = Self(47244642560);
    pub const KEYC_DOUBLECLICK10_PANE: Self = Self(47244642816);
    pub const KEYC_DOUBLECLICK11_PANE: Self = Self(47244643072);
    pub const KEYC_DOUBLECLICK_STATUS: Self = Self(47244640257);
    pub const KEYC_DOUBLECLICK1_STATUS: Self = Self(47244640513);
    pub const KEYC_DOUBLECLICK2_STATUS: Self = Self(47244640769);
    pub const KEYC_DOUBLECLICK3_STATUS: Self = Self(47244641025);
    pub const KEYC_DOUBLECLICK6_STATUS: Self = Self(47244641793);
    pub const KEYC_DOUBLECLICK7_STATUS: Self = Self(47244642049);
    pub const KEYC_DOUBLECLICK8_STATUS: Self = Self(47244642305);
    pub const KEYC_DOUBLECLICK9_STATUS: Self = Self(47244642561);
    pub const KEYC_DOUBLECLICK10_STATUS: Self = Self(47244642817);
    pub const KEYC_DOUBLECLICK11_STATUS: Self = Self(47244643073);
    pub const KEYC_DOUBLECLICK_STATUS_LEFT: Self = Self(47244640258);
    pub const KEYC_DOUBLECLICK1_STATUS_LEFT: Self = Self(47244640514);
    pub const KEYC_DOUBLECLICK2_STATUS_LEFT: Self = Self(47244640770);
    pub const KEYC_DOUBLECLICK3_STATUS_LEFT: Self = Self(47244641026);
    pub const KEYC_DOUBLECLICK6_STATUS_LEFT: Self = Self(47244641794);
    pub const KEYC_DOUBLECLICK7_STATUS_LEFT: Self = Self(47244642050);
    pub const KEYC_DOUBLECLICK8_STATUS_LEFT: Self = Self(47244642306);
    pub const KEYC_DOUBLECLICK9_STATUS_LEFT: Self = Self(47244642562);
    pub const KEYC_DOUBLECLICK10_STATUS_LEFT: Self = Self(47244642818);
    pub const KEYC_DOUBLECLICK11_STATUS_LEFT: Self = Self(47244643074);
    pub const KEYC_DOUBLECLICK_STATUS_RIGHT: Self = Self(47244640259);
    pub const KEYC_DOUBLECLICK1_STATUS_RIGHT: Self = Self(47244640515);
    pub const KEYC_DOUBLECLICK2_STATUS_RIGHT: Self = Self(47244640771);
    pub const KEYC_DOUBLECLICK3_STATUS_RIGHT: Self = Self(47244641027);
    pub const KEYC_DOUBLECLICK6_STATUS_RIGHT: Self = Self(47244641795);
    pub const KEYC_DOUBLECLICK7_STATUS_RIGHT: Self = Self(47244642051);
    pub const KEYC_DOUBLECLICK8_STATUS_RIGHT: Self = Self(47244642307);
    pub const KEYC_DOUBLECLICK9_STATUS_RIGHT: Self = Self(47244642563);
    pub const KEYC_DOUBLECLICK10_STATUS_RIGHT: Self = Self(47244642819);
    pub const KEYC_DOUBLECLICK11_STATUS_RIGHT: Self = Self(47244643075);
    pub const KEYC_DOUBLECLICK_STATUS_DEFAULT: Self = Self(47244640260);
    pub const KEYC_DOUBLECLICK1_STATUS_DEFAULT: Self = Self(47244640516);
    pub const KEYC_DOUBLECLICK2_STATUS_DEFAULT: Self = Self(47244640772);
    pub const KEYC_DOUBLECLICK3_STATUS_DEFAULT: Self = Self(47244641028);
    pub const KEYC_DOUBLECLICK6_STATUS_DEFAULT: Self = Self(47244641796);
    pub const KEYC_DOUBLECLICK7_STATUS_DEFAULT: Self = Self(47244642052);
    pub const KEYC_DOUBLECLICK8_STATUS_DEFAULT: Self = Self(47244642308);
    pub const KEYC_DOUBLECLICK9_STATUS_DEFAULT: Self = Self(47244642564);
    pub const KEYC_DOUBLECLICK10_STATUS_DEFAULT: Self = Self(47244642820);
    pub const KEYC_DOUBLECLICK11_STATUS_DEFAULT: Self = Self(47244643076);
    pub const KEYC_DOUBLECLICK_BORDER: Self = Self(47244640261);
    pub const KEYC_DOUBLECLICK1_BORDER: Self = Self(47244640517);
    pub const KEYC_DOUBLECLICK2_BORDER: Self = Self(47244640773);
    pub const KEYC_DOUBLECLICK3_BORDER: Self = Self(47244641029);
    pub const KEYC_DOUBLECLICK6_BORDER: Self = Self(47244641797);
    pub const KEYC_DOUBLECLICK7_BORDER: Self = Self(47244642053);
    pub const KEYC_DOUBLECLICK8_BORDER: Self = Self(47244642309);
    pub const KEYC_DOUBLECLICK9_BORDER: Self = Self(47244642565);
    pub const KEYC_DOUBLECLICK10_BORDER: Self = Self(47244642821);
    pub const KEYC_DOUBLECLICK11_BORDER: Self = Self(47244643077);
    pub const KEYC_DOUBLECLICK_SCROLLBAR_UP: Self = Self(47244640262);
    pub const KEYC_DOUBLECLICK1_SCROLLBAR_UP: Self = Self(47244640518);
    pub const KEYC_DOUBLECLICK2_SCROLLBAR_UP: Self = Self(47244640774);
    pub const KEYC_DOUBLECLICK3_SCROLLBAR_UP: Self = Self(47244641030);
    pub const KEYC_DOUBLECLICK6_SCROLLBAR_UP: Self = Self(47244641798);
    pub const KEYC_DOUBLECLICK7_SCROLLBAR_UP: Self = Self(47244642054);
    pub const KEYC_DOUBLECLICK8_SCROLLBAR_UP: Self = Self(47244642310);
    pub const KEYC_DOUBLECLICK9_SCROLLBAR_UP: Self = Self(47244642566);
    pub const KEYC_DOUBLECLICK10_SCROLLBAR_UP: Self = Self(47244642822);
    pub const KEYC_DOUBLECLICK11_SCROLLBAR_UP: Self = Self(47244643078);
    pub const KEYC_DOUBLECLICK_SCROLLBAR_SLIDER: Self = Self(47244640263);
    pub const KEYC_DOUBLECLICK1_SCROLLBAR_SLIDER: Self = Self(47244640519);
    pub const KEYC_DOUBLECLICK2_SCROLLBAR_SLIDER: Self = Self(47244640775);
    pub const KEYC_DOUBLECLICK3_SCROLLBAR_SLIDER: Self = Self(47244641031);
    pub const KEYC_DOUBLECLICK6_SCROLLBAR_SLIDER: Self = Self(47244641799);
    pub const KEYC_DOUBLECLICK7_SCROLLBAR_SLIDER: Self = Self(47244642055);
    pub const KEYC_DOUBLECLICK8_SCROLLBAR_SLIDER: Self = Self(47244642311);
    pub const KEYC_DOUBLECLICK9_SCROLLBAR_SLIDER: Self = Self(47244642567);
    pub const KEYC_DOUBLECLICK10_SCROLLBAR_SLIDER: Self = Self(47244642823);
    pub const KEYC_DOUBLECLICK11_SCROLLBAR_SLIDER: Self = Self(47244643079);
    pub const KEYC_DOUBLECLICK_SCROLLBAR_DOWN: Self = Self(47244640264);
    pub const KEYC_DOUBLECLICK1_SCROLLBAR_DOWN: Self = Self(47244640520);
    pub const KEYC_DOUBLECLICK2_SCROLLBAR_DOWN: Self = Self(47244640776);
    pub const KEYC_DOUBLECLICK3_SCROLLBAR_DOWN: Self = Self(47244641032);
    pub const KEYC_DOUBLECLICK6_SCROLLBAR_DOWN: Self = Self(47244641800);
    pub const KEYC_DOUBLECLICK7_SCROLLBAR_DOWN: Self = Self(47244642056);
    pub const KEYC_DOUBLECLICK8_SCROLLBAR_DOWN: Self = Self(47244642312);
    pub const KEYC_DOUBLECLICK9_SCROLLBAR_DOWN: Self = Self(47244642568);
    pub const KEYC_DOUBLECLICK10_SCROLLBAR_DOWN: Self = Self(47244642824);
    pub const KEYC_DOUBLECLICK11_SCROLLBAR_DOWN: Self = Self(47244643080);
    pub const KEYC_DOUBLECLICK_EMPTY: Self = Self(47244640265);
    pub const KEYC_DOUBLECLICK1_EMPTY: Self = Self(47244640521);
    pub const KEYC_DOUBLECLICK2_EMPTY: Self = Self(47244640777);
    pub const KEYC_DOUBLECLICK3_EMPTY: Self = Self(47244641033);
    pub const KEYC_DOUBLECLICK6_EMPTY: Self = Self(47244641801);
    pub const KEYC_DOUBLECLICK7_EMPTY: Self = Self(47244642057);
    pub const KEYC_DOUBLECLICK8_EMPTY: Self = Self(47244642313);
    pub const KEYC_DOUBLECLICK9_EMPTY: Self = Self(47244642569);
    pub const KEYC_DOUBLECLICK10_EMPTY: Self = Self(47244642825);
    pub const KEYC_DOUBLECLICK11_EMPTY: Self = Self(47244643081);
    pub const KEYC_DOUBLECLICK_CONTROL0: Self = Self(47244640266);
    pub const KEYC_DOUBLECLICK1_CONTROL0: Self = Self(47244640522);
    pub const KEYC_DOUBLECLICK2_CONTROL0: Self = Self(47244640778);
    pub const KEYC_DOUBLECLICK3_CONTROL0: Self = Self(47244641034);
    pub const KEYC_DOUBLECLICK6_CONTROL0: Self = Self(47244641802);
    pub const KEYC_DOUBLECLICK7_CONTROL0: Self = Self(47244642058);
    pub const KEYC_DOUBLECLICK8_CONTROL0: Self = Self(47244642314);
    pub const KEYC_DOUBLECLICK9_CONTROL0: Self = Self(47244642570);
    pub const KEYC_DOUBLECLICK10_CONTROL0: Self = Self(47244642826);
    pub const KEYC_DOUBLECLICK11_CONTROL0: Self = Self(47244643082);
    pub const KEYC_DOUBLECLICK_CONTROL1: Self = Self(47244640267);
    pub const KEYC_DOUBLECLICK1_CONTROL1: Self = Self(47244640523);
    pub const KEYC_DOUBLECLICK2_CONTROL1: Self = Self(47244640779);
    pub const KEYC_DOUBLECLICK3_CONTROL1: Self = Self(47244641035);
    pub const KEYC_DOUBLECLICK6_CONTROL1: Self = Self(47244641803);
    pub const KEYC_DOUBLECLICK7_CONTROL1: Self = Self(47244642059);
    pub const KEYC_DOUBLECLICK8_CONTROL1: Self = Self(47244642315);
    pub const KEYC_DOUBLECLICK9_CONTROL1: Self = Self(47244642571);
    pub const KEYC_DOUBLECLICK10_CONTROL1: Self = Self(47244642827);
    pub const KEYC_DOUBLECLICK11_CONTROL1: Self = Self(47244643083);
    pub const KEYC_DOUBLECLICK_CONTROL2: Self = Self(47244640268);
    pub const KEYC_DOUBLECLICK1_CONTROL2: Self = Self(47244640524);
    pub const KEYC_DOUBLECLICK2_CONTROL2: Self = Self(47244640780);
    pub const KEYC_DOUBLECLICK3_CONTROL2: Self = Self(47244641036);
    pub const KEYC_DOUBLECLICK6_CONTROL2: Self = Self(47244641804);
    pub const KEYC_DOUBLECLICK7_CONTROL2: Self = Self(47244642060);
    pub const KEYC_DOUBLECLICK8_CONTROL2: Self = Self(47244642316);
    pub const KEYC_DOUBLECLICK9_CONTROL2: Self = Self(47244642572);
    pub const KEYC_DOUBLECLICK10_CONTROL2: Self = Self(47244642828);
    pub const KEYC_DOUBLECLICK11_CONTROL2: Self = Self(47244643084);
    pub const KEYC_DOUBLECLICK_CONTROL3: Self = Self(47244640269);
    pub const KEYC_DOUBLECLICK1_CONTROL3: Self = Self(47244640525);
    pub const KEYC_DOUBLECLICK2_CONTROL3: Self = Self(47244640781);
    pub const KEYC_DOUBLECLICK3_CONTROL3: Self = Self(47244641037);
    pub const KEYC_DOUBLECLICK6_CONTROL3: Self = Self(47244641805);
    pub const KEYC_DOUBLECLICK7_CONTROL3: Self = Self(47244642061);
    pub const KEYC_DOUBLECLICK8_CONTROL3: Self = Self(47244642317);
    pub const KEYC_DOUBLECLICK9_CONTROL3: Self = Self(47244642573);
    pub const KEYC_DOUBLECLICK10_CONTROL3: Self = Self(47244642829);
    pub const KEYC_DOUBLECLICK11_CONTROL3: Self = Self(47244643085);
    pub const KEYC_DOUBLECLICK_CONTROL4: Self = Self(47244640270);
    pub const KEYC_DOUBLECLICK1_CONTROL4: Self = Self(47244640526);
    pub const KEYC_DOUBLECLICK2_CONTROL4: Self = Self(47244640782);
    pub const KEYC_DOUBLECLICK3_CONTROL4: Self = Self(47244641038);
    pub const KEYC_DOUBLECLICK6_CONTROL4: Self = Self(47244641806);
    pub const KEYC_DOUBLECLICK7_CONTROL4: Self = Self(47244642062);
    pub const KEYC_DOUBLECLICK8_CONTROL4: Self = Self(47244642318);
    pub const KEYC_DOUBLECLICK9_CONTROL4: Self = Self(47244642574);
    pub const KEYC_DOUBLECLICK10_CONTROL4: Self = Self(47244642830);
    pub const KEYC_DOUBLECLICK11_CONTROL4: Self = Self(47244643086);
    pub const KEYC_DOUBLECLICK_CONTROL5: Self = Self(47244640271);
    pub const KEYC_DOUBLECLICK1_CONTROL5: Self = Self(47244640527);
    pub const KEYC_DOUBLECLICK2_CONTROL5: Self = Self(47244640783);
    pub const KEYC_DOUBLECLICK3_CONTROL5: Self = Self(47244641039);
    pub const KEYC_DOUBLECLICK6_CONTROL5: Self = Self(47244641807);
    pub const KEYC_DOUBLECLICK7_CONTROL5: Self = Self(47244642063);
    pub const KEYC_DOUBLECLICK8_CONTROL5: Self = Self(47244642319);
    pub const KEYC_DOUBLECLICK9_CONTROL5: Self = Self(47244642575);
    pub const KEYC_DOUBLECLICK10_CONTROL5: Self = Self(47244642831);
    pub const KEYC_DOUBLECLICK11_CONTROL5: Self = Self(47244643087);
    pub const KEYC_DOUBLECLICK_CONTROL6: Self = Self(47244640272);
    pub const KEYC_DOUBLECLICK1_CONTROL6: Self = Self(47244640528);
    pub const KEYC_DOUBLECLICK2_CONTROL6: Self = Self(47244640784);
    pub const KEYC_DOUBLECLICK3_CONTROL6: Self = Self(47244641040);
    pub const KEYC_DOUBLECLICK6_CONTROL6: Self = Self(47244641808);
    pub const KEYC_DOUBLECLICK7_CONTROL6: Self = Self(47244642064);
    pub const KEYC_DOUBLECLICK8_CONTROL6: Self = Self(47244642320);
    pub const KEYC_DOUBLECLICK9_CONTROL6: Self = Self(47244642576);
    pub const KEYC_DOUBLECLICK10_CONTROL6: Self = Self(47244642832);
    pub const KEYC_DOUBLECLICK11_CONTROL6: Self = Self(47244643088);
    pub const KEYC_DOUBLECLICK_CONTROL7: Self = Self(47244640273);
    pub const KEYC_DOUBLECLICK1_CONTROL7: Self = Self(47244640529);
    pub const KEYC_DOUBLECLICK2_CONTROL7: Self = Self(47244640785);
    pub const KEYC_DOUBLECLICK3_CONTROL7: Self = Self(47244641041);
    pub const KEYC_DOUBLECLICK6_CONTROL7: Self = Self(47244641809);
    pub const KEYC_DOUBLECLICK7_CONTROL7: Self = Self(47244642065);
    pub const KEYC_DOUBLECLICK8_CONTROL7: Self = Self(47244642321);
    pub const KEYC_DOUBLECLICK9_CONTROL7: Self = Self(47244642577);
    pub const KEYC_DOUBLECLICK10_CONTROL7: Self = Self(47244642833);
    pub const KEYC_DOUBLECLICK11_CONTROL7: Self = Self(47244643089);
    pub const KEYC_DOUBLECLICK_CONTROL8: Self = Self(47244640274);
    pub const KEYC_DOUBLECLICK1_CONTROL8: Self = Self(47244640530);
    pub const KEYC_DOUBLECLICK2_CONTROL8: Self = Self(47244640786);
    pub const KEYC_DOUBLECLICK3_CONTROL8: Self = Self(47244641042);
    pub const KEYC_DOUBLECLICK6_CONTROL8: Self = Self(47244641810);
    pub const KEYC_DOUBLECLICK7_CONTROL8: Self = Self(47244642066);
    pub const KEYC_DOUBLECLICK8_CONTROL8: Self = Self(47244642322);
    pub const KEYC_DOUBLECLICK9_CONTROL8: Self = Self(47244642578);
    pub const KEYC_DOUBLECLICK10_CONTROL8: Self = Self(47244642834);
    pub const KEYC_DOUBLECLICK11_CONTROL8: Self = Self(47244643090);
    pub const KEYC_DOUBLECLICK_CONTROL9: Self = Self(47244640275);
    pub const KEYC_DOUBLECLICK1_CONTROL9: Self = Self(47244640531);
    pub const KEYC_DOUBLECLICK2_CONTROL9: Self = Self(47244640787);
    pub const KEYC_DOUBLECLICK3_CONTROL9: Self = Self(47244641043);
    pub const KEYC_DOUBLECLICK6_CONTROL9: Self = Self(47244641811);
    pub const KEYC_DOUBLECLICK7_CONTROL9: Self = Self(47244642067);
    pub const KEYC_DOUBLECLICK8_CONTROL9: Self = Self(47244642323);
    pub const KEYC_DOUBLECLICK9_CONTROL9: Self = Self(47244642579);
    pub const KEYC_DOUBLECLICK10_CONTROL9: Self = Self(47244642835);
    pub const KEYC_DOUBLECLICK11_CONTROL9: Self = Self(47244643091);
    pub const KEYC_TRIPLECLICK_PANE: Self = Self(51539607552);
    pub const KEYC_TRIPLECLICK1_PANE: Self = Self(51539607808);
    pub const KEYC_TRIPLECLICK2_PANE: Self = Self(51539608064);
    pub const KEYC_TRIPLECLICK3_PANE: Self = Self(51539608320);
    pub const KEYC_TRIPLECLICK6_PANE: Self = Self(51539609088);
    pub const KEYC_TRIPLECLICK7_PANE: Self = Self(51539609344);
    pub const KEYC_TRIPLECLICK8_PANE: Self = Self(51539609600);
    pub const KEYC_TRIPLECLICK9_PANE: Self = Self(51539609856);
    pub const KEYC_TRIPLECLICK10_PANE: Self = Self(51539610112);
    pub const KEYC_TRIPLECLICK11_PANE: Self = Self(51539610368);
    pub const KEYC_TRIPLECLICK_STATUS: Self = Self(51539607553);
    pub const KEYC_TRIPLECLICK1_STATUS: Self = Self(51539607809);
    pub const KEYC_TRIPLECLICK2_STATUS: Self = Self(51539608065);
    pub const KEYC_TRIPLECLICK3_STATUS: Self = Self(51539608321);
    pub const KEYC_TRIPLECLICK6_STATUS: Self = Self(51539609089);
    pub const KEYC_TRIPLECLICK7_STATUS: Self = Self(51539609345);
    pub const KEYC_TRIPLECLICK8_STATUS: Self = Self(51539609601);
    pub const KEYC_TRIPLECLICK9_STATUS: Self = Self(51539609857);
    pub const KEYC_TRIPLECLICK10_STATUS: Self = Self(51539610113);
    pub const KEYC_TRIPLECLICK11_STATUS: Self = Self(51539610369);
    pub const KEYC_TRIPLECLICK_STATUS_LEFT: Self = Self(51539607554);
    pub const KEYC_TRIPLECLICK1_STATUS_LEFT: Self = Self(51539607810);
    pub const KEYC_TRIPLECLICK2_STATUS_LEFT: Self = Self(51539608066);
    pub const KEYC_TRIPLECLICK3_STATUS_LEFT: Self = Self(51539608322);
    pub const KEYC_TRIPLECLICK6_STATUS_LEFT: Self = Self(51539609090);
    pub const KEYC_TRIPLECLICK7_STATUS_LEFT: Self = Self(51539609346);
    pub const KEYC_TRIPLECLICK8_STATUS_LEFT: Self = Self(51539609602);
    pub const KEYC_TRIPLECLICK9_STATUS_LEFT: Self = Self(51539609858);
    pub const KEYC_TRIPLECLICK10_STATUS_LEFT: Self = Self(51539610114);
    pub const KEYC_TRIPLECLICK11_STATUS_LEFT: Self = Self(51539610370);
    pub const KEYC_TRIPLECLICK_STATUS_RIGHT: Self = Self(51539607555);
    pub const KEYC_TRIPLECLICK1_STATUS_RIGHT: Self = Self(51539607811);
    pub const KEYC_TRIPLECLICK2_STATUS_RIGHT: Self = Self(51539608067);
    pub const KEYC_TRIPLECLICK3_STATUS_RIGHT: Self = Self(51539608323);
    pub const KEYC_TRIPLECLICK6_STATUS_RIGHT: Self = Self(51539609091);
    pub const KEYC_TRIPLECLICK7_STATUS_RIGHT: Self = Self(51539609347);
    pub const KEYC_TRIPLECLICK8_STATUS_RIGHT: Self = Self(51539609603);
    pub const KEYC_TRIPLECLICK9_STATUS_RIGHT: Self = Self(51539609859);
    pub const KEYC_TRIPLECLICK10_STATUS_RIGHT: Self = Self(51539610115);
    pub const KEYC_TRIPLECLICK11_STATUS_RIGHT: Self = Self(51539610371);
    pub const KEYC_TRIPLECLICK_STATUS_DEFAULT: Self = Self(51539607556);
    pub const KEYC_TRIPLECLICK1_STATUS_DEFAULT: Self = Self(51539607812);
    pub const KEYC_TRIPLECLICK2_STATUS_DEFAULT: Self = Self(51539608068);
    pub const KEYC_TRIPLECLICK3_STATUS_DEFAULT: Self = Self(51539608324);
    pub const KEYC_TRIPLECLICK6_STATUS_DEFAULT: Self = Self(51539609092);
    pub const KEYC_TRIPLECLICK7_STATUS_DEFAULT: Self = Self(51539609348);
    pub const KEYC_TRIPLECLICK8_STATUS_DEFAULT: Self = Self(51539609604);
    pub const KEYC_TRIPLECLICK9_STATUS_DEFAULT: Self = Self(51539609860);
    pub const KEYC_TRIPLECLICK10_STATUS_DEFAULT: Self = Self(51539610116);
    pub const KEYC_TRIPLECLICK11_STATUS_DEFAULT: Self = Self(51539610372);
    pub const KEYC_TRIPLECLICK_BORDER: Self = Self(51539607557);
    pub const KEYC_TRIPLECLICK1_BORDER: Self = Self(51539607813);
    pub const KEYC_TRIPLECLICK2_BORDER: Self = Self(51539608069);
    pub const KEYC_TRIPLECLICK3_BORDER: Self = Self(51539608325);
    pub const KEYC_TRIPLECLICK6_BORDER: Self = Self(51539609093);
    pub const KEYC_TRIPLECLICK7_BORDER: Self = Self(51539609349);
    pub const KEYC_TRIPLECLICK8_BORDER: Self = Self(51539609605);
    pub const KEYC_TRIPLECLICK9_BORDER: Self = Self(51539609861);
    pub const KEYC_TRIPLECLICK10_BORDER: Self = Self(51539610117);
    pub const KEYC_TRIPLECLICK11_BORDER: Self = Self(51539610373);
    pub const KEYC_TRIPLECLICK_SCROLLBAR_UP: Self = Self(51539607558);
    pub const KEYC_TRIPLECLICK1_SCROLLBAR_UP: Self = Self(51539607814);
    pub const KEYC_TRIPLECLICK2_SCROLLBAR_UP: Self = Self(51539608070);
    pub const KEYC_TRIPLECLICK3_SCROLLBAR_UP: Self = Self(51539608326);
    pub const KEYC_TRIPLECLICK6_SCROLLBAR_UP: Self = Self(51539609094);
    pub const KEYC_TRIPLECLICK7_SCROLLBAR_UP: Self = Self(51539609350);
    pub const KEYC_TRIPLECLICK8_SCROLLBAR_UP: Self = Self(51539609606);
    pub const KEYC_TRIPLECLICK9_SCROLLBAR_UP: Self = Self(51539609862);
    pub const KEYC_TRIPLECLICK10_SCROLLBAR_UP: Self = Self(51539610118);
    pub const KEYC_TRIPLECLICK11_SCROLLBAR_UP: Self = Self(51539610374);
    pub const KEYC_TRIPLECLICK_SCROLLBAR_SLIDER: Self = Self(51539607559);
    pub const KEYC_TRIPLECLICK1_SCROLLBAR_SLIDER: Self = Self(51539607815);
    pub const KEYC_TRIPLECLICK2_SCROLLBAR_SLIDER: Self = Self(51539608071);
    pub const KEYC_TRIPLECLICK3_SCROLLBAR_SLIDER: Self = Self(51539608327);
    pub const KEYC_TRIPLECLICK6_SCROLLBAR_SLIDER: Self = Self(51539609095);
    pub const KEYC_TRIPLECLICK7_SCROLLBAR_SLIDER: Self = Self(51539609351);
    pub const KEYC_TRIPLECLICK8_SCROLLBAR_SLIDER: Self = Self(51539609607);
    pub const KEYC_TRIPLECLICK9_SCROLLBAR_SLIDER: Self = Self(51539609863);
    pub const KEYC_TRIPLECLICK10_SCROLLBAR_SLIDER: Self = Self(51539610119);
    pub const KEYC_TRIPLECLICK11_SCROLLBAR_SLIDER: Self = Self(51539610375);
    pub const KEYC_TRIPLECLICK_SCROLLBAR_DOWN: Self = Self(51539607560);
    pub const KEYC_TRIPLECLICK1_SCROLLBAR_DOWN: Self = Self(51539607816);
    pub const KEYC_TRIPLECLICK2_SCROLLBAR_DOWN: Self = Self(51539608072);
    pub const KEYC_TRIPLECLICK3_SCROLLBAR_DOWN: Self = Self(51539608328);
    pub const KEYC_TRIPLECLICK6_SCROLLBAR_DOWN: Self = Self(51539609096);
    pub const KEYC_TRIPLECLICK7_SCROLLBAR_DOWN: Self = Self(51539609352);
    pub const KEYC_TRIPLECLICK8_SCROLLBAR_DOWN: Self = Self(51539609608);
    pub const KEYC_TRIPLECLICK9_SCROLLBAR_DOWN: Self = Self(51539609864);
    pub const KEYC_TRIPLECLICK10_SCROLLBAR_DOWN: Self = Self(51539610120);
    pub const KEYC_TRIPLECLICK11_SCROLLBAR_DOWN: Self = Self(51539610376);
    pub const KEYC_TRIPLECLICK_EMPTY: Self = Self(51539607561);
    pub const KEYC_TRIPLECLICK1_EMPTY: Self = Self(51539607817);
    pub const KEYC_TRIPLECLICK2_EMPTY: Self = Self(51539608073);
    pub const KEYC_TRIPLECLICK3_EMPTY: Self = Self(51539608329);
    pub const KEYC_TRIPLECLICK6_EMPTY: Self = Self(51539609097);
    pub const KEYC_TRIPLECLICK7_EMPTY: Self = Self(51539609353);
    pub const KEYC_TRIPLECLICK8_EMPTY: Self = Self(51539609609);
    pub const KEYC_TRIPLECLICK9_EMPTY: Self = Self(51539609865);
    pub const KEYC_TRIPLECLICK10_EMPTY: Self = Self(51539610121);
    pub const KEYC_TRIPLECLICK11_EMPTY: Self = Self(51539610377);
    pub const KEYC_TRIPLECLICK_CONTROL0: Self = Self(51539607562);
    pub const KEYC_TRIPLECLICK1_CONTROL0: Self = Self(51539607818);
    pub const KEYC_TRIPLECLICK2_CONTROL0: Self = Self(51539608074);
    pub const KEYC_TRIPLECLICK3_CONTROL0: Self = Self(51539608330);
    pub const KEYC_TRIPLECLICK6_CONTROL0: Self = Self(51539609098);
    pub const KEYC_TRIPLECLICK7_CONTROL0: Self = Self(51539609354);
    pub const KEYC_TRIPLECLICK8_CONTROL0: Self = Self(51539609610);
    pub const KEYC_TRIPLECLICK9_CONTROL0: Self = Self(51539609866);
    pub const KEYC_TRIPLECLICK10_CONTROL0: Self = Self(51539610122);
    pub const KEYC_TRIPLECLICK11_CONTROL0: Self = Self(51539610378);
    pub const KEYC_TRIPLECLICK_CONTROL1: Self = Self(51539607563);
    pub const KEYC_TRIPLECLICK1_CONTROL1: Self = Self(51539607819);
    pub const KEYC_TRIPLECLICK2_CONTROL1: Self = Self(51539608075);
    pub const KEYC_TRIPLECLICK3_CONTROL1: Self = Self(51539608331);
    pub const KEYC_TRIPLECLICK6_CONTROL1: Self = Self(51539609099);
    pub const KEYC_TRIPLECLICK7_CONTROL1: Self = Self(51539609355);
    pub const KEYC_TRIPLECLICK8_CONTROL1: Self = Self(51539609611);
    pub const KEYC_TRIPLECLICK9_CONTROL1: Self = Self(51539609867);
    pub const KEYC_TRIPLECLICK10_CONTROL1: Self = Self(51539610123);
    pub const KEYC_TRIPLECLICK11_CONTROL1: Self = Self(51539610379);
    pub const KEYC_TRIPLECLICK_CONTROL2: Self = Self(51539607564);
    pub const KEYC_TRIPLECLICK1_CONTROL2: Self = Self(51539607820);
    pub const KEYC_TRIPLECLICK2_CONTROL2: Self = Self(51539608076);
    pub const KEYC_TRIPLECLICK3_CONTROL2: Self = Self(51539608332);
    pub const KEYC_TRIPLECLICK6_CONTROL2: Self = Self(51539609100);
    pub const KEYC_TRIPLECLICK7_CONTROL2: Self = Self(51539609356);
    pub const KEYC_TRIPLECLICK8_CONTROL2: Self = Self(51539609612);
    pub const KEYC_TRIPLECLICK9_CONTROL2: Self = Self(51539609868);
    pub const KEYC_TRIPLECLICK10_CONTROL2: Self = Self(51539610124);
    pub const KEYC_TRIPLECLICK11_CONTROL2: Self = Self(51539610380);
    pub const KEYC_TRIPLECLICK_CONTROL3: Self = Self(51539607565);
    pub const KEYC_TRIPLECLICK1_CONTROL3: Self = Self(51539607821);
    pub const KEYC_TRIPLECLICK2_CONTROL3: Self = Self(51539608077);
    pub const KEYC_TRIPLECLICK3_CONTROL3: Self = Self(51539608333);
    pub const KEYC_TRIPLECLICK6_CONTROL3: Self = Self(51539609101);
    pub const KEYC_TRIPLECLICK7_CONTROL3: Self = Self(51539609357);
    pub const KEYC_TRIPLECLICK8_CONTROL3: Self = Self(51539609613);
    pub const KEYC_TRIPLECLICK9_CONTROL3: Self = Self(51539609869);
    pub const KEYC_TRIPLECLICK10_CONTROL3: Self = Self(51539610125);
    pub const KEYC_TRIPLECLICK11_CONTROL3: Self = Self(51539610381);
    pub const KEYC_TRIPLECLICK_CONTROL4: Self = Self(51539607566);
    pub const KEYC_TRIPLECLICK1_CONTROL4: Self = Self(51539607822);
    pub const KEYC_TRIPLECLICK2_CONTROL4: Self = Self(51539608078);
    pub const KEYC_TRIPLECLICK3_CONTROL4: Self = Self(51539608334);
    pub const KEYC_TRIPLECLICK6_CONTROL4: Self = Self(51539609102);
    pub const KEYC_TRIPLECLICK7_CONTROL4: Self = Self(51539609358);
    pub const KEYC_TRIPLECLICK8_CONTROL4: Self = Self(51539609614);
    pub const KEYC_TRIPLECLICK9_CONTROL4: Self = Self(51539609870);
    pub const KEYC_TRIPLECLICK10_CONTROL4: Self = Self(51539610126);
    pub const KEYC_TRIPLECLICK11_CONTROL4: Self = Self(51539610382);
    pub const KEYC_TRIPLECLICK_CONTROL5: Self = Self(51539607567);
    pub const KEYC_TRIPLECLICK1_CONTROL5: Self = Self(51539607823);
    pub const KEYC_TRIPLECLICK2_CONTROL5: Self = Self(51539608079);
    pub const KEYC_TRIPLECLICK3_CONTROL5: Self = Self(51539608335);
    pub const KEYC_TRIPLECLICK6_CONTROL5: Self = Self(51539609103);
    pub const KEYC_TRIPLECLICK7_CONTROL5: Self = Self(51539609359);
    pub const KEYC_TRIPLECLICK8_CONTROL5: Self = Self(51539609615);
    pub const KEYC_TRIPLECLICK9_CONTROL5: Self = Self(51539609871);
    pub const KEYC_TRIPLECLICK10_CONTROL5: Self = Self(51539610127);
    pub const KEYC_TRIPLECLICK11_CONTROL5: Self = Self(51539610383);
    pub const KEYC_TRIPLECLICK_CONTROL6: Self = Self(51539607568);
    pub const KEYC_TRIPLECLICK1_CONTROL6: Self = Self(51539607824);
    pub const KEYC_TRIPLECLICK2_CONTROL6: Self = Self(51539608080);
    pub const KEYC_TRIPLECLICK3_CONTROL6: Self = Self(51539608336);
    pub const KEYC_TRIPLECLICK6_CONTROL6: Self = Self(51539609104);
    pub const KEYC_TRIPLECLICK7_CONTROL6: Self = Self(51539609360);
    pub const KEYC_TRIPLECLICK8_CONTROL6: Self = Self(51539609616);
    pub const KEYC_TRIPLECLICK9_CONTROL6: Self = Self(51539609872);
    pub const KEYC_TRIPLECLICK10_CONTROL6: Self = Self(51539610128);
    pub const KEYC_TRIPLECLICK11_CONTROL6: Self = Self(51539610384);
    pub const KEYC_TRIPLECLICK_CONTROL7: Self = Self(51539607569);
    pub const KEYC_TRIPLECLICK1_CONTROL7: Self = Self(51539607825);
    pub const KEYC_TRIPLECLICK2_CONTROL7: Self = Self(51539608081);
    pub const KEYC_TRIPLECLICK3_CONTROL7: Self = Self(51539608337);
    pub const KEYC_TRIPLECLICK6_CONTROL7: Self = Self(51539609105);
    pub const KEYC_TRIPLECLICK7_CONTROL7: Self = Self(51539609361);
    pub const KEYC_TRIPLECLICK8_CONTROL7: Self = Self(51539609617);
    pub const KEYC_TRIPLECLICK9_CONTROL7: Self = Self(51539609873);
    pub const KEYC_TRIPLECLICK10_CONTROL7: Self = Self(51539610129);
    pub const KEYC_TRIPLECLICK11_CONTROL7: Self = Self(51539610385);
    pub const KEYC_TRIPLECLICK_CONTROL8: Self = Self(51539607570);
    pub const KEYC_TRIPLECLICK1_CONTROL8: Self = Self(51539607826);
    pub const KEYC_TRIPLECLICK2_CONTROL8: Self = Self(51539608082);
    pub const KEYC_TRIPLECLICK3_CONTROL8: Self = Self(51539608338);
    pub const KEYC_TRIPLECLICK6_CONTROL8: Self = Self(51539609106);
    pub const KEYC_TRIPLECLICK7_CONTROL8: Self = Self(51539609362);
    pub const KEYC_TRIPLECLICK8_CONTROL8: Self = Self(51539609618);
    pub const KEYC_TRIPLECLICK9_CONTROL8: Self = Self(51539609874);
    pub const KEYC_TRIPLECLICK10_CONTROL8: Self = Self(51539610130);
    pub const KEYC_TRIPLECLICK11_CONTROL8: Self = Self(51539610386);
    pub const KEYC_TRIPLECLICK_CONTROL9: Self = Self(51539607571);
    pub const KEYC_TRIPLECLICK1_CONTROL9: Self = Self(51539607827);
    pub const KEYC_TRIPLECLICK2_CONTROL9: Self = Self(51539608083);
    pub const KEYC_TRIPLECLICK3_CONTROL9: Self = Self(51539608339);
    pub const KEYC_TRIPLECLICK6_CONTROL9: Self = Self(51539609107);
    pub const KEYC_TRIPLECLICK7_CONTROL9: Self = Self(51539609363);
    pub const KEYC_TRIPLECLICK8_CONTROL9: Self = Self(51539609619);
    pub const KEYC_TRIPLECLICK9_CONTROL9: Self = Self(51539609875);
    pub const KEYC_TRIPLECLICK10_CONTROL9: Self = Self(51539610131);
    pub const KEYC_TRIPLECLICK11_CONTROL9: Self = Self(51539610387);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct utf8_state(pub ::core::ffi::c_uint);
impl utf8_state {
    pub const UTF8_MORE: Self = Self(0);
    pub const UTF8_DONE: Self = Self(1);
    pub const UTF8_ERROR: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_1 {
    pub string: *const ::core::ffi::c_char,
    pub key: key_code,
}
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const MB_LEN_MAX: ::core::ffi::c_int = 16 as ::core::ffi::c_int;
pub const KEYC_META: ::core::ffi::c_ulonglong = 0x100000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_CTRL: ::core::ffi::c_ulonglong = 0x200000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_SHIFT: ::core::ffi::c_ulonglong = 0x400000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_LITERAL: ::core::ffi::c_ulonglong = 0x1000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_KEYPAD: ::core::ffi::c_ulonglong = 0x2000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_CURSOR: ::core::ffi::c_ulonglong = 0x4000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_IMPLIED_META: ::core::ffi::c_ulonglong = 0x8000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_BUILD_MODIFIERS: ::core::ffi::c_ulonglong = 0x10000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_SENT: ::core::ffi::c_ulonglong = 0x40000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_FLAGS: ::core::ffi::c_ulonglong = 0xff000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff
    as ::core::ffi::c_ulonglong;
pub const KEYC_NUSER: ::core::ffi::c_int = 1000 as ::core::ffi::c_int;
static mut key_string_table: [C2Rust_Unnamed_1; 1379] = [
    C2Rust_Unnamed_1 {
        string: b"F1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F1.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F2.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F3.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F4.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F5.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F6.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F7.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F8.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F9.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F10\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F10.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F11\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F11.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"F12\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_F12.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"IC\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_IC.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"Insert\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_IC.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"DC\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DC.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"Delete\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DC.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"Home\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_HOME.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"End\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_END.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"NPage\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_NPAGE.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"PageDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_NPAGE.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"PgDn\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_NPAGE.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"PPage\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_PPAGE.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"PageUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_PPAGE.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"PgUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_PPAGE.0 as key_code | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"BTab\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_BTAB.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"Space\0".as_ptr() as *const ::core::ffi::c_char,
        key: ' ' as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"BSpace\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_BSPACE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[NUL]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_NUL.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[SOH]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_SOH.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[STX]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_STX.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[ETX]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_ETX.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[EOT]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_EOT.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[ENQ]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_ENQ.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[ASC]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_ASC.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[BEL]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_BEL.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[BS]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_BS.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"Tab\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_HT.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[LF]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_LF.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[VT]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_VT.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[FF]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_FF.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"Enter\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_CR.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[SO]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_SO.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[SI]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_SI.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[DLE]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_DLE.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[DC1]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_DC1.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[DC2]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_DC2.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[DC3]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_DC3.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[DC4]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_DC4.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[NAK]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_NAK.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[SYN]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_SYN.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[ETB]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_ETB.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[CAN]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_CAN.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[EM]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_EM.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[SUB]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_SUB.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"Escape\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_ESC.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[FS]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_FS.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[GS]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_GS.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[RS]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_RS.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"[US]\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed::C0_US.0 as ::core::ffi::c_int as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"Up\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_UP.0 as key_code | KEYC_CURSOR | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"Down\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOWN.0 as key_code | KEYC_CURSOR | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"Left\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_LEFT.0 as key_code | KEYC_CURSOR | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"Right\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_RIGHT.0 as key_code | KEYC_CURSOR | KEYC_IMPLIED_META,
    },
    C2Rust_Unnamed_1 {
        string: b"KP/\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_SLASH.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP*\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_STAR.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP-\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_MINUS.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_SEVEN.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_EIGHT.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_NINE.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP+\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_PLUS.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_FOUR.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_FIVE.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_SIX.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_ONE.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_TWO.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_THREE.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KPEnter\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_ENTER.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_ZERO.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"KP.\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_KP_PERIOD.0 as key_code | KEYC_KEYPAD,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown1Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN1_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown2Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN2_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown3Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN3_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown6Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN6_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown7Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN7_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown8Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN8_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown9Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN9_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown10Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN10_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDown11Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDOWN11_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp1Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP1_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp2Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP2_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp3Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP3_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp6Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP6_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp7Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP7_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp8Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP8_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp9Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP9_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp10Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP10_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseUp11Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEUP11_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag1Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG1_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag2Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG2_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag3Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG3_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag6Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG6_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag7Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG7_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag8Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG8_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag9Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG9_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag10Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG10_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDrag11Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAG11_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd1Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND1_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd2Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND2_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd3Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND3_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd6Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND6_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd7Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND7_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd8Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND8_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd9Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND9_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10ScrollbarSlider\0".as_ptr()
            as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd10Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND10_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11ScrollbarSlider\0".as_ptr()
            as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"MouseDragEnd11Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_MOUSEDRAGEND11_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpPane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpStatus\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpStatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpStatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpStatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpEmpty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpBorder\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelUpControl9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELUP_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownPane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownStatus\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownStatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownStatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownStatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownEmpty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownBorder\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"WheelDownControl9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_WHEELDOWN_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick1Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK1_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick2Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK2_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick3Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK3_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick6Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK6_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick7Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK7_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick8Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK8_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick9Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK9_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick10Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK10_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"SecondClick11Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_SECONDCLICK11_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick1Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK1_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick2Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK2_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick3Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK3_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick6Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK6_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick7Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK7_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick8Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK8_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick9Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK9_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick10Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK10_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"DoubleClick11Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_DOUBLECLICK11_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick1Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK1_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick2Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK2_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick3Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK3_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick6Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK6_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick7Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK7_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick8Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK8_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick9Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK9_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick10Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK10_CONTROL9.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Pane\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_PANE.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Status\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_STATUS.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11StatusLeft\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_STATUS_LEFT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11StatusRight\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_STATUS_RIGHT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11StatusDefault\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_STATUS_DEFAULT.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11ScrollbarUp\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_SCROLLBAR_UP.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11ScrollbarSlider\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_SCROLLBAR_SLIDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11ScrollbarDown\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_SCROLLBAR_DOWN.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Empty\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_EMPTY.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Border\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_BORDER.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control0\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL0.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control1\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL1.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control2\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL2.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control3\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL3.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control4\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL4.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control5\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL5.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control6\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL6.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control7\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL7.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control8\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL8.0 as key_code,
    },
    C2Rust_Unnamed_1 {
        string: b"TripleClick11Control9\0".as_ptr() as *const ::core::ffi::c_char,
        key: C2Rust_Unnamed_0::KEYC_TRIPLECLICK11_CONTROL9.0 as key_code,
    },
];
unsafe extern "C" fn key_string_search_table(
    mut string: *const ::core::ffi::c_char,
) -> key_code {
    let mut i: u_int = 0;
    let mut user: u_int = 0;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[C2Rust_Unnamed_1; 1379]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_1>())
    {
        if strcasecmp(string, key_string_table[i as usize].string)
            == 0 as ::core::ffi::c_int
        {
            return key_string_table[i as usize].key;
        }
        i = i.wrapping_add(1);
    }
    if sscanf(string, b"User%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut user)
        == 1 as ::core::ffi::c_int && user <= KEYC_NUSER as u_int
    {
        return C2Rust_Unnamed_0::KEYC_USER.0.wrapping_add(user as ::core::ffi::c_ulong)
            as key_code;
    }
    return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
}
unsafe extern "C" fn key_string_get_modifiers(
    mut string: *mut *const ::core::ffi::c_char,
) -> key_code {
    let mut modifiers: key_code = 0;
    modifiers = 0 as key_code;
    while *(*string).offset(0isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        && *(*string).offset(1isize) as ::core::ffi::c_int == '-' as ::core::ffi::c_int
    {
        match *(*string).offset(0isize) as ::core::ffi::c_int {
            67 | 99 => {
                modifiers |= KEYC_CTRL;
            }
            77 | 109 => {
                modifiers |= KEYC_META;
            }
            83 | 115 => {
                modifiers |= KEYC_SHIFT;
            }
            _ => {
                *string = ::core::ptr::null::<::core::ffi::c_char>();
                return 0 as key_code;
            }
        }
        *string = (*string).offset(2 as ::core::ffi::c_int as isize);
    }
    return modifiers;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn key_string_lookup_string(
    mut string: *const ::core::ffi::c_char,
) -> key_code {
    let mut key: key_code = 0;
    let mut modifiers: key_code = 0 as key_code;
    let mut u: u_int = 0;
    let mut i: u_int = 0;
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut udp: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    let mut uc: utf8_char = 0;
    let mut m: [::core::ffi::c_char; 17] = [0; 17];
    let mut mlen: ::core::ffi::c_int = 0;
    if strcasecmp(string, b"None\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        return C2Rust_Unnamed_0::KEYC_NONE.0 as key_code;
    }
    if strcasecmp(string, b"Any\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        return C2Rust_Unnamed_0::KEYC_ANY.0 as key_code;
    }
    if *string.offset(0isize) as ::core::ffi::c_int == '0' as ::core::ffi::c_int
        && *string.offset(1isize) as ::core::ffi::c_int == 'x' as ::core::ffi::c_int
    {
        if sscanf(
            string.offset(2 as ::core::ffi::c_int as isize),
            b"%x\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut u,
        ) != 1 as ::core::ffi::c_int
        {
            return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
        }
        if u < 32 as u_int {
            return u as key_code;
        }
        mlen = wctomb(&raw mut m as *mut ::core::ffi::c_char, u as wchar_t);
        if mlen <= 0 as ::core::ffi::c_int || mlen > MB_LEN_MAX {
            return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
        }
        m[mlen as usize] = '\0' as ::core::ffi::c_char;
        udp = utf8_fromcstr(&raw mut m as *mut ::core::ffi::c_char);
        if udp.is_null()
            || (*udp.offset(0isize)).size as ::core::ffi::c_int
                == 0 as ::core::ffi::c_int
            || (*udp.offset(1isize)).size as ::core::ffi::c_int
                != 0 as ::core::ffi::c_int
            || utf8_from_data(udp.offset(0isize), &raw mut uc).0
                != utf8_state::UTF8_DONE.0
        {
            free(udp as *mut ::core::ffi::c_void);
            return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
        }
        free(udp as *mut ::core::ffi::c_void);
        return uc as key_code;
    }
    if *string.offset(0isize) as ::core::ffi::c_int == '^' as ::core::ffi::c_int
        && *string.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        if *string.offset(2isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            return tolower(*string.offset(1isize) as u_char as ::core::ffi::c_int)
                as key_code | KEYC_CTRL;
        }
        modifiers |= KEYC_CTRL;
        string = string.offset(1);
    }
    modifiers |= key_string_get_modifiers(&raw mut string);
    if string.is_null()
        || *string.offset(0isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
    }
    if *string.offset(1isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
        && *string.offset(0isize) as u_char as ::core::ffi::c_int
            <= 127 as ::core::ffi::c_int
    {
        key = *string.offset(0isize) as u_char as key_code;
        if key < 32 as key_code {
            return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
        }
    } else {
        more = utf8_open(&raw mut ud, *string as u_char);
        if more.0 == utf8_state::UTF8_MORE.0 {
            if strlen(string) != ud.size as size_t {
                return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
            }
            i = 1 as u_int;
            while i < ud.size as u_int {
                more = utf8_append(&raw mut ud, *string.offset(i as isize) as u_char);
                i = i.wrapping_add(1);
            }
            if more.0 != utf8_state::UTF8_DONE.0 {
                return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
            }
            if utf8_from_data(&raw mut ud, &raw mut uc).0 != utf8_state::UTF8_DONE.0 {
                return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
            }
            return uc as key_code | modifiers;
        }
        key = key_string_search_table(string);
        if key == C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code {
            return C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code;
        }
        if !modifiers & KEYC_META != 0 {
            key &= !KEYC_IMPLIED_META;
        }
    }
    return key | modifiers;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn key_string_lookup_key(
    mut key: key_code,
    mut with_flags: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    let mut saved: key_code = key;
    static mut out: [::core::ffi::c_char; 64] = [0; 64];
    let mut tmp: [::core::ffi::c_char; 8] = [0; 8];
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut off: size_t = 0;
    *(&raw mut out as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    '_out: {
        if key & KEYC_LITERAL != 0 {
            snprintf(
                &raw mut out as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"%c\0".as_ptr() as *const ::core::ffi::c_char,
                (key & 0xff as key_code) as ::core::ffi::c_int,
            );
        } else {
            if key & KEYC_CTRL != 0 {
                strlcat(
                    &raw mut out as *mut ::core::ffi::c_char,
                    b"C-\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                );
            }
            if key & KEYC_META != 0 {
                strlcat(
                    &raw mut out as *mut ::core::ffi::c_char,
                    b"M-\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                );
            }
            if key & KEYC_SHIFT != 0 {
                strlcat(
                    &raw mut out as *mut ::core::ffi::c_char,
                    b"S-\0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                );
            }
            key &= KEYC_MASK_KEY;
            if key == C2Rust_Unnamed_0::KEYC_NONE.0 as key_code {
                s = b"None\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_UNKNOWN.0 as key_code {
                s = b"Unknown\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_ANY.0 as key_code {
                s = b"Any\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_FOCUS_IN.0 as key_code {
                s = b"FocusIn\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_FOCUS_OUT.0 as key_code {
                s = b"FocusOut\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_PASTE_START.0 as key_code {
                s = b"PasteStart\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_PASTE_END.0 as key_code {
                s = b"PasteEnd\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_REPORT_DARK_THEME.0 as key_code {
                s = b"ReportDarkTheme\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_REPORT_LIGHT_THEME.0 as key_code {
                s = b"ReportLightTheme\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_MOUSE.0 as key_code {
                s = b"Mouse\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_DRAGGING.0 as key_code {
                s = b"Dragging\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_MOUSEMOVE_PANE.0 as key_code {
                s = b"MouseMovePane\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_MOUSEMOVE_STATUS.0 as key_code {
                s = b"MouseMoveStatus\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_MOUSEMOVE_STATUS_LEFT.0 as key_code {
                s = b"MouseMoveStatusLeft\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_MOUSEMOVE_STATUS_RIGHT.0 as key_code
            {
                s = b"MouseMoveStatusRight\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key == C2Rust_Unnamed_0::KEYC_MOUSEMOVE_BORDER.0 as key_code {
                s = b"MouseMoveBorder\0".as_ptr() as *const ::core::ffi::c_char;
            } else if key & KEYC_MASK_TYPE
                == (key_code_type::KEYC_TYPE_USER.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong) << 32 as ::core::ffi::c_int
            {
                snprintf(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 8]>(),
                    b"User%u\0".as_ptr() as *const ::core::ffi::c_char,
                    key.wrapping_sub(C2Rust_Unnamed_0::KEYC_USER.0 as key_code) as u_int,
                );
                strlcat(
                    &raw mut out as *mut ::core::ffi::c_char,
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                );
                break '_out;
            } else {
                i = 0 as u_int;
                while (i as usize)
                    < ::core::mem::size_of::<[C2Rust_Unnamed_1; 1379]>()
                        .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_1>())
                {
                    if key == key_string_table[i as usize].key & KEYC_MASK_KEY {
                        break;
                    }
                    i = i.wrapping_add(1);
                }
                if i as usize
                    != ::core::mem::size_of::<[C2Rust_Unnamed_1; 1379]>()
                        .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_1>())
                {
                    strlcat(
                        &raw mut out as *mut ::core::ffi::c_char,
                        key_string_table[i as usize].string,
                        ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                    );
                    break '_out;
                } else if key & KEYC_MASK_TYPE
                    == (key_code_type::KEYC_TYPE_UNICODE.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong) << 32 as ::core::ffi::c_int
                    && key & KEYC_MASK_KEY > 0x7f as ::core::ffi::c_ulonglong
                {
                    utf8_to_data(key as utf8_char, &raw mut ud);
                    off = strlen(&raw mut out as *mut ::core::ffi::c_char);
                    memcpy(
                        (&raw mut out as *mut ::core::ffi::c_char).offset(off as isize)
                            as *mut ::core::ffi::c_void,
                        &raw mut ud.data as *mut u_char as *const ::core::ffi::c_void,
                        ud.size as size_t,
                    );
                    out[off.wrapping_add(ud.size as size_t)] = '\0'
                        as ::core::ffi::c_char;
                    break '_out;
                } else if key > 255 as key_code {
                    snprintf(
                        &raw mut out as *mut ::core::ffi::c_char,
                        ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                        b"Invalid#%llx\0".as_ptr() as *const ::core::ffi::c_char,
                        saved,
                    );
                    break '_out;
                } else {
                    if key > 32 as key_code && key <= 126 as key_code {
                        tmp[0usize] = key as ::core::ffi::c_char;
                        tmp[1usize] = '\0' as ::core::ffi::c_char;
                    } else if key == 127 as key_code {
                        xsnprintf(
                            &raw mut tmp as *mut ::core::ffi::c_char,
                            ::core::mem::size_of::<[::core::ffi::c_char; 8]>(),
                            b"C-?\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                    } else if key >= 128 as key_code {
                        xsnprintf(
                            &raw mut tmp as *mut ::core::ffi::c_char,
                            ::core::mem::size_of::<[::core::ffi::c_char; 8]>(),
                            b"\\%llo\0".as_ptr() as *const ::core::ffi::c_char,
                            key,
                        );
                    }
                    strlcat(
                        &raw mut out as *mut ::core::ffi::c_char,
                        &raw mut tmp as *mut ::core::ffi::c_char,
                        ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                    );
                    break '_out;
                }
            }
            strlcat(
                &raw mut out as *mut ::core::ffi::c_char,
                s,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
    }
    if with_flags != 0 && saved & KEYC_MASK_FLAGS != 0 as ::core::ffi::c_ulonglong {
        strlcat(
            &raw mut out as *mut ::core::ffi::c_char,
            b"[\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
        );
        if saved & KEYC_LITERAL != 0 {
            strlcat(
                &raw mut out as *mut ::core::ffi::c_char,
                b"L\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
        if saved & KEYC_KEYPAD != 0 {
            strlcat(
                &raw mut out as *mut ::core::ffi::c_char,
                b"K\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
        if saved & KEYC_CURSOR != 0 {
            strlcat(
                &raw mut out as *mut ::core::ffi::c_char,
                b"C\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
        if saved & KEYC_IMPLIED_META != 0 {
            strlcat(
                &raw mut out as *mut ::core::ffi::c_char,
                b"I\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
        if saved & KEYC_BUILD_MODIFIERS != 0 {
            strlcat(
                &raw mut out as *mut ::core::ffi::c_char,
                b"B\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
        if saved & KEYC_SENT != 0 {
            strlcat(
                &raw mut out as *mut ::core::ffi::c_char,
                b"S\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
        strlcat(
            &raw mut out as *mut ::core::ffi::c_char,
            b"]\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
        );
    }
    return &raw mut out as *mut ::core::ffi::c_char;
}
