use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use bstr::BString;
use soma_kernel::key::key::Key;
use soma_language::cmd_list::{CmdList, CmdListPrint};
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_text::c_string::c_string_bytes;

use super::key_binding::KeyBinding;
use super::key_table_ref::KeyTableRef;

/// Every named key table owned by one role root.
/// Replaces `key-bindings.c`'s `key_tables` tree. The map holds one lease per name;
/// clients and dispatches retain independent leases when a table leaves the map.
pub struct KeyBindings {
    tables: RefCell<BTreeMap<BString, KeyTableRef>>,
}

/// The former name-map owner, kept alive until the caller finishes resetting its users.
/// Removing this value from the map does not itself reset clients or release their leases.
#[must_use = "reset the removed table's users before releasing its name-map lease"]
pub struct RemovedKeyTable {
    lease: KeyTableRef,
}

impl RemovedKeyTable {
    /// Borrows the removed owner without adding a user or reacquiring its possibly reused name.
    pub fn lease(&self) -> &KeyTableRef {
        &self.lease
    }

    /// Releases the former name-map owner after all caller-owned reset steps are complete.
    pub fn release(self) {
        self.lease
            .release();
    }
}

impl KeyBindings {
    /// Creates an empty role-local name map; built-in bindings are queued separately at startup.
    pub fn new() -> Self {
        Self {
            tables: RefCell::new(BTreeMap::new()),
        }
    }

    /// Port of `key_bindings_get_table()`: retains a table by its NUL-terminated byte name.
    /// Returns `None` when absent unless `create` registers a new empty table.
    pub(crate) fn acquire(&self, name: &[u8], create: bool) -> Option<KeyTableRef> {
        let name = c_string_bytes(name);
        if let Some(table) = self
            .tables
            .borrow()
            .get(name)
        {
            return Some(table.retain());
        }
        if !create {
            return None;
        }

        let table = KeyTableRef::new(name);
        let retained = table.retain();
        self.tables
            .borrow_mut()
            .insert(BString::from(name), table);
        Some(retained)
    }

    /// Transfers the name-map lease without releasing it or resetting users.
    /// The caller rechecks users by allocation identity, then releases the removed owner.
    pub fn take_table(&self, name: &[u8]) -> Option<RemovedKeyTable> {
        self.tables
            .borrow_mut()
            .remove(name)
            .map(|lease| RemovedKeyTable {
                lease,
            })
    }

    /// Retains the tables in the byte-name order of `key_bindings_first_table()` / `key_bindings_next_table()`.
    /// The returned leases survive map mutation without keeping its borrow open.
    pub(crate) fn snapshot(&self) -> Vec<KeyTableRef> {
        self.tables
            .borrow()
            .values()
            .map(KeyTableRef::retain)
            .collect()
    }

    /// Port of `key_bindings_add()`: binds a flag-free key and logs the retained commands.
    /// Creates the table when absent. Without commands, only a supplied note and an added repeat
    /// flag change an existing binding; with commands, replacement releases the previous binding.
    pub fn add(
        &self,
        characters: &LoggedCharacterTable,
        name: &[u8],
        key: Key,
        note: Option<&[u8]>,
        repeat: bool,
        command_list: Option<Rc<CmdList>>,
    ) {
        let lease = self
            .acquire(name, true)
            .expect("created key table should exist");
        let table = lease.table();
        let key = key.without_flags();
        let Some(command_list) = command_list else {
            if let Some(existing) = table
                .bindings_mut()
                .get_mut(&key)
            {
                if note.is_some() {
                    existing.set_note(note);
                }
                // The flag is only ever added here, never cleared.
                if repeat {
                    existing.set_repeat(true);
                }
            }
            lease.release();
            return;
        };

        let commands = command_list.print(CmdListPrint::empty());
        let binding = KeyBinding::new(
            key,
            command_list,
            note.map(|note| BString::from(c_string_bytes(note))),
            table
                .name()
                .to_owned(),
            repeat,
        );
        // A binding already on the key is replaced and dropped, releasing its commands.
        table
            .bindings_mut()
            .insert(key, Box::new(binding));
        soma_platform::log_debug!(
            "key_bindings_add: {} {} = {}",
            AlternateHex(u64::from(key)),
            LogBytes::new(&key.name(characters, true)),
            LogBytes::new(&commands),
        );
        lease.release();
    }
    /// Unbinds a key, removing its table when no bindings or defaults remain.
    /// Port of `key_bindings_remove()`; missing tables/keys are no-ops. Logging precedes
    /// release of the binding, and retained table leases remain valid after map removal.
    pub fn remove_binding(&self, characters: &LoggedCharacterTable, name: &[u8], key: Key) {
        let Some(lease) = self.acquire(name, false) else {
            return;
        };
        let table = lease.table();
        let key = key.without_flags();
        let Some(binding) = table
            .bindings_mut()
            .remove(&key)
        else {
            lease.release();
            return;
        };
        soma_platform::log_debug!(
            "key_bindings_remove: {} {}",
            AlternateHex(u64::from(key)),
            LogBytes::new(&key.name(characters, true)),
        );
        drop(binding);
        // A table with nothing left, not even defaults, leaves the list.
        if table.is_empty()
            && let Some(removed) = self.take_table(table.name())
        {
            removed.release();
        }
        lease.release();
    }
    /// Returns the binding on `key` to its default, or unbinds a key that has none.
    /// Port of `key_bindings_reset()`; missing current bindings are no-ops. Saved commands
    /// are shared and replace current commands in place, together with their note and repeat flag.
    pub fn reset_binding(&self, characters: &LoggedCharacterTable, name: &[u8], key: Key) {
        let Some(lease) = self.acquire(name, false) else {
            return;
        };
        let table = lease.table();
        let key = key.without_flags();
        if !table
            .bindings_ref()
            .contains_key(&key)
        {
            lease.release();
            return;
        }
        let default = table
            .default_bindings()
            .get(&key)
            .map(|binding| (**binding).clone());
        let Some(default) = default else {
            self.remove_binding(characters, name, key);
            lease.release();
            return;
        };
        // Assigning in place keeps the binding's address, which callers may hold.
        **table
            .bindings_mut()
            .get_mut(&key)
            .expect("binding was checked above") = default;
        lease.release();
    }
}

impl Default for KeyBindings {
    fn default() -> Self {
        Self::new()
    }
}
/// A key code as C's `%#llx` logged it: `0x`-prefixed hex, except plain `0`.
struct AlternateHex(u64);

impl fmt::Display for AlternateHex {
    /// Writes the unsigned key spelling used by `key_bindings_add()` and `key_bindings_remove()` logs.
    /// Propagates formatter write failures without changing the key value.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 0 {
            formatter.write_str("0")
        } else {
            write!(formatter, "{:#x}", self.0)
        }
    }
}

/// Built-in scripts from C `key-bindings.c`'s `key_bindings_init`, in declaration order:
/// later bindings override earlier ones, and format strings are user-visible.
pub const DEFAULT_BINDINGS: &[&str] = &[
    "bind -N 'Send the prefix key' C-b { send-prefix }",
    "bind -N 'Rotate through the panes' C-o { rotate-window }",
    "bind -N 'Suspend the current client' C-z { suspend-client }",
    "bind -N 'Select next layout' Space { next-layout }",
    "bind -N 'Break pane to a new window' ! { break-pane }",
    "bind -N 'Split window vertically' '\"' { split-window }",
    "bind -N 'List all paste buffers' '#' { list-buffers }",
    "bind -N 'Rename current session' '$' { command-prompt -I'#S' { rename-session -- '%%' } }",
    "bind -N 'Split window horizontally' % { split-window -h }",
    "bind -N 'Kill current window' & { confirm-before -p\"kill-window #W? (y/n)\" kill-window }",
    "bind -N 'Prompt for window index to select' \"'\" { command-prompt -pindex { select-window -t ':%%' } }",
    "bind -N 'New floating pane' * { new-pane }",
    "bind -N 'Toggle pane between floating and tiled' @ { if -F '#{pane_floating_flag}' { join-pane } { break-pane -W } }",
    "bind -N 'Switch to previous client' ( { switch-client -p }",
    "bind -N 'Switch to next client' ) { switch-client -n }",
    "bind -N 'Rename current window' , { command-prompt -I'#W' { rename-window -- '%%' } }",
    "bind -N 'Delete the most recent paste buffer' - { delete-buffer }",
    "bind -N 'Move the current window' . { command-prompt { move-window -t '%%' } }",
    "bind -N 'Describe key binding' '/' { command-prompt -kpkey  { list-keys -1N '%%' } }",
    "bind -N 'Select window 0' 0 { select-window -t:=0 }",
    "bind -N 'Select window 1' 1 { select-window -t:=1 }",
    "bind -N 'Select window 2' 2 { select-window -t:=2 }",
    "bind -N 'Select window 3' 3 { select-window -t:=3 }",
    "bind -N 'Select window 4' 4 { select-window -t:=4 }",
    "bind -N 'Select window 5' 5 { select-window -t:=5 }",
    "bind -N 'Select window 6' 6 { select-window -t:=6 }",
    "bind -N 'Select window 7' 7 { select-window -t:=7 }",
    "bind -N 'Select window 8' 8 { select-window -t:=8 }",
    "bind -N 'Select window 9' 9 { select-window -t:=9 }",
    "bind -N 'Prompt for a command' : { command-prompt }",
    "bind -N 'Move to the previously active pane' \\; { last-pane }",
    "bind -N 'Choose a paste buffer from a list' = { choose-buffer -Z }",
    "bind -N 'List key bindings' ? { list-keys -N }",
    "bind -N 'Choose and detach a client from a list' D { choose-client -Z }",
    "bind -N 'Spread panes out evenly' E { select-layout -E }",
    "bind -N 'Switch to the last client' L { switch-client -l }",
    "bind -N 'Clear the marked pane' M { select-pane -M }",
    "bind -N 'Change the pane title' T { command-prompt -I'#T' { select-pane -T '%%' } }",
    "bind -N 'Enter copy mode' [ { copy-mode }",
    "bind -N 'Paste the most recent paste buffer' ] { paste-buffer -p }",
    "bind -N 'Create a new window' c { new-window }",
    "bind -N 'Detach the current client' d { detach-client }",
    "bind -N 'Search for a pane' f { command-prompt { find-window -Z -- '%%' } }",
    "bind -N 'Display window information' i { display-message }",
    "bind -N 'Select the previously current window' l { last-window }",
    "bind -N 'Toggle the marked pane' m { select-pane -m }",
    "bind -N 'Select the next window' n { next-window }",
    "bind -N 'Select the next pane' o { select-pane -t:.+ }",
    "bind -N 'Customize options' C { customize-mode -Z }",
    "bind -N 'Select the previous window' p { previous-window }",
    "bind -N 'Display pane numbers' q { display-panes }",
    "bind -N 'Redraw the current client' r { refresh-client }",
    "bind -N 'Choose a session from a list' s { choose-tree -Zs }",
    "bind -N 'Show a clock' t { clock-mode }",
    "bind -N 'Switch to a window' Tab { new-pane -E -x75% -y30% -X0 -Y0; move-pane -P bottom-centre; switch-mode -wk }",
    "bind -N 'Switch to a session' BTab { new-pane -E -x75% -y30% -X0 -Y0; move-pane -P bottom-centre; switch-mode -sk }",
    "bind -N 'Choose a window from a list' w { choose-tree -Zw }",
    "bind -N 'Kill the active pane' x { confirm-before -p\"kill-pane #P? (y/n)\" kill-pane }",
    "bind -N 'Zoom the active pane' z { resize-pane -Z }",
    "bind -N 'Swap the active pane with the pane above' '{' { swap-pane -U }",
    "bind -N 'Swap the active pane with the pane below' '}' { swap-pane -D }",
    "bind -N 'Show messages' '~' { show-messages }",
    "bind -N 'Enter copy mode and scroll up' PPage { copy-mode -u }",
    "bind -N 'Select the pane above the active pane' -r Up { select-pane -U }",
    "bind -N 'Select the pane below the active pane' -r Down { select-pane -D }",
    "bind -N 'Select the pane to the left of the active pane' -r Left { select-pane -L }",
    "bind -N 'Select the pane to the right of the active pane' -r Right { select-pane -R }",
    "bind -N 'Set the even-horizontal layout' M-1 { select-layout even-horizontal }",
    "bind -N 'Set the even-vertical layout' M-2 { select-layout even-vertical }",
    "bind -N 'Set the main-horizontal layout' M-3 { select-layout main-horizontal }",
    "bind -N 'Set the main-vertical layout' M-4 { select-layout main-vertical }",
    "bind -N 'Select the tiled layout' M-5 { select-layout tiled }",
    "bind -N 'Set the main-horizontal-mirrored layout' M-6 { select-layout main-horizontal-mirrored }",
    "bind -N 'Set the main-vertical-mirrored layout' M-7 { select-layout main-vertical-mirrored }",
    "bind -N 'Select the next window with an alert' M-n { next-window -a }",
    "bind -N 'Rotate through the panes in reverse' M-o { rotate-window -D }",
    "bind -N 'Select the previous window with an alert' M-p { previous-window -a }",
    "bind -N 'Move the visible part of the window up' -r S-Up { refresh-client -U 10 }",
    "bind -N 'Move the visible part of the window down' -r S-Down { refresh-client -D 10 }",
    "bind -N 'Move the visible part of the window left' -r S-Left { refresh-client -L 10 }",
    "bind -N 'Move the visible part of the window right' -r S-Right { refresh-client -R 10 }",
    "bind -N 'Reset so the visible part of the window follows the cursor' -r DC { refresh-client -c }",
    "bind -N 'Resize the pane up by 5' -r M-Up if -F '#{?floating_pane_flag}' { resizep -D-5 } { resize-pane -U 5 }",
    "bind -N 'Resize the pane down by 5' -r M-Down { resize-pane -D 5 }",
    "bind -N 'Resize the pane left by 5' -r M-Left if -F '#{?floating_pane_flag}' { resizep -R-5 } { resize-pane -L 5 }",
    "bind -N 'Resize the pane right by 5' -r M-Right resize-pane -R 5",
    "bind -N 'Resize the pane up' -r C-Up if -F '#{?floating_pane_flag}' { resizep -D-1 } { resize-pane -U }",
    "bind -N 'Resize the pane down' -r C-Down { resize-pane -D }",
    "bind -N 'Resize the pane left' -r C-Left if -F '#{?floating_pane_flag}' { resizep -R-1 } { resize-pane -L }",
    "bind -N 'Resize the pane right' -r C-Right { resize-pane -R }",
    "bind -N 'Move a floating pane' g { switch-client -Tmove }",
    "bind -Tmove -N 'Move pane to top-left corner' 1 { move-pane -P top-left }",
    "bind -Tmove -N 'Move pane to top-right corner' 2 { move-pane -P top-right }",
    "bind -Tmove -N 'Move pane to bottom-left corner' 3 { move-pane -P bottom-left }",
    "bind -Tmove -N 'Move pane to bottom-right corner' 4 { move-pane -P bottom-right }",
    "bind -Tmove -N 'Move pane to top-left corner and resize' M-1 { resize-pane -x50% -y50%; move-pane -P top-left }",
    "bind -Tmove -N 'Move pane to top-right corner and resize' M-2 { resize-pane -x50% -y50%; move-pane -P top-right }",
    "bind -Tmove -N 'Move pane to bottom-left corner and resize' M-3 { resize-pane -x50% -y50%; move-pane -P bottom-left }",
    "bind -Tmove -N 'Move pane to bottom-right corner and resize' M-4 { resize-pane -x50% -y50%; move-pane -P bottom-right }",
    "bind -Tmove -N 'Move pane to top' 'Up' { move-pane -P top-centre }",
    "bind -Tmove -N 'Move pane to bottom' 'Down' { move-pane -P bottom-centre  }",
    "bind -Tmove -N 'Move pane to left' 'Left' { move-pane -P centre-left }",
    "bind -Tmove -N 'Move pane to right' 'Right' { move-pane -P centre-right }",
    "bind -Tmove -N 'Move pane to top and resize' 'M-Up' { resizep -x100% -y50%; move-pane -P top-centre }",
    "bind -Tmove -N 'Move pane to bottom and resize' 'M-Down' { resizep -x100% -y50%; move-pane -P bottom-centre  }",
    "bind -Tmove -N 'Move pane to left and resize' 'M-Left' { resizep -x50% -y100%; move-pane -P centre-left }",
    "bind -Tmove -N 'Move pane to right and resize' 'M-Right' { resizep -x50% -y100%; move-pane -P centre-right }",
    "bind -Tmove -N 'Move pane to fill the window' 0 { resize-pane -x100% -y100%; move-pane -P top-left }",
    "bind -Tmove -N 'Display move menu' , { if -F '#{pane_floating_flag}' { display-menu -xP -yP -T '#[align=centre]Move'  'Centre' 'c' {move-pane -P centre} '' 'Top Left' '1' {move-pane -P top-left} 'Top Right' '2' {move-pane -P top-right} 'Bottom Left' '3' {move-pane -P bottom-left} 'Bottom Right' '4' {move-pane -P bottom-right} '' 'Top' 't' {move-pane -P top-centre} 'Bottom' 'b' {move-pane -P bottom-centre} 'Left' 'l' {move-pane -P centre-left} 'Right' 'r' {move-pane -P centre-right} } }",
    "bind -Tmove -N 'Display move and resize menu' . { if -F '#{pane_floating_flag}' { display-menu -xP -yP -T '#[align=centre]Move & Resize'  'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left} '' 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left} 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right} 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left} 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right} '' 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre} 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre} 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left} 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right} } }",
    "bind -N 'Display window menu' < { display-menu -xW -yW -T '#[align=centre]#{window_index}:#{window_name}'  '#{?#{>:#{session_windows},1},,-}Swap Left' 'l' {swap-window -t:-1} '#{?#{>:#{session_windows},1},,-}Swap Right' 'r' {swap-window -t:+1} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-window} '' 'Kill' 'X' {kill-window} 'Respawn' 'R' {respawn-window -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} 'Rename' 'n' {command-prompt -FI \"#W\" {rename-window -t '#{window_id}' -- '%%'}} '' 'New After' 'w' {new-window -a} 'New At End' 'W' {new-window} }",
    "bind -N 'Display pane menu' > { display-menu -xP -yP -T '#[align=centre]#{pane_index} (#{pane_id})'  '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Top,}' '<' {send -X history-top} '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Bottom,}' '>' {send -X history-bottom} '' '#{?#{==:#{pane_mode},copy-mode},#{?copy_line_numbers,Hide Line Numbers,Show Line Numbers},}' 'L' {send -X line-numbers-toggle} '#{?#{==:#{pane_mode},copy-mode},Edit,}' 'e' {if -F '#{selection_present}' {send -X open-selection} {send -X open-output}} '#{?#{==:#{pane_mode},copy-mode},#{?refresh_active,Refresh Off,Refresh On},}' 'r' {send -X refresh-toggle} '' '#{?#{&&:#{buffer_size},#{!:#{pane_in_mode}}},Paste #[underscore]#{=/9/...:buffer_sample},}' 'p' {paste-buffer} '' '#{?mouse_word,Search For #[underscore]#{=/9/...:mouse_word},}' 'C-r' {if -F '#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}' 'copy-mode -t='; send -Xt= search-backward -- \"#{q:mouse_word}\"} '#{?mouse_word,Type #[underscore]#{=/9/...:mouse_word},}' 'C-y' {copy-mode -q; send-keys -l -- \"#{q:mouse_word}\"} '#{?mouse_word,Copy #[underscore]#{=/9/...:mouse_word},}' 'c' {copy-mode -q; set-buffer -- \"#{q:mouse_word}\"} '#{?mouse_line,Copy Line,}' 'l' {copy-mode -q; set-buffer -- \"#{q:mouse_line}\"} '' '#{?mouse_hyperlink,Type #[underscore]#{=/9/...:mouse_hyperlink},}' 'C-h' {copy-mode -q; send-keys -l -- \"#{q:mouse_hyperlink}\"} '#{?mouse_hyperlink,Copy #[underscore]#{=/9/...:mouse_hyperlink},}' 'h' {copy-mode -q; set-buffer -- \"#{q:mouse_hyperlink}\"} '' '#{?#{#{pane_floating_flag}},Move,}' '' {display-menu -xL -yL -T '#[align=centre]Move'  'Centre' 'c' {move-pane -P centre} '' 'Top Left' '1' {move-pane -P top-left} 'Top Right' '2' {move-pane -P top-right} 'Bottom Left' '3' {move-pane -P bottom-left} 'Bottom Right' '4' {move-pane -P bottom-right} '' 'Top' 't' {move-pane -P top-centre} 'Bottom' 'b' {move-pane -P bottom-centre} 'Left' 'l' {move-pane -P centre-left} 'Right' 'r' {move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Move & Resize,}' '' {display-menu -xL -yL -T '#[align=centre]Move & Resize'  'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left} '' 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left} 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right} 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left} 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right} '' 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre} 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre} 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left} 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Tile,}' 't' { join-pane } '#{?#{!:#{pane_floating_flag}},Float,}' 'f' { break-pane -W } '#{?#{!:#{pane_floating_flag}},Horizontal Split,}' 'h' {split-window -h} '#{?#{!:#{pane_floating_flag}},Vertical Split,}' 'v' {split-window -v} '' '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Up,}' 'u' {swap-pane -U} '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Down,}' 'd' {swap-pane -D} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-pane} '' 'Kill' 'X' {kill-pane} 'Respawn' 'R' {respawn-pane -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} '#{?#{>:#{window_panes},1},,-}#{?window_zoomed_flag,Unzoom,Zoom}' 'z' {resize-pane -Z} }",
    "bind -n MouseDown1Pane { select-pane -t=; send -M }",
    "bind -n MouseDrag1Pane { if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -M } }",
    "bind -n C-MouseDrag1Pane { new-pane -M }",
    "bind -n C-MouseDrag1Empty { new-pane -M }",
    "bind -n M-MouseDrag1Pane { move-pane -M }",
    "bind -n WheelUpPane { if -F '#{||:#{alternate_on},#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -e } }",
    "bind -n MouseDown2Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { paste -p } }",
    "bind -n DoubleClick1Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -H; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel } }",
    "bind -n TripleClick1Pane { select-pane -t=; if -F '#{||:#{pane_in_mode},#{mouse_any_flag}}' { send -M } { copy-mode -H; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel } }",
    "bind -n MouseDown1Border { select-pane -t= }",
    "bind -n MouseDrag1Border { resize-pane -M }",
    "bind -n M-MouseDrag1Border { move-pane -M }",
    "bind -n MouseDown1Status { switch-client -t= }",
    "bind -n C-MouseDown1Status { swap-window -t@ }",
    "bind -n MouseDown1Control9 { display-menu -t= -xM -yM -O -T 'Kill pane #{pane_index}?' 'Yes' 'y' { kill-pane -t= } 'No' 'n' {}}",
    "bind -n MouseDown1Control8 { resize-pane -Z }",
    "bind -n MouseDown1Control7 { if -Ft= '#{pane_floating_flag}' { join-pane } { break-pane -W } }",
    "bind -n WheelDownStatus { next-window }",
    "bind -n WheelUpStatus { previous-window }",
    "bind -n MouseDown3StatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]#{session_name}'  #{S/t:#{?#{&&:#{<:#{loop_index},6},#{!:#{session_active}}},'Switch To #[underscore]#{session_name}' '' {switch-client -t=#{session_id}#} ,}} '' 'Renumber' 'N' {move-window -r} 'Rename' 'r' {command-prompt -I '#S' {rename-session -- '%%'}} 'Detach' 'd' {detach-client} '' 'New Session' 's' {new-session} 'New Window' 'w' {new-window}\" }",
    "bind -n M-MouseDown3StatusLeft { run -C \"display-menu -t= -xM -yW -T '#[align=centre]#{session_name}'  #{S/t:#{?#{&&:#{<:#{loop_index},6},#{!:#{session_active}}},'Switch To #[underscore]#{session_name}' '' {switch-client -t=#{session_id}#} ,}} '' 'Renumber' 'N' {move-window -r} 'Rename' 'r' {command-prompt -I '#S' {rename-session -- '%%'}} 'Detach' 'd' {detach-client} '' 'New Session' 's' {new-session} 'New Window' 'w' {new-window}\" }",
    "bind -n MouseDown3Status { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}'  '#{?#{>:#{session_windows},1},,-}Swap Left' 'l' {swap-window -t:-1} '#{?#{>:#{session_windows},1},,-}Swap Right' 'r' {swap-window -t:+1} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-window} '' 'Kill' 'X' {kill-window} 'Respawn' 'R' {respawn-window -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} 'Rename' 'n' {command-prompt -FI \"#W\" {rename-window -t '#{window_id}' -- '%%'}} '' 'New After' 'w' {new-window -a} 'New At End' 'W' {new-window}}",
    "bind -n M-MouseDown3Status { display-menu -t= -xW -yW -T '#[align=centre]#{window_index}:#{window_name}'  '#{?#{>:#{session_windows},1},,-}Swap Left' 'l' {swap-window -t:-1} '#{?#{>:#{session_windows},1},,-}Swap Right' 'r' {swap-window -t:+1} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-window} '' 'Kill' 'X' {kill-window} 'Respawn' 'R' {respawn-window -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} 'Rename' 'n' {command-prompt -FI \"#W\" {rename-window -t '#{window_id}' -- '%%'}} '' 'New After' 'w' {new-window -a} 'New At End' 'W' {new-window}}",
    "bind -n MouseDown3Pane { if -Ft= '#{||:#{mouse_any_flag},#{&&:#{pane_in_mode},#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}}}' { select-pane -t=; send -M } { display-menu -t= -xM -yM -T '#[align=centre]#{pane_index} (#{pane_id})'  '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Top,}' '<' {send -X history-top} '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Bottom,}' '>' {send -X history-bottom} '' '#{?#{==:#{pane_mode},copy-mode},#{?copy_line_numbers,Hide Line Numbers,Show Line Numbers},}' 'L' {send -X line-numbers-toggle} '#{?#{==:#{pane_mode},copy-mode},Edit,}' 'e' {if -F '#{selection_present}' {send -X open-selection} {send -X open-output}} '#{?#{==:#{pane_mode},copy-mode},#{?refresh_active,Refresh Off,Refresh On},}' 'r' {send -X refresh-toggle} '' '#{?#{&&:#{buffer_size},#{!:#{pane_in_mode}}},Paste #[underscore]#{=/9/...:buffer_sample},}' 'p' {paste-buffer} '' '#{?mouse_word,Search For #[underscore]#{=/9/...:mouse_word},}' 'C-r' {if -F '#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}' 'copy-mode -t='; send -Xt= search-backward -- \"#{q:mouse_word}\"} '#{?mouse_word,Type #[underscore]#{=/9/...:mouse_word},}' 'C-y' {copy-mode -q; send-keys -l -- \"#{q:mouse_word}\"} '#{?mouse_word,Copy #[underscore]#{=/9/...:mouse_word},}' 'c' {copy-mode -q; set-buffer -- \"#{q:mouse_word}\"} '#{?mouse_line,Copy Line,}' 'l' {copy-mode -q; set-buffer -- \"#{q:mouse_line}\"} '' '#{?mouse_hyperlink,Type #[underscore]#{=/9/...:mouse_hyperlink},}' 'C-h' {copy-mode -q; send-keys -l -- \"#{q:mouse_hyperlink}\"} '#{?mouse_hyperlink,Copy #[underscore]#{=/9/...:mouse_hyperlink},}' 'h' {copy-mode -q; set-buffer -- \"#{q:mouse_hyperlink}\"} '' '#{?#{#{pane_floating_flag}},Move,}' '' {display-menu -xL -yL -T '#[align=centre]Move'  'Centre' 'c' {move-pane -P centre} '' 'Top Left' '1' {move-pane -P top-left} 'Top Right' '2' {move-pane -P top-right} 'Bottom Left' '3' {move-pane -P bottom-left} 'Bottom Right' '4' {move-pane -P bottom-right} '' 'Top' 't' {move-pane -P top-centre} 'Bottom' 'b' {move-pane -P bottom-centre} 'Left' 'l' {move-pane -P centre-left} 'Right' 'r' {move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Move & Resize,}' '' {display-menu -xL -yL -T '#[align=centre]Move & Resize'  'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left} '' 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left} 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right} 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left} 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right} '' 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre} 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre} 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left} 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Tile,}' 't' { join-pane } '#{?#{!:#{pane_floating_flag}},Float,}' 'f' { break-pane -W } '#{?#{!:#{pane_floating_flag}},Horizontal Split,}' 'h' {split-window -h} '#{?#{!:#{pane_floating_flag}},Vertical Split,}' 'v' {split-window -v} '' '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Up,}' 'u' {swap-pane -U} '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Down,}' 'd' {swap-pane -D} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-pane} '' 'Kill' 'X' {kill-pane} 'Respawn' 'R' {respawn-pane -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} '#{?#{>:#{window_panes},1},,-}#{?window_zoomed_flag,Unzoom,Zoom}' 'z' {resize-pane -Z} } }",
    "bind -n M-MouseDown3Pane { display-menu -t= -xM -yM -T '#[align=centre]#{pane_index} (#{pane_id})'  '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Top,}' '<' {send -X history-top} '#{?#{m/r:(copy|view)-mode,#{pane_mode}},Go To Bottom,}' '>' {send -X history-bottom} '' '#{?#{==:#{pane_mode},copy-mode},#{?copy_line_numbers,Hide Line Numbers,Show Line Numbers},}' 'L' {send -X line-numbers-toggle} '#{?#{==:#{pane_mode},copy-mode},Edit,}' 'e' {if -F '#{selection_present}' {send -X open-selection} {send -X open-output}} '#{?#{==:#{pane_mode},copy-mode},#{?refresh_active,Refresh Off,Refresh On},}' 'r' {send -X refresh-toggle} '' '#{?#{&&:#{buffer_size},#{!:#{pane_in_mode}}},Paste #[underscore]#{=/9/...:buffer_sample},}' 'p' {paste-buffer} '' '#{?mouse_word,Search For #[underscore]#{=/9/...:mouse_word},}' 'C-r' {if -F '#{?#{m/r:(copy|view)-mode,#{pane_mode}},0,1}' 'copy-mode -t='; send -Xt= search-backward -- \"#{q:mouse_word}\"} '#{?mouse_word,Type #[underscore]#{=/9/...:mouse_word},}' 'C-y' {copy-mode -q; send-keys -l -- \"#{q:mouse_word}\"} '#{?mouse_word,Copy #[underscore]#{=/9/...:mouse_word},}' 'c' {copy-mode -q; set-buffer -- \"#{q:mouse_word}\"} '#{?mouse_line,Copy Line,}' 'l' {copy-mode -q; set-buffer -- \"#{q:mouse_line}\"} '' '#{?mouse_hyperlink,Type #[underscore]#{=/9/...:mouse_hyperlink},}' 'C-h' {copy-mode -q; send-keys -l -- \"#{q:mouse_hyperlink}\"} '#{?mouse_hyperlink,Copy #[underscore]#{=/9/...:mouse_hyperlink},}' 'h' {copy-mode -q; set-buffer -- \"#{q:mouse_hyperlink}\"} '' '#{?#{#{pane_floating_flag}},Move,}' '' {display-menu -xL -yL -T '#[align=centre]Move'  'Centre' 'c' {move-pane -P centre} '' 'Top Left' '1' {move-pane -P top-left} 'Top Right' '2' {move-pane -P top-right} 'Bottom Left' '3' {move-pane -P bottom-left} 'Bottom Right' '4' {move-pane -P bottom-right} '' 'Top' 't' {move-pane -P top-centre} 'Bottom' 'b' {move-pane -P bottom-centre} 'Left' 'l' {move-pane -P centre-left} 'Right' 'r' {move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Move & Resize,}' '' {display-menu -xL -yL -T '#[align=centre]Move & Resize'  'Fill' '0' {resize-pane -x100% -y100%; move-pane -P top-left} '' 'Top Left' '1' {resize-pane -x50% -y50%; move-pane -P top-left} 'Top Right' '2' {resize-pane -x50% -y50%; move-pane -P top-right} 'Bottom Left' '3' {resize-pane -x50% -y50%; move-pane -P bottom-left} 'Bottom Right' '4' {resize-pane -x50% -y50%; move-pane -P bottom-right} '' 'Top' 't' {resize-pane -x100% -y50%; move-pane -P top-centre} 'Bottom' 'b' {resize-pane -x100% -y50%; move-pane -P bottom-centre} 'Left' 'l' {resize-pane -x50% -y100%; move-pane -P centre-left} 'Right' 'r' {resize-pane -x50% -y100%; move-pane -P centre-right} } '#{?#{#{pane_floating_flag}},Tile,}' 't' { join-pane } '#{?#{!:#{pane_floating_flag}},Float,}' 'f' { break-pane -W } '#{?#{!:#{pane_floating_flag}},Horizontal Split,}' 'h' {split-window -h} '#{?#{!:#{pane_floating_flag}},Vertical Split,}' 'v' {split-window -v} '' '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Up,}' 'u' {swap-pane -U} '#{?#{&&:#{!:#{pane_floating_flag}},#{>:#{window_panes},1}},Swap Down,}' 'd' {swap-pane -D} '#{?pane_marked_set,,-}Swap Marked' 's' {swap-pane} '' 'Kill' 'X' {kill-pane} 'Respawn' 'R' {respawn-pane -k} '#{?pane_marked,Unmark,Mark}' 'm' {select-pane -m} '#{?#{>:#{window_panes},1},,-}#{?window_zoomed_flag,Unzoom,Zoom}' 'z' {resize-pane -Z} }",
    "bind -n MouseDown3Empty { display-menu -t= -xM -yM -T '#[align=centre]#{window_index}:#{window_name}'  'New Pane' 'p' {new-pane; join-pane} 'New Window' 'w' {new-window} }",
    "bind -n M-MouseDown3Empty { display-menu -t= -xM -yM -T '#[align=centre]#{window_index}:#{window_name}'  'New Pane' 'p' {new-pane; join-pane} 'New Window' 'w' {new-window} }",
    "bind -n MouseDown1ScrollbarUp { if -Ft= '#{pane_in_mode}' { send -X page-up } {copy-mode -u } }",
    "bind -n MouseDown1ScrollbarDown { if -Ft= '#{pane_in_mode}' { send -X page-down } {copy-mode -d } }",
    "bind -n MouseDrag1ScrollbarSlider { if -Ft= '#{pane_in_mode}' { send -X scroll-to-mouse } { copy-mode -S } }",
    "bind -Tcopy-mode C-Space { send -X begin-selection }",
    "bind -Tcopy-mode C-a { send -X start-of-line }",
    "bind -Tcopy-mode C-c { send -X cancel }",
    "bind -Tcopy-mode C-e { send -X end-of-line }",
    "bind -Tcopy-mode C-f { send -X cursor-right }",
    "bind -Tcopy-mode C-b { send -X cursor-left }",
    "bind -Tcopy-mode C-g { send -X clear-selection }",
    "bind -Tcopy-mode C-k { send -X copy-pipe-end-of-line-and-cancel }",
    "bind -Tcopy-mode C-l { send -X recentre-top-bottom }",
    "bind -Tcopy-mode M-l { send -X cursor-centre-horizontal }",
    "bind -Tcopy-mode C-n { send -X cursor-down }",
    "bind -Tcopy-mode C-o { send -X select-output }",
    "bind -Tcopy-mode C-p { send -X cursor-up }",
    "bind -Tcopy-mode C-r { command-prompt -P -T search -ip'(search up)' -I'#{pane_search_string}' { send -X search-backward-incremental -- '%%' } }",
    "bind -Tcopy-mode C-s { command-prompt -P -T search -ip'(search down)' -I'#{pane_search_string}' { send -X search-forward-incremental -- '%%' } }",
    "bind -Tcopy-mode C-v { send -X page-down }",
    "bind -Tcopy-mode C-w { send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode Escape { send -X cancel }",
    "bind -Tcopy-mode C-[ { send -X cancel }",
    "bind -Tcopy-mode Space { send -X page-down }",
    "bind -Tcopy-mode , { send -X jump-reverse }",
    "bind -Tcopy-mode \\; { send -X jump-again }",
    "bind -Tcopy-mode F { command-prompt -P -1p'(jump backward)' { send -X jump-backward -- '%%' } }",
    "bind -Tcopy-mode L { send -X line-numbers-toggle }",
    "bind -Tcopy-mode N { send -X search-reverse }",
    "bind -Tcopy-mode P { send -X toggle-position }",
    "bind -Tcopy-mode R { send -X rectangle-toggle }",
    "bind -Tcopy-mode T { command-prompt -P -1p'(jump to backward)' { send -X jump-to-backward -- '%%' } }",
    "bind -Tcopy-mode X { send -X set-mark }",
    "bind -Tcopy-mode e { if -F '#{selection_present}' { send -X open-selection } { send -X open-output } }",
    "bind -Tcopy-mode f { command-prompt -P -1p'(jump forward)' { send -X jump-forward -- '%%' } }",
    "bind -Tcopy-mode g { command-prompt -P -p'(goto line)' { send -X goto-line -- '%%' } }",
    "bind -Tcopy-mode n { send -X search-again }",
    "bind -Tcopy-mode q { send -X cancel }",
    "bind -Tcopy-mode r { send -X refresh-now }",
    "bind -Tcopy-mode t { command-prompt -P -1p'(jump to forward)' { send -X jump-to-forward -- '%%' } }",
    "bind -Tcopy-mode Home { send -X start-of-line }",
    "bind -Tcopy-mode End { send -X end-of-line }",
    "bind -Tcopy-mode MouseDown1Pane select-pane",
    "bind -Tcopy-mode MouseDrag1Pane { select-pane; send -X begin-selection }",
    "bind -Tcopy-mode MouseDragEnd1Pane { send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode WheelUpPane { select-pane; send -N5 -X scroll-up }",
    "bind -Tcopy-mode WheelDownPane { select-pane; send -N5 -X scroll-down }",
    "bind -Tcopy-mode DoubleClick1Pane { select-pane; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode TripleClick1Pane { select-pane; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode NPage { send -X page-down }",
    "bind -Tcopy-mode PPage { send -X page-up }",
    "bind -Tcopy-mode Up { send -X cursor-up }",
    "bind -Tcopy-mode Down { send -X cursor-down }",
    "bind -Tcopy-mode Left { send -X cursor-left }",
    "bind -Tcopy-mode Right { send -X cursor-right }",
    "bind -Tcopy-mode M-1 { command-prompt -P -Np'(repeat)' -I1 { send -N '%%' } }",
    "bind -Tcopy-mode M-2 { command-prompt -P -Np'(repeat)' -I2 { send -N '%%' } }",
    "bind -Tcopy-mode M-3 { command-prompt -P -Np'(repeat)' -I3 { send -N '%%' } }",
    "bind -Tcopy-mode M-4 { command-prompt -P -Np'(repeat)' -I4 { send -N '%%' } }",
    "bind -Tcopy-mode M-5 { command-prompt -P -Np'(repeat)' -I5 { send -N '%%' } }",
    "bind -Tcopy-mode M-6 { command-prompt -P -Np'(repeat)' -I6 { send -N '%%' } }",
    "bind -Tcopy-mode M-7 { command-prompt -P -Np'(repeat)' -I7 { send -N '%%' } }",
    "bind -Tcopy-mode M-8 { command-prompt -P -Np'(repeat)' -I8 { send -N '%%' } }",
    "bind -Tcopy-mode M-9 { command-prompt -P -Np'(repeat)' -I9 { send -N '%%' } }",
    "bind -Tcopy-mode M-< { send -X history-top }",
    "bind -Tcopy-mode M-> { send -X history-bottom }",
    "bind -Tcopy-mode M-R { send -X top-line }",
    "bind -Tcopy-mode M-b { send -X previous-word }",
    "bind -Tcopy-mode C-M-b { send -X previous-matching-bracket }",
    "bind -Tcopy-mode M-f { send -X next-word-end }",
    "bind -Tcopy-mode C-M-f { send -X next-matching-bracket }",
    "bind -Tcopy-mode M-m { send -X back-to-indentation }",
    "bind -Tcopy-mode M-r { send -X middle-line }",
    "bind -Tcopy-mode M-v { send -X page-up }",
    "bind -Tcopy-mode M-w { send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode M-x { send -X jump-to-mark }",
    "bind -Tcopy-mode 'M-{' { send -X previous-paragraph }",
    "bind -Tcopy-mode 'M-}' { send -X next-paragraph }",
    "bind -Tcopy-mode M-Up { send -X halfpage-up }",
    "bind -Tcopy-mode M-Down { send -X halfpage-down }",
    "bind -Tcopy-mode C-Up { send -X scroll-up }",
    "bind -Tcopy-mode C-Down { send -X scroll-down }",
    "bind -Tcopy-mode M-C-Up { send -X previous-prompt }",
    "bind -Tcopy-mode M-C-Down { send -X next-prompt }",
    "bind -Tcopy-mode-vi '#' { send -FX search-backward -- '#{copy_cursor_word}' }",
    "bind -Tcopy-mode-vi * { send -FX search-forward -- '#{copy_cursor_word}' }",
    "bind -Tcopy-mode-vi C-c { send -X cancel }",
    "bind -Tcopy-mode-vi C-d { send -X halfpage-down }",
    "bind -Tcopy-mode-vi C-e { send -X scroll-down }",
    "bind -Tcopy-mode-vi C-b { send -X page-up }",
    "bind -Tcopy-mode-vi C-f { send -X page-down }",
    "bind -Tcopy-mode-vi C-h { send -X cursor-left }",
    "bind -Tcopy-mode-vi C-j { send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode-vi Enter { send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode-vi C-u { send -X halfpage-up }",
    "bind -Tcopy-mode-vi C-v { send -X rectangle-toggle }",
    "bind -Tcopy-mode-vi C-y { send -X scroll-up }",
    "bind -Tcopy-mode-vi Escape { send -X clear-selection }",
    "bind -Tcopy-mode-vi C-[ { send -X clear-selection }",
    "bind -Tcopy-mode-vi Space { send -X begin-selection }",
    "bind -Tcopy-mode-vi '$' { send -X end-of-line }",
    "bind -Tcopy-mode-vi , { send -X jump-reverse }",
    "bind -Tcopy-mode-vi / { command-prompt -P -T search -p'(search down)' { send -X search-forward -- '%%' } }",
    "bind -Tcopy-mode-vi 0 { send -X start-of-line }",
    "bind -Tcopy-mode-vi 1 { command-prompt -P -Np'(repeat)' -I1 { send -N '%%' } }",
    "bind -Tcopy-mode-vi 2 { command-prompt -P -Np'(repeat)' -I2 { send -N '%%' } }",
    "bind -Tcopy-mode-vi 3 { command-prompt -P -Np'(repeat)' -I3 { send -N '%%' } }",
    "bind -Tcopy-mode-vi 4 { command-prompt -P -Np'(repeat)' -I4 { send -N '%%' } }",
    "bind -Tcopy-mode-vi 5 { command-prompt -P -Np'(repeat)' -I5 { send -N '%%' } }",
    "bind -Tcopy-mode-vi 6 { command-prompt -P -Np'(repeat)' -I6 { send -N '%%' } }",
    "bind -Tcopy-mode-vi 7 { command-prompt -P -Np'(repeat)' -I7 { send -N '%%' } }",
    "bind -Tcopy-mode-vi 8 { command-prompt -P -Np'(repeat)' -I8 { send -N '%%' } }",
    "bind -Tcopy-mode-vi 9 { command-prompt -P -Np'(repeat)' -I9 { send -N '%%' } }",
    "bind -Tcopy-mode-vi : { command-prompt -P -p'(goto line)' { send -X goto-line -- '%%' } }",
    "bind -Tcopy-mode-vi \\; { send -X jump-again }",
    "bind -Tcopy-mode-vi ? { command-prompt -P -T search -p'(search up)' { send -X search-backward -- '%%' } }",
    "bind -Tcopy-mode-vi A { send -X append-selection-and-cancel }",
    "bind -Tcopy-mode-vi B { send -X previous-space }",
    "bind -Tcopy-mode-vi D { send -X copy-pipe-end-of-line-and-cancel }",
    "bind -Tcopy-mode-vi E { send -X next-space-end }",
    "bind -Tcopy-mode-vi F { command-prompt -P -1p'(jump backward)' { send -X jump-backward -- '%%' } }",
    "bind -Tcopy-mode-vi G { send -X history-bottom }",
    "bind -Tcopy-mode-vi H { send -X top-line }",
    "bind -Tcopy-mode-vi J { send -X scroll-down }",
    "bind -Tcopy-mode-vi K { send -X scroll-up }",
    "bind -Tcopy-mode-vi L { send -X bottom-line }",
    "bind -Tcopy-mode-vi M { send -X middle-line }",
    "bind -Tcopy-mode-vi M-e { if -F '#{selection_present}' { send -X open-selection } { send -X open-output } }",
    "bind -Tcopy-mode-vi M-o { send -X select-output }",
    "bind -Tcopy-mode-vi N { send -X search-reverse }",
    "bind -Tcopy-mode-vi P { send -X toggle-position }",
    "bind -Tcopy-mode-vi T { command-prompt -P -1p'(jump to backward)' { send -X jump-to-backward -- '%%' } }",
    "bind -Tcopy-mode-vi V { send -X select-line }",
    "bind -Tcopy-mode-vi W { send -X next-space }",
    "bind -Tcopy-mode-vi X { send -X set-mark }",
    "bind -Tcopy-mode-vi ^ { send -X back-to-indentation }",
    "bind -Tcopy-mode-vi b { send -X previous-word }",
    "bind -Tcopy-mode-vi e { send -X next-word-end }",
    "bind -Tcopy-mode-vi f { command-prompt -P -1p'(jump forward)' { send -X jump-forward -- '%%' } }",
    "bind -Tcopy-mode-vi g { send -X history-top }",
    "bind -Tcopy-mode-vi h { send -X cursor-left }",
    "bind -Tcopy-mode-vi j { send -X cursor-down }",
    "bind -Tcopy-mode-vi k { send -X cursor-up }",
    "bind -Tcopy-mode-vi z { send -X scroll-middle }",
    "bind -Tcopy-mode-vi l { send -X cursor-right }",
    "bind -Tcopy-mode-vi n { send -X search-again }",
    "bind -Tcopy-mode-vi o { send -X other-end }",
    "bind -Tcopy-mode-vi q { send -X cancel }",
    "bind -Tcopy-mode-vi r { send -X refresh-now }",
    "bind -Tcopy-mode-vi t { command-prompt -P -1p'(jump to forward)' { send -X jump-to-forward -- '%%' } }",
    "bind -Tcopy-mode-vi v { send -X rectangle-toggle }",
    "bind -Tcopy-mode-vi w { send -X next-word }",
    "bind -Tcopy-mode-vi '{' { send -X previous-paragraph }",
    "bind -Tcopy-mode-vi '}' { send -X next-paragraph }",
    "bind -Tcopy-mode-vi % { send -X next-matching-bracket }",
    "bind -Tcopy-mode-vi Home { send -X start-of-line }",
    "bind -Tcopy-mode-vi End { send -X end-of-line }",
    "bind -Tcopy-mode-vi MouseDown1Pane { select-pane }",
    "bind -Tcopy-mode-vi MouseDrag1Pane { select-pane; send -X begin-selection }",
    "bind -Tcopy-mode-vi MouseDragEnd1Pane { send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode-vi WheelUpPane { select-pane; send -N5 -X scroll-up }",
    "bind -Tcopy-mode-vi WheelDownPane { select-pane; send -N5 -X scroll-down }",
    "bind -Tcopy-mode-vi DoubleClick1Pane { select-pane; send -X select-word; run -d0.3; send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode-vi TripleClick1Pane { select-pane; send -X select-line; run -d0.3; send -X copy-pipe-and-cancel }",
    "bind -Tcopy-mode-vi BSpace { send -X cursor-left }",
    "bind -Tcopy-mode-vi NPage { send -X page-down }",
    "bind -Tcopy-mode-vi PPage { send -X page-up }",
    "bind -Tcopy-mode-vi Up { send -X cursor-up }",
    "bind -Tcopy-mode-vi Down { send -X cursor-down }",
    "bind -Tcopy-mode-vi Left { send -X cursor-left }",
    "bind -Tcopy-mode-vi Right { send -X cursor-right }",
    "bind -Tcopy-mode-vi M-x { send -X jump-to-mark }",
    "bind -Tcopy-mode-vi C-Up { send -X scroll-up }",
    "bind -Tcopy-mode-vi C-Down { send -X scroll-down }",
];

/// Records defaults only after the queued built-in binding commands have run.
pub fn save_binding_defaults(bindings: &KeyBindings) {
    let tables = bindings.snapshot();
    for table in tables {
        table
            .table()
            .save_defaults();
        table.release();
    }
}

#[cfg(test)]
pub(super) mod tests {
    //! Key tables against a fresh binding fixture for each test.

    use std::cmp::Ordering;
    use std::rc::Rc;

    use bstr::BStr;
    use soma_kernel::key::key::KeyModifiers;
    use soma_kernel::sort::{SortCriteria, SortOrder};
    use soma_language::cmd_list::CmdList;

    use super::*;
    use crate::key_bindings::key_table::{KeyTable, key_binding_order};
    use crate::test_fixtures::CommandLists;

    mod retained_tables {
        use super::*;

        /// C key-bindings.c:154,173,328: same-name recreation leaves the retained allocation and bindings intact.
        #[test]
        fn recreation_does_not_change_a_retained_byte_table() {
            // Given
            let fixture = BindingFixture::new();
            let name = b"retained-\xff\0ignored";
            let key = Key::from_char('r');
            let commands = fixture.empty_list();
            fixture
                .bindings()
                .add(fixture.characters(), name, key, Some(b"note-\xfe"), true, Some(commands));
            let retained = KeyTableRef::lookup(fixture.bindings(), name, false).expect("bound table exists");

            // When
            fixture.remove_table(b"retained-\xff");
            let recreated = KeyTableRef::lookup(fixture.bindings(), name, true).expect("recreated table exists");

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

    fn bound_keys(table: &KeyTable) -> Vec<Key> {
        table
            .bindings()
            .iter()
            .map(KeyBinding::key)
            .collect()
    }

    /// The role-local state binding tests need without a composition root: the name map, the list state a
    /// binding's commands are built with, and the character table binding logs borrow.
    pub(crate) struct BindingFixture {
        bindings: KeyBindings,
        lists: CommandLists,
        characters: LoggedCharacterTable,
    }

    impl BindingFixture {
        /// An empty name map with a fresh role's list state, as a new role starts.
        pub(crate) fn new() -> Self {
            Self {
                bindings: KeyBindings::new(),
                lists: CommandLists::default(),
                characters: LoggedCharacterTable::default(),
            }
        }

        pub(crate) fn bindings(&self) -> &KeyBindings {
            &self.bindings
        }

        pub(crate) fn characters(&self) -> &LoggedCharacterTable {
            &self.characters
        }

        /// An empty command list built with this role's list state, as a binding's commands are.
        pub(crate) fn empty_list(&self) -> Rc<CmdList> {
            Rc::new(
                self.lists
                    .empty(),
            )
        }

        /// Binds `key` to a new empty command list and returns the test's own share of that list, so the list
        /// outlives the binding and its count shows whether the binding gave its share back.
        pub(crate) fn bind(&self, table: &[u8], key: Key, note: Option<&[u8]>, repeat: bool) -> Rc<CmdList> {
            let list = self.empty_list();
            self.bindings
                .add(&self.characters, table, key, note, repeat, Some(Rc::clone(&list)));
            list
        }

        /// The listed table `name`, without creating it.
        pub(crate) fn table(&self, name: &[u8]) -> Option<KeyTableRef> {
            KeyTableRef::lookup(&self.bindings, name, false)
        }

        /// Listed table names that start with `prefix`, in list order.
        fn listed_tables(&self, prefix: &[u8]) -> Vec<Vec<u8>> {
            KeyTableRef::all(&self.bindings)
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

        /// Removes `name` from the map as client-side table removal does when no client uses the table: the map
        /// gives up its owner, and nothing else resets.
        pub(crate) fn remove_table(&self, name: &[u8]) {
            let Some(removed) = self
                .bindings
                .take_table(name)
            else {
                return;
            };
            removed.release();
        }
    }

    #[test]
    fn sorted_bindings_are_owned_and_break_table_ties_by_key() {
        use soma_kernel::sort::SortOrder;
        let fixture = BindingFixture::new();
        for key in ['c', 'a', 'b'] {
            fixture.bind(b"sorted", Key::from_char(key), None, false);
        }
        let table_ref = fixture
            .table(b"sorted")
            .unwrap();
        let table = table_ref.table();
        let mut criteria = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
        let bindings = table.sorted_bindings(&criteria);
        assert_eq!(
            bindings
                .iter()
                .map(KeyBinding::key)
                .collect::<Vec<_>>(),
            ['a', 'b', 'c'].map(Key::from_char)
        );
        criteria.set_reversed(1);
        assert_eq!(
            table
                .sorted_bindings(&criteria)
                .iter()
                .map(KeyBinding::key)
                .collect::<Vec<_>>(),
            ['c', 'b', 'a'].map(Key::from_char)
        );
        fixture
            .bindings()
            .remove_binding(fixture.characters(), b"sorted", Key::from_char('b'));
        assert_eq!(bindings.len(), 3, "the returned snapshot does not borrow the table");
        assert_eq!(
            table
                .bindings()
                .len(),
            2
        );
    }

    /// Reads one binding without retaining a table borrow across mutations.
    pub(crate) fn read_binding<R>(table: &KeyTable, key: Key, read: impl FnOnce(&KeyBinding) -> R) -> R {
        let bindings = table.bindings_ref();
        read(
            bindings
                .get(&key)
                .expect("test binding exists"),
        )
    }

    #[test]
    fn add_lookup_replace_and_remove() {
        let fixture = BindingFixture::new();
        {
            let name = b"kbt-lookup";
            let key = Key::from_char('a') | KeyModifiers::CTRL;
            let first = fixture.bind(name, key | KeyModifiers::SENT, Some(b"first note"), true);

            let table_reference = fixture
                .table(name)
                .expect("adding a binding creates its table");
            let table = table_reference.table();
            assert!(
                table
                    .binding_cloned(key | KeyModifiers::SENT)
                    .is_none(),
                "bindings are stored without flag bits"
            );
            assert!(
                table
                    .binding_cloned(key)
                    .is_some()
            );
            read_binding(table, key, |binding| {
                assert_eq!(binding.key(), key);
                assert!(Rc::ptr_eq(binding.command_list(), &first));
                assert_eq!(binding.note(), Some(BStr::new(b"first note")));
                assert_eq!(binding.table_name(), BStr::new(name));
                assert!(binding.repeat());
            });
            assert_eq!(Rc::strong_count(&first), 2);

            // No commands: only the note and repeat flag change.
            fixture
                .bindings()
                .add(fixture.characters(), name, key, Some(b"second note"), false, None);
            assert!(
                table
                    .binding_cloned(key)
                    .is_some()
            );
            read_binding(table, key, |binding| {
                assert_eq!(binding.note(), Some(BStr::new(b"second note")));
                assert!(binding.repeat());
                assert!(Rc::ptr_eq(binding.command_list(), &first));
            });

            let second = fixture.bind(name, key, None, false);
            assert_eq!(Rc::strong_count(&first), 1, "the replaced binding gave its list back");
            read_binding(table, key, |binding| {
                assert!(Rc::ptr_eq(binding.command_list(), &second));
                assert_eq!(binding.note(), None);
                assert!(!binding.repeat());
            });

            fixture
                .bindings()
                .remove_binding(fixture.characters(), name, key | KeyModifiers::SENT);
            assert_eq!(Rc::strong_count(&second), 1, "the removed binding gave its list back");
            assert!(
                fixture
                    .table(name)
                    .is_none(),
                "a table left with no bindings and no defaults is dropped"
            );
        }
    }

    #[test]
    fn tables_list_in_strcmp_order() {
        let fixture = BindingFixture::new();
        let names: [&[u8]; 5] =
            [b"kbt-order-b", b"kbt-order-\xc3", b"kbt-order-B", b"kbt-order-ab", b"kbt-order-a"];
        let lists: Vec<_> = names
            .iter()
            .map(|name| fixture.bind(name, Key::from_char('x'), None, false))
            .collect();

        // Unsigned byte order: upper case before lower, a prefix before its
        // extensions, and bytes above 0x7f last.
        let expected: Vec<Vec<u8>> =
            [&b"kbt-order-B"[..], b"kbt-order-a", b"kbt-order-ab", b"kbt-order-b", b"kbt-order-\xc3"]
                .iter()
                .map(|name| name.to_vec())
                .collect();
        assert_eq!(fixture.listed_tables(b"kbt-order-"), expected);

        for (name, list) in names
            .iter()
            .zip(lists)
        {
            fixture.remove_table(name);
            assert_eq!(Rc::strong_count(&list), 1);
        }
        assert!(
            fixture
                .listed_tables(b"kbt-order-")
                .is_empty()
        );
    }

    #[test]
    fn bindings_iterate_by_whole_key_code() {
        let fixture = BindingFixture::new();
        let name = b"kbt-keys";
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
            .map(|key| fixture.bind(name, *key, None, false))
            .collect();

        // C compared the whole key code, so modifiers sort above every
        // unmodified key and mouse keys sit between by their type bits.
        let mut expected = keys.to_vec();
        expected.sort_by_key(|key| u64::from(*key));
        let table = fixture
            .table(name)
            .expect("bound table exists");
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
        fixture.remove_table(name);
        for list in lists {
            assert_eq!(Rc::strong_count(&list), 1);
        }
    }

    #[test]
    fn reset_returns_bindings_to_their_defaults() {
        let fixture = BindingFixture::new();
        {
            let name = b"kbt-reset";
            let kept = Key::from_char('k');
            let changed = Key::from_char('c');
            let added = Key::from_char('n');
            let kept_list = fixture.bind(name, kept, Some(b"kept"), true);
            let default_list = fixture.bind(name, changed, Some(b"default"), false);
            let table_reference = fixture
                .table(name)
                .expect("bound table exists");
            let table = table_reference.table();
            table.save_defaults();
            assert_eq!(Rc::strong_count(&default_list), 3, "the default shares the list");

            let user_list = fixture.bind(name, changed, None, true);
            let added_list = fixture.bind(name, added, None, false);

            fixture
                .bindings()
                .reset_binding(fixture.characters(), name, changed);
            assert!(
                table
                    .binding_cloned(changed)
                    .is_some(),
                "reset keeps the binding"
            );
            read_binding(table, changed, |binding| {
                assert!(Rc::ptr_eq(binding.command_list(), &default_list));
                assert_eq!(binding.note(), Some(BStr::new(b"default")));
                assert!(!binding.repeat());
            });
            assert_eq!(Rc::strong_count(&user_list), 1);
            assert_eq!(Rc::strong_count(&default_list), 3);

            fixture
                .bindings()
                .reset_binding(fixture.characters(), name, added);
            assert!(
                table
                    .binding_cloned(added)
                    .is_none(),
                "no default: reset unbinds"
            );
            assert_eq!(Rc::strong_count(&added_list), 1);

            fixture
                .bindings()
                .remove_binding(fixture.characters(), name, kept);
            fixture
                .bindings()
                .remove_binding(fixture.characters(), name, changed);
            assert_eq!(bound_keys(table), Vec::<Key>::new());
            assert!(
                fixture
                    .table(name)
                    .expect("defaults keep the table listed")
                    .ptr_eq(&table_reference)
            );

            let rebound_list = fixture.bind(name, kept, None, false);
            fixture
                .bindings()
                .reset_binding(fixture.characters(), name, kept);
            read_binding(table, kept, |binding| {
                assert!(Rc::ptr_eq(binding.command_list(), &kept_list));
                assert_eq!(binding.note(), Some(BStr::new(b"kept")));
                assert!(binding.repeat());
            });

            drop(table_reference);
            fixture.remove_table(name);
            for list in [kept_list, default_list, user_list, added_list, rebound_list] {
                assert_eq!(Rc::strong_count(&list), 1);
            }
        }
    }

    #[test]
    fn repeated_default_snapshots_keep_the_original_list() {
        let fixture = BindingFixture::new();
        let key = Key::from_char('x');
        let original = fixture.bind(b"snapshot", key, Some(b"original"), false);
        let table = fixture
            .table(b"snapshot")
            .unwrap();
        save_binding_defaults(fixture.bindings());
        assert_eq!(Rc::strong_count(&original), 3);
        let replacement = fixture.bind(b"snapshot", key, None, true);
        save_binding_defaults(fixture.bindings());
        assert_eq!(Rc::strong_count(&original), 2);
        assert_eq!(Rc::strong_count(&replacement), 2);
        fixture
            .bindings()
            .reset_binding(fixture.characters(), b"snapshot", key);
        read_binding(table.table(), key, |binding| {
            assert!(Rc::ptr_eq(binding.command_list(), &original));
            assert_eq!(binding.note(), Some(BStr::new(b"original")));
            assert!(!binding.repeat());
        });
        assert_eq!(Rc::strong_count(&original), 3);
        assert_eq!(Rc::strong_count(&replacement), 1);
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
        let fixture = BindingFixture::new();
        {
            let name = b"kbt-has-repeat";
            let lists = [
                fixture.bind(name, Key::from_char('a'), None, false),
                fixture.bind(name, Key::from_char('b'), None, true),
            ];
            let table = fixture
                .table(name)
                .expect("bound table exists");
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
            fixture.remove_table(name);
            for list in lists {
                assert_eq!(Rc::strong_count(&list), 1);
            }
        }
    }

    #[test]
    fn byte_table_and_binding_accessors_preserve_raw_names() {
        let fixture = BindingFixture::new();
        {
            let full_name = b"kbt-bytes-\xff\0ignored";
            let visible_name = b"kbt-bytes-\xff";
            assert!(KeyTableRef::lookup(fixture.bindings(), b"", false).is_none());
            assert!(KeyTableRef::lookup(fixture.bindings(), b"kbt-bytes-missing", false).is_none());

            let table = KeyTableRef::lookup(fixture.bindings(), full_name, true).expect("table created");
            assert_eq!(
                table
                    .table()
                    .name(),
                BStr::new(visible_name)
            );
            assert!(
                KeyTableRef::lookup(fixture.bindings(), visible_name, false)
                    .expect("table exists")
                    .ptr_eq(&table)
            );

            let name = b"kbt-bytes-\xff";
            let list = fixture.bind(name, Key::from_char('b'), Some(b"note-\xfe"), false);
            {
                let mut bindings = table
                    .table()
                    .bindings_mut();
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
            fixture.remove_table(name);
            assert_eq!(Rc::strong_count(&list), 1);
        }
    }

    #[test]
    fn table_case_whole_keys_and_modifiers_keep_c_comparison() {
        let fixture = BindingFixture::new();
        let plain = Key::from_char('a');
        let modified = plain | KeyModifiers::CTRL;
        for (table, key) in [(b"Alpha".as_slice(), plain), (b"alpha", modified), (b"Beta", plain)] {
            fixture
                .bindings()
                .add(fixture.characters(), table, key, None, false, Some(fixture.empty_list()));
        }
        let binding = |name: &[u8], key| {
            KeyTableRef::lookup(fixture.bindings(), name, false)
                .unwrap()
                .table()
                .binding_cloned(key)
                .unwrap()
        };
        let left = binding(b"Alpha", plain);
        let right = binding(b"alpha", modified);
        let other = binding(b"Beta", plain);
        let mut criteria = SortCriteria::new(SortOrder::SORT_NAME, 0, &[]);
        assert_eq!(key_binding_order(&left, &right, &criteria), Ordering::Less);
        assert_eq!(key_binding_order(&left, &other, &criteria), Ordering::Less);
        criteria.set_order(SortOrder::SORT_INDEX);
        assert_eq!(key_binding_order(&left, &right, &criteria), Ordering::Less);
        criteria.set_order(SortOrder::SORT_MODIFIER);
        // Modifier bits above bit 32 still participate in the comparison.
        assert_eq!(key_binding_order(&left, &right, &criteria), Ordering::Less);
        criteria.set_reversed(1);
        assert_eq!(key_binding_order(&left, &right, &criteria), Ordering::Greater);
    }

    mod deep_lists {
        use std::rc::Rc;

        use soma_kernel::error::Message;
        use soma_kernel::key::key::Key;
        use soma_language::arg_string::ArgString;
        use soma_language::arg_value::ArgValue;
        use soma_language::catalogue::registration;
        use soma_language::cmd_list::CmdList;
        use soma_language::cmd_parse_flags::CmdParseFlags;
        use soma_platform::text_diagnostics::LoggedCharacterTable;
        use soma_test_harness::child_test::run_deep_stack;

        use super::KeyBindings;
        use crate::test_fixtures::CommandLists;

        const DEPTH: usize = 10_000;
        const SOURCE: &[u8] = b"deep-\xfe.conf";
        const FLAGS: CmdParseFlags = CmdParseFlags::PARSE_ONLY.union(CmdParseFlags::NO_ALIAS);

        fn singleton(fixture: &CommandLists, values: &mut [ArgValue], line: u32) -> CmdList {
            let mut list = fixture.empty();
            registration::append_parsed(&mut list, values, Some(Rc::from(SOURCE)), line, FLAGS)
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
            list
        }

        // Bottom-up construction keeps parser building out of the drop being measured.
        fn chain(fixture: &CommandLists, depth: usize, leaf: &[u8]) -> Rc<CmdList> {
            let mut list = Rc::new(singleton(
                fixture,
                &mut [ArgValue::from("send-keys"), ArgValue::String(ArgString::from(leaf))],
                23,
            ));
            for _ in 0..depth {
                list = Rc::new(singleton(
                    fixture,
                    &mut [ArgValue::from("bind-key"), ArgValue::from("x"), ArgValue::from(list)],
                    17,
                ));
            }
            list
        }

        /// Given a deep bound list, removing its last binding releases the original allocation iteratively.
        #[test]
        fn deep_final_binding_drop() {
            run_deep_stack(concat!(module_path!(), "::deep_final_binding_drop"), || {
                let fixture = CommandLists::default();
                let bindings = KeyBindings::new();
                let characters = LoggedCharacterTable::default();
                let list = chain(&fixture, DEPTH, b"leaf");
                let weak = Rc::downgrade(&list);
                let key = Key::from_char('x');
                bindings.add(&characters, b"deep", key, None, false, Some(list));
                assert_eq!(weak.strong_count(), 1);
                eprintln!("TRACE final binding drop before depth={DEPTH}");
                bindings.remove_binding(&characters, b"deep", key);
                eprintln!("TRACE final binding drop after");
                assert!(
                    weak.upgrade()
                        .is_none()
                );
            });
        }
    }
}
