use crate::app::log::fatal;
pub use crate::app::server_client::client;
use crate::command::arguments::{args_free_value, args_type, args_value};
pub use crate::command::cmd::cmd;
use crate::command::cmd::{
    cmd_list, cmd_list_append, cmd_list_append_all, cmd_list_free, cmd_list_move, cmd_list_new,
    cmd_list_print, cmd_parse,
};
use crate::command::cmd_find::cmd_find_from_client;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_append, cmdq_get_command, cmdq_print_fmt};
use crate::environment::{self as environment, EnvironmentValue, environ};
pub use crate::format::format_tree;
use crate::format::{
    format_create_no_jobs, format_defaults, format_expand, format_free, format_true,
};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
use crate::platform::libc_bindings::{
    __ctype_b_loc, free, getc, getpwnam, getpwuid, getuid, malloc, memcpy, memset, sscanf, strchr,
    strcmp, strlen, ungetc, wctomb,
};
pub use crate::platform::libc_bindings::{
    EOF, FILE, SIZE_MAX, UINT_MAX, passwd, size_t, u_char, u_int, wchar_t,
};
use std::collections::TryReserveError;

pub use crate::command::cmd_queue::cmdq_state;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xrealloc(_: *mut ::core::ffi::c_void, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xrecallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_environ: *mut environ;
    unsafe fn cmd_find_valid_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_get_alias(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn cmdq_insert_after(_: *mut cmdq_item, _: *mut cmdq_item) -> *mut cmdq_item;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_parse_status(pub ::core::ffi::c_uint);
impl cmd_parse_status {
    pub const CMD_PARSE_ERROR: Self = Self(0);
    pub const CMD_PARSE_SUCCESS: Self = Self(1);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_result {
    pub status: cmd_parse_status,
    pub cmdlist: *mut cmd_list,
    pub error: *mut ::core::ffi::c_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_input {
    pub flags: ::core::ffi::c_int,
    pub file: *const ::core::ffi::c_char,
    pub line: u_int,
    pub item: *mut cmdq_item,
    pub c: *mut client,
    pub fs: cmd_find_state,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_commands {
    pub tqh_first: *mut cmd_parse_command,
    pub tqh_last: *mut *mut cmd_parse_command,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_command {
    pub line: u_int,
    pub arguments: cmd_parse_arguments,
    pub entry: C2Rust_Unnamed_39,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
    pub tqe_next: *mut cmd_parse_command,
    pub tqe_prev: *mut *mut cmd_parse_command,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_arguments {
    pub tqh_first: *mut cmd_parse_argument,
    pub tqh_last: *mut *mut cmd_parse_argument,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_argument {
    pub r#type: cmd_parse_argument_type,
    pub string: *mut ::core::ffi::c_char,
    pub commands: *mut cmd_parse_commands,
    pub cmdlist: *mut cmd_list,
    pub entry: C2Rust_Unnamed_40,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_40 {
    pub tqe_next: *mut cmd_parse_argument,
    pub tqe_prev: *mut *mut cmd_parse_argument,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_parse_argument_type(pub ::core::ffi::c_uint);
impl cmd_parse_argument_type {
    pub const CMD_PARSE_STRING: Self = Self(0);
    pub const CMD_PARSE_COMMANDS: Self = Self(1);
    pub const CMD_PARSE_PARSED_COMMANDS: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_state {
    pub f: *mut FILE,
    pub buf: *const ::core::ffi::c_char,
    pub len: size_t,
    pub off: size_t,
    pub condition: ::core::ffi::c_int,
    pub eol: ::core::ffi::c_int,
    pub eof: ::core::ffi::c_int,
    pub input: *mut cmd_parse_input,
    pub escapes: u_int,
    pub error: *mut ::core::ffi::c_char,
    pub commands: *mut cmd_parse_commands,
    pub scope: *mut cmd_parse_scope,
    pub stack: C2Rust_Unnamed_41,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_41 {
    pub tqh_first: *mut cmd_parse_scope,
    pub tqh_last: *mut *mut cmd_parse_scope,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_scope {
    pub flag: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_42,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_42 {
    pub tqe_next: *mut cmd_parse_scope,
    pub tqe_prev: *mut *mut cmd_parse_scope,
}
pub type yy_state_t = yytype_int8;
pub type yytype_int8 = ::core::ffi::c_schar;
#[derive(Copy, Clone)]
#[repr(C)]
pub union YYSTYPE {
    pub token: *mut ::core::ffi::c_char,
    pub arguments: *mut cmd_parse_arguments,
    pub argument: *mut cmd_parse_argument,
    pub flag: ::core::ffi::c_int,
    pub elif: C2Rust_Unnamed_43,
    pub commands: *mut cmd_parse_commands,
    pub command: *mut cmd_parse_command,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_43 {
    pub flag: ::core::ffi::c_int,
    pub commands: *mut cmd_parse_commands,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct yysymbol_kind_t(pub ::core::ffi::c_int);
impl yysymbol_kind_t {
    pub const YYSYMBOL_YYEMPTY: Self = Self(-2);
    pub const YYSYMBOL_YYEOF: Self = Self(0);
    pub const YYSYMBOL_YYerror: Self = Self(1);
    pub const YYSYMBOL_YYUNDEF: Self = Self(2);
    pub const YYSYMBOL_ERROR: Self = Self(3);
    pub const YYSYMBOL_HIDDEN: Self = Self(4);
    pub const YYSYMBOL_IF: Self = Self(5);
    pub const YYSYMBOL_ELSE: Self = Self(6);
    pub const YYSYMBOL_ELIF: Self = Self(7);
    pub const YYSYMBOL_ENDIF: Self = Self(8);
    pub const YYSYMBOL_FORMAT: Self = Self(9);
    pub const YYSYMBOL_TOKEN: Self = Self(10);
    pub const YYSYMBOL_EQUALS: Self = Self(11);
    pub const YYSYMBOL_12_n_: Self = Self(12);
    pub const YYSYMBOL_13_: Self = Self(13);
    pub const YYSYMBOL_14_: Self = Self(14);
    pub const YYSYMBOL_15_: Self = Self(15);
    pub const YYSYMBOL_YYACCEPT: Self = Self(16);
    pub const YYSYMBOL_lines: Self = Self(17);
    pub const YYSYMBOL_statements: Self = Self(18);
    pub const YYSYMBOL_statement: Self = Self(19);
    pub const YYSYMBOL_format: Self = Self(20);
    pub const YYSYMBOL_expanded: Self = Self(21);
    pub const YYSYMBOL_optional_assignment: Self = Self(22);
    pub const YYSYMBOL_assignment: Self = Self(23);
    pub const YYSYMBOL_hidden_assignment: Self = Self(24);
    pub const YYSYMBOL_if_open: Self = Self(25);
    pub const YYSYMBOL_if_else: Self = Self(26);
    pub const YYSYMBOL_if_elif: Self = Self(27);
    pub const YYSYMBOL_if_close: Self = Self(28);
    pub const YYSYMBOL_condition: Self = Self(29);
    pub const YYSYMBOL_elif: Self = Self(30);
    pub const YYSYMBOL_commands: Self = Self(31);
    pub const YYSYMBOL_command: Self = Self(32);
    pub const YYSYMBOL_condition1: Self = Self(33);
    pub const YYSYMBOL_elif1: Self = Self(34);
    pub const YYSYMBOL_arguments: Self = Self(35);
    pub const YYSYMBOL_argument: Self = Self(36);
    pub const YYSYMBOL_argument_statements: Self = Self(37);
}
pub type yy_state_fast_t = ::core::ffi::c_int;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_44(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_44 {
    pub const START: Self = Self(0);
    pub const NONE: Self = Self(1);
    pub const DOUBLE_QUOTES: Self = Self(2);
    pub const SINGLE_QUOTES: Self = Self(3);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union yyalloc {
    pub yyss_alloc: yy_state_t,
    pub yyvs_alloc: YYSTYPE,
}
pub const CMD_PARSE_PARSEONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMD_PARSE_NOALIAS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_PARSE_VERBOSE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CMD_PARSE_ONEGROUP: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const CMD_PARSE_MAX_ENVIRON_LEN: ::core::ffi::c_int = 16384 as ::core::ffi::c_int;
static mut parse_state: cmd_parse_state = cmd_parse_state {
    f: ::core::ptr::null_mut::<FILE>(),
    buf: ::core::ptr::null::<::core::ffi::c_char>(),
    len: 0,
    off: 0,
    condition: 0,
    eol: 0,
    eof: 0,
    input: ::core::ptr::null_mut::<cmd_parse_input>(),
    escapes: 0,
    error: ::core::ptr::null_mut::<::core::ffi::c_char>(),
    commands: ::core::ptr::null_mut::<cmd_parse_commands>(),
    scope: ::core::ptr::null_mut::<cmd_parse_scope>(),
    stack: C2Rust_Unnamed_41 {
        tqh_first: ::core::ptr::null_mut::<cmd_parse_scope>(),
        tqh_last: ::core::ptr::null_mut::<*mut cmd_parse_scope>(),
    },
};
pub const YYEMPTY: ::core::ffi::c_int = -2 as ::core::ffi::c_int;
pub const YYEOF: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const YYerror: ::core::ffi::c_int = 256 as ::core::ffi::c_int;
pub const YYUNDEF: ::core::ffi::c_int = 257 as ::core::ffi::c_int;
pub const ERROR: ::core::ffi::c_int = 258 as ::core::ffi::c_int;
pub const HIDDEN: ::core::ffi::c_int = 259 as ::core::ffi::c_int;
pub const IF: ::core::ffi::c_int = 260 as ::core::ffi::c_int;
pub const ELSE: ::core::ffi::c_int = 261 as ::core::ffi::c_int;
pub const ELIF: ::core::ffi::c_int = 262 as ::core::ffi::c_int;
pub const ENDIF: ::core::ffi::c_int = 263 as ::core::ffi::c_int;
pub const FORMAT: ::core::ffi::c_int = 264 as ::core::ffi::c_int;
pub const TOKEN: ::core::ffi::c_int = 265 as ::core::ffi::c_int;
pub const EQUALS: ::core::ffi::c_int = 266 as ::core::ffi::c_int;
pub const YYSTACK_GAP_MAXIMUM: ::core::ffi::c_long =
    ::core::mem::size_of::<yyalloc>() as ::core::ffi::c_long - 1 as ::core::ffi::c_long;
/// Builds one parser diagnostic as a malloc'd C string.
///
/// With a file this is `file:line: message`, otherwise just `message` — the
/// same bytes the C `xstrdup`/`xasprintf` path produced. The stored string
/// ends at the first NUL because `xvasprintf` produced a C string. A failed
/// reservation is fatal: there is no partial diagnostic to keep, and naming
/// `xvasprintf` keeps the line comparable with the fixed C tmux.
unsafe fn cmd_parse_get_error(
    file: *const ::core::ffi::c_char,
    line: u_int,
    build: impl FnOnce(&mut ByteWriter),
) -> *mut ::core::ffi::c_char {
    match cmd_parse_try_get_error(file, line, build) {
        Ok(error) => error,
        Err(_cause) => fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char),
    }
}

unsafe fn cmd_parse_try_get_error(
    file: *const ::core::ffi::c_char,
    line: u_int,
    build: impl FnOnce(&mut ByteWriter),
) -> Result<*mut ::core::ffi::c_char, TryReserveError> {
    let message = try_build_bytes(|writer| {
        if !file.is_null() {
            writer.c_str(file);
            write!(writer, ":{line}: ");
        }
        build(writer);
    })?;
    let view = c_string_bytes(&message);
    let owned = xmalloc(view.len().wrapping_add(1)) as *mut ::core::ffi::c_char;
    if !view.is_empty() {
        memcpy(
            owned as *mut ::core::ffi::c_void,
            view.as_ptr() as *const ::core::ffi::c_void,
            view.len(),
        );
    }
    *owned.add(view.len()) = 0;
    Ok(owned)
}
unsafe extern "C" fn cmd_parse_print_commands(
    mut pi: *mut cmd_parse_input,
    mut cmdlist: *mut cmd_list,
) {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*pi).item.is_null() || !(*pi).flags & CMD_PARSE_VERBOSE != 0 {
        return;
    }
    s = cmd_list_print(cmdlist, 0 as ::core::ffi::c_int);
    cmdq_print_fmt((*pi).item, |message| {
        if !(*pi).file.is_null() {
            message.c_str((*pi).file);
            message.bytes(b":");
        }
        write!(message, "{}: ", (*pi).line);
        message.c_str(s);
    });
    free(s as *mut ::core::ffi::c_void);
}
pub const YYFINAL: ::core::ffi::c_int = 20 as ::core::ffi::c_int;
pub const YYLAST: ::core::ffi::c_int = 104 as ::core::ffi::c_int;
unsafe extern "C" fn cmd_parse_free_argument(mut arg: *mut cmd_parse_argument) {
    match (*arg).r#type {
        cmd_parse_argument_type::CMD_PARSE_STRING => {
            free((*arg).string as *mut ::core::ffi::c_void);
        }
        cmd_parse_argument_type::CMD_PARSE_COMMANDS => {
            cmd_parse_free_commands((*arg).commands);
        }
        cmd_parse_argument_type::CMD_PARSE_PARSED_COMMANDS => {
            cmd_list_free((*arg).cmdlist);
        }
        _ => {}
    }
    free(arg as *mut ::core::ffi::c_void);
}
pub const YYNTOKENS: ::core::ffi::c_int = 16 as ::core::ffi::c_int;
pub const YYMAXUTOK: ::core::ffi::c_int = 266 as ::core::ffi::c_int;
unsafe extern "C" fn cmd_parse_free_arguments(mut args: *mut cmd_parse_arguments) {
    let mut arg: *mut cmd_parse_argument = ::core::ptr::null_mut::<cmd_parse_argument>();
    let mut arg1: *mut cmd_parse_argument = ::core::ptr::null_mut::<cmd_parse_argument>();
    arg = (*args).tqh_first;
    while !arg.is_null() && {
        arg1 = (*arg).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*arg).entry.tqe_next.is_null() {
            (*(*arg).entry.tqe_next).entry.tqe_prev = (*arg).entry.tqe_prev;
        } else {
            (*args).tqh_last = (*arg).entry.tqe_prev;
        }
        *(*arg).entry.tqe_prev = (*arg).entry.tqe_next;
        cmd_parse_free_argument(arg);
        arg = arg1;
    }
}
static mut yytranslate: [yytype_int8; 267] = [
    0 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    12 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    13 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    14 as yytype_int8,
    2 as yytype_int8,
    15 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    6 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    9 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
];
unsafe extern "C" fn cmd_parse_free_command(mut cmd: *mut cmd_parse_command) {
    cmd_parse_free_arguments(&raw mut (*cmd).arguments);
    free(cmd as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_parse_new_commands() -> *mut cmd_parse_commands {
    let mut cmds: *mut cmd_parse_commands = ::core::ptr::null_mut::<cmd_parse_commands>();
    cmds = xmalloc(::core::mem::size_of::<cmd_parse_commands>()) as *mut cmd_parse_commands;
    (*cmds).tqh_first = ::core::ptr::null_mut::<cmd_parse_command>();
    (*cmds).tqh_last = &raw mut (*cmds).tqh_first;
    return cmds;
}
unsafe extern "C" fn cmd_parse_free_commands(mut cmds: *mut cmd_parse_commands) {
    let mut cmd: *mut cmd_parse_command = ::core::ptr::null_mut::<cmd_parse_command>();
    let mut cmd1: *mut cmd_parse_command = ::core::ptr::null_mut::<cmd_parse_command>();
    cmd = (*cmds).tqh_first;
    while !cmd.is_null() && {
        cmd1 = (*cmd).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*cmd).entry.tqe_next.is_null() {
            (*(*cmd).entry.tqe_next).entry.tqe_prev = (*cmd).entry.tqe_prev;
        } else {
            (*cmds).tqh_last = (*cmd).entry.tqe_prev;
        }
        *(*cmd).entry.tqe_prev = (*cmd).entry.tqe_next;
        cmd_parse_free_command(cmd);
        cmd = cmd1;
    }
    free(cmds as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_parse_run_parser(
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut cmd_parse_commands {
    let mut ps: *mut cmd_parse_state = &raw mut parse_state;
    let mut scope: *mut cmd_parse_scope = ::core::ptr::null_mut::<cmd_parse_scope>();
    let mut scope1: *mut cmd_parse_scope = ::core::ptr::null_mut::<cmd_parse_scope>();
    let mut retval: ::core::ffi::c_int = 0;
    (*ps).commands = ::core::ptr::null_mut::<cmd_parse_commands>();
    (*ps).stack.tqh_first = ::core::ptr::null_mut::<cmd_parse_scope>();
    (*ps).stack.tqh_last = &raw mut (*ps).stack.tqh_first;
    retval = yyparse();
    scope = (*ps).stack.tqh_first;
    while !scope.is_null() && {
        scope1 = (*scope).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*scope).entry.tqe_next.is_null() {
            (*(*scope).entry.tqe_next).entry.tqe_prev = (*scope).entry.tqe_prev;
        } else {
            (*ps).stack.tqh_last = (*scope).entry.tqe_prev;
        }
        *(*scope).entry.tqe_prev = (*scope).entry.tqe_next;
        free(scope as *mut ::core::ffi::c_void);
        scope = scope1;
    }
    if retval != 0 as ::core::ffi::c_int {
        *cause = (*ps).error;
        return ::core::ptr::null_mut::<cmd_parse_commands>();
    }
    if (*ps).commands.is_null() {
        return cmd_parse_new_commands();
    }
    return (*ps).commands;
}
unsafe extern "C" fn cmd_parse_do_file(
    mut f: *mut FILE,
    mut pi: *mut cmd_parse_input,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut cmd_parse_commands {
    let mut ps: *mut cmd_parse_state = &raw mut parse_state;
    memset(
        ps as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_state>(),
    );
    (*ps).input = pi;
    (*ps).f = f;
    return cmd_parse_run_parser(cause);
}
pub const YYPACT_NINF: ::core::ffi::c_int = -32 as ::core::ffi::c_int;
unsafe extern "C" fn cmd_parse_do_buffer(
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut pi: *mut cmd_parse_input,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut cmd_parse_commands {
    let mut ps: *mut cmd_parse_state = &raw mut parse_state;
    memset(
        ps as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_state>(),
    );
    (*ps).input = pi;
    (*ps).buf = buf;
    (*ps).len = len;
    return cmd_parse_run_parser(cause);
}
static mut yypact: [yytype_int8; 75] = [
    49 as yytype_int8,
    3 as yytype_int8,
    14 as yytype_int8,
    -32 as yytype_int8,
    33 as yytype_int8,
    49 as yytype_int8,
    29 as yytype_int8,
    47 as yytype_int8,
    60 as yytype_int8,
    -32 as yytype_int8,
    4 as yytype_int8,
    -32 as yytype_int8,
    35 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    68 as yytype_int8,
    -32 as yytype_int8,
    83 as yytype_int8,
    81 as yytype_int8,
    38 as yytype_int8,
    5 as yytype_int8,
    17 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    81 as yytype_int8,
    -32 as yytype_int8,
    83 as yytype_int8,
    71 as yytype_int8,
    -32 as yytype_int8,
    14 as yytype_int8,
    -32 as yytype_int8,
    38 as yytype_int8,
    38 as yytype_int8,
    -32 as yytype_int8,
    -1 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    81 as yytype_int8,
    40 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    76 as yytype_int8,
    86 as yytype_int8,
    -32 as yytype_int8,
    -1 as yytype_int8,
    -32 as yytype_int8,
    32 as yytype_int8,
    58 as yytype_int8,
    38 as yytype_int8,
    -32 as yytype_int8,
    84 as yytype_int8,
    -32 as yytype_int8,
    81 as yytype_int8,
    81 as yytype_int8,
    88 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    32 as yytype_int8,
    -32 as yytype_int8,
    79 as yytype_int8,
    62 as yytype_int8,
    81 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    79 as yytype_int8,
    -32 as yytype_int8,
];
unsafe extern "C" fn cmd_parse_log_commands(
    mut cmds: *mut cmd_parse_commands,
    mut prefix: *const ::core::ffi::c_char,
) {
    let mut cmd: *mut cmd_parse_command = ::core::ptr::null_mut::<cmd_parse_command>();
    let mut arg: *mut cmd_parse_argument = ::core::ptr::null_mut::<cmd_parse_argument>();
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    i = 0 as u_int;
    cmd = (*cmds).tqh_first;
    while !cmd.is_null() {
        j = 0 as u_int;
        arg = (*cmd).arguments.tqh_first;
        while !arg.is_null() {
            match (*arg).r#type {
                cmd_parse_argument_type::CMD_PARSE_STRING => {
                    log_debug(
                        b"%s %u:%u: %s\0".as_ptr() as *const ::core::ffi::c_char,
                        prefix,
                        i,
                        j,
                        (*arg).string,
                    );
                }
                cmd_parse_argument_type::CMD_PARSE_COMMANDS => {
                    xasprintf(
                        &raw mut s,
                        b"%s %u:%u\0".as_ptr() as *const ::core::ffi::c_char,
                        prefix,
                        i,
                        j,
                    );
                    cmd_parse_log_commands((*arg).commands, s);
                    free(s as *mut ::core::ffi::c_void);
                }
                cmd_parse_argument_type::CMD_PARSE_PARSED_COMMANDS => {
                    s = cmd_list_print((*arg).cmdlist, 0 as ::core::ffi::c_int);
                    log_debug(
                        b"%s %u:%u: %s\0".as_ptr() as *const ::core::ffi::c_char,
                        prefix,
                        i,
                        j,
                        s,
                    );
                    free(s as *mut ::core::ffi::c_void);
                }
                _ => {}
            }
            j = j.wrapping_add(1);
            arg = (*arg).entry.tqe_next;
        }
        i = i.wrapping_add(1);
        cmd = (*cmd).entry.tqe_next;
    }
}
static mut yydefact: [yytype_int8; 75] = [
    2 as yytype_int8,
    0 as yytype_int8,
    0 as yytype_int8,
    15 as yytype_int8,
    0 as yytype_int8,
    3 as yytype_int8,
    0 as yytype_int8,
    0 as yytype_int8,
    32 as yytype_int8,
    7 as yytype_int8,
    13 as yytype_int8,
    8 as yytype_int8,
    9 as yytype_int8,
    27 as yytype_int8,
    31 as yytype_int8,
    16 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    12 as yytype_int8,
    17 as yytype_int8,
    1 as yytype_int8,
    0 as yytype_int8,
    4 as yytype_int8,
    33 as yytype_int8,
    6 as yytype_int8,
    13 as yytype_int8,
    0 as yytype_int8,
    28 as yytype_int8,
    5 as yytype_int8,
    43 as yytype_int8,
    44 as yytype_int8,
    6 as yytype_int8,
    34 as yytype_int8,
    41 as yytype_int8,
    6 as yytype_int8,
    18 as yytype_int8,
    0 as yytype_int8,
    20 as yytype_int8,
    13 as yytype_int8,
    13 as yytype_int8,
    35 as yytype_int8,
    0 as yytype_int8,
    30 as yytype_int8,
    29 as yytype_int8,
    6 as yytype_int8,
    0 as yytype_int8,
    45 as yytype_int8,
    42 as yytype_int8,
    0 as yytype_int8,
    0 as yytype_int8,
    21 as yytype_int8,
    0 as yytype_int8,
    19 as yytype_int8,
    0 as yytype_int8,
    39 as yytype_int8,
    13 as yytype_int8,
    37 as yytype_int8,
    0 as yytype_int8,
    46 as yytype_int8,
    6 as yytype_int8,
    6 as yytype_int8,
    0 as yytype_int8,
    23 as yytype_int8,
    36 as yytype_int8,
    40 as yytype_int8,
    0 as yytype_int8,
    47 as yytype_int8,
    6 as yytype_int8,
    25 as yytype_int8,
    6 as yytype_int8,
    38 as yytype_int8,
    22 as yytype_int8,
    26 as yytype_int8,
    6 as yytype_int8,
    24 as yytype_int8,
];
static mut yypgoto: [yytype_int8; 22] = [
    -32 as yytype_int8,
    -32 as yytype_int8,
    -23 as yytype_int8,
    -5 as yytype_int8,
    -32 as yytype_int8,
    59 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -8 as yytype_int8,
    -31 as yytype_int8,
    -30 as yytype_int8,
    -9 as yytype_int8,
    -32 as yytype_int8,
    -18 as yytype_int8,
    -4 as yytype_int8,
    74 as yytype_int8,
    75 as yytype_int8,
    50 as yytype_int8,
    70 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
];
unsafe extern "C" fn cmd_parse_expand_alias(
    mut cmd: *mut cmd_parse_command,
    mut pi: *mut cmd_parse_input,
    mut pr: *mut cmd_parse_result,
) -> ::core::ffi::c_int {
    let mut first: *mut cmd_parse_argument = ::core::ptr::null_mut::<cmd_parse_argument>();
    let mut cmds: *mut cmd_parse_commands = ::core::ptr::null_mut::<cmd_parse_commands>();
    let mut last: *mut cmd_parse_command = ::core::ptr::null_mut::<cmd_parse_command>();
    let mut alias: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*pi).flags & CMD_PARSE_NOALIAS != 0 {
        return 0 as ::core::ffi::c_int;
    }
    memset(
        pr as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_result>(),
    );
    first = (*cmd).arguments.tqh_first;
    if first.is_null() || (*first).r#type.0 != cmd_parse_argument_type::CMD_PARSE_STRING.0 {
        (*pr).status = cmd_parse_status::CMD_PARSE_SUCCESS;
        (*pr).cmdlist = cmd_list_new();
        return 1 as ::core::ffi::c_int;
    }
    name = (*first).string;
    alias = cmd_get_alias(name);
    if alias.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: %u alias %s = %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_parse_expand_alias\0".as_ptr() as *const ::core::ffi::c_char,
        (*pi).line,
        name,
        alias,
    );
    cmds = cmd_parse_do_buffer(alias, strlen(alias), pi, &raw mut cause);
    free(alias as *mut ::core::ffi::c_void);
    if cmds.is_null() {
        (*pr).status = cmd_parse_status::CMD_PARSE_ERROR;
        (*pr).error = cause;
        return 1 as ::core::ffi::c_int;
    }
    last = *(*((*cmds).tqh_last as *mut cmd_parse_commands)).tqh_last;
    if last.is_null() {
        (*pr).status = cmd_parse_status::CMD_PARSE_SUCCESS;
        (*pr).cmdlist = cmd_list_new();
        cmd_parse_free_commands(cmds);
        return 1 as ::core::ffi::c_int;
    }
    if !(*first).entry.tqe_next.is_null() {
        (*(*first).entry.tqe_next).entry.tqe_prev = (*first).entry.tqe_prev;
    } else {
        (*cmd).arguments.tqh_last = (*first).entry.tqe_prev;
    }
    *(*first).entry.tqe_prev = (*first).entry.tqe_next;
    cmd_parse_free_argument(first);
    if !(*cmd).arguments.tqh_first.is_null() {
        *(*last).arguments.tqh_last = (*cmd).arguments.tqh_first;
        (*(*cmd).arguments.tqh_first).entry.tqe_prev = (*last).arguments.tqh_last;
        (*last).arguments.tqh_last = (*cmd).arguments.tqh_last;
        (*cmd).arguments.tqh_first = ::core::ptr::null_mut::<cmd_parse_argument>();
        (*cmd).arguments.tqh_last = &raw mut (*cmd).arguments.tqh_first;
    }
    cmd_parse_log_commands(
        cmds,
        b"cmd_parse_expand_alias\0".as_ptr() as *const ::core::ffi::c_char,
    );
    (*pi).flags |= CMD_PARSE_NOALIAS;
    cmd_parse_build_commands(cmds, pi, pr);
    (*pi).flags &= !CMD_PARSE_NOALIAS;
    cmd_parse_free_commands(cmds);
    return 1 as ::core::ffi::c_int;
}
static mut yydefgoto: [yytype_int8; 22] = [
    0 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    6 as yytype_int8,
    18 as yytype_int8,
    19 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    9 as yytype_int8,
    10 as yytype_int8,
    38 as yytype_int8,
    39 as yytype_int8,
    40 as yytype_int8,
    11 as yytype_int8,
    51 as yytype_int8,
    12 as yytype_int8,
    13 as yytype_int8,
    14 as yytype_int8,
    41 as yytype_int8,
    32 as yytype_int8,
    33 as yytype_int8,
    46 as yytype_int8,
];
static mut yytable: [yytype_int8; 105] = [
    21 as yytype_int8,
    34 as yytype_int8,
    25 as yytype_int8,
    48 as yytype_int8,
    49 as yytype_int8,
    35 as yytype_int8,
    26 as yytype_int8,
    37 as yytype_int8,
    44 as yytype_int8,
    2 as yytype_int8,
    55 as yytype_int8,
    35 as yytype_int8,
    36 as yytype_int8,
    37 as yytype_int8,
    15 as yytype_int8,
    3 as yytype_int8,
    24 as yytype_int8,
    25 as yytype_int8,
    27 as yytype_int8,
    25 as yytype_int8,
    61 as yytype_int8,
    26 as yytype_int8,
    2 as yytype_int8,
    16 as yytype_int8,
    17 as yytype_int8,
    50 as yytype_int8,
    45 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    21 as yytype_int8,
    25 as yytype_int8,
    25 as yytype_int8,
    56 as yytype_int8,
    20 as yytype_int8,
    53 as yytype_int8,
    54 as yytype_int8,
    67 as yytype_int8,
    68 as yytype_int8,
    49 as yytype_int8,
    57 as yytype_int8,
    37 as yytype_int8,
    22 as yytype_int8,
    62 as yytype_int8,
    2 as yytype_int8,
    63 as yytype_int8,
    27 as yytype_int8,
    73 as yytype_int8,
    25 as yytype_int8,
    27 as yytype_int8,
    3 as yytype_int8,
    72 as yytype_int8,
    65 as yytype_int8,
    22 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    58 as yytype_int8,
    70 as yytype_int8,
    23 as yytype_int8,
    71 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    -6 as yytype_int8,
    21 as yytype_int8,
    21 as yytype_int8,
    74 as yytype_int8,
    36 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    21 as yytype_int8,
    36 as yytype_int8,
    -14 as yytype_int8,
    27 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    -6 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    35 as yytype_int8,
    36 as yytype_int8,
    37 as yytype_int8,
    28 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    37 as yytype_int8,
    59 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    29 as yytype_int8,
    30 as yytype_int8,
    52 as yytype_int8,
    28 as yytype_int8,
    31 as yytype_int8,
    60 as yytype_int8,
    66 as yytype_int8,
    69 as yytype_int8,
    42 as yytype_int8,
    43 as yytype_int8,
    47 as yytype_int8,
    64 as yytype_int8,
];
static mut yycheck: [yytype_int8; 105] = [
    5 as yytype_int8,
    24 as yytype_int8,
    10 as yytype_int8,
    34 as yytype_int8,
    34 as yytype_int8,
    6 as yytype_int8,
    10 as yytype_int8,
    8 as yytype_int8,
    31 as yytype_int8,
    5 as yytype_int8,
    41 as yytype_int8,
    6 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    11 as yytype_int8,
    11 as yytype_int8,
    12 as yytype_int8,
    25 as yytype_int8,
    13 as yytype_int8,
    27 as yytype_int8,
    51 as yytype_int8,
    25 as yytype_int8,
    5 as yytype_int8,
    9 as yytype_int8,
    10 as yytype_int8,
    34 as yytype_int8,
    31 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    34 as yytype_int8,
    38 as yytype_int8,
    39 as yytype_int8,
    41 as yytype_int8,
    0 as yytype_int8,
    38 as yytype_int8,
    39 as yytype_int8,
    59 as yytype_int8,
    60 as yytype_int8,
    68 as yytype_int8,
    44 as yytype_int8,
    8 as yytype_int8,
    12 as yytype_int8,
    51 as yytype_int8,
    5 as yytype_int8,
    53 as yytype_int8,
    13 as yytype_int8,
    69 as yytype_int8,
    55 as yytype_int8,
    13 as yytype_int8,
    11 as yytype_int8,
    68 as yytype_int8,
    55 as yytype_int8,
    12 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    15 as yytype_int8,
    65 as yytype_int8,
    10 as yytype_int8,
    67 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    12 as yytype_int8,
    67 as yytype_int8,
    68 as yytype_int8,
    73 as yytype_int8,
    7 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    73 as yytype_int8,
    7 as yytype_int8,
    10 as yytype_int8,
    13 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    12 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    6 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    12 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    8 as yytype_int8,
    12 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    36 as yytype_int8,
    12 as yytype_int8,
    14 as yytype_int8,
    12 as yytype_int8,
    15 as yytype_int8,
    12 as yytype_int8,
    27 as yytype_int8,
    27 as yytype_int8,
    33 as yytype_int8,
    54 as yytype_int8,
];
static mut yystos: [yytype_int8; 75] = [
    0 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    11 as yytype_int8,
    17 as yytype_int8,
    18 as yytype_int8,
    19 as yytype_int8,
    22 as yytype_int8,
    23 as yytype_int8,
    24 as yytype_int8,
    25 as yytype_int8,
    29 as yytype_int8,
    31 as yytype_int8,
    32 as yytype_int8,
    33 as yytype_int8,
    11 as yytype_int8,
    9 as yytype_int8,
    10 as yytype_int8,
    20 as yytype_int8,
    21 as yytype_int8,
    0 as yytype_int8,
    19 as yytype_int8,
    12 as yytype_int8,
    10 as yytype_int8,
    12 as yytype_int8,
    25 as yytype_int8,
    31 as yytype_int8,
    13 as yytype_int8,
    12 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    14 as yytype_int8,
    35 as yytype_int8,
    36 as yytype_int8,
    18 as yytype_int8,
    6 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    26 as yytype_int8,
    27 as yytype_int8,
    28 as yytype_int8,
    34 as yytype_int8,
    32 as yytype_int8,
    33 as yytype_int8,
    18 as yytype_int8,
    19 as yytype_int8,
    37 as yytype_int8,
    35 as yytype_int8,
    26 as yytype_int8,
    27 as yytype_int8,
    28 as yytype_int8,
    30 as yytype_int8,
    21 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    26 as yytype_int8,
    28 as yytype_int8,
    19 as yytype_int8,
    15 as yytype_int8,
    12 as yytype_int8,
    12 as yytype_int8,
    26 as yytype_int8,
    28 as yytype_int8,
    28 as yytype_int8,
    34 as yytype_int8,
    31 as yytype_int8,
    15 as yytype_int8,
    18 as yytype_int8,
    18 as yytype_int8,
    12 as yytype_int8,
    28 as yytype_int8,
    28 as yytype_int8,
    30 as yytype_int8,
    18 as yytype_int8,
    28 as yytype_int8,
];
static mut yyr1: [yytype_int8; 48] = [
    0 as yytype_int8,
    16 as yytype_int8,
    17 as yytype_int8,
    17 as yytype_int8,
    18 as yytype_int8,
    18 as yytype_int8,
    19 as yytype_int8,
    19 as yytype_int8,
    19 as yytype_int8,
    19 as yytype_int8,
    20 as yytype_int8,
    20 as yytype_int8,
    21 as yytype_int8,
    22 as yytype_int8,
    22 as yytype_int8,
    23 as yytype_int8,
    24 as yytype_int8,
    25 as yytype_int8,
    26 as yytype_int8,
    27 as yytype_int8,
    28 as yytype_int8,
    29 as yytype_int8,
    29 as yytype_int8,
    29 as yytype_int8,
    29 as yytype_int8,
    30 as yytype_int8,
    30 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    32 as yytype_int8,
    32 as yytype_int8,
    32 as yytype_int8,
    33 as yytype_int8,
    33 as yytype_int8,
    33 as yytype_int8,
    33 as yytype_int8,
    34 as yytype_int8,
    34 as yytype_int8,
    35 as yytype_int8,
    35 as yytype_int8,
    36 as yytype_int8,
    36 as yytype_int8,
    36 as yytype_int8,
    37 as yytype_int8,
    37 as yytype_int8,
];
unsafe extern "C" fn cmd_parse_build_command(
    mut cmd: *mut cmd_parse_command,
    mut pi: *mut cmd_parse_input,
    mut pr: *mut cmd_parse_result,
) {
    let mut arg: *mut cmd_parse_argument = ::core::ptr::null_mut::<cmd_parse_argument>();
    let mut add: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut values: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut count: u_int = 0 as u_int;
    let mut idx: u_int = 0;
    memset(
        pr as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_result>(),
    );
    if cmd_parse_expand_alias(cmd, pi, pr) != 0 {
        return;
    }
    arg = (*cmd).arguments.tqh_first;
    '_out: {
        while !arg.is_null() {
            values = xrecallocarray(
                values as *mut ::core::ffi::c_void,
                count as size_t,
                count.wrapping_add(1 as u_int) as size_t,
                ::core::mem::size_of::<args_value>(),
            ) as *mut args_value;
            match (*arg).r#type {
                cmd_parse_argument_type::CMD_PARSE_STRING => {
                    (*values.offset(count as isize)).r#type = args_type::ARGS_STRING;
                    (*values.offset(count as isize)).c2rust_unnamed.string = xstrdup((*arg).string);
                }
                cmd_parse_argument_type::CMD_PARSE_COMMANDS => {
                    cmd_parse_build_commands((*arg).commands, pi, pr);
                    if (*pr).status.0 != cmd_parse_status::CMD_PARSE_SUCCESS.0 {
                        break '_out;
                    }
                    (*values.offset(count as isize)).r#type = args_type::ARGS_COMMANDS;
                    (*values.offset(count as isize)).c2rust_unnamed.cmdlist = (*pr).cmdlist;
                }
                cmd_parse_argument_type::CMD_PARSE_PARSED_COMMANDS => {
                    (*values.offset(count as isize)).r#type = args_type::ARGS_COMMANDS;
                    (*values.offset(count as isize)).c2rust_unnamed.cmdlist = (*arg).cmdlist;
                    (*(*values.offset(count as isize)).c2rust_unnamed.cmdlist).references += 1;
                }
                _ => {}
            }
            count = count.wrapping_add(1);
            arg = (*arg).entry.tqe_next;
        }
        add = cmd_parse(
            values,
            count,
            (*pi).file,
            (*pi).line,
            (*pi).flags,
            &raw mut cause,
        );
        if add.is_null() {
            (*pr).status = cmd_parse_status::CMD_PARSE_ERROR;
            (*pr).error = cmd_parse_get_error((*pi).file, (*pi).line, |message| {
                message.c_str(cause);
            });
            free(cause as *mut ::core::ffi::c_void);
        } else {
            (*pr).status = cmd_parse_status::CMD_PARSE_SUCCESS;
            (*pr).cmdlist = cmd_list_new();
            cmd_list_append((*pr).cmdlist, add);
        }
    }
    idx = 0 as u_int;
    while idx < count {
        args_free_value(values.offset(idx as isize));
        idx = idx.wrapping_add(1);
    }
    free(values as *mut ::core::ffi::c_void);
}
static mut yyr2: [yytype_int8; 48] = [
    0 as yytype_int8,
    2 as yytype_int8,
    0 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    0 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    0 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    4 as yytype_int8,
    7 as yytype_int8,
    5 as yytype_int8,
    8 as yytype_int8,
    3 as yytype_int8,
    4 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    3 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    3 as yytype_int8,
    5 as yytype_int8,
    4 as yytype_int8,
    6 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
];
unsafe extern "C" fn cmd_parse_build_commands(
    mut cmds: *mut cmd_parse_commands,
    mut pi: *mut cmd_parse_input,
    mut pr: *mut cmd_parse_result,
) {
    let mut cmd: *mut cmd_parse_command = ::core::ptr::null_mut::<cmd_parse_command>();
    let mut line: u_int = UINT_MAX;
    let mut current: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut result: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    memset(
        pr as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_result>(),
    );
    if (*cmds).tqh_first.is_null() {
        (*pr).status = cmd_parse_status::CMD_PARSE_SUCCESS;
        (*pr).cmdlist = cmd_list_new();
        return;
    }
    cmd_parse_log_commands(
        cmds,
        b"cmd_parse_build_commands\0".as_ptr() as *const ::core::ffi::c_char,
    );
    result = cmd_list_new();
    cmd = (*cmds).tqh_first;
    while !cmd.is_null() {
        if !(*pi).flags & CMD_PARSE_ONEGROUP != 0 && (*cmd).line != line {
            if !current.is_null() {
                cmd_parse_print_commands(pi, current);
                cmd_list_move(result, current);
                cmd_list_free(current);
            }
            current = cmd_list_new();
        }
        if current.is_null() {
            current = cmd_list_new();
        }
        (*pi).line = (*cmd).line;
        line = (*pi).line;
        cmd_parse_build_command(cmd, pi, pr);
        if (*pr).status.0 != cmd_parse_status::CMD_PARSE_SUCCESS.0 {
            cmd_list_free(result);
            cmd_list_free(current);
            return;
        }
        cmd_list_append_all(current, (*pr).cmdlist);
        cmd_list_free((*pr).cmdlist);
        cmd = (*cmd).entry.tqe_next;
    }
    if !current.is_null() {
        cmd_parse_print_commands(pi, current);
        cmd_list_move(result, current);
        cmd_list_free(current);
    }
    s = cmd_list_print(result, 0 as ::core::ffi::c_int);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_parse_build_commands\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    free(s as *mut ::core::ffi::c_void);
    (*pr).status = cmd_parse_status::CMD_PARSE_SUCCESS;
    (*pr).cmdlist = result;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_parse_from_file(
    mut f: *mut FILE,
    mut pi: *mut cmd_parse_input,
) -> *mut cmd_parse_result {
    static mut pr: cmd_parse_result = cmd_parse_result {
        status: cmd_parse_status::CMD_PARSE_ERROR,
        cmdlist: ::core::ptr::null_mut::<cmd_list>(),
        error: ::core::ptr::null_mut::<::core::ffi::c_char>(),
    };
    let mut input: cmd_parse_input = cmd_parse_input {
        flags: 0,
        file: ::core::ptr::null::<::core::ffi::c_char>(),
        line: 0,
        item: ::core::ptr::null_mut::<cmdq_item>(),
        c: ::core::ptr::null_mut::<client>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
    };
    let mut cmds: *mut cmd_parse_commands = ::core::ptr::null_mut::<cmd_parse_commands>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if pi.is_null() {
        memset(
            &raw mut input as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            ::core::mem::size_of::<cmd_parse_input>(),
        );
        pi = &raw mut input;
    }
    memset(
        &raw mut pr as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_result>(),
    );
    cmds = cmd_parse_do_file(f, pi, &raw mut cause);
    if cmds.is_null() {
        pr.status = cmd_parse_status::CMD_PARSE_ERROR;
        pr.error = cause;
        return &raw mut pr;
    }
    cmd_parse_build_commands(cmds, pi, &raw mut pr);
    cmd_parse_free_commands(cmds);
    return &raw mut pr;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_parse_from_string(
    mut s: *const ::core::ffi::c_char,
    mut pi: *mut cmd_parse_input,
) -> *mut cmd_parse_result {
    let mut input: cmd_parse_input = cmd_parse_input {
        flags: 0,
        file: ::core::ptr::null::<::core::ffi::c_char>(),
        line: 0,
        item: ::core::ptr::null_mut::<cmdq_item>(),
        c: ::core::ptr::null_mut::<client>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
    };
    if pi.is_null() {
        memset(
            &raw mut input as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            ::core::mem::size_of::<cmd_parse_input>(),
        );
        pi = &raw mut input;
    }
    (*pi).flags |= CMD_PARSE_ONEGROUP;
    return cmd_parse_from_buffer(s as *const ::core::ffi::c_void, strlen(s), pi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_parse_and_insert(
    mut s: *const ::core::ffi::c_char,
    mut pi: *mut cmd_parse_input,
    mut after: *mut cmdq_item,
    mut state: *mut cmdq_state,
    mut error: *mut *mut ::core::ffi::c_char,
) -> cmd_parse_status {
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    pr = cmd_parse_from_string(s, pi);
    match (*pr).status {
        cmd_parse_status::CMD_PARSE_ERROR => {
            if !error.is_null() {
                *error = (*pr).error;
            } else {
                free((*pr).error as *mut ::core::ffi::c_void);
            }
        }
        cmd_parse_status::CMD_PARSE_SUCCESS => {
            item = cmdq_get_command((*pr).cmdlist, state);
            cmdq_insert_after(after, item);
            cmd_list_free((*pr).cmdlist);
        }
        _ => {}
    }
    return (*pr).status;
}
pub const YYINITDEPTH: ::core::ffi::c_int = 200 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_parse_and_append(
    mut s: *const ::core::ffi::c_char,
    mut pi: *mut cmd_parse_input,
    mut c: *mut client,
    mut state: *mut cmdq_state,
    mut error: *mut *mut ::core::ffi::c_char,
) -> cmd_parse_status {
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    pr = cmd_parse_from_string(s, pi);
    match (*pr).status {
        cmd_parse_status::CMD_PARSE_ERROR => {
            if !error.is_null() {
                *error = (*pr).error;
            } else {
                free((*pr).error as *mut ::core::ffi::c_void);
            }
        }
        cmd_parse_status::CMD_PARSE_SUCCESS => {
            item = cmdq_get_command((*pr).cmdlist, state);
            cmdq_append(c, item);
            cmd_list_free((*pr).cmdlist);
        }
        _ => {}
    }
    return (*pr).status;
}
pub const YYMAXDEPTH: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
unsafe extern "C" fn yydestruct(
    mut yymsg: *const ::core::ffi::c_char,
    _yykind: yysymbol_kind_t,
    _yyvaluep: *mut YYSTYPE,
) {
    if yymsg.is_null() {
        yymsg = b"Deleting\0".as_ptr() as *const ::core::ffi::c_char;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_parse_from_buffer(
    mut buf: *const ::core::ffi::c_void,
    mut len: size_t,
    mut pi: *mut cmd_parse_input,
) -> *mut cmd_parse_result {
    static mut pr: cmd_parse_result = cmd_parse_result {
        status: cmd_parse_status::CMD_PARSE_ERROR,
        cmdlist: ::core::ptr::null_mut::<cmd_list>(),
        error: ::core::ptr::null_mut::<::core::ffi::c_char>(),
    };
    let mut input: cmd_parse_input = cmd_parse_input {
        flags: 0,
        file: ::core::ptr::null::<::core::ffi::c_char>(),
        line: 0,
        item: ::core::ptr::null_mut::<cmdq_item>(),
        c: ::core::ptr::null_mut::<client>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
    };
    let mut cmds: *mut cmd_parse_commands = ::core::ptr::null_mut::<cmd_parse_commands>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if pi.is_null() {
        memset(
            &raw mut input as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            ::core::mem::size_of::<cmd_parse_input>(),
        );
        pi = &raw mut input;
    }
    memset(
        &raw mut pr as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_result>(),
    );
    if len == 0 as size_t {
        pr.status = cmd_parse_status::CMD_PARSE_SUCCESS;
        pr.cmdlist = cmd_list_new();
        return &raw mut pr;
    }
    cmds = cmd_parse_do_buffer(buf as *const ::core::ffi::c_char, len, pi, &raw mut cause);
    if cmds.is_null() {
        pr.status = cmd_parse_status::CMD_PARSE_ERROR;
        pr.error = cause;
        return &raw mut pr;
    }
    cmd_parse_build_commands(cmds, pi, &raw mut pr);
    cmd_parse_free_commands(cmds);
    return &raw mut pr;
}
#[unsafe(no_mangle)]
pub static mut yychar: ::core::ffi::c_int = 0;
#[unsafe(no_mangle)]
pub static mut yylval: YYSTYPE = YYSTYPE {
    token: ::core::ptr::null_mut::<::core::ffi::c_char>(),
};
#[unsafe(no_mangle)]
pub static mut yynerrs: ::core::ffi::c_int = 0;
unsafe extern "C" fn yyparse() -> ::core::ffi::c_int {
    let mut yystate: yy_state_fast_t = 0 as yy_state_fast_t;
    let mut yyerrstatus: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut yystacksize: ::core::ffi::c_long = YYINITDEPTH as ::core::ffi::c_long;
    let mut yyssa: [yy_state_t; 200] = [0; 200];
    let mut yyss: *mut yy_state_t = &raw mut yyssa as *mut yy_state_t;
    let mut yyssp: *mut yy_state_t = yyss;
    let mut yyvsa: [YYSTYPE; 200] = [YYSTYPE {
        token: ::core::ptr::null_mut::<::core::ffi::c_char>(),
    }; 200];
    let mut yyvs: *mut YYSTYPE = &raw mut yyvsa as *mut YYSTYPE;
    let mut yyvsp: *mut YYSTYPE = yyvs;
    let mut yyn: ::core::ffi::c_int = 0;
    let mut yyresult: ::core::ffi::c_int = 0;
    let mut yytoken: yysymbol_kind_t = yysymbol_kind_t::YYSYMBOL_YYEMPTY;
    let mut yyval: YYSTYPE = YYSTYPE {
        token: ::core::ptr::null_mut::<::core::ffi::c_char>(),
    };
    let mut yylen: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    yychar = YYEMPTY;
    '_yyreturnlab: {
        '_yyabortlab: {
            loop {
                (false
                    && (0 as ::core::ffi::c_int <= yystate && yystate < 75 as ::core::ffi::c_int))
                    as ::core::ffi::c_int;
                *yyssp = yystate as yy_state_t;
                if yyss
                    .offset(yystacksize as isize)
                    .offset(-(1 as ::core::ffi::c_int as isize))
                    <= yyssp
                {
                    let mut yysize: ::core::ffi::c_long =
                        yyssp.offset_from(yyss) as ::core::ffi::c_long + 1 as ::core::ffi::c_long;
                    if YYMAXDEPTH as ::core::ffi::c_long <= yystacksize {
                        break;
                    }
                    yystacksize *= 2 as ::core::ffi::c_long;
                    if (YYMAXDEPTH as ::core::ffi::c_long) < yystacksize {
                        yystacksize = YYMAXDEPTH as ::core::ffi::c_long;
                    }
                    let mut yyss1: *mut yy_state_t = yyss;
                    let mut yyptr: *mut yyalloc = malloc(
                        (yystacksize
                            * (::core::mem::size_of::<yy_state_t>() as ::core::ffi::c_long
                                + ::core::mem::size_of::<YYSTYPE>() as ::core::ffi::c_long)
                            + (::core::mem::size_of::<yyalloc>() as ::core::ffi::c_long
                                - 1 as ::core::ffi::c_long)) as size_t,
                    ) as *mut yyalloc;
                    if yyptr.is_null() {
                        break;
                    }
                    let mut yynewbytes: ::core::ffi::c_long = 0;
                    memcpy(
                        &raw mut (*yyptr).yyss_alloc as *mut ::core::ffi::c_void,
                        yyss as *const ::core::ffi::c_void,
                        (yysize as usize).wrapping_mul(::core::mem::size_of::<yy_state_t>())
                            as size_t,
                    );
                    yyss = &raw mut (*yyptr).yyss_alloc;
                    yynewbytes = yystacksize
                        * ::core::mem::size_of::<yy_state_t>() as ::core::ffi::c_long
                        + YYSTACK_GAP_MAXIMUM;
                    yyptr = yyptr.offset(
                        (yynewbytes / ::core::mem::size_of::<yyalloc>() as ::core::ffi::c_long)
                            as isize,
                    );
                    let mut yynewbytes_0: ::core::ffi::c_long = 0;
                    memcpy(
                        &raw mut (*yyptr).yyvs_alloc as *mut ::core::ffi::c_void,
                        yyvs as *const ::core::ffi::c_void,
                        (yysize as usize).wrapping_mul(::core::mem::size_of::<YYSTYPE>()) as size_t,
                    );
                    yyvs = &raw mut (*yyptr).yyvs_alloc;
                    yynewbytes_0 = yystacksize
                        * ::core::mem::size_of::<YYSTYPE>() as ::core::ffi::c_long
                        + YYSTACK_GAP_MAXIMUM;
                    yyptr = yyptr.offset(
                        (yynewbytes_0 / ::core::mem::size_of::<yyalloc>() as ::core::ffi::c_long)
                            as isize,
                    );
                    if yyss1 != &raw mut yyssa as *mut yy_state_t {
                        free(yyss1 as *mut ::core::ffi::c_void);
                    }
                    yyssp = yyss
                        .offset(yysize as isize)
                        .offset(-(1 as ::core::ffi::c_int as isize));
                    yyvsp = yyvs
                        .offset(yysize as isize)
                        .offset(-(1 as ::core::ffi::c_int as isize));
                    if yyss
                        .offset(yystacksize as isize)
                        .offset(-(1 as ::core::ffi::c_int as isize))
                        <= yyssp
                    {
                        break '_yyabortlab;
                    }
                }
                if yystate == YYFINAL {
                    yyresult = 0 as ::core::ffi::c_int;
                    break '_yyreturnlab;
                } else {
                    yyn = yypact[yystate as usize] as ::core::ffi::c_int;
                    '_yynewstate: {
                        '_yyreduce: {
                            '_yyerrlab1: {
                                if yyn != YYPACT_NINF {
                                    if yychar == YYEMPTY {
                                        yychar = yylex();
                                    }
                                    if yychar <= YYEOF {
                                        yychar = YYEOF;
                                        yytoken = yysymbol_kind_t::YYSYMBOL_YYEOF;
                                    } else if yychar == YYerror {
                                        yychar = YYUNDEF;
                                        yytoken = yysymbol_kind_t::YYSYMBOL_YYerror;
                                        break '_yyerrlab1;
                                    } else {
                                        yytoken = yysymbol_kind_t(
                                            if 0 as ::core::ffi::c_int <= yychar
                                                && yychar <= YYMAXUTOK
                                            {
                                                yysymbol_kind_t(
                                                    yytranslate[yychar as usize]
                                                        as ::core::ffi::c_int,
                                                )
                                                .0
                                            } else {
                                                yysymbol_kind_t::YYSYMBOL_YYUNDEF.0
                                            },
                                        );
                                    }
                                    yyn += yytoken.0;
                                    if !(yyn < 0 as ::core::ffi::c_int
                                        || YYLAST < yyn
                                        || yycheck[yyn as usize] as ::core::ffi::c_int != yytoken.0)
                                    {
                                        yyn = yytable[yyn as usize] as ::core::ffi::c_int;
                                        if yyn <= 0 as ::core::ffi::c_int {
                                            yyn = -yyn;
                                            break '_yyreduce;
                                        } else {
                                            if yyerrstatus != 0 {
                                                yyerrstatus -= 1;
                                            }
                                            yystate = yyn as yy_state_fast_t;
                                            yyvsp = yyvsp.offset(1);
                                            *yyvsp = yylval;
                                            yychar = YYEMPTY;
                                            break '_yynewstate;
                                        }
                                    }
                                }
                                yyn = yydefact[yystate as usize] as ::core::ffi::c_int;
                                if yyn == 0 as ::core::ffi::c_int {
                                    yytoken = yysymbol_kind_t(if yychar == YYEMPTY {
                                        yysymbol_kind_t::YYSYMBOL_YYEMPTY.0
                                    } else if 0 as ::core::ffi::c_int <= yychar
                                        && yychar <= YYMAXUTOK
                                    {
                                        yysymbol_kind_t(
                                            yytranslate[yychar as usize] as ::core::ffi::c_int,
                                        )
                                        .0
                                    } else {
                                        yysymbol_kind_t::YYSYMBOL_YYUNDEF.0
                                    });
                                    if yyerrstatus == 0 {
                                        yynerrs += 1;
                                        yyerror(|message| {
                                            message.bytes(b"syntax error");
                                        });
                                    }
                                    if yyerrstatus == 3 as ::core::ffi::c_int {
                                        if yychar <= YYEOF {
                                            if yychar == YYEOF {
                                                break '_yyabortlab;
                                            }
                                        } else {
                                            yydestruct(
                                                b"Error: discarding\0".as_ptr()
                                                    as *const ::core::ffi::c_char,
                                                yytoken,
                                                &raw mut yylval,
                                            );
                                            yychar = YYEMPTY;
                                        }
                                    }
                                } else {
                                    break '_yyreduce;
                                }
                            }
                            yyerrstatus = 3 as ::core::ffi::c_int;
                            loop {
                                yyn = yypact[yystate as usize] as ::core::ffi::c_int;
                                if !(yyn == YYPACT_NINF) {
                                    yyn += yysymbol_kind_t::YYSYMBOL_YYerror.0;
                                    if 0 as ::core::ffi::c_int <= yyn
                                        && yyn <= YYLAST
                                        && yycheck[yyn as usize] as ::core::ffi::c_int
                                            == yysymbol_kind_t::YYSYMBOL_YYerror.0
                                    {
                                        yyn = yytable[yyn as usize] as ::core::ffi::c_int;
                                        if (0 as ::core::ffi::c_int) < yyn {
                                            break;
                                        }
                                    }
                                }
                                if yyssp == yyss {
                                    break '_yyabortlab;
                                }
                                yydestruct(
                                    b"Error: popping\0".as_ptr() as *const ::core::ffi::c_char,
                                    yysymbol_kind_t(yystos[yystate as usize] as ::core::ffi::c_int),
                                    yyvsp,
                                );
                                yyvsp = yyvsp.offset(-(1 as ::core::ffi::c_int as isize));
                                yyssp = yyssp.offset(-(1 as ::core::ffi::c_int as isize));
                                yystate = *yyssp as yy_state_fast_t;
                            }
                            yyvsp = yyvsp.offset(1);
                            *yyvsp = yylval;
                            yystate = yyn as yy_state_fast_t;
                            break '_yynewstate;
                        }
                        yylen = yyr2[yyn as usize] as ::core::ffi::c_int;
                        yyval = *yyvsp.offset((1 as ::core::ffi::c_int - yylen) as isize);
                        match yyn {
                            3 => {
                                let mut ps: *mut cmd_parse_state = &raw mut parse_state;
                                (*ps).commands = (*yyvsp.offset(0isize)).commands;
                            }
                            4 => {
                                yyval.commands = (*yyvsp.offset(-1isize)).commands;
                            }
                            5 => {
                                yyval.commands = (*yyvsp.offset(-2isize)).commands;
                                if !(*(*yyvsp.offset(-1isize)).commands).tqh_first.is_null() {
                                    *(*yyval.commands).tqh_last =
                                        (*(*yyvsp.offset(-1isize)).commands).tqh_first;
                                    (*(*(*yyvsp.offset(-1isize)).commands).tqh_first)
                                        .entry
                                        .tqe_prev = (*yyval.commands).tqh_last;
                                    (*yyval.commands).tqh_last =
                                        (*(*yyvsp.offset(-1isize)).commands).tqh_last;
                                    (*(*yyvsp.offset(-1isize)).commands).tqh_first =
                                        ::core::ptr::null_mut::<cmd_parse_command>();
                                    (*(*yyvsp.offset(-1isize)).commands).tqh_last =
                                        &raw mut (*(*yyvsp.offset(-1isize)).commands).tqh_first;
                                }
                                free((*yyvsp.offset(-1isize)).commands as *mut ::core::ffi::c_void);
                            }
                            6 => {
                                yyval.commands =
                                    xmalloc(::core::mem::size_of::<cmd_parse_commands>())
                                        as *mut cmd_parse_commands;
                                (*yyval.commands).tqh_first =
                                    ::core::ptr::null_mut::<cmd_parse_command>();
                                (*yyval.commands).tqh_last = &raw mut (*yyval.commands).tqh_first;
                            }
                            7 => {
                                yyval.commands =
                                    xmalloc(::core::mem::size_of::<cmd_parse_commands>())
                                        as *mut cmd_parse_commands;
                                (*yyval.commands).tqh_first =
                                    ::core::ptr::null_mut::<cmd_parse_command>();
                                (*yyval.commands).tqh_last = &raw mut (*yyval.commands).tqh_first;
                            }
                            8 => {
                                let mut ps_0: *mut cmd_parse_state = &raw mut parse_state;
                                if (*ps_0).scope.is_null() || (*(*ps_0).scope).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(0isize)).commands;
                                } else {
                                    yyval.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(0isize)).commands);
                                }
                            }
                            9 => {
                                let mut ps_1: *mut cmd_parse_state = &raw mut parse_state;
                                if (*ps_1).scope.is_null() || (*(*ps_1).scope).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(0isize)).commands;
                                } else {
                                    yyval.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(0isize)).commands);
                                }
                            }
                            10 => {
                                yyval.token = (*yyvsp.offset(0isize)).token;
                            }
                            11 => {
                                yyval.token = (*yyvsp.offset(0isize)).token;
                            }
                            12 => {
                                let mut ps_2: *mut cmd_parse_state = &raw mut parse_state;
                                let mut pi: *mut cmd_parse_input = (*ps_2).input;
                                let mut ft: *mut format_tree =
                                    ::core::ptr::null_mut::<format_tree>();
                                let mut c: *mut client = (*pi).c;
                                let mut fsp: *mut cmd_find_state =
                                    ::core::ptr::null_mut::<cmd_find_state>();
                                let mut fs: cmd_find_state = cmd_find_state {
                                    flags: 0,
                                    current: ::core::ptr::null_mut::<cmd_find_state>(),
                                    s: ::core::ptr::null_mut::<session>(),
                                    wl: ::core::ptr::null_mut::<winlink>(),
                                    w: ::core::ptr::null_mut::<window>(),
                                    wp: ::core::ptr::null_mut::<window_pane>(),
                                    idx: 0,
                                };
                                if cmd_find_valid_state(&raw mut (*pi).fs) != 0 {
                                    fsp = &raw mut (*pi).fs;
                                } else {
                                    cmd_find_from_client(&raw mut fs, c, 0 as ::core::ffi::c_int);
                                    fsp = &raw mut fs;
                                }
                                ft = format_create_no_jobs(c, (*pi).item, FORMAT_NONE, 0);
                                format_defaults(ft, c, (*fsp).s, (*fsp).wl, (*fsp).wp);
                                yyval.token = format_expand(ft, (*yyvsp.offset(0isize)).token);
                                format_free(ft);
                                free((*yyvsp.offset(0isize)).token as *mut ::core::ffi::c_void);
                            }
                            15 => {
                                let mut ps_3: *mut cmd_parse_state = &raw mut parse_state;
                                let mut flags_0: ::core::ffi::c_int = (*(*ps_3).input).flags;
                                let mut flag: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
                                let mut scope: *mut cmd_parse_scope =
                                    ::core::ptr::null_mut::<cmd_parse_scope>();
                                if !(*ps_3).scope.is_null() {
                                    flag = (*(*ps_3).scope).flag;
                                    scope = (*ps_3).stack.tqh_first;
                                    while !scope.is_null() {
                                        flag =
                                            (flag != 0 && (*scope).flag != 0) as ::core::ffi::c_int;
                                        scope = (*scope).entry.tqe_next;
                                    }
                                }
                                if strlen((*yyvsp.offset(0isize)).token)
                                    > CMD_PARSE_MAX_ENVIRON_LEN as size_t
                                {
                                    yyerror(|message| {
                                        message.bytes(b"environment variable is too long");
                                    });
                                    break '_yyabortlab;
                                } else {
                                    if !flags_0 & CMD_PARSE_PARSEONLY != 0 && flag != 0 {
                                        environment::put(
                                            global_environ,
                                            (*yyvsp.offset(0isize)).token,
                                            false,
                                        );
                                    }
                                    free((*yyvsp.offset(0isize)).token as *mut ::core::ffi::c_void);
                                }
                            }
                            16 => {
                                let mut ps_4: *mut cmd_parse_state = &raw mut parse_state;
                                let mut flags_1: ::core::ffi::c_int = (*(*ps_4).input).flags;
                                let mut flag_0: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
                                let mut scope_0: *mut cmd_parse_scope =
                                    ::core::ptr::null_mut::<cmd_parse_scope>();
                                if !(*ps_4).scope.is_null() {
                                    flag_0 = (*(*ps_4).scope).flag;
                                    scope_0 = (*ps_4).stack.tqh_first;
                                    while !scope_0.is_null() {
                                        flag_0 = (flag_0 != 0 && (*scope_0).flag != 0)
                                            as ::core::ffi::c_int;
                                        scope_0 = (*scope_0).entry.tqe_next;
                                    }
                                }
                                if strlen((*yyvsp.offset(0isize)).token)
                                    > CMD_PARSE_MAX_ENVIRON_LEN as size_t
                                {
                                    yyerror(|message| {
                                        message.bytes(b"environment variable is too long");
                                    });
                                    break '_yyabortlab;
                                } else {
                                    if !flags_1 & CMD_PARSE_PARSEONLY != 0 && flag_0 != 0 {
                                        environment::put(
                                            global_environ,
                                            (*yyvsp.offset(0isize)).token,
                                            true,
                                        );
                                    }
                                    free((*yyvsp.offset(0isize)).token as *mut ::core::ffi::c_void);
                                }
                            }
                            17 => {
                                let mut ps_5: *mut cmd_parse_state = &raw mut parse_state;
                                let mut scope_1: *mut cmd_parse_scope =
                                    ::core::ptr::null_mut::<cmd_parse_scope>();
                                scope_1 = xmalloc(::core::mem::size_of::<cmd_parse_scope>())
                                    as *mut cmd_parse_scope;
                                (*scope_1).flag = format_true((*yyvsp.offset(0isize)).token);
                                yyval.flag = (*scope_1).flag;
                                free((*yyvsp.offset(0isize)).token as *mut ::core::ffi::c_void);
                                if !(*ps_5).scope.is_null() {
                                    (*(*ps_5).scope).entry.tqe_next = (*ps_5).stack.tqh_first;
                                    if !(*(*ps_5).scope).entry.tqe_next.is_null() {
                                        (*(*ps_5).stack.tqh_first).entry.tqe_prev =
                                            &raw mut (*(*ps_5).scope).entry.tqe_next;
                                    } else {
                                        (*ps_5).stack.tqh_last =
                                            &raw mut (*(*ps_5).scope).entry.tqe_next;
                                    }
                                    (*ps_5).stack.tqh_first = (*ps_5).scope;
                                    (*(*ps_5).scope).entry.tqe_prev =
                                        &raw mut (*ps_5).stack.tqh_first;
                                }
                                (*ps_5).scope = scope_1;
                            }
                            18 => {
                                let mut ps_6: *mut cmd_parse_state = &raw mut parse_state;
                                let mut scope_2: *mut cmd_parse_scope =
                                    ::core::ptr::null_mut::<cmd_parse_scope>();
                                scope_2 = xmalloc(::core::mem::size_of::<cmd_parse_scope>())
                                    as *mut cmd_parse_scope;
                                (*scope_2).flag =
                                    ((*(*ps_6).scope).flag == 0) as ::core::ffi::c_int;
                                free((*ps_6).scope as *mut ::core::ffi::c_void);
                                (*ps_6).scope = scope_2;
                            }
                            19 => {
                                let mut ps_7: *mut cmd_parse_state = &raw mut parse_state;
                                let mut scope_3: *mut cmd_parse_scope =
                                    ::core::ptr::null_mut::<cmd_parse_scope>();
                                scope_3 = xmalloc(::core::mem::size_of::<cmd_parse_scope>())
                                    as *mut cmd_parse_scope;
                                (*scope_3).flag = format_true((*yyvsp.offset(0isize)).token);
                                yyval.flag = (*scope_3).flag;
                                free((*yyvsp.offset(0isize)).token as *mut ::core::ffi::c_void);
                                free((*ps_7).scope as *mut ::core::ffi::c_void);
                                (*ps_7).scope = scope_3;
                            }
                            20 => {
                                let mut ps_8: *mut cmd_parse_state = &raw mut parse_state;
                                free((*ps_8).scope as *mut ::core::ffi::c_void);
                                (*ps_8).scope = (*ps_8).stack.tqh_first;
                                if !(*ps_8).scope.is_null() {
                                    if !(*(*ps_8).scope).entry.tqe_next.is_null() {
                                        (*(*(*ps_8).scope).entry.tqe_next).entry.tqe_prev =
                                            (*(*ps_8).scope).entry.tqe_prev;
                                    } else {
                                        (*ps_8).stack.tqh_last = (*(*ps_8).scope).entry.tqe_prev;
                                    }
                                    *(*(*ps_8).scope).entry.tqe_prev =
                                        (*(*ps_8).scope).entry.tqe_next;
                                }
                            }
                            21 => {
                                if (*yyvsp.offset(-3isize)).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-1isize)).commands;
                                } else {
                                    yyval.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                }
                            }
                            22 => {
                                if (*yyvsp.offset(-6isize)).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-4isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                } else {
                                    yyval.commands = (*yyvsp.offset(-1isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-4isize)).commands);
                                }
                            }
                            23 => {
                                if (*yyvsp.offset(-4isize)).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-2isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).elif.commands);
                                } else if (*yyvsp.offset(-1isize)).elif.flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-1isize)).elif.commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-2isize)).commands);
                                } else {
                                    yyval.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(-2isize)).commands);
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).elif.commands);
                                }
                            }
                            24 => {
                                if (*yyvsp.offset(-7isize)).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-5isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-4isize)).elif.commands);
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                } else if (*yyvsp.offset(-4isize)).elif.flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-4isize)).elif.commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-5isize)).commands);
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                } else {
                                    yyval.commands = (*yyvsp.offset(-1isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-5isize)).commands);
                                    cmd_parse_free_commands((*yyvsp.offset(-4isize)).elif.commands);
                                }
                            }
                            25 => {
                                if (*yyvsp.offset(-2isize)).flag != 0 {
                                    yyval.elif.flag = 1 as ::core::ffi::c_int;
                                    yyval.elif.commands = (*yyvsp.offset(0isize)).commands;
                                } else {
                                    yyval.elif.flag = 0 as ::core::ffi::c_int;
                                    yyval.elif.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(0isize)).commands);
                                }
                            }
                            26 => {
                                if (*yyvsp.offset(-3isize)).flag != 0 {
                                    yyval.elif.flag = 1 as ::core::ffi::c_int;
                                    yyval.elif.commands = (*yyvsp.offset(-1isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(0isize)).elif.commands);
                                } else if (*yyvsp.offset(0isize)).elif.flag != 0 {
                                    yyval.elif.flag = 1 as ::core::ffi::c_int;
                                    yyval.elif.commands = (*yyvsp.offset(0isize)).elif.commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                } else {
                                    yyval.elif.flag = 0 as ::core::ffi::c_int;
                                    yyval.elif.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                    cmd_parse_free_commands((*yyvsp.offset(0isize)).elif.commands);
                                }
                            }
                            27 => {
                                let mut ps_9: *mut cmd_parse_state = &raw mut parse_state;
                                yyval.commands = cmd_parse_new_commands();
                                if !(*(*yyvsp.offset(0isize)).command)
                                    .arguments
                                    .tqh_first
                                    .is_null()
                                    && ((*ps_9).scope.is_null() || (*(*ps_9).scope).flag != 0)
                                {
                                    (*(*yyvsp.offset(0isize)).command).entry.tqe_next =
                                        ::core::ptr::null_mut::<cmd_parse_command>();
                                    (*(*yyvsp.offset(0isize)).command).entry.tqe_prev =
                                        (*yyval.commands).tqh_last;
                                    *(*yyval.commands).tqh_last = (*yyvsp.offset(0isize)).command;
                                    (*yyval.commands).tqh_last =
                                        &raw mut (*(*yyvsp.offset(0isize)).command).entry.tqe_next;
                                } else {
                                    cmd_parse_free_command((*yyvsp.offset(0isize)).command);
                                }
                            }
                            28 => {
                                yyval.commands = (*yyvsp.offset(-1isize)).commands;
                            }
                            29 => {
                                yyval.commands = (*yyvsp.offset(-2isize)).commands;
                                if !(*(*yyvsp.offset(0isize)).commands).tqh_first.is_null() {
                                    *(*yyval.commands).tqh_last =
                                        (*(*yyvsp.offset(0isize)).commands).tqh_first;
                                    (*(*(*yyvsp.offset(0isize)).commands).tqh_first)
                                        .entry
                                        .tqe_prev = (*yyval.commands).tqh_last;
                                    (*yyval.commands).tqh_last =
                                        (*(*yyvsp.offset(0isize)).commands).tqh_last;
                                    (*(*yyvsp.offset(0isize)).commands).tqh_first =
                                        ::core::ptr::null_mut::<cmd_parse_command>();
                                    (*(*yyvsp.offset(0isize)).commands).tqh_last =
                                        &raw mut (*(*yyvsp.offset(0isize)).commands).tqh_first;
                                }
                                free((*yyvsp.offset(0isize)).commands as *mut ::core::ffi::c_void);
                            }
                            30 => {
                                let mut ps_10: *mut cmd_parse_state = &raw mut parse_state;
                                if !(*(*yyvsp.offset(0isize)).command)
                                    .arguments
                                    .tqh_first
                                    .is_null()
                                    && ((*ps_10).scope.is_null() || (*(*ps_10).scope).flag != 0)
                                {
                                    yyval.commands = (*yyvsp.offset(-2isize)).commands;
                                    (*(*yyvsp.offset(0isize)).command).entry.tqe_next =
                                        ::core::ptr::null_mut::<cmd_parse_command>();
                                    (*(*yyvsp.offset(0isize)).command).entry.tqe_prev =
                                        (*yyval.commands).tqh_last;
                                    *(*yyval.commands).tqh_last = (*yyvsp.offset(0isize)).command;
                                    (*yyval.commands).tqh_last =
                                        &raw mut (*(*yyvsp.offset(0isize)).command).entry.tqe_next;
                                } else {
                                    yyval.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(-2isize)).commands);
                                    cmd_parse_free_command((*yyvsp.offset(0isize)).command);
                                }
                            }
                            31 => {
                                yyval.commands = (*yyvsp.offset(0isize)).commands;
                            }
                            32 => {
                                let mut ps_11: *mut cmd_parse_state = &raw mut parse_state;
                                yyval.command = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_command>(),
                                )
                                    as *mut cmd_parse_command;
                                (*yyval.command).line = (*(*ps_11).input).line;
                                (*yyval.command).arguments.tqh_first =
                                    ::core::ptr::null_mut::<cmd_parse_argument>();
                                (*yyval.command).arguments.tqh_last =
                                    &raw mut (*yyval.command).arguments.tqh_first;
                            }
                            33 => {
                                let mut ps_12: *mut cmd_parse_state = &raw mut parse_state;
                                let mut arg: *mut cmd_parse_argument =
                                    ::core::ptr::null_mut::<cmd_parse_argument>();
                                yyval.command = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_command>(),
                                )
                                    as *mut cmd_parse_command;
                                (*yyval.command).line = (*(*ps_12).input).line;
                                (*yyval.command).arguments.tqh_first =
                                    ::core::ptr::null_mut::<cmd_parse_argument>();
                                (*yyval.command).arguments.tqh_last =
                                    &raw mut (*yyval.command).arguments.tqh_first;
                                arg = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_argument>(),
                                ) as *mut cmd_parse_argument;
                                (*arg).r#type = cmd_parse_argument_type::CMD_PARSE_STRING;
                                (*arg).string = (*yyvsp.offset(0isize)).token;
                                (*arg).entry.tqe_next = (*yyval.command).arguments.tqh_first;
                                if !(*arg).entry.tqe_next.is_null() {
                                    (*(*yyval.command).arguments.tqh_first).entry.tqe_prev =
                                        &raw mut (*arg).entry.tqe_next;
                                } else {
                                    (*yyval.command).arguments.tqh_last =
                                        &raw mut (*arg).entry.tqe_next;
                                }
                                (*yyval.command).arguments.tqh_first = arg;
                                (*arg).entry.tqe_prev =
                                    &raw mut (*yyval.command).arguments.tqh_first;
                            }
                            34 => {
                                let mut ps_13: *mut cmd_parse_state = &raw mut parse_state;
                                let mut arg_0: *mut cmd_parse_argument =
                                    ::core::ptr::null_mut::<cmd_parse_argument>();
                                yyval.command = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_command>(),
                                )
                                    as *mut cmd_parse_command;
                                (*yyval.command).line = (*(*ps_13).input).line;
                                (*yyval.command).arguments.tqh_first =
                                    ::core::ptr::null_mut::<cmd_parse_argument>();
                                (*yyval.command).arguments.tqh_last =
                                    &raw mut (*yyval.command).arguments.tqh_first;
                                if !(*(*yyvsp.offset(0isize)).arguments).tqh_first.is_null() {
                                    *(*yyval.command).arguments.tqh_last =
                                        (*(*yyvsp.offset(0isize)).arguments).tqh_first;
                                    (*(*(*yyvsp.offset(0isize)).arguments).tqh_first)
                                        .entry
                                        .tqe_prev = (*yyval.command).arguments.tqh_last;
                                    (*yyval.command).arguments.tqh_last =
                                        (*(*yyvsp.offset(0isize)).arguments).tqh_last;
                                    (*(*yyvsp.offset(0isize)).arguments).tqh_first =
                                        ::core::ptr::null_mut::<cmd_parse_argument>();
                                    (*(*yyvsp.offset(0isize)).arguments).tqh_last =
                                        &raw mut (*(*yyvsp.offset(0isize)).arguments).tqh_first;
                                }
                                free((*yyvsp.offset(0isize)).arguments as *mut ::core::ffi::c_void);
                                arg_0 = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_argument>(),
                                )
                                    as *mut cmd_parse_argument;
                                (*arg_0).r#type = cmd_parse_argument_type::CMD_PARSE_STRING;
                                (*arg_0).string = (*yyvsp.offset(-1isize)).token;
                                (*arg_0).entry.tqe_next = (*yyval.command).arguments.tqh_first;
                                if !(*arg_0).entry.tqe_next.is_null() {
                                    (*(*yyval.command).arguments.tqh_first).entry.tqe_prev =
                                        &raw mut (*arg_0).entry.tqe_next;
                                } else {
                                    (*yyval.command).arguments.tqh_last =
                                        &raw mut (*arg_0).entry.tqe_next;
                                }
                                (*yyval.command).arguments.tqh_first = arg_0;
                                (*arg_0).entry.tqe_prev =
                                    &raw mut (*yyval.command).arguments.tqh_first;
                            }
                            35 => {
                                if (*yyvsp.offset(-2isize)).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-1isize)).commands;
                                } else {
                                    yyval.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                }
                            }
                            36 => {
                                if (*yyvsp.offset(-4isize)).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-3isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                } else {
                                    yyval.commands = (*yyvsp.offset(-1isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-3isize)).commands);
                                }
                            }
                            37 => {
                                if (*yyvsp.offset(-3isize)).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-2isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).elif.commands);
                                } else if (*yyvsp.offset(-1isize)).elif.flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-1isize)).elif.commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-2isize)).commands);
                                } else {
                                    yyval.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(-2isize)).commands);
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).elif.commands);
                                }
                            }
                            38 => {
                                if (*yyvsp.offset(-5isize)).flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-4isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-3isize)).elif.commands);
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                } else if (*yyvsp.offset(-3isize)).elif.flag != 0 {
                                    yyval.commands = (*yyvsp.offset(-3isize)).elif.commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-4isize)).commands);
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                } else {
                                    yyval.commands = (*yyvsp.offset(-1isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-4isize)).commands);
                                    cmd_parse_free_commands((*yyvsp.offset(-3isize)).elif.commands);
                                }
                            }
                            39 => {
                                if (*yyvsp.offset(-1isize)).flag != 0 {
                                    yyval.elif.flag = 1 as ::core::ffi::c_int;
                                    yyval.elif.commands = (*yyvsp.offset(0isize)).commands;
                                } else {
                                    yyval.elif.flag = 0 as ::core::ffi::c_int;
                                    yyval.elif.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(0isize)).commands);
                                }
                            }
                            40 => {
                                if (*yyvsp.offset(-2isize)).flag != 0 {
                                    yyval.elif.flag = 1 as ::core::ffi::c_int;
                                    yyval.elif.commands = (*yyvsp.offset(-1isize)).commands;
                                    cmd_parse_free_commands((*yyvsp.offset(0isize)).elif.commands);
                                } else if (*yyvsp.offset(0isize)).elif.flag != 0 {
                                    yyval.elif.flag = 1 as ::core::ffi::c_int;
                                    yyval.elif.commands = (*yyvsp.offset(0isize)).elif.commands;
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                } else {
                                    yyval.elif.flag = 0 as ::core::ffi::c_int;
                                    yyval.elif.commands = cmd_parse_new_commands();
                                    cmd_parse_free_commands((*yyvsp.offset(-1isize)).commands);
                                    cmd_parse_free_commands((*yyvsp.offset(0isize)).elif.commands);
                                }
                            }
                            41 => {
                                yyval.arguments = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_arguments>(),
                                )
                                    as *mut cmd_parse_arguments;
                                (*yyval.arguments).tqh_first =
                                    ::core::ptr::null_mut::<cmd_parse_argument>();
                                (*yyval.arguments).tqh_last = &raw mut (*yyval.arguments).tqh_first;
                                (*(*yyvsp.offset(0isize)).argument).entry.tqe_next =
                                    (*yyval.arguments).tqh_first;
                                if !(*(*yyvsp.offset(0isize)).argument).entry.tqe_next.is_null() {
                                    (*(*yyval.arguments).tqh_first).entry.tqe_prev =
                                        &raw mut (*(*yyvsp.offset(0isize)).argument).entry.tqe_next;
                                } else {
                                    (*yyval.arguments).tqh_last =
                                        &raw mut (*(*yyvsp.offset(0isize)).argument).entry.tqe_next;
                                }
                                (*yyval.arguments).tqh_first = (*yyvsp.offset(0isize)).argument;
                                (*(*yyvsp.offset(0isize)).argument).entry.tqe_prev =
                                    &raw mut (*yyval.arguments).tqh_first;
                            }
                            42 => {
                                (*(*yyvsp.offset(-1isize)).argument).entry.tqe_next =
                                    (*(*yyvsp.offset(0isize)).arguments).tqh_first;
                                if !(*(*yyvsp.offset(-1isize)).argument)
                                    .entry
                                    .tqe_next
                                    .is_null()
                                {
                                    (*(*(*yyvsp.offset(0isize)).arguments).tqh_first)
                                        .entry
                                        .tqe_prev = &raw mut (*(*yyvsp.offset(-1isize)).argument)
                                        .entry
                                        .tqe_next;
                                } else {
                                    (*(*yyvsp.offset(0isize)).arguments).tqh_last =
                                        &raw mut (*(*yyvsp.offset(-1isize)).argument)
                                            .entry
                                            .tqe_next;
                                }
                                (*(*yyvsp.offset(0isize)).arguments).tqh_first =
                                    (*yyvsp.offset(-1isize)).argument;
                                (*(*yyvsp.offset(-1isize)).argument).entry.tqe_prev =
                                    &raw mut (*(*yyvsp.offset(0isize)).arguments).tqh_first;
                                yyval.arguments = (*yyvsp.offset(0isize)).arguments;
                            }
                            43 => {
                                yyval.argument = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_argument>(),
                                )
                                    as *mut cmd_parse_argument;
                                (*yyval.argument).r#type =
                                    cmd_parse_argument_type::CMD_PARSE_STRING;
                                (*yyval.argument).string = (*yyvsp.offset(0isize)).token;
                            }
                            44 => {
                                yyval.argument = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_argument>(),
                                )
                                    as *mut cmd_parse_argument;
                                (*yyval.argument).r#type =
                                    cmd_parse_argument_type::CMD_PARSE_STRING;
                                (*yyval.argument).string = (*yyvsp.offset(0isize)).token;
                            }
                            45 => {
                                yyval.argument = xcalloc(
                                    1 as size_t,
                                    ::core::mem::size_of::<cmd_parse_argument>(),
                                )
                                    as *mut cmd_parse_argument;
                                (*yyval.argument).r#type =
                                    cmd_parse_argument_type::CMD_PARSE_COMMANDS;
                                (*yyval.argument).commands =
                                    (*yyvsp.offset(0isize)).commands as *mut cmd_parse_commands;
                            }
                            46 => {
                                yyval.commands = (*yyvsp.offset(-1isize)).commands;
                            }
                            47 => {
                                yyval.commands = (*yyvsp.offset(-2isize)).commands;
                                if !(*(*yyvsp.offset(-1isize)).commands).tqh_first.is_null() {
                                    *(*yyval.commands).tqh_last =
                                        (*(*yyvsp.offset(-1isize)).commands).tqh_first;
                                    (*(*(*yyvsp.offset(-1isize)).commands).tqh_first)
                                        .entry
                                        .tqe_prev = (*yyval.commands).tqh_last;
                                    (*yyval.commands).tqh_last =
                                        (*(*yyvsp.offset(-1isize)).commands).tqh_last;
                                    (*(*yyvsp.offset(-1isize)).commands).tqh_first =
                                        ::core::ptr::null_mut::<cmd_parse_command>();
                                    (*(*yyvsp.offset(-1isize)).commands).tqh_last =
                                        &raw mut (*(*yyvsp.offset(-1isize)).commands).tqh_first;
                                }
                                free((*yyvsp.offset(-1isize)).commands as *mut ::core::ffi::c_void);
                            }
                            _ => {}
                        }
                        yyvsp = yyvsp.offset(-(yylen as isize));
                        yyssp = yyssp.offset(-(yylen as isize));
                        yylen = 0 as ::core::ffi::c_int;
                        yyvsp = yyvsp.offset(1);
                        *yyvsp = yyval;
                        let yylhs: ::core::ffi::c_int =
                            yyr1[yyn as usize] as ::core::ffi::c_int - YYNTOKENS;
                        let yyi: ::core::ffi::c_int = yypgoto[yylhs as usize] as ::core::ffi::c_int
                            + *yyssp as ::core::ffi::c_int;
                        yystate = (if 0 as ::core::ffi::c_int <= yyi
                            && yyi <= YYLAST
                            && yycheck[yyi as usize] as ::core::ffi::c_int
                                == *yyssp as ::core::ffi::c_int
                        {
                            yytable[yyi as usize] as ::core::ffi::c_int
                        } else {
                            yydefgoto[yylhs as usize] as ::core::ffi::c_int
                        }) as yy_state_fast_t;
                    }
                    yyssp = yyssp.offset(1);
                }
            }
            yyerror(|message| {
                message.bytes(b"memory exhausted");
            });
            yyresult = 2 as ::core::ffi::c_int;
            break '_yyreturnlab;
        }
        yyresult = 1 as ::core::ffi::c_int;
    }
    if yychar != YYEMPTY {
        yytoken = yysymbol_kind_t(
            if 0 as ::core::ffi::c_int <= yychar && yychar <= YYMAXUTOK {
                yysymbol_kind_t(yytranslate[yychar as usize] as ::core::ffi::c_int).0
            } else {
                yysymbol_kind_t::YYSYMBOL_YYUNDEF.0
            },
        );
        yydestruct(
            b"Cleanup: discarding lookahead\0".as_ptr() as *const ::core::ffi::c_char,
            yytoken,
            &raw mut yylval,
        );
    }
    yyvsp = yyvsp.offset(-(yylen as isize));
    yyssp = yyssp.offset(-(yylen as isize));
    while yyssp != yyss {
        yydestruct(
            b"Cleanup: popping\0".as_ptr() as *const ::core::ffi::c_char,
            yysymbol_kind_t(yystos[*yyssp as ::core::ffi::c_int as usize] as ::core::ffi::c_int),
            yyvsp,
        );
        yyvsp = yyvsp.offset(-(1 as ::core::ffi::c_int as isize));
        yyssp = yyssp.offset(-(1 as ::core::ffi::c_int as isize));
    }
    if yyss != &raw mut yyssa as *mut yy_state_t {
        free(yyss as *mut ::core::ffi::c_void);
    }
    return yyresult;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_parse_from_arguments(
    mut values: *mut args_value,
    mut count: u_int,
    mut pi: *mut cmd_parse_input,
) -> *mut cmd_parse_result {
    static mut pr: cmd_parse_result = cmd_parse_result {
        status: cmd_parse_status::CMD_PARSE_ERROR,
        cmdlist: ::core::ptr::null_mut::<cmd_list>(),
        error: ::core::ptr::null_mut::<::core::ffi::c_char>(),
    };
    let mut input: cmd_parse_input = cmd_parse_input {
        flags: 0,
        file: ::core::ptr::null::<::core::ffi::c_char>(),
        line: 0,
        item: ::core::ptr::null_mut::<cmdq_item>(),
        c: ::core::ptr::null_mut::<client>(),
        fs: cmd_find_state {
            flags: 0,
            current: ::core::ptr::null_mut::<cmd_find_state>(),
            s: ::core::ptr::null_mut::<session>(),
            wl: ::core::ptr::null_mut::<winlink>(),
            w: ::core::ptr::null_mut::<window>(),
            wp: ::core::ptr::null_mut::<window_pane>(),
            idx: 0,
        },
    };
    let mut cmds: *mut cmd_parse_commands = ::core::ptr::null_mut::<cmd_parse_commands>();
    let mut cmd: *mut cmd_parse_command = ::core::ptr::null_mut::<cmd_parse_command>();
    let mut arg: *mut cmd_parse_argument = ::core::ptr::null_mut::<cmd_parse_argument>();
    let mut i: u_int = 0;
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut size: size_t = 0;
    let mut end: ::core::ffi::c_int = 0;
    if pi.is_null() {
        memset(
            &raw mut input as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            ::core::mem::size_of::<cmd_parse_input>(),
        );
        pi = &raw mut input;
    }
    memset(
        &raw mut pr as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<cmd_parse_result>(),
    );
    cmds = cmd_parse_new_commands();
    cmd =
        xcalloc(1 as size_t, ::core::mem::size_of::<cmd_parse_command>()) as *mut cmd_parse_command;
    (*cmd).line = (*pi).line;
    (*cmd).arguments.tqh_first = ::core::ptr::null_mut::<cmd_parse_argument>();
    (*cmd).arguments.tqh_last = &raw mut (*cmd).arguments.tqh_first;
    i = 0 as u_int;
    while i < count {
        end = 0 as ::core::ffi::c_int;
        if (*values.offset(i as isize)).r#type.0 == args_type::ARGS_STRING.0 {
            copy = xstrdup((*values.offset(i as isize)).c2rust_unnamed.string);
            size = strlen(copy);
            if size != 0 as size_t
                && *copy.offset(size.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                    == ';' as ::core::ffi::c_int
            {
                size = size.wrapping_sub(1);
                *copy.offset(size as isize) = '\0' as ::core::ffi::c_char;
                if size > 0 as size_t
                    && *copy.offset(size.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                        == '\\' as ::core::ffi::c_int
                {
                    *copy.offset(size.wrapping_sub(1 as size_t) as isize) =
                        ';' as ::core::ffi::c_char;
                } else {
                    end = 1 as ::core::ffi::c_int;
                }
            }
            if end == 0 || size != 0 as size_t {
                arg = xcalloc(1 as size_t, ::core::mem::size_of::<cmd_parse_argument>())
                    as *mut cmd_parse_argument;
                (*arg).r#type = cmd_parse_argument_type::CMD_PARSE_STRING;
                (*arg).string = copy;
                (*arg).entry.tqe_next = ::core::ptr::null_mut::<cmd_parse_argument>();
                (*arg).entry.tqe_prev = (*cmd).arguments.tqh_last;
                *(*cmd).arguments.tqh_last = arg;
                (*cmd).arguments.tqh_last = &raw mut (*arg).entry.tqe_next;
            } else {
                free(copy as *mut ::core::ffi::c_void);
            }
        } else if (*values.offset(i as isize)).r#type.0 == args_type::ARGS_COMMANDS.0 {
            arg = xcalloc(1 as size_t, ::core::mem::size_of::<cmd_parse_argument>())
                as *mut cmd_parse_argument;
            (*arg).r#type = cmd_parse_argument_type::CMD_PARSE_PARSED_COMMANDS;
            (*arg).cmdlist = (*values.offset(i as isize)).c2rust_unnamed.cmdlist;
            (*(*arg).cmdlist).references += 1;
            (*arg).entry.tqe_next = ::core::ptr::null_mut::<cmd_parse_argument>();
            (*arg).entry.tqe_prev = (*cmd).arguments.tqh_last;
            *(*cmd).arguments.tqh_last = arg;
            (*cmd).arguments.tqh_last = &raw mut (*arg).entry.tqe_next;
        } else {
            fatalx(b"unknown argument type\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if end != 0 {
            (*cmd).entry.tqe_next = ::core::ptr::null_mut::<cmd_parse_command>();
            (*cmd).entry.tqe_prev = (*cmds).tqh_last;
            *(*cmds).tqh_last = cmd;
            (*cmds).tqh_last = &raw mut (*cmd).entry.tqe_next;
            cmd = xcalloc(1 as size_t, ::core::mem::size_of::<cmd_parse_command>())
                as *mut cmd_parse_command;
            (*cmd).line = (*pi).line;
            (*cmd).arguments.tqh_first = ::core::ptr::null_mut::<cmd_parse_argument>();
            (*cmd).arguments.tqh_last = &raw mut (*cmd).arguments.tqh_first;
        }
        i = i.wrapping_add(1);
    }
    if !(*cmd).arguments.tqh_first.is_null() {
        (*cmd).entry.tqe_next = ::core::ptr::null_mut::<cmd_parse_command>();
        (*cmd).entry.tqe_prev = (*cmds).tqh_last;
        *(*cmds).tqh_last = cmd;
        (*cmds).tqh_last = &raw mut (*cmd).entry.tqe_next;
    } else {
        free(cmd as *mut ::core::ffi::c_void);
    }
    cmd_parse_build_commands(cmds, pi, &raw mut pr);
    cmd_parse_free_commands(cmds);
    return &raw mut pr;
}

/// Records the first parser diagnostic. Later calls are ignored so the first
/// error wins, matching the fixed tmux `yyerror`.
unsafe fn yyerror(build: impl FnOnce(&mut ByteWriter)) {
    let ps: *mut cmd_parse_state = &raw mut parse_state;
    if !(*ps).error.is_null() {
        return;
    }
    let pi: *mut cmd_parse_input = (*ps).input;
    (*ps).error = cmd_parse_get_error((*pi).file, (*pi).line, build);
}
unsafe extern "C" fn yylex_is_var(
    mut ch: ::core::ffi::c_char,
    mut first: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if ch as ::core::ffi::c_int == '=' as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if first != 0
        && *(*__ctype_b_loc()).offset(ch as u_char as ::core::ffi::c_int as isize)
            as ::core::ffi::c_int
            & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                as ::core::ffi::c_int
            != 0
    {
        return 0 as ::core::ffi::c_int;
    }
    return (*(*__ctype_b_loc()).offset(ch as u_char as ::core::ffi::c_int as isize)
        as ::core::ffi::c_int
        & C2Rust_Unnamed::_ISalnum.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
            as ::core::ffi::c_int
        != 0
        || ch as ::core::ffi::c_int == '_' as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn yylex_append(
    mut buf: *mut *mut ::core::ffi::c_char,
    mut len: *mut size_t,
    mut add: *const ::core::ffi::c_char,
    mut addlen: size_t,
) {
    if addlen > (SIZE_MAX as size_t).wrapping_sub(1 as size_t)
        || *len
            > (SIZE_MAX as size_t)
                .wrapping_sub(1 as size_t)
                .wrapping_sub(addlen)
    {
        fatalx(b"buffer is too big\0".as_ptr() as *const ::core::ffi::c_char);
    }
    *buf = xrealloc(
        *buf as *mut ::core::ffi::c_void,
        (*len).wrapping_add(1 as size_t).wrapping_add(addlen),
    ) as *mut ::core::ffi::c_char;
    memcpy(
        (*buf).offset(*len as isize) as *mut ::core::ffi::c_void,
        add as *const ::core::ffi::c_void,
        addlen,
    );
    *len = (*len).wrapping_add(addlen);
}
unsafe extern "C" fn yylex_append1(
    mut buf: *mut *mut ::core::ffi::c_char,
    mut len: *mut size_t,
    mut add: ::core::ffi::c_char,
) {
    yylex_append(buf, len, &raw mut add, 1 as size_t);
}
unsafe extern "C" fn yylex_getc1() -> ::core::ffi::c_int {
    let mut ps: *mut cmd_parse_state = &raw mut parse_state;
    let mut ch: ::core::ffi::c_int = 0;
    if !(*ps).f.is_null() {
        ch = getc((*ps).f);
    } else if (*ps).off == (*ps).len {
        ch = EOF;
    } else {
        let c2rust_fresh0 = (*ps).off;
        (*ps).off = (*ps).off.wrapping_add(1);
        ch = *(*ps).buf.offset(c2rust_fresh0 as isize) as ::core::ffi::c_int;
    }
    return ch;
}
unsafe extern "C" fn yylex_ungetc(mut ch: ::core::ffi::c_int) {
    let mut ps: *mut cmd_parse_state = &raw mut parse_state;
    if !(*ps).f.is_null() {
        ungetc(ch, (*ps).f);
    } else if (*ps).off > 0 as size_t && ch != EOF {
        (*ps).off = (*ps).off.wrapping_sub(1);
    }
}
unsafe extern "C" fn yylex_getc() -> ::core::ffi::c_int {
    let mut ps: *mut cmd_parse_state = &raw mut parse_state;
    let mut ch: ::core::ffi::c_int = 0;
    if (*ps).escapes != 0 as u_int {
        (*ps).escapes = (*ps).escapes.wrapping_sub(1);
        return '\\' as ::core::ffi::c_int;
    }
    loop {
        ch = yylex_getc1();
        if ch == '\\' as ::core::ffi::c_int {
            (*ps).escapes = (*ps).escapes.wrapping_add(1);
        } else if ch == '\n' as ::core::ffi::c_int
            && (*ps).escapes.wrapping_rem(2 as u_int) == 1 as u_int
        {
            (*(*ps).input).line = (*(*ps).input).line.wrapping_add(1);
            (*ps).escapes = (*ps).escapes.wrapping_sub(1);
        } else {
            if (*ps).escapes != 0 as u_int {
                yylex_ungetc(ch);
                (*ps).escapes = (*ps).escapes.wrapping_sub(1);
                return '\\' as ::core::ffi::c_int;
            }
            return ch;
        }
    }
}
unsafe extern "C" fn yylex_get_word(mut ch: ::core::ffi::c_int) -> *mut ::core::ffi::c_char {
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    len = 0 as size_t;
    buf = xmalloc(1 as size_t) as *mut ::core::ffi::c_char;
    loop {
        yylex_append1(&raw mut buf, &raw mut len, ch as ::core::ffi::c_char);
        ch = yylex_getc();
        if !(ch != EOF
            && (strchr(b" \t\n\0".as_ptr() as *const ::core::ffi::c_char, ch)
                as *const ::core::ffi::c_char)
                .is_null())
        {
            break;
        }
    }
    yylex_ungetc(ch);
    *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"yylex_get_word\0".as_ptr() as *const ::core::ffi::c_char,
        buf,
    );
    return buf;
}
unsafe extern "C" fn yylex() -> ::core::ffi::c_int {
    let mut ps: *mut cmd_parse_state = &raw mut parse_state;
    let mut token: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ch: ::core::ffi::c_int = 0;
    let mut next: ::core::ffi::c_int = 0;
    let mut condition: ::core::ffi::c_int = 0;
    if (*ps).eol != 0 {
        (*(*ps).input).line = (*(*ps).input).line.wrapping_add(1);
    }
    (*ps).eol = 0 as ::core::ffi::c_int;
    condition = (*ps).condition;
    (*ps).condition = 0 as ::core::ffi::c_int;
    loop {
        ch = yylex_getc();
        if ch == EOF {
            if (*ps).eof != 0 {
                break;
            }
            (*ps).eof = 1 as ::core::ffi::c_int;
            return '\n' as ::core::ffi::c_int;
        } else {
            if ch == ' ' as ::core::ffi::c_int || ch == '\t' as ::core::ffi::c_int {
                continue;
            }
            if ch == '\r' as ::core::ffi::c_int {
                ch = yylex_getc();
                if ch != '\n' as ::core::ffi::c_int {
                    yylex_ungetc(ch);
                    ch = '\r' as ::core::ffi::c_int;
                }
            }
            if ch == '\n' as ::core::ffi::c_int {
                (*ps).eol = 1 as ::core::ffi::c_int;
                return '\n' as ::core::ffi::c_int;
            }
            if ch == ';' as ::core::ffi::c_int
                || ch == '{' as ::core::ffi::c_int
                || ch == '}' as ::core::ffi::c_int
            {
                return ch;
            }
            if ch == '#' as ::core::ffi::c_int {
                next = yylex_getc();
                if condition != 0 && next == '{' as ::core::ffi::c_int {
                    yylval.token = yylex_format();
                    if yylval.token.is_null() {
                        return ERROR;
                    }
                    return FORMAT;
                }
                while next != '\n' as ::core::ffi::c_int && next != EOF {
                    next = yylex_getc();
                }
                if next == '\n' as ::core::ffi::c_int {
                    (*(*ps).input).line = (*(*ps).input).line.wrapping_add(1);
                    return '\n' as ::core::ffi::c_int;
                }
            } else {
                if ch == '%' as ::core::ffi::c_int {
                    yylval.token = yylex_get_word('%' as ::core::ffi::c_int);
                    cp = yylval.token;
                    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                        if *cp as ::core::ffi::c_int != '%' as ::core::ffi::c_int
                            && *(*__ctype_b_loc())
                                .offset(*cp as u_char as ::core::ffi::c_int as isize)
                                as ::core::ffi::c_int
                                & C2Rust_Unnamed::_ISdigit.0 as ::core::ffi::c_int
                                    as ::core::ffi::c_ushort
                                    as ::core::ffi::c_int
                                == 0
                        {
                            break;
                        }
                        cp = cp.offset(1);
                    }
                    if *cp as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                        return TOKEN;
                    }
                    (*ps).condition = 1 as ::core::ffi::c_int;
                    if strcmp(
                        yylval.token,
                        b"%hidden\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                    {
                        free(yylval.token as *mut ::core::ffi::c_void);
                        return HIDDEN;
                    }
                    if strcmp(
                        yylval.token,
                        b"%if\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                    {
                        free(yylval.token as *mut ::core::ffi::c_void);
                        return IF;
                    }
                    if strcmp(
                        yylval.token,
                        b"%else\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                    {
                        free(yylval.token as *mut ::core::ffi::c_void);
                        return ELSE;
                    }
                    if strcmp(
                        yylval.token,
                        b"%elif\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                    {
                        free(yylval.token as *mut ::core::ffi::c_void);
                        return ELIF;
                    }
                    if strcmp(
                        yylval.token,
                        b"%endif\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0 as ::core::ffi::c_int
                    {
                        free(yylval.token as *mut ::core::ffi::c_void);
                        return ENDIF;
                    }
                    free(yylval.token as *mut ::core::ffi::c_void);
                    return ERROR;
                }
                token = yylex_token(ch);
                if token.is_null() {
                    return ERROR;
                }
                yylval.token = token;
                if !strchr(token, '=' as ::core::ffi::c_int).is_null()
                    && yylex_is_var(*token, 1 as ::core::ffi::c_int) != 0
                {
                    cp = token.offset(1 as ::core::ffi::c_int as isize);
                    while *cp as ::core::ffi::c_int != '=' as ::core::ffi::c_int {
                        if yylex_is_var(*cp, 0 as ::core::ffi::c_int) == 0 {
                            break;
                        }
                        cp = cp.offset(1);
                    }
                    if *cp as ::core::ffi::c_int == '=' as ::core::ffi::c_int {
                        return EQUALS;
                    }
                }
                return TOKEN;
            }
        }
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn yylex_format() -> *mut ::core::ffi::c_char {
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut ch: ::core::ffi::c_int = 0;
    let mut brackets: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    len = 0 as size_t;
    buf = xmalloc(1 as size_t) as *mut ::core::ffi::c_char;
    yylex_append(
        &raw mut buf,
        &raw mut len,
        b"#{\0".as_ptr() as *const ::core::ffi::c_char,
        2 as size_t,
    );
    '_error: {
        loop {
            ch = yylex_getc();
            if ch == EOF || ch == '\n' as ::core::ffi::c_int {
                break '_error;
            }
            if ch == '#' as ::core::ffi::c_int {
                ch = yylex_getc();
                if ch == EOF || ch == '\n' as ::core::ffi::c_int {
                    break '_error;
                }
                if ch == '{' as ::core::ffi::c_int {
                    brackets += 1;
                }
                yylex_append1(&raw mut buf, &raw mut len, '#' as ::core::ffi::c_char);
            } else if ch == '}' as ::core::ffi::c_int {
                if brackets != 0 as ::core::ffi::c_int && {
                    brackets -= 1;
                    brackets == 0 as ::core::ffi::c_int
                } {
                    yylex_append1(&raw mut buf, &raw mut len, ch as ::core::ffi::c_char);
                    break;
                }
            }
            yylex_append1(&raw mut buf, &raw mut len, ch as ::core::ffi::c_char);
        }
        if brackets == 0 as ::core::ffi::c_int {
            *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
            log_debug(
                b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
                b"yylex_format\0".as_ptr() as *const ::core::ffi::c_char,
                buf,
            );
            return buf;
        }
    }
    free(buf as *mut ::core::ffi::c_void);
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
unsafe extern "C" fn yylex_token_escape(
    mut buf: *mut *mut ::core::ffi::c_char,
    mut len: *mut size_t,
) -> ::core::ffi::c_int {
    let mut ch: ::core::ffi::c_int = 0;
    let mut r#type: ::core::ffi::c_int = 0;
    let mut o2: ::core::ffi::c_int = 0;
    let mut o3: ::core::ffi::c_int = 0;
    let mut mlen: ::core::ffi::c_int = 0;
    let mut size: u_int = 0;
    let mut i: u_int = 0;
    let mut tmp: u_int = 0;
    let mut s: [::core::ffi::c_char; 9] = [0; 9];
    let mut m: [::core::ffi::c_char; 16] = [0; 16];
    ch = yylex_getc();
    if ch >= '4' as ::core::ffi::c_int && ch <= '7' as ::core::ffi::c_int {
        yyerror(|message| {
            message.bytes(b"invalid octal escape");
        });
        return 0 as ::core::ffi::c_int;
    }
    if ch >= '0' as ::core::ffi::c_int && ch <= '3' as ::core::ffi::c_int {
        o2 = yylex_getc();
        if o2 >= '0' as ::core::ffi::c_int && o2 <= '7' as ::core::ffi::c_int {
            o3 = yylex_getc();
            if o3 >= '0' as ::core::ffi::c_int && o3 <= '7' as ::core::ffi::c_int {
                ch = 64 as ::core::ffi::c_int * (ch - '0' as ::core::ffi::c_int)
                    + 8 as ::core::ffi::c_int * (o2 - '0' as ::core::ffi::c_int)
                    + (o3 - '0' as ::core::ffi::c_int);
                yylex_append1(buf, len, ch as ::core::ffi::c_char);
                return 1 as ::core::ffi::c_int;
            }
        }
        yyerror(|message| {
            message.bytes(b"invalid octal escape");
        });
        return 0 as ::core::ffi::c_int;
    }
    '_unicode: {
        match ch {
            EOF => return 0 as ::core::ffi::c_int,
            97 => {
                ch = '\u{7}' as ::core::ffi::c_int;
            }
            98 => {
                ch = '\u{8}' as ::core::ffi::c_int;
            }
            101 => {
                ch = '\u{1b}' as ::core::ffi::c_int;
            }
            102 => {
                ch = '\u{c}' as ::core::ffi::c_int;
            }
            115 => {
                ch = ' ' as ::core::ffi::c_int;
            }
            118 => {
                ch = '\u{b}' as ::core::ffi::c_int;
            }
            114 => {
                ch = '\r' as ::core::ffi::c_int;
            }
            110 => {
                ch = '\n' as ::core::ffi::c_int;
            }
            116 => {
                ch = '\t' as ::core::ffi::c_int;
            }
            117 => {
                r#type = 'u' as ::core::ffi::c_int;
                size = 4 as u_int;
                break '_unicode;
            }
            85 => {
                r#type = 'U' as ::core::ffi::c_int;
                size = 8 as u_int;
                break '_unicode;
            }
            _ => {}
        }
        yylex_append1(buf, len, ch as ::core::ffi::c_char);
        return 1 as ::core::ffi::c_int;
    }
    i = 0 as u_int;
    while i < size {
        ch = yylex_getc();
        if ch == EOF || ch == '\n' as ::core::ffi::c_int {
            return 0 as ::core::ffi::c_int;
        }
        if *(*__ctype_b_loc()).offset(ch as u_char as ::core::ffi::c_int as isize)
            as ::core::ffi::c_int
            & C2Rust_Unnamed::_ISxdigit.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                as ::core::ffi::c_int
            == 0
        {
            yyerror(|message| {
                message.bytes(b"invalid \\");
                message.narrow_char(r#type);
                message.bytes(b" argument");
            });
            return 0 as ::core::ffi::c_int;
        }
        s[i as usize] = ch as ::core::ffi::c_char;
        i = i.wrapping_add(1);
    }
    s[i as usize] = '\0' as ::core::ffi::c_char;
    if size == 4 as u_int
        && sscanf(
            &raw mut s as *mut ::core::ffi::c_char,
            b"%4x\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut tmp,
        ) != 1 as ::core::ffi::c_int
        || size == 8 as u_int
            && sscanf(
                &raw mut s as *mut ::core::ffi::c_char,
                b"%8x\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tmp,
            ) != 1 as ::core::ffi::c_int
    {
        yyerror(|message| {
            message.bytes(b"invalid \\");
            message.narrow_char(r#type);
            message.bytes(b" argument");
        });
        return 0 as ::core::ffi::c_int;
    }
    mlen = wctomb(&raw mut m as *mut ::core::ffi::c_char, tmp as wchar_t);
    if mlen <= 0 as ::core::ffi::c_int
        || mlen > ::core::mem::size_of::<[::core::ffi::c_char; 16]>() as ::core::ffi::c_int
    {
        yyerror(|message| {
            message.bytes(b"invalid \\");
            message.narrow_char(r#type);
            message.bytes(b" argument");
        });
        return 0 as ::core::ffi::c_int;
    }
    yylex_append(
        buf,
        len,
        &raw mut m as *mut ::core::ffi::c_char,
        mlen as size_t,
    );
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn yylex_token_variable(
    mut buf: *mut *mut ::core::ffi::c_char,
    mut len: *mut size_t,
) -> ::core::ffi::c_int {
    let mut ch: ::core::ffi::c_int = 0;
    let mut brackets: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut name: [::core::ffi::c_char; 1024] = [0; 1024];
    let mut namelen: size_t = 0 as size_t;
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    ch = yylex_getc();
    if ch == EOF {
        return 0 as ::core::ffi::c_int;
    }
    if ch == '{' as ::core::ffi::c_int {
        brackets = 1 as ::core::ffi::c_int;
    } else {
        if yylex_is_var(ch as ::core::ffi::c_char, 1 as ::core::ffi::c_int) == 0 {
            yylex_append1(buf, len, '$' as ::core::ffi::c_char);
            yylex_ungetc(ch);
            return 1 as ::core::ffi::c_int;
        }
        let c2rust_fresh1 = namelen;
        namelen = namelen.wrapping_add(1);
        name[c2rust_fresh1] = ch as ::core::ffi::c_char;
    }
    loop {
        ch = yylex_getc();
        if brackets != 0 && ch == '}' as ::core::ffi::c_int {
            break;
        }
        if ch == EOF || yylex_is_var(ch as ::core::ffi::c_char, 0 as ::core::ffi::c_int) == 0 {
            if brackets == 0 {
                yylex_ungetc(ch);
                break;
            } else {
                yyerror(|message| {
                    message.bytes(b"invalid environment variable");
                });
                return 0 as ::core::ffi::c_int;
            }
        } else {
            if namelen == ::core::mem::size_of::<[::core::ffi::c_char; 1024]>().wrapping_sub(2usize)
            {
                yyerror(|message| {
                    message.bytes(b"environment variable is too long");
                });
                return 0 as ::core::ffi::c_int;
            }
            let c2rust_fresh2 = namelen;
            namelen = namelen.wrapping_add(1);
            name[c2rust_fresh2] = ch as ::core::ffi::c_char;
        }
    }
    name[namelen] = '\0' as ::core::ffi::c_char;
    if let Some(envent) =
        environment::find_entry(global_environ, &raw mut name as *mut ::core::ffi::c_char)
    {
        if let EnvironmentValue::Value(found) = envent.value() {
            value = found;
            log_debug(
                b"%s: %s -> %s\0".as_ptr() as *const ::core::ffi::c_char,
                b"yylex_token_variable\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut name as *mut ::core::ffi::c_char,
                value,
            );
            yylex_append(buf, len, value, strlen(value));
        }
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn yylex_token_tilde(
    mut buf: *mut *mut ::core::ffi::c_char,
    mut len: *mut size_t,
) -> ::core::ffi::c_int {
    let mut ch: ::core::ffi::c_int = 0;
    let mut name: [::core::ffi::c_char; 1024] = [0; 1024];
    let mut namelen: size_t = 0 as size_t;
    let mut pw: *mut passwd = ::core::ptr::null_mut::<passwd>();
    let mut home: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    loop {
        ch = yylex_getc();
        if ch == EOF
            || !(strchr(b"/ \t\n\"'\0".as_ptr() as *const ::core::ffi::c_char, ch)
                as *const ::core::ffi::c_char)
                .is_null()
        {
            yylex_ungetc(ch);
            break;
        } else {
            if namelen == ::core::mem::size_of::<[::core::ffi::c_char; 1024]>().wrapping_sub(2usize)
            {
                yyerror(|message| {
                    message.bytes(b"user name is too long");
                });
                return 0 as ::core::ffi::c_int;
            }
            let c2rust_fresh3 = namelen;
            namelen = namelen.wrapping_add(1);
            name[c2rust_fresh3] = ch as ::core::ffi::c_char;
        }
    }
    name[namelen] = '\0' as ::core::ffi::c_char;
    if *(&raw mut name as *mut ::core::ffi::c_char) as ::core::ffi::c_int
        == '\0' as ::core::ffi::c_int
    {
        if let Some(envent) = environment::find_entry(
            global_environ,
            b"HOME\0".as_ptr() as *const ::core::ffi::c_char,
        ) {
            if let EnvironmentValue::Value(value) = envent.value() {
                if *value as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                    home = value;
                }
            }
        }
        if home.is_null() {
            pw = getpwuid(getuid());
            if !pw.is_null() {
                home = (*pw).pw_dir;
            }
        }
    } else {
        pw = getpwnam(&raw mut name as *mut ::core::ffi::c_char);
        if !pw.is_null() {
            home = (*pw).pw_dir;
        }
    }
    if home.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: ~%s -> %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"yylex_token_tilde\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut name as *mut ::core::ffi::c_char,
        home,
    );
    yylex_append(buf, len, home, strlen(home));
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn yylex_token(mut ch: ::core::ffi::c_int) -> *mut ::core::ffi::c_char {
    let mut ps: *mut cmd_parse_state = &raw mut parse_state;
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut state: C2Rust_Unnamed_44 = C2Rust_Unnamed_44::NONE;
    let mut last: C2Rust_Unnamed_44 = C2Rust_Unnamed_44::START;
    len = 0 as size_t;
    buf = xmalloc(1 as size_t) as *mut ::core::ffi::c_char;
    '_error: {
        loop {
            if ch == EOF {
                log_debug(
                    b"%s: end at EOF\0".as_ptr() as *const ::core::ffi::c_char,
                    b"yylex_token\0".as_ptr() as *const ::core::ffi::c_char,
                );
                break;
            } else {
                if state.0 == C2Rust_Unnamed_44::NONE.0 && ch == '\r' as ::core::ffi::c_int {
                    ch = yylex_getc();
                    if ch != '\n' as ::core::ffi::c_int {
                        yylex_ungetc(ch);
                        ch = '\r' as ::core::ffi::c_int;
                    }
                }
                if ch == '\n' as ::core::ffi::c_int {
                    if state.0 == C2Rust_Unnamed_44::NONE.0 {
                        log_debug(
                            b"%s: end at EOL\0".as_ptr() as *const ::core::ffi::c_char,
                            b"yylex_token\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                        break;
                    } else {
                        (*(*ps).input).line = (*(*ps).input).line.wrapping_add(1);
                    }
                }
                if state.0 == C2Rust_Unnamed_44::NONE.0
                    && (ch == ' ' as ::core::ffi::c_int || ch == '\t' as ::core::ffi::c_int)
                {
                    log_debug(
                        b"%s: end at WS\0".as_ptr() as *const ::core::ffi::c_char,
                        b"yylex_token\0".as_ptr() as *const ::core::ffi::c_char,
                    );
                    break;
                } else if state.0 == C2Rust_Unnamed_44::NONE.0
                    && (ch == ';' as ::core::ffi::c_int || ch == '}' as ::core::ffi::c_int)
                {
                    log_debug(
                        b"%s: end at %c\0".as_ptr() as *const ::core::ffi::c_char,
                        b"yylex_token\0".as_ptr() as *const ::core::ffi::c_char,
                        ch,
                    );
                    break;
                } else if ch == '\n' as ::core::ffi::c_int && state.0 != C2Rust_Unnamed_44::NONE.0 {
                    yylex_append1(&raw mut buf, &raw mut len, '\n' as ::core::ffi::c_char);
                    loop {
                        ch = yylex_getc();
                        if !(ch == ' ' as ::core::ffi::c_int || ch == '\t' as ::core::ffi::c_int) {
                            break;
                        }
                    }
                    if ch != '#' as ::core::ffi::c_int {
                        continue;
                    }
                    ch = yylex_getc();
                    if !(strchr(b",#{}:\0".as_ptr() as *const ::core::ffi::c_char, ch)
                        as *const ::core::ffi::c_char)
                        .is_null()
                    {
                        yylex_ungetc(ch);
                        ch = '#' as ::core::ffi::c_int;
                    } else {
                        loop {
                            ch = yylex_getc();
                            if !(ch != '\n' as ::core::ffi::c_int && ch != EOF) {
                                break;
                            }
                        }
                    }
                } else {
                    '_next: {
                        if ch == '\\' as ::core::ffi::c_int
                            && state.0 != C2Rust_Unnamed_44::SINGLE_QUOTES.0
                        {
                            if yylex_token_escape(&raw mut buf, &raw mut len) == 0 {
                                break '_error;
                            }
                        } else if ch == '~' as ::core::ffi::c_int
                            && last.0 != state.0
                            && state.0 != C2Rust_Unnamed_44::SINGLE_QUOTES.0
                        {
                            if yylex_token_tilde(&raw mut buf, &raw mut len) == 0 {
                                break '_error;
                            }
                        } else if ch == '$' as ::core::ffi::c_int
                            && state.0 != C2Rust_Unnamed_44::SINGLE_QUOTES.0
                        {
                            if yylex_token_variable(&raw mut buf, &raw mut len) == 0 {
                                break '_error;
                            }
                        } else {
                            if ch == '}' as ::core::ffi::c_int
                                && state.0 == C2Rust_Unnamed_44::NONE.0
                            {
                                break '_error;
                            }
                            if ch == '\'' as ::core::ffi::c_int {
                                if state.0 == C2Rust_Unnamed_44::NONE.0 {
                                    state = C2Rust_Unnamed_44::SINGLE_QUOTES;
                                    break '_next;
                                } else if state.0 == C2Rust_Unnamed_44::SINGLE_QUOTES.0 {
                                    state = C2Rust_Unnamed_44::NONE;
                                    break '_next;
                                }
                            }
                            if ch == '"' as ::core::ffi::c_int {
                                if state.0 == C2Rust_Unnamed_44::NONE.0 {
                                    state = C2Rust_Unnamed_44::DOUBLE_QUOTES;
                                    break '_next;
                                } else if state.0 == C2Rust_Unnamed_44::DOUBLE_QUOTES.0 {
                                    state = C2Rust_Unnamed_44::NONE;
                                    break '_next;
                                }
                            }
                            yylex_append1(&raw mut buf, &raw mut len, ch as ::core::ffi::c_char);
                        }
                        last = state;
                    }
                    ch = yylex_getc();
                }
            }
        }
        yylex_ungetc(ch);
        *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
        log_debug(
            b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"yylex_token\0".as_ptr() as *const ::core::ffi::c_char,
            buf,
        );
        return buf;
    }
    free(buf as *mut ::core::ffi::c_void);
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}

#[cfg(test)]
mod parser_error_tests {
    use super::*;
    use std::ffi::CStr;
    use std::sync::Mutex;

    static PARSE_LOCK: Mutex<()> = Mutex::new(());

    unsafe fn take_c_string(error: *mut ::core::ffi::c_char) -> Vec<u8> {
        let bytes = CStr::from_ptr(error).to_bytes().to_vec();
        free(error as *mut ::core::ffi::c_void);
        bytes
    }

    unsafe fn parse_error(source: &[u8], file: *const ::core::ffi::c_char, line: u_int) -> Vec<u8> {
        let mut input = source.to_vec();
        input.push(0);
        let mut pi: cmd_parse_input = std::mem::zeroed();
        pi.file = file;
        pi.line = line;
        let pr = cmd_parse_from_string(input.as_ptr().cast(), &raw mut pi);
        assert_eq!(
            (*pr).status.0,
            cmd_parse_status::CMD_PARSE_ERROR.0,
            "parser did not fail"
        );
        assert!(!(*pr).error.is_null());
        let error = (*pr).error;
        (*pr).error = std::ptr::null_mut();
        take_c_string(error)
    }

    #[test]
    fn first_error_is_kept_and_later_errors_are_ignored() {
        let _guard = PARSE_LOCK.lock().expect("parser error lock");
        unsafe {
            let mut pi: cmd_parse_input = std::mem::zeroed();
            pi.line = 4;
            memset(
                &raw mut parse_state as *mut ::core::ffi::c_void,
                0 as ::core::ffi::c_int,
                ::core::mem::size_of::<cmd_parse_state>(),
            );
            parse_state.input = &raw mut pi;

            yyerror(|message| {
                message.bytes(b"invalid octal escape");
            });
            yyerror(|message| {
                message.bytes(b"syntax error");
            });

            let error = parse_state.error;
            parse_state.error = std::ptr::null_mut();
            assert_eq!(take_c_string(error), b"invalid octal escape");
        }
    }

    #[test]
    fn first_lexer_error_wins_over_the_later_syntax_error() {
        let _guard = PARSE_LOCK.lock().expect("parser error lock");
        unsafe {
            assert_eq!(
                parse_error(br"\400", std::ptr::null(), 0),
                b"invalid octal escape"
            );
        }
    }

    #[test]
    fn missing_file_omits_the_location_prefix() {
        let _guard = PARSE_LOCK.lock().expect("parser error lock");
        unsafe {
            assert_eq!(parse_error(b"}", std::ptr::null(), 99), b"syntax error");
        }
    }

    #[test]
    fn location_prefix_keeps_raw_file_bytes() {
        let _guard = PARSE_LOCK.lock().expect("parser error lock");
        unsafe {
            let file = b"caf\xe9.conf\0";
            assert_eq!(
                parse_error(b"}", file.as_ptr().cast(), 17),
                b"caf\xe9.conf:17: syntax error"
            );
        }
    }

    #[test]
    fn unicode_escape_narrows_the_type_character() {
        let _guard = PARSE_LOCK.lock().expect("parser error lock");
        unsafe {
            assert_eq!(
                parse_error(br"\uGGGG", std::ptr::null(), 0),
                b"invalid \\u argument"
            );
            assert_eq!(
                parse_error(br"\UGGGGGGGG", std::ptr::null(), 0),
                b"invalid \\U argument"
            );
        }
    }

    #[test]
    fn located_error_ends_the_file_name_at_embedded_nul() {
        unsafe {
            let file = b"head\0tail.conf\0";
            let error = cmd_parse_try_get_error(file.as_ptr().cast(), u32::MAX, |message| {
                message.bytes(b"syntax error");
            })
            .expect("message must fit");
            assert_eq!(take_c_string(error), b"head:4294967295: syntax error");
        }
    }

    #[test]
    fn allocation_failure_abandons_the_diagnostic() {
        let failure = unsafe {
            cmd_parse_try_get_error(std::ptr::null(), 0, |writer| {
                writer.bytes(b"syntax error");
                writer.fail_allocation_for_test();
                writer.bytes(b" later");
            })
        };
        assert!(
            failure.is_err(),
            "a failed allocation must not produce a diagnostic"
        );
    }
}
