//! Existing C2Rust C-runtime-family declarations, shared for the fixed Linux
//! x86_64 baseline. Layouts and signatures are retained from the generated
//! modules. Functions are provided by the system libc or the translated
//! compatibility modules as identified below.

use ::c2rust_bitfields;

unsafe extern "C" {
    pub type _IO_wide_data;
    pub type _IO_codecvt;
    pub type _IO_marker;
    pub type dirent;
    pub type re_dfa_t;
    pub type sockaddr_x25;
    pub type sockaddr_ns;
    pub type sockaddr_iso;
    pub type sockaddr_ipx;
    pub type sockaddr_inarp;
    pub type sockaddr_eon;
    pub type sockaddr_dl;
    pub type sockaddr_ax25;
    pub type sockaddr_at;
}

pub type __builtin_va_list = [__va_list_tag; 1];
pub type __gnuc_va_list = __builtin_va_list;
pub type va_list = __builtin_va_list;
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_short = ::core::ffi::c_ushort;
pub type __u_int = ::core::ffi::c_uint;
pub type __uint32_t = u32;
pub type __uint64_t = u64;
pub type __dev_t = ::core::ffi::c_ulong;
pub type __uid_t = ::core::ffi::c_uint;
pub type __gid_t = ::core::ffi::c_uint;
pub type __ino_t = ::core::ffi::c_ulong;
pub type __mode_t = ::core::ffi::c_uint;
pub type __nlink_t = ::core::ffi::c_ulong;
pub type __off_t = ::core::ffi::c_long;
pub type __off64_t = ::core::ffi::c_long;
pub type __pid_t = ::core::ffi::c_int;
pub type __clock_t = ::core::ffi::c_long;
pub type __time_t = ::core::ffi::c_long;
pub type __suseconds_t = ::core::ffi::c_long;
pub type __clockid_t = ::core::ffi::c_int;
pub type __blksize_t = ::core::ffi::c_long;
pub type __blkcnt_t = ::core::ffi::c_long;
pub type __syscall_slong_t = ::core::ffi::c_long;
pub type __socklen_t = ::core::ffi::c_uint;
pub type __caddr_t = *mut ::core::ffi::c_char;
pub type __id_t = ::core::ffi::c_uint;
pub type __size_t = usize;
pub type __ssize_t = ::core::ffi::c_long;
pub type __useconds_t = ::core::ffi::c_uint;
pub type u_char = __u_char;
pub type u_short = __u_short;
pub type u_int = __u_int;
pub type uid_t = __uid_t;
pub type gid_t = __gid_t;
pub type mode_t = __mode_t;
pub type pid_t = __pid_t;
pub type time_t = __time_t;
pub type clockid_t = __clockid_t;
pub type socklen_t = __socklen_t;
pub type caddr_t = __caddr_t;
pub type id_t = __id_t;
pub type off_t = __off_t;
pub type ssize_t = isize;
pub type size_t = usize;
pub type intptr_t = ::core::ffi::c_long;
pub type uintptr_t = usize;
pub type uintmax_t = ::core::ffi::c_ulong;
pub type uint8_t = u8;
pub type bitstr_t = ::core::ffi::c_uchar;
pub type uint16_t = u16;
pub type uint32_t = u32;
pub type uint64_t = u64;
pub type int64_t = i64;
pub type wchar_t = ::core::ffi::c_int;
pub type nfds_t = ::core::ffi::c_ulong;
pub type nl_item = ::core::ffi::c_int;
pub type cc_t = ::core::ffi::c_uchar;
pub type speed_t = ::core::ffi::c_uint;
pub type tcflag_t = ::core::ffi::c_uint;
pub type in_port_t = uint16_t;
pub type in_addr_t = uint32_t;
pub type sa_family_t = ::core::ffi::c_ushort;
pub type __compar_fn_t = Option<
    unsafe extern "C" fn(
        *const ::core::ffi::c_void,
        *const ::core::ffi::c_void,
    ) -> ::core::ffi::c_int,
>;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct __socket_type(pub ::core::ffi::c_uint);

impl __socket_type {
    pub const SOCK_STREAM: Self = Self(1);
    pub const SOCK_DGRAM: Self = Self(2);
    pub const SOCK_RAW: Self = Self(3);
    pub const SOCK_RDM: Self = Self(4);
    pub const SOCK_SEQPACKET: Self = Self(5);
    pub const SOCK_DCCP: Self = Self(6);
    pub const SOCK_PACKET: Self = Self(10);
    pub const SOCK_CLOEXEC: Self = Self(524288);
    pub const SOCK_NONBLOCK: Self = Self(2048);
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct CTypeMask(pub ::core::ffi::c_uint);

impl CTypeMask {
    pub const _ISupper: Self = Self(256);
    pub const _ISlower: Self = Self(512);
    pub const _ISalpha: Self = Self(1024);
    pub const _ISdigit: Self = Self(2048);
    pub const _ISxdigit: Self = Self(4096);
    pub const _ISspace: Self = Self(8192);
    pub const _ISprint: Self = Self(16384);
    pub const _ISgraph: Self = Self(32768);
    pub const _ISblank: Self = Self(1);
    pub const _IScntrl: Self = Self(2);
    pub const _ISpunct: Self = Self(4);
    pub const _ISalnum: Self = Self(8);
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct SocketControlMessage(pub ::core::ffi::c_uint);

impl SocketControlMessage {
    pub const SCM_RIGHTS: Self = Self(1);
    pub const SCM_CREDENTIALS: Self = Self(2);
    pub const SCM_SECURITY: Self = Self(3);
    pub const SCM_PIDFD: Self = Self(4);
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct SocketShutdown(pub ::core::ffi::c_uint);

impl SocketShutdown {
    pub const SHUT_RD: Self = Self(0);
    pub const SHUT_WR: Self = Self(1);
    pub const SHUT_RDWR: Self = Self(2);
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct LanginfoItem(pub ::core::ffi::c_uint);

impl LanginfoItem {
    pub const ABDAY_1: Self = Self(131072);
    pub const ABDAY_2: Self = Self(131073);
    pub const ABDAY_3: Self = Self(131074);
    pub const ABDAY_4: Self = Self(131075);
    pub const ABDAY_5: Self = Self(131076);
    pub const ABDAY_6: Self = Self(131077);
    pub const ABDAY_7: Self = Self(131078);
    pub const DAY_1: Self = Self(131079);
    pub const DAY_2: Self = Self(131080);
    pub const DAY_3: Self = Self(131081);
    pub const DAY_4: Self = Self(131082);
    pub const DAY_5: Self = Self(131083);
    pub const DAY_6: Self = Self(131084);
    pub const DAY_7: Self = Self(131085);
    pub const ABMON_1: Self = Self(131086);
    pub const ABMON_2: Self = Self(131087);
    pub const ABMON_3: Self = Self(131088);
    pub const ABMON_4: Self = Self(131089);
    pub const ABMON_5: Self = Self(131090);
    pub const ABMON_6: Self = Self(131091);
    pub const ABMON_7: Self = Self(131092);
    pub const ABMON_8: Self = Self(131093);
    pub const ABMON_9: Self = Self(131094);
    pub const ABMON_10: Self = Self(131095);
    pub const ABMON_11: Self = Self(131096);
    pub const ABMON_12: Self = Self(131097);
    pub const MON_1: Self = Self(131098);
    pub const MON_2: Self = Self(131099);
    pub const MON_3: Self = Self(131100);
    pub const MON_4: Self = Self(131101);
    pub const MON_5: Self = Self(131102);
    pub const MON_6: Self = Self(131103);
    pub const MON_7: Self = Self(131104);
    pub const MON_8: Self = Self(131105);
    pub const MON_9: Self = Self(131106);
    pub const MON_10: Self = Self(131107);
    pub const MON_11: Self = Self(131108);
    pub const MON_12: Self = Self(131109);
    pub const AM_STR: Self = Self(131110);
    pub const PM_STR: Self = Self(131111);
    pub const D_T_FMT: Self = Self(131112);
    pub const D_FMT: Self = Self(131113);
    pub const T_FMT: Self = Self(131114);
    pub const T_FMT_AMPM: Self = Self(131115);
    pub const ERA: Self = Self(131116);
    pub const __ERA_YEAR: Self = Self(131117);
    pub const ERA_D_FMT: Self = Self(131118);
    pub const ALT_DIGITS: Self = Self(131119);
    pub const ERA_D_T_FMT: Self = Self(131120);
    pub const ERA_T_FMT: Self = Self(131121);
    pub const _NL_TIME_ERA_NUM_ENTRIES: Self = Self(131122);
    pub const _NL_TIME_ERA_ENTRIES: Self = Self(131123);
    pub const _NL_WABDAY_1: Self = Self(131124);
    pub const _NL_WABDAY_2: Self = Self(131125);
    pub const _NL_WABDAY_3: Self = Self(131126);
    pub const _NL_WABDAY_4: Self = Self(131127);
    pub const _NL_WABDAY_5: Self = Self(131128);
    pub const _NL_WABDAY_6: Self = Self(131129);
    pub const _NL_WABDAY_7: Self = Self(131130);
    pub const _NL_WDAY_1: Self = Self(131131);
    pub const _NL_WDAY_2: Self = Self(131132);
    pub const _NL_WDAY_3: Self = Self(131133);
    pub const _NL_WDAY_4: Self = Self(131134);
    pub const _NL_WDAY_5: Self = Self(131135);
    pub const _NL_WDAY_6: Self = Self(131136);
    pub const _NL_WDAY_7: Self = Self(131137);
    pub const _NL_WABMON_1: Self = Self(131138);
    pub const _NL_WABMON_2: Self = Self(131139);
    pub const _NL_WABMON_3: Self = Self(131140);
    pub const _NL_WABMON_4: Self = Self(131141);
    pub const _NL_WABMON_5: Self = Self(131142);
    pub const _NL_WABMON_6: Self = Self(131143);
    pub const _NL_WABMON_7: Self = Self(131144);
    pub const _NL_WABMON_8: Self = Self(131145);
    pub const _NL_WABMON_9: Self = Self(131146);
    pub const _NL_WABMON_10: Self = Self(131147);
    pub const _NL_WABMON_11: Self = Self(131148);
    pub const _NL_WABMON_12: Self = Self(131149);
    pub const _NL_WMON_1: Self = Self(131150);
    pub const _NL_WMON_2: Self = Self(131151);
    pub const _NL_WMON_3: Self = Self(131152);
    pub const _NL_WMON_4: Self = Self(131153);
    pub const _NL_WMON_5: Self = Self(131154);
    pub const _NL_WMON_6: Self = Self(131155);
    pub const _NL_WMON_7: Self = Self(131156);
    pub const _NL_WMON_8: Self = Self(131157);
    pub const _NL_WMON_9: Self = Self(131158);
    pub const _NL_WMON_10: Self = Self(131159);
    pub const _NL_WMON_11: Self = Self(131160);
    pub const _NL_WMON_12: Self = Self(131161);
    pub const _NL_WAM_STR: Self = Self(131162);
    pub const _NL_WPM_STR: Self = Self(131163);
    pub const _NL_WD_T_FMT: Self = Self(131164);
    pub const _NL_WD_FMT: Self = Self(131165);
    pub const _NL_WT_FMT: Self = Self(131166);
    pub const _NL_WT_FMT_AMPM: Self = Self(131167);
    pub const _NL_WERA_YEAR: Self = Self(131168);
    pub const _NL_WERA_D_FMT: Self = Self(131169);
    pub const _NL_WALT_DIGITS: Self = Self(131170);
    pub const _NL_WERA_D_T_FMT: Self = Self(131171);
    pub const _NL_WERA_T_FMT: Self = Self(131172);
    pub const _NL_TIME_WEEK_NDAYS: Self = Self(131173);
    pub const _NL_TIME_WEEK_1STDAY: Self = Self(131174);
    pub const _NL_TIME_WEEK_1STWEEK: Self = Self(131175);
    pub const _NL_TIME_FIRST_WEEKDAY: Self = Self(131176);
    pub const _NL_TIME_FIRST_WORKDAY: Self = Self(131177);
    pub const _NL_TIME_CAL_DIRECTION: Self = Self(131178);
    pub const _NL_TIME_TIMEZONE: Self = Self(131179);
    pub const _DATE_FMT: Self = Self(131180);
    pub const _NL_W_DATE_FMT: Self = Self(131181);
    pub const _NL_TIME_CODESET: Self = Self(131182);
    pub const __ALTMON_1: Self = Self(131183);
    pub const __ALTMON_2: Self = Self(131184);
    pub const __ALTMON_3: Self = Self(131185);
    pub const __ALTMON_4: Self = Self(131186);
    pub const __ALTMON_5: Self = Self(131187);
    pub const __ALTMON_6: Self = Self(131188);
    pub const __ALTMON_7: Self = Self(131189);
    pub const __ALTMON_8: Self = Self(131190);
    pub const __ALTMON_9: Self = Self(131191);
    pub const __ALTMON_10: Self = Self(131192);
    pub const __ALTMON_11: Self = Self(131193);
    pub const __ALTMON_12: Self = Self(131194);
    pub const _NL_WALTMON_1: Self = Self(131195);
    pub const _NL_WALTMON_2: Self = Self(131196);
    pub const _NL_WALTMON_3: Self = Self(131197);
    pub const _NL_WALTMON_4: Self = Self(131198);
    pub const _NL_WALTMON_5: Self = Self(131199);
    pub const _NL_WALTMON_6: Self = Self(131200);
    pub const _NL_WALTMON_7: Self = Self(131201);
    pub const _NL_WALTMON_8: Self = Self(131202);
    pub const _NL_WALTMON_9: Self = Self(131203);
    pub const _NL_WALTMON_10: Self = Self(131204);
    pub const _NL_WALTMON_11: Self = Self(131205);
    pub const _NL_WALTMON_12: Self = Self(131206);
    pub const _NL_ABALTMON_1: Self = Self(131207);
    pub const _NL_ABALTMON_2: Self = Self(131208);
    pub const _NL_ABALTMON_3: Self = Self(131209);
    pub const _NL_ABALTMON_4: Self = Self(131210);
    pub const _NL_ABALTMON_5: Self = Self(131211);
    pub const _NL_ABALTMON_6: Self = Self(131212);
    pub const _NL_ABALTMON_7: Self = Self(131213);
    pub const _NL_ABALTMON_8: Self = Self(131214);
    pub const _NL_ABALTMON_9: Self = Self(131215);
    pub const _NL_ABALTMON_10: Self = Self(131216);
    pub const _NL_ABALTMON_11: Self = Self(131217);
    pub const _NL_ABALTMON_12: Self = Self(131218);
    pub const _NL_WABALTMON_1: Self = Self(131219);
    pub const _NL_WABALTMON_2: Self = Self(131220);
    pub const _NL_WABALTMON_3: Self = Self(131221);
    pub const _NL_WABALTMON_4: Self = Self(131222);
    pub const _NL_WABALTMON_5: Self = Self(131223);
    pub const _NL_WABALTMON_6: Self = Self(131224);
    pub const _NL_WABALTMON_7: Self = Self(131225);
    pub const _NL_WABALTMON_8: Self = Self(131226);
    pub const _NL_WABALTMON_9: Self = Self(131227);
    pub const _NL_WABALTMON_10: Self = Self(131228);
    pub const _NL_WABALTMON_11: Self = Self(131229);
    pub const _NL_WABALTMON_12: Self = Self(131230);
    pub const _NL_NUM_LC_TIME: Self = Self(131231);

    pub const _NL_COLLATE_NRULES: Self = Self(196608);
    pub const _NL_COLLATE_RULESETS: Self = Self(196609);
    pub const _NL_COLLATE_TABLEMB: Self = Self(196610);
    pub const _NL_COLLATE_WEIGHTMB: Self = Self(196611);
    pub const _NL_COLLATE_EXTRAMB: Self = Self(196612);
    pub const _NL_COLLATE_INDIRECTMB: Self = Self(196613);
    pub const _NL_COLLATE_GAP1: Self = Self(196614);
    pub const _NL_COLLATE_GAP2: Self = Self(196615);
    pub const _NL_COLLATE_GAP3: Self = Self(196616);
    pub const _NL_COLLATE_TABLEWC: Self = Self(196617);
    pub const _NL_COLLATE_WEIGHTWC: Self = Self(196618);
    pub const _NL_COLLATE_EXTRAWC: Self = Self(196619);
    pub const _NL_COLLATE_INDIRECTWC: Self = Self(196620);
    pub const _NL_COLLATE_SYMB_HASH_SIZEMB: Self = Self(196621);
    pub const _NL_COLLATE_SYMB_TABLEMB: Self = Self(196622);
    pub const _NL_COLLATE_SYMB_EXTRAMB: Self = Self(196623);
    pub const _NL_COLLATE_COLLSEQMB: Self = Self(196624);
    pub const _NL_COLLATE_COLLSEQWC: Self = Self(196625);
    pub const _NL_COLLATE_CODESET: Self = Self(196626);
    pub const _NL_NUM_LC_COLLATE: Self = Self(196627);

    pub const _NL_CTYPE_CLASS: Self = Self(0);
    pub const _NL_CTYPE_TOUPPER: Self = Self(1);
    pub const _NL_CTYPE_GAP1: Self = Self(2);
    pub const _NL_CTYPE_TOLOWER: Self = Self(3);
    pub const _NL_CTYPE_GAP2: Self = Self(4);
    pub const _NL_CTYPE_CLASS32: Self = Self(5);
    pub const _NL_CTYPE_GAP3: Self = Self(6);
    pub const _NL_CTYPE_GAP4: Self = Self(7);
    pub const _NL_CTYPE_GAP5: Self = Self(8);
    pub const _NL_CTYPE_GAP6: Self = Self(9);
    pub const _NL_CTYPE_CLASS_NAMES: Self = Self(10);
    pub const _NL_CTYPE_MAP_NAMES: Self = Self(11);
    pub const _NL_CTYPE_WIDTH: Self = Self(12);
    pub const _NL_CTYPE_MB_CUR_MAX: Self = Self(13);
    pub const _NL_CTYPE_CODESET_NAME: Self = Self(14);
    pub const CODESET: Self = Self(14);
    pub const _NL_CTYPE_TOUPPER32: Self = Self(15);
    pub const _NL_CTYPE_TOLOWER32: Self = Self(16);
    pub const _NL_CTYPE_CLASS_OFFSET: Self = Self(17);
    pub const _NL_CTYPE_MAP_OFFSET: Self = Self(18);
    pub const _NL_CTYPE_INDIGITS_MB_LEN: Self = Self(19);
    pub const _NL_CTYPE_INDIGITS0_MB: Self = Self(20);
    pub const _NL_CTYPE_INDIGITS1_MB: Self = Self(21);
    pub const _NL_CTYPE_INDIGITS2_MB: Self = Self(22);
    pub const _NL_CTYPE_INDIGITS3_MB: Self = Self(23);
    pub const _NL_CTYPE_INDIGITS4_MB: Self = Self(24);
    pub const _NL_CTYPE_INDIGITS5_MB: Self = Self(25);
    pub const _NL_CTYPE_INDIGITS6_MB: Self = Self(26);
    pub const _NL_CTYPE_INDIGITS7_MB: Self = Self(27);
    pub const _NL_CTYPE_INDIGITS8_MB: Self = Self(28);
    pub const _NL_CTYPE_INDIGITS9_MB: Self = Self(29);
    pub const _NL_CTYPE_INDIGITS_WC_LEN: Self = Self(30);
    pub const _NL_CTYPE_INDIGITS0_WC: Self = Self(31);
    pub const _NL_CTYPE_INDIGITS1_WC: Self = Self(32);
    pub const _NL_CTYPE_INDIGITS2_WC: Self = Self(33);
    pub const _NL_CTYPE_INDIGITS3_WC: Self = Self(34);
    pub const _NL_CTYPE_INDIGITS4_WC: Self = Self(35);
    pub const _NL_CTYPE_INDIGITS5_WC: Self = Self(36);
    pub const _NL_CTYPE_INDIGITS6_WC: Self = Self(37);
    pub const _NL_CTYPE_INDIGITS7_WC: Self = Self(38);
    pub const _NL_CTYPE_INDIGITS8_WC: Self = Self(39);
    pub const _NL_CTYPE_INDIGITS9_WC: Self = Self(40);
    pub const _NL_CTYPE_OUTDIGIT0_MB: Self = Self(41);
    pub const _NL_CTYPE_OUTDIGIT1_MB: Self = Self(42);
    pub const _NL_CTYPE_OUTDIGIT2_MB: Self = Self(43);
    pub const _NL_CTYPE_OUTDIGIT3_MB: Self = Self(44);
    pub const _NL_CTYPE_OUTDIGIT4_MB: Self = Self(45);
    pub const _NL_CTYPE_OUTDIGIT5_MB: Self = Self(46);
    pub const _NL_CTYPE_OUTDIGIT6_MB: Self = Self(47);
    pub const _NL_CTYPE_OUTDIGIT7_MB: Self = Self(48);
    pub const _NL_CTYPE_OUTDIGIT8_MB: Self = Self(49);
    pub const _NL_CTYPE_OUTDIGIT9_MB: Self = Self(50);
    pub const _NL_CTYPE_OUTDIGIT0_WC: Self = Self(51);
    pub const _NL_CTYPE_OUTDIGIT1_WC: Self = Self(52);
    pub const _NL_CTYPE_OUTDIGIT2_WC: Self = Self(53);
    pub const _NL_CTYPE_OUTDIGIT3_WC: Self = Self(54);
    pub const _NL_CTYPE_OUTDIGIT4_WC: Self = Self(55);
    pub const _NL_CTYPE_OUTDIGIT5_WC: Self = Self(56);
    pub const _NL_CTYPE_OUTDIGIT6_WC: Self = Self(57);
    pub const _NL_CTYPE_OUTDIGIT7_WC: Self = Self(58);
    pub const _NL_CTYPE_OUTDIGIT8_WC: Self = Self(59);
    pub const _NL_CTYPE_OUTDIGIT9_WC: Self = Self(60);
    pub const _NL_CTYPE_TRANSLIT_TAB_SIZE: Self = Self(61);
    pub const _NL_CTYPE_TRANSLIT_FROM_IDX: Self = Self(62);
    pub const _NL_CTYPE_TRANSLIT_FROM_TBL: Self = Self(63);
    pub const _NL_CTYPE_TRANSLIT_TO_IDX: Self = Self(64);
    pub const _NL_CTYPE_TRANSLIT_TO_TBL: Self = Self(65);
    pub const _NL_CTYPE_TRANSLIT_DEFAULT_MISSING_LEN: Self = Self(66);
    pub const _NL_CTYPE_TRANSLIT_DEFAULT_MISSING: Self = Self(67);
    pub const _NL_CTYPE_TRANSLIT_IGNORE_LEN: Self = Self(68);
    pub const _NL_CTYPE_TRANSLIT_IGNORE: Self = Self(69);
    pub const _NL_CTYPE_MAP_TO_NONASCII: Self = Self(70);
    pub const _NL_CTYPE_NONASCII_CASE: Self = Self(71);
    pub const _NL_CTYPE_EXTRA_MAP_1: Self = Self(72);
    pub const _NL_CTYPE_EXTRA_MAP_2: Self = Self(73);
    pub const _NL_CTYPE_EXTRA_MAP_3: Self = Self(74);
    pub const _NL_CTYPE_EXTRA_MAP_4: Self = Self(75);
    pub const _NL_CTYPE_EXTRA_MAP_5: Self = Self(76);
    pub const _NL_CTYPE_EXTRA_MAP_6: Self = Self(77);
    pub const _NL_CTYPE_EXTRA_MAP_7: Self = Self(78);
    pub const _NL_CTYPE_EXTRA_MAP_8: Self = Self(79);
    pub const _NL_CTYPE_EXTRA_MAP_9: Self = Self(80);
    pub const _NL_CTYPE_EXTRA_MAP_10: Self = Self(81);
    pub const _NL_CTYPE_EXTRA_MAP_11: Self = Self(82);
    pub const _NL_CTYPE_EXTRA_MAP_12: Self = Self(83);
    pub const _NL_CTYPE_EXTRA_MAP_13: Self = Self(84);
    pub const _NL_CTYPE_EXTRA_MAP_14: Self = Self(85);
    pub const _NL_NUM_LC_CTYPE: Self = Self(86);

    pub const __INT_CURR_SYMBOL: Self = Self(262144);
    pub const __CURRENCY_SYMBOL: Self = Self(262145);
    pub const __MON_DECIMAL_POINT: Self = Self(262146);
    pub const __MON_THOUSANDS_SEP: Self = Self(262147);
    pub const __MON_GROUPING: Self = Self(262148);
    pub const __POSITIVE_SIGN: Self = Self(262149);
    pub const __NEGATIVE_SIGN: Self = Self(262150);
    pub const __INT_FRAC_DIGITS: Self = Self(262151);
    pub const __FRAC_DIGITS: Self = Self(262152);
    pub const __P_CS_PRECEDES: Self = Self(262153);
    pub const __P_SEP_BY_SPACE: Self = Self(262154);
    pub const __N_CS_PRECEDES: Self = Self(262155);
    pub const __N_SEP_BY_SPACE: Self = Self(262156);
    pub const __P_SIGN_POSN: Self = Self(262157);
    pub const __N_SIGN_POSN: Self = Self(262158);
    pub const _NL_MONETARY_CRNCYSTR: Self = Self(262159);
    pub const __INT_P_CS_PRECEDES: Self = Self(262160);
    pub const __INT_P_SEP_BY_SPACE: Self = Self(262161);
    pub const __INT_N_CS_PRECEDES: Self = Self(262162);
    pub const __INT_N_SEP_BY_SPACE: Self = Self(262163);
    pub const __INT_P_SIGN_POSN: Self = Self(262164);
    pub const __INT_N_SIGN_POSN: Self = Self(262165);
    pub const _NL_MONETARY_DUO_INT_CURR_SYMBOL: Self = Self(262166);
    pub const _NL_MONETARY_DUO_CURRENCY_SYMBOL: Self = Self(262167);
    pub const _NL_MONETARY_DUO_INT_FRAC_DIGITS: Self = Self(262168);
    pub const _NL_MONETARY_DUO_FRAC_DIGITS: Self = Self(262169);
    pub const _NL_MONETARY_DUO_P_CS_PRECEDES: Self = Self(262170);
    pub const _NL_MONETARY_DUO_P_SEP_BY_SPACE: Self = Self(262171);
    pub const _NL_MONETARY_DUO_N_CS_PRECEDES: Self = Self(262172);
    pub const _NL_MONETARY_DUO_N_SEP_BY_SPACE: Self = Self(262173);
    pub const _NL_MONETARY_DUO_INT_P_CS_PRECEDES: Self = Self(262174);
    pub const _NL_MONETARY_DUO_INT_P_SEP_BY_SPACE: Self = Self(262175);
    pub const _NL_MONETARY_DUO_INT_N_CS_PRECEDES: Self = Self(262176);
    pub const _NL_MONETARY_DUO_INT_N_SEP_BY_SPACE: Self = Self(262177);
    pub const _NL_MONETARY_DUO_P_SIGN_POSN: Self = Self(262178);
    pub const _NL_MONETARY_DUO_N_SIGN_POSN: Self = Self(262179);
    pub const _NL_MONETARY_DUO_INT_P_SIGN_POSN: Self = Self(262180);
    pub const _NL_MONETARY_DUO_INT_N_SIGN_POSN: Self = Self(262181);
    pub const _NL_MONETARY_UNO_VALID_FROM: Self = Self(262182);
    pub const _NL_MONETARY_UNO_VALID_TO: Self = Self(262183);
    pub const _NL_MONETARY_DUO_VALID_FROM: Self = Self(262184);
    pub const _NL_MONETARY_DUO_VALID_TO: Self = Self(262185);
    pub const _NL_MONETARY_CONVERSION_RATE: Self = Self(262186);
    pub const _NL_MONETARY_DECIMAL_POINT_WC: Self = Self(262187);
    pub const _NL_MONETARY_THOUSANDS_SEP_WC: Self = Self(262188);
    pub const _NL_MONETARY_CODESET: Self = Self(262189);
    pub const _NL_NUM_LC_MONETARY: Self = Self(262190);

    pub const __DECIMAL_POINT: Self = Self(65536);
    pub const RADIXCHAR: Self = Self(65536);
    pub const __THOUSANDS_SEP: Self = Self(65537);
    pub const THOUSEP: Self = Self(65537);
    pub const __GROUPING: Self = Self(65538);
    pub const _NL_NUMERIC_DECIMAL_POINT_WC: Self = Self(65539);
    pub const _NL_NUMERIC_THOUSANDS_SEP_WC: Self = Self(65540);
    pub const _NL_NUMERIC_CODESET: Self = Self(65541);
    pub const _NL_NUM_LC_NUMERIC: Self = Self(65542);

    pub const __YESEXPR: Self = Self(327680);
    pub const __NOEXPR: Self = Self(327681);
    pub const __YESSTR: Self = Self(327682);
    pub const __NOSTR: Self = Self(327683);
    pub const _NL_MESSAGES_CODESET: Self = Self(327684);
    pub const _NL_NUM_LC_MESSAGES: Self = Self(327685);
    pub const _NL_PAPER_HEIGHT: Self = Self(458752);
    pub const _NL_PAPER_WIDTH: Self = Self(458753);
    pub const _NL_PAPER_CODESET: Self = Self(458754);
    pub const _NL_NUM_LC_PAPER: Self = Self(458755);
    pub const _NL_NAME_NAME_FMT: Self = Self(524288);
    pub const _NL_NAME_NAME_GEN: Self = Self(524289);
    pub const _NL_NAME_NAME_MR: Self = Self(524290);
    pub const _NL_NAME_NAME_MRS: Self = Self(524291);
    pub const _NL_NAME_NAME_MISS: Self = Self(524292);
    pub const _NL_NAME_NAME_MS: Self = Self(524293);
    pub const _NL_NAME_CODESET: Self = Self(524294);
    pub const _NL_NUM_LC_NAME: Self = Self(524295);
    pub const _NL_ADDRESS_POSTAL_FMT: Self = Self(589824);
    pub const _NL_ADDRESS_COUNTRY_NAME: Self = Self(589825);
    pub const _NL_ADDRESS_COUNTRY_POST: Self = Self(589826);
    pub const _NL_ADDRESS_COUNTRY_AB2: Self = Self(589827);
    pub const _NL_ADDRESS_COUNTRY_AB3: Self = Self(589828);
    pub const _NL_ADDRESS_COUNTRY_CAR: Self = Self(589829);
    pub const _NL_ADDRESS_COUNTRY_NUM: Self = Self(589830);
    pub const _NL_ADDRESS_COUNTRY_ISBN: Self = Self(589831);
    pub const _NL_ADDRESS_LANG_NAME: Self = Self(589832);
    pub const _NL_ADDRESS_LANG_AB: Self = Self(589833);
    pub const _NL_ADDRESS_LANG_TERM: Self = Self(589834);
    pub const _NL_ADDRESS_LANG_LIB: Self = Self(589835);
    pub const _NL_ADDRESS_CODESET: Self = Self(589836);
    pub const _NL_NUM_LC_ADDRESS: Self = Self(589837);
    pub const _NL_TELEPHONE_TEL_INT_FMT: Self = Self(655360);
    pub const _NL_TELEPHONE_TEL_DOM_FMT: Self = Self(655361);
    pub const _NL_TELEPHONE_INT_SELECT: Self = Self(655362);
    pub const _NL_TELEPHONE_INT_PREFIX: Self = Self(655363);
    pub const _NL_TELEPHONE_CODESET: Self = Self(655364);
    pub const _NL_NUM_LC_TELEPHONE: Self = Self(655365);
    pub const _NL_MEASUREMENT_MEASUREMENT: Self = Self(720896);
    pub const _NL_MEASUREMENT_CODESET: Self = Self(720897);
    pub const _NL_NUM_LC_MEASUREMENT: Self = Self(720898);
    pub const _NL_IDENTIFICATION_TITLE: Self = Self(786432);
    pub const _NL_IDENTIFICATION_SOURCE: Self = Self(786433);
    pub const _NL_IDENTIFICATION_ADDRESS: Self = Self(786434);
    pub const _NL_IDENTIFICATION_CONTACT: Self = Self(786435);
    pub const _NL_IDENTIFICATION_EMAIL: Self = Self(786436);
    pub const _NL_IDENTIFICATION_TEL: Self = Self(786437);
    pub const _NL_IDENTIFICATION_FAX: Self = Self(786438);
    pub const _NL_IDENTIFICATION_LANGUAGE: Self = Self(786439);
    pub const _NL_IDENTIFICATION_TERRITORY: Self = Self(786440);
    pub const _NL_IDENTIFICATION_AUDIENCE: Self = Self(786441);
    pub const _NL_IDENTIFICATION_APPLICATION: Self = Self(786442);
    pub const _NL_IDENTIFICATION_ABBREVIATION: Self = Self(786443);
    pub const _NL_IDENTIFICATION_REVISION: Self = Self(786444);
    pub const _NL_IDENTIFICATION_DATE: Self = Self(786445);
    pub const _NL_IDENTIFICATION_CATEGORY: Self = Self(786446);
    pub const _NL_IDENTIFICATION_CODESET: Self = Self(786447);
    pub const _NL_NUM_LC_IDENTIFICATION: Self = Self(786448);
    pub const _NL_NUM: Self = Self(786449);
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct __va_list_tag {
    pub gp_offset: ::core::ffi::c_uint,
    pub fp_offset: ::core::ffi::c_uint,
    pub overflow_arg_area: *mut ::core::ffi::c_void,
    pub reg_save_area: *mut ::core::ffi::c_void,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct timeval {
    pub tv_sec: __time_t,
    pub tv_usec: __suseconds_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct timespec {
    pub tv_sec: __time_t,
    pub tv_nsec: __syscall_slong_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct winsize {
    pub ws_row: ::core::ffi::c_ushort,
    pub ws_col: ::core::ffi::c_ushort,
    pub ws_xpixel: ::core::ffi::c_ushort,
    pub ws_ypixel: ::core::ffi::c_ushort,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union termios_output_speed {
    pub __ospeed: speed_t,
    pub c_ospeed: speed_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union termios_input_speed {
    pub __ispeed: speed_t,
    pub c_ispeed: speed_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct termios {
    pub c_iflag: tcflag_t,
    pub c_oflag: tcflag_t,
    pub c_cflag: tcflag_t,
    pub c_lflag: tcflag_t,
    pub c_line: cc_t,
    pub c_cc: [cc_t; 32],
    pub c2rust_unnamed: termios_input_speed,
    pub c2rust_unnamed_0: termios_output_speed,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct stat {
    pub st_dev: __dev_t,
    pub st_ino: __ino_t,
    pub st_nlink: __nlink_t,
    pub st_mode: __mode_t,
    pub st_uid: __uid_t,
    pub st_gid: __gid_t,
    pub __pad0: ::core::ffi::c_int,
    pub st_rdev: __dev_t,
    pub st_size: __off_t,
    pub st_blksize: __blksize_t,
    pub st_blocks: __blkcnt_t,
    pub st_atim: timespec,
    pub st_mtim: timespec,
    pub st_ctim: timespec,
    pub __glibc_reserved: [__syscall_slong_t; 3],
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct passwd {
    pub pw_name: *mut ::core::ffi::c_char,
    pub pw_passwd: *mut ::core::ffi::c_char,
    pub pw_uid: __uid_t,
    pub pw_gid: __gid_t,
    pub pw_gecos: *mut ::core::ffi::c_char,
    pub pw_dir: *mut ::core::ffi::c_char,
    pub pw_shell: *mut ::core::ffi::c_char,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct group {
    pub gr_name: *mut ::core::ffi::c_char,
    pub gr_passwd: *mut ::core::ffi::c_char,
    pub gr_gid: __gid_t,
    pub gr_mem: *mut *mut ::core::ffi::c_char,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct utsname {
    pub sysname: [::core::ffi::c_char; 65],
    pub nodename: [::core::ffi::c_char; 65],
    pub release: [::core::ffi::c_char; 65],
    pub version: [::core::ffi::c_char; 65],
    pub machine: [::core::ffi::c_char; 65],
    pub domainname: [::core::ffi::c_char; 65],
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct iovec {
    pub iov_base: *mut ::core::ffi::c_void,
    pub iov_len: size_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct msghdr {
    pub msg_name: *mut ::core::ffi::c_void,
    pub msg_namelen: socklen_t,
    pub msg_iov: *mut iovec,
    pub msg_iovlen: size_t,
    pub msg_control: *mut ::core::ffi::c_void,
    pub msg_controllen: size_t,
    pub msg_flags: ::core::ffi::c_int,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmsghdr {
    pub cmsg_len: size_t,
    pub cmsg_level: ::core::ffi::c_int,
    pub cmsg_type: ::core::ffi::c_int,
    pub __cmsg_data: [::core::ffi::c_uchar; 0],
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct pollfd {
    pub fd: ::core::ffi::c_int,
    pub events: ::core::ffi::c_short,
    pub revents: ::core::ffi::c_short,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct ucred {
    pub pid: pid_t,
    pub uid: uid_t,
    pub gid: gid_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct tm {
    pub tm_sec: ::core::ffi::c_int,
    pub tm_min: ::core::ffi::c_int,
    pub tm_hour: ::core::ffi::c_int,
    pub tm_mday: ::core::ffi::c_int,
    pub tm_mon: ::core::ffi::c_int,
    pub tm_year: ::core::ffi::c_int,
    pub tm_wday: ::core::ffi::c_int,
    pub tm_yday: ::core::ffi::c_int,
    pub tm_isdst: ::core::ffi::c_int,
    pub tm_gmtoff: ::core::ffi::c_long,
    pub tm_zone: *const ::core::ffi::c_char,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr {
    pub sa_family: sa_family_t,
    pub sa_data: [::core::ffi::c_char; 14],
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr_storage {
    pub ss_family: sa_family_t,
    pub __ss_padding: [::core::ffi::c_char; 118],
    pub __ss_align: ::core::ffi::c_ulong,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr_un {
    pub sun_family: sa_family_t,
    pub sun_path: [::core::ffi::c_char; 108],
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union in6_addr_value {
    pub __u6_addr8: [uint8_t; 16],
    pub __u6_addr16: [uint16_t; 8],
    pub __u6_addr32: [uint32_t; 4],
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct in6_addr {
    pub __in6_u: in6_addr_value,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr_in6 {
    pub sin6_family: sa_family_t,
    pub sin6_port: in_port_t,
    pub sin6_flowinfo: uint32_t,
    pub sin6_addr: in6_addr,
    pub sin6_scope_id: uint32_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct in_addr {
    pub s_addr: in_addr_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct sockaddr_in {
    pub sin_family: sa_family_t,
    pub sin_port: in_port_t,
    pub sin_addr: in_addr,
    pub sin_zero: [::core::ffi::c_uchar; 8],
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union __SOCKADDR_ARG {
    pub __sockaddr__: *mut sockaddr,
    pub __sockaddr_at__: *mut sockaddr_at,
    pub __sockaddr_ax25__: *mut sockaddr_ax25,
    pub __sockaddr_dl__: *mut sockaddr_dl,
    pub __sockaddr_eon__: *mut sockaddr_eon,
    pub __sockaddr_in__: *mut sockaddr_in,
    pub __sockaddr_in6__: *mut sockaddr_in6,
    pub __sockaddr_inarp__: *mut sockaddr_inarp,
    pub __sockaddr_ipx__: *mut sockaddr_ipx,
    pub __sockaddr_iso__: *mut sockaddr_iso,
    pub __sockaddr_ns__: *mut sockaddr_ns,
    pub __sockaddr_un__: *mut sockaddr_un,
    pub __sockaddr_x25__: *mut sockaddr_x25,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union __CONST_SOCKADDR_ARG {
    pub __sockaddr__: *const sockaddr,
    pub __sockaddr_at__: *const sockaddr_at,
    pub __sockaddr_ax25__: *const sockaddr_ax25,
    pub __sockaddr_dl__: *const sockaddr_dl,
    pub __sockaddr_eon__: *const sockaddr_eon,
    pub __sockaddr_in__: *const sockaddr_in,
    pub __sockaddr_in6__: *const sockaddr_in6,
    pub __sockaddr_inarp__: *const sockaddr_inarp,
    pub __sockaddr_ipx__: *const sockaddr_ipx,
    pub __sockaddr_iso__: *const sockaddr_iso,
    pub __sockaddr_ns__: *const sockaddr_ns,
    pub __sockaddr_un__: *const sockaddr_un,
    pub __sockaddr_x25__: *const sockaddr_x25,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union sigval {
    pub sival_int: ::core::ffi::c_int,
    pub sival_ptr: *mut ::core::ffi::c_void,
}
pub type __sigval_t = sigval;

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_kill_fields {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_timer_fields {
    pub si_tid: ::core::ffi::c_int,
    pub si_overrun: ::core::ffi::c_int,
    pub si_sigval: __sigval_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_rt_fields {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
    pub si_sigval: __sigval_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_sigchld_fields {
    pub si_pid: __pid_t,
    pub si_uid: __uid_t,
    pub si_status: ::core::ffi::c_int,
    pub si_utime: __clock_t,
    pub si_stime: __clock_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_addr_bounds {
    pub _lower: *mut ::core::ffi::c_void,
    pub _upper: *mut ::core::ffi::c_void,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union siginfo_fault_bounds {
    pub _addr_bnd: siginfo_addr_bounds,
    pub _pkey: __uint32_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_sigfault_fields {
    pub si_addr: *mut ::core::ffi::c_void,
    pub si_addr_lsb: ::core::ffi::c_short,
    pub _bounds: siginfo_fault_bounds,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_sigpoll_fields {
    pub si_band: ::core::ffi::c_long,
    pub si_fd: ::core::ffi::c_int,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_sigsys_fields {
    pub _call_addr: *mut ::core::ffi::c_void,
    pub _syscall: ::core::ffi::c_int,
    pub _arch: ::core::ffi::c_uint,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub union siginfo_fields {
    pub _pad: [::core::ffi::c_int; 28],
    pub _kill: siginfo_kill_fields,
    pub _timer: siginfo_timer_fields,
    pub _rt: siginfo_rt_fields,
    pub _sigchld: siginfo_sigchld_fields,
    pub _sigfault: siginfo_sigfault_fields,
    pub _sigpoll: siginfo_sigpoll_fields,
    pub _sigsys: siginfo_sigsys_fields,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct siginfo_t {
    pub si_signo: ::core::ffi::c_int,
    pub si_errno: ::core::ffi::c_int,
    pub si_code: ::core::ffi::c_int,
    pub __pad0: ::core::ffi::c_int,
    pub _sifields: siginfo_fields,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct __sigset_t {
    pub __val: [::core::ffi::c_ulong; 16],
}
pub type sigset_t = __sigset_t;
pub type __sighandler_t = Option<unsafe extern "C" fn(::core::ffi::c_int) -> ()>;

#[derive(Copy, Clone)]
#[repr(C)]
pub union sigaction_handler {
    pub sa_handler: __sighandler_t,
    pub sa_sigaction: Option<
        unsafe extern "C" fn(::core::ffi::c_int, *mut siginfo_t, *mut ::core::ffi::c_void) -> (),
    >,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct sigaction {
    pub __sigaction_handler: sigaction_handler,
    pub sa_mask: __sigset_t,
    pub sa_flags: ::core::ffi::c_int,
    pub sa_restorer: Option<unsafe extern "C" fn() -> ()>,
}

#[derive(Copy, Clone, ::c2rust_bitfields::BitfieldStruct)]
#[repr(C)]
pub struct _IO_FILE {
    pub _flags: ::core::ffi::c_int,
    pub _IO_read_ptr: *mut ::core::ffi::c_char,
    pub _IO_read_end: *mut ::core::ffi::c_char,
    pub _IO_read_base: *mut ::core::ffi::c_char,
    pub _IO_write_base: *mut ::core::ffi::c_char,
    pub _IO_write_ptr: *mut ::core::ffi::c_char,
    pub _IO_write_end: *mut ::core::ffi::c_char,
    pub _IO_buf_base: *mut ::core::ffi::c_char,
    pub _IO_buf_end: *mut ::core::ffi::c_char,
    pub _IO_save_base: *mut ::core::ffi::c_char,
    pub _IO_backup_base: *mut ::core::ffi::c_char,
    pub _IO_save_end: *mut ::core::ffi::c_char,
    pub _markers: *mut _IO_marker,
    pub _chain: *mut _IO_FILE,
    pub _fileno: ::core::ffi::c_int,
    #[bitfield(name = "_flags2", ty = "::core::ffi::c_int", bits = "0..=23")]
    pub _flags2: [u8; 3],
    pub _short_backupbuf: [::core::ffi::c_char; 1],
    pub _old_offset: __off_t,
    pub _cur_column: ::core::ffi::c_ushort,
    pub _vtable_offset: ::core::ffi::c_schar,
    pub _shortbuf: [::core::ffi::c_char; 1],
    pub _lock: *mut ::core::ffi::c_void,
    pub _offset: __off64_t,
    pub _codecvt: *mut _IO_codecvt,
    pub _wide_data: *mut _IO_wide_data,
    pub _freeres_list: *mut _IO_FILE,
    pub _freeres_buf: *mut ::core::ffi::c_void,
    pub _prevchain: *mut *mut _IO_FILE,
    pub _mode: ::core::ffi::c_int,
    pub _unused3: ::core::ffi::c_int,
    pub _total_written: __uint64_t,
    pub _unused2: [::core::ffi::c_char; 8],
}
pub type _IO_lock_t = ();
pub type FILE = _IO_FILE;

pub type __re_long_size_t = ::core::ffi::c_ulong;
pub type reg_syntax_t = ::core::ffi::c_ulong;
pub type regoff_t = ::core::ffi::c_int;

#[derive(Copy, Clone, ::c2rust_bitfields::BitfieldStruct)]
#[repr(C)]
pub struct re_pattern_buffer {
    pub buffer: *mut re_dfa_t,
    pub allocated: __re_long_size_t,
    pub used: __re_long_size_t,
    pub syntax: reg_syntax_t,
    pub fastmap: *mut ::core::ffi::c_char,
    pub translate: *mut ::core::ffi::c_uchar,
    pub re_nsub: size_t,
    #[bitfield(name = "can_be_null", ty = "::core::ffi::c_uint", bits = "0..=0")]
    #[bitfield(name = "regs_allocated", ty = "::core::ffi::c_uint", bits = "1..=2")]
    #[bitfield(name = "fastmap_accurate", ty = "::core::ffi::c_uint", bits = "3..=3")]
    #[bitfield(name = "no_sub", ty = "::core::ffi::c_uint", bits = "4..=4")]
    #[bitfield(name = "not_bol", ty = "::core::ffi::c_uint", bits = "5..=5")]
    #[bitfield(name = "not_eol", ty = "::core::ffi::c_uint", bits = "6..=6")]
    #[bitfield(name = "newline_anchor", ty = "::core::ffi::c_uint", bits = "7..=7")]
    pub can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [u8; 1],
    #[bitfield(padding)]
    pub c2rust_padding: [u8; 7],
}
pub type regex_t = re_pattern_buffer;

#[derive(Copy, Clone)]
#[repr(C)]
pub struct regmatch_t {
    pub rm_so: regoff_t,
    pub rm_eo: regoff_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct glob_t {
    pub gl_pathc: __size_t,
    pub gl_pathv: *mut *mut ::core::ffi::c_char,
    pub gl_offs: __size_t,
    pub gl_flags: ::core::ffi::c_int,
    pub gl_closedir: Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()>,
    pub gl_readdir: Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> *mut dirent>,
    pub gl_opendir:
        Option<unsafe extern "C" fn(*const ::core::ffi::c_char) -> *mut ::core::ffi::c_void>,
    pub gl_lstat:
        Option<unsafe extern "C" fn(*const ::core::ffi::c_char, *mut stat) -> ::core::ffi::c_int>,
    pub gl_stat:
        Option<unsafe extern "C" fn(*const ::core::ffi::c_char, *mut stat) -> ::core::ffi::c_int>,
}

pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<::core::ffi::c_void>();

pub const SIG_DFL: __sighandler_t = None;
pub const SIGHUP: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const SIGINT: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const SIGQUIT: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const SIGPIPE: ::core::ffi::c_int = 13 as ::core::ffi::c_int;
pub const SIGTERM: ::core::ffi::c_int = 15 as ::core::ffi::c_int;
pub const SIGCHLD: ::core::ffi::c_int = 17 as ::core::ffi::c_int;
pub const SIGCONT: ::core::ffi::c_int = 18 as ::core::ffi::c_int;
pub const SIGTSTP: ::core::ffi::c_int = 20 as ::core::ffi::c_int;
pub const SIGTTIN: ::core::ffi::c_int = 21 as ::core::ffi::c_int;
pub const SIGTTOU: ::core::ffi::c_int = 22 as ::core::ffi::c_int;
pub const SIGWINCH: ::core::ffi::c_int = 28 as ::core::ffi::c_int;
pub const SIGUSR1: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const SIGUSR2: ::core::ffi::c_int = 12 as ::core::ffi::c_int;
pub const SIG_BLOCK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const SIG_SETMASK: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const SA_RESTART: ::core::ffi::c_int = 0x10000000 as ::core::ffi::c_int;

pub const PF_UNSPEC: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PF_LOCAL: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PF_UNIX: ::core::ffi::c_int = PF_LOCAL;
pub const AF_UNIX: ::core::ffi::c_int = PF_UNIX;
pub const SOL_SOCKET: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const SO_PEERCRED: ::core::ffi::c_int = 17 as ::core::ffi::c_int;
pub const __IOV_MAX: ::core::ffi::c_int = 1024 as ::core::ffi::c_int;
pub const IOV_MAX: ::core::ffi::c_int = __IOV_MAX;

pub const WNOHANG: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const WUNTRACED: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const WAIT_ANY: ::core::ffi::c_int = -1 as ::core::ffi::c_int;

pub const STDIN_FILENO: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const STDOUT_FILENO: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const STDERR_FILENO: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const O_RDONLY: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const O_WRONLY: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const O_RDWR: ::core::ffi::c_int = 0o2 as ::core::ffi::c_int;
pub const O_CREAT: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const O_TRUNC: ::core::ffi::c_int = 0o1000 as ::core::ffi::c_int;
pub const O_APPEND: ::core::ffi::c_int = 0o2000 as ::core::ffi::c_int;
pub const O_NONBLOCK: ::core::ffi::c_int = 0o4000 as ::core::ffi::c_int;
pub const X_OK: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const F_SETFD: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const F_GETFL: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const F_SETFL: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const FD_CLOEXEC: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const SEEK_SET: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const SEEK_END: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const LOCK_EX: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const LOCK_NB: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const EOF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const _IOLBF: ::core::ffi::c_int = 1 as ::core::ffi::c_int;

pub const TIOCGWINSZ: ::core::ffi::c_int = 0x5413 as ::core::ffi::c_int;
pub const TIOCSWINSZ: ::core::ffi::c_int = 0x5414 as ::core::ffi::c_int;
pub const FIONREAD: ::core::ffi::c_int = 0x541b as ::core::ffi::c_int;
pub const TIOCGSID: ::core::ffi::c_int = 0x5429 as ::core::ffi::c_int;
pub const POLLIN: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const POLLOUT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const POLLNVAL: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const INFTIM: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const PR_SET_NAME: ::core::ffi::c_int = 15 as ::core::ffi::c_int;

pub const GLOB_NOSPACE: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const GLOB_NOMATCH: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const FNM_CASEFOLD: ::core::ffi::c_int = (1 as ::core::ffi::c_int) << 4 as ::core::ffi::c_int;
pub const REG_EXTENDED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const REG_ICASE: ::core::ffi::c_int = (1 as ::core::ffi::c_int) << 1 as ::core::ffi::c_int;
pub const REG_NOSUB: ::core::ffi::c_int = (1 as ::core::ffi::c_int) << 3 as ::core::ffi::c_int;
pub const REG_NOTBOL: ::core::ffi::c_int = 1 as ::core::ffi::c_int;

pub const CLOCK_REALTIME: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const CLOCK_MONOTONIC: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const __LC_CTYPE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const __LC_TIME: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const LC_CTYPE: ::core::ffi::c_int = __LC_CTYPE;
pub const LC_TIME: ::core::ffi::c_int = __LC_TIME;

pub const PATH_MAX: ::core::ffi::c_int = 4096 as ::core::ffi::c_int;
pub const MAXPATHLEN: ::core::ffi::c_int = PATH_MAX;
pub const _PATH_BSHELL: [::core::ffi::c_char; 8] =
    unsafe { ::core::mem::transmute::<[u8; 8], [::core::ffi::c_char; 8]>(*b"/bin/sh\0") };
pub const _PATH_DEFPATH: [::core::ffi::c_char; 14] =
    unsafe { ::core::mem::transmute::<[u8; 14], [::core::ffi::c_char; 14]>(*b"/usr/bin:/bin\0") };
pub const _PATH_DEV: [::core::ffi::c_char; 6] =
    unsafe { ::core::mem::transmute::<[u8; 6], [::core::ffi::c_char; 6]>(*b"/dev/\0") };
pub const _PATH_DEVNULL: [::core::ffi::c_char; 10] =
    unsafe { ::core::mem::transmute::<[u8; 10], [::core::ffi::c_char; 10]>(*b"/dev/null\0") };
pub const _PATH_TMP: [::core::ffi::c_char; 6] =
    unsafe { ::core::mem::transmute::<[u8; 6], [::core::ffi::c_char; 6]>(*b"/tmp/\0") };
pub const _PATH_TTY: [::core::ffi::c_char; 9] =
    unsafe { ::core::mem::transmute::<[u8; 9], [::core::ffi::c_char; 9]>(*b"/dev/tty\0") };
pub const _PATH_VI: [::core::ffi::c_char; 12] =
    unsafe { ::core::mem::transmute::<[u8; 12], [::core::ffi::c_char; 12]>(*b"/usr/bin/vi\0") };
pub const __S_IFMT: ::core::ffi::c_int = 0o170000 as ::core::ffi::c_int;
pub const S_IFCHR: ::core::ffi::c_int = 0o20000 as ::core::ffi::c_int;
pub const S_IFREG: ::core::ffi::c_int = 0o100000 as ::core::ffi::c_int;
pub const __S_IREAD: ::core::ffi::c_int = 0o400 as ::core::ffi::c_int;
pub const __S_IWRITE: ::core::ffi::c_int = 0o200 as ::core::ffi::c_int;
pub const __S_IEXEC: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const S_IRUSR: ::core::ffi::c_int = __S_IREAD;
pub const S_IXUSR: ::core::ffi::c_int = __S_IEXEC;
pub const S_IRWXU: ::core::ffi::c_int = __S_IREAD | __S_IWRITE | __S_IEXEC;
pub const S_IRGRP: ::core::ffi::c_int = S_IRUSR >> 3 as ::core::ffi::c_int;
pub const S_IXGRP: ::core::ffi::c_int = S_IXUSR >> 3 as ::core::ffi::c_int;
pub const S_IRWXG: ::core::ffi::c_int = S_IRWXU >> 3 as ::core::ffi::c_int;
pub const S_IROTH: ::core::ffi::c_int = S_IRGRP >> 3 as ::core::ffi::c_int;
pub const S_IXOTH: ::core::ffi::c_int = S_IXGRP >> 3 as ::core::ffi::c_int;
pub const S_IRWXO: ::core::ffi::c_int = S_IRWXG >> 3 as ::core::ffi::c_int;
pub const ACCESSPERMS: ::core::ffi::c_int = S_IRWXU | S_IRWXG | S_IRWXO;

pub const ENOENT: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const EINTR: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const EIO: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const E2BIG: ::core::ffi::c_int = 7 as ::core::ffi::c_int;
pub const EBADF: ::core::ffi::c_int = 9 as ::core::ffi::c_int;
pub const ECHILD: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const EAGAIN: ::core::ffi::c_int = 11 as ::core::ffi::c_int;
pub const ENOMEM: ::core::ffi::c_int = 12 as ::core::ffi::c_int;
pub const EEXIST: ::core::ffi::c_int = 17 as ::core::ffi::c_int;
pub const EINVAL: ::core::ffi::c_int = 22 as ::core::ffi::c_int;
pub const ENFILE: ::core::ffi::c_int = 23 as ::core::ffi::c_int;
pub const EMFILE: ::core::ffi::c_int = 24 as ::core::ffi::c_int;
pub const ERANGE: ::core::ffi::c_int = 34 as ::core::ffi::c_int;
pub const ENAMETOOLONG: ::core::ffi::c_int = 36 as ::core::ffi::c_int;
pub const EBADMSG: ::core::ffi::c_int = 74 as ::core::ffi::c_int;
pub const EOVERFLOW: ::core::ffi::c_int = 75 as ::core::ffi::c_int;
pub const EMSGSIZE: ::core::ffi::c_int = 90 as ::core::ffi::c_int;
pub const ECONNABORTED: ::core::ffi::c_int = 103 as ::core::ffi::c_int;
pub const ENOBUFS: ::core::ffi::c_int = 105 as ::core::ffi::c_int;
pub const ECONNREFUSED: ::core::ffi::c_int = 111 as ::core::ffi::c_int;

pub const __SCHAR_MAX__: ::core::ffi::c_int = 127 as ::core::ffi::c_int;
pub const UCHAR_MAX: ::core::ffi::c_int =
    __SCHAR_MAX__ * 2 as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
pub const __SHRT_MAX__: ::core::ffi::c_int = 32767 as ::core::ffi::c_int;
pub const SHRT_MAX: ::core::ffi::c_int = __SHRT_MAX__;
pub const USHRT_MAX: ::core::ffi::c_int =
    __SHRT_MAX__ * 2 as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
pub const __INT_MAX__: ::core::ffi::c_int = 2147483647 as ::core::ffi::c_int;
pub const INT_MAX: ::core::ffi::c_int = __INT_MAX__;
pub const INT_MIN: ::core::ffi::c_int = -__INT_MAX__ - 1 as ::core::ffi::c_int;
pub const UINT_MAX: ::core::ffi::c_uint = (__INT_MAX__ as ::core::ffi::c_uint)
    .wrapping_mul(2 as ::core::ffi::c_uint)
    .wrapping_add(1 as ::core::ffi::c_uint);
pub const __WCHAR_MAX__: ::core::ffi::c_int = 2147483647 as ::core::ffi::c_int;
pub const __WCHAR_MAX: ::core::ffi::c_int = __WCHAR_MAX__;
pub const WCHAR_MAX: ::core::ffi::c_int = __WCHAR_MAX;
pub const __LONG_LONG_MAX__: ::core::ffi::c_longlong =
    9223372036854775807 as ::core::ffi::c_longlong;
pub const LLONG_MAX: ::core::ffi::c_longlong = __LONG_LONG_MAX__;
pub const LLONG_MIN: ::core::ffi::c_longlong = -__LONG_LONG_MAX__ - 1 as ::core::ffi::c_longlong;
pub const ULLONG_MAX: ::core::ffi::c_ulonglong = (__LONG_LONG_MAX__ as ::core::ffi::c_ulonglong)
    .wrapping_mul(2 as ::core::ffi::c_ulonglong)
    .wrapping_add(1 as ::core::ffi::c_ulonglong);
pub const INT64_MAX: ::core::ffi::c_long = 9223372036854775807 as ::core::ffi::c_long;
pub const MB_LEN_MAX: ::core::ffi::c_int = 16 as ::core::ffi::c_int;
pub const UINT8_MAX: ::core::ffi::c_int = 255 as ::core::ffi::c_int;
pub const UINT16_MAX: ::core::ffi::c_int = 65535 as ::core::ffi::c_int;
pub const UINT32_MAX: ::core::ffi::c_uint = 4294967295 as ::core::ffi::c_uint;
pub const SIZE_MAX: ::core::ffi::c_ulong = 18446744073709551615 as ::core::ffi::c_ulong;
pub const UINT64_MAX: ::core::ffi::c_ulong = 18446744073709551615 as ::core::ffi::c_ulong;

pub const VTIME: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const VMIN: ::core::ffi::c_int = 6 as ::core::ffi::c_int;
pub const VERASE: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const _POSIX_VDISABLE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const IGNBRK: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const ISTRIP: ::core::ffi::c_int = 0o40 as ::core::ffi::c_int;
pub const INLCR: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const IGNCR: ::core::ffi::c_int = 0o200 as ::core::ffi::c_int;
pub const ICRNL: ::core::ffi::c_int = 0o400 as ::core::ffi::c_int;
pub const IXON: ::core::ffi::c_int = 0o2000 as ::core::ffi::c_int;
pub const IXANY: ::core::ffi::c_int = 0o4000 as ::core::ffi::c_int;
pub const IXOFF: ::core::ffi::c_int = 0o10000 as ::core::ffi::c_int;
pub const IMAXBEL: ::core::ffi::c_int = 0o20000 as ::core::ffi::c_int;
pub const IUTF8: ::core::ffi::c_int = 0o40000 as ::core::ffi::c_int;
pub const OPOST: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const ONLCR: ::core::ffi::c_int = 0o4 as ::core::ffi::c_int;
pub const OCRNL: ::core::ffi::c_int = 0o10 as ::core::ffi::c_int;
pub const ONLRET: ::core::ffi::c_int = 0o40 as ::core::ffi::c_int;
pub const ISIG: ::core::ffi::c_int = 0o1 as ::core::ffi::c_int;
pub const ICANON: ::core::ffi::c_int = 0o2 as ::core::ffi::c_int;
pub const ECHO: ::core::ffi::c_int = 0o10 as ::core::ffi::c_int;
pub const ECHOE: ::core::ffi::c_int = 0o20 as ::core::ffi::c_int;
pub const ECHONL: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const ECHOCTL: ::core::ffi::c_int = 0o1000 as ::core::ffi::c_int;
pub const ECHOPRT: ::core::ffi::c_int = 0o2000 as ::core::ffi::c_int;
pub const ECHOKE: ::core::ffi::c_int = 0o4000 as ::core::ffi::c_int;
pub const IEXTEN: ::core::ffi::c_int = 0o100000 as ::core::ffi::c_int;
pub const CS8: ::core::ffi::c_int = 0o60 as ::core::ffi::c_int;
pub const CREAD: ::core::ffi::c_int = 0o200 as ::core::ffi::c_int;
pub const HUPCL: ::core::ffi::c_int = 0o2000 as ::core::ffi::c_int;
pub const TCSANOW: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const TCOFLUSH: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const TCSAFLUSH: ::core::ffi::c_int = 2 as ::core::ffi::c_int;

pub const VIS_OCTAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const VIS_CSTYLE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const VIS_SP: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const VIS_TAB: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const VIS_NL: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const VIS_SAFE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const VIS_DQ: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const VIS_ALL: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const VIS_NOSLASH: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const VIS_GLOB: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
// Transitional re-exports: compat functions now implemented as Rust over byte
// slices, with C-signature adapters until their callers are migrated.
pub(crate) use crate::platform::compat::getprogname::getprogname;
pub(crate) use crate::platform::compat::recallocarray::recallocarray;
pub(crate) use crate::platform::compat::strtonum::strtonum;
pub(crate) use crate::platform::compat::unvis::strunvis;
pub(crate) use crate::platform::compat::vis::{strnvis, vis};

unsafe extern "C" {
    pub(crate) static mut environ: *mut *mut ::core::ffi::c_char;
    pub(crate) static mut stdout: *mut FILE;
    pub(crate) static mut stderr: *mut FILE;
    pub(crate) static mut program_invocation_short_name: *mut ::core::ffi::c_char;

    // BSD libc-compatible APIs supplied by translated modules in `src/platform/compat`.
    pub(crate) fn getpeereid(
        _: ::core::ffi::c_int,
        _: *mut uid_t,
        _: *mut gid_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn setproctitle(_: *const ::core::ffi::c_char, ...);

    pub(crate) fn __cmsg_nxthdr(__mhdr: *mut msghdr, __cmsg: *mut cmsghdr) -> *mut cmsghdr;
    pub(crate) fn __ctype_b_loc() -> *mut *const ::core::ffi::c_ushort;
    pub(crate) fn __ctype_get_mb_cur_max() -> size_t;
    pub(crate) fn __errno_location() -> *mut ::core::ffi::c_int;
    pub(crate) fn __xpg_basename(__path: *mut ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    pub(crate) fn _exit(__status: ::core::ffi::c_int) -> !;
    pub(crate) fn abort() -> !;
    pub(crate) fn accept(
        __fd: ::core::ffi::c_int,
        __addr: __SOCKADDR_ARG,
        __addr_len: *mut socklen_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn access(
        __name: *const ::core::ffi::c_char,
        __type: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn bind(
        __fd: ::core::ffi::c_int,
        __addr: __CONST_SOCKADDR_ARG,
        __len: socklen_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn bsearch(
        __key: *const ::core::ffi::c_void,
        __base: *const ::core::ffi::c_void,
        __nmemb: size_t,
        __size: size_t,
        __compar: __compar_fn_t,
    ) -> *mut ::core::ffi::c_void;
    pub(crate) fn calloc(__nmemb: size_t, __size: size_t) -> *mut ::core::ffi::c_void;
    pub(crate) fn cfgetispeed(__termios_p: *const termios) -> speed_t;
    pub(crate) fn cfgetospeed(__termios_p: *const termios) -> speed_t;
    pub(crate) fn cfmakeraw(__termios_p: *mut termios);
    pub(crate) fn cfsetispeed(__termios_p: *mut termios, __speed: speed_t) -> ::core::ffi::c_int;
    pub(crate) fn cfsetospeed(__termios_p: *mut termios, __speed: speed_t) -> ::core::ffi::c_int;
    pub(crate) fn chdir(__path: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    pub(crate) fn chmod(__file: *const ::core::ffi::c_char, __mode: __mode_t)
    -> ::core::ffi::c_int;
    pub(crate) fn clock_gettime(__clock_id: clockid_t, __tp: *mut timespec) -> ::core::ffi::c_int;
    pub(crate) fn close(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn closefrom(__lowfd: ::core::ffi::c_int);
    pub(crate) fn connect(
        __fd: ::core::ffi::c_int,
        __addr: __CONST_SOCKADDR_ARG,
        __len: socklen_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn ctime_r(
        __timer: *const time_t,
        __buf: *mut ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn daemon(
        __nochdir: ::core::ffi::c_int,
        __noclose: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn dirname(__path: *mut ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    pub(crate) fn dup(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn dup2(__fd: ::core::ffi::c_int, __fd2: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn err(_: ::core::ffi::c_int, _: *const ::core::ffi::c_char, ...);
    pub(crate) fn errx(_: ::core::ffi::c_int, _: *const ::core::ffi::c_char, ...);
    pub(crate) fn execl(
        __path: *const ::core::ffi::c_char,
        __arg: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    pub(crate) fn execvp(
        __file: *const ::core::ffi::c_char,
        __argv: *const *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    pub(crate) fn exit(__status: ::core::ffi::c_int) -> !;
    pub(crate) fn explicit_bzero(__s: *mut ::core::ffi::c_void, __n: size_t);
    pub(crate) fn fclose(__stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn fcntl(
        __fd: ::core::ffi::c_int,
        __cmd: ::core::ffi::c_int,
        ...
    ) -> ::core::ffi::c_int;
    pub(crate) fn fdopen(
        __fd: ::core::ffi::c_int,
        __modes: *const ::core::ffi::c_char,
    ) -> *mut FILE;
    pub(crate) fn ferror(__stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn fflush(__stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn fgetc(__stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn flock(
        __fd: ::core::ffi::c_int,
        __operation: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn fnmatch(
        __pattern: *const ::core::ffi::c_char,
        __name: *const ::core::ffi::c_char,
        __flags: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn fopen(
        __filename: *const ::core::ffi::c_char,
        __modes: *const ::core::ffi::c_char,
    ) -> *mut FILE;
    pub(crate) fn fork() -> __pid_t;
    pub(crate) fn forkpty(
        __amaster: *mut ::core::ffi::c_int,
        __name: *mut ::core::ffi::c_char,
        __termp: *const termios,
        __winp: *const winsize,
    ) -> ::core::ffi::c_int;
    pub(crate) fn fprintf(
        __stream: *mut FILE,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    pub(crate) fn fputc(__c: ::core::ffi::c_int, __stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn fputs(__s: *const ::core::ffi::c_char, __stream: *mut FILE)
    -> ::core::ffi::c_int;
    pub(crate) fn fstat(__fd: ::core::ffi::c_int, __buf: *mut stat) -> ::core::ffi::c_int;
    pub(crate) fn fread(
        __ptr: *mut ::core::ffi::c_void,
        __size: size_t,
        __n: size_t,
        __stream: *mut FILE,
    ) -> usize;
    pub(crate) fn free(__ptr: *mut ::core::ffi::c_void);
    pub(crate) fn fseeko(
        __stream: *mut FILE,
        __off: __off_t,
        __whence: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn ftello(__stream: *mut FILE) -> __off_t;
    pub(crate) fn fwrite(
        __ptr: *const ::core::ffi::c_void,
        __size: size_t,
        __n: size_t,
        __s: *mut FILE,
    ) -> usize;
    pub(crate) fn getc(__stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn getcwd(
        __buf: *mut ::core::ffi::c_char,
        __size: size_t,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn getenv(__name: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    pub(crate) fn getgrgid(__gid: __gid_t) -> *mut group;
    pub(crate) fn getgrnam(__name: *const ::core::ffi::c_char) -> *mut group;
    pub(crate) fn gethostname(
        __name: *mut ::core::ffi::c_char,
        __len: size_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn getline(
        __lineptr: *mut *mut ::core::ffi::c_char,
        __n: *mut size_t,
        __stream: *mut FILE,
    ) -> __ssize_t;
    pub(crate) fn getpagesize() -> ::core::ffi::c_int;
    pub(crate) fn getpid() -> __pid_t;
    pub(crate) fn getppid() -> __pid_t;
    pub(crate) fn getpwnam(__name: *const ::core::ffi::c_char) -> *mut passwd;
    pub(crate) fn getpwuid(__uid: __uid_t) -> *mut passwd;
    pub(crate) fn getsockopt(
        __fd: ::core::ffi::c_int,
        __level: ::core::ffi::c_int,
        __optname: ::core::ffi::c_int,
        __optval: *mut ::core::ffi::c_void,
        __optlen: *mut socklen_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn gettimeofday(
        __tv: *mut timeval,
        __tz: *mut ::core::ffi::c_void,
    ) -> ::core::ffi::c_int;
    pub(crate) fn getuid() -> __uid_t;
    pub(crate) fn gnu_dev_major(__dev: __dev_t) -> ::core::ffi::c_uint;
    pub(crate) fn gnu_dev_minor(__dev: __dev_t) -> ::core::ffi::c_uint;
    pub(crate) fn glob(
        __pattern: *const ::core::ffi::c_char,
        __flags: ::core::ffi::c_int,
        __errfunc: Option<
            unsafe extern "C" fn(
                *const ::core::ffi::c_char,
                ::core::ffi::c_int,
            ) -> ::core::ffi::c_int,
        >,
        __pglob: *mut glob_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn globfree(__pglob: *mut glob_t);
    pub(crate) fn gmtime_r(__timer: *const time_t, __tp: *mut tm) -> *mut tm;
    pub(crate) fn htonl(__hostlong: uint32_t) -> uint32_t;
    pub(crate) fn htons(__hostshort: uint16_t) -> uint16_t;
    pub(crate) fn ioctl(
        __fd: ::core::ffi::c_int,
        __request: ::core::ffi::c_ulong,
        ...
    ) -> ::core::ffi::c_int;
    pub(crate) fn isatty(__fd: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn kill(__pid: __pid_t, __sig: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn killpg(__pgrp: __pid_t, __sig: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn listen(__fd: ::core::ffi::c_int, __n: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn localtime(__timer: *const time_t) -> *mut tm;
    pub(crate) fn localtime_r(__timer: *const time_t, __tp: *mut tm) -> *mut tm;
    pub(crate) fn lstat(__file: *const ::core::ffi::c_char, __buf: *mut stat)
    -> ::core::ffi::c_int;
    pub(crate) fn malloc(__size: size_t) -> *mut ::core::ffi::c_void;
    pub(crate) fn malloc_trim(__pad: size_t) -> ::core::ffi::c_int;
    pub(crate) fn mbtowc(
        __pwc: *mut wchar_t,
        __s: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn memchr(
        __s: *const ::core::ffi::c_void,
        __c: ::core::ffi::c_int,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    pub(crate) fn memcmp(
        __s1: *const ::core::ffi::c_void,
        __s2: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn memcpy(
        __dest: *mut ::core::ffi::c_void,
        __src: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    pub(crate) fn memmove(
        __dest: *mut ::core::ffi::c_void,
        __src: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    pub(crate) fn memset(
        __s: *mut ::core::ffi::c_void,
        __c: ::core::ffi::c_int,
        __n: size_t,
    ) -> *mut ::core::ffi::c_void;
    pub(crate) fn mkdir(__path: *const ::core::ffi::c_char, __mode: __mode_t)
    -> ::core::ffi::c_int;
    pub(crate) fn mkstemp(__template: *mut ::core::ffi::c_char) -> ::core::ffi::c_int;
    pub(crate) fn nl_langinfo(__item: nl_item) -> *mut ::core::ffi::c_char;
    pub(crate) fn ntohl(__netlong: uint32_t) -> uint32_t;
    pub(crate) fn ntohs(__netshort: uint16_t) -> uint16_t;
    pub(crate) fn open(
        __file: *const ::core::ffi::c_char,
        __oflag: ::core::ffi::c_int,
        ...
    ) -> ::core::ffi::c_int;
    pub(crate) fn poll(
        __fds: *mut pollfd,
        __nfds: nfds_t,
        __timeout: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn posix_memalign(
        __memptr: *mut *mut ::core::ffi::c_void,
        __alignment: size_t,
        __size: size_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn prctl(__option: ::core::ffi::c_int, ...) -> ::core::ffi::c_int;
    pub(crate) fn printf(__format: *const ::core::ffi::c_char, ...) -> ::core::ffi::c_int;
    pub(crate) fn qsort(
        __base: *mut ::core::ffi::c_void,
        __nmemb: size_t,
        __size: size_t,
        __compar: __compar_fn_t,
    );
    pub(crate) fn readlink(
        __path: *const ::core::ffi::c_char,
        __buf: *mut ::core::ffi::c_char,
        __len: size_t,
    ) -> ssize_t;
    pub(crate) fn readv(
        __fd: ::core::ffi::c_int,
        __iovec: *const iovec,
        __count: ::core::ffi::c_int,
    ) -> ssize_t;
    pub(crate) fn realloc(
        __ptr: *mut ::core::ffi::c_void,
        __size: size_t,
    ) -> *mut ::core::ffi::c_void;
    pub(crate) fn reallocarray(
        __ptr: *mut ::core::ffi::c_void,
        __nmemb: size_t,
        __size: size_t,
    ) -> *mut ::core::ffi::c_void;
    pub(crate) fn realpath(
        __name: *const ::core::ffi::c_char,
        __resolved: *mut ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn recvmsg(
        __fd: ::core::ffi::c_int,
        __message: *mut msghdr,
        __flags: ::core::ffi::c_int,
    ) -> ssize_t;
    pub(crate) fn regcomp(
        __preg: *mut regex_t,
        __pattern: *const ::core::ffi::c_char,
        __cflags: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn regexec(
        __preg: *const regex_t,
        __String: *const ::core::ffi::c_char,
        __nmatch: size_t,
        __pmatch: *mut regmatch_t,
        __eflags: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn regfree(__preg: *mut regex_t);
    pub(crate) fn sendmsg(
        __fd: ::core::ffi::c_int,
        __message: *const msghdr,
        __flags: ::core::ffi::c_int,
    ) -> ssize_t;
    pub(crate) fn setenv(
        __name: *const ::core::ffi::c_char,
        __value: *const ::core::ffi::c_char,
        __replace: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn setlocale(
        __category: ::core::ffi::c_int,
        __locale: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn setpgid(__pid: __pid_t, __pgid: __pid_t) -> ::core::ffi::c_int;
    pub(crate) fn setvbuf(
        __stream: *mut FILE,
        __buf: *mut ::core::ffi::c_char,
        __modes: ::core::ffi::c_int,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn shutdown(
        __fd: ::core::ffi::c_int,
        __how: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;

    #[link_name = "sigaction"]
    pub(crate) fn libc_sigaction(
        __sig: ::core::ffi::c_int,
        __act: *const sigaction,
        __oact: *mut sigaction,
    ) -> ::core::ffi::c_int;

    pub(crate) fn sigemptyset(__set: *mut sigset_t) -> ::core::ffi::c_int;
    pub(crate) fn sigfillset(__set: *mut sigset_t) -> ::core::ffi::c_int;
    pub(crate) fn sigprocmask(
        __how: ::core::ffi::c_int,
        __set: *const sigset_t,
        __oset: *mut sigset_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn snprintf(
        __s: *mut ::core::ffi::c_char,
        __maxlen: size_t,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    pub(crate) fn socket(
        __domain: ::core::ffi::c_int,
        __type: ::core::ffi::c_int,
        __protocol: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn socketpair(
        __domain: ::core::ffi::c_int,
        __type: ::core::ffi::c_int,
        __protocol: ::core::ffi::c_int,
        __fds: *mut ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn sscanf(
        __s: *const ::core::ffi::c_char,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;

    #[link_name = "stat"]
    pub(crate) fn libc_stat(
        __file: *const ::core::ffi::c_char,
        __buf: *mut stat,
    ) -> ::core::ffi::c_int;

    pub(crate) fn strcasecmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    pub(crate) fn strcasestr(
        __haystack: *const ::core::ffi::c_char,
        __needle: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn strchr(
        __s: *const ::core::ffi::c_char,
        __c: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn strcmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    pub(crate) fn strcspn(
        __s: *const ::core::ffi::c_char,
        __reject: *const ::core::ffi::c_char,
    ) -> usize;
    pub(crate) fn strdup(__s: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    pub(crate) fn strerror(__errnum: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    pub(crate) fn strftime(
        __s: *mut ::core::ffi::c_char,
        __maxsize: size_t,
        __format: *const ::core::ffi::c_char,
        __tp: *const tm,
    ) -> size_t;
    pub(crate) fn strlcat(
        __dest: *mut ::core::ffi::c_char,
        __src: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> usize;
    pub(crate) fn strlcpy(
        __dest: *mut ::core::ffi::c_char,
        __src: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> usize;
    pub(crate) fn strlen(__s: *const ::core::ffi::c_char) -> size_t;
    pub(crate) fn strncasecmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn strncmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    pub(crate) fn strndup(
        __string: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn strpbrk(
        __s: *const ::core::ffi::c_char,
        __accept: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn strrchr(
        __s: *const ::core::ffi::c_char,
        __c: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn strsep(
        __stringp: *mut *mut ::core::ffi::c_char,
        __delim: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn strsignal(__sig: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    pub(crate) fn strspn(
        __s: *const ::core::ffi::c_char,
        __accept: *const ::core::ffi::c_char,
    ) -> usize;
    pub(crate) fn strstr(
        __haystack: *const ::core::ffi::c_char,
        __needle: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    pub(crate) fn strtod(
        __nptr: *const ::core::ffi::c_char,
        __endptr: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_double;
    pub(crate) fn strtol(
        __nptr: *const ::core::ffi::c_char,
        __endptr: *mut *mut ::core::ffi::c_char,
        __base: ::core::ffi::c_int,
    ) -> ::core::ffi::c_long;
    pub(crate) fn strtoll(
        __nptr: *const ::core::ffi::c_char,
        __endptr: *mut *mut ::core::ffi::c_char,
        __base: ::core::ffi::c_int,
    ) -> ::core::ffi::c_longlong;
    pub(crate) fn strtoul(
        __nptr: *const ::core::ffi::c_char,
        __endptr: *mut *mut ::core::ffi::c_char,
        __base: ::core::ffi::c_int,
    ) -> ::core::ffi::c_ulong;
    pub(crate) fn strtoull(
        __nptr: *const ::core::ffi::c_char,
        __endptr: *mut *mut ::core::ffi::c_char,
        __base: ::core::ffi::c_int,
    ) -> ::core::ffi::c_ulonglong;
    pub(crate) fn system(__command: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    pub(crate) fn tcflush(
        __fd: ::core::ffi::c_int,
        __queue_selector: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    pub(crate) fn tcgetattr(
        __fd: ::core::ffi::c_int,
        __termios_p: *mut termios,
    ) -> ::core::ffi::c_int;
    pub(crate) fn tcgetpgrp(__fd: ::core::ffi::c_int) -> __pid_t;
    pub(crate) fn tcsetattr(
        __fd: ::core::ffi::c_int,
        __optional_actions: ::core::ffi::c_int,
        __termios_p: *const termios,
    ) -> ::core::ffi::c_int;
    pub(crate) fn time(__timer: *mut time_t) -> time_t;
    pub(crate) fn tolower(__c: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn toupper(__c: ::core::ffi::c_int) -> ::core::ffi::c_int;
    pub(crate) fn ttyname(__fd: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    pub(crate) fn tzset();
    pub(crate) fn umask(__mask: __mode_t) -> __mode_t;
    pub(crate) fn uname(__name: *mut utsname) -> ::core::ffi::c_int;
    pub(crate) fn ungetc(__c: ::core::ffi::c_int, __stream: *mut FILE) -> ::core::ffi::c_int;
    pub(crate) fn unlink(__name: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    pub(crate) fn unsetenv(__name: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    pub(crate) fn usleep(__useconds: __useconds_t) -> ::core::ffi::c_int;
    pub(crate) fn vasprintf(
        __ptr: *mut *mut ::core::ffi::c_char,
        __f: *const ::core::ffi::c_char,
        __arg: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    pub(crate) fn vsnprintf(
        __s: *mut ::core::ffi::c_char,
        __maxlen: size_t,
        __format: *const ::core::ffi::c_char,
        __arg: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    pub(crate) fn warnx(_: *const ::core::ffi::c_char, ...);
    pub(crate) fn waitpid(
        __pid: __pid_t,
        __stat_loc: *mut ::core::ffi::c_int,
        __options: ::core::ffi::c_int,
    ) -> __pid_t;
    pub(crate) fn wctomb(__s: *mut ::core::ffi::c_char, __wchar: wchar_t) -> ::core::ffi::c_int;
    pub(crate) fn wcwidth(__c: wchar_t) -> ::core::ffi::c_int;
    pub(crate) fn write(
        __fd: ::core::ffi::c_int,
        __buf: *const ::core::ffi::c_void,
        __n: size_t,
    ) -> ssize_t;
    pub(crate) fn writev(
        __fd: ::core::ffi::c_int,
        __iovec: *const iovec,
        __count: ::core::ffi::c_int,
    ) -> ssize_t;
}

#[cfg(test)]
mod tests {
    #![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

    use crate::platform::libc_bindings::{
        __sighandler_t, FILE, S_IFCHR, S_IFREG, bitstr_t, cc_t, cmsghdr, gid_t, glob_t, group,
        in_addr, in6_addr, intptr_t, iovec, msghdr, passwd, pollfd, regex_t, regmatch_t, sigaction,
        siginfo_t, sigset_t, size_t, sockaddr, sockaddr_in, sockaddr_in6, sockaddr_storage,
        sockaddr_un, socklen_t, speed_t, stat, tcflag_t, timespec, timeval, tm, ucred, uid_t,
        utsname, winsize,
    };
    use std::fmt::Write as _;
    use std::fs;
    use std::mem::{align_of, offset_of, size_of};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const COMMAND_TIMEOUT: Duration = Duration::from_secs(4);
    const KILL_GRACE: Duration = Duration::from_millis(500);
    const POLL_INTERVAL: Duration = Duration::from_millis(10);

    static NEXT_RUN_ID: AtomicU64 = AtomicU64::new(0);

    struct ProbeDir {
        path: PathBuf,
    }

    impl ProbeDir {
        fn create() -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
            fs::create_dir_all(&root).expect("failed to create _ref/tmp for the libc ABI probe");

            let timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is before the Unix epoch")
                .as_nanos();
            let run_id = NEXT_RUN_ID.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!(
                "soma-libc-abi-{}-{timestamp}-{run_id}",
                std::process::id()
            ));
            fs::create_dir(&path).expect("failed to create the owned libc ABI probe directory");

            Self { path }
        }
    }

    impl Drop for ProbeDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn run_bounded(mut command: Command, description: &str) -> Output {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .unwrap_or_else(|error| panic!("failed to start {description}: {error}"));
        let deadline = Instant::now() + COMMAND_TIMEOUT;

        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    return child.wait_with_output().unwrap_or_else(|error| {
                        panic!("failed to collect {description} output: {error}")
                    });
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(POLL_INTERVAL),
                Ok(None) => break,
                Err(error) => panic!("failed while waiting for {description}: {error}"),
            }
        }

        let _ = child.kill();
        let kill_deadline = Instant::now() + KILL_GRACE;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    let output = child.wait_with_output().unwrap_or_else(|error| {
                        panic!("failed to collect timed-out {description} output: {error}")
                    });
                    panic!(
                        "{description} exceeded {COMMAND_TIMEOUT:?}\nstdout:\n{}\nstderr:\n{}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
                Ok(None) if Instant::now() < kill_deadline => thread::sleep(POLL_INTERVAL),
                Ok(None) => panic!("{description} did not exit within {KILL_GRACE:?} after kill"),
                Err(error) => panic!("failed to reap timed-out {description}: {error}"),
            }
        }
    }

    fn assert_success(output: &Output, description: &str) {
        assert!(
            output.status.success(),
            "{description} failed with {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    macro_rules! abi_line {
        ($output:ident, $name:literal, $type:ty $(, $field:ident)* $(,)?) => {{
            write!(
                &mut $output,
                "{} {} {}",
                $name,
                size_of::<$type>(),
                align_of::<$type>()
            )
            .unwrap();
            $(write!(&mut $output, " {}", offset_of!($type, $field)).unwrap();)*
            $output.push('\n');
        }};
    }

    fn rust_abi() -> String {
        let mut output = String::new();

        abi_line!(output, "timeval", timeval, tv_sec, tv_usec);
        abi_line!(output, "timespec", timespec, tv_sec, tv_nsec);
        abi_line!(
            output, "tm", tm, tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday,
            tm_isdst, tm_gmtoff, tm_zone,
        );
        abi_line!(
            output,
            "termios",
            crate::platform::libc_bindings::termios,
            c_iflag,
            c_oflag,
            c_cflag,
            c_lflag,
            c_line,
            c_cc,
            c2rust_unnamed,
            c2rust_unnamed_0,
        );
        abi_line!(
            output, "winsize", winsize, ws_row, ws_col, ws_xpixel, ws_ypixel
        );
        abi_line!(
            output, "stat", stat, st_dev, st_ino, st_nlink, st_mode, st_uid, st_gid, st_rdev,
            st_size, st_blksize, st_blocks, st_atim, st_mtim, st_ctim,
        );
        abi_line!(
            output, "passwd", passwd, pw_name, pw_passwd, pw_uid, pw_gid, pw_gecos, pw_dir,
            pw_shell,
        );
        abi_line!(output, "group", group, gr_name, gr_passwd, gr_gid, gr_mem);
        abi_line!(
            output, "utsname", utsname, sysname, nodename, release, version, machine, domainname,
        );
        abi_line!(output, "iovec", iovec, iov_base, iov_len);
        abi_line!(
            output,
            "msghdr",
            msghdr,
            msg_name,
            msg_namelen,
            msg_iov,
            msg_iovlen,
            msg_control,
            msg_controllen,
            msg_flags,
        );
        abi_line!(output, "cmsghdr", cmsghdr, cmsg_len, cmsg_level, cmsg_type);
        abi_line!(output, "pollfd", pollfd, fd, events, revents);
        abi_line!(output, "ucred", ucred, pid, uid, gid);
        abi_line!(output, "sockaddr", sockaddr, sa_family, sa_data);
        abi_line!(
            output,
            "sockaddr_storage",
            sockaddr_storage,
            ss_family,
            __ss_padding,
            __ss_align,
        );
        abi_line!(output, "sockaddr_un", sockaddr_un, sun_family, sun_path);
        abi_line!(output, "in_addr", in_addr, s_addr);
        abi_line!(output, "in6_addr", in6_addr, __in6_u);
        abi_line!(
            output,
            "sockaddr_in",
            sockaddr_in,
            sin_family,
            sin_port,
            sin_addr,
            sin_zero,
        );
        abi_line!(
            output,
            "sockaddr_in6",
            sockaddr_in6,
            sin6_family,
            sin6_port,
            sin6_flowinfo,
            sin6_addr,
            sin6_scope_id,
        );
        abi_line!(output, "sigset_t", sigset_t);
        abi_line!(
            output,
            "sigaction",
            sigaction,
            sa_mask,
            sa_flags,
            sa_restorer
        );
        abi_line!(output, "siginfo_t", siginfo_t, si_signo, si_errno, si_code);
        abi_line!(
            output,
            "FILE",
            FILE,
            _flags,
            _IO_read_ptr,
            _IO_write_ptr,
            _chain,
            _fileno,
            _old_offset,
            _lock,
            _offset,
            _mode,
        );
        abi_line!(
            output, "regex_t", regex_t, buffer, allocated, used, syntax, fastmap, translate,
            re_nsub,
        );
        abi_line!(output, "regmatch_t", regmatch_t, rm_so, rm_eo);
        abi_line!(
            output,
            "glob_t",
            glob_t,
            gl_pathc,
            gl_pathv,
            gl_offs,
            gl_flags,
            gl_closedir,
            gl_readdir,
            gl_opendir,
            gl_lstat,
            gl_stat,
        );
        abi_line!(output, "cc_t", cc_t);
        abi_line!(output, "speed_t", speed_t);
        abi_line!(output, "tcflag_t", tcflag_t);
        abi_line!(output, "size_t", size_t);
        abi_line!(output, "socklen_t", socklen_t);
        abi_line!(output, "uid_t", uid_t);
        abi_line!(output, "gid_t", gid_t);
        abi_line!(output, "bitstr_t", bitstr_t);
        writeln!(
            &mut output,
            "poll_write_flags {} {}",
            crate::platform::libc_bindings::POLLOUT,
            crate::platform::libc_bindings::POLLNVAL,
        )
        .unwrap();
        writeln!(
            &mut output,
            "intptr_t {} {} {}",
            size_of::<intptr_t>(),
            align_of::<intptr_t>(),
            (intptr_t::MIN < 0) as u8,
        )
        .unwrap();
        let ignore_handler =
            unsafe { std::mem::transmute::<intptr_t, __sighandler_t>(1 as intptr_t) };
        let ignore_representation =
            unsafe { std::mem::transmute::<__sighandler_t, intptr_t>(ignore_handler) };
        writeln!(&mut output, "SIG_IGN {ignore_representation}").unwrap();
        writeln!(
            &mut output,
            "runtime_descriptor_extensions {S_IFCHR} {S_IFREG}",
        )
        .unwrap();

        output
    }

    #[test]
    fn generated_libc_layouts_match_system_glibc_headers() {
        let probe_dir = ProbeDir::create();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/libc_abi.c");
        let binary = probe_dir.path.join("libc-abi-probe");

        let mut compile = Command::new("cc");
        compile
            .arg("-std=c11")
            .arg("-Wall")
            .arg("-Wextra")
            .arg("-Werror")
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("TMPDIR", &probe_dir.path);
        let compile_output = run_bounded(compile, "system C compiler");
        assert_success(&compile_output, "system C compiler");

        let mut probe = Command::new(&binary);
        probe
            .current_dir(&probe_dir.path)
            .env("LC_ALL", "C")
            .env("LANG", "C");
        let probe_output = run_bounded(probe, "C ABI probe");
        assert_success(&probe_output, "C ABI probe");
        assert_eq!(probe_output.stderr, b"", "C ABI probe wrote to stderr");

        let c_abi =
            String::from_utf8(probe_output.stdout).expect("C ABI probe output was not UTF-8");
        assert_eq!(c_abi, rust_abi());
    }
}
