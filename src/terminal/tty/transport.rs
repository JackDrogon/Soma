use super::lifecycle::{tty_finish_close, tty_start_tty_core};
use super::*;

impl TtyNative {
    fn new() -> Self {
        Self {
            resource: None,
            source: None,
            lifecycle: TtyNativeLifecycle::Unregistered,
            output: None,
            output_backlog: VecDeque::new(),
            output_backlog_bytes: 0,
            cancel: None,
            progress: None,
            requested_start: false,
            requested_stop: None,
            deadline_orders: None,
            key_expired: false,
            restore_plan: None,
            notify_closed: false,
            pending_lock: None,
        }
    }

    fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        let backlog_bytes: usize = self
            .output_backlog
            .iter()
            .map(Vec::len)
            .sum();
        if backlog_bytes != self.output_backlog_bytes {
            census.fault("TTY backlog bytes disagree with the backlog itself");
        }
        census.add_payload(
            backlog_bytes,
            self.output_backlog
                .iter()
                .map(Vec::capacity)
                .sum(),
        );
        if let Some(progress) = &self.progress {
            census.add_unbacked_payload(progress.outstanding());
        }
        if let Some(pending) = &self.pending_lock {
            census.add_payload(pending.len(), pending.capacity());
        }
    }
}

impl crate::app::driver::IoContext<'_> {
    /// Report what every client's TTY holds itself.
    pub(crate) fn census_ttys(&mut self, census: &mut crate::runtime::census::ResourceCensus) {
        // SAFETY: client allocations outlive the role turn taking the census.
        let clients = unsafe {
            self.model_handle()
                .with_registry(|registry| registry.client_pointers())
        };
        for client in clients {
            let tty = unsafe { &(*client).tty };
            census.add_payload(
                tty.input
                    .len(),
                tty.input
                    .capacity(),
            );
            tty.native
                .census(census);
        }
        census.cover(crate::runtime::census::OwnerFamily::Tty);
    }
}

impl Tty {
    pub(crate) fn new() -> Self {
        let mut value = MaybeUninit::<Self>::zeroed();
        unsafe {
            let pointer = value.as_mut_ptr();
            ptr::addr_of_mut!((*pointer).input).write(OpaqueBox::new(Vec::new()));
            ptr::addr_of_mut!((*pointer).tio).write(OpaqueBox::new(None));
            ptr::addr_of_mut!((*pointer).native).write(OpaqueBox::new(TtyNative::new()));
            ptr::addr_of_mut!((*pointer).key_trie).write(OpaqueBox::new(KeyTrie::default()));
            ptr::addr_of_mut!((*pointer).r).write(VisibleRanges::default());
            ptr::addr_of_mut!((*pointer).model).write(None);
            ptr::addr_of_mut!((*pointer).client_key).write(None);
            (*pointer).width = 80;
            (*pointer).height = 24;
            (*pointer).cursor_style = CursorStyle::Default;
            (*pointer).cursor_colour = Colour::Unset;
            (*pointer).bg = None;
            (*pointer).fg = None;
            (*pointer).mouse_last_pane = -1;
            value.assume_init()
        }
    }

    pub(crate) fn term(&self) -> &TermCaps {
        self.term
            .as_deref()
            .expect("opened tty has no terminal description")
    }

    pub(crate) fn term_mut(&mut self) -> &mut TermCaps {
        self.term
            .as_deref_mut()
            .expect("opened tty has no terminal description")
    }

    pub(crate) fn set_client_identity(&mut self, model: CoreHandle, client_key: ClientKey) {
        self.model = Some(model);
        self.client_key = Some(client_key);
    }

    pub(crate) fn client_handle(&self) -> Option<TtyClientHandle> {
        Some(TtyClientHandle {
            model: self.model?,
            key: self.client_key?,
        })
    }

    pub(crate) fn client_access(&self) -> TtyClientHandle {
        self.client_handle()
            .expect("TTY missing client identity")
    }

    pub(crate) fn core(&self) -> CoreHandle {
        self.model
            .expect("TTY missing core handle")
    }

    pub(crate) fn client_key(&self) -> ClientKey {
        self.client_key
            .expect("TTY missing client identity")
    }

    pub(super) fn global_option_number(&self, name: &[u8]) -> i64 {
        let core = self.core();
        // SAFETY: a tty identity is installed from the role-owned registry and
        // cleared only when that client allocation is destroyed.
        let state = unsafe { core.state() };
        state
            .options(OptionOwner::Global)
            .number(name)
    }

    pub(crate) fn client_name(&self) -> Vec<u8> {
        self.client_access()
            .read(|client| {
                client
                    .name()
                    .to_vec()
            })
    }

    pub(crate) fn client_flags(&self) -> ClientFlags {
        self.client_access()
            .read(|client| client.flags)
    }

    pub(crate) fn overlay_checks_content(&self) -> bool {
        self.client_access()
            .read(Client::overlay_checks_content)
    }

    pub(super) fn last_column(&self) -> Option<u32> {
        self.width
            .checked_sub(1)
    }

    pub(super) fn last_row(&self) -> Option<u32> {
        self.height
            .checked_sub(1)
    }

    pub(super) fn full_width(&self, context: &TtyCommandContext) -> bool {
        context.offset_x == 0 && context.width >= self.width
    }

    pub fn initialize_from_fd(&mut self, fd: BorrowedFd<'_>) -> i32 {
        if !nix::unistd::isatty(fd).unwrap_or(false) {
            return -1;
        }
        self.cursor_style = CursorStyle::Default;
        self.cursor_colour = Colour::Unset;
        self.bg = None;
        self.fg = None;
        self.mouse_last_pane = -1;
        let Ok(termios) = nix_tcgetattr(fd) else {
            return -1;
        };
        *self.tio = Some(termios);
        0
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TtyClientHandle {
    model: CoreHandle,
    key: ClientKey,
}

impl TtyClientHandle {
    pub(crate) fn with_core<R>(self, use_core: impl FnOnce(&crate::app::core::CoreState) -> R) -> R {
        // SAFETY: tty identities are installed from the role-owned registry and
        // cleared only when their containing client allocation is destroyed.
        unsafe {
            use_core(
                self.model
                    .state(),
            )
        }
    }

    pub(crate) fn read<R>(self, use_client: impl FnOnce(&Client) -> R) -> R {
        self.with_core(|core| {
            core.with_registry(|registry| {
                use_client(
                    registry
                        .client(self.key)
                        .expect("TTY client is not registered"),
                )
            })
        })
    }

    pub(crate) fn update<R>(self, use_client: impl FnOnce(&mut Client) -> R) -> R {
        self.with_core(|core| {
            core.with_registry_mut(|registry| {
                use_client(
                    registry
                        .client_mut(self.key)
                        .expect("TTY client is not registered"),
                )
            })
        })
    }
}

pub unsafe fn tty_resize(tty: *mut Tty) {
    let client = (&*tty).client_access();
    let (client_fd, client_name) = client.read(|client| {
        (
            client.fd,
            client
                .name()
                .to_vec(),
        )
    });
    let (width, height, xpixel, ypixel) = match terminal_size(client_fd) {
        Some(size) => {
            let (width, xpixel) = match u32::from(size.ws_col) {
                0 => (80, 0),
                width => (width, u32::from(size.ws_xpixel) / width),
            };
            let (height, ypixel) = match u32::from(size.ws_row) {
                0 => (24, 0),
                height => (height, u32::from(size.ws_ypixel) / height),
            };
            if (xpixel == 0 || ypixel == 0)
                && (*tty)
                    .flags
                    .contains(TtyFlags::OPENED)
                && !(*tty)
                    .flags
                    .contains(TtyFlags::WINSIZE_QUERY)
                && (*tty)
                    .term()
                    .flags
                    .contains(TermFlags::VT100_LIKE)
            {
                tty_puts(tty, c"\x1B[18t\x1B[14t".as_ptr());
                (*tty).flags |= TtyFlags::WINSIZE_QUERY;
            }
            (width, height, xpixel, ypixel)
        }
        None => (80, 24, 0, 0),
    };
    crate::log_debug!("tty_resize: {} now {width}x{height} ({xpixel}x{ypixel})", LogBytes(&client_name));
    tty_set_size(&mut *tty, width, height, xpixel, ypixel);
    tty_invalidate(tty);
}

unsafe fn terminal_size(fd: i32) -> Option<winsize> {
    let mut size = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    (ioctl(fd, TIOCGWINSZ as ::core::ffi::c_ulong, &raw mut size) != -1).then_some(size)
}

pub unsafe fn tty_set_size(tty: *mut Tty, width: u32, height: u32, xpixel: u32, ypixel: u32) {
    (*tty).width = width;
    (*tty).height = height;
    (*tty).xpixel = xpixel;
    (*tty).ypixel = ypixel;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TtyDriveOutcome {
    None,
    Suspended,
    Closed {
        notify_peer: bool,
    },
}

pub(crate) unsafe fn tty_drive(tty: *mut Tty, driver: &mut crate::app::driver::RoleDriver) -> TtyDriveOutcome {
    let start_requested = {
        let native = &*(*tty).native;
        native.requested_start
            && matches!(native.lifecycle, TtyNativeLifecycle::Idle | TtyNativeLifecycle::Suspended)
    };
    if start_requested {
        let terminal = &*tty;
        let Some(resource) = terminal
            .native
            .resource
        else {
            return TtyDriveOutcome::None;
        };
        let client_fd = (&*tty)
            .client_access()
            .read(|client| client.fd);
        let fd = BorrowedFd::borrow_raw(client_fd);
        if set_nonblocking(fd, true).is_err() {
            let terminal = &mut *tty;
            terminal
                .native
                .requested_stop = Some(QuiesceIntent::Close);
            return TtyDriveOutcome::None;
        }
        let (source, lease, progress, events, data) = {
            let mut io = driver.io_context();
            let terminal = &*tty;
            let lifecycle = terminal
                .native
                .lifecycle;
            let source = if lifecycle == TtyNativeLifecycle::Suspended {
                tty_remove_deadline_owner(tty);
                match io
                    .resources_mut()
                    .resume(resource)
                {
                    Ok(source) => source,
                    Err(_) => return TtyDriveOutcome::None,
                }
            } else {
                match io
                    .resources()
                    .source(resource)
                {
                    Ok(source) => source,
                    Err(_) => return TtyDriveOutcome::None,
                }
            };
            let lease = match io
                .resources()
                .try_lease_pollable(resource)
            {
                Ok(lease) => lease,
                Err(_) => return TtyDriveOutcome::None,
            };
            let progress = match io
                .resources()
                .transport_progress(resource)
            {
                Ok(progress) => progress,
                Err(_) => return TtyDriveOutcome::None,
            };
            (source, lease, progress, io.tty_events(), io.data_entry())
        };
        let (output, output_receiver) = tty_output_channel();
        let (cancel, cancel_receiver) = watch::channel(false);
        let transport = TtyTransport::new(
            source,
            lease,
            output_receiver,
            events,
            cancel_receiver,
            Rc::clone(&progress),
            ResourceFlowProducer::new(source, data),
        );
        if driver
            .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::TtyActive), transport.run())
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        let native = &mut *(*tty).native;
        native.source = Some(source);
        native.output = Some(output);
        native.cancel = Some(cancel);
        native.progress = Some(progress);
        native.lifecycle = TtyNativeLifecycle::Active;
        native.requested_start = false;
        tty_start_tty_core(tty);
        let core = (&*tty).core();
        let client = (&*tty).client_key();
        server_client_update_from_tty(core.state(), client, TtyClientUpdate::ThemeColours);
    }
    tty_submit_output(tty);

    let native = &*(*tty).native;
    let Some(intent) = native.requested_stop else {
        return TtyDriveOutcome::None;
    };
    let Some(resource) = native.resource else {
        return TtyDriveOutcome::None;
    };
    let lifecycle = native.lifecycle;
    if lifecycle == TtyNativeLifecycle::Active {
        let terminal = &mut *tty;
        let native = &mut *terminal.native;
        if let Some(cancel) = native
            .cancel
            .take()
        {
            cancel.send_replace(true);
        }
        native
            .output
            .take();
        let mut io = driver.io_context();
        match io
            .resources()
            .lifecycle(resource)
        {
            Ok(crate::runtime::io::ResourceLifecycle::Active) => {
                if io
                    .resources_mut()
                    .begin_quiesce(resource, intent)
                    .is_err()
                {
                    return TtyDriveOutcome::None;
                }
            }
            Ok(crate::runtime::io::ResourceLifecycle::Quiescing(current)) if current == intent => {}
            Ok(_) | Err(_) => return TtyDriveOutcome::None,
        }
        let terminal = &mut *tty;
        terminal
            .native
            .lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: false,
        };
    } else if lifecycle == TtyNativeLifecycle::Idle {
        if driver
            .io_context()
            .resources_mut()
            .begin_quiesce(resource, intent)
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        let terminal = &mut *tty;
        terminal
            .native
            .lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
    } else if lifecycle == TtyNativeLifecycle::Suspended && intent == QuiesceIntent::Close {
        if driver
            .io_context()
            .resources_mut()
            .begin_quiesce(resource, intent)
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        let terminal = &mut *tty;
        terminal
            .native
            .lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
    }

    let TtyNativeLifecycle::Quiescing {
        intent,
        restore_started,
    } = (&*(*tty).native).lifecycle
    else {
        return TtyDriveOutcome::None;
    };
    let terminal = &*tty;
    let source = terminal
        .native
        .source
        .expect("quiescing TTY has no epoch");
    if driver
        .io_context()
        .resources()
        .has_task(source)
    {
        return TtyDriveOutcome::None;
    }
    if !restore_started {
        let terminal = &mut *tty;
        let Some(plan) = terminal
            .native
            .restore_plan
            .take()
        else {
            return TtyDriveOutcome::None;
        };
        let (lease, data) = {
            let io = driver.io_context();
            let Ok(lease) = io
                .resources()
                .try_lease_tty_restore(resource)
            else {
                return TtyDriveOutcome::None;
            };
            (lease, io.data_entry())
        };
        let restore = TtyRestore::new(source, lease, plan, ResourceFlowProducer::new(source, data));
        if driver
            .try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::TtyRestore), restore.run())
            .is_err()
        {
            return TtyDriveOutcome::None;
        }
        let terminal = &mut *tty;
        terminal
            .native
            .lifecycle = TtyNativeLifecycle::Quiescing {
            intent,
            restore_started: true,
        };
        return TtyDriveOutcome::None;
    }

    let Ok(outcome) = driver
        .io_context()
        .resources_mut()
        .finish_quiesce(resource)
    else {
        return TtyDriveOutcome::None;
    };
    let terminal = &mut *tty;
    terminal
        .native
        .requested_stop = None;
    match outcome {
        crate::runtime::io::QuiesceOutcome::Suspended => {
            let terminal = &mut *tty;
            terminal
                .native
                .lifecycle = TtyNativeLifecycle::Suspended;
            TtyDriveOutcome::Suspended
        }
        crate::runtime::io::QuiesceOutcome::Closed => {
            let client = (&*tty).client_access();
            let terminal = &mut *tty;
            terminal
                .native
                .lifecycle = TtyNativeLifecycle::Closed;
            client.update(|client| client.fd = -1);
            let terminal = &mut *tty;
            let notify_peer = terminal
                .native
                .notify_closed;
            terminal
                .native
                .notify_closed = false;
            tty_finish_close(tty);
            TtyDriveOutcome::Closed {
                notify_peer,
            }
        }
        crate::runtime::io::QuiesceOutcome::HandedOff(_) => TtyDriveOutcome::None,
    }
}
