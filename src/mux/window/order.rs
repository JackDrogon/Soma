use super::*;

/// Returns the first pane in index order.
#[inline]
pub unsafe fn window_pane_first(window: *mut Window) -> *mut Pane {
    let window = &*window;
    window.list_pane(
        window
            .panes
            .first()
            .copied(),
    )
}

/// Returns the last pane in index order.
#[inline]
pub unsafe fn window_pane_last(window: *mut Window) -> *mut Pane {
    let window = &*window;
    window.list_pane(
        window
            .panes
            .last()
            .copied(),
    )
}

/// Returns the next pane in index order before a callback changes membership.
#[inline]
pub unsafe fn window_pane_next(window: *mut Window, pane: *mut Pane) -> *mut Pane {
    let window = &*window;
    window.list_neighbor(&window.panes, &*pane, true)
}

/// Returns the preceding pane in index order.
#[inline]
pub unsafe fn window_pane_previous(window: *mut Window, pane: *mut Pane) -> *mut Pane {
    let window = &*window;
    window.list_neighbor(&window.panes, &*pane, false)
}

/// Returns the first pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zfirst(window: *mut Window) -> *mut Pane {
    let window = &*window;
    window.list_pane(
        window
            .z_order
            .first()
            .copied(),
    )
}

/// Returns the last pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zlast(window: *mut Window) -> *mut Pane {
    let window = &*window;
    window.list_pane(
        window
            .z_order
            .last()
            .copied(),
    )
}

/// Returns the next pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_znext(window: *mut Window, pane: *mut Pane) -> *mut Pane {
    let window = &*window;
    window.list_neighbor(&window.z_order, &*pane, true)
}

/// Returns the preceding pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zprevious(window: *mut Window, pane: *mut Pane) -> *mut Pane {
    let window = &*window;
    window.list_neighbor(&window.z_order, &*pane, false)
}

/// Repositions an existing pane in the front-to-back order after removing it.
pub unsafe fn window_pane_z_move(window: *mut Window, pane: *mut Pane, index: usize) {
    let pane = &*pane;
    let window = &mut *window;
    let key = pane.model_key();
    let order = &mut window.z_order;
    let old_index = order
        .iter()
        .position(|candidate| *candidate == key)
        .expect("pane not in z order");
    order.remove(old_index);
    order.insert(index.min(order.len()), key);
}

/// Moves a floating pane behind the other floating panes, ahead of tiled panes.
pub unsafe fn window_pane_z_back(window: *mut Window, pane: *mut Pane) {
    let mut index = 0;
    let mut current = window_pane_zfirst(window);
    while !current.is_null() {
        if current != pane {
            if window_pane_is_floating(current) == 0 {
                break;
            }
            index += 1;
        }
        current = window_pane_znext(window, current);
    }
    window_pane_z_move(window, pane, index);
}

/// Returns the most recently active pane in the selection history.
#[inline]
pub unsafe fn window_pane_last_first(window: *mut Window) -> *mut Pane {
    let window = &*window;
    window.list_pane(
        window
            .last_panes
            .first()
            .copied(),
    )
}

/// Returns the next pane in the selection history.
#[inline]
pub unsafe fn window_pane_last_next(window: *mut Window, pane: *mut Pane) -> *mut Pane {
    let window = &*window;
    window.list_neighbor(&window.last_panes, &*pane, true)
}

pub unsafe fn windows_clear(model: ModelHandle) {
    model.with_registry(|registry| registry.clear_window_index());
}

pub unsafe fn all_window_panes_clear(model: ModelHandle) {
    model.with_registry(|registry| registry.clear_pane_index());
}

pub unsafe fn windows_remove(window: *mut Window) -> *mut Window {
    let window_ref = &*window;
    let model = window_ref.model();
    let key = window_ref
        .key
        .expect("registered window must have a model key");
    model.with_registry(|registry| registry.detach_window_index(key));
    window
}

pub unsafe fn windows_first() -> *mut Window {
    current_core().with_registry(|registry| {
        let Some(key) = registry.first_window_key() else {
            return ptr::null_mut();
        };
        registry
            .window(key)
            .map_or(ptr::null_mut(), |window| ptr::from_ref(window).cast_mut())
    })
}

pub unsafe fn windows_next(window: *mut Window) -> *mut Window {
    let window_ref = &*window;
    let model = window_ref.model();
    model.with_registry(|registry| {
        let Some(key) = registry.next_window_key(window_ref.id) else {
            return ptr::null_mut();
        };
        registry
            .window(key)
            .map_or(ptr::null_mut(), |next| ptr::from_ref(next).cast_mut())
    })
}

pub unsafe fn windows_insert(window: *mut Window) -> *mut Window {
    let window_ref = &*window;
    let model = window_ref.model();
    let key = window_ref
        .key
        .expect("registered window must have a model key");
    model.with_registry(|registry| {
        let Some(existing_key) = registry.index_window(key) else {
            return ptr::null_mut();
        };
        registry
            .window(existing_key)
            .map_or(ptr::null_mut(), |existing| ptr::from_ref(existing).cast_mut())
    })
}

pub unsafe fn window_pane_tree_remove(pane: *mut Pane) -> *mut Pane {
    let pane_ref = &*pane;
    let model = pane_ref.model();
    let key = pane_ref
        .key
        .expect("registered pane must have a model key");
    model.with_registry(|registry| registry.detach_pane_index(key));
    pane
}

pub unsafe fn window_pane_tree_insert(pane: *mut Pane) -> *mut Pane {
    let pane_ref = &*pane;
    let model = pane_ref.model();
    let key = pane_ref
        .key
        .expect("registered pane must have a model key");
    model.with_registry(|registry| {
        let Some(existing_key) = registry.index_pane(key) else {
            return ptr::null_mut();
        };
        registry
            .pane(existing_key)
            .map_or(ptr::null_mut(), |existing| ptr::from_ref(existing).cast_mut())
    })
}

pub unsafe fn window_pane_tree_first() -> *mut Pane {
    current_core().with_registry(|registry| {
        let Some(key) = registry.first_pane_key() else {
            return ptr::null_mut();
        };
        registry
            .pane(key)
            .map_or(ptr::null_mut(), |pane| ptr::from_ref(pane).cast_mut())
    })
}

pub unsafe fn window_pane_tree_next(pane: *mut Pane) -> *mut Pane {
    let pane_ref = &*pane;
    let model = pane_ref.model();
    model.with_registry(|registry| {
        let Some(key) = registry.next_pane_key(pane_ref.id) else {
            return ptr::null_mut();
        };
        registry
            .pane(key)
            .map_or(ptr::null_mut(), |next| ptr::from_ref(next).cast_mut())
    })
}

pub unsafe fn window_cmp(first: *mut Window, second: *mut Window) -> i32 {
    // Window ids are a wrapping u32 sequence in the C model.
    (*first)
        .id
        .get()
        .wrapping_sub(
            (*second)
                .id
                .get(),
        ) as i32
}

pub unsafe fn window_pane_cmp(first: *mut Pane, second: *mut Pane) -> i32 {
    // Pane ids are a wrapping u32 sequence in the C model.
    (*first)
        .id
        .get()
        .wrapping_sub(
            (*second)
                .id
                .get(),
        ) as i32
}

pub unsafe fn window_pane_at_index(window_pointer: *mut Window, index: u32) -> *mut Pane {
    let model = (*window_pointer).model();
    let owner = (*window_pointer).option_owner();
    let mut current_index = option_number(model.state(), owner, b"pane-base-index") as u32;
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if current_index == index {
            return pane_pointer;
        }
        current_index += 1;
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    ptr::null_mut()
}

pub unsafe fn window_pane_next_by_number(
    window_pointer: *mut Window,
    mut pane_pointer: *mut Pane,
    mut count: u32,
) -> *mut Pane {
    while count > 0 {
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
        if pane_pointer.is_null() {
            pane_pointer = window_pane_first(window_pointer);
        }
        count -= 1;
    }
    pane_pointer
}

pub unsafe fn window_pane_previous_by_number(
    window_pointer: *mut Window,
    mut pane_pointer: *mut Pane,
    mut count: u32,
) -> *mut Pane {
    while count > 0 {
        pane_pointer = window_pane_previous(window_pointer, pane_pointer);
        if pane_pointer.is_null() {
            pane_pointer = window_pane_last(window_pointer);
        }
        count -= 1;
    }
    pane_pointer
}

pub unsafe fn window_pane_index(pane_pointer: *mut Pane, index: *mut u32) -> i32 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let model = pane.model();
    let owner = OptionOwner::Window(
        pane.window_key()
            .expect("registered pane has no parent window"),
    );
    *index = option_number(model.state(), owner, b"pane-base-index") as u32;
    let mut candidate = window_pane_first(window_pointer);
    while !candidate.is_null() {
        if pane_pointer == candidate {
            return 0;
        }
        *index += 1;
        candidate = window_pane_next(window_pointer, candidate);
    }
    -1
}

pub unsafe fn window_pane_zindex(pane_pointer: *mut Pane, index: *mut u32) -> i32 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    *index = 0;
    let mut candidate = window_pane_zfirst(window_pointer);
    while !candidate.is_null() {
        if candidate == pane_pointer {
            if window_pane_is_floating(pane_pointer) == 0 {
                *index += 1;
            }
            return 0;
        }
        if window_pane_is_floating(candidate) != 0 {
            *index += 1;
        }
        candidate = window_pane_znext(window_pointer, candidate);
    }
    -1
}

pub unsafe fn window_pane_last_index(pane_pointer: *mut Pane, index: *mut u32) -> i32 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    *index = 0;
    let mut candidate = window_pane_last_first(window_pointer);
    while !candidate.is_null() {
        if candidate == pane_pointer {
            return 0;
        }
        *index += 1;
        candidate = window_pane_last_next(window_pointer, candidate);
    }
    -1
}

pub unsafe fn window_count_panes(window_pointer: *mut Window, with_floating: i32) -> u32 {
    let mut count = 0;
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if with_floating != 0 || window_pane_is_floating(pane_pointer) == 0 {
            count += 1;
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    count
}

pub unsafe fn window_pane_stack_push(stack: *mut Vec<PaneKey>, pane_pointer: *mut Pane) {
    if pane_pointer.is_null() {
        return;
    }
    window_pane_stack_remove(stack, pane_pointer);
    (*stack).insert(0, (*pane_pointer).model_key());
    (*pane_pointer)
        .flags
        .insert(PaneFlags::VISITED);
}

pub unsafe fn window_pane_stack_remove(stack: *mut Vec<PaneKey>, pane_pointer: *mut Pane) {
    if pane_pointer.is_null()
        || !(*pane_pointer)
            .flags
            .contains(PaneFlags::VISITED)
    {
        return;
    }

    let pane_key = (*pane_pointer).model_key();
    if (*stack).contains(&pane_key) {
        (*stack).retain(|candidate| *candidate != pane_key);
    } else {
        // A cross-window swap can change the pane's parent before clearing its old history link.
        let mut owner = windows_first();
        while !owner.is_null() {
            if (*owner)
                .last_panes
                .contains(&pane_key)
            {
                (*owner)
                    .last_panes
                    .retain(|candidate| *candidate != pane_key);
                break;
            }
            owner = windows_next(owner);
        }
    }
    (*pane_pointer)
        .flags
        .remove(PaneFlags::VISITED);
}

#[cfg(test)]
mod tests {
    #[test]
    fn public_indexes_keep_id_order_and_detach_before_storage() {
        crate::mux::window::tests::public_indexes_keep_id_order_and_detach_before_storage();
    }
}
