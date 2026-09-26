pub use crate::app::server_client::client;
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
use crate::platform::libc_bindings::{
    __errno_location, close, dup, fclose, ferror, fopen, fread, free, fwrite, memcpy, open, strcmp, strlen,
    strncmp,
};
use std::collections::VecDeque;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};

use nix::unistd::{read as fd_read, write as fd_write};
use tokio::sync::watch;

use crate::app::core::CoreHandle;
use crate::app::driver::IoContext;
use crate::app::file_driver::{
    FileDriverEvent, FileOutputSender, FileTaskMode, FileTransport, file_output_channel,
};
use crate::app::log::{fatal, fatalx, log_debug};
use crate::mux::model::{ClientFileKey, FileScope};
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::runtime::buffer::Buffer;
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{IoTaskKind, ModelLink, QuiesceIntent, TaskMetadata, UnregisteredResource};

use crate::ipc::owned::PeerMessage;
pub use crate::mux::session::session;
use crate::process::proc::proc_send;
pub use crate::process::proc::{msgtype, tmuxpeer};

use crate::app::tmux::find_home;
pub use crate::platform::libc_bindings::{FILE, size_t, uint64_t};
use crate::platform::xmalloc::{xasprintf, xmalloc, xrealloc, xstrdup};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_open {
    pub stream: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_data {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_done {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_cancel {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_open {
    pub stream: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_data {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_ready {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_close {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_done {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
}
pub struct client_file {
    core: CoreHandle,
    key: Option<ClientFileKey>,
    scope: FileScope,
    pub c: *mut client,
    pub peer: *mut tmuxpeer,
    pub stream: ::core::ffi::c_int,
    pub path: *mut ::core::ffi::c_char,
    pub data: *mut ::core::ffi::c_void,
    state: ClientFileState,
}

struct ClientFileState {
    buffer: Buffer,
    io: Option<ClientFileIo>,
    callback: client_file_cb,
    completion: FileCompletionState,
    error: ::core::ffi::c_int,
    closed: bool,
    transport_done_pending: bool,
    push_pending: bool,
    shutdown_requested: bool,
}

impl ClientFileState {
    fn new(callback: client_file_cb) -> Self {
        Self {
            buffer: Buffer::new(),
            io: None,
            callback,
            completion: FileCompletionState::Open,
            error: 0,
            closed: false,
            transport_done_pending: false,
            push_pending: false,
            shutdown_requested: false,
        }
    }
}

unsafe fn file_state<'a>(cf: *const client_file) -> &'a ClientFileState {
    &(*cf).state
}

unsafe fn file_state_mut<'a>(cf: *mut client_file) -> &'a mut ClientFileState {
    &mut (*cf).state
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FileCompletionState {
    Open,
    Queued(FileTerminal),
    Delivered(FileTerminal),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileTerminal {
    error: ::core::ffi::c_int,
    callback: FileTerminalCallback,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FileTerminalCallback {
    Done,
    Check,
    Silent,
}

enum ClientFileIo {
    ImmediateRead {
        resource: ResourceId,
    },
    ImmediateWrite {
        resource: ResourceId,
        pending: VecDeque<(Vec<u8>, usize)>,
        close_requested: bool,
    },
    PollableRead {
        resource: ResourceId,
        source: ResourceEpoch,
        cancel: watch::Sender<bool>,
    },
    PollableWrite {
        resource: ResourceId,
        source: ResourceEpoch,
        output: Option<FileOutputSender>,
        cancel: watch::Sender<bool>,
        // Chunks the bounded task channel could not take yet; flushed on every
        // write progress. `None` output means close was requested.
        backlog: VecDeque<Vec<u8>>,
        close_requested: bool,
        // Bytes accepted but not yet written to the fd; the upstream
        // equivalent is EVBUFFER_LENGTH(cf->event->output).
        unwritten: usize,
    },
}

// Move backlog chunks into the task channel; drop the sender once close was
// requested and nothing is left, so the task sees end-of-output.
unsafe fn file_pollable_write_flush(cf: *mut client_file) {
    let Some(ClientFileIo::PollableWrite {
        output,
        backlog,
        close_requested,
        ..
    }) = file_state_mut(cf)
        .io
        .as_mut()
    else {
        return;
    };
    let Some(sender) = output.as_ref() else {
        return;
    };
    while let Some(chunk) = backlog.pop_front() {
        match sender.try_send(chunk) {
            Ok(()) => {}
            Err(tokio::sync::mpsc::error::TrySendError::Full(chunk)) => {
                backlog.push_front(chunk);
                return;
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                file_record_error(cf, EIO);
                backlog.clear();
                break;
            }
        }
    }
    if *close_requested {
        output.take();
    }
}

impl client_file {
    fn new(
        core: CoreHandle,
        scope: FileScope,
        c: *mut client,
        peer: *mut tmuxpeer,
        stream: ::core::ffi::c_int,
        cb: client_file_cb,
        data: *mut ::core::ffi::c_void,
    ) -> Self {
        Self {
            core,
            key: None,
            scope,
            c,
            peer,
            stream,
            path: ::core::ptr::null_mut(),
            data,
            state: ClientFileState::new(cb),
        }
    }
}

impl Drop for client_file {
    fn drop(&mut self) {
        unsafe {
            free(
                self.path
                    .cast(),
            )
        };
    }
}

pub type client_file_cb = Option<
    unsafe fn(
        CoreHandle,
        *mut client,
        *const ::core::ffi::c_char,
        ::core::ffi::c_int,
        ::core::ffi::c_int,
        &[u8],
        *mut ::core::ffi::c_void,
    ) -> usize,
>;

use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{
    E2BIG, EBADF, EINTR, EINVAL, EIO, ENOMEM, O_APPEND, O_CREAT, O_NONBLOCK, O_RDONLY, O_WRONLY, STDERR_FILENO,
    STDIN_FILENO, STDOUT_FILENO,
};
pub const CLIENT_ATTACHED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_WRITE_ACK: ::core::ffi::c_ulonglong = 0x4000000000 as ::core::ffi::c_ulonglong;

unsafe fn file_pointer(core: CoreHandle, key: ClientFileKey) -> Option<*mut client_file> {
    core.with_registry(|registry| {
        registry
            .client_file_mut(key)
            .map(|file| file as *mut client_file)
    })
}

pub(crate) unsafe fn file_key(
    core: CoreHandle,
    scope: FileScope,
    stream: ::core::ffi::c_int,
) -> Option<ClientFileKey> {
    core.with_registry(|registry| registry.client_file_key(scope, stream))
}

pub(crate) unsafe fn file_keys(core: CoreHandle, scope: FileScope) -> Vec<ClientFileKey> {
    core.with_registry(|registry| {
        registry
            .client_file_keys(scope)
            .collect()
    })
}

unsafe fn file_scope(c: *mut client) -> FileScope {
    if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
        FileScope::Role
    } else {
        FileScope::Client(
            (*c).model_key
                .expect("client missing model key"),
        )
    }
}
unsafe fn file_get_path(mut c: *mut client, mut file: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let mut home: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut full_path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if strncmp(file, b"~/\0".as_ptr() as *const ::core::ffi::c_char, 2 as size_t) != 0 as ::core::ffi::c_int {
        path = xstrdup(file);
    } else {
        home = find_home();
        if home.is_null() {
            home = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        xasprintf(
            &raw mut path,
            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            home,
            file.offset(1 as ::core::ffi::c_int as isize),
        );
    }
    if *path as ::core::ffi::c_int == '/' as ::core::ffi::c_int {
        return path;
    }
    xasprintf(
        &raw mut full_path,
        b"%s/%s\0".as_ptr() as *const ::core::ffi::c_char,
        server_client_get_cwd(c, ::core::ptr::null_mut::<session>()),
        path,
    );
    free(path as *mut ::core::ffi::c_void);
    return full_path;
}
pub unsafe fn file_create_with_peer(
    core: CoreHandle,
    peer: *mut tmuxpeer,
    stream: ::core::ffi::c_int,
    cb: client_file_cb,
    cbdata: *mut ::core::ffi::c_void,
) -> ClientFileKey {
    assert!(!core.is_shutting_down(), "client file admitted during shutdown");
    let file =
        Box::new(client_file::new(core, FileScope::Role, ::core::ptr::null_mut(), peer, stream, cb, cbdata));
    let key = core
        .with_registry(|registry| registry.try_insert_client_file(FileScope::Role, stream, file))
        .unwrap_or_else(|file| {
            drop(file);
            fatalx(
                b"failed to register client file\0"
                    .as_ptr()
                    .cast(),
            )
        });
    core.with_registry(|registry| {
        registry
            .client_file_mut(key)
            .expect("inserted client file disappeared")
            .key = Some(key);
    });
    key
}

pub unsafe fn file_create_with_client(
    core: CoreHandle,
    mut c: *mut client,
    stream: ::core::ffi::c_int,
    cb: client_file_cb,
    cbdata: *mut ::core::ffi::c_void,
) -> ClientFileKey {
    assert!(!core.is_shutting_down(), "client file admitted during shutdown");
    let scope = file_scope(c);
    if !c.is_null() && (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
        c = ::core::ptr::null_mut::<client>();
    }
    let peer = if c.is_null() {
        ::core::ptr::null_mut()
    } else {
        (*c).peer
    };
    let file = Box::new(client_file::new(core, scope, c, peer, stream, cb, cbdata));
    let key = core
        .with_registry(|registry| registry.try_insert_client_file(scope, stream, file))
        .unwrap_or_else(|file| {
            drop(file);
            fatalx(
                b"failed to register client file\0"
                    .as_ptr()
                    .cast(),
            )
        });
    core.with_registry(|registry| {
        registry
            .client_file_mut(key)
            .expect("inserted client file disappeared")
            .key = Some(key);
    });
    if !c.is_null() {
        (*c).references += 1;
    }
    key
}

unsafe fn file_record_error(cf: *mut client_file, error: ::core::ffi::c_int) {
    if error != 0 && file_state(cf).error == 0 {
        file_state_mut(cf).error = error;
    }
}

unsafe fn file_append_or_fatal(cf: *mut client_file, bytes: &[u8]) {
    if file_state_mut(cf)
        .buffer
        .append(bytes)
        .is_err()
    {
        fatalx(
            b"out of memory\0"
                .as_ptr()
                .cast(),
        );
    }
}

unsafe fn file_request_completion(
    core: CoreHandle,
    key: ClientFileKey,
    error: ::core::ffi::c_int,
    callback: FileTerminalCallback,
) -> bool {
    let Some(current_error) = core.with_registry(|registry| {
        let file = registry.client_file(key)?;
        matches!(
            file.state
                .completion,
            FileCompletionState::Open
        )
        .then_some(
            file.state
                .error,
        )
    }) else {
        return false;
    };
    if core
        .try_enqueue_file_done(key)
        .is_err()
    {
        fatalx(
            b"failed to queue client file completion\0"
                .as_ptr()
                .cast(),
        );
    }
    let terminal = FileTerminal {
        error: if current_error == 0 { error } else { current_error },
        callback,
    };
    core.with_registry(|registry| {
        let file = registry
            .client_file_mut(key)
            .expect("queued client file disappeared");
        debug_assert!(matches!(
            file.state
                .completion,
            FileCompletionState::Open
        ));
        file.state
            .error = terminal.error;
        file.state
            .completion = FileCompletionState::Queued(terminal);
    });
    true
}

pub unsafe fn file_fire_done(core: CoreHandle, key: ClientFileKey, error: ::core::ffi::c_int) -> bool {
    file_request_completion(core, key, error, FileTerminalCallback::Done)
}

fn file_callback_allowed(closed: bool, client_flags: Option<uint64_t>) -> bool {
    closed || client_flags.is_none() || client_flags.is_some_and(|flags| flags & CLIENT_DEAD as u64 == 0)
}

unsafe fn file_deliver_completion(core: CoreHandle, key: ClientFileKey) -> bool {
    let Some(terminal) = core.with_registry(|registry| {
        let terminal = match registry
            .client_file(key)?
            .state
            .completion
        {
            FileCompletionState::Queued(terminal) => terminal,
            FileCompletionState::Open | FileCompletionState::Delivered(_) => return None,
        };
        registry
            .client_file_mut(key)
            .unwrap()
            .state
            .completion = FileCompletionState::Delivered(terminal);
        Some(terminal)
    }) else {
        return false;
    };
    let cf = file_pointer(core, key).expect("delivering client file disappeared");
    let c = (*cf).c;
    let client_flags = (!c.is_null()).then(|| (*c).flags);
    if let Some(callback) = file_state(cf).callback {
        match terminal.callback {
            FileTerminalCallback::Done if file_callback_allowed(file_state(cf).closed, client_flags) => {
                let _ = callback(
                    core,
                    c,
                    (*cf).path,
                    terminal.error,
                    1,
                    file_state(cf)
                        .buffer
                        .as_bytes(),
                    (*cf).data,
                );
            }
            FileTerminalCallback::Check => {
                let _ = callback(core, ::core::ptr::null_mut(), ::core::ptr::null(), 0, -1, &[], (*cf).data);
            }
            FileTerminalCallback::Done | FileTerminalCallback::Silent => {}
        }
    }
    let file = core
        .with_registry(|registry| registry.remove_client_file(key))
        .expect("delivered client file disappeared");
    if !c.is_null() {
        server_client_unref(c);
    }
    drop(file);
    true
}

unsafe fn file_fire_read(core: CoreHandle, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    if let Some(callback) = file_state(cf).callback {
        let consumed = callback(
            core,
            (*cf).c,
            (*cf).path,
            file_state(cf).error,
            0 as ::core::ffi::c_int,
            file_state(cf)
                .buffer
                .as_bytes(),
            (*cf).data,
        );
        file_state_mut(cf)
            .buffer
            .drain(consumed);
    }
}

pub(crate) unsafe fn file_pending_bytes(core: CoreHandle, key: ClientFileKey) -> usize {
    core.with_registry(|registry| {
        registry
            .client_file(key)
            .map_or(0, |file| {
                file.state
                    .buffer
                    .len()
            })
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_can_print(mut c: *mut client) -> ::core::ffi::c_int {
    if c.is_null()
        || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
        || (*c).flags & CLIENT_DEAD as uint64_t != 0
        || (*c).flags & CLIENT_CONTROL as uint64_t != 0
    {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}

/// Builds one message and writes it to the client's stdout file (stream 1).
///
/// `file_can_print` is checked before any formatting, matching the C path: a
/// client that cannot take output never allocates a message. The message is
/// assembled in full, then cut at its first NUL because `xvasprintf` produced a
/// C string. A failed allocation is fatal and never reaches the sink.
pub(crate) unsafe fn file_print_fmt(c: *mut client, build: impl FnOnce(&mut ByteWriter)) {
    file_print_formatted(c, 1, STDOUT_FILENO, build);
}

/// Builds one message and writes it to the client's stderr file (stream 2).
///
/// Assembly, the first-NUL cut, and the fatal-on-failure policy match
/// [`file_print_fmt`].
pub(crate) unsafe fn file_error_fmt(c: *mut client, build: impl FnOnce(&mut ByteWriter)) {
    file_print_formatted(c, 2, STDERR_FILENO, build);
}

unsafe fn file_print_formatted(
    c: *mut client,
    stream: ::core::ffi::c_int,
    fd: ::core::ffi::c_int,
    build: impl FnOnce(&mut ByteWriter),
) {
    if file_can_print(c) == 0 {
        return;
    }
    match try_build_bytes(build) {
        Ok(message) => file_print_bytes(c, stream, fd, c_string_bytes(&message)),
        Err(_cause) => fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char),
    }
}

unsafe fn file_print_bytes(c: *mut client, stream: ::core::ffi::c_int, fd: ::core::ffi::c_int, bytes: &[u8]) {
    let core = (*c)
        .core_handle
        .expect("client missing core handle");
    if core.is_shutting_down() {
        return;
    }
    let scope = FileScope::Client(
        (*c).model_key
            .expect("client missing model key"),
    );
    if let Some(key) = file_key(core, scope, stream) {
        let cf = file_pointer(core, key).expect("indexed client file disappeared");
        file_append_or_fatal(cf, bytes);
        file_push(core, key);
        return;
    }

    let key = file_create_with_client(core, c, stream, None, NULL);
    let cf = file_pointer(core, key).expect("created client file disappeared");
    (*cf).path = xstrdup(
        b"-\0"
            .as_ptr()
            .cast(),
    );
    file_append_or_fatal(cf, bytes);
    let mut msg = msg_write_open {
        stream,
        fd,
        flags: 0,
    };
    proc_send(
        (*c).peer,
        msgtype::MSG_WRITE_OPEN,
        -1,
        (&raw mut msg).cast(),
        ::core::mem::size_of::<msg_write_open>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_print_buffer(
    mut c: *mut client,
    mut data: *mut ::core::ffi::c_void,
    mut size: size_t,
) {
    if file_can_print(c) == 0 {
        return;
    }
    let bytes = if size == 0 {
        &[]
    } else {
        ::core::slice::from_raw_parts(data.cast::<u8>(), size)
    };
    file_print_bytes(c, 1, STDOUT_FILENO, bytes);
}
pub unsafe fn file_write(
    core: CoreHandle,
    mut c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut flags: ::core::ffi::c_int,
    mut bdata: *const ::core::ffi::c_void,
    mut bsize: size_t,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    if core.is_shutting_down() {
        if let Some(callback) = cb {
            let _ = callback(core, c, path, EINTR, 1, &[], cbdata);
        }
        return;
    }
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut key: Option<ClientFileKey> = None;
    let mut msg: *mut msg_write_open = ::core::ptr::null_mut::<msg_write_open>();
    let mut msglen: size_t = 0;
    let mut fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let stream = core
        .allocate_file_stream()
        .unwrap_or_else(|_| {
            fatalx(
                b"file stream exhausted\0"
                    .as_ptr()
                    .cast(),
            )
        });
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut mode: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    '_done: {
        if strcmp(path, b"-\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
            let created = file_create_with_client(core, c, stream, cb, cbdata);
            key = Some(created);
            cf = file_pointer(core, created).expect("created client file disappeared");
            (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
            fd = STDOUT_FILENO;
            if c.is_null()
                || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
                || (*c).flags & CLIENT_CONTROL as uint64_t != 0
            {
                file_record_error(cf, EBADF);
                break '_done;
            }
        } else {
            let created = file_create_with_client(core, c, stream, cb, cbdata);
            key = Some(created);
            cf = file_pointer(core, created).expect("created client file disappeared");
            (*cf).path = file_get_path(c, path);
            if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
                if flags & O_APPEND != 0 {
                    mode = b"ab\0".as_ptr() as *const ::core::ffi::c_char;
                } else {
                    mode = b"wb\0".as_ptr() as *const ::core::ffi::c_char;
                }
                f = fopen((*cf).path, mode);
                if f.is_null() {
                    file_record_error(cf, *__errno_location());
                    break '_done;
                } else if fwrite(bdata, 1 as size_t, bsize, f) != bsize {
                    fclose(f);
                    file_record_error(cf, EIO);
                    break '_done;
                } else {
                    fclose(f);
                    break '_done;
                }
            }
        }
        let bytes = if bsize == 0 {
            &[]
        } else {
            ::core::slice::from_raw_parts(bdata.cast::<u8>(), bsize)
        };
        if file_state_mut(cf)
            .buffer
            .append(bytes)
            .is_err()
        {
            file_record_error(cf, ENOMEM);
            break '_done;
        }
        msglen = strlen((*cf).path)
            .wrapping_add(1 as size_t)
            .wrapping_add(::core::mem::size_of::<msg_write_open>());
        if msglen > (MAX_IMSGSIZE as usize).wrapping_sub(WIRE_HEADER_LEN) {
            file_record_error(cf, E2BIG);
        } else {
            msg = xmalloc(msglen) as *mut msg_write_open;
            (*msg).stream = (*cf).stream;
            (*msg).fd = fd;
            (*msg).flags = flags;
            memcpy(
                msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
                (*cf).path as *const ::core::ffi::c_void,
                msglen.wrapping_sub(::core::mem::size_of::<msg_write_open>()),
            );
            if proc_send(
                (*cf).peer,
                msgtype::MSG_WRITE_OPEN,
                -1 as ::core::ffi::c_int,
                msg as *const ::core::ffi::c_void,
                msglen,
            ) != 0 as ::core::ffi::c_int
            {
                free(msg as *mut ::core::ffi::c_void);
                file_record_error(cf, EINVAL);
            } else {
                free(msg as *mut ::core::ffi::c_void);
                return;
            }
        }
    }
    file_fire_done(core, key.expect("client file was not created"), file_state(cf).error);
}
pub unsafe fn file_read(
    core: CoreHandle,
    mut c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) -> Option<ClientFileKey> {
    if core.is_shutting_down() {
        if let Some(callback) = cb {
            let _ = callback(core, c, path, EINTR, 1, &[], cbdata);
        }
        return None;
    }
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut key: Option<ClientFileKey> = None;
    let mut msg: *mut msg_read_open = ::core::ptr::null_mut::<msg_read_open>();
    let mut msglen: size_t = 0;
    let mut fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let stream = core
        .allocate_file_stream()
        .unwrap_or_else(|_| {
            fatalx(
                b"file stream exhausted\0"
                    .as_ptr()
                    .cast(),
            )
        });
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut size: size_t = 0;
    let mut buffer: [::core::ffi::c_char; 8192] = [0; 8192];
    '_done: {
        if strcmp(path, b"-\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
            let created = file_create_with_client(core, c, stream, cb, cbdata);
            key = Some(created);
            cf = file_pointer(core, created).expect("created client file disappeared");
            (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
            fd = STDIN_FILENO;
            if c.is_null()
                || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
                || (*c).flags & CLIENT_CONTROL as uint64_t != 0
            {
                file_record_error(cf, EBADF);
                break '_done;
            }
        } else {
            let created = file_create_with_client(core, c, stream, cb, cbdata);
            key = Some(created);
            cf = file_pointer(core, created).expect("created client file disappeared");
            (*cf).path = file_get_path(c, path);
            if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
                f = fopen((*cf).path, b"rb\0".as_ptr() as *const ::core::ffi::c_char);
                if f.is_null() {
                    file_record_error(cf, *__errno_location());
                    break '_done;
                } else {
                    loop {
                        size = fread(
                            &raw mut buffer as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
                            1 as size_t,
                            ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
                            f,
                        ) as size_t;
                        if ferror(f) != 0 {
                            file_record_error(cf, *__errno_location());
                            break '_done;
                        } else if file_state_mut(cf)
                            .buffer
                            .append(::core::slice::from_raw_parts(
                                buffer
                                    .as_ptr()
                                    .cast::<u8>(),
                                size,
                            ))
                            .is_err()
                        {
                            file_record_error(cf, ENOMEM);
                            break '_done;
                        } else if size != ::core::mem::size_of::<[::core::ffi::c_char; 8192]>() {
                            break;
                        }
                    }
                    if ferror(f) != 0 {
                        file_record_error(cf, EIO);
                        break '_done;
                    } else {
                        break '_done;
                    }
                }
            }
        }
        msglen = strlen((*cf).path)
            .wrapping_add(1 as size_t)
            .wrapping_add(::core::mem::size_of::<msg_read_open>());
        if msglen > (MAX_IMSGSIZE as usize).wrapping_sub(WIRE_HEADER_LEN) {
            file_record_error(cf, E2BIG);
        } else {
            msg = xmalloc(msglen) as *mut msg_read_open;
            (*msg).stream = (*cf).stream;
            (*msg).fd = fd;
            memcpy(
                msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
                (*cf).path as *const ::core::ffi::c_void,
                msglen.wrapping_sub(::core::mem::size_of::<msg_read_open>()),
            );
            if proc_send(
                (*cf).peer,
                msgtype::MSG_READ_OPEN,
                -1 as ::core::ffi::c_int,
                msg as *const ::core::ffi::c_void,
                msglen,
            ) != 0 as ::core::ffi::c_int
            {
                free(msg as *mut ::core::ffi::c_void);
                file_record_error(cf, EINVAL);
            } else {
                free(msg as *mut ::core::ffi::c_void);
                return key;
            }
        }
    }
    if !f.is_null() {
        fclose(f);
    }
    file_fire_done(core, key.expect("client file was not created"), file_state(cf).error);
    None
}
pub unsafe fn file_cancel(core: CoreHandle, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    let mut msg: msg_read_cancel = msg_read_cancel {
        stream: 0,
    };
    log_debug(b"read cancel file %d\0".as_ptr() as *const ::core::ffi::c_char, (*cf).stream);
    if file_state(cf).closed {
        return;
    }
    file_state_mut(cf).closed = true;
    msg.stream = (*cf).stream;
    proc_send(
        (*cf).peer,
        msgtype::MSG_READ_CANCEL,
        -1 as ::core::ffi::c_int,
        &raw mut msg as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_read_cancel>(),
    );
}
unsafe fn file_push(core: CoreHandle, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    let mut msg: *mut msg_write_data = ::core::ptr::null_mut::<msg_write_data>();
    let mut msglen: size_t = 0;
    let mut sent: size_t = 0;
    let mut left: size_t = 0;
    let mut close_0: msg_write_close = msg_write_close {
        stream: 0,
    };
    msg = xmalloc(::core::mem::size_of::<msg_write_data>()) as *mut msg_write_data;
    left = file_state(cf)
        .buffer
        .len();
    while left != 0 as size_t {
        sent = left;
        if sent
            > (MAX_IMSGSIZE as usize)
                .wrapping_sub(WIRE_HEADER_LEN)
                .wrapping_sub(::core::mem::size_of::<msg_write_data>())
        {
            sent = (MAX_IMSGSIZE as usize)
                .wrapping_sub(WIRE_HEADER_LEN)
                .wrapping_sub(::core::mem::size_of::<msg_write_data>()) as size_t;
        }
        msglen = ::core::mem::size_of::<msg_write_data>().wrapping_add(sent) as size_t;
        msg = xrealloc(msg as *mut ::core::ffi::c_void, msglen) as *mut msg_write_data;
        (*msg).stream = (*cf).stream;
        memcpy(
            msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
            file_state(cf)
                .buffer
                .as_bytes()
                .as_ptr()
                .cast(),
            sent,
        );
        if proc_send(
            (*cf).peer,
            msgtype::MSG_WRITE,
            -1 as ::core::ffi::c_int,
            msg as *const ::core::ffi::c_void,
            msglen,
        ) != 0 as ::core::ffi::c_int
        {
            break;
        }
        file_state_mut(cf)
            .buffer
            .drain(sent);
        left = file_state(cf)
            .buffer
            .len();
        log_debug(
            b"file %d sent %zu, left %zu\0".as_ptr() as *const ::core::ffi::c_char,
            (*cf).stream,
            sent,
            left,
        );
    }
    if left != 0 as size_t {
        file_state_mut(cf).push_pending = true;
    } else if (*cf).stream > 2 as ::core::ffi::c_int {
        close_0.stream = (*cf).stream;
        proc_send(
            (*cf).peer,
            msgtype::MSG_WRITE_CLOSE,
            -1 as ::core::ffi::c_int,
            &raw mut close_0 as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_close>(),
        );
        if (*cf)
            .c
            .is_null()
            || !(*(*cf).c).flags as ::core::ffi::c_ulonglong & CLIENT_WRITE_ACK != 0
        {
            file_fire_done(core, key, file_state(cf).error);
        }
    }
    free(msg as *mut ::core::ffi::c_void);
}

unsafe fn file_retry_pending_pushes(core: CoreHandle) {
    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        if !file_state(cf).push_pending {
            continue;
        }
        file_state_mut(cf).push_pending = false;
        if (*cf)
            .c
            .is_null()
            || !(*(*cf).c).flags & CLIENT_DEAD as uint64_t != 0
        {
            file_push(core, key);
        }
    }
}

pub unsafe fn file_write_left(core: CoreHandle, scope: FileScope) -> ::core::ffi::c_int {
    let mut waiting: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    for key in file_keys(core, scope) {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        if matches!(
            &file_state(cf).io,
            Some(ClientFileIo::PollableWrite { unwritten, .. }) if *unwritten != 0
        ) {
            waiting += 1;
        }
    }
    return (waiting != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe fn file_close_resource(io: &mut IoContext<'_>, cf: *mut client_file) {
    let Some(native) = file_state_mut(cf)
        .io
        .take()
    else {
        return;
    };
    let resource = match native {
        ClientFileIo::ImmediateRead {
            resource,
        }
        | ClientFileIo::ImmediateWrite {
            resource,
            ..
        }
        | ClientFileIo::PollableRead {
            resource,
            ..
        }
        | ClientFileIo::PollableWrite {
            resource,
            ..
        } => resource,
    };
    if matches!(
        io.resources()
            .lifecycle(resource),
        Ok(crate::runtime::io::ResourceLifecycle::Active)
    ) {
        let _ = io
            .resources_mut()
            .begin_quiesce(resource, QuiesceIntent::Close);
    }
    let _ = io
        .resources_mut()
        .finish_quiesce(resource);
}

unsafe fn file_shutdown_owner_without_io(core: CoreHandle, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    file_state_mut(cf).closed = true;
    file_state_mut(cf).shutdown_requested = true;
    file_request_completion(core, key, EINTR, FileTerminalCallback::Done);
}

pub(crate) unsafe fn file_shutdown_begin(io: &mut IoContext<'_>) {
    let core = io.core_handle();
    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        file_state_mut(cf).closed = true;
        file_state_mut(cf).shutdown_requested = true;
        match file_state_mut(cf)
            .io
            .as_mut()
        {
            None => file_shutdown_owner_without_io(core, key),
            Some(ClientFileIo::ImmediateRead {
                ..
            }) => {
                file_close_resource(io, cf);
                file_request_completion(core, key, EINTR, FileTerminalCallback::Done);
            }
            Some(ClientFileIo::ImmediateWrite {
                close_requested,
                ..
            }) => {
                *close_requested = true;
                io.request_core_turn();
            }
            Some(ClientFileIo::PollableRead {
                cancel,
                ..
            }) => {
                cancel.send_replace(true);
            }
            Some(ClientFileIo::PollableWrite {
                close_requested,
                ..
            }) => {
                *close_requested = true;
                file_pollable_write_flush(cf);
            }
        }
    }
}

unsafe fn file_shutdown_completion_ready(io: &mut IoContext<'_>, key: ClientFileKey) -> bool {
    let core = io.core_handle();
    let Some(cf) = file_pointer(core, key) else {
        return true;
    };
    if !file_state(cf).shutdown_requested {
        return true;
    }
    match file_state(cf)
        .io
        .as_ref()
    {
        None => true,
        Some(ClientFileIo::ImmediateWrite {
            ..
        }) => false,
        Some(ClientFileIo::PollableRead {
            source,
            ..
        })
        | Some(ClientFileIo::PollableWrite {
            source,
            ..
        }) if io
            .resources()
            .has_task(*source) =>
        {
            false
        }
        Some(ClientFileIo::ImmediateRead {
            ..
        })
        | Some(ClientFileIo::PollableRead {
            ..
        })
        | Some(ClientFileIo::PollableWrite {
            ..
        }) => {
            file_close_resource(io, cf);
            true
        }
    }
}

unsafe fn file_write_finished(core: CoreHandle, io: &mut IoContext<'_>, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    let mut msg: msg_write_done = msg_write_done {
        stream: 0,
        error: 0,
    };
    file_close_resource(io, cf);
    msg.stream = (*cf).stream;
    msg.error = file_state(cf).error;
    proc_send(
        (*cf).peer,
        msgtype::MSG_WRITE_DONE,
        -1 as ::core::ffi::c_int,
        &raw mut msg as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_write_done>(),
    );
    file_request_completion(core, key, file_state(cf).error, FileTerminalCallback::Check);
}

/// Report what client files still hold: the read/write buffer every file owns,
/// and whatever its write path has accepted but not yet handed on.
///
/// The two write paths hold their tails in different places. An immediate write
/// keeps its chunks itself, with a cursor marking how much of the front one the
/// descriptor already took. A pollable write hands chunks to a task over a
/// bounded channel, so the only ones left here are those the channel could not
/// take yet; the channel answers for what it queued and the task answers for
/// what it is writing. `unwritten` spans all three stages at once, so reporting
/// it as well would count one chunk several times over.
///
/// Descriptors and tasks belong to the resource table.
#[cfg(any(test, soma_internal_resource_probe))]
pub(crate) fn census(io: &mut IoContext<'_>, census: &mut crate::runtime::census::ResourceCensus) {
    // SAFETY: the registry outlives the role; the census runs between turns.
    unsafe {
        io.model_handle()
            .with_registry(|registry| {
                let keys: Vec<_> = registry
                    .client_file_keys_all()
                    .collect();
                for key in keys {
                    let Some(file) = registry.client_file(key) else {
                        continue;
                    };
                    census.add_payload(
                        file.state
                            .buffer
                            .len(),
                        file.state
                            .buffer
                            .capacity(),
                    );
                    match file
                        .state
                        .io
                        .as_ref()
                    {
                        Some(ClientFileIo::ImmediateWrite {
                            pending,
                            ..
                        }) => {
                            for (bytes, cursor) in pending {
                                let unwritten = census.checked_difference(
                                    bytes.len(),
                                    *cursor,
                                    "immediate write cursor passed the end of its chunk",
                                );
                                census.add_payload(unwritten, bytes.capacity());
                            }
                        }
                        Some(ClientFileIo::PollableWrite {
                            backlog,
                            ..
                        }) => {
                            census.add_payload(
                                backlog
                                    .iter()
                                    .map(Vec::len)
                                    .sum(),
                                backlog
                                    .iter()
                                    .map(Vec::capacity)
                                    .sum(),
                            );
                        }
                        Some(ClientFileIo::ImmediateRead {
                            ..
                        })
                        | Some(ClientFileIo::PollableRead {
                            ..
                        })
                        | None => {}
                    }
                }
            });
    }
    census.cover(crate::runtime::census::OwnerFamily::File);
}

unsafe fn file_immediate_write_turn(io: &mut IoContext<'_>, cf: *mut client_file) -> bool {
    let Some(ClientFileIo::ImmediateWrite {
        resource,
        pending,
        close_requested,
    }) = file_state_mut(cf)
        .io
        .as_mut()
    else {
        return false;
    };
    let Some((bytes, cursor)) = pending.front_mut() else {
        return *close_requested;
    };
    let Ok(descriptor) = io
        .resources()
        .descriptor(*resource)
    else {
        file_record_error(cf, EIO);
        pending.clear();
        return *close_requested;
    };
    match fd_write(descriptor, &bytes[*cursor..]) {
        Ok(0) => {
            file_record_error(cf, EIO);
            pending.clear();
        }
        Ok(written) => {
            *cursor += written;
            if *cursor == bytes.len() {
                pending.pop_front();
            }
        }
        Err(error) => {
            file_record_error(cf, error as i32);
            pending.clear();
        }
    }
    *close_requested && pending.is_empty()
}

unsafe fn file_immediate_read_turn(io: &mut IoContext<'_>, cf: *mut client_file) -> bool {
    let Some(ClientFileIo::ImmediateRead {
        resource,
    }) = file_state(cf)
        .io
        .as_ref()
    else {
        return false;
    };
    let Ok(descriptor) = io
        .resources()
        .descriptor(*resource)
    else {
        file_record_error(cf, EIO);
        return true;
    };
    let mut bytes = vec![0; 16 * 1024];
    match fd_read(descriptor, &mut bytes) {
        Ok(0) => true,
        Ok(length) => {
            file_send_read(cf, &bytes[..length]);
            false
        }
        Err(error) => {
            file_record_error(cf, error as i32);
            true
        }
    }
}

unsafe fn file_read_finished(core: CoreHandle, io: &mut IoContext<'_>, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    let mut done = msg_read_done {
        stream: (*cf).stream,
        error: file_state(cf).error,
    };
    proc_send(
        (*cf).peer,
        msgtype::MSG_READ_DONE,
        -1,
        (&raw mut done).cast(),
        ::core::mem::size_of::<msg_read_done>(),
    );
    file_close_resource(io, cf);
    file_request_completion(core, key, file_state(cf).error, FileTerminalCallback::Silent);
}

unsafe fn file_install_io(
    io: &mut IoContext<'_>,
    cf: *mut client_file,
    descriptor: OwnedFd,
    read_mode: bool,
) -> Result<(), ::core::ffi::c_int> {
    let class = classify(
        descriptor
            .as_fd()
            .as_raw_fd(),
    )
    .map_err(|error| {
        error
            .raw_os_error()
            .unwrap_or(EIO)
    })?;
    let resource = io
        .resources_mut()
        .try_register(UnregisteredResource::fd(descriptor), ModelLink::File((*cf).stream))
        .map_err(|error| {
            drop(error.into_resource());
            EIO
        })?;
    if matches!(class, FdClass::Immediate(_)) {
        file_state_mut(cf).io = Some(if read_mode {
            ClientFileIo::ImmediateRead {
                resource,
            }
        } else {
            ClientFileIo::ImmediateWrite {
                resource,
                pending: VecDeque::new(),
                close_requested: false,
            }
        });
        return Ok(());
    }

    let source = io
        .resources()
        .source(resource)
        .map_err(|_| EIO)?;
    let lease = io
        .resources()
        .try_lease_pollable(resource)
        .map_err(|_| EIO)?;
    let (cancel, cancel_receiver) = watch::channel(false);
    let (mode, output) = if read_mode {
        (FileTaskMode::Read, None)
    } else {
        let (sender, receiver) = file_output_channel();
        (FileTaskMode::Write(receiver), Some(sender))
    };
    let task = FileTransport::new(
        source,
        lease,
        mode,
        io.file_events(),
        cancel_receiver,
        ResourceFlowProducer::new(source, io.data_entry()),
    );
    io.try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Pollable), task.run())
        .map_err(|_| EIO)?;
    file_state_mut(cf).io = Some(if read_mode {
        ClientFileIo::PollableRead {
            resource,
            source,
            cancel,
        }
    } else {
        ClientFileIo::PollableWrite {
            resource,
            source,
            output,
            cancel,
            backlog: VecDeque::new(),
            close_requested: false,
            unwritten: 0,
        }
    });
    Ok(())
}
pub unsafe fn file_write_open(
    core: CoreHandle,
    io: &mut IoContext<'_>,
    mut peer: *mut tmuxpeer,
    message: &mut PeerMessage,
    mut allow_streams: ::core::ffi::c_int,
    mut close_received: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_write_open = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_write_open>();
    let mut path: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut reply: msg_write_ready = msg_write_ready {
        stream: 0,
        error: 0,
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let flags: ::core::ffi::c_int = O_NONBLOCK | O_WRONLY | O_CREAT;
    let mut error: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut fd = -1;
    if msglen < ::core::mem::size_of::<msg_write_open>() {
        fatalx(b"bad MSG_WRITE_OPEN size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if msglen == ::core::mem::size_of::<msg_write_open>() {
        path = b"-\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        path = msg.offset(1 as ::core::ffi::c_int as isize) as *const ::core::ffi::c_char;
    }
    log_debug(b"open write file %d %s\0".as_ptr() as *const ::core::ffi::c_char, (*msg).stream, path);
    if file_key(core, FileScope::Role, (*msg).stream).is_some() {
        error = EBADF;
    } else {
        let key = file_create_with_peer(core, peer, (*msg).stream, cb, cbdata);
        cf = file_pointer(core, key).expect("created client file disappeared");
        if file_state(cf).closed {
            error = EBADF;
        } else {
            if (*msg).fd == -1 as ::core::ffi::c_int {
                fd = open(path, (*msg).flags | flags, 0o644 as ::core::ffi::c_int);
            } else if allow_streams != 0 {
                if (*msg).fd != STDOUT_FILENO && (*msg).fd != STDERR_FILENO {
                    *__errno_location() = EBADF;
                } else {
                    fd = dup((*msg).fd);
                    if close_received != 0 {
                        close((*msg).fd);
                    }
                }
            } else {
                *__errno_location() = EBADF;
            }
            if fd == -1 as ::core::ffi::c_int {
                error = *__errno_location();
            } else if let Err(io_error) = file_install_io(io, cf, OwnedFd::from_raw_fd(fd), false) {
                error = io_error;
            }
        }
    }
    reply.stream = (*msg).stream;
    reply.error = error;
    proc_send(
        peer,
        msgtype::MSG_WRITE_READY,
        -1 as ::core::ffi::c_int,
        &raw mut reply as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_write_ready>(),
    );
}
pub unsafe fn file_write_data(core: CoreHandle, io: &mut IoContext<'_>, message: &mut PeerMessage) {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_write_data = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_write_data>();
    let mut size: size_t = msglen.wrapping_sub(::core::mem::size_of::<msg_write_data>());
    if msglen < ::core::mem::size_of::<msg_write_data>() {
        fatalx(b"bad MSG_WRITE size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    let Some(key) = file_key(core, FileScope::Role, (*msg).stream) else {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    log_debug(b"write %zu to file %d\0".as_ptr() as *const ::core::ffi::c_char, size, (*cf).stream);
    let bytes = ::core::slice::from_raw_parts(
        msg.offset(1)
            .cast::<u8>(),
        size,
    );
    match file_state_mut(cf)
        .io
        .as_mut()
    {
        Some(ClientFileIo::ImmediateWrite {
            pending,
            ..
        }) => {
            pending.push_back((bytes.to_vec(), 0));
            let _ = file_immediate_write_turn(io, cf);
        }
        Some(ClientFileIo::PollableWrite {
            output: Some(_),
            backlog,
            unwritten,
            ..
        }) => {
            backlog.push_back(bytes.to_vec());
            *unwritten += bytes.len();
            file_pollable_write_flush(cf);
        }
        _ => {}
    }
}
pub unsafe fn file_write_close(core: CoreHandle, io: &mut IoContext<'_>, message: &mut PeerMessage) {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_write_close = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_write_close>();
    if msglen != ::core::mem::size_of::<msg_write_close>() {
        fatalx(b"bad MSG_WRITE_CLOSE size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    let Some(key) = file_key(core, FileScope::Role, (*msg).stream) else {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    log_debug(b"close file %d\0".as_ptr() as *const ::core::ffi::c_char, (*cf).stream);
    file_state_mut(cf).closed = true;
    match file_state_mut(cf)
        .io
        .as_mut()
    {
        Some(ClientFileIo::ImmediateWrite {
            close_requested,
            ..
        }) => {
            *close_requested = true;
            if file_immediate_write_turn(io, cf) {
                file_write_finished(core, io, key);
            }
        }
        Some(ClientFileIo::ImmediateRead {
            ..
        })
        | None => file_write_finished(core, io, key),
        Some(ClientFileIo::PollableWrite {
            close_requested,
            ..
        }) => {
            *close_requested = true;
            file_pollable_write_flush(cf);
        }
        Some(ClientFileIo::PollableRead {
            ..
        }) => {}
    }
}
unsafe fn file_send_read(cf: *mut client_file, bytes: &[u8]) {
    // Each MSG_READ frame must fit in one imsg (upstream file_read_callback);
    // `proc_send` refuses a larger payload, as upstream `imsg_compose` does.
    let chunk_limit = (MAX_IMSGSIZE as usize)
        .wrapping_sub(WIRE_HEADER_LEN)
        .wrapping_sub(::core::mem::size_of::<msg_read_data>());
    for chunk in bytes.chunks(chunk_limit) {
        log_debug(b"read %zu from file %d\0".as_ptr() as *const ::core::ffi::c_char, chunk.len(), (*cf).stream);
        let message_size = ::core::mem::size_of::<msg_read_data>() + chunk.len();
        let mut message = vec![0u8; message_size];
        let header = message
            .as_mut_ptr()
            .cast::<msg_read_data>();
        (*header).stream = (*cf).stream;
        message[::core::mem::size_of::<msg_read_data>()..].copy_from_slice(chunk);
        proc_send(
            (*cf).peer,
            msgtype::MSG_READ,
            -1,
            message
                .as_ptr()
                .cast(),
            message.len(),
        );
    }
}
pub unsafe fn file_read_open(
    core: CoreHandle,
    io: &mut IoContext<'_>,
    mut peer: *mut tmuxpeer,
    message: &mut PeerMessage,
    mut allow_streams: ::core::ffi::c_int,
    mut close_received: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_read_open = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_read_open>();
    let mut path: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut reply: msg_read_done = msg_read_done {
        stream: 0,
        error: 0,
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut key: Option<ClientFileKey> = None;
    let flags: ::core::ffi::c_int = O_NONBLOCK | O_RDONLY;
    let mut error: ::core::ffi::c_int = 0;
    let mut fd = -1;
    if msglen < ::core::mem::size_of::<msg_read_open>() {
        fatalx(b"bad MSG_READ_OPEN size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if msglen == ::core::mem::size_of::<msg_read_open>() {
        path = b"-\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        path = msg.offset(1 as ::core::ffi::c_int as isize) as *const ::core::ffi::c_char;
    }
    log_debug(b"open read file %d %s\0".as_ptr() as *const ::core::ffi::c_char, (*msg).stream, path);
    if file_key(core, FileScope::Role, (*msg).stream).is_some() {
        error = EBADF;
    } else {
        let created = file_create_with_peer(core, peer, (*msg).stream, cb, cbdata);
        key = Some(created);
        cf = file_pointer(core, created).expect("created client file disappeared");
        if file_state(cf).closed {
            error = EBADF;
        } else {
            if (*msg).fd == -1 as ::core::ffi::c_int {
                fd = open(path, flags);
            } else if allow_streams != 0 {
                if (*msg).fd != STDIN_FILENO {
                    *__errno_location() = EBADF;
                } else {
                    fd = dup((*msg).fd);
                    if close_received != 0 {
                        close((*msg).fd);
                    }
                }
            } else {
                *__errno_location() = EBADF;
            }
            if fd == -1 as ::core::ffi::c_int {
                error = *__errno_location();
            } else if let Err(io_error) = file_install_io(io, cf, OwnedFd::from_raw_fd(fd), true) {
                error = io_error;
            } else if matches!(file_state(cf).io, Some(ClientFileIo::ImmediateRead { .. })) {
                if !file_immediate_read_turn(io, cf) {
                    return;
                }
                error = file_state(cf).error;
                file_close_resource(io, cf);
            } else {
                return;
            }
        }
    }
    reply.stream = (*msg).stream;
    reply.error = error;
    proc_send(
        peer,
        msgtype::MSG_READ_DONE,
        -1 as ::core::ffi::c_int,
        &raw mut reply as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_read_done>(),
    );
    if let Some(key) = key
        && file_state(cf)
            .io
            .is_none()
    {
        file_request_completion(core, key, error, FileTerminalCallback::Silent);
    }
}
pub unsafe fn file_read_cancel(core: CoreHandle, io: &mut IoContext<'_>, message: &mut PeerMessage) {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_read_cancel = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_read_cancel>();
    if msglen != ::core::mem::size_of::<msg_read_cancel>() {
        fatalx(b"bad MSG_READ_CANCEL size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    let Some(key) = file_key(core, FileScope::Role, (*msg).stream) else {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    log_debug(b"cancel file %d\0".as_ptr() as *const ::core::ffi::c_char, (*cf).stream);
    if let Some(ClientFileIo::PollableRead {
        cancel,
        ..
    }) = file_state(cf)
        .io
        .as_ref()
    {
        let _ = cancel.send(true);
    } else {
        file_close_resource(io, cf);
        let mut done = msg_read_done {
            stream: (*cf).stream,
            error: 0,
        };
        proc_send(
            (*cf).peer,
            msgtype::MSG_READ_DONE,
            -1,
            (&raw mut done).cast(),
            ::core::mem::size_of::<msg_read_done>(),
        );
        file_request_completion(core, key, 0, FileTerminalCallback::Silent);
    }
}
pub unsafe fn file_write_ready(
    core: CoreHandle,
    scope: FileScope,
    message: &mut PeerMessage,
) -> ::core::ffi::c_int {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_write_ready = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_write_ready>();
    if msglen != ::core::mem::size_of::<msg_write_ready>() {
        return -1 as ::core::ffi::c_int;
    }
    let Some(key) = file_key(core, scope, (*msg).stream) else {
        return 0 as ::core::ffi::c_int;
    };
    if (*msg).error != 0 as ::core::ffi::c_int {
        file_fire_done(core, key, (*msg).error);
    } else {
        file_push(core, key);
    }
    return 0 as ::core::ffi::c_int;
}
pub unsafe fn file_write_done(
    core: CoreHandle,
    scope: FileScope,
    message: &mut PeerMessage,
) -> ::core::ffi::c_int {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_write_done = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_write_done>();
    if msglen != ::core::mem::size_of::<msg_write_done>() {
        return -1 as ::core::ffi::c_int;
    }
    let Some(key) = file_key(core, scope, (*msg).stream) else {
        return 0 as ::core::ffi::c_int;
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    if (*cf)
        .c
        .is_null()
        || !(*(*cf).c).flags as ::core::ffi::c_ulonglong & CLIENT_WRITE_ACK != 0
    {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(b"file %d write done\0".as_ptr() as *const ::core::ffi::c_char, (*cf).stream);
    file_fire_done(core, key, (*msg).error);
    return 0 as ::core::ffi::c_int;
}
pub unsafe fn file_read_data(
    core: CoreHandle,
    scope: FileScope,
    message: &mut PeerMessage,
) -> ::core::ffi::c_int {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_read_data = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_read_data>();
    let mut bdata: *mut ::core::ffi::c_void =
        msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void;
    let mut bsize: size_t = msglen.wrapping_sub(::core::mem::size_of::<msg_read_data>());
    if msglen < ::core::mem::size_of::<msg_read_data>() {
        return -1 as ::core::ffi::c_int;
    }
    let Some(key) = file_key(core, scope, (*msg).stream) else {
        return 0 as ::core::ffi::c_int;
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    log_debug(b"file %d read %zu bytes\0".as_ptr() as *const ::core::ffi::c_char, (*cf).stream, bsize);
    if file_state(cf).error == 0 && !file_state(cf).closed {
        let bytes = ::core::slice::from_raw_parts(bdata.cast::<u8>(), bsize);
        if file_state_mut(cf)
            .buffer
            .append(bytes)
            .is_err()
        {
            file_fire_done(core, key, ENOMEM);
        } else {
            file_fire_read(core, key);
        }
    }
    return 0 as ::core::ffi::c_int;
}
pub unsafe fn file_read_done(
    core: CoreHandle,
    scope: FileScope,
    message: &mut PeerMessage,
) -> ::core::ffi::c_int {
    let mut msglen: size_t = message
        .payload()
        .len();
    let mut msg: *mut msg_read_done = message
        .payload_mut()
        .as_mut_ptr()
        .cast::<msg_read_done>();
    if msglen != ::core::mem::size_of::<msg_read_done>() {
        return -1 as ::core::ffi::c_int;
    }
    let Some(key) = file_key(core, scope, (*msg).stream) else {
        return 0 as ::core::ffi::c_int;
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    log_debug(b"file %d read done\0".as_ptr() as *const ::core::ffi::c_char, (*cf).stream);
    file_fire_done(core, key, (*msg).error);
    return 0 as ::core::ffi::c_int;
}

pub(crate) unsafe fn file_dispatch(driver: &mut crate::app::driver::RoleDriver, remaining: &mut usize) {
    let core = driver
        .io_context()
        .core_handle();
    while let Some(key) = driver.pop_file_done(remaining) {
        if !file_shutdown_completion_ready(&mut driver.io_context(), key) {
            core.try_enqueue_file_done(key)
                .unwrap_or_else(|_| {
                    fatalx(
                        b"failed to defer client file shutdown\0"
                            .as_ptr()
                            .cast(),
                    )
                });
            continue;
        }
        file_deliver_completion(core, key);
    }

    driver.dispatch_file_turn(|_io, event| unsafe {
        let source = match &event {
            FileDriverEvent::Data {
                source,
                ..
            }
            | FileDriverEvent::WriteProgress {
                source,
                ..
            }
            | FileDriverEvent::Done {
                source,
                ..
            } => *source,
        };
        let Some(key) = file_find_source(core, source) else {
            return;
        };
        let Some(cf) = file_pointer(core, key) else {
            return;
        };
        match event {
            FileDriverEvent::Data {
                bytes,
                ..
            } => file_send_read(cf, &bytes),
            FileDriverEvent::WriteProgress {
                bytes,
                ..
            } => {
                if let Some(ClientFileIo::PollableWrite {
                    unwritten,
                    ..
                }) = file_state_mut(cf)
                    .io
                    .as_mut()
                {
                    *unwritten = unwritten.saturating_sub(bytes);
                }
                file_pollable_write_flush(cf);
                if let Some(callback) = file_state(cf).callback {
                    let _ = callback(core, ::core::ptr::null_mut(), ::core::ptr::null(), 0, -1, &[], (*cf).data);
                }
            }
            FileDriverEvent::Done {
                error,
                ..
            } => {
                file_record_error(cf, error.unwrap_or(0));
                file_state_mut(cf).transport_done_pending = true;
            }
        }
    });

    file_retry_pending_pushes(core);

    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        if matches!(file_state(cf).io, Some(ClientFileIo::ImmediateRead { .. }))
            && file_immediate_read_turn(&mut driver.io_context(), cf)
        {
            file_read_finished(core, &mut driver.io_context(), key);
            continue;
        }
        if matches!(file_state(cf).io, Some(ClientFileIo::ImmediateWrite { .. })) {
            if file_immediate_write_turn(&mut driver.io_context(), cf) {
                file_write_finished(core, &mut driver.io_context(), key);
                continue;
            }
            if file_state(cf).shutdown_requested {
                driver
                    .io_context()
                    .request_core_turn();
            }
        }
        if !file_state(cf).transport_done_pending {
            continue;
        }
        let source = match file_state(cf)
            .io
            .as_ref()
        {
            Some(ClientFileIo::PollableRead {
                source,
                ..
            })
            | Some(ClientFileIo::PollableWrite {
                source,
                ..
            }) => Some(*source),
            _ => None,
        };
        if source.is_some_and(|source| {
            driver
                .io_context()
                .resources()
                .has_task(source)
        }) {
            continue;
        }
        file_state_mut(cf).transport_done_pending = false;
        let write_mode = matches!(file_state(cf).io, Some(ClientFileIo::PollableWrite { .. }));
        if write_mode {
            file_write_finished(core, &mut driver.io_context(), key);
        } else {
            let mut done = msg_read_done {
                stream: (*cf).stream,
                error: file_state(cf).error,
            };
            proc_send(
                (*cf).peer,
                msgtype::MSG_READ_DONE,
                -1,
                (&raw mut done).cast(),
                ::core::mem::size_of::<msg_read_done>(),
            );
            file_close_resource(&mut driver.io_context(), cf);
            file_request_completion(core, key, file_state(cf).error, FileTerminalCallback::Silent);
        }

        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        if file_state(cf).shutdown_requested
            && matches!(file_state(cf).completion, FileCompletionState::Open)
            && !matches!(file_state(cf).io, Some(ClientFileIo::ImmediateWrite { .. }))
        {
            file_close_resource(&mut driver.io_context(), cf);
            file_request_completion(core, key, EINTR, FileTerminalCallback::Done);
        }
    }
}

unsafe fn file_find_source(core: CoreHandle, source: ResourceEpoch) -> Option<ClientFileKey> {
    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        let matches = match file_state(cf)
            .io
            .as_ref()
        {
            Some(ClientFileIo::PollableRead {
                source: candidate,
                ..
            })
            | Some(ClientFileIo::PollableWrite {
                source: candidate,
                ..
            }) => *candidate == source,
            _ => false,
        };
        if matches {
            return Some(key);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    mod ownership {
        use std::cell::Cell;

        use crate::app::core::CoreState;
        use crate::mux::model::{ClientKey, FileScope};
        use crate::runtime::slots::GenerationalKey;

        use super::super::*;

        struct CallbackFixture {
            calls: Cell<usize>,
            error: Cell<i32>,
            current: Cell<Option<ClientFileKey>>,
            next: Cell<Option<ClientFileKey>>,
            cancel_reached_owner: Cell<bool>,
            same_reentry_accepted: Cell<bool>,
        }

        impl CallbackFixture {
            fn new() -> Self {
                Self {
                    calls: Cell::new(0),
                    error: Cell::new(0),
                    current: Cell::new(None),
                    next: Cell::new(None),
                    cancel_reached_owner: Cell::new(false),
                    same_reentry_accepted: Cell::new(false),
                }
            }
        }

        unsafe fn record_completion(
            core: CoreHandle,
            _client: *mut client,
            _path: *const core::ffi::c_char,
            error: core::ffi::c_int,
            closed: core::ffi::c_int,
            _buffer: &[u8],
            data: *mut core::ffi::c_void,
        ) -> usize {
            assert_eq!(closed, 1);
            let fixture = &*(data.cast::<CallbackFixture>());
            fixture
                .calls
                .set(
                    fixture
                        .calls
                        .get()
                        + 1,
                );
            fixture
                .error
                .set(error);
            let current = fixture
                .current
                .get()
                .unwrap();
            file_cancel(core, current);
            fixture
                .cancel_reached_owner
                .set(core.with_registry(|registry| {
                    registry
                        .client_file(current)
                        .is_some_and(|file| {
                            file.state
                                .closed
                        })
                }));
            fixture
                .same_reentry_accepted
                .set(file_fire_done(core, current, EIO));
            if let Some(next) = fixture
                .next
                .get()
            {
                file_fire_done(core, next, EIO);
            }
            0
        }

        unsafe fn create_file(
            core: CoreHandle,
            stream: core::ffi::c_int,
            fixture: &CallbackFixture,
        ) -> ClientFileKey {
            file_create_with_peer(
                core,
                core::ptr::null_mut(),
                stream,
                Some(record_completion),
                (fixture as *const CallbackFixture)
                    .cast_mut()
                    .cast(),
            )
        }

        #[test]
        fn repeated_terminal_request_preserves_first_error_and_releases_once() {
            let mut owner = Box::new(CoreState::new());
            let core = owner.handle();
            let fixture = CallbackFixture::new();
            let key = unsafe { create_file(core, 3, &fixture) };
            fixture
                .current
                .set(Some(key));

            unsafe {
                assert!(file_fire_done(core, key, ENOMEM));
                assert!(!file_fire_done(core, key, 0));
            }
            let mut remaining = owner.file_done_turn_cutoff(64);
            assert_eq!(remaining, 1);
            let queued = owner
                .pop_file_done(&mut remaining)
                .unwrap();
            assert!(unsafe { file_deliver_completion(core, queued) });

            assert_eq!(
                fixture
                    .calls
                    .get(),
                1
            );
            assert_eq!(
                fixture
                    .error
                    .get(),
                ENOMEM
            );
            assert!(
                fixture
                    .cancel_reached_owner
                    .get()
            );
            assert!(
                !fixture
                    .same_reentry_accepted
                    .get()
            );
            assert!(unsafe {
                core.with_registry(|registry| {
                    registry
                        .client_file(key)
                        .is_none()
                })
            });
            assert!(!unsafe { file_deliver_completion(core, key) });
        }

        #[test]
        fn callback_reentry_inherits_core_and_waits_for_the_next_cutoff() {
            let mut owner = Box::new(CoreState::new());
            let core = owner.handle();
            let first_fixture = CallbackFixture::new();
            let second_fixture = CallbackFixture::new();
            let first = unsafe { create_file(core, 3, &first_fixture) };
            let second = unsafe { create_file(core, 4, &second_fixture) };
            first_fixture
                .current
                .set(Some(first));
            first_fixture
                .next
                .set(Some(second));
            second_fixture
                .current
                .set(Some(second));
            unsafe { file_fire_done(core, first, 0) };

            let mut cutoff = owner.file_done_turn_cutoff(1);
            let queued = owner
                .pop_file_done(&mut cutoff)
                .unwrap();
            assert!(unsafe { file_deliver_completion(core, queued) });
            assert_eq!(owner.pop_file_done(&mut cutoff), None);
            assert_eq!(
                first_fixture
                    .calls
                    .get(),
                1
            );
            assert_eq!(
                second_fixture
                    .calls
                    .get(),
                0
            );

            let mut next_cutoff = owner.file_done_turn_cutoff(64);
            let queued = owner
                .pop_file_done(&mut next_cutoff)
                .unwrap();
            assert!(unsafe { file_deliver_completion(core, queued) });
            assert_eq!(
                second_fixture
                    .calls
                    .get(),
                1
            );
            assert_eq!(
                second_fixture
                    .error
                    .get(),
                EIO
            );
        }

        #[test]
        fn scoped_indexes_allow_equal_streams_without_cross_core_ownership() {
            let first_owner = Box::new(CoreState::new());
            let second_owner = Box::new(CoreState::new());
            let first_core = first_owner.handle();
            let second_core = second_owner.handle();
            let first_fixture = CallbackFixture::new();
            let second_fixture = CallbackFixture::new();
            let first = unsafe { create_file(first_core, 3, &first_fixture) };
            let second = unsafe { create_file(second_core, 3, &second_fixture) };

            assert_eq!(unsafe { file_key(first_core, FileScope::Role, 3) }, Some(first));
            assert_eq!(unsafe { file_key(second_core, FileScope::Role, 3) }, Some(second));
            assert_ne!(unsafe { file_pointer(first_core, first).unwrap() }, unsafe {
                file_pointer(second_core, second).unwrap()
            });

            let client_scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
            let client_file = Box::new(client_file::new(
                first_core,
                client_scope,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                3,
                None,
                core::ptr::null_mut(),
            ));
            let client_key = unsafe {
                first_core.with_registry(|registry| {
                    registry
                        .try_insert_client_file(client_scope, 3, client_file)
                        .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                })
            };
            assert_eq!(unsafe { file_key(first_core, client_scope, 3) }, Some(client_key));
            assert_eq!(unsafe { file_key(first_core, FileScope::Role, 3) }, Some(first));
        }

        #[test]
        fn client_scoped_pending_push_is_retried_by_global_dispatch() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
            let file = Box::new(client_file::new(
                core,
                scope,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                1,
                None,
                core::ptr::null_mut(),
            ));
            let key = unsafe {
                core.with_registry(|registry| {
                    registry
                        .try_insert_client_file(scope, 1, file)
                        .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                })
            };
            unsafe {
                let cf = file_pointer(core, key).unwrap();
                file_append_or_fatal(cf, b"blocked");
                file_push(core, key);
                assert!(file_state(cf).push_pending);
                assert_eq!(
                    file_state(cf)
                        .buffer
                        .len(),
                    7
                );

                // Make the retry observable without manufacturing a production peer:
                // a dispatched retry clears the marker when no bytes remain.
                file_state_mut(cf)
                    .buffer
                    .drain(7);
                file_retry_pending_pushes(core);
                assert!(!file_state(cf).push_pending);
            }
        }

        /// A pollable write hands its chunks to a task over a bounded channel, so what
        /// stays in the file's own backlog is exactly what the channel could not take
        /// yet -- and it is the file's to report. Nothing reported it before.
        ///
        /// `unwritten` is deliberately larger than the backlog here, because that is
        /// what it looks like in practice: it also spans the chunks the channel and
        /// the task are holding, each of which already answers for itself. Adding it
        /// on top would report those chunks a second time.
        #[test]
        fn a_pollable_write_backlog_is_reported_once_and_unwritten_adds_nothing() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build the file census runtime");
            let local = tokio::task::LocalSet::new();
            runtime.block_on(local.run_until(async {
                let mut state = crate::app::driver::IoState::default();
                let core = state
                    .context()
                    .core_handle();
                let scope = FileScope::Role;
                let file = Box::new(client_file::new(
                    core,
                    scope,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    9,
                    None,
                    core::ptr::null_mut(),
                ));
                let key = unsafe {
                    core.with_registry(|registry| {
                        registry
                            .try_insert_client_file(scope, 9, file)
                            .unwrap_or_else(|_| panic!("role-scoped insertion failed"))
                    })
                };
                let cf = unsafe { file_pointer(core, key) }.expect("the inserted file disappeared");

                let start = crate::runtime::census::collect(&mut state.context()).payload_bytes;

                let (endpoint, _peer) =
                    std::os::unix::net::UnixStream::pair().expect("failed to create a socket pair");
                endpoint
                    .set_nonblocking(true)
                    .expect("failed to make the file census endpoint nonblocking");
                let mut io = state.context();
                let resource = io
                    .resources_mut()
                    .try_register(UnregisteredResource::fd(OwnedFd::from(endpoint)), ModelLink::File(9))
                    .expect("failed to register the file census endpoint");
                let source = io
                    .resources()
                    .source(resource)
                    .expect("the registered endpoint lost its epoch");
                let (output, _output_receiver) = file_output_channel();
                let (cancel, _cancel_receiver) = watch::channel(false);
                let mut backlog = VecDeque::new();
                backlog.push_back(vec![b'w'; 48]);
                backlog.push_back(vec![b'w'; 16]);
                unsafe {
                    file_state_mut(cf).io = Some(ClientFileIo::PollableWrite {
                        resource,
                        source,
                        output: Some(output),
                        cancel,
                        backlog,
                        close_requested: false,
                        // Two more chunks are already with the channel and the task.
                        unwritten: 64 + 100,
                    });
                }

                let reported = crate::runtime::census::collect(&mut state.context());
                assert_eq!(
                    reported.payload_bytes - start,
                    64,
                    "only the chunks the file still holds are its own to report"
                );
            }));
        }

        #[test]
        fn canceled_or_live_operations_keep_the_upstream_dead_client_predicate() {
            assert!(file_callback_allowed(false, None));
            assert!(file_callback_allowed(false, Some(0)));
            assert!(!file_callback_allowed(false, Some(CLIENT_DEAD as u64)));
            assert!(file_callback_allowed(true, Some(CLIENT_DEAD as u64)));
        }

        #[test]
        fn shutdown_delivers_pending_completion_once_and_empties_owner_registry() {
            let mut owner = Box::new(CoreState::new());
            let core = owner.handle();
            let fixture = CallbackFixture::new();
            let key = unsafe { create_file(core, 3, &fixture) };
            fixture
                .current
                .set(Some(key));

            unsafe { file_shutdown_owner_without_io(core, key) };
            let mut remaining = owner.file_done_turn_cutoff(64);
            assert_eq!(owner.pop_file_done(&mut remaining), Some(key));
            assert!(unsafe { file_deliver_completion(core, key) });

            assert_eq!(
                fixture
                    .calls
                    .get(),
                1
            );
            assert_eq!(
                fixture
                    .error
                    .get(),
                EINTR
            );
            assert_eq!(
                unsafe {
                    core.with_registry(|registry| {
                        registry
                            .client_file_keys_all()
                            .count()
                    })
                },
                0
            );
            assert!(!unsafe { file_deliver_completion(core, key) });
        }
    }

    mod print {
        use std::cell::Cell;
        use std::mem::MaybeUninit;

        use crate::app::core::CoreState;
        use crate::mux::model::{ClientFileKey, ClientKey, FileScope};
        use crate::runtime::slots::GenerationalKey;

        use super::super::*;

        fn printable_client(core: CoreHandle, model_key: ClientKey) -> Box<MaybeUninit<client>> {
            let mut storage = Box::new(MaybeUninit::<client>::zeroed());
            unsafe {
                let c = storage.as_mut_ptr();
                (*c).flags = 0;
                (*c).core_handle = Some(core);
                (*c).model_key = Some(model_key);
                (*c).peer = core::ptr::null_mut();
                (*c).references = 1;
            }
            storage
        }

        unsafe fn insert_stream(core: CoreHandle, scope: FileScope, stream: core::ffi::c_int) -> ClientFileKey {
            let file = Box::new(client_file::new(
                core,
                scope,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                stream,
                None,
                core::ptr::null_mut(),
            ));
            core.with_registry(|registry| {
                registry
                    .try_insert_client_file(scope, stream, file)
                    .unwrap_or_else(|_| panic!("stream {stream} insertion failed"))
            })
        }

        unsafe fn queued_bytes(core: CoreHandle, key: ClientFileKey) -> Vec<u8> {
            file_state(file_pointer(core, key).expect("queued client file disappeared"))
                .buffer
                .as_bytes()
                .to_vec()
        }

        /// `file_can_print` is checked before the builder runs, so a client that cannot
        /// take output never allocates a message.
        #[test]
        fn formatted_print_does_not_run_the_builder_when_the_client_cannot_print() {
            let ran = Cell::new(false);
            unsafe {
                file_print_fmt(core::ptr::null_mut(), |_| ran.set(true));
                file_error_fmt(core::ptr::null_mut(), |_| ran.set(true));
            }
            assert!(!ran.get());
        }

        #[test]
        fn attached_dead_or_control_clients_skip_formatting() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let model_key = ClientKey::from_parts(1, 1).unwrap();
            let mut storage = printable_client(core, model_key);
            let c = storage.as_mut_ptr();
            let ran = Cell::new(false);

            unsafe {
                for flag in [CLIENT_ATTACHED, CLIENT_DEAD, CLIENT_CONTROL] {
                    ran.set(false);
                    (*c).flags = flag as uint64_t;
                    file_print_fmt(c, |_| ran.set(true));
                    file_error_fmt(c, |_| ran.set(true));
                    assert!(!ran.get(), "flag {flag:#x} must skip formatting before any message is built");
                }
            }
        }

        /// Formatted stdout lands on stream 1, formatted stderr on stream 2, and a
        /// newline is the exact byte `\n`. A null peer leaves the bytes queued, which
        /// is what lets the test observe them.
        #[test]
        fn formatted_print_and_error_use_stdout_and_stderr_streams() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let model_key = ClientKey::from_parts(1, 1).unwrap();
            let scope = FileScope::Client(model_key);
            let stdout = unsafe { insert_stream(core, scope, 1) };
            let stderr = unsafe { insert_stream(core, scope, 2) };
            let mut storage = printable_client(core, model_key);
            let c = storage.as_mut_ptr();
            let text = b"hello\xff\0";

            unsafe {
                file_print_fmt(c, |message| {
                    message.c_str(
                        text.as_ptr()
                            .cast(),
                    );
                    message.bytes(b"\n");
                });
                file_error_fmt(c, |message| {
                    message.c_str(
                        text.as_ptr()
                            .cast(),
                    );
                    message.bytes(b"\n");
                });
            }

            assert_eq!(unsafe { queued_bytes(core, stdout) }, b"hello\xff\n");
            assert_eq!(unsafe { queued_bytes(core, stderr) }, b"hello\xff\n");
        }

        /// Formatted messages end at the first NUL, the way `xvasprintf` produced a C
        /// string. `file_print_buffer` keeps the raw length, including embedded NULs.
        #[test]
        fn formatted_messages_truncate_at_nul_while_print_buffer_keeps_it() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let model_key = ClientKey::from_parts(1, 1).unwrap();
            let scope = FileScope::Client(model_key);
            let formatted = unsafe { insert_stream(core, scope, 1) };
            let mut storage = printable_client(core, model_key);
            let c = storage.as_mut_ptr();

            unsafe {
                file_print_fmt(c, |message| {
                    message.bytes(b"head");
                    message.narrow_char(0);
                    message.bytes(b"tail\n");
                });
            }
            assert_eq!(unsafe { queued_bytes(core, formatted) }, b"head");

            let raw = b"head\0tail";
            unsafe {
                file_state_mut(file_pointer(core, formatted).unwrap())
                    .buffer
                    .drain(4);
                file_print_buffer(
                    c,
                    raw.as_ptr()
                        .cast::<core::ffi::c_void>()
                        .cast_mut(),
                    raw.len(),
                );
            }
            assert_eq!(unsafe { queued_bytes(core, formatted) }, raw);
        }

        /// Shutdown is checked after formatting, matching the C path: the builder still
        /// runs, but nothing is enqueued.
        #[test]
        fn shutdown_formats_then_drops_the_message() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let model_key = ClientKey::from_parts(1, 1).unwrap();
            let scope = FileScope::Client(model_key);
            let stdout = unsafe { insert_stream(core, scope, 1) };
            let mut storage = printable_client(core, model_key);
            let c = storage.as_mut_ptr();
            let ran = Cell::new(false);

            unsafe {
                core.begin_shutdown();
                file_print_fmt(c, |message| {
                    ran.set(true);
                    message.bytes(b"hello\n");
                });
            }

            assert!(ran.get());
            assert!(unsafe { queued_bytes(core, stdout) }.is_empty());
        }
    }
}
