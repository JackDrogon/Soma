use crate::app::core::CoreState;
use crate::app::log::LogBytes;
pub use crate::app::server_client::KeyEvent;
use crate::app::server_client::server_client_set_key_table;
use crate::command::cmd::{CmdEntryFlags, CmdError, CmdFlow, CmdList, CmdResult};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::{QueueItemBatch, QueueItemId, QueueState, QueueStateFlags, cmdq_get_command};
pub use crate::config::key_string::Key;
use crate::platform::bytes::c_string_bytes;
use crate::terminal::utf8::Utf8State;
use bstr::{BStr, BString};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::fmt;
use std::rc::Rc;

pub use crate::platform::libc_bindings::timeval;
/// Every named key table owned by one role root.
pub(crate) struct KeyBindings {
    tables: RefCell<BTreeMap<BString, Rc<KeyTable>>>,
}

impl KeyBindings {
    pub(crate) fn new() -> Self {
        Self {
            tables: RefCell::new(BTreeMap::new()),
        }
    }

    fn lookup(&self, name: &[u8], create: bool) -> Option<Rc<KeyTable>> {
        let name = c_string_bytes(name);
        if let Some(table) = self
            .tables
            .borrow()
            .get(name)
        {
            return Some(Rc::clone(table));
        }
        if !create {
            return None;
        }

        let table = Rc::new(KeyTable::new(name));
        self.tables
            .borrow_mut()
            .insert(BString::from(name), Rc::clone(&table));
        Some(table)
    }

    fn remove(&self, name: &[u8]) -> Option<Rc<KeyTable>> {
        self.tables
            .borrow_mut()
            .remove(name)
    }

    fn snapshot(&self) -> Vec<KeyTableRef> {
        self.tables
            .borrow()
            .values()
            .map(|table| KeyTableRef {
                table: Rc::clone(table),
            })
            .collect()
    }
}

/// One named key table: its current bindings and the snapshot of the built-in
/// bindings that a reset returns to.
///
/// Tables live in `Rc` allocations so their addresses stay stable. Clients and
/// in-flight dispatches retain a [`KeyTableRef`], so a table may outlive its
/// removal from the name map.
pub struct KeyTable {
    name: BString,
    /// When a client last switched to this table; `prefix-timeout` counts from
    /// it. Stays a `timeval` while client activity times are `timeval`.
    activity_time: Cell<timeval>,
    /// Keyed by the whole key code, the order C's tree compared bindings in.
    /// Boxed so a binding keeps its address while the map changes.
    bindings: RefCell<BTreeMap<Key, Box<KeyBinding>>>,
    default_bindings: RefCell<BTreeMap<Key, Box<KeyBinding>>>,
}

impl KeyTable {
    fn new(name: &[u8]) -> Self {
        KeyTable {
            name: BString::from(name),
            activity_time: Cell::new(timeval {
                tv_sec: 0,
                tv_usec: 0,
            }),
            bindings: RefCell::new(BTreeMap::new()),
            default_bindings: RefCell::new(BTreeMap::new()),
        }
    }

    /// The table name as raw bytes.
    #[inline]
    #[must_use]
    pub fn name(&self) -> &BStr {
        self.name
            .as_ref()
    }

    #[inline]
    #[must_use]
    pub fn activity_time(&self) -> timeval {
        self.activity_time
            .get()
    }

    #[inline]
    pub fn set_activity_time(&self, activity_time: timeval) {
        self.activity_time
            .set(activity_time);
    }

    fn is_empty(&self) -> bool {
        self.bindings
            .borrow()
            .is_empty()
            && self
                .default_bindings
                .borrow()
                .is_empty()
    }

    /// Records the current bindings as the defaults a reset returns to. A key
    /// that already has a default keeps it, as C's tree insert did.
    fn save_defaults(&self) {
        let bindings = self
            .bindings
            .borrow();
        let mut default_bindings = self
            .default_bindings
            .borrow_mut();
        for (key, binding) in bindings.iter() {
            default_bindings
                .entry(*key)
                .or_insert_with(|| binding.clone());
        }
    }

    /// Finds the current binding for `key` while preserving its stable address.
    #[cfg(test)]
    pub fn binding(&self, key: Key) -> *mut KeyBinding {
        binding_pointer(
            self.bindings
                .borrow_mut()
                .get_mut(&key),
        )
    }

    /// Clones the current binding so no table borrow or binding pointer crosses a callback.
    pub fn binding_cloned(&self, key: Key) -> Option<KeyBinding> {
        self.bindings
            .borrow()
            .get(&key)
            .map(|binding| (**binding).clone())
    }

    /// Clones the current bindings in whole-key order for callback-safe traversal.
    pub fn bindings(&self) -> Vec<KeyBinding> {
        self.bindings
            .borrow()
            .values()
            .map(|binding| (**binding).clone())
            .collect()
    }

    /// Clones the saved default binding for `key`, if the key has one.
    pub fn default_binding_cloned(&self, key: Key) -> Option<KeyBinding> {
        self.default_bindings
            .borrow()
            .get(&key)
            .map(|binding| (**binding).clone())
    }
}

/// One counted use of a key table, including a table no longer in the name map.
#[derive(Clone)]
pub struct KeyTableRef {
    table: Rc<KeyTable>,
}

impl KeyTableRef {
    /// Looks up a table and retains one counted use when it exists.
    pub fn lookup(core: &CoreState, name: &[u8], create: bool) -> Option<Self> {
        core.with_key_bindings(|bindings| {
            bindings
                .lookup(name, create)
                .map(|table| Self {
                    table,
                })
        })
    }

    /// Retains every listed table in name order for a stable traversal.
    pub fn all(core: &CoreState) -> Vec<Self> {
        core.with_key_bindings(KeyBindings::snapshot)
    }

    #[inline]
    #[must_use]
    pub fn table(&self) -> &KeyTable {
        &self.table
    }

    #[inline]
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.table, &other.table)
    }

    /// The table's address, which tests use to check identity across lookups.
    #[cfg(test)]
    pub fn as_ptr(&self) -> *mut KeyTable {
        Rc::as_ptr(&self.table).cast_mut()
    }
}

/// One key bound to a command list in a table. A clone shares the list.
#[derive(Clone)]
pub struct KeyBinding {
    /// Never has flag bits; the table's map is keyed by it.
    key: Key,
    /// Shared with queued commands, which keep running after a rebind.
    command_list: Rc<CmdList>,
    note: Option<BString>,
    /// The table the binding is in, shown and sorted on by `list-keys`.
    table_name: BString,
    /// The key can be pressed again without the prefix within `repeat-time`.
    repeat: bool,
}

impl KeyBinding {
    #[inline]
    #[must_use]
    pub fn key(&self) -> Key {
        self.key
    }

    /// The shared command list.
    #[inline]
    #[must_use]
    pub fn command_list(&self) -> &Rc<CmdList> {
        &self.command_list
    }

    /// The optional binding note as raw bytes.
    #[inline]
    #[must_use]
    pub fn note(&self) -> Option<&BStr> {
        self.note
            .as_ref()
            .map(|note| BStr::new(note.as_slice()))
    }

    /// Replaces the note with raw bytes, ending it at the first NUL.
    pub fn set_note(&mut self, note: Option<&[u8]>) {
        self.note = note.map(|note| BString::from(c_string_bytes(note)));
    }

    /// The containing table name as raw bytes.
    #[inline]
    #[must_use]
    pub fn table_name(&self) -> &BStr {
        self.table_name
            .as_ref()
    }

    #[inline]
    #[must_use]
    pub fn repeat(&self) -> bool {
        self.repeat
    }
}

/// The address callers hold a looked-up binding by; null when there is none.
#[cfg(test)]
fn binding_pointer(binding: Option<&mut Box<KeyBinding>>) -> *mut KeyBinding {
    use std::ptr;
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

/// Binds `key` in table `name` to `command_list`. Without commands only the
/// note and repeat flag of an existing binding change.
impl KeyBindings {
    pub(crate) fn add(
        &self,
        utf8: &Utf8State,
        name: &[u8],
        key: Key,
        note: Option<&[u8]>,
        repeat: bool,
        command_list: Option<Rc<CmdList>>,
    ) {
        let table = self
            .lookup(name, true)
            .expect("created key table should exist");
        let table = table.as_ref();
        let key = key.without_flags();
        let Some(command_list) = command_list else {
            if let Some(existing) = table
                .bindings
                .borrow_mut()
                .get_mut(&key)
            {
                if note.is_some() {
                    existing.set_note(note);
                }
                // The flag is only ever added here, never cleared.
                if repeat {
                    existing.repeat = true;
                }
            }
            return;
        };

        let commands = command_list.print(0);
        let binding = KeyBinding {
            key,
            command_list,
            note: note.map(|note| BString::from(c_string_bytes(note))),
            table_name: table
                .name
                .clone(),
            repeat,
        };
        // A binding already on the key is replaced and dropped, releasing its commands.
        table
            .bindings
            .borrow_mut()
            .insert(key, Box::new(binding));
        crate::log_debug!(
            "key_bindings_add: {} {} = {}",
            AlternateHex(u64::from(key)),
            LogBytes::new(&key.name(utf8, true)),
            LogBytes::new(&commands),
        );
    }
    /// Unbinds a key, removing its table when no bindings or defaults remain.
    pub(crate) fn remove_binding(&self, utf8: &Utf8State, name: &[u8], key: Key) {
        let Some(table) = self.lookup(name, false) else {
            return;
        };
        let table = table.as_ref();
        let key = key.without_flags();
        let Some(binding) = table
            .bindings
            .borrow_mut()
            .remove(&key)
        else {
            return;
        };
        crate::log_debug!(
            "key_bindings_remove: {} {}",
            AlternateHex(u64::from(key)),
            LogBytes::new(&key.name(utf8, true)),
        );
        drop(binding);
        // A table with nothing left, not even defaults, leaves the list.
        if table.is_empty() {
            let _ = self.remove(table.name());
        }
    }
    /// Returns the binding on `key` to its default, or unbinds a key that has none.
    pub(crate) fn reset_binding(&self, utf8: &Utf8State, name: &[u8], key: Key) {
        let Some(table) = self.lookup(name, false) else {
            return;
        };
        let table = table.as_ref();
        let key = key.without_flags();
        if !table
            .bindings
            .borrow()
            .contains_key(&key)
        {
            return;
        }
        let default = table
            .default_bindings
            .borrow()
            .get(&key)
            .map(|binding| (**binding).clone());
        let Some(default) = default else {
            self.remove_binding(utf8, name, key);
            return;
        };
        // Assigning in place keeps the binding's address, which callers may hold.
        **table
            .bindings
            .borrow_mut()
            .get_mut(&key)
            .expect("binding was checked above") = default;
    }
}
/// Takes table `name` off the list; clients using it go back to their default
/// table.
pub fn key_bindings_remove_table(core: &CoreState, name: &[u8]) {
    let Some(table) = core.with_key_bindings(|bindings| bindings.remove(name)) else {
        return;
    };
    let table = KeyTableRef {
        table,
    };
    let clients = core.with_registry(|registry| registry.client_keys());
    for key in clients {
        let uses_table = core.with_registry(|registry| {
            registry
                .client(key)
                .and_then(|client| client.key_table_ref())
                .is_some_and(|client_table| client_table.ptr_eq(&table))
        });
        if uses_table {
            server_client_set_key_table(core, key, None);
        }
    }
}
/// Queues the built-in bindings, then records them as the defaults a reset
/// returns to once they have run.
pub fn key_bindings_init(core: &crate::app::core::CoreState) {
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
        let list = match CmdList::parse(core, binding.to_bytes(), None) {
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
        core.command_queues()
            .append(None, cmdq_get_command(list, None));
    }
    core.command_queues()
        .append(
            None,
            QueueItemBatch::callback(b"key_bindings_init_done", |_, io| {
                let tables = io
                    .core()
                    .with_key_bindings(KeyBindings::snapshot);
                for table in tables {
                    table
                        .table()
                        .save_defaults();
                }
                Ok(CmdFlow::Normal)
            }),
        );
}
fn key_bindings_read_only(item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    io.core()
        .command_queues()
        .item(item)
        .error_fmt(|message| message.bytes(b"client is read-only"));
    Err(CmdError)
}
/// Queues `binding`'s commands for `client`, after `item` when there is one.
/// A read-only client gets an error instead, unless every command is allowed
/// for read-only clients. Returns the last item queued.
pub(crate) fn key_bindings_dispatch(
    core: &crate::app::core::CoreState,
    binding: &KeyBinding,
    insert_after: Option<QueueItemId>,
    client: Option<crate::mux::model::ClientKey>,
    event: Option<&KeyEvent>,
    target: Option<&FindState>,
) -> QueueItemId {
    let read_only = core.with_registry(|registry| {
        client
            .and_then(|client| registry.client(client))
            .is_some_and(|client| {
                client
                    .flags
                    .contains(crate::app::server_client::ClientFlags::READ_ONLY)
            })
    });
    let allowed = !read_only
        || binding
            .command_list
            .all_have(CmdEntryFlags::READ_ONLY);
    let queued = if allowed {
        let state_flags = if binding.repeat {
            QueueStateFlags::REPEAT
        } else {
            QueueStateFlags::empty()
        };
        let state = Rc::new(QueueState::new(core, target, event, state_flags));
        cmdq_get_command(Rc::clone(binding.command_list()), Some(state))
    } else {
        QueueItemBatch::callback(b"key_bindings_read_only", key_bindings_read_only)
    };
    match insert_after {
        Some(item) => core
            .command_queues()
            .insert_after(item, queued),
        None => core
            .command_queues()
            .append(client, queued),
    }
}
#[cfg(test)]
mod tests {
    //! Key tables against a fresh role root for each test.

    use super::*;
    use crate::config::key_string::KeyModifiers;

    mod retained_tables {
        use super::*;

        /// Given a byte-named table, when removed and recreated, then a retained snapshot keeps its bindings.
        #[test]
        fn recreation_does_not_change_a_retained_byte_table() {
            // Given
            let core = crate::app::core::test_core();
            let name = b"retained-\xff\0ignored";
            let key = Key::from_char('r');
            let commands = Rc::new(CmdList::new(&core));
            core.key_bindings()
                .add(core.utf8(), name, key, Some(b"note-\xfe"), true, Some(commands));
            let retained = KeyTableRef::lookup(&core, name, false).expect("bound table exists");

            // When
            key_bindings_remove_table(&core, b"retained-\xff");
            let recreated = KeyTableRef::lookup(&core, name, true).expect("recreated table exists");

            // Then
            assert!(!retained.ptr_eq(&recreated), "recreation must allocate a distinct table");
            let binding = retained
                .table()
                .binding_cloned(key)
                .expect("retained binding exists");
            assert_eq!(binding.note(), Some(BStr::new(b"note-\xfe")));
            assert!(binding.repeat(), "retention must preserve the repeat flag");
            assert!(
                recreated
                    .table()
                    .bindings()
                    .is_empty()
            );
        }
    }

    /// Binds `key` to a new empty command list and returns the test's own
    /// share of that list, so the list outlives the binding and its count
    /// shows whether the binding gave its share back.
    fn bind(
        core: &crate::app::core::CoreState,
        table: &CStr,
        key: Key,
        note: Option<&CStr>,
        repeat: bool,
    ) -> Rc<CmdList> {
        let list = Rc::new(CmdList::new(core));
        core.key_bindings()
            .add(core.utf8(), table.to_bytes(), key, note.map(CStr::to_bytes), repeat, Some(Rc::clone(&list)));
        list
    }

    fn table(core: &CoreState, name: &CStr) -> Option<KeyTableRef> {
        KeyTableRef::lookup(core, name.to_bytes(), false)
    }

    /// Listed table names that start with `prefix`, in list order.
    fn listed_tables(core: &CoreState, prefix: &[u8]) -> Vec<Vec<u8>> {
        KeyTableRef::all(core)
            .into_iter()
            .filter_map(|table| {
                let name = table
                    .table()
                    .name();
                name.starts_with(prefix)
                    .then(|| name.to_vec())
            })
            .collect()
    }

    fn bound_keys(table: &KeyTable) -> Vec<Key> {
        table
            .bindings()
            .iter()
            .map(KeyBinding::key)
            .collect()
    }

    /// Reads one binding without retaining a table borrow across mutations.
    fn read_binding<R>(table: &KeyTable, key: Key, read: impl FnOnce(&KeyBinding) -> R) -> R {
        let bindings = table
            .bindings
            .borrow();
        read(
            bindings
                .get(&key)
                .expect("test binding exists"),
        )
    }

    #[test]
    fn add_lookup_replace_and_remove() {
        let _core = crate::app::core::test_core();
        {
            let name = c"kbt-lookup";
            let key = Key::from_char('a') | KeyModifiers::CTRL;
            let first = bind(&_core, name, key | KeyModifiers::SENT, Some(c"first note"), true);

            let table_reference = table(&_core, name).expect("adding a binding creates its table");
            let table = table_reference.table();
            assert!(
                table
                    .binding(key | KeyModifiers::SENT)
                    .is_null(),
                "bindings are stored without flag bits"
            );
            let binding = table.binding(key);
            assert!(!binding.is_null());
            read_binding(table, key, |binding| {
                assert_eq!(binding.key(), key);
                assert!(Rc::ptr_eq(binding.command_list(), &first));
                assert_eq!(binding.note(), Some(BStr::new(b"first note")));
                assert_eq!(binding.table_name(), BStr::new(name.to_bytes()));
                assert!(binding.repeat());
            });
            assert_eq!(Rc::strong_count(&first), 2);

            // No commands: only the note and repeat flag change.
            _core
                .key_bindings()
                .add(_core.utf8(), name.to_bytes(), key, Some(b"second note"), false, None);
            assert_eq!(table.binding(key), binding);
            read_binding(table, key, |binding| {
                assert_eq!(binding.note(), Some(BStr::new(b"second note")));
                assert!(binding.repeat());
                assert!(Rc::ptr_eq(binding.command_list(), &first));
            });

            let second = bind(&_core, name, key, None, false);
            assert_eq!(Rc::strong_count(&first), 1, "the replaced binding gave its list back");
            read_binding(table, key, |binding| {
                assert!(Rc::ptr_eq(binding.command_list(), &second));
                assert_eq!(binding.note(), None);
                assert!(!binding.repeat());
            });

            _core
                .key_bindings()
                .remove_binding(_core.utf8(), name.to_bytes(), key | KeyModifiers::SENT);
            assert_eq!(Rc::strong_count(&second), 1, "the removed binding gave its list back");
            assert!(
                self::table(&_core, name).is_none(),
                "a table left with no bindings and no defaults is dropped"
            );
        }
    }

    #[test]
    fn tables_list_in_strcmp_order() {
        let _core = crate::app::core::test_core();
        let names: [&CStr; 5] =
            [c"kbt-order-b", c"kbt-order-\xc3", c"kbt-order-B", c"kbt-order-ab", c"kbt-order-a"];
        let lists: Vec<_> = names
            .iter()
            .map(|name| bind(&_core, name, Key::from_char('x'), None, false))
            .collect();

        // Unsigned byte order: upper case before lower, a prefix before its
        // extensions, and bytes above 0x7f last.
        let expected: Vec<Vec<u8>> =
            [&b"kbt-order-B"[..], b"kbt-order-a", b"kbt-order-ab", b"kbt-order-b", b"kbt-order-\xc3"]
                .iter()
                .map(|name| name.to_vec())
                .collect();
        assert_eq!(listed_tables(&_core, b"kbt-order-"), expected);

        for (name, list) in names
            .iter()
            .zip(lists)
        {
            key_bindings_remove_table(&_core, name.to_bytes());
            assert_eq!(Rc::strong_count(&list), 1);
        }
        assert!(listed_tables(&_core, b"kbt-order-").is_empty());
    }

    #[test]
    fn bindings_iterate_by_whole_key_code() {
        let _core = crate::app::core::test_core();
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
            .map(|key| bind(&_core, name, *key, None, false))
            .collect();

        // C compared the whole key code, so modifiers sort above every
        // unmodified key and mouse keys sit between by their type bits.
        let mut expected = keys.to_vec();
        expected.sort_by_key(|key| u64::from(*key));
        let table = table(&_core, name).expect("bound table exists");
        assert_eq!(bound_keys(table.table()), expected);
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

        drop(table);
        key_bindings_remove_table(&_core, name.to_bytes());
        for list in lists {
            assert_eq!(Rc::strong_count(&list), 1);
        }
    }

    #[test]
    fn reset_returns_bindings_to_their_defaults() {
        let _core = crate::app::core::test_core();
        {
            let name = c"kbt-reset";
            let kept = Key::from_char('k');
            let changed = Key::from_char('c');
            let added = Key::from_char('n');
            let kept_list = bind(&_core, name, kept, Some(c"kept"), true);
            let default_list = bind(&_core, name, changed, Some(c"default"), false);
            let table_reference = table(&_core, name).expect("bound table exists");
            let table = table_reference.table();
            table.save_defaults();
            assert_eq!(Rc::strong_count(&default_list), 3, "the default shares the list");

            let user_list = bind(&_core, name, changed, None, true);
            let added_list = bind(&_core, name, added, None, false);
            let binding = table.binding(changed);

            _core
                .key_bindings()
                .reset_binding(_core.utf8(), name.to_bytes(), changed);
            assert_eq!(table.binding(changed), binding, "reset keeps the address");
            read_binding(table, changed, |binding| {
                assert!(Rc::ptr_eq(binding.command_list(), &default_list));
                assert_eq!(binding.note(), Some(BStr::new(b"default")));
                assert!(!binding.repeat());
            });
            assert_eq!(Rc::strong_count(&user_list), 1);
            assert_eq!(Rc::strong_count(&default_list), 3);

            _core
                .key_bindings()
                .reset_binding(_core.utf8(), name.to_bytes(), added);
            assert!(
                table
                    .binding(added)
                    .is_null(),
                "no default: reset unbinds"
            );
            assert_eq!(Rc::strong_count(&added_list), 1);

            _core
                .key_bindings()
                .remove_binding(_core.utf8(), name.to_bytes(), kept);
            _core
                .key_bindings()
                .remove_binding(_core.utf8(), name.to_bytes(), changed);
            assert_eq!(bound_keys(table), Vec::<Key>::new());
            assert_eq!(
                self::table(&_core, name)
                    .expect("defaults keep the table listed")
                    .as_ptr(),
                table_reference.as_ptr()
            );

            let rebound_list = bind(&_core, name, kept, None, false);
            _core
                .key_bindings()
                .reset_binding(_core.utf8(), name.to_bytes(), kept);
            read_binding(table, kept, |binding| {
                assert!(Rc::ptr_eq(binding.command_list(), &kept_list));
                assert_eq!(binding.note(), Some(BStr::new(b"kept")));
                assert!(binding.repeat());
            });

            drop(table_reference);
            key_bindings_remove_table(&_core, name.to_bytes());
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
        let _core = crate::app::core::test_core();
        {
            let name = c"kbt-has-repeat";
            let lists = [
                bind(&_core, name, Key::from_char('a'), None, false),
                bind(&_core, name, Key::from_char('b'), None, true),
            ];
            let table = table(&_core, name).expect("bound table exists");
            let bindings = table
                .table()
                .bindings();
            assert!(
                !bindings[..1]
                    .iter()
                    .any(KeyBinding::repeat)
            );
            assert!(
                bindings
                    .iter()
                    .any(KeyBinding::repeat)
            );
            assert!(
                !bindings[..0]
                    .iter()
                    .any(KeyBinding::repeat)
            );

            drop(bindings);
            drop(table);
            key_bindings_remove_table(&_core, name.to_bytes());
            for list in lists {
                assert_eq!(Rc::strong_count(&list), 1);
            }
        }
    }

    #[test]
    fn referenced_table_outlives_its_removal() {
        let _core = crate::app::core::test_core();
        {
            let name = c"kbt-refs";
            let reference = KeyTableRef::lookup(&_core, name.to_bytes(), true).expect("table should be created");
            let created = reference.as_ptr();
            assert_eq!(Rc::strong_count(&reference.table), 2, "the list and handle each own a reference");
            assert!(
                reference
                    .table()
                    .is_empty()
            );
            assert_eq!(
                KeyTableRef::lookup(&_core, name.to_bytes(), true)
                    .expect("table exists")
                    .as_ptr(),
                created
            );

            let list = bind(&_core, name, Key::from_char('r'), None, false);
            key_bindings_remove_table(&_core, name.to_bytes());
            assert!(table(&_core, name).is_none(), "the table left the list");
            assert_eq!(Rc::strong_count(&reference.table), 1);
            assert!(
                !reference
                    .table()
                    .binding(Key::from_char('r'))
                    .is_null(),
                "a user still sees the bindings"
            );
            assert_eq!(Rc::strong_count(&list), 2);

            let recreated = KeyTableRef::lookup(&_core, name.to_bytes(), true).expect("table recreated");
            assert!(recreated.as_ptr() != created, "the name is free for a new table");

            drop(reference);
            assert_eq!(Rc::strong_count(&list), 1, "the last reference freed the bindings");
            key_bindings_remove_table(&_core, name.to_bytes());
            assert!(table(&_core, name).is_none());
        }
    }

    #[test]
    fn byte_table_and_binding_accessors_preserve_raw_names() {
        let _core = crate::app::core::test_core();
        {
            let full_name = b"kbt-bytes-\xff\0ignored";
            let visible_name = b"kbt-bytes-\xff";
            assert!(KeyTableRef::lookup(&_core, b"", false).is_none());
            assert!(KeyTableRef::lookup(&_core, b"kbt-bytes-missing", false).is_none());

            let table = KeyTableRef::lookup(&_core, full_name, true).expect("table created");
            assert_eq!(
                table
                    .table()
                    .name(),
                BStr::new(visible_name)
            );
            assert_eq!(
                KeyTableRef::lookup(&_core, visible_name, false)
                    .expect("table exists")
                    .as_ptr(),
                table.as_ptr()
            );

            let name = c"kbt-bytes-\xff";
            let list = bind(&_core, name, Key::from_char('b'), Some(c"note-\xfe"), false);
            {
                let mut bindings = table
                    .table()
                    .bindings
                    .borrow_mut();
                let binding = bindings
                    .get_mut(&Key::from_char('b'))
                    .unwrap();
                assert_eq!(binding.note(), Some(BStr::new(b"note-\xfe")));
                assert_eq!(binding.table_name(), BStr::new(visible_name));

                binding.set_note(Some(b"visible\0hidden"));
                assert_eq!(binding.note(), Some(BStr::new(b"visible")));
                binding.set_note(None);
                assert_eq!(binding.note(), None);
            }

            drop(table);
            key_bindings_remove_table(&_core, name.to_bytes());
            assert_eq!(Rc::strong_count(&list), 1);
        }
    }
}
