use crate::app::core::CoreHandle;
use crate::app::file::file_read;
use crate::app::log::log_debug;
pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
pub use crate::command::arguments::args;
use crate::command::arguments::{args_count, args_has, args_string};
pub use crate::command::cmd::{cmd, cmd_retval};
use crate::command::cmd::{cmd_get_args, cmd_get_parse_flags};
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_continue, cmdq_error_fmt, cmdq_get_callback1, cmdq_get_client, cmdq_get_target,
    cmdq_insert_after,
};
use crate::config::cfg::{cfg_finished, cfg_print_causes, load_cfg_from_buffer};
use crate::format::format_single_from_target;
pub use crate::mux::session::session;
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
use crate::platform::libc_bindings::{
    __ctype_b_loc, free, glob, globfree, strcmp, strerror, strlen,
};
pub use crate::platform::libc_bindings::{
    __size_t, EINVAL, ENOENT, ENOMEM, GLOB_NOMATCH, GLOB_NOSPACE, glob_t, size_t, u_char, u_int,
    uint64_t,
};
use crate::platform::xmalloc::{xasprintf, xcalloc, xmalloc, xreallocarray, xstrdup};

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_source_file_data {
    pub item: *mut cmdq_item,
    pub client: *mut client,
    pub flags: ::core::ffi::c_int,
    pub after: *mut cmdq_item,
    pub retval: cmd_retval,
    pub current: u_int,
    pub files: *mut *mut ::core::ffi::c_char,
    pub nfiles: u_int,
}
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMD_PARSE_QUIET: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_PARSE_PARSEONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CMD_PARSE_VERBOSE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CMD_SOURCE_FILE_DEPTH_LIMIT: ::core::ffi::c_int = 50 as ::core::ffi::c_int;
static mut cmd_source_file_depth: u_int = 0;
#[unsafe(no_mangle)]
pub static mut cmd_source_file_entry: cmd_entry = cmd_entry {
    name: b"source-file\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"source\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"t:Fnqv\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-Fnqv] [-t target-pane] path ...\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: CMD_FIND_CANFAIL,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_source_file_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_source_file_free_data(mut cdata: *mut cmd_source_file_data) {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*cdata).nfiles {
        free(*(*cdata).files.offset(i as isize) as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    free((*cdata).files as *mut ::core::ffi::c_void);
    if !(*cdata).client.is_null() {
        server_client_unref((*cdata).client);
    }
    free(cdata as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_source_file_complete_cb(
    mut item: *mut cmdq_item,
    mut data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut cdata: *mut cmd_source_file_data = data as *mut cmd_source_file_data;
    let mut c: *mut client = (*cdata).client;
    if c.is_null() {
        cmd_source_file_depth = cmd_source_file_depth.wrapping_sub(1);
        log_debug(
            b"%s: depth now %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_source_file_complete_cb\0".as_ptr() as *const ::core::ffi::c_char,
            cmd_source_file_depth,
        );
    } else {
        (*c).source_file_depth = (*c).source_file_depth.wrapping_sub(1);
        log_debug(
            b"%s: depth now %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_source_file_complete_cb\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).source_file_depth,
        );
    }
    cfg_print_causes(item);
    cmd_source_file_free_data(cdata);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_source_file_complete(mut cdata: *mut cmd_source_file_data) {
    let mut c: *mut client = (*cdata).client;
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    if cfg_finished == 0 {
        cmd_source_file_free_data(cdata);
        return;
    }
    if (*cdata).retval.0 == cmd_retval::CMD_RETURN_ERROR.0 && !c.is_null() && (*c).session.is_null()
    {
        (*c).retval = 1 as ::core::ffi::c_int;
    }
    new_item = cmdq_get_callback1(
        b"cmd_source_file_complete_cb\0".as_ptr() as *const ::core::ffi::c_char,
        Some(
            cmd_source_file_complete_cb
                as unsafe extern "C" fn(
                    *mut cmdq_item,
                    *mut ::core::ffi::c_void,
                    &mut crate::app::driver::IoContext<'_>,
                ) -> cmd_retval,
        ),
        cdata as *mut ::core::ffi::c_void,
    );
    cmdq_insert_after((*cdata).after, new_item);
}
unsafe fn cmd_source_file_done(
    core: CoreHandle,
    _oc: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut error: ::core::ffi::c_int,
    mut closed: ::core::ffi::c_int,
    buffer: &[u8],
    mut data: *mut ::core::ffi::c_void,
) -> usize {
    let mut cdata: *mut cmd_source_file_data = data as *mut cmd_source_file_data;
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut c: *mut client = (*cdata).client;
    let bdata = buffer.as_ptr().cast::<::core::ffi::c_void>();
    let bsize = buffer.len();
    let mut n: u_int = 0;
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    if closed == 0 {
        return 0;
    }
    if error != 0 as ::core::ffi::c_int {
        cmdq_error_fmt(item, |message| {
            message.c_str(strerror(error));
            message.bytes(b": ");
            message.c_str(path);
        });
    } else if bsize != 0 as size_t {
        if load_cfg_from_buffer(
            bdata,
            bsize,
            path,
            c,
            (*cdata).after,
            target,
            (*cdata).flags,
            &raw mut new_item,
        ) < 0 as ::core::ffi::c_int
        {
            (*cdata).retval = cmd_retval::CMD_RETURN_ERROR;
        } else if !new_item.is_null() {
            (*cdata).after = new_item;
        }
    }
    (*cdata).current = (*cdata).current.wrapping_add(1);
    n = (*cdata).current;
    if n < (*cdata).nfiles {
        file_read(
            core,
            c,
            *(*cdata).files.offset(n as isize),
            Some(cmd_source_file_done),
            cdata as *mut ::core::ffi::c_void,
        );
    } else {
        cmd_source_file_complete(cdata);
        cmdq_continue(item);
    };
    0
}
unsafe extern "C" fn cmd_source_file_add(
    mut cdata: *mut cmd_source_file_data,
    mut path: *const ::core::ffi::c_char,
) {
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_source_file_add\0".as_ptr() as *const ::core::ffi::c_char,
        path,
    );
    (*cdata).files = xreallocarray(
        (*cdata).files as *mut ::core::ffi::c_void,
        (*cdata).nfiles.wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    let c2rust_fresh0 = (*cdata).nfiles;
    (*cdata).nfiles = (*cdata).nfiles.wrapping_add(1);
    *(*cdata).files.offset(c2rust_fresh0 as isize) = xstrdup(path);
}
unsafe extern "C" fn cmd_source_file_quote_for_glob(
    mut path: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut quoted: *mut ::core::ffi::c_char = xmalloc(
        (2 as size_t)
            .wrapping_mul(strlen(path))
            .wrapping_add(1 as size_t),
    ) as *mut ::core::ffi::c_char;
    let mut q: *mut ::core::ffi::c_char = quoted;
    let mut p: *const ::core::ffi::c_char = path;
    while *p as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        if (*p as u_char as ::core::ffi::c_int) < 128 as ::core::ffi::c_int
            && *(*__ctype_b_loc()).offset(*p as u_char as ::core::ffi::c_int as isize)
                as ::core::ffi::c_int
                & C2Rust_Unnamed::_ISalnum.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                    as ::core::ffi::c_int
                == 0
            && *p as ::core::ffi::c_int != '/' as ::core::ffi::c_int
        {
            let c2rust_fresh1 = q;
            q = q.offset(1);
            *c2rust_fresh1 = '\\' as ::core::ffi::c_char;
        }
        let c2rust_fresh2 = p;
        p = p.offset(1);
        let c2rust_fresh3 = q;
        q = q.offset(1);
        *c2rust_fresh3 = *c2rust_fresh2;
    }
    *q = '\0' as ::core::ffi::c_char;
    return quoted;
}
unsafe extern "C" fn cmd_source_file_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut cdata: *mut cmd_source_file_data = ::core::ptr::null_mut::<cmd_source_file_data>();
    let mut c: *mut client = cmdq_get_client(item);
    let mut retval: cmd_retval = cmd_retval::CMD_RETURN_NORMAL;
    let mut pattern: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut path: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut error: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut g: glob_t = glob_t {
        gl_pathc: 0,
        gl_pathv: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        gl_offs: 0,
        gl_flags: 0,
        gl_closedir: None,
        gl_readdir: None,
        gl_opendir: None,
        gl_lstat: None,
        gl_stat: None,
    };
    let mut result: ::core::ffi::c_int = 0;
    let mut parse_flags: ::core::ffi::c_int = 0;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    if c.is_null() {
        if cmd_source_file_depth >= CMD_SOURCE_FILE_DEPTH_LIMIT as u_int {
            cmdq_error_fmt(item, |message| message.bytes(b"too many nested files"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        cmd_source_file_depth = cmd_source_file_depth.wrapping_add(1);
        log_debug(
            b"%s: depth now %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_source_file_exec\0".as_ptr() as *const ::core::ffi::c_char,
            cmd_source_file_depth,
        );
    } else {
        if (*c).source_file_depth >= CMD_SOURCE_FILE_DEPTH_LIMIT as u_int {
            cmdq_error_fmt(item, |message| message.bytes(b"too many nested files"));
            return cmd_retval::CMD_RETURN_ERROR;
        }
        (*c).source_file_depth = (*c).source_file_depth.wrapping_add(1);
        log_debug(
            b"%s: depth now %u\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_source_file_exec\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).source_file_depth,
        );
    }
    cdata = xcalloc(1 as size_t, ::core::mem::size_of::<cmd_source_file_data>())
        as *mut cmd_source_file_data;
    (*cdata).item = item;
    (*cdata).client = c;
    if !c.is_null() {
        (*c).references += 1;
    }
    if args_has(args, 'q' as u_char) != 0 {
        (*cdata).flags |= CMD_PARSE_QUIET;
    }
    if args_has(args, 'n' as u_char) != 0 {
        (*cdata).flags |= CMD_PARSE_PARSEONLY;
    }
    if c.is_null() || !(*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        parse_flags = cmd_get_parse_flags(self_0);
        if args_has(args, 'v' as u_char) != 0 || parse_flags & CMD_PARSE_VERBOSE != 0 {
            (*cdata).flags |= CMD_PARSE_VERBOSE;
        }
    }
    cwd = cmd_source_file_quote_for_glob(server_client_get_cwd(
        c,
        ::core::ptr::null_mut::<session>(),
    ));
    i = 0 as u_int;
    while i < args_count(args) {
        path = args_string(args, i);
        if args_has(args, 'F' as u_char) != 0 {
            free(expanded as *mut ::core::ffi::c_void);
            expanded = format_single_from_target(io.core_handle(), item, path);
            path = expanded;
        }
        if strcmp(path, b"-\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
            cmd_source_file_add(cdata, b"-\0".as_ptr() as *const ::core::ffi::c_char);
        } else {
            if *path as ::core::ffi::c_int == '/' as ::core::ffi::c_int {
                pattern = xstrdup(path);
            } else {
                xasprintf(
                    &raw mut pattern,
                    b"%s/%s\0".as_ptr() as *const ::core::ffi::c_char,
                    cwd,
                    path,
                );
            }
            log_debug(
                b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
                b"cmd_source_file_exec\0".as_ptr() as *const ::core::ffi::c_char,
                pattern,
            );
            result = glob(pattern, 0 as ::core::ffi::c_int, None, &raw mut g);
            if result != 0 as ::core::ffi::c_int {
                if result != GLOB_NOMATCH || !(*cdata).flags & CMD_PARSE_QUIET != 0 {
                    if result == GLOB_NOMATCH {
                        error = strerror(ENOENT);
                    } else if result == GLOB_NOSPACE {
                        error = strerror(ENOMEM);
                    } else {
                        error = strerror(EINVAL);
                    }
                    cmdq_error_fmt(item, |message| {
                        message.c_str(error);
                        message.bytes(b": ");
                        message.c_str(path);
                    });
                    retval = cmd_retval::CMD_RETURN_ERROR;
                }
                globfree(&raw mut g);
                free(pattern as *mut ::core::ffi::c_void);
            } else {
                free(pattern as *mut ::core::ffi::c_void);
                j = 0 as u_int;
                while (j as __size_t) < g.gl_pathc {
                    cmd_source_file_add(cdata, *g.gl_pathv.offset(j as isize));
                    j = j.wrapping_add(1);
                }
                globfree(&raw mut g);
            }
        }
        i = i.wrapping_add(1);
    }
    free(expanded as *mut ::core::ffi::c_void);
    (*cdata).after = item;
    (*cdata).retval = retval;
    if (*cdata).nfiles != 0 as u_int {
        file_read(
            io.core_handle(),
            c,
            *(*cdata).files.offset(0isize),
            Some(cmd_source_file_done),
            cdata as *mut ::core::ffi::c_void,
        );
        retval = cmd_retval::CMD_RETURN_WAIT;
    } else {
        cmd_source_file_complete(cdata);
    }
    free(cwd as *mut ::core::ffi::c_void);
    return retval;
}
