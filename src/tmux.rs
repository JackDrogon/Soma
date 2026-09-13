use ::c2rust_bitfields;
unsafe extern "C" {
    pub type _IO_wide_data;
    pub type _IO_codecvt;
    pub type _IO_marker;
    pub type event_base;
    pub type environ;
    pub type options;
    pub type options_entry;
    unsafe fn lstat(
        __file: *const ::core::ffi::c_char,
        __buf: *mut stat,
    ) -> ::core::ffi::c_int;
    unsafe fn mkdir(
        __path: *const ::core::ffi::c_char,
        __mode: __mode_t,
    ) -> ::core::ffi::c_int;
    unsafe fn __errno_location() -> *mut ::core::ffi::c_int;
    unsafe fn fcntl(
        __fd: ::core::ffi::c_int,
        __cmd: ::core::ffi::c_int,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn nl_langinfo(__item: nl_item) -> *mut ::core::ffi::c_char;
    unsafe fn setlocale(
        __category: ::core::ffi::c_int,
        __locale: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn getpwuid(__uid: __uid_t) -> *mut passwd;
    unsafe fn access(
        __name: *const ::core::ffi::c_char,
        __type: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn getcwd(
        __buf: *mut ::core::ffi::c_char,
        __size: size_t,
    ) -> *mut ::core::ffi::c_char;
    static mut environ: *mut *mut ::core::ffi::c_char;
    unsafe fn getuid() -> __uid_t;
    unsafe fn exit(__status: ::core::ffi::c_int) -> !;
    unsafe fn getenv(__name: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn realpath(
        __name: *const ::core::ffi::c_char,
        __resolved: *mut ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn strcmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn strncmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
        __n: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn strchr(
        __s: *const ::core::ffi::c_char,
        __c: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn strrchr(
        __s: *const ::core::ffi::c_char,
        __c: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn strcspn(
        __s: *const ::core::ffi::c_char,
        __reject: *const ::core::ffi::c_char,
    ) -> usize;
    unsafe fn strstr(
        __haystack: *const ::core::ffi::c_char,
        __needle: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn strcasestr(
        __haystack: *const ::core::ffi::c_char,
        __needle: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn strerror(__errnum: ::core::ffi::c_int) -> *mut ::core::ffi::c_char;
    unsafe fn strcasecmp(
        __s1: *const ::core::ffi::c_char,
        __s2: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn strsep(
        __stringp: *mut *mut ::core::ffi::c_char,
        __delim: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn tzset();
    unsafe fn clock_gettime(
        __clock_id: clockid_t,
        __tp: *mut timespec,
    ) -> ::core::ffi::c_int;
    static mut stdout: *mut FILE;
    static mut stderr: *mut FILE;
    unsafe fn fprintf(
        __stream: *mut FILE,
        __format: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn printf(__format: *const ::core::ffi::c_char, ...) -> ::core::ffi::c_int;
    unsafe fn free(__ptr: *mut ::core::ffi::c_void);
    unsafe fn err(_: ::core::ffi::c_int, _: *const ::core::ffi::c_char, ...);
    unsafe fn errx(_: ::core::ffi::c_int, _: *const ::core::ffi::c_char, ...);
    unsafe fn getprogname() -> *const ::core::ffi::c_char;
    unsafe fn getptmfd() -> ::core::ffi::c_int;
    static mut BSDoptind: ::core::ffi::c_int;
    static mut BSDoptarg: *mut ::core::ffi::c_char;
    unsafe fn BSDgetopt(
        _: ::core::ffi::c_int,
        _: *const *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xstrndup(
        _: *const ::core::ffi::c_char,
        _: size_t,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut cfg_files: *mut *mut ::core::ffi::c_char;
    static mut cfg_nfiles: u_int;
    static mut cfg_quiet: ::core::ffi::c_int;
    unsafe fn options_create(_: *mut options) -> *mut options;
    unsafe fn options_default(
        _: *mut options,
        _: *const options_table_entry,
    ) -> *mut options_entry;
    unsafe fn options_set_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    ) -> *mut options_entry;
    unsafe fn options_set_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_longlong,
    ) -> *mut options_entry;
    static options_table: [options_table_entry; 0];
    unsafe fn environ_create() -> *mut environ;
    unsafe fn environ_find(
        _: *mut environ,
        _: *const ::core::ffi::c_char,
    ) -> *mut environ_entry;
    unsafe fn environ_set(
        _: *mut environ,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn environ_put(
        _: *mut environ,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    );
    unsafe fn tty_parse_features(
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: *mut ::core::ffi::c_int,
        _: *mut ::core::ffi::c_int,
    );
    unsafe fn client_main(
        _: *mut event_base,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: uint64_t,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn utf8_isvalid(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn utf8_stravis(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> size_t;
    unsafe fn osdep_event_init() -> *mut event_base;
    unsafe fn log_add_level();
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub type __u_int = ::core::ffi::c_uint;
pub type __uint64_t = u64;
pub type __dev_t = ::core::ffi::c_ulong;
pub type __uid_t = ::core::ffi::c_uint;
pub type __gid_t = ::core::ffi::c_uint;
pub type __ino_t = ::core::ffi::c_ulong;
pub type __mode_t = ::core::ffi::c_uint;
pub type __nlink_t = ::core::ffi::c_ulong;
pub type __off_t = ::core::ffi::c_long;
pub type __off64_t = ::core::ffi::c_long;
pub type __time_t = ::core::ffi::c_long;
pub type __suseconds_t = ::core::ffi::c_long;
pub type __clockid_t = ::core::ffi::c_int;
pub type __blksize_t = ::core::ffi::c_long;
pub type __blkcnt_t = ::core::ffi::c_long;
pub type __syscall_slong_t = ::core::ffi::c_long;
pub type u_int = __u_int;
pub type uid_t = __uid_t;
pub type clockid_t = __clockid_t;
pub type size_t = usize;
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
pub type nl_item = ::core::ffi::c_int;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed {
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
pub struct passwd {
    pub pw_name: *mut ::core::ffi::c_char,
    pub pw_passwd: *mut ::core::ffi::c_char,
    pub pw_uid: __uid_t,
    pub pw_gid: __gid_t,
    pub pw_gecos: *mut ::core::ffi::c_char,
    pub pw_dir: *mut ::core::ffi::c_char,
    pub pw_shell: *mut ::core::ffi::c_char,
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
pub type uint64_t = u64;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct environ_entry {
    pub name: *mut ::core::ffi::c_char,
    pub value: *mut ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_0,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_0 {
    pub rbe_left: *mut environ_entry,
    pub rbe_right: *mut environ_entry,
    pub rbe_parent: *mut environ_entry,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct options_table_type(pub ::core::ffi::c_uint);
impl options_table_type {
    pub const OPTIONS_TABLE_STRING: Self = Self(0);
    pub const OPTIONS_TABLE_NUMBER: Self = Self(1);
    pub const OPTIONS_TABLE_KEY: Self = Self(2);
    pub const OPTIONS_TABLE_COLOUR: Self = Self(3);
    pub const OPTIONS_TABLE_FLAG: Self = Self(4);
    pub const OPTIONS_TABLE_CHOICE: Self = Self(5);
    pub const OPTIONS_TABLE_COMMAND: Self = Self(6);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_table_entry {
    pub name: *const ::core::ffi::c_char,
    pub alternative_name: *const ::core::ffi::c_char,
    pub r#type: options_table_type,
    pub scope: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
    pub minimum: u_int,
    pub maximum: u_int,
    pub choices: *mut *const ::core::ffi::c_char,
    pub default_str: *const ::core::ffi::c_char,
    pub default_num: ::core::ffi::c_longlong,
    pub default_arr: *mut *const ::core::ffi::c_char,
    pub separator: *const ::core::ffi::c_char,
    pub pattern: *const ::core::ffi::c_char,
    pub text: *const ::core::ffi::c_char,
    pub unit: *const ::core::ffi::c_char,
}
pub const __S_IFMT: ::core::ffi::c_int = 0o170000 as ::core::ffi::c_int;
pub const __S_IREAD: ::core::ffi::c_int = 0o400 as ::core::ffi::c_int;
pub const __S_IWRITE: ::core::ffi::c_int = 0o200 as ::core::ffi::c_int;
pub const __S_IEXEC: ::core::ffi::c_int = 0o100 as ::core::ffi::c_int;
pub const EEXIST: ::core::ffi::c_int = 17 as ::core::ffi::c_int;
pub const __LC_CTYPE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const __LC_TIME: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const O_NONBLOCK: ::core::ffi::c_int = 0o4000 as ::core::ffi::c_int;
pub const F_GETFL: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const F_SETFL: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const S_IRWXU: ::core::ffi::c_int = __S_IREAD | __S_IWRITE | __S_IEXEC;
pub const LC_CTYPE: ::core::ffi::c_int = __LC_CTYPE;
pub const LC_TIME: ::core::ffi::c_int = __LC_TIME;
pub const X_OK: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const CLOCK_REALTIME: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const CLOCK_MONOTONIC: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const _PATH_BSHELL: [::core::ffi::c_char; 8] = unsafe {
    ::core::mem::transmute::<[u8; 8], [::core::ffi::c_char; 8]>(*b"/bin/sh\0")
};
pub const VIS_OCTAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const VIS_CSTYLE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const VIS_TAB: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const VIS_NL: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TMUX_SOCK: [::core::ffi::c_char; 19] = unsafe {
    ::core::mem::transmute::<
        [u8; 19],
        [::core::ffi::c_char; 19],
    >(*b"$TMUX_TMPDIR:/tmp/\0")
};
pub const TMUX_SOCK_PERM: ::core::ffi::c_int = 7 as ::core::ffi::c_int;
pub const MODEKEY_EMACS: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const MODEKEY_VI: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const CLIENT_LOGIN: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_NOSTARTSERVER: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_CONTROLCONTROL: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const CLIENT_DEFAULTSOCKET: ::core::ffi::c_int = 0x8000000 as ::core::ffi::c_int;
pub const CLIENT_NOFORK: ::core::ffi::c_int = 0x40000000 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_SERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_SESSION: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_WINDOW: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut global_options: *mut options = ::core::ptr::null_mut::<options>();
#[unsafe(no_mangle)]
pub static mut global_s_options: *mut options = ::core::ptr::null_mut::<options>();
#[unsafe(no_mangle)]
pub static mut global_w_options: *mut options = ::core::ptr::null_mut::<options>();
#[unsafe(no_mangle)]
pub static mut global_environ: *mut environ = ::core::ptr::null_mut::<environ>();
#[unsafe(no_mangle)]
pub static mut start_time: timeval = timeval { tv_sec: 0, tv_usec: 0 };
#[unsafe(no_mangle)]
pub static mut socket_path: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
#[unsafe(no_mangle)]
pub static mut ptm_fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut shell_command: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
unsafe extern "C" fn usage(mut status: ::core::ffi::c_int) -> ! {
    fprintf(
        if status != 0 { stderr } else { stdout },
        b"usage: %s [-2CDhlNuVv] [-c shell-command] [-f file] [-L socket-name]\n            [-S socket-path] [-T features] [command [flags]]\n\0"
            .as_ptr() as *const ::core::ffi::c_char,
        getprogname(),
    );
    exit(status);
}
unsafe extern "C" fn getshell() -> *const ::core::ffi::c_char {
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    let mut shell: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    shell = getenv(b"SHELL\0".as_ptr() as *const ::core::ffi::c_char);
    if checkshell(shell) != 0 {
        return shell;
    }
    pw = getpwuid(getuid());
    if !pw.is_null() && checkshell((*pw).pw_shell) != 0 {
        return (*pw).pw_shell;
    }
    return _PATH_BSHELL.as_ptr() as *const ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn checkshell(
    mut shell: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    if shell.is_null() || *shell as ::core::ffi::c_int != '/' as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if areshell(shell) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if access(shell, X_OK) != 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn areshell(
    mut shell: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut progname: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut ptr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    ptr = strrchr(shell, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
    if !ptr.is_null() {
        ptr = ptr.offset(1);
    } else {
        ptr = shell;
    }
    progname = getprogname();
    if *progname as ::core::ffi::c_int == '-' as ::core::ffi::c_int {
        progname = progname.offset(1);
    }
    if strcmp(ptr, progname) == 0 as ::core::ffi::c_int {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn expand_path(
    mut path: *const ::core::ffi::c_char,
    mut home: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut value: *mut environ_entry = ::core::ptr::null_mut::<environ_entry>();
    if strncmp(path, b"~/\0".as_ptr() as *const ::core::ffi::c_char, 2 as size_t)
        == 0 as ::core::ffi::c_int
    {
        if home.is_null() {
            return ::core::ptr::null_mut::<::core::ffi::c_char>();
        }
        xasprintf(
            &raw mut expanded,
            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            home,
            path.offset(1 as ::core::ffi::c_int as isize),
        );
        return expanded;
    }
    if *path as ::core::ffi::c_int == '$' as ::core::ffi::c_int {
        end = strchr(path, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
        if end.is_null() {
            name = xstrdup(path.offset(1 as ::core::ffi::c_int as isize));
        } else {
            name = xstrndup(
                path.offset(1 as ::core::ffi::c_int as isize),
                (end.offset_from(path) - 1isize) as size_t,
            );
        }
        value = environ_find(global_environ, name);
        free(name as *mut ::core::ffi::c_void);
        if value.is_null() {
            return ::core::ptr::null_mut::<::core::ffi::c_char>();
        }
        if end.is_null() {
            end = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        xasprintf(
            &raw mut expanded,
            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*value).value,
            end,
        );
        return expanded;
    }
    return xstrdup(path);
}
unsafe extern "C" fn expand_paths(
    mut s: *const ::core::ffi::c_char,
    mut paths: *mut *mut *mut ::core::ffi::c_char,
    mut n: *mut u_int,
    mut no_realpath: ::core::ffi::c_int,
) {
    let mut home: *const ::core::ffi::c_char = find_home();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut next: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut resolved: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut i: u_int = 0;
    *paths = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    *n = 0 as u_int;
    tmp = xstrdup(s);
    copy = tmp;
    loop {
        next = strsep(&raw mut tmp, b":\0".as_ptr() as *const ::core::ffi::c_char);
        if next.is_null() {
            break;
        }
        expanded = expand_path(next, home);
        if expanded.is_null() {
            log_debug(
                b"%s: invalid path: %s\0".as_ptr() as *const ::core::ffi::c_char,
                b"expand_paths\0".as_ptr() as *const ::core::ffi::c_char,
                next,
            );
        } else {
            if no_realpath != 0 {
                path = expanded;
            } else if realpath(expanded, &raw mut resolved as *mut ::core::ffi::c_char)
                .is_null()
            {
                log_debug(
                    b"%s: realpath(\"%s\") failed: %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    b"expand_paths\0".as_ptr() as *const ::core::ffi::c_char,
                    expanded,
                    strerror(*__errno_location()),
                );
                free(expanded as *mut ::core::ffi::c_void);
                continue;
            } else {
                path = xstrdup(&raw mut resolved as *mut ::core::ffi::c_char);
                free(expanded as *mut ::core::ffi::c_void);
            }
            i = 0 as u_int;
            while i < *n {
                if strcmp(path, *(*paths).offset(i as isize)) == 0 as ::core::ffi::c_int
                {
                    break;
                }
                i = i.wrapping_add(1);
            }
            if i != *n {
                log_debug(
                    b"%s: duplicate path: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    b"expand_paths\0".as_ptr() as *const ::core::ffi::c_char,
                    path,
                );
                free(path as *mut ::core::ffi::c_void);
            } else {
                *paths = xreallocarray(
                    *paths as *mut ::core::ffi::c_void,
                    (*n).wrapping_add(1 as u_int) as size_t,
                    ::core::mem::size_of::<*mut *mut ::core::ffi::c_char>(),
                ) as *mut *mut ::core::ffi::c_char;
                let c2rust_fresh0 = *n;
                *n = (*n).wrapping_add(1);
                *(*paths).offset(c2rust_fresh0 as isize) = path;
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn make_label(
    mut label: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut paths: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut base: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut i: u_int = 0;
    let mut n: u_int = 0;
    let mut sb: stat = stat {
        st_dev: 0,
        st_ino: 0,
        st_nlink: 0,
        st_mode: 0,
        st_uid: 0,
        st_gid: 0,
        __pad0: 0,
        st_rdev: 0,
        st_size: 0,
        st_blksize: 0,
        st_blocks: 0,
        st_atim: timespec { tv_sec: 0, tv_nsec: 0 },
        st_mtim: timespec { tv_sec: 0, tv_nsec: 0 },
        st_ctim: timespec { tv_sec: 0, tv_nsec: 0 },
        __glibc_reserved: [0; 3],
    };
    let mut uid: uid_t = 0;
    *cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if label.is_null() {
        label = b"default\0".as_ptr() as *const ::core::ffi::c_char;
    }
    uid = getuid() as uid_t;
    expand_paths(
        TMUX_SOCK.as_ptr(),
        &raw mut paths,
        &raw mut n,
        0 as ::core::ffi::c_int,
    );
    if n == 0 as u_int {
        xasprintf(
            cause,
            b"no suitable socket path\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    path = *paths.offset(0isize);
    i = 1 as u_int;
    while i < n {
        free(*paths.offset(i as isize) as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    free(paths as *mut ::core::ffi::c_void);
    xasprintf(
        &raw mut base,
        b"%s/tmux-%ld\0".as_ptr() as *const ::core::ffi::c_char,
        path,
        uid as ::core::ffi::c_long,
    );
    free(path as *mut ::core::ffi::c_void);
    if mkdir(base, S_IRWXU as __mode_t) != 0 as ::core::ffi::c_int
        && *__errno_location() != EEXIST
    {
        xasprintf(
            cause,
            b"couldn't create directory %s (%s)\0".as_ptr()
                as *const ::core::ffi::c_char,
            base,
            strerror(*__errno_location()),
        );
    } else if lstat(base, &raw mut sb) != 0 as ::core::ffi::c_int {
        xasprintf(
            cause,
            b"couldn't read directory %s (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            base,
            strerror(*__errno_location()),
        );
    } else if !(sb.st_mode & __S_IFMT as __mode_t == 0o40000 as __mode_t) {
        xasprintf(
            cause,
            b"%s is not a directory\0".as_ptr() as *const ::core::ffi::c_char,
            base,
        );
    } else if sb.st_uid != uid
        || sb.st_mode & TMUX_SOCK_PERM as __mode_t != 0 as __mode_t
    {
        xasprintf(
            cause,
            b"directory %s has unsafe permissions\0".as_ptr()
                as *const ::core::ffi::c_char,
            base,
        );
    } else {
        xasprintf(
            &raw mut path,
            b"%s/%s\0".as_ptr() as *const ::core::ffi::c_char,
            base,
            label,
        );
        free(base as *mut ::core::ffi::c_void);
        return path;
    }
    free(base as *mut ::core::ffi::c_void);
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shell_argv0(
    mut shell: *const ::core::ffi::c_char,
    mut is_login: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut slash: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut argv0: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    slash = strrchr(shell, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
    if !slash.is_null()
        && *slash.offset(1isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        name = slash.offset(1 as ::core::ffi::c_int as isize);
    } else {
        name = shell;
    }
    if is_login != 0 {
        xasprintf(&raw mut argv0, b"-%s\0".as_ptr() as *const ::core::ffi::c_char, name);
    } else {
        xasprintf(&raw mut argv0, b"%s\0".as_ptr() as *const ::core::ffi::c_char, name);
    }
    return argv0;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setblocking(
    mut fd: ::core::ffi::c_int,
    mut state: ::core::ffi::c_int,
) {
    let mut mode: ::core::ffi::c_int = 0;
    mode = fcntl(fd, F_GETFL);
    if mode != -1 as ::core::ffi::c_int {
        if state == 0 {
            mode |= O_NONBLOCK;
        } else {
            mode &= !O_NONBLOCK;
        }
        fcntl(fd, F_SETFL, mode);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn get_timer() -> uint64_t {
    let mut ts: timespec = timespec { tv_sec: 0, tv_nsec: 0 };
    if clock_gettime(CLOCK_MONOTONIC, &raw mut ts) != 0 as ::core::ffi::c_int {
        clock_gettime(CLOCK_REALTIME, &raw mut ts);
    }
    return (ts.tv_sec as ::core::ffi::c_ulonglong)
        .wrapping_mul(1000 as ::core::ffi::c_ulonglong)
        .wrapping_add(
            (ts.tv_nsec as ::core::ffi::c_ulonglong)
                .wrapping_div(1000000 as ::core::ffi::c_ulonglong),
        ) as uint64_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clean_name(
    mut name: *const ::core::ffi::c_char,
    mut untrusted: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut new_name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if utf8_isvalid(name) == 0 {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    copy = xstrdup(name);
    cp = copy;
    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if untrusted != 0
            && *cp.offset(0isize) as ::core::ffi::c_int == '#' as ::core::ffi::c_int
            && *cp.offset(1isize) as ::core::ffi::c_int == '(' as ::core::ffi::c_int
        {
            *cp = '_' as ::core::ffi::c_char;
        }
        cp = cp.offset(1);
    }
    utf8_stravis(&raw mut new_name, copy, VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL);
    free(copy as *mut ::core::ffi::c_void);
    return new_name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn check_name(
    mut name: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    if utf8_isvalid(name) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sig2name(
    mut signo: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 11] = [0; 11];
    xsnprintf(
        &raw mut s as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 11]>(),
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        signo,
    );
    return &raw mut s as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn find_cwd() -> *const ::core::ffi::c_char {
    let mut resolved1: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut resolved2: [::core::ffi::c_char; 4096] = [0; 4096];
    static mut cwd: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut pwd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if getcwd(
            &raw mut cwd as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 4096]>(),
        )
        .is_null()
    {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    pwd = getenv(b"PWD\0".as_ptr() as *const ::core::ffi::c_char);
    if pwd.is_null() || *pwd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if realpath(pwd, &raw mut resolved1 as *mut ::core::ffi::c_char).is_null() {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if realpath(
            &raw mut cwd as *mut ::core::ffi::c_char,
            &raw mut resolved2 as *mut ::core::ffi::c_char,
        )
        .is_null()
    {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    if strcmp(
        &raw mut resolved1 as *mut ::core::ffi::c_char,
        &raw mut resolved2 as *mut ::core::ffi::c_char,
    ) != 0 as ::core::ffi::c_int
    {
        return &raw mut cwd as *mut ::core::ffi::c_char;
    }
    return pwd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn find_home() -> *const ::core::ffi::c_char {
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    static mut home: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    if !home.is_null() {
        return home;
    }
    home = getenv(b"HOME\0".as_ptr() as *const ::core::ffi::c_char);
    if home.is_null() || *home as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        pw = getpwuid(getuid());
        if !pw.is_null() {
            home = xstrdup((*pw).pw_dir);
        } else {
            home = ::core::ptr::null::<::core::ffi::c_char>();
        }
    }
    return home;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getversion() -> *const ::core::ffi::c_char {
    return TMUX_VERSION.as_ptr() as *const ::core::ffi::c_char;
}
unsafe fn main_0(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut label: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut var: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cwd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut opt: ::core::ffi::c_int = 0;
    let mut keys: ::core::ffi::c_int = 0;
    let mut feat: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut fflag: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut flags: uint64_t = 0 as uint64_t;
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut i: u_int = 0;
    if setlocale(LC_CTYPE, b"en_US.UTF-8\0".as_ptr() as *const ::core::ffi::c_char)
        .is_null()
        && setlocale(LC_CTYPE, b"C.UTF-8\0".as_ptr() as *const ::core::ffi::c_char)
            .is_null()
    {
        if setlocale(LC_CTYPE, b"\0".as_ptr() as *const ::core::ffi::c_char).is_null() {
            errx(
                1 as ::core::ffi::c_int,
                b"invalid LC_ALL, LC_CTYPE or LANG\0".as_ptr()
                    as *const ::core::ffi::c_char,
            );
        }
        s = nl_langinfo(C2Rust_Unnamed::CODESET.0 as nl_item);
        if strcasecmp(s, b"UTF-8\0".as_ptr() as *const ::core::ffi::c_char)
            != 0 as ::core::ffi::c_int
            && strcasecmp(s, b"UTF8\0".as_ptr() as *const ::core::ffi::c_char)
                != 0 as ::core::ffi::c_int
        {
            errx(
                1 as ::core::ffi::c_int,
                b"need UTF-8 locale (LC_CTYPE) but have %s\0".as_ptr()
                    as *const ::core::ffi::c_char,
                s,
            );
        }
    }
    setlocale(LC_TIME, b"\0".as_ptr() as *const ::core::ffi::c_char);
    tzset();
    if **argv as ::core::ffi::c_int == '-' as ::core::ffi::c_int {
        flags = CLIENT_LOGIN as uint64_t;
    }
    global_environ = environ_create();
    var = environ;
    while !(*var).is_null() {
        environ_put(global_environ, *var, 0 as ::core::ffi::c_int);
        var = var.offset(1);
    }
    cwd = find_cwd();
    if !cwd.is_null() {
        environ_set(
            global_environ,
            b"PWD\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            cwd,
        );
    }
    expand_paths(
        TMUX_CONF.as_ptr(),
        &raw mut cfg_files,
        &raw mut cfg_nfiles,
        1 as ::core::ffi::c_int,
    );
    loop {
        opt = BSDgetopt(
            argc,
            argv,
            b"2c:CDdf:hlL:NqS:T:uUvV\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if opt == -1 as ::core::ffi::c_int {
            break;
        }
        match opt {
            50 => {
                tty_parse_features(
                    b"256\0".as_ptr() as *const ::core::ffi::c_char,
                    b":,\0".as_ptr() as *const ::core::ffi::c_char,
                    &raw mut feat,
                    ::core::ptr::null_mut::<::core::ffi::c_int>(),
                );
            }
            99 => {
                shell_command = BSDoptarg;
            }
            68 => {
                flags |= CLIENT_NOFORK as uint64_t;
            }
            67 => {
                if flags & CLIENT_CONTROL as uint64_t != 0 {
                    flags |= CLIENT_CONTROLCONTROL as uint64_t;
                } else {
                    flags |= CLIENT_CONTROL as uint64_t;
                }
            }
            102 => {
                if fflag == 0 {
                    fflag = 1 as ::core::ffi::c_int;
                    i = 0 as u_int;
                    while i < cfg_nfiles {
                        free(*cfg_files.offset(i as isize) as *mut ::core::ffi::c_void);
                        i = i.wrapping_add(1);
                    }
                    cfg_nfiles = 0 as u_int;
                }
                cfg_files = xreallocarray(
                    cfg_files as *mut ::core::ffi::c_void,
                    cfg_nfiles.wrapping_add(1 as u_int) as size_t,
                    ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
                ) as *mut *mut ::core::ffi::c_char;
                let c2rust_fresh1 = cfg_nfiles;
                cfg_nfiles = cfg_nfiles.wrapping_add(1);
                *cfg_files.offset(c2rust_fresh1 as isize) = xstrdup(BSDoptarg);
                cfg_quiet = 0 as ::core::ffi::c_int;
            }
            104 => {
                usage(0 as ::core::ffi::c_int);
            }
            86 => {
                printf(
                    b"tmux %s\n\0".as_ptr() as *const ::core::ffi::c_char,
                    getversion(),
                );
                exit(0 as ::core::ffi::c_int);
            }
            108 => {
                flags |= CLIENT_LOGIN as uint64_t;
            }
            76 => {
                free(label as *mut ::core::ffi::c_void);
                label = xstrdup(BSDoptarg);
            }
            78 => {
                flags |= CLIENT_NOSTARTSERVER as uint64_t;
            }
            113 => {}
            83 => {
                free(path as *mut ::core::ffi::c_void);
                path = xstrdup(BSDoptarg);
            }
            84 => {
                tty_parse_features(
                    BSDoptarg,
                    b":,\0".as_ptr() as *const ::core::ffi::c_char,
                    &raw mut feat,
                    ::core::ptr::null_mut::<::core::ffi::c_int>(),
                );
            }
            117 => {
                flags |= CLIENT_UTF8 as uint64_t;
            }
            118 => {
                log_add_level();
            }
            _ => {
                usage(1 as ::core::ffi::c_int);
            }
        }
    }
    argc -= BSDoptind;
    argv = argv.offset(BSDoptind as isize);
    if !shell_command.is_null() && argc != 0 as ::core::ffi::c_int {
        usage(1 as ::core::ffi::c_int);
    }
    if flags & CLIENT_NOFORK as uint64_t != 0 && argc != 0 as ::core::ffi::c_int {
        usage(1 as ::core::ffi::c_int);
    }
    ptm_fd = getptmfd();
    if ptm_fd == -1 as ::core::ffi::c_int {
        err(
            1 as ::core::ffi::c_int,
            b"getptmfd\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if 0 as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        err(1 as ::core::ffi::c_int, b"pledge\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if !getenv(b"TMUX\0".as_ptr() as *const ::core::ffi::c_char).is_null() {
        flags |= CLIENT_UTF8 as uint64_t;
    } else {
        s = getenv(b"LC_ALL\0".as_ptr() as *const ::core::ffi::c_char);
        if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            s = getenv(b"LC_CTYPE\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            s = getenv(b"LANG\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if s.is_null() || *s as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            s = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        if !strcasestr(s, b"UTF-8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
            || !strcasestr(s, b"UTF8\0".as_ptr() as *const ::core::ffi::c_char).is_null()
        {
            flags |= CLIENT_UTF8 as uint64_t;
        }
    }
    global_options = options_create(::core::ptr::null_mut::<options>());
    global_s_options = options_create(::core::ptr::null_mut::<options>());
    global_w_options = options_create(::core::ptr::null_mut::<options>());
    oe = &raw const options_table as *const options_table_entry;
    while !(*oe).name.is_null() {
        if (*oe).scope & OPTIONS_TABLE_SERVER != 0 {
            options_default(global_options, oe);
        }
        if (*oe).scope & OPTIONS_TABLE_SESSION != 0 {
            options_default(global_s_options, oe);
        }
        if (*oe).scope & OPTIONS_TABLE_WINDOW != 0 {
            options_default(global_w_options, oe);
        }
        oe = oe.offset(1);
    }
    options_set_string(
        global_s_options,
        b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        getshell(),
    );
    s = getenv(b"VISUAL\0".as_ptr() as *const ::core::ffi::c_char);
    if !s.is_null()
        || {
            s = getenv(b"EDITOR\0".as_ptr() as *const ::core::ffi::c_char);
            !s.is_null()
        }
    {
        options_set_string(
            global_options,
            b"editor\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            s,
        );
        if !(strrchr(s, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char)
            .is_null()
        {
            s = (strrchr(s, '/' as ::core::ffi::c_int) as *const ::core::ffi::c_char)
                .offset(1 as ::core::ffi::c_int as isize);
        }
        if !(strstr(s, b"vi\0".as_ptr() as *const ::core::ffi::c_char)
            as *const ::core::ffi::c_char)
            .is_null()
        {
            keys = MODEKEY_VI;
        } else {
            keys = MODEKEY_EMACS;
        }
        options_set_number(
            global_s_options,
            b"status-keys\0".as_ptr() as *const ::core::ffi::c_char,
            keys as ::core::ffi::c_longlong,
        );
        options_set_number(
            global_w_options,
            b"mode-keys\0".as_ptr() as *const ::core::ffi::c_char,
            keys as ::core::ffi::c_longlong,
        );
    }
    if path.is_null() && label.is_null() {
        s = getenv(b"TMUX\0".as_ptr() as *const ::core::ffi::c_char);
        if !s.is_null() && *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            && *s as ::core::ffi::c_int != ',' as ::core::ffi::c_int
        {
            path = xstrdup(s);
            *path
                .offset(
                    strcspn(path, b",\0".as_ptr() as *const ::core::ffi::c_char) as isize,
                ) = '\0' as ::core::ffi::c_char;
        }
    }
    if path.is_null() {
        path = make_label(label, &raw mut cause);
        if path.is_null() {
            if !cause.is_null() {
                fprintf(stderr, b"%s\n\0".as_ptr() as *const ::core::ffi::c_char, cause);
                free(cause as *mut ::core::ffi::c_void);
            }
            exit(1 as ::core::ffi::c_int);
        }
        flags |= CLIENT_DEFAULTSOCKET as uint64_t;
    }
    socket_path = path;
    free(label as *mut ::core::ffi::c_void);
    exit(client_main(osdep_event_init(), argc, argv, flags, feat));
}
pub const TMUX_VERSION: [::core::ffi::c_char; 9] = unsafe {
    ::core::mem::transmute::<[u8; 9], [::core::ffi::c_char; 9]>(*b"next-3.9\0")
};
pub const TMUX_CONF: [::core::ffi::c_char; 85] = unsafe {
    ::core::mem::transmute::<
        [u8; 85],
        [::core::ffi::c_char; 85],
    >(
        *b"/etc/tmux.conf:~/.tmux.conf:$XDG_CONFIG_HOME/tmux/tmux.conf:~/.config/tmux/tmux.conf\0",
    )
};
pub fn main() {
    use ::std::os::unix::ffi::OsStringExt;

    let mut args_strings: Vec<Vec<u8>> = ::std::env::args_os()
        .map(|arg| {
            ::std::ffi::CString::new(arg.into_vec())
                .expect("Failed to convert argument into CString.")
                .into_bytes_with_nul()
        })
        .collect();
    let mut args_ptrs: Vec<*mut ::core::ffi::c_char> = args_strings
        .iter_mut()
        .map(|arg| arg.as_mut_ptr() as *mut ::core::ffi::c_char)
        .chain(::core::iter::once(::core::ptr::null_mut()))
        .collect();
    unsafe {
        ::std::process::exit(
            main_0(
                (args_ptrs.len() - 1) as ::core::ffi::c_int,
                args_ptrs.as_mut_ptr() as *mut *mut ::core::ffi::c_char,
            ) as i32,
        )
    }
}
