use super::*;

/// Session-owned links ordered by window index.
pub type WinLinkMap = BTreeMap<i32, WinLinkKey>;

pub struct WinLink {
    pub idx: i32,
    pub(crate) model: ModelHandle,
    pub(crate) key: Option<WinLinkKey>,
    pub(crate) session: SessionKey,
    pub(crate) window_key: Option<WindowKey>,
    pub flags: i32,
}

impl WinLink {
    /// Returns the stored window key without checking whether it still resolves.
    #[inline]
    pub(crate) fn window_key(&self) -> Option<WindowKey> {
        self.window_key
    }

    /// Returns the window currently linked by this winlink.
    #[inline]
    pub fn window(&self) -> *mut Window {
        let Some(key) = self.window_key() else {
            return ptr::null_mut();
        };
        // SAFETY: a registered winlink's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            self.model
                .with_registry(|registry| match registry.window(key) {
                    Some(window) => ptr::from_ref(window).cast_mut(),
                    None => ptr::null_mut(),
                })
        }
    }

    /// Assigns the window without changing link ownership or list membership.
    #[inline]
    pub fn assign_window(&mut self, window: &Window) {
        self.window_key = window.key;
    }

    /// Returns the stored owning-session key without checking whether it still resolves.
    #[inline]
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        Some(self.session)
    }

    /// Returns the session that owns this winlink.
    #[inline]
    pub fn session(&self) -> *mut Session {
        let key = self.session;
        // SAFETY: a registered winlink's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            self.model
                .with_registry(|registry| match registry.session(key) {
                    Some(session) => ptr::from_ref(session).cast_mut(),
                    None => ptr::null_mut(),
                })
        }
    }

    /// Assigns the winlink's owning session.
    #[inline]
    pub fn set_session(&mut self, session: &Session) {
        self.session = session
            .key
            .expect("registered session must have a key");
    }

    fn current_window_key(&self) -> WindowKey {
        let key = self
            .window_key
            .expect("registered winlink must have a window key");
        // SAFETY: the key above names this winlink's live window; the check only reads it.
        let window = unsafe { &*self.window() };
        let _ = window.model_for_key(key);
        key
    }
}

/// Most recently visited link is at the front.
pub type WinLinkStack = Vec<WinLinkKey>;

pub unsafe fn winlinks_empty(winlinks: *mut WinLinkMap) -> i32 {
    (*winlinks).is_empty() as i32
}

pub unsafe fn winlinks_move(destination: *mut WinLinkMap, source: *mut WinLinkMap) {
    *destination = mem::take(&mut *source);
}

/// Resolve a link without extending a registry borrow across callbacks.
pub(crate) unsafe fn winlink_pointer(model: ModelHandle, key: WinLinkKey) -> *mut WinLink {
    model.with_registry(|registry| match registry.winlink(key) {
        Some(winlink) => ptr::from_ref(winlink).cast_mut(),
        None => ptr::null_mut(),
    })
}

// Ordinary link maps are embedded in sessions. Detached maps in group/renumber
// operations use the explicit-model traversal variants below instead.
unsafe fn winlinks_session(winlinks: *mut WinLinkMap) -> *mut Session {
    winlinks
        .cast::<u8>()
        .sub(mem::offset_of!(Session, windows))
        .cast::<Session>()
}

unsafe fn winlinks_model(winlinks: *mut WinLinkMap) -> ModelHandle {
    let session = &*winlinks_session(winlinks);
    session.model()
}

pub(crate) unsafe fn winlinks_first_in(winlinks: *mut WinLinkMap, model: ModelHandle) -> *mut WinLink {
    match (*winlinks)
        .values()
        .next()
    {
        Some(&key) => winlink_pointer(model, key),
        None => ptr::null_mut(),
    }
}

pub(crate) unsafe fn winlinks_next_in(winlinks: *mut WinLinkMap, link: *mut WinLink) -> *mut WinLink {
    let link = &*link;
    let next = (*winlinks)
        .range((Bound::Excluded(link.idx), Bound::Unbounded))
        .next();
    match next {
        Some((_, &key)) => winlink_pointer(link.model, key),
        None => ptr::null_mut(),
    }
}

pub unsafe fn winlinks_next(link: *mut WinLink) -> *mut WinLink {
    let winlink = &*link;
    let session = &mut *winlink.session();
    winlinks_next_in(&raw mut session.windows, link)
}

pub unsafe fn winlinks_prev(link: *mut WinLink) -> *mut WinLink {
    let winlink = &*link;
    let session = &mut *winlink.session();
    let winlinks = &raw mut session.windows;
    let previous = (*winlinks)
        .range(..winlink.idx)
        .next_back();
    match previous {
        Some((_, &key)) => winlink_pointer(winlink.model, key),
        None => ptr::null_mut(),
    }
}

pub unsafe fn winlinks_first(winlinks: *mut WinLinkMap) -> *mut WinLink {
    if (*winlinks).is_empty() {
        return ptr::null_mut();
    }
    winlinks_first_in(winlinks, winlinks_model(winlinks))
}

pub unsafe fn winlinks_last(winlinks: *mut WinLinkMap) -> *mut WinLink {
    if (*winlinks).is_empty() {
        return ptr::null_mut();
    }
    let model = winlinks_model(winlinks);
    match (*winlinks)
        .values()
        .next_back()
    {
        Some(&key) => winlink_pointer(model, key),
        None => ptr::null_mut(),
    }
}

pub unsafe fn winlinks_remove(winlinks: *mut WinLinkMap, link: *mut WinLink) -> *mut WinLink {
    (*winlinks).remove(&(*link).idx);
    link
}

pub unsafe fn winlinks_find(winlinks: *mut WinLinkMap, link: *mut WinLink) -> *mut WinLink {
    let link = &*link;
    match (*winlinks).get(&link.idx) {
        Some(&key) => winlink_pointer(link.model, key),
        None => ptr::null_mut(),
    }
}

pub unsafe fn winlinks_insert(winlinks: *mut WinLinkMap, link: *mut WinLink) -> *mut WinLink {
    let link = &*link;
    match (*winlinks).entry(link.idx) {
        std::collections::btree_map::Entry::Occupied(occupied) => winlink_pointer(link.model, *occupied.get()),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(
                link.key
                    .expect("registered winlink must have a key"),
            );
            ptr::null_mut()
        }
    }
}

pub unsafe fn winlink_cmp(first: *mut WinLink, second: *mut WinLink) -> i32 {
    (*first).idx - (*second).idx
}

pub unsafe fn winlink_find_by_window(winlinks: *mut WinLinkMap, window: *mut Window) -> *mut WinLink {
    let mut link = winlinks_first(winlinks);
    while !link.is_null() {
        let winlink = &*link;
        if winlink.window() == window {
            return link;
        }
        link = winlinks_next(link);
    }
    ptr::null_mut()
}

pub unsafe fn winlink_find_by_index(winlinks: *mut WinLinkMap, index: i32) -> *mut WinLink {
    if index < 0 {
        crate::fatalx!("bad index");
    }
    match (*winlinks).get(&index) {
        Some(&key) => winlink_pointer(winlinks_model(winlinks), key),
        None => ptr::null_mut(),
    }
}

pub unsafe fn winlink_find_by_window_id(winlinks: *mut WinLinkMap, id: WindowId) -> *mut WinLink {
    let mut link = winlinks_first(winlinks);
    while !link.is_null() {
        let winlink = &*link;
        let window = &*winlink.window();
        if window.id == id {
            return link;
        }
        link = winlinks_next(link);
    }
    ptr::null_mut()
}

unsafe fn winlink_next_index(winlinks: *mut WinLinkMap, start_index: i32) -> i32 {
    let mut index = start_index;
    loop {
        if winlink_find_by_index(winlinks, index).is_null() {
            return index;
        }
        if index == INT_MAX {
            index = 0;
        } else {
            index += 1;
        }
        if index == start_index {
            break;
        }
    }
    -1
}

pub unsafe fn winlink_count(winlinks: *mut WinLinkMap) -> u32 {
    let mut count = 0;
    let mut link = winlinks_first(winlinks);
    while !link.is_null() {
        count += 1;
        link = winlinks_next(link);
    }
    count
}

pub unsafe fn winlink_add(winlinks: *mut WinLinkMap, mut index: i32) -> *mut WinLink {
    if index < 0 {
        index = winlink_next_index(winlinks, -index - 1);
        if index == -1 {
            return ptr::null_mut();
        }
    } else if !winlink_find_by_index(winlinks, index).is_null() {
        return ptr::null_mut();
    }
    let session = winlinks_session(winlinks);
    let model = (*session).model();
    let link = Box::new(WinLink {
        idx: index,
        model,
        key: None,
        session: (*session)
            .key
            .expect("registered session must have a key"),
        window_key: None,
        flags: 0,
    });
    let key = model
        .with_registry(|registry| registry.try_insert_winlink(link))
        .unwrap_or_else(|_| crate::fatalx!("failed to register winlink"));
    let link = winlink_pointer(model, key);
    (*link).key = Some(key);
    winlinks_insert(winlinks, link);
    link
}

impl Window {
    pub(super) fn model_for_key(&self, key: WindowKey) -> ModelHandle {
        if self.key != Some(key) {
            crate::fatalx!("window key mismatch");
        }
        let model = self.model();
        // SAFETY: the handle names the live core; the closure only compares the registered window.
        let registered = unsafe {
            model.with_registry(|registry| {
                registry
                    .window(key)
                    .is_some_and(|registered| ptr::eq(registered, self))
            })
        };
        if !registered {
            crate::fatalx!("window is not registered with its model owner");
        }
        model
    }

    fn retain_link(&self, key: WindowKey) {
        let model = self.model_for_key(key);
        // SAFETY: the handle names the live core; retain does not re-enter the caller.
        let retained = unsafe {
            model.with_registry(|registry| {
                registry
                    .retain_window_link(key)
                    .is_ok()
            })
        };
        if !retained {
            crate::fatalx!("failed to retain window link");
        }
    }
}

unsafe fn window_release_link(window: *mut Window, key: WindowKey, source: *const c_char) {
    let model = (&*window).model_for_key(key);
    if window_reference_count(window) == 1 {
        events_fire(Notification::WindowClosed(NotificationData::for_window(&mut *window)));
    }
    let remaining = model.with_registry(|registry| {
        if registry
            .release_window_link(key)
            .is_err()
        {
            return None;
        }
        let usage = registry.window_usage(key)?;
        Some(usage.links + usage.pins)
    });
    let Some(remaining) = remaining else {
        crate::fatalx!("failed to release window link");
    };
    crate::log_debug!(
        "window_release_link: @{} {}, now {}",
        (*window)
            .id
            .get(),
        LogBytes::new(c_string_slice!(source)),
        remaining,
    );
    if remaining == 0 {
        window_destroy(window);
    }
}

pub unsafe fn winlink_set_window(link: *mut WinLink, window: *mut Window) {
    let key = {
        let window = &*window;
        window
            .key
            .expect("registered window must have a key")
    };
    let previous_window = {
        let winlink = &*link;
        winlink.window()
    };
    if previous_window == window {
        let _ = (&*link).current_window_key();
        return;
    }
    if !previous_window.is_null() {
        let old_key = (&*link).current_window_key();
        window_winlinks_remove(previous_window, link);
        window_release_link(previous_window, old_key, c"winlink_set_window".as_ptr());
    }
    let window_ref = &mut *window;
    let winlink = &mut *link;
    window_ref
        .winlinks
        .push(
            winlink
                .key
                .expect("registered winlink must have a key"),
        );
    winlink.assign_window(window_ref);
    window_ref.retain_link(key);
}

pub unsafe fn winlink_remove(winlinks: *mut WinLinkMap, link: *mut WinLink) {
    let winlink = &*link;
    let window = winlink.window();
    if !window.is_null() {
        let key = winlink.current_window_key();
        window_winlinks_remove(window, link);
        window_release_link(window, key, c"winlink_remove".as_ptr());
    }
    winlinks_remove(winlinks, link);
    let winlink = &*link;
    let model = winlink.model;
    let key = winlink
        .key
        .expect("registered winlink must have a key");
    model
        .try_defer_free(DeferredFree::WinLink(key))
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
}

pub unsafe fn winlink_next(link: *mut WinLink) -> *mut WinLink {
    winlinks_next(link)
}

pub unsafe fn winlink_previous(link: *mut WinLink) -> *mut WinLink {
    winlinks_prev(link)
}

pub unsafe fn winlink_next_by_number(
    mut link: *mut WinLink,
    session: *mut Session,
    mut count: i32,
) -> *mut WinLink {
    while count > 0 {
        link = winlinks_next(link);
        if link.is_null() {
            link = winlinks_first(&raw mut (*session).windows);
        }
        count -= 1;
    }
    link
}

pub unsafe fn winlink_previous_by_number(
    mut link: *mut WinLink,
    session: *mut Session,
    mut count: i32,
) -> *mut WinLink {
    while count > 0 {
        link = winlinks_prev(link);
        if link.is_null() {
            link = winlinks_last(&raw mut (*session).windows);
        }
        count -= 1;
    }
    link
}

pub unsafe fn winlink_stack_push(stack: *mut WinLinkStack, link: *mut WinLink) {
    if link.is_null() {
        return;
    }
    winlink_stack_remove(stack, link);
    (*stack).insert(
        0,
        (*link)
            .key
            .expect("registered winlink must have a key"),
    );
    (*link).flags |= WINLINK_VISITED;
}

pub unsafe fn winlink_stack_remove(stack: *mut WinLinkStack, link: *mut WinLink) {
    if !link.is_null() && (*link).flags & WINLINK_VISITED != 0 {
        let index = (*stack)
            .iter()
            .position(|&key| Some(key) == (*link).key)
            .expect("visited link belongs to stack");
        (*stack).remove(index);
        (*link).flags &= !WINLINK_VISITED;
    }
}

/// First reverse link in insertion order.
pub unsafe fn window_winlinks_first(window: *mut Window) -> *mut WinLink {
    let window = &*window;
    let Some(&key) = window
        .winlinks
        .first()
    else {
        return ptr::null_mut();
    };
    let model = window.model();
    winlink_pointer(model, key)
}

/// Next reverse link, looked up after the current loop body.
pub unsafe fn window_winlinks_next(window: *mut Window, link: *mut WinLink) -> *mut WinLink {
    let window = &*window;
    let link = &*link;
    let Some(index) = window
        .winlinks
        .iter()
        .position(|&key| Some(key) == link.key)
    else {
        return ptr::null_mut();
    };
    let Some(&key) = window
        .winlinks
        .get(index + 1)
    else {
        return ptr::null_mut();
    };
    let model = window.model();
    winlink_pointer(model, key)
}

/// Remove a reverse link without changing its reference count.
pub unsafe fn window_winlinks_remove(window: *mut Window, link: *mut WinLink) {
    let window = &mut *window;
    let link = &*link;
    let index = window
        .winlinks
        .iter()
        .position(|&key| Some(key) == link.key)
        .expect("window owns winlink");
    window
        .winlinks
        .remove(index);
}

/// Swap windows without releasing either link reference.
pub unsafe fn winlink_swap_windows(first: *mut WinLink, second: *mut WinLink) {
    let first_winlink = &*first;
    let second_winlink = &*second;
    let first_window_pointer = first_winlink.window();
    let second_window_pointer = second_winlink.window();
    window_winlinks_remove(first_window_pointer, first);
    window_winlinks_remove(second_window_pointer, second);
    let first_winlink = &mut *first;
    let second_window = &mut *second_window_pointer;
    first_winlink.assign_window(second_window);
    second_window
        .winlinks
        .push(
            first_winlink
                .key
                .expect("registered winlink must have a key"),
        );
    let second_winlink = &mut *second;
    let first_window = &mut *first_window_pointer;
    second_winlink.assign_window(first_window);
    first_window
        .winlinks
        .push(
            second_winlink
                .key
                .expect("registered winlink must have a key"),
        );
}

pub unsafe fn winlink_clear_flags(winlink_pointer: *mut WinLink) {
    let window_pointer = (*winlink_pointer).window();
    (*window_pointer).flags &= !WINDOW_ALERTFLAGS;

    let mut current_pointer = window_winlinks_first(window_pointer);
    while !current_pointer.is_null() {
        if (*current_pointer).flags & WINLINK_ALERTFLAGS != 0 {
            (*current_pointer).flags &= !WINLINK_ALERTFLAGS;
            let session_pointer = (*current_pointer).session();
            server_status_session(session_pointer);
        }
        current_pointer = window_winlinks_next(window_pointer, current_pointer);
    }
}

pub unsafe fn winlink_shuffle_up(session: *mut Session, mut winlink: *mut WinLink, before: i32) -> i32 {
    if winlink.is_null() {
        return -1;
    }
    let index = if before != 0 {
        (*winlink).idx
    } else {
        (*winlink).idx + 1
    };
    let mut last_index = index;
    while last_index < INT_MAX {
        if winlink_find_by_index(&raw mut (*session).windows, last_index).is_null() {
            break;
        }
        last_index += 1;
    }
    if last_index == INT_MAX {
        return -1;
    }
    while last_index > index {
        winlink = winlink_find_by_index(&raw mut (*session).windows, last_index - 1);
        winlinks_remove(&raw mut (*session).windows, winlink);
        (*winlink).idx += 1;
        winlinks_insert(&raw mut (*session).windows, winlink);
        last_index -= 1;
    }
    index
}
