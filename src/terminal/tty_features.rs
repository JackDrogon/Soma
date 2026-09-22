pub use crate::app::server_client::client;
pub use crate::terminal::tty::tty_term;
use crate::terminal::tty_term::{tty_term_apply, tty_term_has_name};

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
use crate::platform::libc_bindings::{free, strcasecmp, strcmp, strcspn, strlcat, strlen, strsep};
pub use crate::platform::libc_bindings::{size_t, u_int, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_feature {
    pub name: *const ::core::ffi::c_char,
    pub capabilities: *const *const ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub name: *const ::core::ffi::c_char,
    pub version: u_int,
    pub features: *const ::core::ffi::c_char,
}
pub const TERM_256COLOURS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TERM_DECSLRM: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const TERM_DECFRA: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const TERM_RGBCOLOURS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const TERM_SIXEL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
static mut tty_feature_title_capabilities: [*const ::core::ffi::c_char; 3] = [
    b"tsl=\\E]0;\0".as_ptr() as *const ::core::ffi::c_char,
    b"fsl=\\a\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_title: tty_feature = tty_feature {
    name: b"title\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_title_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_osc7_capabilities: [*const ::core::ffi::c_char; 3] = [
    b"Swd=\\E]7;\0".as_ptr() as *const ::core::ffi::c_char,
    b"fsl=\\a\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_osc7: tty_feature = tty_feature {
    name: b"osc7\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_osc7_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_mouse_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"kmous=\\E[M\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_mouse: tty_feature = tty_feature {
    name: b"mouse\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_mouse_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_clipboard_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"Ms=\\E]52;%p1%s;%p2%s\\a\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_clipboard: tty_feature = tty_feature {
    name: b"clipboard\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_clipboard_capabilities
        as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_hyperlinks_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"Hls=\\E]8;%?%p1%l%tid=%p1%s%;;%p2%s\\E\\\\\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_hyperlinks: tty_feature = tty_feature {
    name: b"hyperlinks\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_hyperlinks_capabilities as *mut *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_rgb_capabilities: [*const ::core::ffi::c_char; 6] = [
    b"AX\0".as_ptr() as *const ::core::ffi::c_char,
    b"setrgbf=\\E[38;2;%p1%d;%p2%d;%p3%dm\0".as_ptr() as *const ::core::ffi::c_char,
    b"setrgbb=\\E[48;2;%p1%d;%p2%d;%p3%dm\0".as_ptr() as *const ::core::ffi::c_char,
    b"setab=\\E[%?%p1%{8}%<%t4%p1%d%e%p1%{16}%<%t10%p1%{8}%-%d%e48;5;%p1%d%;m\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"setaf=\\E[%?%p1%{8}%<%t3%p1%d%e%p1%{16}%<%t9%p1%{8}%-%d%e38;5;%p1%d%;m\0".as_ptr()
        as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_rgb: tty_feature = tty_feature {
    name: b"RGB\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_rgb_capabilities as *const *const ::core::ffi::c_char,
    flags: TERM_256COLOURS | TERM_RGBCOLOURS,
};
static mut tty_feature_256_capabilities: [*const ::core::ffi::c_char; 4] = [
    b"AX\0".as_ptr() as *const ::core::ffi::c_char,
    b"setab=\\E[%?%p1%{8}%<%t4%p1%d%e%p1%{16}%<%t10%p1%{8}%-%d%e48;5;%p1%d%;m\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"setaf=\\E[%?%p1%{8}%<%t3%p1%d%e%p1%{16}%<%t9%p1%{8}%-%d%e38;5;%p1%d%;m\0".as_ptr()
        as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_256: tty_feature = tty_feature {
    name: b"256\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_256_capabilities as *const *const ::core::ffi::c_char,
    flags: TERM_256COLOURS,
};
static mut tty_feature_overline_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"Smol=\\E[53m\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_overline: tty_feature = tty_feature {
    name: b"overline\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_overline_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_usstyle_capabilities: [*const ::core::ffi::c_char; 5] = [
    b"Smulx=\\E[4::%p1%dm\0".as_ptr() as *const ::core::ffi::c_char,
    b"Setulc=\\E[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%d%;m\0".as_ptr()
        as *const ::core::ffi::c_char,
    b"Setulc1=\\E[58::5::%p1%dm\0".as_ptr() as *const ::core::ffi::c_char,
    b"ol=\\E[59m\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_usstyle: tty_feature = tty_feature {
    name: b"usstyle\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_usstyle_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_bpaste_capabilities: [*const ::core::ffi::c_char; 3] = [
    b"Enbp=\\E[?2004h\0".as_ptr() as *const ::core::ffi::c_char,
    b"Dsbp=\\E[?2004l\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_bpaste: tty_feature = tty_feature {
    name: b"bpaste\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_bpaste_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_focus_capabilities: [*const ::core::ffi::c_char; 3] = [
    b"Enfcs=\\E[?1004h\0".as_ptr() as *const ::core::ffi::c_char,
    b"Dsfcs=\\E[?1004l\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_focus: tty_feature = tty_feature {
    name: b"focus\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_focus_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_cstyle_capabilities: [*const ::core::ffi::c_char; 3] = [
    b"Ss=\\E[%p1%d q\0".as_ptr() as *const ::core::ffi::c_char,
    b"Se=\\E[2 q\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_cstyle: tty_feature = tty_feature {
    name: b"cstyle\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_cstyle_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_ccolour_capabilities: [*const ::core::ffi::c_char; 3] = [
    b"Cs=\\E]12;%p1%s\\a\0".as_ptr() as *const ::core::ffi::c_char,
    b"Cr=\\E]112\\a\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_ccolour: tty_feature = tty_feature {
    name: b"ccolour\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_ccolour_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_strikethrough_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"smxx=\\E[9m\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_strikethrough: tty_feature = tty_feature {
    name: b"strikethrough\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_strikethrough_capabilities
        as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_sync_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"Sync=\\E[?2026%?%p1%{1}%-%tl%eh%;\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_sync: tty_feature = tty_feature {
    name: b"sync\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_sync_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_extkeys_capabilities: [*const ::core::ffi::c_char; 3] = [
    b"Eneks=\\E[>4;2m\0".as_ptr() as *const ::core::ffi::c_char,
    b"Dseks=\\E[>4m\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_extkeys: tty_feature = tty_feature {
    name: b"extkeys\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_extkeys_capabilities as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_margins_capabilities: [*const ::core::ffi::c_char; 5] = [
    b"Enmg=\\E[?69h\0".as_ptr() as *const ::core::ffi::c_char,
    b"Dsmg=\\E[?69l\0".as_ptr() as *const ::core::ffi::c_char,
    b"Clmg=\\E[s\0".as_ptr() as *const ::core::ffi::c_char,
    b"Cmg=\\E[%i%p1%d;%p2%ds\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_margins: tty_feature = tty_feature {
    name: b"margins\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_margins_capabilities as *const *const ::core::ffi::c_char,
    flags: TERM_DECSLRM,
};
static mut tty_feature_rectfill_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"Rect\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_rectfill: tty_feature = tty_feature {
    name: b"rectfill\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_rectfill_capabilities as *const *const ::core::ffi::c_char,
    flags: TERM_DECFRA,
};
static mut tty_feature_ignorefkeys_capabilities: [*const ::core::ffi::c_char; 65] = [
    b"kf0@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf1@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf2@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf3@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf4@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf5@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf6@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf7@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf8@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf9@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf10@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf11@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf12@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf13@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf14@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf15@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf16@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf17@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf18@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf19@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf20@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf21@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf22@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf23@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf24@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf25@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf26@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf27@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf28@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf29@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf30@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf31@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf32@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf33@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf34@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf35@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf36@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf37@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf38@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf39@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf40@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf41@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf42@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf43@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf44@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf45@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf46@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf47@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf48@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf49@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf50@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf51@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf52@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf53@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf54@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf55@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf56@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf57@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf58@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf59@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf60@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf61@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf62@\0".as_ptr() as *const ::core::ffi::c_char,
    b"kf63@\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_ignorefkeys: tty_feature = tty_feature {
    name: b"ignorefkeys\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_ignorefkeys_capabilities
        as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_sixel_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"Sxl\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_sixel: tty_feature = tty_feature {
    name: b"sixel\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_sixel_capabilities as *const *const ::core::ffi::c_char,
    flags: TERM_SIXEL,
};
static mut tty_feature_progressbar_capabilities: [*const ::core::ffi::c_char; 2] = [
    b"Spb=\\E]9;4;%p1%d;%p2%d\\E\\\\\0".as_ptr() as *const ::core::ffi::c_char,
    ::core::ptr::null::<::core::ffi::c_char>(),
];
static mut tty_feature_progressbar: tty_feature = tty_feature {
    name: b"progressbar\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: &raw const tty_feature_progressbar_capabilities
        as *const *const ::core::ffi::c_char,
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_feature_utf8: tty_feature = tty_feature {
    name: b"utf8\0".as_ptr() as *const ::core::ffi::c_char,
    capabilities: ::core::ptr::null::<*const ::core::ffi::c_char>(),
    flags: 0 as ::core::ffi::c_int,
};
static mut tty_features: [*const tty_feature; 22] = [
    &raw const tty_feature_256,
    &raw const tty_feature_bpaste,
    &raw const tty_feature_ccolour,
    &raw const tty_feature_clipboard,
    &raw const tty_feature_hyperlinks,
    &raw const tty_feature_cstyle,
    &raw const tty_feature_extkeys,
    &raw const tty_feature_focus,
    &raw const tty_feature_ignorefkeys,
    &raw const tty_feature_margins,
    &raw const tty_feature_mouse,
    &raw const tty_feature_osc7,
    &raw const tty_feature_overline,
    &raw const tty_feature_progressbar,
    &raw const tty_feature_rectfill,
    &raw const tty_feature_rgb,
    &raw const tty_feature_sixel,
    &raw const tty_feature_strikethrough,
    &raw const tty_feature_sync,
    &raw const tty_feature_title,
    &raw const tty_feature_usstyle,
    &raw const tty_feature_utf8,
];
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_parse_client_features(
    mut c: *mut client,
    mut s: *const ::core::ffi::c_char,
    mut sep: *const ::core::ffi::c_char,
) {
    tty_parse_features(
        s,
        sep,
        &raw mut (*c).term_features,
        &raw mut (*c).term_nofeatures,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_parse_features(
    mut s: *const ::core::ffi::c_char,
    mut sep: *const ::core::ffi::c_char,
    mut enabled: *mut ::core::ffi::c_int,
    mut disabled: *mut ::core::ffi::c_int,
) {
    let mut tf: *const tty_feature = ::core::ptr::null::<tty_feature>();
    let mut next: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut r#loop: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut remove: ::core::ffi::c_int = 0;
    log_debug(
        b"adding terminal features %s\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    copy = xstrdup(s);
    r#loop = copy;
    loop {
        next = strsep(&raw mut r#loop, sep);
        if next.is_null() {
            break;
        }
        remove = (*next as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            && *next.offset(strlen(next).wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                == '@' as ::core::ffi::c_int) as ::core::ffi::c_int;
        if remove != 0 {
            *next.offset(strlen(next).wrapping_sub(1 as size_t) as isize) =
                '\0' as ::core::ffi::c_char;
        }
        i = 0 as u_int;
        while (i as usize)
            < ::core::mem::size_of::<[*const tty_feature; 22]>()
                .wrapping_div(::core::mem::size_of::<*const tty_feature>())
        {
            tf = tty_features[i as usize];
            if strcasecmp((*tf).name, next) == 0 as ::core::ffi::c_int {
                break;
            }
            i = i.wrapping_add(1);
        }
        if i as usize
            == ::core::mem::size_of::<[*const tty_feature; 22]>()
                .wrapping_div(::core::mem::size_of::<*const tty_feature>())
        {
            log_debug(
                b"unknown terminal feature: %s\0".as_ptr() as *const ::core::ffi::c_char,
                next,
            );
            break;
        } else if remove != 0 {
            log_debug(
                b"removing terminal feature: %s\0".as_ptr() as *const ::core::ffi::c_char,
                (*tf).name,
            );
            *enabled &= !((1 as ::core::ffi::c_int) << i);
            if !disabled.is_null() {
                *disabled |= (1 as ::core::ffi::c_int) << i;
            }
        } else {
            if !disabled.is_null() && *disabled & (1 as ::core::ffi::c_int) << i != 0 {
                continue;
            }
            if !*enabled & (1 as ::core::ffi::c_int) << i != 0 {
                log_debug(
                    b"adding terminal feature: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*tf).name,
                );
                *enabled |= (1 as ::core::ffi::c_int) << i;
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_get_features(
    mut feat: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    let mut tf: *const tty_feature = ::core::ptr::null::<tty_feature>();
    static mut s: [::core::ffi::c_char; 512] = [0; 512];
    let mut i: u_int = 0;
    *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[*const tty_feature; 22]>()
            .wrapping_div(::core::mem::size_of::<*const tty_feature>())
    {
        if !feat & (1 as ::core::ffi::c_int) << i == 0 {
            tf = tty_features[i as usize];
            strlcat(
                &raw mut s as *mut ::core::ffi::c_char,
                (*tf).name,
                ::core::mem::size_of::<[::core::ffi::c_char; 512]>(),
            );
            strlcat(
                &raw mut s as *mut ::core::ffi::c_char,
                b",\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 512]>(),
            );
        }
        i = i.wrapping_add(1);
    }
    if *(&raw mut s as *mut ::core::ffi::c_char) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        s[strlen(&raw mut s as *mut ::core::ffi::c_char).wrapping_sub(1 as size_t)] =
            '\0' as ::core::ffi::c_char;
    }
    return &raw mut s as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_feature_present(
    mut term: *mut tty_term,
    mut name: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut tf: *const tty_feature = ::core::ptr::null::<tty_feature>();
    let mut capability: *const *const ::core::ffi::c_char =
        ::core::ptr::null::<*const ::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if strcmp(name, b"utf8\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        return ((*(*(*term).tty).client).flags & CLIENT_UTF8 as uint64_t != 0 as uint64_t)
            as ::core::ffi::c_int;
    }
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[*const tty_feature; 22]>()
            .wrapping_div(::core::mem::size_of::<*const tty_feature>())
    {
        tf = tty_features[i as usize];
        if strcmp((*tf).name, name) == 0 as ::core::ffi::c_int {
            if (*term).applied_features & (1 as ::core::ffi::c_int) << i != 0 {
                return 1 as ::core::ffi::c_int;
            }
            break;
        } else {
            i = i.wrapping_add(1);
        }
    }
    if tf.is_null()
        || (*tf).capabilities.is_null()
        || strcmp(
            name,
            b"ignorefkeys\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if (*tf).flags != 0 as ::core::ffi::c_int && (*term).flags & (*tf).flags != (*tf).flags {
        return 0 as ::core::ffi::c_int;
    }
    capability = (*tf).capabilities;
    while !(*capability).is_null() {
        copy = xstrdup(*capability);
        *copy.offset(strcspn(copy, b"=\0".as_ptr() as *const ::core::ffi::c_char) as isize) =
            '\0' as ::core::ffi::c_char;
        if tty_term_has_name(term, copy) == 0 {
            free(copy as *mut ::core::ffi::c_void);
            return 0 as ::core::ffi::c_int;
        }
        free(copy as *mut ::core::ffi::c_void);
        capability = capability.offset(1);
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_apply_features(mut term: *mut tty_term) -> ::core::ffi::c_int {
    let mut c: *mut client = (*(*term).tty).client;
    let mut tf: *const tty_feature = ::core::ptr::null::<tty_feature>();
    let mut capability: *const *const ::core::ffi::c_char =
        ::core::ptr::null::<*const ::core::ffi::c_char>();
    let mut feat: ::core::ffi::c_int = 0;
    let mut i: u_int = 0;
    feat = (*c).term_features & !(*c).term_nofeatures;
    if feat == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"applying terminal features: %s\0".as_ptr() as *const ::core::ffi::c_char,
        tty_get_features(feat),
    );
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[*const tty_feature; 22]>()
            .wrapping_div(::core::mem::size_of::<*const tty_feature>())
    {
        if !((*term).applied_features & (1 as ::core::ffi::c_int) << i != 0
            || !feat & (1 as ::core::ffi::c_int) << i != 0)
        {
            tf = tty_features[i as usize];
            log_debug(
                b"applying terminal feature: %s\0".as_ptr() as *const ::core::ffi::c_char,
                (*tf).name,
            );
            if !(*tf).capabilities.is_null() {
                capability = (*tf).capabilities;
                while !(*capability).is_null() {
                    log_debug(
                        b"adding capability: %s\0".as_ptr() as *const ::core::ffi::c_char,
                        *capability,
                    );
                    tty_term_apply(term, *capability, 1 as ::core::ffi::c_int);
                    capability = capability.offset(1);
                }
            }
            (*term).flags |= (*tf).flags;
            if tf == &raw const tty_feature_utf8 {
                (*c).flags |= CLIENT_UTF8 as uint64_t;
            }
        }
        i = i.wrapping_add(1);
    }
    if (*term).applied_features | feat == (*term).applied_features {
        return 0 as ::core::ffi::c_int;
    }
    (*term).applied_features |= feat;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_default_features(
    mut c: *mut client,
    mut name: *const ::core::ffi::c_char,
    mut version: u_int,
) {
    static mut table: [C2Rust_Unnamed_35; 9] = [
        C2Rust_Unnamed_35 {
            name: b"mintty\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,margins,overline,usstyle\0"
                .as_ptr() as *const ::core::ffi::c_char,
        },
        C2Rust_Unnamed_35 {
            name: b"tmux\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,overline,usstyle,hyperlinks,progressbar\0"
                .as_ptr() as *const ::core::ffi::c_char,
        },
        C2Rust_Unnamed_35 {
            name: b"rxvt-unicode\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,bpaste,ccolour,cstyle,mouse,title,ignorefkeys\0".as_ptr()
                as *const ::core::ffi::c_char,
        },
        C2Rust_Unnamed_35 {
            name: b"iTerm2\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,RGB,bpaste,clipboard,mouse,strikethrough,title,cstyle,extkeys,margins,usstyle,sync,osc7,hyperlinks,progressbar\0"
                .as_ptr() as *const ::core::ffi::c_char,
        },
        C2Rust_Unnamed_35 {
            name: b"foot\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,usstyle,sync,osc7,hyperlinks\0"
                .as_ptr() as *const ::core::ffi::c_char,
        },
        C2Rust_Unnamed_35 {
            name: b"WezTerm\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,hyperlinks,usstyle\0"
                .as_ptr() as *const ::core::ffi::c_char,
        },
        C2Rust_Unnamed_35 {
            name: b"ghostty\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus,overline,hyperlinks,osc7,sync,usstyle,progressbar\0"
                .as_ptr() as *const ::core::ffi::c_char,
        },
        C2Rust_Unnamed_35 {
            name: b"Rio\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,focus,overline,hyperlinks,osc7,sync,usstyle,progressbar\0"
                .as_ptr() as *const ::core::ffi::c_char,
        },
        C2Rust_Unnamed_35 {
            name: b"XTerm\0".as_ptr() as *const ::core::ffi::c_char,
            version: 0,
            features: b"256,RGB,bpaste,clipboard,mouse,strikethrough,title,ccolour,cstyle,extkeys,focus\0"
                .as_ptr() as *const ::core::ffi::c_char,
        },
    ];
    let mut i: u_int = 0;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[C2Rust_Unnamed_35; 9]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
    {
        if strcmp(table[i as usize].name, name) == 0 as ::core::ffi::c_int {
            if !(version != 0 as u_int && version < table[i as usize].version) {
                tty_parse_client_features(
                    c,
                    table[i as usize].features,
                    b",\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        i = i.wrapping_add(1);
    }
}
