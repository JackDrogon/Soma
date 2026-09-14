//! Native libevent implementation behind the backend-neutral application PODs.
//!
//! Native objects are allocated and released by libevent and live only in this
//! sidecar registry. Application objects contain copyable identities, never
//! native layouts or Rust values with destructors.

use std::cell::RefCell;

#[cfg(test)]
use std::cell::Cell;

use core::ffi::{VaList, c_char, c_int, c_short, c_uchar, c_uint, c_void};

use crate::libc_bindings::{__errno_location, ENOMEM, size_t, ssize_t, timeval};
use crate::runtime::{EventCallback, EventToken, bufferevent, evbuffer, event};

use super::slots::TokenSlots;

type BufferDataCallback =
    Option<unsafe extern "C" fn(*mut bufferevent, *mut c_void)>;
type BufferEventCallback =
    Option<unsafe extern "C" fn(*mut bufferevent, c_short, *mut c_void)>;
type NativeBufferDataCallback =
    Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;
type NativeBufferEventCallback =
    Option<unsafe extern "C" fn(*mut c_void, c_short, *mut c_void)>;
type EventLogCallback = Option<unsafe extern "C" fn(c_int, *const c_char)>;

unsafe extern "C" {
    #[link_name = "event_init"]
    fn native_event_init() -> *mut c_void;
    #[link_name = "event_reinit"]
    fn native_event_reinit(base: *mut c_void) -> c_int;
    #[link_name = "event_base_free"]
    fn native_event_base_free(base: *mut c_void);
    #[link_name = "event_set"]
    fn native_event_set(
        event: *mut c_void,
        fd: c_int,
        events: c_short,
        callback: EventCallback,
        argument: *mut c_void,
    );
    #[link_name = "event_new"]
    fn native_event_new(
        base: *mut c_void,
        fd: c_int,
        events: c_short,
        callback: EventCallback,
        argument: *mut c_void,
    ) -> *mut c_void;
    #[link_name = "event_free"]
    fn native_event_free(event: *mut c_void);
    #[link_name = "event_add"]
    fn native_event_add(event: *mut c_void, timeout: *const timeval) -> c_int;
    #[link_name = "event_del"]
    fn native_event_del(event: *mut c_void) -> c_int;
    #[link_name = "event_active"]
    fn native_event_active(event: *mut c_void, result: c_int, calls: c_short);
    #[link_name = "event_once"]
    fn native_event_once(
        fd: c_int,
        events: c_short,
        callback: EventCallback,
        argument: *mut c_void,
        timeout: *const timeval,
    ) -> c_int;
    #[link_name = "event_initialized"]
    fn native_event_initialized(event: *const c_void) -> c_int;
    #[link_name = "event_pending"]
    fn native_event_pending(
        event: *const c_void,
        events: c_short,
        timeout: *mut timeval,
    ) -> c_int;
    #[link_name = "event_loop"]
    fn native_event_loop(flags: c_int) -> c_int;
    #[link_name = "event_get_version"]
    fn native_event_get_version() -> *const c_char;
    #[link_name = "event_get_method"]
    fn native_event_get_method() -> *const c_char;
    #[link_name = "event_set_log_callback"]
    fn native_event_set_log_callback(callback: EventLogCallback);

    #[link_name = "evbuffer_new"]
    fn native_evbuffer_new() -> *mut c_void;
    #[link_name = "evbuffer_free"]
    fn native_evbuffer_free(buffer: *mut c_void);
    #[link_name = "evbuffer_add"]
    fn native_evbuffer_add(buffer: *mut c_void, data: *const c_void, length: size_t) -> c_int;
    #[link_name = "evbuffer_add_vprintf"]
    fn native_evbuffer_add_vprintf(
        buffer: *mut c_void,
        format: *const c_char,
        arguments: VaList,
    ) -> c_int;
    #[link_name = "evbuffer_get_length"]
    fn native_evbuffer_get_length(buffer: *const c_void) -> size_t;
    #[link_name = "evbuffer_pullup"]
    fn native_evbuffer_pullup(buffer: *mut c_void, size: ssize_t) -> *mut c_uchar;
    #[link_name = "evbuffer_readln"]
    fn native_evbuffer_readln(
        buffer: *mut c_void,
        read_length: *mut size_t,
        eol_style: c_uint,
    ) -> *mut c_char;
    #[link_name = "evbuffer_readline"]
    fn native_evbuffer_readline(buffer: *mut c_void) -> *mut c_char;
    #[link_name = "evbuffer_drain"]
    fn native_evbuffer_drain(buffer: *mut c_void, length: size_t) -> c_int;
    #[link_name = "evbuffer_read"]
    fn native_evbuffer_read(buffer: *mut c_void, fd: c_int, amount: c_int) -> c_int;
    #[link_name = "evbuffer_write"]
    fn native_evbuffer_write(buffer: *mut c_void, fd: c_int) -> c_int;

    #[link_name = "bufferevent_new"]
    fn native_bufferevent_new(
        fd: c_int,
        read_callback: NativeBufferDataCallback,
        write_callback: NativeBufferDataCallback,
        event_callback: NativeBufferEventCallback,
        argument: *mut c_void,
    ) -> *mut c_void;
    #[link_name = "bufferevent_free"]
    fn native_bufferevent_free(buffer_event: *mut c_void);
    #[link_name = "bufferevent_get_input"]
    fn native_bufferevent_get_input(buffer_event: *mut c_void) -> *mut c_void;
    #[link_name = "bufferevent_get_output"]
    fn native_bufferevent_get_output(buffer_event: *mut c_void) -> *mut c_void;
    #[link_name = "bufferevent_write"]
    fn native_bufferevent_write(
        buffer_event: *mut c_void,
        data: *const c_void,
        length: size_t,
    ) -> c_int;
    #[link_name = "bufferevent_write_buffer"]
    fn native_bufferevent_write_buffer(buffer_event: *mut c_void, buffer: *mut c_void) -> c_int;
    #[link_name = "bufferevent_enable"]
    fn native_bufferevent_enable(buffer_event: *mut c_void, events: c_short) -> c_int;
    #[link_name = "bufferevent_disable"]
    fn native_bufferevent_disable(buffer_event: *mut c_void, events: c_short) -> c_int;
    #[link_name = "bufferevent_setwatermark"]
    fn native_bufferevent_setwatermark(
        buffer_event: *mut c_void,
        events: c_short,
        low_mark: size_t,
        high_mark: size_t,
    );
}

struct NativeEventBase(*mut c_void);

impl Drop for NativeEventBase {
    fn drop(&mut self) {
        #[cfg(test)]
        record_shutdown_drop(ShutdownDrop::Base);
        unsafe { native_event_base_free(self.0) };
    }
}

struct NativeEvent(*mut c_void);

impl Drop for NativeEvent {
    fn drop(&mut self) {
        #[cfg(test)]
        record_shutdown_drop(ShutdownDrop::Sidecar);
        unsafe { native_event_free(self.0) };
    }
}

struct NativeBuffer {
    pointer: *mut c_void,
    owned: bool,
}

impl Drop for NativeBuffer {
    fn drop(&mut self) {
        #[cfg(test)]
        record_shutdown_drop(ShutdownDrop::Sidecar);
        if self.owned {
            unsafe { native_evbuffer_free(self.pointer) };
        }
    }
}

struct NativeBufferEvent(*mut c_void);

impl Drop for NativeBufferEvent {
    fn drop(&mut self) {
        #[cfg(test)]
        record_shutdown_drop(ShutdownDrop::Sidecar);
        unsafe { native_bufferevent_free(self.0) };
    }
}

struct EventBridge {
    token: EventToken,
}

struct EventSidecar {
    native: NativeEvent,
    bridge: Box<EventBridge>,
    callback: EventCallback,
    argument: *mut c_void,
    rearm_revision: u64,
}

struct BufferSidecar {
    native: NativeBuffer,
    handle: Box<evbuffer>,
}

struct BufferEventBridge {
    token: EventToken,
}

struct BufferEventSidecar {
    native: NativeBufferEvent,
    bridge: Box<BufferEventBridge>,
    handle: Box<bufferevent>,
    input: EventToken,
    output: EventToken,
    read_callback: BufferDataCallback,
    write_callback: BufferDataCallback,
    event_callback: BufferEventCallback,
    argument: *mut c_void,
}

enum Sidecar {
    Reserved,
    Event(EventSidecar),
    Buffer(BufferSidecar),
    BufferEvent(BufferEventSidecar),
}

#[derive(Default)]
struct Registry {
    slots: TokenSlots<Sidecar>,
    base: Option<NativeEventBase>,
}

impl Registry {
    fn reserve(&mut self) -> Result<EventToken, ()> {
        self.slots
            .reserve_with(Sidecar::Reserved, || {
                if allocation_failpoint(AllocationStage::RegistryReserve) {
                    Err(())
                } else {
                    Ok(())
                }
            })
            .map_err(|()| allocation_failed())
    }

    fn sidecar(&self, token: EventToken) -> Option<&Sidecar> {
        self.slots.get(token)
    }

    fn sidecar_mut(&mut self, token: EventToken) -> Option<&mut Sidecar> {
        self.slots.get_mut(token)
    }

    fn install(&mut self, token: EventToken, sidecar: Sidecar) -> bool {
        self.slots.replace(token, sidecar)
    }

    fn take(&mut self, token: EventToken) -> Option<Sidecar> {
        self.slots.take(token)
    }

    fn take_next_sidecar(&mut self) -> Option<Sidecar> {
        self.slots.take_next()
    }
}

fn allocation_failed() {
    unsafe { *__errno_location() = ENOMEM };
}

fn null_allocation<T>() -> *mut T {
    allocation_failed();
    std::ptr::null_mut()
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum AllocationStage {
    BaseNative,
    RegistryReserve,
    EventBridge,
    EventNative,
    BufferNative,
    BufferHandle,
    BufferEventBridge,
    BufferEventNative,
    BufferEventInput,
    BufferEventOutput,
    BufferEventHandle,
}

fn try_box<T>(stage: AllocationStage, value: T) -> Result<Box<T>, ()> {
    if allocation_failpoint(stage) {
        allocation_failed();
        return Err(());
    }
    Box::try_new(value).map_err(|_| allocation_failed())
}

#[cfg(not(test))]
fn allocation_failpoint(_: AllocationStage) -> bool {
    false
}

#[cfg(test)]
thread_local! {
    static ALLOCATION_FAILPOINT_HITS: Cell<[usize; 11]> = const { Cell::new([0; 11]) };
    static SHUTDOWN_TRACE: Cell<([u8; 16], usize, bool)> = const { Cell::new(([0; 16], 0, false)) };
}

#[cfg(test)]
#[derive(Clone, Copy, Eq, PartialEq)]
enum ShutdownDrop {
    Sidecar = 1,
    Base = 2,
}

#[cfg(test)]
fn record_shutdown_drop(kind: ShutdownDrop) {
    SHUTDOWN_TRACE.with(|trace| {
        let (mut entries, length, recording) = trace.get();
        if !recording || length == entries.len() {
            return;
        }
        entries[length] = kind as u8;
        trace.set((entries, length + 1, recording));
    });
}

#[cfg(test)]
fn start_shutdown_trace() {
    SHUTDOWN_TRACE.with(|trace| trace.set(([0; 16], 0, true)));
}

#[cfg(test)]
fn shutdown_trace() -> ([u8; 16], usize) {
    SHUTDOWN_TRACE.with(|trace| {
        let (entries, length, _) = trace.get();
        (entries, length)
    })
}

#[cfg(test)]
fn allocation_failpoint(stage: AllocationStage) -> bool {
    let Some(configured) = std::env::var_os("SOMA_LEGACY_FAILPOINT") else {
        return false;
    };
    let configured = configured.to_string_lossy();
    let (name, occurrence) = configured
        .split_once(':')
        .map_or((configured.as_ref(), 1), |(name, occurrence)| {
            (name, occurrence.parse().unwrap_or(1))
        });
    if name != stage.name() {
        return false;
    }

    ALLOCATION_FAILPOINT_HITS.with(|hits| {
        let mut counts = hits.get();
        let index = stage as usize;
        counts[index] += 1;
        hits.set(counts);
        counts[index] == occurrence
    })
}

#[cfg(test)]
impl AllocationStage {
    const fn name(self) -> &'static str {
        match self {
            Self::BaseNative => "base-native",
            Self::RegistryReserve => "registry-reserve",
            Self::EventBridge => "event-bridge",
            Self::EventNative => "event-native",
            Self::BufferNative => "buffer-native",
            Self::BufferHandle => "buffer-handle",
            Self::BufferEventBridge => "bufferevent-bridge",
            Self::BufferEventNative => "bufferevent-native",
            Self::BufferEventInput => "bufferevent-input",
            Self::BufferEventOutput => "bufferevent-output",
            Self::BufferEventHandle => "bufferevent-handle",
        }
    }
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

fn reserve() -> Result<EventToken, ()> {
    REGISTRY.with(|registry| registry.borrow_mut().reserve())
}

fn install(token: EventToken, sidecar: Sidecar) {
    let installed = REGISTRY.with(|registry| registry.borrow_mut().install(token, sidecar));
    assert!(installed, "reserved legacy sidecar slot disappeared");
}

fn take(token: EventToken) -> Option<Sidecar> {
    if !token.is_valid() {
        return None;
    }
    REGISTRY.with(|registry| registry.borrow_mut().take(token))
}

fn native_event_pointer(token: EventToken) -> Option<*mut c_void> {
    REGISTRY.with(|registry| match registry.borrow().sidecar(token) {
        Some(Sidecar::Event(sidecar)) => Some(sidecar.native.0),
        _ => None,
    })
}

fn native_buffer_pointer(token: EventToken) -> Option<*mut c_void> {
    REGISTRY.with(|registry| match registry.borrow().sidecar(token) {
        Some(Sidecar::Buffer(sidecar)) => Some(sidecar.native.pointer),
        _ => None,
    })
}

fn native_bufferevent_pointer(token: EventToken) -> Option<*mut c_void> {
    REGISTRY.with(|registry| match registry.borrow().sidecar(token) {
        Some(Sidecar::BufferEvent(sidecar)) => Some(sidecar.native.0),
        _ => None,
    })
}

unsafe extern "C" fn event_bridge(fd: c_int, events: c_short, argument: *mut c_void) {
    let token = unsafe { (*(argument.cast::<EventBridge>())).token };
    let callback = REGISTRY.with(|registry| match registry.borrow().sidecar(token) {
        Some(Sidecar::Event(sidecar)) => Some((sidecar.callback, sidecar.argument)),
        _ => None,
    });
    if let Some((Some(callback), callback_argument)) = callback {
        unsafe { callback(fd, events, callback_argument) };
    }
}

unsafe extern "C" fn bufferevent_read_bridge(_: *mut c_void, argument: *mut c_void) {
    unsafe { dispatch_bufferevent_data(argument, true) };
}

unsafe extern "C" fn bufferevent_write_bridge(_: *mut c_void, argument: *mut c_void) {
    unsafe { dispatch_bufferevent_data(argument, false) };
}

unsafe fn dispatch_bufferevent_data(argument: *mut c_void, read: bool) {
    let token = unsafe { (*(argument.cast::<BufferEventBridge>())).token };
    let callback = REGISTRY.with(|registry| match registry.borrow().sidecar(token) {
        Some(Sidecar::BufferEvent(sidecar)) => Some((
            if read {
                sidecar.read_callback
            } else {
                sidecar.write_callback
            },
            (&*sidecar.handle) as *const bufferevent as *mut bufferevent,
            sidecar.argument,
        )),
        _ => None,
    });
    if let Some((Some(callback), handle, callback_argument)) = callback {
        unsafe { callback(handle, callback_argument) };
    }
}

unsafe extern "C" fn bufferevent_event_bridge(
    _: *mut c_void,
    events: c_short,
    argument: *mut c_void,
) {
    let token = unsafe { (*(argument.cast::<BufferEventBridge>())).token };
    let callback = REGISTRY.with(|registry| match registry.borrow().sidecar(token) {
        Some(Sidecar::BufferEvent(sidecar)) => Some((
            sidecar.event_callback,
            (&*sidecar.handle) as *const bufferevent as *mut bufferevent,
            sidecar.argument,
        )),
        _ => None,
    });
    if let Some((Some(callback), handle, callback_argument)) = callback {
        unsafe { callback(handle, events, callback_argument) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_init() -> *mut c_void {
    REGISTRY.with(|registry| {
        if let Some(base) = registry.borrow().base.as_ref() {
            return base.0;
        }
        if allocation_failpoint(AllocationStage::BaseNative) {
            return null_allocation();
        }

        let native = unsafe { native_event_init() };
        if native.is_null() {
            return native;
        }
        registry.borrow_mut().base = Some(NativeEventBase(native));
        native
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_reinit(base: *mut c_void) -> c_int {
    unsafe { native_event_reinit(base) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_set(
    event: *mut event,
    fd: c_int,
    events: c_short,
    callback: EventCallback,
    argument: *mut c_void,
) {
    let existing_token = unsafe { (*event).token };
    let existing = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        match registry.sidecar_mut(existing_token) {
            Some(Sidecar::Event(sidecar)) => Some((
                sidecar.native.0,
                (&mut *sidecar.bridge) as *mut EventBridge as *mut c_void,
            )),
            _ => None,
        }
    });
    if let Some((native, bridge)) = existing {
        unsafe { native_event_set(native, fd, events, Some(event_bridge), bridge) };
        REGISTRY.with(|registry| {
            let mut registry = registry.borrow_mut();
            let Some(Sidecar::Event(sidecar)) = registry.sidecar_mut(existing_token) else {
                unreachable!("validated event sidecar disappeared")
            };
            sidecar.callback = callback;
            sidecar.argument = argument;
            sidecar.rearm_revision = sidecar.rearm_revision.wrapping_add(1);
        });
        return;
    }

    let Ok(token) = reserve() else {
        unsafe { (*event).token = EventToken::INVALID };
        std::process::abort();
    };
    let Ok(mut bridge) = try_box(AllocationStage::EventBridge, EventBridge { token }) else {
        drop(take(token));
        unsafe { (*event).token = EventToken::INVALID };
        std::process::abort();
    };
    let bridge_pointer = (&mut *bridge) as *mut EventBridge as *mut c_void;
    let native = if allocation_failpoint(AllocationStage::EventNative) {
        std::ptr::null_mut()
    } else {
        unsafe {
            native_event_new(
                std::ptr::null_mut(),
                fd,
                events,
                Some(event_bridge),
                bridge_pointer,
            )
        }
    };
    if native.is_null() {
        drop(take(token));
        unsafe { (*event).token = EventToken::INVALID };
        std::process::abort();
    }

    install(
        token,
        Sidecar::Event(EventSidecar {
            native: NativeEvent(native),
            bridge,
            callback,
            argument,
            rearm_revision: 1,
        }),
    );
    unsafe { (*event).token = token };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_add(
    event: *mut event,
    timeout: *const timeval,
) -> c_int {
    let token = unsafe { (*event).token };
    let native = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        match registry.sidecar_mut(token) {
            Some(Sidecar::Event(sidecar)) => {
                sidecar.rearm_revision = sidecar.rearm_revision.wrapping_add(1);
                Some(sidecar.native.0)
            }
            _ => None,
        }
    });
    native.map_or(-1, |native| unsafe { native_event_add(native, timeout) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_del(event: *mut event) -> c_int {
    let token = unsafe { (*event).token };
    let native = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        match registry.sidecar_mut(token) {
            Some(Sidecar::Event(sidecar)) => {
                sidecar.rearm_revision = sidecar.rearm_revision.wrapping_add(1);
                Some(sidecar.native.0)
            }
            _ => None,
        }
    });
    native.map_or(-1, |native| unsafe { native_event_del(native) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_release(event: *mut event) {
    let token = unsafe { (*event).token };
    unsafe { (*event).token = EventToken::INVALID };
    drop(take(token));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_active(
    event: *mut event,
    result: c_int,
    calls: c_short,
) {
    let token = unsafe { (*event).token };
    let native = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        match registry.sidecar_mut(token) {
            Some(Sidecar::Event(sidecar)) => {
                sidecar.rearm_revision = sidecar.rearm_revision.wrapping_add(1);
                Some(sidecar.native.0)
            }
            _ => None,
        }
    });
    if let Some(native) = native {
        unsafe { native_event_active(native, result, calls) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_once(
    fd: c_int,
    events: c_short,
    callback: EventCallback,
    argument: *mut c_void,
    timeout: *const timeval,
) -> c_int {
    unsafe { native_event_once(fd, events, callback, argument, timeout) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_initialized(event: *const event) -> c_int {
    let token = unsafe { (*event).token };
    native_event_pointer(token).map_or(0, |native| unsafe {
        native_event_initialized(native)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_pending(
    event: *const event,
    events: c_short,
    timeout: *mut timeval,
) -> c_int {
    let token = unsafe { (*event).token };
    native_event_pointer(token).map_or(0, |native| unsafe {
        native_event_pending(native, events, timeout)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_loop(flags: c_int) -> c_int {
    unsafe { native_event_loop(flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_get_version() -> *const c_char {
    unsafe { native_event_get_version() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_get_method() -> *const c_char {
    unsafe { native_event_get_method() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_event_set_log_callback(callback: EventLogCallback) {
    unsafe { native_event_set_log_callback(callback) };
}

fn allocate_buffer(native: *mut c_void, owned: bool) -> *mut evbuffer {
    if native.is_null() {
        return std::ptr::null_mut();
    }
    let native = NativeBuffer {
        pointer: native,
        owned,
    };
    let Ok(token) = reserve() else {
        drop(native);
        return null_allocation();
    };
    let Ok(mut handle) = try_box(AllocationStage::BufferHandle, evbuffer { token }) else {
        drop(take(token));
        drop(native);
        return null_allocation();
    };
    let pointer = (&mut *handle) as *mut evbuffer;
    install(
        token,
        Sidecar::Buffer(BufferSidecar {
            native,
            handle,
        }),
    );
    pointer
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_new() -> *mut evbuffer {
    let native = if allocation_failpoint(AllocationStage::BufferNative) {
        allocation_failed();
        std::ptr::null_mut()
    } else {
        unsafe { native_evbuffer_new() }
    };
    allocate_buffer(native, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_free(buffer: *mut evbuffer) {
    if buffer.is_null() {
        return;
    }
    let token = unsafe { (*buffer).token };
    drop(take(token));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_add(
    buffer: *mut evbuffer,
    data: *const c_void,
    length: size_t,
) -> c_int {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token)
        .map_or(-1, |native| unsafe { native_evbuffer_add(native, data, length) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_add_printf(
    buffer: *mut evbuffer,
    format: *const c_char,
    mut arguments: ...,
) -> c_int {
    unsafe { soma_legacy_evbuffer_add_vprintf(buffer, format, arguments.clone()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_add_vprintf(
    buffer: *mut evbuffer,
    format: *const c_char,
    arguments: VaList,
) -> c_int {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token).map_or(-1, |native| unsafe {
        native_evbuffer_add_vprintf(native, format, arguments)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_get_length(buffer: *const evbuffer) -> size_t {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token).map_or(0, |native| unsafe {
        native_evbuffer_get_length(native)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_pullup(
    buffer: *mut evbuffer,
    size: ssize_t,
) -> *mut c_uchar {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token).map_or(std::ptr::null_mut(), |native| unsafe {
        native_evbuffer_pullup(native, size)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_readln(
    buffer: *mut evbuffer,
    read_length: *mut size_t,
    eol_style: c_uint,
) -> *mut c_char {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token).map_or(std::ptr::null_mut(), |native| unsafe {
        native_evbuffer_readln(native, read_length, eol_style)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_readline(buffer: *mut evbuffer) -> *mut c_char {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token).map_or(std::ptr::null_mut(), |native| unsafe {
        native_evbuffer_readline(native)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_drain(
    buffer: *mut evbuffer,
    length: size_t,
) -> c_int {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token).map_or(-1, |native| unsafe {
        native_evbuffer_drain(native, length)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_read(
    buffer: *mut evbuffer,
    fd: c_int,
    amount: c_int,
) -> c_int {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token).map_or(-1, |native| unsafe {
        native_evbuffer_read(native, fd, amount)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_evbuffer_write(
    buffer: *mut evbuffer,
    fd: c_int,
) -> c_int {
    let token = unsafe { (*buffer).token };
    native_buffer_pointer(token).map_or(-1, |native| unsafe {
        native_evbuffer_write(native, fd)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_new(
    fd: c_int,
    read_callback: BufferDataCallback,
    write_callback: BufferDataCallback,
    event_callback: BufferEventCallback,
    argument: *mut c_void,
) -> *mut bufferevent {
    let Ok(token) = reserve() else {
        return null_allocation();
    };
    let Ok(mut bridge) = try_box(
        AllocationStage::BufferEventBridge,
        BufferEventBridge { token },
    ) else {
        drop(take(token));
        return null_allocation();
    };
    let native = if allocation_failpoint(AllocationStage::BufferEventNative) {
        std::ptr::null_mut()
    } else {
        unsafe {
            native_bufferevent_new(
                fd,
                read_callback.map(|_| bufferevent_read_bridge as unsafe extern "C" fn(_, _)),
                write_callback.map(|_| bufferevent_write_bridge as unsafe extern "C" fn(_, _)),
                event_callback
                    .map(|_| bufferevent_event_bridge as unsafe extern "C" fn(_, _, _)),
                (&mut *bridge) as *mut BufferEventBridge as *mut c_void,
            )
        }
    };
    if native.is_null() {
        drop(take(token));
        return null_allocation();
    }
    let native = NativeBufferEvent(native);

    let input_native = if allocation_failpoint(AllocationStage::BufferEventInput) {
        std::ptr::null_mut()
    } else {
        unsafe { native_bufferevent_get_input(native.0) }
    };
    let input = allocate_buffer(input_native, false);
    let output_native = if allocation_failpoint(AllocationStage::BufferEventOutput) {
        std::ptr::null_mut()
    } else {
        unsafe { native_bufferevent_get_output(native.0) }
    };
    let output = allocate_buffer(output_native, false);
    if input.is_null() || output.is_null() {
        if !input.is_null() {
            drop(take(unsafe { (*input).token }));
        }
        if !output.is_null() {
            drop(take(unsafe { (*output).token }));
        }
        drop(native);
        drop(take(token));
        return null_allocation();
    }

    let input_token = unsafe { (*input).token };
    let output_token = unsafe { (*output).token };
    let Ok(mut handle) = try_box(AllocationStage::BufferEventHandle, bufferevent { token }) else {
        drop(take(input_token));
        drop(take(output_token));
        drop(native);
        drop(take(token));
        return null_allocation();
    };
    let pointer = (&mut *handle) as *mut bufferevent;
    install(
        token,
        Sidecar::BufferEvent(BufferEventSidecar {
            native,
            bridge,
            handle,
            input: input_token,
            output: output_token,
            read_callback,
            write_callback,
            event_callback,
            argument,
        }),
    );
    pointer
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_free(buffer_event: *mut bufferevent) {
    if buffer_event.is_null() {
        return;
    }
    let token = unsafe { (*buffer_event).token };
    let sidecar = take(token);
    if let Some(Sidecar::BufferEvent(sidecar)) = &sidecar {
        drop(take(sidecar.input));
        drop(take(sidecar.output));
    }
    drop(sidecar);
}

fn bufferevent_child(buffer_event: *mut bufferevent, input: bool) -> *mut evbuffer {
    let token = unsafe { (*buffer_event).token };
    REGISTRY.with(|registry| {
        let registry = registry.borrow();
        let child = match registry.sidecar(token) {
            Some(Sidecar::BufferEvent(sidecar)) if input => sidecar.input,
            Some(Sidecar::BufferEvent(sidecar)) => sidecar.output,
            _ => return std::ptr::null_mut(),
        };
        match registry.sidecar(child) {
            Some(Sidecar::Buffer(sidecar)) => {
                (&*sidecar.handle) as *const evbuffer as *mut evbuffer
            }
            _ => std::ptr::null_mut(),
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_get_input(
    buffer_event: *mut bufferevent,
) -> *mut evbuffer {
    bufferevent_child(buffer_event, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_get_output(
    buffer_event: *mut bufferevent,
) -> *mut evbuffer {
    bufferevent_child(buffer_event, false)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_write(
    buffer_event: *mut bufferevent,
    data: *const c_void,
    length: size_t,
) -> c_int {
    let token = unsafe { (*buffer_event).token };
    native_bufferevent_pointer(token).map_or(-1, |native| unsafe {
        native_bufferevent_write(native, data, length)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_write_buffer(
    buffer_event: *mut bufferevent,
    buffer: *mut evbuffer,
) -> c_int {
    let event_token = unsafe { (*buffer_event).token };
    let buffer_token = unsafe { (*buffer).token };
    let pointers = REGISTRY.with(|registry| {
        let registry = registry.borrow();
        match (
            registry.sidecar(event_token),
            registry.sidecar(buffer_token),
        ) {
            (Some(Sidecar::BufferEvent(event)), Some(Sidecar::Buffer(buffer))) => {
                Some((event.native.0, buffer.native.pointer))
            }
            _ => None,
        }
    });
    pointers.map_or(-1, |(event, buffer)| unsafe {
        native_bufferevent_write_buffer(event, buffer)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_enable(
    buffer_event: *mut bufferevent,
    events: c_short,
) -> c_int {
    let token = unsafe { (*buffer_event).token };
    native_bufferevent_pointer(token).map_or(-1, |native| unsafe {
        native_bufferevent_enable(native, events)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_disable(
    buffer_event: *mut bufferevent,
    events: c_short,
) -> c_int {
    let token = unsafe { (*buffer_event).token };
    native_bufferevent_pointer(token).map_or(-1, |native| unsafe {
        native_bufferevent_disable(native, events)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn soma_legacy_bufferevent_setwatermark(
    buffer_event: *mut bufferevent,
    events: c_short,
    low_mark: size_t,
    high_mark: size_t,
) {
    let token = unsafe { (*buffer_event).token };
    if let Some(native) = native_bufferevent_pointer(token) {
        unsafe { native_bufferevent_setwatermark(native, events, low_mark, high_mark) };
    }
}

pub(crate) fn shutdown() {
    loop {
        let sidecar = REGISTRY.with(|registry| registry.borrow_mut().take_next_sidecar());
        let Some(sidecar) = sidecar else {
            break;
        };
        drop(sidecar);
    }

    let base = REGISTRY.with(|registry| registry.borrow_mut().base.take());
    drop(base);
}

#[cfg(test)]
fn live_counts() -> (usize, usize, usize, usize) {
    REGISTRY.with(|registry| {
        registry.borrow().slots.values().fold(
            (0, 0, 0, 0),
            |(events, buffers, buffer_events, reserved), sidecar| match sidecar {
                Sidecar::Reserved => (events, buffers, buffer_events, reserved + 1),
                Sidecar::Event(_) => (events + 1, buffers, buffer_events, reserved),
                Sidecar::Buffer(_) => (events, buffers + 1, buffer_events, reserved),
                Sidecar::BufferEvent(_) => {
                    (events, buffers, buffer_events + 1, reserved)
                }
            },
        )
    })
}

#[cfg(test)]
fn native_base_pointer() -> Option<*mut c_void> {
    REGISTRY.with(|registry| registry.borrow().base.as_ref().map(|base| base.0))
}

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "legacy_owner_tests.rs"]
mod owner_tests;
