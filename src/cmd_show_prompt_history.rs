unsafe extern "C" {
    pub type args;
    pub type cmdq_item;
    pub type cmd;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn cmd_get_entry(_: *mut cmd) -> *const cmd_entry;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmdq_print(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    #[link_name = "prompt_type"]
    unsafe fn prompt_type_0(_: *const ::core::ffi::c_char) -> prompt_type;
    unsafe fn prompt_type_string(_: prompt_type) -> *const ::core::ffi::c_char;
    unsafe fn prompt_history_size(_: prompt_type) -> u_int;
    unsafe fn prompt_history_get(_: prompt_type, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn prompt_history_clear(_: prompt_type);
}
pub type __u_char = ::core::ffi::c_uchar;
pub type __u_int = ::core::ffi::c_uint;
pub type u_char = __u_char;
pub type u_int = __u_int;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct args_parse_type(pub ::core::ffi::c_uint);
impl args_parse_type {
    pub const ARGS_PARSE_INVALID: Self = Self(0);
    pub const ARGS_PARSE_STRING: Self = Self(1);
    pub const ARGS_PARSE_COMMANDS_OR_STRING: Self = Self(2);
    pub const ARGS_PARSE_COMMANDS: Self = Self(3);
}
pub type args_parse_cb = Option<
    unsafe extern "C" fn(
        *mut args,
        u_int,
        *mut *mut ::core::ffi::c_char,
    ) -> args_parse_type,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_parse {
    pub template: *const ::core::ffi::c_char,
    pub lower: ::core::ffi::c_int,
    pub upper: ::core::ffi::c_int,
    pub cb: args_parse_cb,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_find_type(pub ::core::ffi::c_uint);
impl cmd_find_type {
    pub const CMD_FIND_PANE: Self = Self(0);
    pub const CMD_FIND_WINDOW: Self = Self(1);
    pub const CMD_FIND_SESSION: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_retval(pub ::core::ffi::c_int);
impl cmd_retval {
    pub const CMD_RETURN_ERROR: Self = Self(-1);
    pub const CMD_RETURN_NORMAL: Self = Self(0);
    pub const CMD_RETURN_WAIT: Self = Self(1);
    pub const CMD_RETURN_STOP: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_entry_flag {
    pub flag: ::core::ffi::c_char,
    pub r#type: cmd_find_type,
    pub flags: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_entry {
    pub name: *const ::core::ffi::c_char,
    pub alias: *const ::core::ffi::c_char,
    pub args: args_parse,
    pub usage: *const ::core::ffi::c_char,
    pub source: cmd_entry_flag,
    pub target: cmd_entry_flag,
    pub flags: ::core::ffi::c_int,
    pub exec: Option<unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_type(pub ::core::ffi::c_uint);
impl prompt_type {
    pub const PROMPT_TYPE_COMMAND: Self = Self(0);
    pub const PROMPT_TYPE_SEARCH: Self = Self(1);
    pub const PROMPT_TYPE_INVALID: Self = Self(255);
}
pub const NULL: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
    ::core::ffi::c_void,
>();
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PROMPT_NTYPES: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_show_prompt_history_entry: cmd_entry = cmd_entry {
    name: b"show-prompt-history\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"showphist\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"T:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-T prompt-type]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_show_prompt_history_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_clear_prompt_history_entry: cmd_entry = cmd_entry {
    name: b"clear-prompt-history\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"clearphist\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"T:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-T prompt-type]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_show_prompt_history_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_show_prompt_history_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut typestr: *const ::core::ffi::c_char = args_get(args, 'T' as u_char);
    let mut r#type: prompt_type = prompt_type::PROMPT_TYPE_COMMAND;
    let mut t: u_int = 0;
    let mut h: u_int = 0;
    let mut v: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if cmd_get_entry(self_0) == &raw const cmd_clear_prompt_history_entry {
        if typestr.is_null() {
            t = 0 as u_int;
            while t < PROMPT_NTYPES as u_int {
                prompt_history_clear(prompt_type(t));
                t = t.wrapping_add(1);
            }
        } else {
            r#type = prompt_type_0(typestr);
            if r#type.0 == prompt_type::PROMPT_TYPE_INVALID.0 {
                cmdq_error(
                    item,
                    b"invalid type: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    typestr,
                );
                return cmd_retval::CMD_RETURN_ERROR;
            }
            prompt_history_clear(r#type);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if typestr.is_null() {
        t = 0 as u_int;
        while t < PROMPT_NTYPES as u_int {
            typestr = prompt_type_string(prompt_type(t));
            cmdq_print(
                item,
                b"History for %s:\n\0".as_ptr() as *const ::core::ffi::c_char,
                typestr,
            );
            h = 0 as u_int;
            while h < prompt_history_size(prompt_type(t)) {
                v = prompt_history_get(prompt_type(t), h);
                cmdq_print(
                    item,
                    b"%d: %s\0".as_ptr() as *const ::core::ffi::c_char,
                    h.wrapping_add(1 as u_int),
                    v,
                );
                h = h.wrapping_add(1);
            }
            cmdq_print(
                item,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
            );
            t = t.wrapping_add(1);
        }
    } else {
        r#type = prompt_type_0(typestr);
        if r#type.0 == prompt_type::PROMPT_TYPE_INVALID.0 {
            cmdq_error(
                item,
                b"invalid type: %s\0".as_ptr() as *const ::core::ffi::c_char,
                typestr,
            );
            return cmd_retval::CMD_RETURN_ERROR;
        }
        cmdq_print(
            item,
            b"History for %s:\n\0".as_ptr() as *const ::core::ffi::c_char,
            prompt_type_string(r#type),
        );
        h = 0 as u_int;
        while h < prompt_history_size(r#type) {
            v = prompt_history_get(r#type, h);
            cmdq_print(
                item,
                b"%d: %s\0".as_ptr() as *const ::core::ffi::c_char,
                h.wrapping_add(1 as u_int),
                v,
            );
            h = h.wrapping_add(1);
        }
        cmdq_print(
            item,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
