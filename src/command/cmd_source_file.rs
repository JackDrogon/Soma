use crate::app::core::CoreHandle;
use crate::app::file::file_read;
use crate::app::log::LogBytes;
pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
use crate::command::cmd::{CmdError, Command, cmd_get_args, cmd_get_parse_flags};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{
    cmdq_continue, cmdq_error_fmt, cmdq_get_callback1, cmdq_get_client, cmdq_get_target, cmdq_insert_after,
};
use crate::config::cfg::{ConfigLoadFailed, cfg_finished, cfg_print_causes, load_cfg_from_buffer};
use crate::format::format_single_from_target_bytes;
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
use crate::platform::libc_bindings::{__ctype_b_loc, free, glob, globfree, strerror, strlen};
pub use crate::platform::libc_bindings::{__size_t, EINVAL, ENOENT, ENOMEM, GLOB_NOMATCH, GLOB_NOSPACE, glob_t};
use crate::platform::xmalloc::{xasprintf, xcalloc, xmalloc, xreallocarray};
use std::{ffi::CStr, ptr, slice};

macro_rules! borrowed_c_string {
    ($value:expr) => {{
        let value = $value;
        CStr::from_bytes_with_nul_unchecked(slice::from_raw_parts(value.cast(), strlen(value) + 1))
    }};
}

macro_rules! duplicate_c_string {
    ($value:expr) => {{
        let value = $value;
        let duplicate = xmalloc(value.len() + 1).cast::<::core::ffi::c_char>();
        ptr::copy_nonoverlapping(value.as_ptr().cast(), duplicate, value.len());
        *duplicate.add(value.len()) = 0;
        duplicate
    }};
}

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{FindFlags, TargetKind, cmd_entry_flag};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_source_file_data {
    pub item: *mut cmdq_item,
    pub client: *mut client,
    pub flags: i32,
    pub after: *mut cmdq_item,
    /// A file failed to load; the client's exit status reports it.
    pub failed: bool,
    pub current: u32,
    pub files: *mut *mut ::core::ffi::c_char,
    pub nfiles: u32,
}
pub const CMD_PARSE_QUIET: i32 = 0x1 as i32;
pub const CMD_PARSE_PARSEONLY: i32 = 0x2 as i32;
pub const CMD_PARSE_VERBOSE: i32 = 0x8 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const CMD_SOURCE_FILE_DEPTH_LIMIT: i32 = 50 as i32;
static mut cmd_source_file_depth: u32 = 0;
use crate::command::cmd::{CmdEntryFlags, CmdFlow, CmdResult};
pub static cmd_source_file_entry: cmd_entry = cmd_entry {
    name: c"source-file",
    alias: Some(c"source"),
    args: args_parse {
        template: c"t:Fnqv",
        lower: 1,
        upper: -1,
        cb: None,
    },
    usage: c"[-Fnqv] [-t target-pane] path ...",
    source: cmd_entry_flag::NONE,
    target: cmd_entry_flag {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_source_file_exec,
};
unsafe fn cmd_source_file_free_data(mut cdata: *mut cmd_source_file_data) {
    for index in 0..(*cdata).nfiles {
        free(
            *(*cdata)
                .files
                .add(index as usize) as *mut ::core::ffi::c_void,
        );
    }
    free((*cdata).files as *mut ::core::ffi::c_void);
    if !(*cdata)
        .client
        .is_null()
    {
        server_client_unref((*cdata).client);
    }
    free(cdata as *mut ::core::ffi::c_void);
}
unsafe fn cmd_source_file_complete_cb(
    mut item: *mut cmdq_item,
    cdata: *mut cmd_source_file_data,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut c: *mut client = (*cdata).client;
    if c.is_null() {
        cmd_source_file_depth -= 1;
        let depth = cmd_source_file_depth;
        crate::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    } else {
        (*c).source_file_depth -= 1;
        crate::log_debug!("cmd_source_file_complete_cb: depth now {}", (*c).source_file_depth);
    }
    cfg_print_causes(item);
    cmd_source_file_free_data(cdata);
    return Ok(CmdFlow::Normal);
}
unsafe fn cmd_source_file_complete(mut cdata: *mut cmd_source_file_data) {
    let mut c: *mut client = (*cdata).client;
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    if cfg_finished == 0 {
        cmd_source_file_free_data(cdata);
        return;
    }
    if (*cdata).failed
        && !c.is_null()
        && (*c)
            .session
            .is_null()
    {
        (*c).retval = 1 as i32;
    }
    new_item = cmdq_get_callback1(
        b"cmd_source_file_complete_cb\0".as_ptr() as *const ::core::ffi::c_char,
        move |item, io| cmd_source_file_complete_cb(item, cdata, io),
    );
    cmdq_insert_after((*cdata).after, new_item);
}
unsafe fn cmd_source_file_done(
    core: CoreHandle,
    _oc: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut error: i32,
    mut closed: i32,
    buffer: &[u8],
    cdata: *mut cmd_source_file_data,
) -> usize {
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut c: *mut client = (*cdata).client;
    let target = cmdq_get_target(item);
    if closed == 0 {
        return 0;
    }
    if error != 0 as i32 {
        cmdq_error_fmt(item, |message| {
            message.c_str(strerror(error));
            message.bytes(b": ");
            message.c_str(path);
        });
    } else if !buffer.is_empty() {
        match load_cfg_from_buffer(buffer, borrowed_c_string!(path), c, (*cdata).after, target, (*cdata).flags) {
            Err(ConfigLoadFailed) => (*cdata).failed = true,
            Ok(Some(last_queued)) => (*cdata).after = last_queued.as_ptr(),
            Ok(None) => {}
        }
    }
    (*cdata).current += 1;
    let n = (*cdata).current;
    if n < (*cdata).nfiles {
        file_read(
            core,
            c,
            *(*cdata)
                .files
                .offset(n as isize),
            Some(Box::new(move |core, c, path, error, closed, buffer| {
                cmd_source_file_done(core, c, path, error, closed, buffer, cdata)
            })),
        );
    } else {
        cmd_source_file_complete(cdata);
        cmdq_continue(item);
    };
    0
}
unsafe fn cmd_source_file_add(cdata: *mut cmd_source_file_data, path: &[u8]) {
    crate::log_debug!("cmd_source_file_add: {}", LogBytes::new(path));
    (*cdata).files = xreallocarray(
        (*cdata).files as *mut ::core::ffi::c_void,
        ((*cdata).nfiles + 1) as usize,
        size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    let c2rust_fresh0 = (*cdata).nfiles;
    (*cdata).nfiles += 1;
    *(*cdata)
        .files
        .offset(c2rust_fresh0 as isize) = duplicate_c_string!(path);
}
unsafe fn cmd_source_file_quote_for_glob(mut path: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let mut quoted: *mut ::core::ffi::c_char = xmalloc(
        borrowed_c_string!(path)
            .to_bytes()
            .len()
            * 2
            + 1,
    ) as *mut ::core::ffi::c_char;
    let mut q: *mut ::core::ffi::c_char = quoted;
    let mut p: *const ::core::ffi::c_char = path;
    while *p as i32 != '\0' as i32 {
        if (*p as u8 as i32) < 128 as i32
            && *(*__ctype_b_loc()).offset(*p as u8 as i32 as isize) as i32
                & C2Rust_Unnamed::_ISalnum.0 as i32 as u16 as i32
                == 0
            && *p as i32 != '/' as i32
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
unsafe fn cmd_source_file_exec(
    command: &Command,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args(self_0);
    let mut cdata: *mut cmd_source_file_data = ptr::null_mut();
    let mut c: *mut client = cmdq_get_client(item);
    let mut retval: CmdResult = Ok(CmdFlow::Normal);
    let mut pattern: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cwd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut error: *const ::core::ffi::c_char = ptr::null();
    let mut g: glob_t = glob_t {
        gl_pathc: 0,
        gl_pathv: ptr::null_mut(),
        gl_offs: 0,
        gl_flags: 0,
        gl_closedir: None,
        gl_readdir: None,
        gl_opendir: None,
        gl_lstat: None,
        gl_stat: None,
    };
    let mut result: i32 = 0;
    let mut parse_flags: i32 = 0;
    let mut j: u32 = 0;
    if c.is_null() {
        if cmd_source_file_depth >= CMD_SOURCE_FILE_DEPTH_LIMIT as u32 {
            cmdq_error_fmt(item, |message| message.bytes(b"too many nested files"));
            return Err(CmdError);
        }
        cmd_source_file_depth += 1;
        let depth = cmd_source_file_depth;
        crate::log_debug!("cmd_source_file_exec: depth now {depth}");
    } else {
        if (*c).source_file_depth >= CMD_SOURCE_FILE_DEPTH_LIMIT as u32 {
            cmdq_error_fmt(item, |message| message.bytes(b"too many nested files"));
            return Err(CmdError);
        }
        (*c).source_file_depth += 1;
        crate::log_debug!("cmd_source_file_exec: depth now {}", (*c).source_file_depth);
    }
    cdata = xcalloc(1 as usize, size_of::<cmd_source_file_data>()) as *mut cmd_source_file_data;
    (*cdata).item = item;
    (*cdata).client = c;
    if !c.is_null() {
        (*c).references += 1;
    }
    if arguments.flag_count(b'q') != 0 {
        (*cdata).flags |= CMD_PARSE_QUIET;
    }
    if arguments.flag_count(b'n') != 0 {
        (*cdata).flags |= CMD_PARSE_PARSEONLY;
    }
    if c.is_null() || !(*c).flags & CLIENT_CONTROL as u64 != 0 {
        parse_flags = cmd_get_parse_flags(self_0);
        if arguments.flag_count(b'v') != 0 || parse_flags & CMD_PARSE_VERBOSE != 0 {
            (*cdata).flags |= CMD_PARSE_VERBOSE;
        }
    }
    cwd = cmd_source_file_quote_for_glob(server_client_get_cwd(c, ptr::null_mut()));
    for index in 0..arguments.count() {
        let original_path = arguments
            .string(index)
            .expect("source-file paths must be text");
        let expanded;
        let path = if arguments.flag_count(b'F') != 0 {
            expanded = format_single_from_target_bytes(io.core_handle(), item, original_path);
            expanded.as_slice()
        } else {
            original_path.as_ref()
        };
        if path == b"-" {
            cmd_source_file_add(cdata, b"-");
        } else {
            if path.first() == Some(&b'/') {
                pattern = duplicate_c_string!(path);
            } else {
                xasprintf(
                    &raw mut pattern,
                    c"%s/%s".as_ptr(),
                    cwd,
                    build_c_string_or_fatal(|output| output.bytes(path)).as_ptr(),
                );
            }
            crate::log_debug!("cmd_source_file_exec: {}", LogBytes::new(borrowed_c_string!(pattern).to_bytes()));
            result = glob(pattern, 0 as i32, None, &raw mut g);
            if result != 0 as i32 {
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
                        message.bytes(path);
                    });
                    retval = Err(CmdError);
                }
                globfree(&raw mut g);
                free(pattern as *mut ::core::ffi::c_void);
            } else {
                free(pattern as *mut ::core::ffi::c_void);
                j = 0 as u32;
                while (j as __size_t) < g.gl_pathc {
                    let matched_path = borrowed_c_string!(
                        *g.gl_pathv
                            .offset(j as isize)
                    );
                    cmd_source_file_add(cdata, matched_path.to_bytes());
                    j += 1;
                }
                globfree(&raw mut g);
            }
        }
    }
    (*cdata).after = item;
    (*cdata).failed = retval.is_err();
    if (*cdata).nfiles != 0 as u32 {
        file_read(
            io.core_handle(),
            c,
            *(*cdata)
                .files
                .offset(0isize),
            Some(Box::new(move |core, c, path, error, closed, buffer| {
                cmd_source_file_done(core, c, path, error, closed, buffer, cdata)
            })),
        );
        retval = Ok(CmdFlow::Wait);
    } else {
        cmd_source_file_complete(cdata);
    }
    free(cwd as *mut ::core::ffi::c_void);
    return retval;
}
