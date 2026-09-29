use crate::app::core::CoreHandle;
use crate::app::file::{ClientFileEvent, file_read};
use crate::app::log::LogBytes;
pub use crate::app::server_client::Client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
use crate::app::tmux::c_bytes;
use crate::command::cmd::{CmdError, Command, cmd_get_args, cmd_get_parse_flags};
use crate::command::cmd_queue::{QueueItemId, cmdq_get_callback};
use crate::config::cfg::{ConfigLoadFailed, ConfigState, cfg_print_causes_by_id, load_cfg_from_buffer};
use crate::format::format_single_from_target;
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
use crate::platform::libc_bindings::{__ctype_b_loc, free, glob, globfree, strerror, strlen};
pub use crate::platform::libc_bindings::{__size_t, EINVAL, ENOENT, ENOMEM, GLOB_NOMATCH, GLOB_NOSPACE, glob_t};
use crate::platform::xmalloc::{xcalloc, xmalloc, xreallocarray};
use std::{ffi::CStr, ptr, slice};

use bstr::BStr;
use nix::errno::Errno;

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

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::CommandEntry;
pub use crate::command::cmd::{CommandTargetSpec, FindFlags, TargetKind};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct SourceFileState {
    pub item: Option<QueueItemId>,
    pub client: *mut Client,
    pub flags: i32,
    pub after: Option<QueueItemId>,
    /// A file failed to load; the client's exit status reports it.
    pub failed: bool,
    pub current: u32,
    pub files: *mut *mut ::core::ffi::c_char,
    pub nfiles: u32,
}
pub const CMD_PARSE_QUIET: i32 = 0x1 as i32;
pub const CMD_PARSE_PARSEONLY: i32 = 0x2 as i32;
pub const CMD_PARSE_VERBOSE: i32 = 0x8 as i32;

pub const CMD_SOURCE_FILE_DEPTH_LIMIT: usize = 50;
use crate::command::cmd::{CmdEntryFlags, CmdFlow, CmdResult};
use crate::command::cmd_queue::CommandState;
pub static cmd_source_file_entry: CommandEntry = CommandEntry {
    name: c"source-file",
    alias: Some(c"source"),
    args: ArgumentParseSpec {
        template: c"t:Fnqv",
        lower: 1,
        upper: -1,
        cb: None,
    },
    usage: c"[-Fnqv] [-t target-pane] path ...",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec {
        flag: Some(b't'),
        r#type: TargetKind::Pane,
        flags: FindFlags::CAN_FAIL,
    },
    flags: CmdEntryFlags::empty(),
    exec: cmd_source_file_exec,
};
unsafe fn cmd_source_file_free_data(mut cdata: *mut SourceFileState) {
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
    item: QueueItemId,
    cdata: *mut SourceFileState,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut c: *mut Client = (*cdata).client;
    if c.is_null() {
        let depth = io
            .core_handle()
            .state()
            .with_command_state(CommandState::finish_source_file);
        crate::log_debug!("cmd_source_file_complete_cb: depth now {depth}");
    } else {
        (*c).source_file_depth -= 1;
        crate::log_debug!("cmd_source_file_complete_cb: depth now {}", (*c).source_file_depth);
    }
    cfg_print_causes_by_id(io.core_handle(), item);
    cmd_source_file_free_data(cdata);
    return Ok(CmdFlow::Normal);
}
unsafe fn cmd_source_file_complete(core: CoreHandle, mut cdata: *mut SourceFileState) {
    let mut c: *mut Client = (*cdata).client;
    if !core
        .state()
        .with_config_state(ConfigState::is_finished)
    {
        cmd_source_file_free_data(cdata);
        return;
    }
    if (*cdata).failed
        && !c.is_null()
        && (*c)
            .session()
            .is_null()
    {
        (*c).retval = 1 as i32;
    }
    let new_item = cmdq_get_callback(
        b"cmd_source_file_complete_cb\0".as_ptr() as *const ::core::ffi::c_char,
        move |item, io| cmd_source_file_complete_cb(item, cdata, io),
    );
    core.state()
        .insert_after(
            (*cdata)
                .after
                .expect("source-file has no insertion point"),
            new_item,
        );
}
unsafe fn cmd_source_file_done(
    core: CoreHandle,
    _oc: *mut Client,
    path: &BStr,
    result: Result<&[u8], Errno>,
    cdata: *mut SourceFileState,
) -> usize {
    let item = (*cdata)
        .item
        .expect("source-file has no queue item");
    let mut c: *mut Client = (*cdata).client;
    let target = core
        .state()
        .queue_item(item)
        .target();
    if let Err(error) = result {
        core.state()
            .queue_item(item)
            .error_fmt(|message| {
                message.c_str(strerror(error as i32));
                message.bytes(b": ");
                message.bytes(path);
            });
    } else if let Ok(buffer) = result
        && !buffer.is_empty()
    {
        let path = build_c_string_or_fatal(|value| value.bytes(path));
        match load_cfg_from_buffer(
            core,
            buffer,
            &path,
            c,
            (*cdata)
                .after
                .expect("source-file has no insertion point"),
            &target,
            (*cdata).flags,
        ) {
            Err(ConfigLoadFailed) => (*cdata).failed = true,
            Ok(Some(last_queued)) => (*cdata).after = Some(last_queued),
            Ok(None) => {}
        }
    }
    (*cdata).current += 1;
    let n = (*cdata).current;
    if n < (*cdata).nfiles {
        file_read(
            core,
            c,
            c_bytes!(
                *(*cdata)
                    .files
                    .offset(n as isize)
            ),
            Some(Box::new(move |core, client, event| {
                let ClientFileEvent::Done {
                    path,
                    result,
                } = event
                else {
                    return 0;
                };
                cmd_source_file_done(core, client, path, result, cdata)
            })),
        );
    } else {
        cmd_source_file_complete(core, cdata);
        core.state()
            .continue_item(item);
    };
    0
}
unsafe fn cmd_source_file_add(cdata: *mut SourceFileState, path: &[u8]) {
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
    ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>,
) -> CmdResult {
    let self_0 = (command as *const Command).cast_mut();
    // SAFETY: command arguments remain live for the command execution.
    let arguments = &*cmd_get_args(self_0);
    let mut cdata: *mut SourceFileState = ptr::null_mut();
    let mut c: *mut Client = ctx.client();
    let mut retval: CmdResult = Ok(CmdFlow::Normal);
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
        let depth = ctx
            .core_handle()
            .state()
            .with_command_state(|state| state.begin_source_file(CMD_SOURCE_FILE_DEPTH_LIMIT));
        let Some(depth) = depth else {
            ctx.error_fmt(|message| message.bytes(b"too many nested files"));
            return Err(CmdError);
        };
        crate::log_debug!("cmd_source_file_exec: depth now {depth}");
    } else {
        if (*c).source_file_depth >= CMD_SOURCE_FILE_DEPTH_LIMIT {
            ctx.error_fmt(|message| message.bytes(b"too many nested files"));
            return Err(CmdError);
        }
        (*c).source_file_depth += 1;
        crate::log_debug!("cmd_source_file_exec: depth now {}", (*c).source_file_depth);
    }
    cdata = xcalloc(1 as usize, size_of::<SourceFileState>()) as *mut SourceFileState;
    (*cdata).item = Some(ctx.item_id());
    (*cdata).client = c;
    if !c.is_null() {
        crate::app::server_client::server_client_add_ref(&*c);
    }
    if arguments.flag_count(b'q') != 0 {
        (*cdata).flags |= CMD_PARSE_QUIET;
    }
    if arguments.flag_count(b'n') != 0 {
        (*cdata).flags |= CMD_PARSE_PARSEONLY;
    }
    if c.is_null()
        || !(*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::CONTROL)
    {
        parse_flags = cmd_get_parse_flags(self_0);
        if arguments.flag_count(b'v') != 0 || parse_flags & CMD_PARSE_VERBOSE != 0 {
            (*cdata).flags |= CMD_PARSE_VERBOSE;
        }
    }
    let current_directory = server_client_get_cwd(c, ptr::null_mut());
    let current_directory = build_c_string_or_fatal(|output| output.bytes(&current_directory));
    cwd = cmd_source_file_quote_for_glob(current_directory.as_ptr());
    for index in 0..arguments.count() {
        let original_path = arguments
            .string(index)
            .expect("source-file paths must be text");
        let expanded;
        let path = if arguments.flag_count(b'F') != 0 {
            expanded = format_single_from_target(ctx.core_handle(), ctx.item_id(), original_path);
            expanded.as_slice()
        } else {
            original_path.as_ref()
        };
        if path == b"-" {
            cmd_source_file_add(cdata, b"-");
        } else {
            // Absolute paths are used as given; relative paths join the quoted cwd.
            // `%s` stopped at the first NUL, and so does the C string builder.
            let pattern = if path.first() == Some(&b'/') {
                build_c_string_or_fatal(|output| output.bytes(path))
            } else {
                let relative = build_c_string_or_fatal(|output| output.bytes(path));
                // Copy before the CStr temporary from the macro ends; cwd stays allocated until freed below.
                let cwd_owned = borrowed_c_string!(cwd)
                    .to_bytes()
                    .to_vec();
                build_c_string_or_fatal(|output| {
                    output.bytes(&cwd_owned);
                    output.bytes(b"/");
                    output.bytes(relative.as_bytes());
                })
            };
            crate::log_debug!("cmd_source_file_exec: {}", LogBytes::new(pattern.as_bytes()));
            result = glob(pattern.as_ptr(), 0, None, &raw mut g);
            if result != 0 {
                if result != GLOB_NOMATCH || !(*cdata).flags & CMD_PARSE_QUIET != 0 {
                    if result == GLOB_NOMATCH {
                        error = strerror(ENOENT);
                    } else if result == GLOB_NOSPACE {
                        error = strerror(ENOMEM);
                    } else {
                        error = strerror(EINVAL);
                    }
                    ctx.error_fmt(|message| {
                        message.c_str(error);
                        message.bytes(b": ");
                        message.bytes(path);
                    });
                    retval = Err(CmdError);
                }
                globfree(&raw mut g);
            } else {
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
    (*cdata).after = Some(ctx.item_id());
    (*cdata).failed = retval.is_err();
    if (*cdata).nfiles != 0 as u32 {
        file_read(
            ctx.core_handle(),
            c,
            c_bytes!(
                *(*cdata)
                    .files
                    .offset(0isize)
            ),
            Some(Box::new(move |core, client, event| {
                let ClientFileEvent::Done {
                    path,
                    result,
                } = event
                else {
                    return 0;
                };
                cmd_source_file_done(core, client, path, result, cdata)
            })),
        );
        retval = Ok(CmdFlow::Wait);
    } else {
        cmd_source_file_complete(ctx.core_handle(), cdata);
    }
    free(cwd as *mut ::core::ffi::c_void);
    return retval;
}
