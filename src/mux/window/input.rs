use super::*;

/// Pointer passed to the remaining C-shaped parser interfaces, owned by the pane.
pub(crate) unsafe fn window_pane_parser(pane_pointer: *mut Pane) -> *mut InputParser {
    match (*pane_pointer)
        .ictx
        .as_deref_mut()
    {
        Some(parser) => parser,
        None => ptr::null_mut(),
    }
}

fn log_window_pane_input(operation: &str, bytes: &[u8]) {
    if !crate::app::log::log_enabled() {
        return;
    }
    let visible_length = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    crate::log_debug!("{}: {}", operation, LogBytes(&bytes[..visible_length]));
}

unsafe fn window_pane_copy_paste(pane_pointer: *mut Pane, bytes: &[u8]) {
    let window = (&*pane_pointer).window();
    let mut candidate_pointer = window_pane_first(window);
    while !candidate_pointer.is_null() {
        let candidate = &*candidate_pointer;
        let core = candidate.model();
        let owner = OptionOwner::Pane(candidate.model_key());
        if candidate_pointer != pane_pointer
            && candidate
                .current_mode_id()
                .is_none()
            && window_pane_fd(candidate_pointer).is_some()
            && !candidate
                .flags
                .contains(PaneFlags::INPUTOFF)
            && window_pane_is_visible(candidate_pointer) != 0
            && option_number(core.state(), owner, b"synchronize-panes") != 0
        {
            log_window_pane_input("window_pane_copy_paste", bytes);
            window_pane_write(candidate_pointer, bytes);
        }
        candidate_pointer = window_pane_next(window, candidate_pointer);
    }
}

unsafe fn window_pane_copy_key(pane_pointer: *mut Pane, key: Key) {
    let window = (&*pane_pointer).window();
    let mut candidate_pointer = window_pane_first(window);
    while !candidate_pointer.is_null() {
        let candidate = &*candidate_pointer;
        let core = candidate.model();
        let owner = OptionOwner::Pane(candidate.model_key());
        if candidate_pointer != pane_pointer
            && candidate
                .current_mode_id()
                .is_none()
            && window_pane_fd(candidate_pointer).is_some()
            && !candidate
                .flags
                .contains(PaneFlags::INPUTOFF)
            && window_pane_is_visible(candidate_pointer) != 0
            && option_number(core.state(), owner, b"synchronize-panes") != 0
        {
            let _ = input_key_pane(candidate_pointer, key, None);
        }
        candidate_pointer = window_pane_next(window, candidate_pointer);
    }
}

pub unsafe fn window_pane_paste(pane_pointer: *mut Pane, key: Key, buffer: *const c_char, length: usize) {
    if (*pane_pointer)
        .current_mode_id()
        .is_some()
    {
        return;
    }
    if window_pane_fd(pane_pointer).is_none()
        || (*pane_pointer)
            .flags
            .contains(PaneFlags::INPUTOFF)
    {
        return;
    }
    let pane = &*pane_pointer;
    let screen = &*pane.screen();
    if key.is_paste()
        && !screen
            .mode
            .contains(ScreenMode::BRACKET_PASTE)
    {
        return;
    }
    let bytes = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(buffer.cast::<u8>(), length)
    };
    log_window_pane_input("window_pane_paste", bytes);
    window_pane_write(pane_pointer, bytes);
    let pane = &*pane_pointer;
    let synchronize = option_number(
        pane.model()
            .state(),
        OptionOwner::Pane(pane.model_key()),
        b"synchronize-panes",
    ) != 0;
    if synchronize {
        window_pane_copy_paste(pane_pointer, bytes);
    }
}

pub unsafe fn window_pane_key(
    pane_pointer: *mut Pane,
    client_pointer: *mut Client,
    session_pointer: *mut Session,
    winlink_pointer: *mut WinLink,
    mut key: Key,
    mouse: *mut MouseEvent,
) -> i32 {
    if key.is_mouse() && mouse.is_null() {
        return -1;
    }
    if let Some(mode_id) = (*pane_pointer).current_mode_id() {
        if key.is_type(KeyType::MouseMove) {
            return 0;
        }
        if !client_pointer.is_null() {
            key = key.without_flags();
            let core = (*pane_pointer)
                .model()
                .state();
            let client = client_pointer
                .as_ref()
                .and_then(|client| client.model_key);
            let session = session_pointer
                .as_ref()
                .and_then(|session| session.key);
            let winlink = winlink_pointer
                .as_ref()
                .and_then(|winlink| winlink.key);
            core.with_mode(mode_id, |mode| {
                mode.key(ModeKeyArgs {
                    client,
                    session,
                    winlink,
                    key,
                    mouse: mouse.as_mut(),
                })
            });
        }
        return 0;
    }
    if window_pane_fd(pane_pointer).is_none()
        || (*pane_pointer)
            .flags
            .contains(PaneFlags::INPUTOFF)
    {
        return 0;
    }
    if input_key_pane(pane_pointer, key, mouse.as_ref()).is_err() {
        return -1;
    }
    if key.is_mouse() {
        return 0;
    }
    let pane = &*pane_pointer;
    let synchronize = option_number(
        pane.model()
            .state(),
        OptionOwner::Pane(pane.model_key()),
        b"synchronize-panes",
    ) != 0;
    if synchronize {
        window_pane_copy_key(pane_pointer, key);
    }
    0
}

unsafe fn window_pane_input_callback(
    core_handle: crate::app::core::CoreHandle,
    client: *mut Client,
    event: ClientFileEvent<'_>,
    input_data: *mut PaneInputRequest,
) -> usize {
    let (buffer, completed) = match event {
        ClientFileEvent::Data {
            bytes,
            ..
        } => (bytes, false),
        ClientFileEvent::Done {
            result,
            ..
        } => match result {
            Ok(bytes) => (bytes, true),
            Err(_) => (&[][..], true),
        },
        ClientFileEvent::WriteProgress => return 0,
    };
    let input_length = buffer.len();
    let pane = window_pane_find_by_id(core_handle.state(), PaneId::new((*input_data).wp));
    let file_key = (*input_data).file;
    if file_key.is_some()
        && (pane.is_null()
            || (*client)
                .flags
                .intersects(crate::app::server_client::ClientFlags::DEAD))
    {
        if pane.is_null() {
            (*client).retval = 1;
            (*client)
                .flags
                .insert(crate::app::server_client::ClientFlags::EXIT);
        }
        file_cancel(core_handle, file_key.expect("pane input file key disappeared"));
    } else if file_key.is_none() || completed {
        if core_handle
            .state()
            .queue_item((*input_data).item)
            .is_current()
        {
            core_handle
                .state()
                .continue_item((*input_data).item);
        }
        server_client_unref(client);
        drop(Box::from_raw(input_data));
    } else {
        input_parse_buffer(
            pane,
            buffer
                .as_ptr()
                .cast_mut(),
            input_length,
        );
    }
    input_length
}

pub unsafe fn window_pane_start_input(pane: *mut Pane, queue_item: QueueItemId, cause: *mut *mut c_char) -> i32 {
    let core = (*pane)
        .model()
        .state();
    let client = core
        .queue_item(queue_item)
        .client();
    if !(*pane)
        .flags
        .contains(PaneFlags::EMPTY)
    {
        *cause = xstrdup(
            b"pane is not empty\0"
                .as_ptr()
                .cast(),
        );
        return -1;
    }
    if (*client)
        .flags
        .intersects(
            crate::app::server_client::ClientFlags::DEAD | crate::app::server_client::ClientFlags::EXITED,
        )
    {
        return 1;
    }
    if !(*client)
        .session()
        .is_null()
    {
        return 1;
    }
    let input_data = Box::into_raw(Box::new(PaneInputRequest {
        item: queue_item,
        wp: (*pane)
            .id
            .get(),
        file: None,
    }));
    let core_handle = (*client)
        .core_handle
        .expect("pane input client missing core handle");
    (*input_data).file = file_read(
        core_handle,
        client,
        b"-",
        Some(Box::new(move |core, client, event| window_pane_input_callback(core, client, event, input_data))),
    );
    crate::app::server_client::server_client_add_ref(&*client);
    0
}
