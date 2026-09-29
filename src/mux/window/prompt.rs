use super::*;

#[derive(Copy, Clone)]
#[repr(C)]
pub struct PanePrompt {
    pub wp_id: u32,
    model: ModelHandle,
    client: Option<ClientKey>,
    pub r#type: PromptKind,
}

unsafe fn window_pane_prompt_free_callback(
    prompt_data_pointer: *mut PanePrompt,
    on_free: Option<Box<dyn FnOnce()>>,
) {
    let core = (*prompt_data_pointer)
        .model
        .state();
    let pane_pointer = window_pane_find_by_id(core, PaneId::new((*prompt_data_pointer).wp_id));
    if !pane_pointer.is_null() {
        let owns_prompt_data = match (*pane_pointer)
            .prompt_data
            .as_deref()
        {
            Some(prompt_data) => ptr::eq(prompt_data, prompt_data_pointer),
            None => false,
        };
        if owns_prompt_data {
            let prompt_data = (*pane_pointer)
                .prompt_data
                .take()
                .expect("pane prompt data disappeared");
            let _ = Box::into_raw(prompt_data);
        }
    }
    if let Some(on_free) = on_free {
        on_free();
    }
    drop(Box::from_raw(prompt_data_pointer));
}

pub unsafe fn window_pane_set_prompt(
    pane_pointer: *mut Pane,
    client_pointer: *mut Client,
    target: *const FindState,
    message: *const c_char,
    input: *const c_char,
    mut input_callback: StatusPromptInputCallback,
    on_free: Option<Box<dyn FnOnce()>>,
    flags: i32,
    prompt_kind: PromptKind,
) {
    let session_pointer = if client_pointer.is_null() {
        ptr::null_mut()
    } else {
        (*client_pointer).session()
    };
    let mut create_data = PromptCreateOptions {
        core: (*pane_pointer).model(),
        fs: ptr::null(),
        prompt: ptr::null(),
        input: ptr::null(),
        r#type: PromptKind::PROMPT_TYPE_COMMAND,
        flags: 0,
        style: Cell::ZEROED,
        command_style: Cell::ZEROED,
        style_str: ptr::null(),
        command_style_str: ptr::null(),
        cstyle: CursorStyle::Default,
        command_cstyle: CursorStyle::Default,
        ccolour: Colour::Basic(AnsiColour::Black),
        command_ccolour: Colour::Basic(AnsiColour::Black),
        cmode: ScreenMode::empty(),
        command_cmode: ScreenMode::empty(),
        message_format: ptr::null(),
        keys: 0,
        word_separators: ptr::null(),
        callbacks: None,
    };
    window_pane_clear_prompt(pane_pointer);
    let model = (*pane_pointer).model();
    let client = client_pointer
        .as_ref()
        .and_then(|client| client.model_key);
    let mut data = Box::new(PanePrompt {
        wp_id: (*pane_pointer)
            .id
            .get(),
        model,
        client,
        r#type: prompt_kind,
    });
    let prompt_data_pointer = data.as_mut() as *mut PanePrompt;
    prompt_set_options(&raw mut create_data, session_pointer);
    create_data.fs = target;
    create_data.prompt = message;
    create_data.input = input;
    create_data.r#type = prompt_kind;
    create_data.flags = flags;
    create_data.callbacks = Some(PromptCallbacks {
        input: Some(Box::new(move |input, key| {
            let prompt_data = &*prompt_data_pointer;
            let client = match prompt_data.client {
                Some(client_key) => prompt_data
                    .model
                    .with_registry(|registry| {
                        registry
                            .client(client_key)
                            .map(|client| ptr::from_ref(client).cast_mut())
                    })
                    .unwrap_or(ptr::null_mut()),
                None => ptr::null_mut(),
            };
            input_callback(client, input, key)
        })),
        on_free: Some(Box::new(move || window_pane_prompt_free_callback(prompt_data_pointer, on_free))),
    });
    (*pane_pointer).prompt = Some(Box::from_raw(prompt_create(&mut create_data)));
    (*pane_pointer).prompt_data = Some(data);
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW);
    prompt_incremental_start((*pane_pointer).prompt_ptr());
    window_fire_pane_prompt(PanePromptNotification::Opened, pane_pointer, prompt_kind);
}

pub unsafe fn window_pane_clear_prompt(pane_pointer: *mut Pane) {
    let Some(prompt) = (*pane_pointer)
        .prompt
        .take()
    else {
        return;
    };
    let prompt_kind = match (*pane_pointer)
        .prompt_data
        .as_ref()
    {
        Some(data) => data.r#type,
        None => PromptKind::PROMPT_TYPE_INVALID,
    };
    if let Some(data) = (*pane_pointer)
        .prompt_data
        .take()
    {
        let _ = Box::into_raw(data);
    }
    drop(prompt);
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW);
    if !(*pane_pointer)
        .flags
        .contains(PaneFlags::DESTROYED)
    {
        window_fire_pane_prompt(PanePromptNotification::Closed, pane_pointer, prompt_kind);
    }
}

pub unsafe fn window_pane_has_prompt(pane_pointer: *mut Pane) -> i32 {
    (*pane_pointer)
        .prompt
        .is_some() as i32
}

pub unsafe fn window_pane_update_prompt(pane_pointer: *mut Pane, message: *const c_char, input: *const c_char) {
    if (*pane_pointer)
        .prompt
        .is_some()
    {
        prompt_update((*pane_pointer).prompt_ptr(), message, input);
        (*pane_pointer)
            .flags
            .insert(PaneFlags::REDRAW);
    }
}

pub unsafe fn window_pane_prompt_key(
    mut pane_pointer: *mut Pane,
    client_pointer: *mut Client,
    key: Key,
    mouse: *mut MouseEvent,
) -> PromptKeyResult {
    let prompt_pointer = (*pane_pointer).prompt_ptr();
    let prompt_data_pointer = match (*pane_pointer)
        .prompt_data
        .as_deref_mut()
    {
        Some(prompt_data) => prompt_data,
        None => ptr::null_mut(),
    };
    let pane_id = (*pane_pointer)
        .id
        .get();
    let mut x = 0;
    let mut y = 0;
    let mut redraw = 0;
    if prompt_pointer.is_null() {
        return PromptKeyResult::PROMPT_KEY_NOT_HANDLED;
    }
    if !prompt_data_pointer.is_null() {
        (*prompt_data_pointer).client = client_pointer
            .as_ref()
            .and_then(|client| client.model_key);
    }
    let result = if key.is_mouse() {
        if mouse.is_null()
            || (*mouse).button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32
            || (*mouse).button & MOUSE_MASK_DRAG as u32 != 0
            || (*mouse).button & MOUSE_MASK_BUTTONS as u32 == 3
            || cmd_mouse_at(pane_pointer, mouse, &raw mut x, &raw mut y, 0) != 0
        {
            PromptKeyResult::PROMPT_KEY_NOT_HANDLED
        } else {
            let prompt_y = if !client_pointer.is_null() && status_at_line(client_pointer) == 0 {
                0
            } else {
                (*pane_pointer).sy - 1
            };
            if y == prompt_y {
                prompt_mouse(prompt_pointer, x, 0, (*pane_pointer).sx, &raw mut redraw)
            } else {
                PromptKeyResult::PROMPT_KEY_NOT_HANDLED
            }
        }
    } else {
        prompt_key(prompt_pointer, key, &raw mut redraw)
    };
    let core = (*pane_pointer).model();
    pane_pointer = window_pane_find_by_id(core.state(), PaneId::new(pane_id));
    if pane_pointer.is_null() {
        return result;
    }
    let owns_prompt_data = match (*pane_pointer)
        .prompt_data
        .as_deref_mut()
    {
        Some(prompt_data) => ptr::eq(prompt_data, prompt_data_pointer),
        None => false,
    };
    if !prompt_data_pointer.is_null() && owns_prompt_data {
        (*prompt_data_pointer).client = None;
    }
    if ptr::addr_eq((*pane_pointer).prompt_ptr(), prompt_pointer)
        && (result.0 == PromptKeyResult::PROMPT_KEY_CLOSE.0 || prompt_closed(prompt_pointer) != 0)
    {
        window_pane_clear_prompt(pane_pointer);
    }
    if redraw != 0 || !ptr::addr_eq((*pane_pointer).prompt_ptr(), prompt_pointer) {
        (*pane_pointer)
            .flags
            .insert(PaneFlags::REDRAW);
    }
    result
}
