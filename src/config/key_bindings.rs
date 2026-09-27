use crate::app::log::LogBytes;
use crate::app::server::clients as server_clients;
use crate::app::server_client::server_client_set_key_table;
pub use crate::app::server_client::{client, key_event};
use crate::command::cmd::{CmdEntryFlags, CmdError, CmdFlow, CmdList, CmdResult, cmd_list, cmd_list_print};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::cmd_parse_from_string;
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_append, cmdq_error_fmt, cmdq_free_state, cmdq_get_command, cmdq_insert_after,
    cmdq_new_state,
};
pub use crate::config::key_string::Key;
use crate::platform::bytes::c_string_bytes;
use crate::platform::libc_bindings::free;
use bstr::{BStr, BString};
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::fmt;
use std::ops::Bound;
use std::ptr::{self, NonNull};
use std::rc::Rc;

macro_rules! borrowed_c_str {
    ($pointer:expr) => {
        CStr::from_ptr($pointer)
    };
}

pub use crate::command::cmd_queue::cmdq_item;

pub use crate::platform::libc_bindings::timeval;
/// One named key table: its current bindings and the snapshot of the built-in
/// bindings that a reset returns to.
///
/// Tables are boxed and handed out as raw pointers that clients, modes and
/// in-flight dispatches keep across calls, so a table never moves. It is freed
/// when its last reference goes (see [`key_bindings_unref_table`]), which can be
/// after it has left the table list.
pub struct KeyTable {
    name: CString,
    /// When a client last switched to this table; `prefix-timeout` counts from
    /// it. Stays a `timeval` while client activity times are `timeval`.
    pub activity_time: timeval,
    /// Keyed by the whole key code, the order C's tree compared bindings in.
    /// Boxed so a binding keeps its address while the map changes.
    bindings: BTreeMap<Key, Box<KeyBinding>>,
    default_bindings: BTreeMap<Key, Box<KeyBinding>>,
    /// One reference while the table is listed, plus one per client or
    /// dispatch using it.
    references: u32,
}

impl KeyTable {
    /// A new table holding the one reference its place in the table list owns.
    fn new(name: &[u8]) -> Self {
        KeyTable {
            name: CString::new(name).expect("key table names contain no NUL"),
            activity_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            bindings: BTreeMap::new(),
            default_bindings: BTreeMap::new(),
            references: 1,
        }
    }

    #[inline]
    #[must_use]
    pub fn name(&self) -> &CStr {
        &self.name
    }

    /// The table name as raw bytes for Rust callers.
    #[inline]
    #[must_use]
    pub fn name_bytes(&self) -> &BStr {
        BStr::new(
            self.name
                .to_bytes(),
        )
    }

    /// Finds the table called `name`, creating it when requested.
    ///
    /// The name ends at its first NUL, matching the C-string API this replaces.
    pub unsafe fn lookup(name: &[u8], create: bool) -> *mut KeyTable {
        let name = c_string_bytes(name);
        if let Some(table) = key_tables().get(name) {
            return table.as_ptr();
        }
        if !create {
            return ptr::null_mut();
        }
        let table = NonNull::from(Box::leak(Box::new(KeyTable::new(name))));
        key_tables().insert(BString::from(name), table);
        table.as_ptr()
    }

    /// Takes a reference that [`key_bindings_unref_table`] gives back.
    #[inline]
    pub fn add_reference(&mut self) {
        self.references += 1;
    }

    fn is_empty(&self) -> bool {
        self.bindings
            .is_empty()
            && self
                .default_bindings
                .is_empty()
    }

    /// Records the current bindings as the defaults a reset returns to. A key
    /// that already has a default keeps it, as C's tree insert did.
    fn save_defaults(&mut self) {
        for (key, binding) in &self.bindings {
            self.default_bindings
                .entry(*key)
                .or_insert_with(|| binding.clone());
        }
    }
}

/// One key bound to a command list in a table. A clone shares the list.
#[derive(Clone)]
pub struct KeyBinding {
    /// Never has flag bits; the table's map is keyed by it.
    key: Key,
    /// Shared with queued commands, which keep running after a rebind.
    command_list: Rc<CmdList>,
    note: Option<CString>,
    /// The table the binding is in, shown and sorted on by `list-keys`.
    table_name: CString,
    /// The key can be pressed again without the prefix within `repeat-time`.
    repeat: bool,
}

impl KeyBinding {
    #[inline]
    #[must_use]
    pub fn key(&self) -> Key {
        self.key
    }

    /// The list as the borrowed handle the queue and printers take.
    #[inline]
    #[must_use]
    pub fn command_list(&self) -> *mut cmd_list {
        Rc::as_ptr(&self.command_list).cast_mut()
    }

    /// Replaces the commands, giving back this binding's share of the old list.
    ///
    /// # Safety
    /// `command_list` must be a list handle whose count passes to the binding.
    pub unsafe fn set_command_list(&mut self, command_list: *mut cmd_list) {
        self.command_list = Rc::from_raw(command_list);
    }

    #[inline]
    #[must_use]
    pub fn note(&self) -> Option<&CStr> {
        self.note
            .as_deref()
    }

    /// The optional binding note as raw bytes.
    #[inline]
    #[must_use]
    pub fn note_bytes(&self) -> Option<&BStr> {
        self.note
            .as_deref()
            .map(|note| BStr::new(note.to_bytes()))
    }

    pub fn set_note(&mut self, note: Option<&CStr>) {
        self.set_note_bytes(note.map(CStr::to_bytes));
    }

    /// Replaces the note with raw bytes, ending it at the first NUL.
    pub fn set_note_bytes(&mut self, note: Option<&[u8]>) {
        self.note =
            note.map(|note| CString::new(c_string_bytes(note)).expect("the note was cut at its first NUL"));
    }

    #[inline]
    #[must_use]
    pub fn table_name(&self) -> &CStr {
        &self.table_name
    }

    /// The containing table name as raw bytes.
    #[inline]
    #[must_use]
    pub fn table_name_bytes(&self) -> &BStr {
        BStr::new(
            self.table_name
                .to_bytes(),
        )
    }

    #[inline]
    #[must_use]
    pub fn repeat(&self) -> bool {
        self.repeat
    }

    #[inline]
    pub fn set_repeat(&mut self, repeat: bool) {
        self.repeat = repeat;
    }
}

pub const CLIENT_READONLY: u64 = 0x800;

/// Every listed table by name, in the byte order C's `strcmp` tree kept. Each
/// entry owns one of its table's references; see [`KeyTable`].
static mut KEY_TABLES: BTreeMap<BString, NonNull<KeyTable>> = BTreeMap::new();

/// The global table list. Callers use the borrow at once and drop it before
/// calling anything that can reach the list again.
unsafe fn key_tables() -> &'static mut BTreeMap<BString, NonNull<KeyTable>> {
    &mut *(&raw mut KEY_TABLES)
}

/// The address callers hold a looked-up binding by; null when there is none.
fn binding_pointer(binding: Option<&mut Box<KeyBinding>>) -> *mut KeyBinding {
    binding.map_or(ptr::null_mut(), |binding| &raw mut **binding)
}

/// A key code as C's `%#llx` logged it: `0x`-prefixed hex, except plain `0`.
struct AlternateHex(u64);

impl fmt::Display for AlternateHex {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 0 {
            formatter.write_str("0")
        } else {
            write!(formatter, "{:#x}", self.0)
        }
    }
}

/// The table called `name`, created empty when `create` asks and there is none;
/// null otherwise.
pub unsafe fn key_bindings_get_table(name: *const ::core::ffi::c_char, create: bool) -> *mut KeyTable {
    KeyTable::lookup(borrowed_c_str!(name).to_bytes(), create)
}
pub unsafe fn key_bindings_first_table() -> *mut KeyTable {
    key_tables()
        .values()
        .next()
        .map_or(ptr::null_mut(), |table| table.as_ptr())
}
pub unsafe fn key_bindings_next_table(table: *mut KeyTable) -> *mut KeyTable {
    key_tables()
        .range::<[u8], _>((
            Bound::Excluded(
                (*table)
                    .name_bytes()
                    .as_ref(),
            ),
            Bound::Unbounded,
        ))
        .next()
        .map_or(ptr::null_mut(), |(_, table)| table.as_ptr())
}
/// Gives back a reference from [`KeyTable::add_reference`] or the table list,
/// freeing the table with the last one.
pub unsafe fn key_bindings_unref_table(table: *mut KeyTable) {
    (*table).references -= 1;
    if (*table).references != 0 {
        return;
    }
    // The last reference is gone, so the table has already left the list.
    drop(Box::from_raw(table));
}
pub unsafe fn key_bindings_get(table: *mut KeyTable, key: Key) -> *mut KeyBinding {
    binding_pointer(
        (*table)
            .bindings
            .get_mut(&key),
    )
}
pub unsafe fn key_bindings_get_default(table: *mut KeyTable, key: Key) -> *mut KeyBinding {
    binding_pointer(
        (*table)
            .default_bindings
            .get_mut(&key),
    )
}
pub unsafe fn key_bindings_first(table: *mut KeyTable) -> *mut KeyBinding {
    binding_pointer(
        (*table)
            .bindings
            .values_mut()
            .next(),
    )
}
pub unsafe fn key_bindings_next(table: *mut KeyTable, binding: *mut KeyBinding) -> *mut KeyBinding {
    let after = (Bound::Excluded((*binding).key), Bound::Unbounded);
    binding_pointer(
        (*table)
            .bindings
            .range_mut(after)
            .next()
            .map(|(_, next)| next),
    )
}
/// Binds `key` in table `name` to `command_list`, taking over the count the
/// caller's handle owns. Without commands only the note and the repeat flag of
/// an existing binding change.
pub unsafe fn key_bindings_add(
    name: *const ::core::ffi::c_char,
    key: Key,
    note: *const ::core::ffi::c_char,
    repeat: bool,
    command_list: *mut cmd_list,
) {
    let table = KeyTable::lookup(borrowed_c_str!(name).to_bytes(), true);
    let key = key.without_flags();
    let note = (!note.is_null()).then(|| borrowed_c_str!(note).to_bytes());
    if command_list.is_null() {
        let existing = key_bindings_get(table, key);
        if !existing.is_null() {
            if note.is_some() {
                (*existing).set_note_bytes(note);
            }
            // The flag is only ever added here, never cleared.
            if repeat {
                (*existing).repeat = true;
            }
        }
        return;
    }

    let binding = KeyBinding {
        key,
        command_list: Rc::from_raw(command_list),
        note: note.map(|note| CString::new(note).expect("C-string notes contain no NUL")),
        table_name: (*table)
            .name
            .clone(),
        repeat,
    };
    // A binding already on the key is replaced and dropped, releasing its commands.
    (*table)
        .bindings
        .insert(key, Box::new(binding));
    let commands = cmd_list_print(command_list, 0);
    crate::log_debug!(
        "key_bindings_add: {} {} = {}",
        AlternateHex(u64::from(key)),
        LogBytes::new(&key.name(true)),
        LogBytes::new(borrowed_c_str!(commands).to_bytes()),
    );
    free(commands as *mut ::core::ffi::c_void);
}
pub unsafe fn key_bindings_remove(name: *const ::core::ffi::c_char, key: Key) {
    let table = KeyTable::lookup(borrowed_c_str!(name).to_bytes(), false);
    if table.is_null() {
        return;
    }
    let key = key.without_flags();
    let Some(binding) = (*table)
        .bindings
        .remove(&key)
    else {
        return;
    };
    crate::log_debug!(
        "key_bindings_remove: {} {}",
        AlternateHex(u64::from(key)),
        LogBytes::new(&key.name(true)),
    );
    drop(binding);
    // A table with nothing left, not even defaults, leaves the list.
    if (*table).is_empty() {
        key_tables().remove((*table).name_bytes());
        key_bindings_unref_table(table);
    }
}
/// Returns the binding on `key` to its default, or unbinds a key that has none.
pub unsafe fn key_bindings_reset(name: *const ::core::ffi::c_char, key: Key) {
    let table = KeyTable::lookup(borrowed_c_str!(name).to_bytes(), false);
    if table.is_null() {
        return;
    }
    let binding = key_bindings_get(table, key.without_flags());
    if binding.is_null() {
        return;
    }
    let default = key_bindings_get_default(table, (*binding).key);
    if default.is_null() {
        key_bindings_remove(name, (*binding).key);
        return;
    }
    // Assigning in place keeps the binding's address, which callers may hold.
    *binding = (*default).clone();
}
/// Takes table `name` off the list; clients using it go back to their default
/// table.
pub unsafe fn key_bindings_remove_table(name: *const ::core::ffi::c_char) {
    let table = KeyTable::lookup(borrowed_c_str!(name).to_bytes(), false);
    if table.is_null() {
        return;
    }
    key_tables().remove((*table).name_bytes());
    let mut client = server_clients.tqh_first;
    while !client.is_null() {
        if (*client).keytable == table {
            server_client_set_key_table(client, ptr::null());
        }
        client = (*client)
            .entry
            .tqe_next;
    }
    key_bindings_unref_table(table);
}
/// Returns every binding in table `name` to its default; a table without
/// defaults is removed.
pub unsafe fn key_bindings_reset_table(name: *const ::core::ffi::c_char) {
    let table = KeyTable::lookup(borrowed_c_str!(name).to_bytes(), false);
    if table.is_null() {
        return;
    }
    if (*table)
        .default_bindings
        .is_empty()
    {
        key_bindings_remove_table(name);
        return;
    }
    // A reset can remove the binding it resets (a key with no default), so walk
    // a snapshot of the keys, as C's safe iteration did.
    let keys: Vec<Key> = (*table)
        .bindings
        .keys()
        .copied()
        .collect();
    for key in keys {
        key_bindings_reset(name, key);
    }
}
/// Queues the built-in bindings, then records them as the defaults a reset
/// returns to once they have run.
pub unsafe fn key_bindings_init() {
    const DEFAULT_BINDINGS: &[&CStr] = &[
        c"bind -N 'Send the prefix key' C-b { send-prefix }",
        c"bind -N 'Rotate through the panes' C-o { rotate-window }",
        c"bind -N 'Suspend the current client' C-z { suspend-client }",
        c"bind -N 'Select next layout' Space { next-layout }",
        c"bind -N 'Break pane to a new window' ! { break-pane }",
        c"bind -N 'Split window vertically' '\"' { split-window }",
        c"bind -N 'List all paste buffers' '#' { list-buffers }",
        c"bind -N 'Rename current session' '$' { command-prompt -I'#S' { rename-session -- '%%' } }",
        c"bind -N 'Split window horizontally' % { split-window -h }",
        c"bind -N 'Kill current window' & { confirm-before -p\"kill-window #W? (y/n)\" kill-window }",
        c"bind -N 'Prompt for window index to select' \"'\" { command-prompt -pindex { select-window -t ':%%' } }",
        c"bind -N 'New floating pane' * { new-pane }",
        c"bind -N 'Toggle pane between floating and tiled' @ { if -F '#{pane_floating_flag}' { join-pane } { break-pane -W } }",
        c"bind -N 'Switch to previous client' ( { switch-client -p }",
        c"bind -N 'Switch to next client' ) { switch-client -n }",
        c"bind -N 'Rename current window' , { command-prompt -I'#W' { rename-window -- '%%' } }",
        c"bind -N 'Delete the most recent paste buffer' - { delete-buffer }",
        c"bind -N 'Move the current window' . { command-prompt { move-window -t '%%' } }",
        c"bind -N 'Describe key binding' '/' { command-prompt -kpkey  { list-keys -1N '%%' } }",
        c"bind -N 'Select window 0' 0 { select-window -t:=0 }",
        c"bind -N 'Select window 1' 1 { select-window -t:=1 }",
        c"bind -N 'Select window 2' 2 { select-window -t:=2 }",
        c"bind -N 'Select window 3' 3 { select-window -t:=3 }",
        c"bind -N 'Select window 4' 4 { select-window -t:=4 }",
        c"bind -N 'Select window 5' 5 { select-window -t:=5 }",
        c"bind -N 'Select window 6' 6 { select-window -t:=6 }",
        c"bind -N 'Select window 7' 7 { select-window -t:=7 }",
        c"bind -N 'Select window 8' 8 { select-window -t:=8 }",
        c"bind -N 'Select window 9' 9 { select-window -t:=9 }",
        c"bind -N 'Prompt for a command' : { command-prompt }",
        c"bind -N 'Move to the previously active pane' \\; { last-pane }",
        c"bind -N 'Choose a paste buffer from a list' = { choose-buffer -Z }",
        c"bind -N 'List key bindings' ? { list-keys -N }",
        c"bind -N 'Choose and detach a client from a list' D { choose-client -Z }",
        c"bind -N 'Spread panes out evenly' E { select-layout -E }",
        c"bind -N 'Switch to the last client' L { switch-client -l }",
        c"bind -N 'Clear the marked pane' M { select-pane -M }",
        c"bind -N 'Change the pane title' T { command-prompt -I'#T' { select-pane -T '%%' } }",
        c"bind -N 'Enter copy mode' [ { copy-mode }",
        c"bind -N 'Paste the most recent paste buffer' ] { paste-buffer -p }",
        c"bind -N 'Create a new window' c { new-window }",
        c"bind -N 'Detach the current client' d { detach-client }",
        c"bind -N 'Search for a pane' f { command-prompt { find-window -Z -- '%%' } }",
        c"bind -N 'Display window information' i { display-message }",
        c"bind -N 'Select the previously current window' l { last-window }",
        c"bind -N 'Toggle the marked pane' m { select-pane -m }",
        c"bind -N 'Select the next window' n { next-window }",
        c"bind -N 'Select the next pane' o { select-pane -t:.+ }",
        c"bind -N 'Customize options' C { customize-mode -Z }",
        c"bind -N 'Select the previous window' p { previous-window }",
        c"bind -N 'Display pane numbers' q { display-panes }",
        c"bind -N 'Redraw the current client' r { refresh-client }",
        c"bind -N 'Choose a session from a list' s { choose-tree -Zs }",
        c"bind -N 'Show a clock' t { clock-mode }",
        c"bind -N 'Switch to a window' Tab { new-pane -E -x75% -y30% -X0 -Y0; move-pane -P bottom-centre; switch-mode -wk }",
        c"bind -N 'Switch to a session' BTab { new-pane -E -x75% -y30% -X0 -Y0; move-pane -P bottom-centre; switch-mode -sk }",
        c"bind -N 'Choose a window from a list' w { choose-tree -Zw }",
        c"bind -N 'Kill the active pane' x { confirm-before -p\"kill-pane #P? (y/n)\" kill-pane }",
        c"bind -N 'Zoom the active pane' z { resize-pane -Z }",
        c"bind -N 'Swap the active pane with the pane above' '{' { swap-pane -U }",
        c"bind -N 'Swap the active pane with the pane below' '}' { swap-pane -D }",
        c"bind -N 'Show messages' '~' { show-messages }",
        c"bind -N 'Enter copy mode and scroll up' PPage { copy-mode -u }",
        c"bind -N 'Select the pane above the active pane' -r Up { select-pane -U }",
        c"bind -N 'Select the pane below the active pane' -r Down { select-pane -D }",
        c"bind -N 'Select the pane to the left of the active pane' -r Left { select-pane -L }",
        c"bind -N 'Select the pane to the right of the active pane' -r Right { select-pane -R }",
        c"bind -N 'Set the even-horizontal layout' M-1 { select-layout even-horizontal }",
        c"bind -N 'Set the even-vertical layout' M-2 { select-layout even-vertical }",
        c"bind -N 'Set the main-horizontal layout' M-3 { select-layout main-horizontal }",
        c"bind -N 'Set the main-vertical layout' M-4 { select-layout main-vertical }",
        c"bind -N 'Select the tiled layout' M-5 { select-layout tiled }",
        c"bind -N 'Set the main-horizontal-mirrored layout' M-6 { select-layout main-horizontal-mirrored }",
        c"bind -N 'Set the main-vertical-mirrored layout' M-7 { select-layout main-vertical-mirrored }",
        c"bind -N 'Select the next window with an alert' M-n { next-window -a }",
        c"bind -N 'Rotate through the panes in reverse' M-o { rotate-window -D }",
        c"bind -N 'Select the previous window with an alert' M-p { previous-window -a }",
        c"bind -N 'Move the visible part of the window up' -r S-Up { refresh-client -U 10 }",
        c"bind -N 'Move the visible part of the window down' -r S-Down { refresh-client -D 10 }",
        c"bind -N 'Move the visible part of the window left' -r S-Left { refresh-client -L 10 }",
        c"bind -N 'Move the visible part of the window right' -r S-Right { refresh-client -R 10 }",
        c"bind -N 'Reset so the visible part of the window follows the cursor' -r DC { refresh-client -c }",
        c"bind -N 'Resize the pane up by 5' -r M-Up if -F '#{?floating_pane_flag}' { resizep -D-5 } { resize-pane -U 5 }",
        c"bind -N 'Resize the pane down by 5' -r M-Down { resize-pane -D 5 }",
        c"bind -N 'Resize the pane left by 5' -r M-Left if -F '#{?floating_pane_flag}' { resizep -R-5 } { resize-pane -L 5 }",
        c"bind -N 'Resize the pane right by 5' -r M-Right resize-pane -R 5",
        c"bind -N 'Resize the pane up' -r C-Up if -F '#{?floating_pane_flag}' { resizep -D-1 } { resize-pane -U }",
        c"bind -N 'Resize the pane down' -r C-Down { resize-pane -D }",
        c"bind -N 'Resize the pane left' -r C-Left if -F '#{?floating_pane_flag}' { resizep -R-1 } { resize-pane -L }",
        c"bind -N 'Resize the pane right' -r C-Right { resize-pane -R }",
        c"bind -N 'Move a floating pane' g { switch-client -Tmove }",
        c"bind -Tmove -N 'Move pane to top-left corner' 1 { move-pane -P top-left }",
        c"bind -Tmove -N 'Move pane to top-right corner' 2 { move-pane -P top-right }",
        c"bind -Tmove -N 'Move pane to bottom-left corner' 3 { move-pane -P bottom-left }",
        c"bind -Tmove -N 'Move pane to bottom-right corner' 4 { move-pane -P bottom-right }",
        c"bind -Tmove -N 'Move pane to top-left corner and resize' M-1 { resize-pane -x50% -y50%; move-pane -P top-left }",
        c"bind -Tmove -N 'Move pane to top-right corner and resize' M-2 { resize-pane -x50% -y50%; move-pane -P top-right }",
        c"bind -Tmove -N 'Move pane to bottom-left corner and resize' M-3 { resize-pane -x50% -y50%; move-pane -P bottom-left }",
        c"bind -Tmove -N 'Move pane to bottom-right corner and resize' M-4 { resize-pane -x50% -y50%; move-pane -P bottom-right }",
        c"bind -Tmove -N 'Move pane to top' 'Up' { move-pane -P top-centre }",
        c"bind -Tmove -N 'Move pane to bottom' 'Down' { move-pane -P bottom-centre  }",
        c"bind -Tmove -N 'Move pane to left' 'Left' { move-pane -P centre-left }",
        c"bind -Tmove -N 'Move pane to right' 'Right' { move-pane -P centre-right }",
        c"bind -Tmove -N 'Move pane to top and resize' 'M-Up' { resizep -x100% -y50%; move-pane -P top-centre }",
        c"bind -Tmove -N 'Move pane to bottom and resize' 'M-Down' { resizep -x100% -y50%; move-pane -P bottom-centre  }",
        c"bind -Tmove -N 'Move pane to left and resize' 'M-Left' { resizep -x50% -y100%; move-pane -P centre-left }",
        c"bind -Tmove -N 'Move pane to right and resize' 'M-Right' { resizep -x50% -y100%; move-pane -P centre-right }",
        c"bind -Tmove -N 'Move pane to fill the window' 0 { resize-pane -x100% -y100%; move-pane -P top-left }",
        c"bind -Tmove -N 'Display move menu' , { if -F '#{pane_floating_flag}' { display-menu -xP -yP -T '#[align=centre]Move'  'Centre' 'c' {move-pane -P centre} '' 'Top Left' '1' {move-pane -P top-left} 'Top Right' '2' {move-pane -P top-right} 'Bottom Left' '3' {move-pane -P bottom-left} 'Bottom Right' '4' {move-pane -P bottom-right} '' 'Top' 't' {move-pane -P top-centre} 'Bottom' 'b' {move-pane -P bottom-centre} 'Left' 'l' {move-pane -P centre-left} 'Right' 'r' {move-pane -P centre-right} } }",
        c"bind -Tmove -N 'Display move and resize menu' . { if -F '#{pane_floating_flag}' { display-menu -xP -yP -T '#[align=centre]Move & Resize'  'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left} '' 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left} 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right} 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left} 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right} '' 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre} 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre} 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left} 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right} } }",
        c"bind -N 'Display window menu' < { display-menu -xW -yW -T '#[align=centre]#{window_index}:#{window_name}'  '#{?#{>:#{session_windows},1},,-}Swap Left' 'l' {swap-window -t:-1} '#{?#{>:#{session_windows},1},,-}Swap Right' 'r' {swap-window -t:+1} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-window} '' 'Kill' 'X' {kill-window} 'Respawn' 'R' {respawn-window -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} 'Rename' 'n' {command-prompt -FI \"#W\" {rename-window -t '#{window_id}' -- '%%'}} '' 'New After' 'w' {new-window -a} 'New At End' 'W' {new-window} }",
        c"bind -N 'Display pane menu' > { display-menu -xP -yP -T '#[align=centre]#{pane_index} (#{pane_id})'  '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Top,}' '<' {send -X history-top} '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Bottom,}' '>' {send -X history-bottom} '' '#{?#{==:#{pane_mode},copy-mode},#{?copy_line_numbers,Hide Line Numbers,Show Line Numbers},}' 'L' {send -X line-numbers-toggle} '#{?#{==:#{pane_mode},copy-mode},#{?refresh_active,Refresh Off,Refresh On},}' 'r' {send -X refresh-toggle} '' '#{?#{&&:#{buffer_size},#{!:#{pane_in_mode}}},Paste #[underscore]#{=/9/...:buffer_sample},}' 'p' {paste-buffer} '' '#{?mouse_word,Search For #[underscore]#{=/9/...:mouse_word},}' 'C-r' {if -F '#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}' 'copy-mode -t='; send -Xt= search-backward -- \"#{q:mouse_word}\"} '#{?mouse_word,Type #[underscore]#{=/9/...:mouse_word},}' 'C-y' {copy-mode -q; send-keys -l -- \"#{q:mouse_word}\"} '#{?mouse_word,Copy #[underscore]#{=/9/...:mouse_word},}' 'c' {copy-mode -q; set-buffer -- \"#{q:mouse_word}\"} '#{?mouse_line,Copy Line,}' 'l' {copy-mode -q; set-buffer -- \"#{q:mouse_line}\"} '' '#{?mouse_hyperlink,Type #[underscore]#{=/9/...:mouse_hyperlink},}' 'C-h' {copy-mode -q; send-keys -l -- \"#{q:mouse_hyperlink}\"} '#{?mouse_hyperlink,Copy #[underscore]#{=/9/...:mouse_hyperlink},}' 'h' {copy-mode -q; set-buffer -- \"#{q:mouse_hyperlink}\"} '' '#{?#{#{pane_floating_flag}},Move,}' '' {display-menu -xL -yL -T '#[align=centre]Move'  'Centre' 'c' {move-pane -P centre} '' 'Top Left' '1' {move-pane -P top-left} 'Top Right' '2' {move-pane -P top-right} 'Bottom Left' '3' {move-pane -P bottom-left} 'Bottom Right' '4' {move-pane -P bottom-right} '' 'Top' 't' {move-pane -P top-centre} 'Bottom' 'b' {move-pane -P bottom-centre} 'Left' 'l' {move-pane -P centre-left} 'Right' 'r' {move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Move & Resize,}' '' {display-menu -xL -yL -T '#[align=centre]Move & Resize'  'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left} '' 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left} 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right} 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left} 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right} '' 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre} 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre} 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left} 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Tile,}' 't' { join-pane } '#{?#{!:#{pane_floating_flag}},Float,}' 'f' { break-pane -W } '#{?#{!:#{pane_floating_flag}},Horizontal Split,}' 'h' {split-window -h} '#{?#{!:#{pane_floating_flag}},Vertical Split,}' 'v' {split-window -v} '' '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Up,}' 'u' {swap-pane -U} '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Down,}' 'd' {swap-pane -D} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-pane} '' 'Kill' 'X' {kill-pane} 'Respawn' 'R' {respawn-pane -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} '#{?#{>:#{window_panes},1},,-}#{?window_zoomed_flag,Unzoom,Zoom}' 'z' {resize-pane -Z} }",
        c"bind -n MouseDown1Pane { select-pane -t=; send -M }",
        c"bind -n MouseDrag1Pane { if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -M } }",
        c"bind -n C-MouseDrag1Pane { new-pane -M }",
        c"bind -n C-MouseDrag1Empty { new-pane -M }",
        c"bind -n M-MouseDrag1Pane { move-pane -M }",
        c"bind -n WheelUpPane { if -F '#{||:#{alternate_on},#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -e } }",
        c"bind -n MouseDown2Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { paste -p } }",
        c"bind -n DoubleClick1Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -H; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel } }",
        c"bind -n TripleClick1Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -H; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel } }",
        c"bind -n MouseDown1Border { select-pane -M }",
        c"bind -n MouseDrag1Border { resize-pane -M }",
        c"bind -n M-MouseDrag1Border { move-pane -M }",
        c"bind -n MouseDown1Status { switch-client -t= }",
        c"bind -n C-MouseDown1Status { swap-window -t@ }",
        c"bind -n MouseDown1Control9 { display-menu -t= -xM -yM -O -T 'Kill pane #{pane_index}?' 'Yes' 'y' { kill-pane -t= } 'No' 'n' {}}",
        c"bind -n MouseDown1Control8 { resize-pane -Z }",
        c"bind -n MouseDown1Control7 { if -Ft= '#{pane_floating_flag}' { join-pane } { break-pane -W } }",
        c"bind -n WheelDownStatus { next-window }",
        c"bind -n WheelUpStatus { previous-window }",
        c"bind -n MouseDown3StatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]#{session_name}'  #{S/t:#{?#{&&:#{<:#{loop_index},6},#{!:#{session_active}}},'Switch To #[underscore]#{session_name}' '' {switch-client -t=#{session_id}#} ,}} '' 'Renumber' 'N' {move-window -r} 'Rename' 'r' {command-prompt -I '#S' {rename-session -- '%%'}} 'Detach' 'd' {detach-client} '' 'New Session' 's' {new-session} 'New Window' 'w' {new-window}\" }",
        c"bind -n M-MouseDown3StatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]#{session_name}'  #{S/t:#{?#{&&:#{<:#{loop_index},6},#{!:#{session_active}}},'Switch To #[underscore]#{session_name}' '' {switch-client -t=#{session_id}#} ,}} '' 'Renumber' 'N' {move-window -r} 'Rename' 'r' {command-prompt -I '#S' {rename-session -- '%%'}} 'Detach' 'd' {detach-client} '' 'New Session' 's' {new-session} 'New Window' 'w' {new-window}\" }",
        c"bind -n MouseDown3Status { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}'  '#{?#{>:#{session_windows},1},,-}Swap Left' 'l' {swap-window -t:-1} '#{?#{>:#{session_windows},1},,-}Swap Right' 'r' {swap-window -t:+1} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-window} '' 'Kill' 'X' {kill-window} 'Respawn' 'R' {respawn-window -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} 'Rename' 'n' {command-prompt -FI \"#W\" {rename-window -t '#{window_id}' -- '%%'}} '' 'New After' 'w' {new-window -a} 'New At End' 'W' {new-window}}",
        c"bind -n M-MouseDown3Status { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}'  '#{?#{>:#{session_windows},1},,-}Swap Left' 'l' {swap-window -t:-1} '#{?#{>:#{session_windows},1},,-}Swap Right' 'r' {swap-window -t:+1} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-window} '' 'Kill' 'X' {kill-window} 'Respawn' 'R' {respawn-window -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} 'Rename' 'n' {command-prompt -FI \"#W\" {rename-window -t '#{window_id}' -- '%%'}} '' 'New After' 'w' {new-window -a} 'New At End' 'W' {new-window}}",
        c"bind -n MouseDown3Pane { if -Ft= '#{||:#{mouse_any_flag},#{&&:#{pane_in_mode},#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}}}' { select-pane -t=; send -M } { display-menu -t= -xM -yM -T '#[align=centre]#{pane_index} (#{pane_id})'  '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Top,}' '<' {send -X history-top} '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Bottom,}' '>' {send -X history-bottom} '' '#{?#{==:#{pane_mode},copy-mode},#{?copy_line_numbers,Hide Line Numbers,Show Line Numbers},}' 'L' {send -X line-numbers-toggle} '#{?#{==:#{pane_mode},copy-mode},#{?refresh_active,Refresh Off,Refresh On},}' 'r' {send -X refresh-toggle} '' '#{?#{&&:#{buffer_size},#{!:#{pane_in_mode}}},Paste #[underscore]#{=/9/...:buffer_sample},}' 'p' {paste-buffer} '' '#{?mouse_word,Search For #[underscore]#{=/9/...:mouse_word},}' 'C-r' {if -F '#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}' 'copy-mode -t='; send -Xt= search-backward -- \"#{q:mouse_word}\"} '#{?mouse_word,Type #[underscore]#{=/9/...:mouse_word},}' 'C-y' {copy-mode -q; send-keys -l -- \"#{q:mouse_word}\"} '#{?mouse_word,Copy #[underscore]#{=/9/...:mouse_word},}' 'c' {copy-mode -q; set-buffer -- \"#{q:mouse_word}\"} '#{?mouse_line,Copy Line,}' 'l' {copy-mode -q; set-buffer -- \"#{q:mouse_line}\"} '' '#{?mouse_hyperlink,Type #[underscore]#{=/9/...:mouse_hyperlink},}' 'C-h' {copy-mode -q; send-keys -l -- \"#{q:mouse_hyperlink}\"} '#{?mouse_hyperlink,Copy #[underscore]#{=/9/...:mouse_hyperlink},}' 'h' {copy-mode -q; set-buffer -- \"#{q:mouse_hyperlink}\"} '' '#{?#{#{pane_floating_flag}},Move,}' '' {display-menu -xL -yL -T '#[align=centre]Move'  'Centre' 'c' {move-pane -P centre} '' 'Top Left' '1' {move-pane -P top-left} 'Top Right' '2' {move-pane -P top-right} 'Bottom Left' '3' {move-pane -P bottom-left} 'Bottom Right' '4' {move-pane -P bottom-right} '' 'Top' 't' {move-pane -P top-centre} 'Bottom' 'b' {move-pane -P bottom-centre} 'Left' 'l' {move-pane -P centre-left} 'Right' 'r' {move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Move & Resize,}' '' {display-menu -xL -yL -T '#[align=centre]Move & Resize'  'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left} '' 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left} 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right} 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left} 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right} '' 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre} 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre} 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left} 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Tile,}' 't' { join-pane } '#{?#{!:#{pane_floating_flag}},Float,}' 'f' { break-pane -W } '#{?#{!:#{pane_floating_flag}},Horizontal Split,}' 'h' {split-window -h} '#{?#{!:#{pane_floating_flag}},Vertical Split,}' 'v' {split-window -v} '' '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Up,}' 'u' {swap-pane -U} '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Down,}' 'd' {swap-pane -D} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-pane} '' 'Kill' 'X' {kill-pane} 'Respawn' 'R' {respawn-pane -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} '#{?#{>:#{window_panes},1},,-}#{?window_zoomed_flag,Unzoom,Zoom}' 'z' {resize-pane -Z} } }",
        c"bind -n M-MouseDown3Pane { display-menu -t= -xM -yM -T '#[align=centre]#{pane_index} (#{pane_id})'  '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Top,}' '<' {send -X history-top} '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Bottom,}' '>' {send -X history-bottom} '' '#{?#{==:#{pane_mode},copy-mode},#{?copy_line_numbers,Hide Line Numbers,Show Line Numbers},}' 'L' {send -X line-numbers-toggle} '#{?#{==:#{pane_mode},copy-mode},#{?refresh_active,Refresh Off,Refresh On},}' 'r' {send -X refresh-toggle} '' '#{?#{&&:#{buffer_size},#{!:#{pane_in_mode}}},Paste #[underscore]#{=/9/...:buffer_sample},}' 'p' {paste-buffer} '' '#{?mouse_word,Search For #[underscore]#{=/9/...:mouse_word},}' 'C-r' {if -F '#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}' 'copy-mode -t='; send -Xt= search-backward -- \"#{q:mouse_word}\"} '#{?mouse_word,Type #[underscore]#{=/9/...:mouse_word},}' 'C-y' {copy-mode -q; send-keys -l -- \"#{q:mouse_word}\"} '#{?mouse_word,Copy #[underscore]#{=/9/...:mouse_word},}' 'c' {copy-mode -q; set-buffer -- \"#{q:mouse_word}\"} '#{?mouse_line,Copy Line,}' 'l' {copy-mode -q; set-buffer -- \"#{q:mouse_line}\"} '' '#{?mouse_hyperlink,Type #[underscore]#{=/9/...:mouse_hyperlink},}' 'C-h' {copy-mode -q; send-keys -l -- \"#{q:mouse_hyperlink}\"} '#{?mouse_hyperlink,Copy #[underscore]#{=/9/...:mouse_hyperlink},}' 'h' {copy-mode -q; set-buffer -- \"#{q:mouse_hyperlink}\"} '' '#{?#{#{pane_floating_flag}},Move,}' '' {display-menu -xL -yL -T '#[align=centre]Move'  'Centre' 'c' {move-pane -P centre} '' 'Top Left' '1' {move-pane -P top-left} 'Top Right' '2' {move-pane -P top-right} 'Bottom Left' '3' {move-pane -P bottom-left} 'Bottom Right' '4' {move-pane -P bottom-right} '' 'Top' 't' {move-pane -P top-centre} 'Bottom' 'b' {move-pane -P bottom-centre} 'Left' 'l' {move-pane -P centre-left} 'Right' 'r' {move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Move & Resize,}' '' {display-menu -xL -yL -T '#[align=centre]Move & Resize'  'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left} '' 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left} 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right} 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left} 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right} '' 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre} 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre} 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left} 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Tile,}' 't' { join-pane } '#{?#{!:#{pane_floating_flag}},Float,}' 'f' { break-pane -W } '#{?#{!:#{pane_floating_flag}},Horizontal Split,}' 'h' {split-window -h} '#{?#{!:#{pane_floating_flag}},Vertical Split,}' 'v' {split-window -v} '' '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Up,}' 'u' {swap-pane -U} '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Down,}' 'd' {swap-pane -D} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-pane} '' 'Kill' 'X' {kill-pane} 'Respawn' 'R' {respawn-pane -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} '#{?#{>:#{window_panes},1},,-}#{?window_zoomed_flag,Unzoom,Zoom}' 'z' {resize-pane -Z} }",
        c"bind -n MouseDown3Empty { display-menu -t= -xM -yM -T '#[align=centre]#{window_index}:#{window_name}'  'New Pane' 'p' {new-pane; join-pane} 'New Window' 'w' {new-window} }",
        c"bind -n M-MouseDown3Empty { display-menu -t= -xM -yM -T '#[align=centre]#{window_index}:#{window_name}'  'New Pane' 'p' {new-pane; join-pane} 'New Window' 'w' {new-window} }",
        c"bind -n MouseDown1ScrollbarUp { if -Ft= '#{pane_in_mode}' { send -X page-up } {copy-mode -u } }",
        c"bind -n MouseDown1ScrollbarDown { if -Ft= '#{pane_in_mode}' { send -X page-down } {copy-mode -d } }",
        c"bind -n MouseDrag1ScrollbarSlider { if -Ft= '#{pane_in_mode}' { send -X scroll-to-mouse } { copy-mode -S } }",
        c"bind -Tcopy-mode C-Space { send -X begin-selection }",
        c"bind -Tcopy-mode C-a { send -X start-of-line }",
        c"bind -Tcopy-mode C-c { send -X cancel }",
        c"bind -Tcopy-mode C-e { send -X end-of-line }",
        c"bind -Tcopy-mode C-f { send -X cursor-right }",
        c"bind -Tcopy-mode C-b { send -X cursor-left }",
        c"bind -Tcopy-mode C-g { send -X clear-selection }",
        c"bind -Tcopy-mode C-k { send -X copy-pipe-end-of-line-and-cancel }",
        c"bind -Tcopy-mode C-l { send -X recentre-top-bottom }",
        c"bind -Tcopy-mode M-l { send -X cursor-centre-horizontal }",
        c"bind -Tcopy-mode C-n { send -X cursor-down }",
        c"bind -Tcopy-mode C-p { send -X cursor-up }",
        c"bind -Tcopy-mode C-r { command-prompt -P -T search -ip'(search up)' -I'#{pane_search_string}' { send -X search-backward-incremental -- '%%' } }",
        c"bind -Tcopy-mode C-s { command-prompt -P -T search -ip'(search down)' -I'#{pane_search_string}' { send -X search-forward-incremental -- '%%' } }",
        c"bind -Tcopy-mode C-v { send -X page-down }",
        c"bind -Tcopy-mode C-w { send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode Escape { send -X cancel }",
        c"bind -Tcopy-mode C-[ { send -X cancel }",
        c"bind -Tcopy-mode Space { send -X page-down }",
        c"bind -Tcopy-mode , { send -X jump-reverse }",
        c"bind -Tcopy-mode \\; { send -X jump-again }",
        c"bind -Tcopy-mode F { command-prompt -P -1p'(jump backward)' { send -X jump-backward -- '%%' } }",
        c"bind -Tcopy-mode L { send -X line-numbers-toggle }",
        c"bind -Tcopy-mode N { send -X search-reverse }",
        c"bind -Tcopy-mode P { send -X toggle-position }",
        c"bind -Tcopy-mode R { send -X rectangle-toggle }",
        c"bind -Tcopy-mode T { command-prompt -P -1p'(jump to backward)' { send -X jump-to-backward -- '%%' } }",
        c"bind -Tcopy-mode X { send -X set-mark }",
        c"bind -Tcopy-mode f { command-prompt -P -1p'(jump forward)' { send -X jump-forward -- '%%' } }",
        c"bind -Tcopy-mode g { command-prompt -P -p'(goto line)' { send -X goto-line -- '%%' } }",
        c"bind -Tcopy-mode n { send -X search-again }",
        c"bind -Tcopy-mode q { send -X cancel }",
        c"bind -Tcopy-mode r { send -X refresh-now }",
        c"bind -Tcopy-mode t { command-prompt -P -1p'(jump to forward)' { send -X jump-to-forward -- '%%' } }",
        c"bind -Tcopy-mode Home { send -X start-of-line }",
        c"bind -Tcopy-mode End { send -X end-of-line }",
        c"bind -Tcopy-mode MouseDown1Pane select-pane",
        c"bind -Tcopy-mode MouseDrag1Pane { select-pane; send -X begin-selection }",
        c"bind -Tcopy-mode MouseDragEnd1Pane { send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode WheelUpPane { select-pane; send -N5 -X scroll-up }",
        c"bind -Tcopy-mode WheelDownPane { select-pane; send -N5 -X scroll-down }",
        c"bind -Tcopy-mode DoubleClick1Pane { select-pane; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode TripleClick1Pane { select-pane; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode NPage { send -X page-down }",
        c"bind -Tcopy-mode PPage { send -X page-up }",
        c"bind -Tcopy-mode Up { send -X cursor-up }",
        c"bind -Tcopy-mode Down { send -X cursor-down }",
        c"bind -Tcopy-mode Left { send -X cursor-left }",
        c"bind -Tcopy-mode Right { send -X cursor-right }",
        c"bind -Tcopy-mode M-1 { command-prompt -P -Np'(repeat)' -I1 { send -N '%%' } }",
        c"bind -Tcopy-mode M-2 { command-prompt -P -Np'(repeat)' -I2 { send -N '%%' } }",
        c"bind -Tcopy-mode M-3 { command-prompt -P -Np'(repeat)' -I3 { send -N '%%' } }",
        c"bind -Tcopy-mode M-4 { command-prompt -P -Np'(repeat)' -I4 { send -N '%%' } }",
        c"bind -Tcopy-mode M-5 { command-prompt -P -Np'(repeat)' -I5 { send -N '%%' } }",
        c"bind -Tcopy-mode M-6 { command-prompt -P -Np'(repeat)' -I6 { send -N '%%' } }",
        c"bind -Tcopy-mode M-7 { command-prompt -P -Np'(repeat)' -I7 { send -N '%%' } }",
        c"bind -Tcopy-mode M-8 { command-prompt -P -Np'(repeat)' -I8 { send -N '%%' } }",
        c"bind -Tcopy-mode M-9 { command-prompt -P -Np'(repeat)' -I9 { send -N '%%' } }",
        c"bind -Tcopy-mode M-< { send -X history-top }",
        c"bind -Tcopy-mode M-> { send -X history-bottom }",
        c"bind -Tcopy-mode M-R { send -X top-line }",
        c"bind -Tcopy-mode M-b { send -X previous-word }",
        c"bind -Tcopy-mode C-M-b { send -X previous-matching-bracket }",
        c"bind -Tcopy-mode M-f { send -X next-word-end }",
        c"bind -Tcopy-mode C-M-f { send -X next-matching-bracket }",
        c"bind -Tcopy-mode M-m { send -X back-to-indentation }",
        c"bind -Tcopy-mode M-r { send -X middle-line }",
        c"bind -Tcopy-mode M-v { send -X page-up }",
        c"bind -Tcopy-mode M-w { send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode M-x { send -X jump-to-mark }",
        c"bind -Tcopy-mode 'M-{' { send -X previous-paragraph }",
        c"bind -Tcopy-mode 'M-}' { send -X next-paragraph }",
        c"bind -Tcopy-mode M-Up { send -X halfpage-up }",
        c"bind -Tcopy-mode M-Down { send -X halfpage-down }",
        c"bind -Tcopy-mode C-Up { send -X scroll-up }",
        c"bind -Tcopy-mode C-Down { send -X scroll-down }",
        c"bind -Tcopy-mode M-C-Up { send -X previous-prompt }",
        c"bind -Tcopy-mode M-C-Down { send -X next-prompt }",
        c"bind -Tcopy-mode-vi '#' { send -FX search-backward -- '#{copy_cursor_word}' }",
        c"bind -Tcopy-mode-vi * { send -FX search-forward -- '#{copy_cursor_word}' }",
        c"bind -Tcopy-mode-vi C-c { send -X cancel }",
        c"bind -Tcopy-mode-vi C-d { send -X halfpage-down }",
        c"bind -Tcopy-mode-vi C-e { send -X scroll-down }",
        c"bind -Tcopy-mode-vi C-b { send -X page-up }",
        c"bind -Tcopy-mode-vi C-f { send -X page-down }",
        c"bind -Tcopy-mode-vi C-h { send -X cursor-left }",
        c"bind -Tcopy-mode-vi C-j { send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode-vi Enter { send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode-vi C-u { send -X halfpage-up }",
        c"bind -Tcopy-mode-vi C-v { send -X rectangle-toggle }",
        c"bind -Tcopy-mode-vi C-y { send -X scroll-up }",
        c"bind -Tcopy-mode-vi Escape { send -X clear-selection }",
        c"bind -Tcopy-mode-vi C-[ { send -X clear-selection }",
        c"bind -Tcopy-mode-vi Space { send -X begin-selection }",
        c"bind -Tcopy-mode-vi '$' { send -X end-of-line }",
        c"bind -Tcopy-mode-vi , { send -X jump-reverse }",
        c"bind -Tcopy-mode-vi / { command-prompt -P -T search -p'(search down)' { send -X search-forward -- '%%' } }",
        c"bind -Tcopy-mode-vi 0 { send -X start-of-line }",
        c"bind -Tcopy-mode-vi 1 { command-prompt -P -Np'(repeat)' -I1 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi 2 { command-prompt -P -Np'(repeat)' -I2 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi 3 { command-prompt -P -Np'(repeat)' -I3 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi 4 { command-prompt -P -Np'(repeat)' -I4 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi 5 { command-prompt -P -Np'(repeat)' -I5 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi 6 { command-prompt -P -Np'(repeat)' -I6 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi 7 { command-prompt -P -Np'(repeat)' -I7 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi 8 { command-prompt -P -Np'(repeat)' -I8 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi 9 { command-prompt -P -Np'(repeat)' -I9 { send -N '%%' } }",
        c"bind -Tcopy-mode-vi : { command-prompt -P -p'(goto line)' { send -X goto-line -- '%%' } }",
        c"bind -Tcopy-mode-vi \\; { send -X jump-again }",
        c"bind -Tcopy-mode-vi ? { command-prompt -P -T search -p'(search up)' { send -X search-backward -- '%%' } }",
        c"bind -Tcopy-mode-vi A { send -X append-selection-and-cancel }",
        c"bind -Tcopy-mode-vi B { send -X previous-space }",
        c"bind -Tcopy-mode-vi D { send -X copy-pipe-end-of-line-and-cancel }",
        c"bind -Tcopy-mode-vi E { send -X next-space-end }",
        c"bind -Tcopy-mode-vi F { command-prompt -P -1p'(jump backward)' { send -X jump-backward -- '%%' } }",
        c"bind -Tcopy-mode-vi G { send -X history-bottom }",
        c"bind -Tcopy-mode-vi H { send -X top-line }",
        c"bind -Tcopy-mode-vi J { send -X scroll-down }",
        c"bind -Tcopy-mode-vi K { send -X scroll-up }",
        c"bind -Tcopy-mode-vi L { send -X bottom-line }",
        c"bind -Tcopy-mode-vi M { send -X middle-line }",
        c"bind -Tcopy-mode-vi N { send -X search-reverse }",
        c"bind -Tcopy-mode-vi P { send -X toggle-position }",
        c"bind -Tcopy-mode-vi T { command-prompt -P -1p'(jump to backward)' { send -X jump-to-backward -- '%%' } }",
        c"bind -Tcopy-mode-vi V { send -X select-line }",
        c"bind -Tcopy-mode-vi W { send -X next-space }",
        c"bind -Tcopy-mode-vi X { send -X set-mark }",
        c"bind -Tcopy-mode-vi ^ { send -X back-to-indentation }",
        c"bind -Tcopy-mode-vi b { send -X previous-word }",
        c"bind -Tcopy-mode-vi e { send -X next-word-end }",
        c"bind -Tcopy-mode-vi f { command-prompt -P -1p'(jump forward)' { send -X jump-forward -- '%%' } }",
        c"bind -Tcopy-mode-vi g { send -X history-top }",
        c"bind -Tcopy-mode-vi h { send -X cursor-left }",
        c"bind -Tcopy-mode-vi j { send -X cursor-down }",
        c"bind -Tcopy-mode-vi k { send -X cursor-up }",
        c"bind -Tcopy-mode-vi z { send -X scroll-middle }",
        c"bind -Tcopy-mode-vi l { send -X cursor-right }",
        c"bind -Tcopy-mode-vi n { send -X search-again }",
        c"bind -Tcopy-mode-vi o { send -X other-end }",
        c"bind -Tcopy-mode-vi q { send -X cancel }",
        c"bind -Tcopy-mode-vi r { send -X refresh-now }",
        c"bind -Tcopy-mode-vi t { command-prompt -P -1p'(jump to forward)' { send -X jump-to-forward -- '%%' } }",
        c"bind -Tcopy-mode-vi v { send -X rectangle-toggle }",
        c"bind -Tcopy-mode-vi w { send -X next-word }",
        c"bind -Tcopy-mode-vi '{' { send -X previous-paragraph }",
        c"bind -Tcopy-mode-vi '}' { send -X next-paragraph }",
        c"bind -Tcopy-mode-vi % { send -X next-matching-bracket }",
        c"bind -Tcopy-mode-vi Home { send -X start-of-line }",
        c"bind -Tcopy-mode-vi End { send -X end-of-line }",
        c"bind -Tcopy-mode-vi MouseDown1Pane { select-pane }",
        c"bind -Tcopy-mode-vi MouseDrag1Pane { select-pane; send -X begin-selection }",
        c"bind -Tcopy-mode-vi MouseDragEnd1Pane { send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode-vi WheelUpPane { select-pane; send -N5 -X scroll-up }",
        c"bind -Tcopy-mode-vi WheelDownPane { select-pane; send -N5 -X scroll-down }",
        c"bind -Tcopy-mode-vi DoubleClick1Pane { select-pane; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode-vi TripleClick1Pane { select-pane; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel }",
        c"bind -Tcopy-mode-vi BSpace { send -X cursor-left }",
        c"bind -Tcopy-mode-vi NPage { send -X page-down }",
        c"bind -Tcopy-mode-vi PPage { send -X page-up }",
        c"bind -Tcopy-mode-vi Up { send -X cursor-up }",
        c"bind -Tcopy-mode-vi Down { send -X cursor-down }",
        c"bind -Tcopy-mode-vi Left { send -X cursor-left }",
        c"bind -Tcopy-mode-vi Right { send -X cursor-right }",
        c"bind -Tcopy-mode-vi M-x { send -X jump-to-mark }",
        c"bind -Tcopy-mode-vi C-Up { send -X scroll-up }",
        c"bind -Tcopy-mode-vi C-Down { send -X scroll-down }",
    ];
    for binding in DEFAULT_BINDINGS {
        let list = match cmd_parse_from_string(binding.as_ptr(), ptr::null_mut()) {
            Ok(list) => list,
            Err(error) => {
                crate::log_debug!(
                    "{}",
                    LogBytes(
                        error
                            .message()
                            .to_bytes()
                    )
                );
                crate::fatalx!("bad default key: {}", LogBytes(binding.to_bytes()));
            }
        };
        cmdq_append(ptr::null_mut(), cmdq_get_command(Rc::as_ptr(&list).cast_mut(), ptr::null_mut()));
    }
    cmdq_append(
        ptr::null_mut(),
        cmdq_get_callback1(c"key_bindings_init_done".as_ptr(), |_, _| {
            for table in key_tables().values() {
                (*table.as_ptr()).save_defaults();
            }
            Ok(CmdFlow::Normal)
        }),
    );
}
unsafe fn key_bindings_read_only(
    item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
    Err(CmdError)
}
/// Queues `binding`'s commands for `client`, after `item` when there is one.
/// A read-only client gets an error instead, unless every command is allowed
/// for read-only clients. Returns the last item queued.
pub unsafe fn key_bindings_dispatch(
    binding: *mut KeyBinding,
    item: *mut cmdq_item,
    client: *mut client,
    event: *mut key_event,
    target: *const cmd_find_state,
) -> *mut cmdq_item {
    let allowed = client.is_null()
        || (*client).flags & CLIENT_READONLY == 0
        || (*binding)
            .command_list
            .all_have(CmdEntryFlags::READ_ONLY);
    let queued = if allowed {
        let state_flags = if (*binding).repeat {
            QueueStateFlags::REPEAT
        } else {
            QueueStateFlags::empty()
        };
        let state = cmdq_new_state(target, event, state_flags);
        let commands = cmdq_get_command((*binding).command_list(), state);
        cmdq_free_state(state);
        commands
    } else {
        cmdq_get_callback1(c"key_bindings_read_only".as_ptr(), |item, io| key_bindings_read_only(item, io))
    };
    if item.is_null() {
        cmdq_append(client, queued)
    } else {
        cmdq_insert_after(item, queued)
    }
}
/// Whether any of the `count` bindings in `list` repeats.
pub unsafe fn key_bindings_has_repeat(list: *mut *mut KeyBinding, count: u32) -> bool {
    (0..count as usize).any(|index| (**list.add(index)).repeat)
}

#[cfg(test)]
mod tests {
    //! Key tables against the global table list. Each test uses its own table
    //! names and removes what it made, and the tests run one at a time because
    //! they share that list.

    use super::*;
    use crate::config::key_string::KeyModifiers;
    use std::sync::{Mutex, MutexGuard};

    static TABLE_LIST: Mutex<()> = Mutex::new(());

    fn table_list_guard() -> MutexGuard<'static, ()> {
        TABLE_LIST
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Binds `key` to a new empty command list and returns the test's own
    /// share of that list, so the list outlives the binding and its count
    /// shows whether the binding gave its share back.
    unsafe fn bind(table: &CStr, key: Key, note: Option<&CStr>, repeat: bool) -> Rc<CmdList> {
        let list = Rc::new(CmdList::new());
        key_bindings_add(
            table.as_ptr(),
            key,
            note.map_or(ptr::null(), CStr::as_ptr),
            repeat,
            Rc::into_raw(Rc::clone(&list)).cast_mut(),
        );
        list
    }

    unsafe fn table(name: &CStr) -> *mut KeyTable {
        KeyTable::lookup(name.to_bytes(), false)
    }

    /// Listed table names that start with `prefix`, in list order.
    unsafe fn listed_tables(prefix: &[u8]) -> Vec<Vec<u8>> {
        let mut names = Vec::new();
        let mut table = key_bindings_first_table();
        while !table.is_null() {
            let name = (*table).name_bytes();
            if name.starts_with(prefix) {
                names.push(name.to_vec());
            }
            table = key_bindings_next_table(table);
        }
        names
    }

    unsafe fn bound_keys(table: *mut KeyTable) -> Vec<Key> {
        let mut keys = Vec::new();
        let mut binding = key_bindings_first(table);
        while !binding.is_null() {
            keys.push((*binding).key());
            binding = key_bindings_next(table, binding);
        }
        keys
    }

    #[test]
    fn add_lookup_replace_and_remove() {
        let _guard = table_list_guard();
        unsafe {
            let name = c"kbt-lookup";
            let key = Key::from_char('a') | KeyModifiers::CTRL;
            let first = bind(name, key | KeyModifiers::SENT, Some(c"first note"), true);

            let table = table(name);
            assert!(!table.is_null(), "adding a binding creates its table");
            assert!(
                key_bindings_get(table, key | KeyModifiers::SENT).is_null(),
                "bindings are stored without flag bits"
            );
            let binding = key_bindings_get(table, key);
            assert!(!binding.is_null());
            assert_eq!((*binding).key(), key);
            assert_eq!(
                (*binding)
                    .command_list()
                    .cast_const(),
                Rc::as_ptr(&first)
            );
            assert_eq!((*binding).note_bytes(), Some(BStr::new(b"first note")));
            assert_eq!((*binding).table_name_bytes(), BStr::new(name.to_bytes()));
            assert!((*binding).repeat());
            assert_eq!(Rc::strong_count(&first), 2);

            // No commands: only the note and repeat flag change.
            key_bindings_add(name.as_ptr(), key, c"second note".as_ptr(), false, ptr::null_mut());
            assert_eq!(key_bindings_get(table, key), binding);
            assert_eq!((*binding).note_bytes(), Some(BStr::new(b"second note")));
            assert!((*binding).repeat());
            assert_eq!(
                (*binding)
                    .command_list()
                    .cast_const(),
                Rc::as_ptr(&first)
            );

            let second = bind(name, key, None, false);
            assert_eq!(Rc::strong_count(&first), 1, "the replaced binding gave its list back");
            let binding = key_bindings_get(table, key);
            assert_eq!(
                (*binding)
                    .command_list()
                    .cast_const(),
                Rc::as_ptr(&second)
            );
            assert_eq!((*binding).note_bytes(), None);
            assert!(!(*binding).repeat());

            key_bindings_remove(name.as_ptr(), key | KeyModifiers::SENT);
            assert_eq!(Rc::strong_count(&second), 1, "the removed binding gave its list back");
            assert!(self::table(name).is_null(), "a table left with no bindings and no defaults is dropped");
        }
    }

    #[test]
    fn tables_list_in_strcmp_order() {
        let _guard = table_list_guard();
        unsafe {
            let names: [&CStr; 5] =
                [c"kbt-order-b", c"kbt-order-\xc3", c"kbt-order-B", c"kbt-order-ab", c"kbt-order-a"];
            let lists: Vec<_> = names
                .iter()
                .map(|name| bind(name, Key::from_char('x'), None, false))
                .collect();

            // Unsigned byte order: upper case before lower, a prefix before its
            // extensions, and bytes above 0x7f last.
            let expected: Vec<Vec<u8>> =
                [&b"kbt-order-B"[..], b"kbt-order-a", b"kbt-order-ab", b"kbt-order-b", b"kbt-order-\xc3"]
                    .iter()
                    .map(|name| name.to_vec())
                    .collect();
            assert_eq!(listed_tables(b"kbt-order-"), expected);

            for (name, list) in names
                .iter()
                .zip(lists)
            {
                key_bindings_remove_table(name.as_ptr());
                assert_eq!(Rc::strong_count(&list), 1);
            }
            assert!(listed_tables(b"kbt-order-").is_empty());
        }
    }

    #[test]
    fn bindings_iterate_by_whole_key_code() {
        let _guard = table_list_guard();
        unsafe {
            let name = c"kbt-keys";
            let keys = [
                Key::MOUSEDOWN1_PANE,
                Key::from_char('a') | KeyModifiers::META,
                Key::UP,
                Key::from_char('b'),
                Key::from_char('a') | KeyModifiers::CTRL,
                Key::WHEELUP_PANE,
                Key::from_char('a'),
                Key::UP | KeyModifiers::SHIFT,
            ];
            let lists: Vec<_> = keys
                .iter()
                .map(|key| bind(name, *key, None, false))
                .collect();

            // C compared the whole key code, so modifiers sort above every
            // unmodified key and mouse keys sit between by their type bits.
            let mut expected = keys.to_vec();
            expected.sort_by_key(|key| u64::from(*key));
            assert_eq!(bound_keys(table(name)), expected);
            assert_eq!(
                expected
                    .first()
                    .copied(),
                Some(Key::from_char('a')),
                "plain keys come first"
            );
            assert_eq!(
                expected
                    .last()
                    .copied(),
                Some(Key::UP | KeyModifiers::SHIFT),
                "the highest modifier bit sorts last"
            );

            key_bindings_remove_table(name.as_ptr());
            for list in lists {
                assert_eq!(Rc::strong_count(&list), 1);
            }
        }
    }

    #[test]
    fn reset_returns_bindings_to_their_defaults() {
        let _guard = table_list_guard();
        unsafe {
            let name = c"kbt-reset";
            let kept = Key::from_char('k');
            let changed = Key::from_char('c');
            let added = Key::from_char('n');
            let kept_list = bind(name, kept, Some(c"kept"), true);
            let default_list = bind(name, changed, Some(c"default"), false);
            let table = table(name);
            (*table).save_defaults();
            assert_eq!(Rc::strong_count(&default_list), 3, "the default shares the list");

            let user_list = bind(name, changed, None, true);
            let added_list = bind(name, added, None, false);
            let binding = key_bindings_get(table, changed);

            key_bindings_reset(name.as_ptr(), changed);
            assert_eq!(key_bindings_get(table, changed), binding, "reset keeps the address");
            assert_eq!(
                (*binding)
                    .command_list()
                    .cast_const(),
                Rc::as_ptr(&default_list)
            );
            assert_eq!((*binding).note_bytes(), Some(BStr::new(b"default")));
            assert!(!(*binding).repeat());
            assert_eq!(Rc::strong_count(&user_list), 1);
            assert_eq!(Rc::strong_count(&default_list), 3);

            key_bindings_reset(name.as_ptr(), added);
            assert!(key_bindings_get(table, added).is_null(), "no default: reset unbinds");
            assert_eq!(Rc::strong_count(&added_list), 1);

            key_bindings_remove(name.as_ptr(), kept);
            key_bindings_remove(name.as_ptr(), changed);
            assert_eq!(bound_keys(table), Vec::<Key>::new());
            assert_eq!(self::table(name), table, "defaults keep the table listed");

            key_bindings_reset_table(name.as_ptr());
            assert_eq!(bound_keys(table), Vec::<Key>::new(), "resetting a table only resets keys still bound");
            let rebound_list = bind(name, kept, None, false);
            key_bindings_reset_table(name.as_ptr());
            let binding = key_bindings_get(table, kept);
            assert_eq!(
                (*binding)
                    .command_list()
                    .cast_const(),
                Rc::as_ptr(&kept_list)
            );
            assert_eq!((*binding).note_bytes(), Some(BStr::new(b"kept")));
            assert!((*binding).repeat());

            key_bindings_remove_table(name.as_ptr());
            for list in [kept_list, default_list, user_list, added_list, rebound_list] {
                assert_eq!(Rc::strong_count(&list), 1);
            }
        }
    }

    /// `%#llx` left zero without the `0x` prefix.
    #[test]
    fn log_key_codes_as_c_alternate_hex() {
        assert_eq!(AlternateHex(0).to_string(), "0");
        assert_eq!(AlternateHex(0x61).to_string(), "0x61");
        assert_eq!(AlternateHex(u64::MAX).to_string(), "0xffffffffffffffff");
    }

    #[test]
    fn has_repeat_looks_at_every_binding() {
        let _guard = table_list_guard();
        unsafe {
            let name = c"kbt-has-repeat";
            let lists =
                [bind(name, Key::from_char('a'), None, false), bind(name, Key::from_char('b'), None, true)];
            let table = table(name);
            let mut bindings =
                [key_bindings_get(table, Key::from_char('a')), key_bindings_get(table, Key::from_char('b'))];
            assert!(!key_bindings_has_repeat(bindings.as_mut_ptr(), 1));
            assert!(key_bindings_has_repeat(bindings.as_mut_ptr(), 2));
            assert!(!key_bindings_has_repeat(ptr::null_mut(), 0));

            key_bindings_remove_table(name.as_ptr());
            for list in lists {
                assert_eq!(Rc::strong_count(&list), 1);
            }
        }
    }

    #[test]
    fn reset_table_without_defaults_removes_it() {
        let _guard = table_list_guard();
        unsafe {
            let name = c"kbt-reset-empty";
            let list = bind(name, Key::from_char('z'), None, false);
            key_bindings_reset_table(name.as_ptr());
            assert!(table(name).is_null());
            assert_eq!(Rc::strong_count(&list), 1);
        }
    }

    #[test]
    fn referenced_table_outlives_its_removal() {
        let _guard = table_list_guard();
        unsafe {
            let name = c"kbt-refs";
            let created = KeyTable::lookup(name.to_bytes(), true);
            assert_eq!((*created).references, 1, "the list's own reference");
            assert!((*created).is_empty());
            assert_eq!(KeyTable::lookup(name.to_bytes(), true), created);

            let list = bind(name, Key::from_char('r'), None, false);
            (*created).add_reference();
            key_bindings_remove_table(name.as_ptr());
            assert!(table(name).is_null(), "the table left the list");
            assert_eq!((*created).references, 1);
            assert!(!key_bindings_get(created, Key::from_char('r')).is_null(), "a user still sees the bindings");
            assert_eq!(Rc::strong_count(&list), 2);

            let recreated = KeyTable::lookup(name.to_bytes(), true);
            assert!(recreated != created, "the name is free for a new table");

            key_bindings_unref_table(created);
            assert_eq!(Rc::strong_count(&list), 1, "the last reference freed the bindings");
            key_bindings_remove_table(name.as_ptr());
            assert!(table(name).is_null());
        }
    }

    #[test]
    fn byte_table_and_binding_accessors_preserve_raw_names() {
        let _guard = table_list_guard();
        unsafe {
            let full_name = b"kbt-bytes-\xff\0ignored";
            let visible_name = b"kbt-bytes-\xff";
            assert!(KeyTable::lookup(b"", false).is_null());
            assert!(KeyTable::lookup(b"kbt-bytes-missing", false).is_null());

            let table = KeyTable::lookup(full_name, true);
            assert_eq!((*table).name_bytes(), BStr::new(visible_name));
            assert_eq!(KeyTable::lookup(visible_name, false), table);

            let name = c"kbt-bytes-\xff";
            let list = bind(name, Key::from_char('b'), Some(c"note-\xfe"), false);
            let binding = key_bindings_get(table, Key::from_char('b'));
            assert_eq!((*binding).note_bytes(), Some(BStr::new(b"note-\xfe")));
            assert_eq!((*binding).table_name_bytes(), BStr::new(visible_name));

            (*binding).set_note_bytes(Some(b"visible\0hidden"));
            assert_eq!((*binding).note_bytes(), Some(BStr::new(b"visible")));
            (*binding).set_note_bytes(None);
            assert_eq!((*binding).note_bytes(), None);

            key_bindings_remove_table(name.as_ptr());
            assert_eq!(Rc::strong_count(&list), 1);
        }
    }
}
