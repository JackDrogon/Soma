use crate::app::log::LogBytes;
use crate::app::server::{clients as server_clients, current_time};
use crate::app::server_client::client;
use crate::app::server_client::{server_client_set_key_table, server_client_update_theme_colours};
use crate::app::server_fn::server_redraw_client;
use crate::app::tmux::{checkshell_bytes, global_options, global_s_options, global_w_options};
use crate::command::arguments::Args;
use crate::command::cmd::{CmdList, cmd_list, cmd_list_print};
use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::cmd_parse_from_string;
use crate::config::key_string::Key;
use crate::config::options_table::{
    OPTION_NAME_ALIASES, OPTIONS_TABLE, OptionDef, OptionFlags, OptionKind, OptionScope,
};
use crate::events::hooks::hooks_monitor_free;
use crate::format::format_tree;
use crate::mux::alerts::alerts_reset_all;
use crate::mux::layout::layout_fix_panes;
use crate::mux::model::{ModelHandle, PaneKey};
use crate::mux::resize::recalculate_sizes;
use crate::mux::session::{session, session_update_history, sessions_first, sessions_next};
use crate::mux::window::{
    window, window_pane, window_pane_default_cursor, window_pane_scrollbar_hide, window_pane_tree_first,
    window_pane_tree_next, windows_first, windows_next,
};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_c_string};
use crate::platform::compat::strtonum::strtonum_bytes;
use crate::platform::libc_bindings::{fnmatch, free};
use crate::terminal::colour::{Colour, colour_tostring};
use crate::terminal::grid::grid_default_cell;
use crate::terminal::input::input_set_buffer_size;
use crate::terminal::style::{Style, pane_scrollbar_style, style_parse, style_parse_colour};
use crate::terminal::tty::{TtyFlags, tty_invalidate};
use crate::terminal::tty_keys::tty_keys_build;
use crate::terminal::utf8::utf8_update_width_cache;
use crate::ui::screen_redraw::redraw_invalidate_all_scenes;
use crate::ui::status::{status_timer_start_all, status_update_cache};
use crate::ui::window_border::window_set_fill_cells;
use bstr::{BStr, BString};
use core::ffi::c_char;
use nix::errno::Errno;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, TryReserveError};
use std::ffi::{CStr, CString};
use std::ops::Bound;
use std::ptr;
use std::rc::Rc;

/// One option tree: the options set at one scope, and the scope a name that is
/// not set here is looked up in.
pub struct OptionStore {
    /// Ordered by name bytes, the order C's `strcmp` tree listed them in.
    entries: BTreeMap<CString, Box<OptionEntry>>,
    /// `None` for the global trees and standalone trees.
    parent: Option<OptionParent>,
}

impl OptionStore {
    /// The tree this one defers to now; null for a tree without a parent.
    pub fn parent(&self) -> *mut OptionStore {
        let Some(parent) = self.parent else {
            return ptr::null_mut();
        };
        // SAFETY: option trees live on the server thread that owns the globals and
        // the model. A pane frees its tree before it leaves the registry, so the
        // pane is registered and its model alive here, and the pane's window
        // storage is kept while the pane refers to it.
        unsafe {
            match parent {
                OptionParent::GlobalSession => global_s_options,
                OptionParent::GlobalWindow => global_w_options,
                OptionParent::PaneWindow {
                    model,
                    pane,
                } => {
                    let pane = model.with_registry(|registry| {
                        let stored = registry
                            .pane(pane)
                            .expect("pane options outlive their pane");
                        (stored as *const window_pane).cast_mut()
                    });
                    let pane = &*pane;
                    let window = &*pane.window();
                    window.options
                }
            }
        }
    }

    /// Finds this tree's entry for a byte name, including an accepted old name.
    pub fn get_only(&mut self, name: &[u8]) -> *mut OptionEntry {
        let name = options_copied_bytes(c_string_bytes(name));
        self.get_only_cstr(&name)
    }

    /// Finds the nearest entry for a byte name in this tree or its current parents.
    pub fn get(&mut self, name: &[u8]) -> *mut OptionEntry {
        let name = options_copied_bytes(c_string_bytes(name));
        self.get_cstr(&name)
    }

    /// Clones the string value resolved through the current parent chain.
    pub fn string(&mut self, name: &[u8]) -> BString {
        let name = options_copied_bytes(c_string_bytes(name));
        let entry = self.required_entry_cstr(&name);
        if !entry.is_string() {
            crate::fatalx!("option {} is not a string", LogBytes(name.to_bytes()));
        }
        let value = entry
            .value
            .string()
            .to_bytes();
        BString::new(value.to_vec())
    }

    /// Returns the number value resolved through the current parent chain.
    pub fn number(&mut self, name: &[u8]) -> i64 {
        let name = options_copied_bytes(c_string_bytes(name));
        self.number_cstr(&name)
    }

    fn number_cstr(&mut self, name: &CStr) -> i64 {
        let entry = self.required_entry_cstr(name);
        if !entry.is_number() {
            crate::fatalx!("option {} is not a number", LogBytes(name.to_bytes()));
        }
        entry
            .value
            .number()
    }

    /// Returns the command-list handle resolved through the current parent chain.
    pub fn command(&mut self, name: &[u8]) -> *mut cmd_list {
        let name = options_copied_bytes(c_string_bytes(name));
        self.command_cstr(&name)
    }

    fn command_cstr(&mut self, name: &CStr) -> *mut cmd_list {
        let entry = self.required_entry_cstr(name);
        if !entry.is_command() {
            crate::fatalx!("option {} is not a command", LogBytes(name.to_bytes()));
        }
        entry
            .value
            .command()
    }

    /// Sets a string from raw bytes, preserving the existing append and cache path.
    pub fn set_string(&mut self, name: &[u8], value: impl AsRef<[u8]>, append: bool) -> *mut OptionEntry {
        let name = options_copied_bytes(c_string_bytes(name));
        self.set_string_cstr(&name, c_string_bytes(value.as_ref()), append)
    }

    /// Sets a number through the same entry-creation path as the legacy setter.
    pub fn set_number(&mut self, name: &[u8], value: i64) -> *mut OptionEntry {
        let name = options_copied_bytes(c_string_bytes(name));
        self.set_number_cstr(&name, value)
    }

    fn get_only_cstr(&mut self, name: &CStr) -> *mut OptionEntry {
        self.entry_only_mut_cstr(name)
            .map_or(ptr::null_mut(), ptr::from_mut)
    }

    fn entry_only_cstr(&self, name: &CStr) -> Option<&OptionEntry> {
        if let Some(entry) = self
            .entries
            .get(name)
        {
            return Some(entry);
        }
        self.entries
            .get(options_map_name(name))
            .map(Box::as_ref)
    }

    fn entry_only_mut_cstr(&mut self, name: &CStr) -> Option<&mut OptionEntry> {
        if self
            .entries
            .contains_key(name)
        {
            return self
                .entries
                .get_mut(name)
                .map(Box::as_mut);
        }
        self.entries
            .get_mut(options_map_name(name))
            .map(Box::as_mut)
    }

    fn get_cstr(&mut self, name: &CStr) -> *mut OptionEntry {
        let mut tree = ptr::from_mut(self);
        // SAFETY: every parent pointer is resolved from the live server-owned option trees.
        while let Some(store) = unsafe { tree.as_mut() } {
            let parent = store.parent();
            let entry = store.get_only_cstr(name);
            if !entry.is_null() {
                return entry;
            }
            tree = parent;
        }
        ptr::null_mut()
    }

    fn required_cstr(&mut self, name: &CStr) -> *mut OptionEntry {
        let entry = self.get_cstr(name);
        if entry.is_null() {
            crate::fatalx!("missing option {}", LogBytes(name.to_bytes()));
        }
        entry
    }

    fn required_entry_cstr(&mut self, name: &CStr) -> &mut OptionEntry {
        let entry = self.required_cstr(name);
        // SAFETY: `required_cstr` returned an entry owned by this tree or a live parent.
        unsafe { &mut *entry }
    }

    fn own_entry_cstr(&mut self, name: &CStr) -> *mut OptionEntry {
        let existing = self.get_only_cstr(name);
        if !existing.is_null() {
            return existing;
        }
        // SAFETY: this store is live, and the parent schema definition is static.
        unsafe {
            let definition = options_parent_table_entry(self, name);
            options_default(ptr::from_mut(self), definition)
        }
    }

    fn set_string_cstr(&mut self, name: &CStr, value: &[u8], append: bool) -> *mut OptionEntry {
        let existing = self.entry_only_cstr(name);
        let text = if let Some(existing) = existing.filter(|entry| append && entry.is_string()) {
            let separator = existing
                .definition
                .and_then(|definition| definition.separator)
                .unwrap_or(c"")
                .to_bytes();
            options_owned_string(
                try_build_c_string(|message| {
                    message.bytes(
                        existing
                            .value
                            .string()
                            .to_bytes(),
                    );
                    message.bytes(separator);
                    message.bytes(value);
                }),
                "xvasprintf",
            )
        } else {
            options_copied_bytes(value)
        };
        let entry = if existing.is_some() {
            self.get_only_cstr(name)
        } else if is_user_option(name) {
            options_add(self, name, None)
        } else {
            self.own_entry_cstr(name)
        };
        let entry_ref = self
            .entry_only_mut_cstr(name)
            .expect("the string setter created its entry");
        if !entry_ref.is_string() {
            crate::fatalx!("option {} is not a string", LogBytes(name.to_bytes()));
        }
        entry_ref.value = OptionValue::String(text);
        entry_ref.cached = false;
        entry
    }

    fn set_number_cstr(&mut self, name: &CStr, value: i64) -> *mut OptionEntry {
        options_refuse_user_option(name);
        let entry = self.own_entry_cstr(name);
        let entry_ref = self
            .entry_only_mut_cstr(name)
            .expect("the number setter created its entry");
        if !entry_ref.is_number() {
            crate::fatalx!("option {} is not a number", LogBytes(name.to_bytes()));
        }
        entry_ref.value = OptionValue::Number(value);
        entry
    }
}

/// The tree a tree defers to, named by its owner rather than by address so it
/// is resolved at lookup time.
#[derive(Clone, Copy)]
pub enum OptionParent {
    /// The global session tree, under every session's tree.
    GlobalSession,
    /// The global window tree, under every window's tree.
    GlobalWindow,
    /// The tree of whichever window holds this pane. Moving the pane to another
    /// window moves its parent with it, as C's `options_set_parent` did.
    PaneWindow {
        model: ModelHandle,
        pane: PaneKey,
    },
}

/// One option set in a tree. Consumers hold it by pointer, so the store boxes it.
pub struct OptionEntry {
    owner: *mut OptionStore,
    name: CString,
    /// The schema entry; `None` for a user (`@`) option.
    definition: Option<&'static OptionDef>,
    value: OptionValue,
    /// Whether `style` holds the parsed value, which it can only when the value
    /// has no format to expand.
    cached: bool,
    style: Style,
    /// Declared after `value` so the value is released first, as C did.
    monitor_data: MonitorData,
    fire_count: u32,
    fire_time: i64,
}

impl OptionEntry {
    /// Clones the option name bytes held by this entry.
    pub fn name(&self) -> BString {
        BString::new(
            self.name
                .to_bytes()
                .to_vec(),
        )
    }

    /// Finds an array item by byte key, returning the stable item handle.
    pub fn array_item(&mut self, key: &[u8]) -> *mut OptionArrayItem {
        let key = options_copied_bytes(c_string_bytes(key));
        self.array_item_cstr(&key)
    }

    fn array_item_cstr(&mut self, key: &CStr) -> *mut OptionArrayItem {
        if !self.is_array() {
            return ptr::null_mut();
        }
        let Ok(key) = ArrayKey::try_from(key) else {
            return ptr::null_mut();
        };
        options_array_item(self, &key)
    }

    /// Finds an array item by numeric index, returning the stable item handle.
    pub fn array_item_at(&mut self, index: u32) -> *mut OptionArrayItem {
        if !self.is_array() {
            return ptr::null_mut();
        }
        options_array_item(self, &ArrayKey::Index(index))
    }

    /// Whether the value is an array of items.
    #[inline]
    fn is_array(&self) -> bool {
        self.definition
            .is_some_and(|definition| {
                definition
                    .flags
                    .contains(OptionFlags::ARRAY)
            })
    }

    /// Whether the value is a string: every user option, and string schema options.
    #[inline]
    fn is_string(&self) -> bool {
        self.definition
            .is_none_or(|definition| definition.kind == OptionKind::String)
    }

    /// Whether the value is a number, which key, colour, flag and choice options store too.
    #[inline]
    fn is_number(&self) -> bool {
        self.definition
            .is_some_and(|definition| {
                matches!(
                    definition.kind,
                    OptionKind::Number
                        | OptionKind::Key
                        | OptionKind::Colour
                        | OptionKind::Flag
                        | OptionKind::Choice
                )
            })
    }

    #[inline]
    fn is_command(&self) -> bool {
        self.definition
            .is_some_and(|definition| definition.kind == OptionKind::Command)
    }
}

/// The hook monitor an entry owns, released with the entry.
struct MonitorData(*mut ::core::ffi::c_void);

impl Drop for MonitorData {
    fn drop(&mut self) {
        if !self
            .0
            .is_null()
        {
            // SAFETY: a non-null pointer is the monitor `hooks` handed this entry and
            // did not take back; the entry is its only owner.
            unsafe { hooks_monitor_free(self.0) };
        }
    }
}

/// A stored option value. Which variant an entry holds follows from its schema
/// entry (see [`OptionValue::empty`]); an array item holds the scalar variant of
/// its entry's kind.
enum OptionValue {
    String(CString),
    /// Number, key, colour, flag and choice options.
    Number(i64),
    /// A command list, shared with the hooks queued from it; `None` when a
    /// default did not parse.
    Command(Option<Rc<CmdList>>),
    Array(BTreeMap<ArrayKey, Box<OptionArrayItem>>),
}

impl OptionValue {
    /// What an entry holds before its first assignment: C's zeroed union read as
    /// the kind its schema entry gives it. A string starts empty rather than
    /// null; every path assigns it before it is read.
    fn empty(definition: Option<&OptionDef>) -> Self {
        match definition {
            Some(definition)
                if definition
                    .flags
                    .contains(OptionFlags::ARRAY) =>
            {
                Self::Array(BTreeMap::new())
            }
            Some(definition) if definition.kind == OptionKind::Command => Self::Command(None),
            Some(definition) if definition.kind != OptionKind::String => Self::Number(0),
            _ => Self::String(CString::default()),
        }
    }

    fn string(&self) -> &CStr {
        match self {
            Self::String(string) => string,
            _ => unreachable!("option value is not a string"),
        }
    }

    fn number(&self) -> i64 {
        match self {
            Self::Number(number) => *number,
            _ => unreachable!("option value is not a number"),
        }
    }

    /// The list as the borrowed handle the queue and printers take; null when
    /// there is none.
    fn command(&self) -> *mut cmd_list {
        match self {
            Self::Command(list) => list
                .as_ref()
                .map_or(ptr::null_mut(), |list| Rc::as_ptr(list).cast_mut()),
            _ => unreachable!("option value is not a command"),
        }
    }

    fn array(&self) -> &BTreeMap<ArrayKey, Box<OptionArrayItem>> {
        match self {
            Self::Array(items) => items,
            _ => unreachable!("option value is not an array"),
        }
    }

    fn array_mut(&mut self) -> &mut BTreeMap<ArrayKey, Box<OptionArrayItem>> {
        match self {
            Self::Array(items) => items,
            _ => unreachable!("option value is not an array"),
        }
    }
}

/// An array item's key, ordered as C's `options_array_cmp` ordered them: indexes
/// by value, then names byte-wise.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum ArrayKey {
    Index(u32),
    Name(CString),
}

impl TryFrom<&CStr> for ArrayKey {
    type Error = ();

    /// An all-digit key is an index and must fit `u32`, as `strtonum` required;
    /// leading zeros name the same index. Any other non-empty key is a name.
    fn try_from(key: &CStr) -> Result<Self, ()> {
        let bytes = key.to_bytes();
        if bytes.is_empty() {
            return Err(());
        }
        if !bytes
            .iter()
            .all(u8::is_ascii_digit)
        {
            return Ok(Self::Name(key.to_owned()));
        }
        std::str::from_utf8(bytes)
            .ok()
            .and_then(|digits| {
                digits
                    .parse()
                    .ok()
            })
            .map(Self::Index)
            .ok_or(())
    }
}

/// The key as consumers read it back: C's `%u` for an index, the name otherwise.
impl From<&ArrayKey> for CString {
    fn from(key: &ArrayKey) -> Self {
        match key {
            ArrayKey::Index(index) => CString::new(index.to_string()).expect("decimal digits contain no NUL"),
            ArrayKey::Name(name) => name.clone(),
        }
    }
}

/// One array item. Consumers hold it by pointer, so the array boxes it to keep
/// its address while other items come and go.
pub struct OptionArrayItem {
    /// The entry whose array holds this item, so iteration can continue from an item.
    entry: *mut OptionEntry,
    /// The key as consumers read it back.
    key: CString,
    value: OptionValue,
}

impl OptionArrayItem {
    /// Clones the canonical key bytes held by this item.
    pub fn key(&self) -> BString {
        BString::new(
            self.key
                .to_bytes()
                .to_vec(),
        )
    }

    /// Clones the string bytes held by this item.
    pub fn string(&self) -> BString {
        let value = self
            .value
            .string()
            .to_bytes();
        BString::new(value.to_vec())
    }

    /// Returns the number held by this item.
    pub fn number(&self) -> i64 {
        self.value
            .number()
    }

    /// Returns the command-list handle held by this item.
    pub fn command(&self) -> *mut cmd_list {
        self.value
            .command()
    }
}

/// Why an option could not be set, found or scoped: the text tmux shows the user.
///
/// A C string rather than `str`: the text quotes the user's value, which need not be UTF-8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionError(CString);

impl OptionError {
    /// The message, as tmux prints it.
    #[inline]
    #[must_use]
    pub fn message(&self) -> &CStr {
        &self.0
    }

    /// Builds one message under the allocation policy of the `xasprintf` it replaces.
    fn new(build: impl FnOnce(&mut ByteWriter)) -> Self {
        // SAFETY: `build` is a safe closure; any pointer it appends was vouched for by
        // the unsafe block that appended it.
        Self(build_c_string_or_fatal(build))
    }

    /// `what: value`, the shape of most option errors.
    fn quoting(what: &str, value: &[u8]) -> Self {
        Self::new(|message| {
            message.bytes(what.as_bytes());
            message.bytes(b": ");
            message.bytes(value);
        })
    }
}

impl From<&str> for OptionError {
    fn from(message: &str) -> Self {
        Self::new(|writer| writer.bytes(message.as_bytes()))
    }
}

/// Why [`options_match_get`] names no option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionMatchError {
    /// No option has this name or prefix, or the array key is malformed.
    Unknown,
    /// The text is a prefix of more than one option name.
    Ambiguous,
}

/// User options are the ones whose name starts with `@`; they have no schema entry.
#[inline]
fn is_user_option(name: &CStr) -> bool {
    name.to_bytes()
        .first()
        == Some(&b'@')
}

/// The current name of a renamed option, or `name` itself.
fn options_map_name(name: &CStr) -> &CStr {
    OPTION_NAME_ALIASES
        .iter()
        .find(|(old_name, _)| *old_name == name)
        .map_or(name, |(_, current_name)| current_name)
}

/// The schema entry of `name` as the parent tree holds it: where a tree without
/// its own value takes the default from. Fatal when there is no parent or it
/// lacks the option.
unsafe fn options_parent_table_entry(options: &OptionStore, name: &CStr) -> *const OptionDef {
    let parent = options.parent();
    if parent.is_null() {
        crate::fatalx!("no parent options for {}", LogBytes(name.to_bytes()));
    }
    // SAFETY: `parent()` resolved a live server-owned option tree.
    let parent = &mut *parent;
    let entry = parent.get(name.to_bytes());
    if entry.is_null() {
        crate::fatalx!("{} not in parent options", LogBytes(name.to_bytes()));
    }
    options_table_entry(entry)
}

/// One finished option string, or the process end C reported for the allocation
/// it refused.
///
/// The diagnostic belongs to the branch that would have allocated: a copied
/// value failed under `xstrdup`, a formatted number under `xvasprintf`. There is
/// no partial option value worth showing, so neither is recoverable here.
fn options_owned_string(built: Result<Vec<u8>, TryReserveError>, diagnostic: &str) -> CString {
    // A refused reservation is the ENOMEM the C allocators reported.
    let message = built.unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "{diagnostic}"));
    CString::from_vec_with_nul(message).expect("try_build_c_string ends the message at its first NUL")
}

/// Copies bytes into the owned representation option text uses, the old `xstrdup`.
fn options_copied_bytes(value: &[u8]) -> CString {
    options_owned_string(try_build_c_string(|message| message.bytes(value)), "xstrdup")
}

/// Copies a NUL-terminated string into the owned representation option text
/// uses, the old `xstrdup`.
///
/// Consumers that have to join that representation from a source of their own,
/// such as an empty value C also spelled `xstrdup("")`, come through here too.
///
/// # Safety
/// `value` must point at a NUL-terminated string valid for this call.
pub(crate) unsafe fn options_copied_string(value: *const c_char) -> CString {
    options_copied_bytes(CStr::from_ptr(value).to_bytes())
}

/// One option number, the old `xasprintf("%lld")`.
fn options_number_string(number: i64) -> CString {
    options_owned_string(try_build_c_string(|message| write!(message, "{number}")), "xvasprintf")
}

/// The text of a number-valued option: the number, key name, colour name,
/// `on`/`off` or choice name. `definition` is never a string or command option.
fn options_number_to_string(definition: &OptionDef, number: i64) -> CString {
    match definition.kind {
        OptionKind::Number => options_number_string(number),
        OptionKind::Key => CString::new(Key::from(number as u64).name(false)).expect("key names contain no NUL"),
        OptionKind::Colour => colour_tostring(number as i32),
        OptionKind::Flag => options_copied_bytes(if number != 0 { b"on" } else { b"off" }),
        OptionKind::Choice => options_copied_bytes(definition.choices[number as usize].to_bytes()),
        OptionKind::String | OptionKind::Command => {
            unreachable!("{:?} is not a number option", definition.name)
        }
    }
}

/// One stored value rendered as text, owned by the caller. `numeric` asks for a
/// flag's number rather than `on`/`off`.
unsafe fn options_value_to_string(
    definition: Option<&OptionDef>,
    value: &OptionValue,
    numeric: bool,
) -> CString {
    let Some(definition) = definition else {
        return options_copied_bytes(
            value
                .string()
                .to_bytes(),
        );
    };
    match definition.kind {
        OptionKind::String => options_copied_bytes(
            value
                .string()
                .to_bytes(),
        ),
        OptionKind::Command => {
            // `cmd_list_print` is still a C producer, so its allocation is copied
            // into the owned value and released at this boundary rather than
            // travelling any further.
            let printed = cmd_list_print(value.command(), 0);
            let text = options_copied_string(printed);
            free(printed.cast());
            text
        }
        OptionKind::Flag if numeric => options_number_string(value.number()),
        _ => options_number_to_string(definition, value.number()),
    }
}

/// Parses a command option's text. The error is the parser's own message.
fn options_parse_command(text: &CStr) -> Result<Rc<CmdList>, OptionError> {
    // SAFETY: `text` is NUL-terminated and the null parser input requests the
    // parser's owned default input.
    unsafe { cmd_parse_from_string(text.as_ptr(), ptr::null_mut()) }.map_err(|error| OptionError(error.into()))
}

/// Parses a colour option's text into the number it stores.
fn options_parse_colour(value: &[u8]) -> Result<i64, OptionError> {
    let number = Colour::try_from(value).map_or(-1, |colour| i64::from(i32::from(colour)));
    // C could not tell an encoding of -1 from a failed parse, so it refuses both.
    if number == -1 {
        return Err(OptionError::quoting("bad colour", value));
    }
    Ok(number)
}

pub fn options_create(parent: Option<OptionParent>) -> *mut OptionStore {
    Box::into_raw(Box::new(OptionStore {
        entries: BTreeMap::new(),
        parent,
    }))
}
/// Releases a tree made by [`options_create`] and every entry in it, in name order.
pub unsafe fn options_free(oo: *mut OptionStore) {
    drop(Box::from_raw(oo));
}
pub unsafe fn options_first(oo: *mut OptionStore) -> *mut OptionEntry {
    (*oo)
        .entries
        .values_mut()
        .next()
        .map_or(ptr::null_mut(), |entry| &raw mut **entry)
}
pub unsafe fn options_next(o: *mut OptionEntry) -> *mut OptionEntry {
    let option = &*o;
    let name: &CStr = &option.name;
    let owner_pointer = option.owner;
    (*owner_pointer)
        .entries
        .range_mut::<CStr, _>((Bound::Excluded(name), Bound::Unbounded))
        .next()
        .map_or(ptr::null_mut(), |(_, entry)| &raw mut **entry)
}
pub unsafe fn options_get_only(oo: *mut OptionStore, name: *const c_char) -> *mut OptionEntry {
    let name = CStr::from_ptr(name);
    (*oo).get_only_cstr(name)
}
/// The entry `name` resolves to in `options` or the nearest parent tree that sets it.
pub unsafe fn options_get(options: *mut OptionStore, name: *const c_char) -> *mut OptionEntry {
    (*options).get_cstr(CStr::from_ptr(name))
}
/// This tree's own entry for `name` when `only`, else the one a lookup through
/// the parents finds.
fn options_lookup(options: &mut OptionStore, name: &CStr, only: bool) -> *mut OptionEntry {
    if only {
        options.get_only_cstr(name)
    } else {
        options.get_cstr(name)
    }
}
/// A fresh entry for the schema option `oe`, holding no value yet.
///
/// # Safety
/// `oe` must stay valid for as long as the entry exists; the schema table is static.
pub unsafe fn options_empty(oo: *mut OptionStore, oe: *const OptionDef) -> *mut OptionEntry {
    let definition: &'static OptionDef = &*oe;
    options_add(&mut *oo, definition.name, Some(definition))
}
/// A fresh entry for the schema option `oe`, holding its default.
///
/// # Safety
/// As for [`options_empty`].
pub unsafe fn options_default(oo: *mut OptionStore, oe: *const OptionDef) -> *mut OptionEntry {
    let definition: &'static OptionDef = &*oe;
    let o = options_empty(oo, oe);
    // Defaults that do not parse leave the value empty; C ignored those errors too.
    if definition
        .flags
        .contains(OptionFlags::ARRAY)
    {
        if definition
            .default_array
            .is_empty()
        {
            let _ = options_array_assign(o, definition.default_text());
        } else {
            for (index, item) in (0u32..).zip(definition.default_array) {
                let _ = options_array_set_value(&mut *o, ArrayKey::Index(index), item, false);
            }
        }
        return o;
    }
    match definition.kind {
        OptionKind::String => {
            (*o).value = OptionValue::String(options_copied_bytes(
                definition
                    .default_text()
                    .to_bytes(),
            ));
        }
        OptionKind::Command => {
            if let Ok(list) = options_parse_command(definition.default_text()) {
                (*o).value = OptionValue::Command(Some(list));
            }
        }
        _ => {
            (*o).value = OptionValue::Number(definition.default_number);
        }
    }
    o
}
/// One table default rendered as text, owned by the caller.
///
/// A command default is its configured text, not a parsed command list, so it is
/// copied like any other string.
pub(crate) unsafe fn options_default_to_string(oe: *const OptionDef) -> CString {
    let definition = &*oe;
    match definition.kind {
        OptionKind::String | OptionKind::Command => options_copied_bytes(
            definition
                .default_text()
                .to_bytes(),
        ),
        _ => options_number_to_string(definition, definition.default_number),
    }
}
/// A fresh entry for `name`, replacing whatever `options_get_only` finds for it.
fn options_add(
    options: &mut OptionStore,
    name: &CStr,
    definition: Option<&'static OptionDef>,
) -> *mut OptionEntry {
    let owner = ptr::from_mut(&mut *options);
    let entries = &mut options.entries;
    if let None = entries.remove(name) {
        drop(entries.remove(options_map_name(name)));
    }
    let name = name.to_owned();
    let entry = Box::new(OptionEntry {
        owner,
        name: name.clone(),
        definition,
        value: OptionValue::empty(definition),
        cached: false,
        style: Style::default(),
        monitor_data: MonitorData(ptr::null_mut()),
        fire_count: 0,
        fire_time: 0,
    });
    // The name is free: an entry under it was removed above.
    let entry = entries
        .entry(name)
        .or_insert(entry);
    &raw mut **entry
}
unsafe fn options_remove(o: *mut OptionEntry) {
    let option = &*o;
    let name: &CStr = &option.name;
    let owner_pointer = option.owner;
    drop(
        (*owner_pointer)
            .entries
            .remove(name),
    );
}
pub unsafe fn options_name(o: *mut OptionEntry) -> *const c_char {
    (*o).name
        .as_ptr()
}
pub unsafe fn options_owner(o: *mut OptionEntry) -> *mut OptionStore {
    (*o).owner
}
pub unsafe fn options_get_monitor_data(o: *mut OptionEntry) -> *mut ::core::ffi::c_void {
    (*o).monitor_data
        .0
}
/// Hands the entry a monitor to own. A monitor already there is not released:
/// `hooks` takes it back itself before it replaces or clears it.
pub unsafe fn options_set_monitor_data(o: *mut OptionEntry, data: *mut ::core::ffi::c_void) {
    (*o).monitor_data
        .0 = data;
}
pub unsafe fn options_hook_fired(o: *mut OptionEntry) {
    (*o).fire_count += 1;
    (*o).fire_time = current_time;
}
pub unsafe fn options_get_fire_count(o: *mut OptionEntry) -> u32 {
    (*o).fire_count
}
pub unsafe fn options_get_fire_time(o: *mut OptionEntry) -> i64 {
    (*o).fire_time
}
/// The schema entry, or null for a user option.
pub unsafe fn options_table_entry(o: *mut OptionEntry) -> *const OptionDef {
    (*o).definition
        .map_or(ptr::null(), ptr::from_ref)
}
/// The item stored under `key` in an array entry, or null.
fn options_array_item(option: &mut OptionEntry, key: &ArrayKey) -> *mut OptionArrayItem {
    let items = OptionValue::array_mut(&mut option.value);
    let item = items.get_mut(key);
    item.map_or(ptr::null_mut(), |item| &raw mut **item)
}
/// Stores `value` under `key` in an array entry. An existing item keeps its place
/// and address, so handles consumers hold stay valid, as C replaced the value in
/// place.
fn options_array_store(option: &mut OptionEntry, key: ArrayKey, value: OptionValue) {
    let entry = ptr::from_mut(&mut *option);
    let items = OptionValue::array_mut(&mut option.value);
    match items.entry(key) {
        Entry::Occupied(mut item) => {
            item.get_mut()
                .value = value
        }
        Entry::Vacant(slot) => {
            let spelling = CString::from(slot.key());
            slot.insert(Box::new(OptionArrayItem {
                entry,
                key: spelling,
                value,
            }));
        }
    }
}
/// The first index without an item, or `u32::MAX` when every lower index has one.
fn options_array_free_index(option: &OptionEntry) -> u32 {
    let items = OptionValue::array(&option.value);
    (0..u32::MAX)
        .find(|&index| !items.contains_key(&ArrayKey::Index(index)))
        .unwrap_or(u32::MAX)
}
/// The key `key` addresses in an array entry, or why it addresses none.
fn options_array_key(option: &OptionEntry, key: &CStr) -> Result<ArrayKey, OptionError> {
    if !option.is_array() {
        return Err("not an array".into());
    }
    ArrayKey::try_from(key).map_err(|()| OptionError::quoting("bad array key", key.to_bytes()))
}
/// Stores `value`, parsed as the entry's kind, as the item under `key` of an
/// array entry; with `append`, a string is added to the end of an existing item.
fn options_array_set_value(
    option: &mut OptionEntry,
    key: ArrayKey,
    value: &CStr,
    append: bool,
) -> Result<(), OptionError> {
    let value = match option
        .definition
        .map(|definition| definition.kind)
    {
        Some(OptionKind::Command) => OptionValue::Command(Some(options_parse_command(value)?)),
        None | Some(OptionKind::String) => {
            let items = OptionValue::array_mut(&mut option.value);
            let existing = items.get_mut(&key);
            let text = if let Some(existing) = existing.filter(|_| append) {
                options_owned_string(
                    try_build_c_string(|message| {
                        message.bytes(
                            existing
                                .value
                                .string()
                                .to_bytes(),
                        );
                        message.bytes(value.to_bytes());
                    }),
                    "xvasprintf",
                )
            } else {
                options_copied_bytes(value.to_bytes())
            };
            OptionValue::String(text)
        }
        Some(OptionKind::Colour) => OptionValue::Number(options_parse_colour(value.to_bytes())?),
        Some(_) => return Err("wrong array type".into()),
    };
    options_array_store(option, key, value);
    Ok(())
}
/// Removes the item under `key` of an array entry; a missing item is no error.
pub unsafe fn options_array_unset(o: *mut OptionEntry, key: &CStr) -> Result<(), OptionError> {
    let key = options_array_key(&*o, key)?;
    drop(
        (*o).value
            .array_mut()
            .remove(&key),
    );
    Ok(())
}
pub unsafe fn options_array_clear(o: *mut OptionEntry) {
    if !(*o).is_array() {
        return;
    }
    // Items are released in key order, as C walked them.
    (*o).value
        .array_mut()
        .clear();
}
pub unsafe fn options_array_get(o: *mut OptionEntry, key: *const c_char) -> *mut OptionArrayItem {
    (*o).array_item_cstr(CStr::from_ptr(key))
}
/// Looks up one array item by numeric index: the item every caller used to find
/// through the `"%u"` key. Null means the entry is not an array or the index is
/// missing; the pointer is the item handle.
pub(crate) unsafe fn options_array_get_index(o: *mut OptionEntry, index: u32) -> *mut OptionArrayItem {
    (*o).array_item_at(index)
}
/// Stores `value`, parsed as the entry's kind, as the item under `key` of an
/// array entry; with `append`, a string is added to the end of an existing item.
pub unsafe fn options_array_set(
    o: *mut OptionEntry,
    key: &CStr,
    value: &CStr,
    append: bool,
) -> Result<(), OptionError> {
    let key = options_array_key(&*o, key)?;
    options_array_set_value(&mut *o, key, value, append)
}
/// Splits `text` on the entry's separator (space or comma by default) into items
/// stored at the first free indexes, skipping empty pieces. With an empty
/// separator the whole text is one item.
pub unsafe fn options_array_assign(o: *mut OptionEntry, text: &CStr) -> Result<(), OptionError> {
    if text.is_empty() {
        return Ok(());
    }
    let Some(definition) = (*o)
        .definition
        .filter(|_| (*o).is_array())
    else {
        return Err("not an array".into());
    };
    let separator = definition
        .separator
        .unwrap_or(c" ,")
        .to_bytes();
    if separator.is_empty() {
        let index = options_array_free_index(&*o);
        return options_array_set_value(&mut *o, ArrayKey::Index(index), text, false);
    }
    let pieces = text
        .to_bytes()
        .split(|byte| separator.contains(byte))
        .filter(|piece| !piece.is_empty());
    for piece in pieces {
        let index = options_array_free_index(&*o);
        // Every index is taken: the rest of the text is dropped, as C stopped here.
        if index == u32::MAX {
            break;
        }
        options_array_set_value(&mut *o, ArrayKey::Index(index), &options_copied_bytes(piece), false)?;
    }
    Ok(())
}
pub unsafe fn options_array_first(o: *mut OptionEntry) -> *mut OptionArrayItem {
    if !(*o).is_array() {
        return ptr::null_mut();
    }
    (*o).value
        .array_mut()
        .values_mut()
        .next()
        .map_or(ptr::null_mut(), |item| &raw mut **item)
}
pub unsafe fn options_array_next(a: *mut OptionArrayItem) -> *mut OptionArrayItem {
    let item = &*a;
    let key = ArrayKey::try_from(
        item.key
            .as_c_str(),
    )
    .expect("a stored array key is valid");
    let entry_pointer = item.entry;
    (*entry_pointer)
        .value
        .array_mut()
        .range_mut((Bound::Excluded(&key), Bound::Unbounded))
        .next()
        .map_or(ptr::null_mut(), |(_, item)| &raw mut **item)
}
pub unsafe fn options_array_item_key(a: *mut OptionArrayItem) -> *const c_char {
    (*a).key
        .as_ptr()
}
/// Stored string pointer, never null; a missing item is a null item handle.
pub(crate) unsafe fn options_array_item_string(item: *mut OptionArrayItem) -> *const c_char {
    (*item)
        .value
        .string()
        .as_ptr()
}

/// Stored number. Zero is a stored number, not a missing item.
pub(crate) unsafe fn options_array_item_number(item: *mut OptionArrayItem) -> i64 {
    (*item).number()
}

/// Stored command list. The caller already knows the item is command-typed.
pub(crate) unsafe fn options_array_item_command(item: *mut OptionArrayItem) -> *mut cmd_list {
    (*item).command()
}
pub unsafe fn options_is_array(o: *mut OptionEntry) -> i32 {
    i32::from((*o).is_array())
}
pub unsafe fn options_is_string(o: *mut OptionEntry) -> i32 {
    i32::from((*o).is_string())
}
/// One option rendered as text, owned by the caller.
///
/// A whole array joins its elements in stored key order with a single space,
/// including the elements that render as nothing; a missing or unusable key
/// renders as the empty value, the way C returned `xstrdup("")`.
pub(crate) unsafe fn options_to_string(o: *mut OptionEntry, key: *const c_char, numeric: i32) -> CString {
    let numeric = numeric != 0;
    let definition = (*o).definition;
    if !(*o).is_array() {
        return options_value_to_string(definition, &(*o).value, numeric);
    }
    if key.is_null() {
        return options_owned_string(
            try_build_c_string(|message| {
                let mut separate = false;
                for item in (*o)
                    .value
                    .array()
                    .values()
                {
                    if separate {
                        message.bytes(b" ");
                    }
                    separate = true;
                    let text = options_value_to_string(definition, &item.value, numeric);
                    message.bytes(text.as_bytes());
                }
            }),
            "xvasprintf",
        );
    }
    let Ok(array_key) = ArrayKey::try_from(CStr::from_ptr(key)) else {
        return options_copied_bytes(b"");
    };
    let item = options_array_item(&mut *o, &array_key);
    if item.is_null() {
        return options_copied_bytes(b"");
    }
    options_value_to_string(definition, &(*item).value, numeric)
}
/// Splits `name[key]` into the option name and, when present, its array key in
/// the spelling the array stores it under. `None` for empty text, or for a key
/// that is empty, unterminated, followed by more text or unusable.
fn options_parse(text: &CStr) -> Option<(CString, Option<CString>)> {
    let text = text.to_bytes();
    if text.is_empty() {
        return None;
    }
    let Some(open) = text
        .iter()
        .position(|&byte| byte == b'[')
    else {
        return Some((options_copied_bytes(text), None));
    };
    // The key runs to the first `]`, which has to end the text.
    let inside = &text[open + 1..];
    let close = inside
        .iter()
        .position(|&byte| byte == b']')?;
    if close == 0 || close + 1 != inside.len() {
        return None;
    }
    let key = ArrayKey::try_from(options_copied_bytes(&inside[..close]).as_c_str()).ok()?;
    Some((options_copied_bytes(&text[..open]), Some(CString::from(&key))))
}
/// The entry `text` (`name` or `name[key]`) names in `oo`, with its canonical
/// array key; `only` keeps the lookup to `oo` itself.
pub unsafe fn options_parse_get(
    oo: *mut OptionStore,
    text: *const c_char,
    only: bool,
) -> Option<(*mut OptionEntry, Option<CString>)> {
    let (name, key) = options_parse(CStr::from_ptr(text))?;
    // No tree (a target without options) finds nothing, as the parent walk did.
    let options = oo.as_mut()?;
    let entry = options_lookup(options, &name, only);
    (!entry.is_null()).then_some((entry, key))
}
pub unsafe fn options_search(name: *const c_char) -> *const OptionDef {
    let name = CStr::from_ptr(name);
    OPTIONS_TABLE
        .iter()
        .find(|definition| definition.name == name)
        .map_or(ptr::null(), ptr::from_ref)
}
/// The full name of the option `text` names exactly, by an old name or by a
/// unique prefix, with its canonical array key. A user (`@`) option names itself.
pub fn options_match_name(text: &CStr) -> Result<(CString, Option<CString>), OptionMatchError> {
    let (parsed, key) = options_parse(text).ok_or(OptionMatchError::Unknown)?;
    if is_user_option(&parsed) {
        return Ok((parsed, key));
    }
    let name = options_map_name(&parsed);
    let mut found: Option<&OptionDef> = None;
    for definition in OPTIONS_TABLE {
        if definition.name == name {
            found = Some(definition);
            break;
        }
        // A second prefix match is ambiguous even if an exact match comes later.
        if definition
            .name
            .to_bytes()
            .starts_with(name.to_bytes())
        {
            if found.is_some() {
                return Err(OptionMatchError::Ambiguous);
            }
            found = Some(definition);
        }
    }
    let definition = found.ok_or(OptionMatchError::Unknown)?;
    Ok((
        definition
            .name
            .to_owned(),
        key,
    ))
}
/// The entry the option `text` matches (see [`options_match_name`]) has in `oo`, with
/// its canonical array key; `None` when the option is not set there.
pub unsafe fn options_match_get(
    oo: *mut OptionStore,
    text: &CStr,
    only: bool,
) -> Result<Option<(*mut OptionEntry, Option<CString>)>, OptionMatchError> {
    let (name, key) = options_match_name(text)?;
    let Some(options) = oo.as_mut() else {
        return Ok(None);
    };
    let entry = options_lookup(options, &name, only);
    Ok((!entry.is_null()).then_some((entry, key)))
}
/// The entry `name` resolves to; a missing option is fatal, as for every typed getter.
pub unsafe fn options_get_string(oo: *mut OptionStore, name: *const c_char) -> *const c_char {
    let o = (*oo).required_cstr(CStr::from_ptr(name));
    if !(*o).is_string() {
        crate::fatalx!("option {} is not a string", LogBytes(CStr::from_ptr(name).to_bytes()));
    }
    (*o).value
        .string()
        .as_ptr()
}
pub unsafe fn options_get_number(oo: *mut OptionStore, name: *const c_char) -> i64 {
    (*oo).number_cstr(CStr::from_ptr(name))
}
pub unsafe fn options_get_command(oo: *mut OptionStore, name: *const c_char) -> *mut cmd_list {
    (*oo).command_cstr(CStr::from_ptr(name))
}
/// Only strings can be user options; setting one to anything else is a bug.
fn options_refuse_user_option(name: &CStr) {
    if is_user_option(name) {
        crate::fatalx!("user option {} must be a string", LogBytes(name.to_bytes()));
    }
}
/// Sets string option `name` in `options` to `value`. With `append`, a value the
/// tree already has is kept and `value` added after the option's separator
/// (user options have none).
pub unsafe fn options_set_string_value(
    options: *mut OptionStore,
    name: &CStr,
    append: bool,
    value: &[u8],
) -> *mut OptionEntry {
    (*options).set_string_cstr(name, value, append)
}
pub unsafe fn options_set_number(oo: *mut OptionStore, name: *const c_char, value: i64) -> *mut OptionEntry {
    (*oo).set_number_cstr(CStr::from_ptr(name), value)
}
pub unsafe fn options_set_command(
    oo: *mut OptionStore,
    name: *const c_char,
    value: Rc<CmdList>,
) -> *mut OptionEntry {
    let name = CStr::from_ptr(name);
    options_refuse_user_option(name);
    let o = (*oo).own_entry_cstr(name);
    if !(*o).is_command() {
        crate::fatalx!("option {} is not a command", LogBytes(name.to_bytes()));
    }
    // Replacing the value releases the old command list.
    (*o).value = OptionValue::Command(Some(value));
    o
}
/// `no such <kind>: <target>` for a named target, `no current <kind>` otherwise.
fn options_missing_target(kind: &str, target: Option<&BStr>) -> OptionError {
    let Some(target) = target else {
        return OptionError::new(|message| {
            message.bytes(b"no current ");
            message.bytes(kind.as_bytes());
        });
    };
    OptionError::new(|message| {
        message.bytes(b"no such ");
        message.bytes(kind.as_bytes());
        message.bytes(b": ");
        message.bytes(target);
    })
}
/// The session tree: the global one with `-g`, else the target session's.
unsafe fn options_session_tree(
    arguments: &Args,
    state: &cmd_find_state,
    target: Option<&BStr>,
) -> Result<(OptionScope, *mut OptionStore), OptionError> {
    if arguments.flag_count(b'g') != 0 {
        return Ok((OptionScope::SESSION, global_s_options));
    }
    let session = state.session();
    if session.is_null() {
        return Err(options_missing_target("session", target));
    }
    Ok((OptionScope::SESSION, (*session).options))
}
/// The window tree: the global one with `-g`, else the target window's.
unsafe fn options_window_tree(
    arguments: &Args,
    state: &cmd_find_state,
    target: Option<&BStr>,
) -> Result<(OptionScope, *mut OptionStore), OptionError> {
    if arguments.flag_count(b'g') != 0 {
        return Ok((OptionScope::WINDOW, global_w_options));
    }
    let winlink = state.winlink();
    if winlink.is_null() {
        return Err(options_missing_target("window", target));
    }
    let winlink = &*winlink;
    let window = &*winlink.window();
    Ok((OptionScope::WINDOW, window.options))
}
/// The target pane's tree; panes have no global tree of their own.
unsafe fn options_pane_tree(
    state: &cmd_find_state,
    target: Option<&BStr>,
) -> Result<(OptionScope, *mut OptionStore), OptionError> {
    let pane = state.pane();
    if pane.is_null() {
        return Err(options_missing_target("pane", target));
    }
    Ok((OptionScope::PANE, (*pane).options))
}
/// The option tree a command acts on for `name`, and which scope it is: the
/// schema scope decides for a known option (`-p` picks the pane tree of a
/// window option that allows one), the flags decide for a user option.
pub unsafe fn options_scope_from_name(
    args: *mut Args,
    window: bool,
    name: *const c_char,
    state: &cmd_find_state,
) -> Result<(OptionScope, *mut OptionStore), OptionError> {
    let name = CStr::from_ptr(name);
    if is_user_option(name) {
        return options_scope_from_flags(args, window, state);
    }
    // SAFETY: command execution keeps its parsed arguments alive for this call.
    let arguments = &*args;
    let Some(definition) = options_search(name.as_ptr()).as_ref() else {
        return Err(OptionError::quoting("unknown option", name.to_bytes()));
    };
    let target = arguments.get(b't');
    let window_or_pane = OptionScope::WINDOW.union(OptionScope::PANE);
    if definition.scope == OptionScope::SERVER {
        Ok((OptionScope::SERVER, global_options))
    } else if definition.scope == OptionScope::SESSION {
        options_session_tree(arguments, state, target)
    } else if definition.scope == window_or_pane && arguments.flag_count(b'p') != 0 {
        options_pane_tree(state, target)
    } else if definition.scope == window_or_pane || definition.scope == OptionScope::WINDOW {
        options_window_tree(arguments, state, target)
    } else {
        unreachable!("the schema gives {name:?} a scope no option tree has")
    }
}
/// The option tree `-s`, `-p`, `-w` (or a window command) or else the session
/// flags select, with `-g` for the global tree, and which scope it is.
pub unsafe fn options_scope_from_flags(
    args: *mut Args,
    window: bool,
    state: &cmd_find_state,
) -> Result<(OptionScope, *mut OptionStore), OptionError> {
    // SAFETY: command execution keeps its parsed arguments alive for this call.
    let arguments = &*args;
    let target = arguments.get(b't');
    if arguments.flag_count(b's') != 0 {
        return Ok((OptionScope::SERVER, global_options));
    }
    if arguments.flag_count(b'p') != 0 {
        return options_pane_tree(state, target);
    }
    if window || arguments.flag_count(b'w') != 0 {
        return options_window_tree(arguments, state, target);
    }
    options_session_tree(arguments, state, target)
}
/// Whether `value` holds a format to expand, which only a format tree can resolve.
#[inline]
fn options_has_format(value: &[u8]) -> bool {
    value
        .windows(2)
        .any(|pair| pair == b"#{")
}
/// Parses `text` as a style, or as a bare colour for options flagged `COLOUR`.
unsafe fn options_parse_style(style: &mut Style, colour_only: bool, text: &[u8]) -> bool {
    if colour_only {
        style_parse_colour(style, grid_default_cell, text).is_ok()
    } else {
        style_parse(style, grid_default_cell, text).is_ok()
    }
}
/// The style string option `name` holds, parsed (after expanding its formats in
/// `ft` when it has any) and cached on the entry while it has none. Null when
/// the option is not a string or does not parse.
pub unsafe fn options_string_to_style(
    oo: *mut OptionStore,
    name: *const c_char,
    ft: *mut format_tree,
) -> *mut Style {
    // SAFETY: the caller supplies a live option tree and NUL-terminated name.
    let options = &mut *oo;
    let name = CStr::from_ptr(name);
    let o = options.get(name.to_bytes());
    if o.is_null() || !(*o).is_string() {
        return ptr::null_mut();
    }
    if (*o).cached {
        return &raw mut (*o).style;
    }
    let value = (*o)
        .value
        .string();
    crate::log_debug!(
        "options_string_to_style: {} is '{}'",
        LogBytes(name.to_bytes()),
        LogBytes(value.to_bytes())
    );
    (*o).style = Style::from(grid_default_cell);
    (*o).cached = !options_has_format(value.to_bytes());
    let colour_only = (*o)
        .definition
        .is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::COLOUR)
        });
    let parsed = if !ft.is_null() && !(*o).cached {
        // SAFETY: a non-null format tree is live for this expansion.
        let tree = &mut *ft;
        let expanded = tree.expand(value.to_bytes());
        options_parse_style(&mut (*o).style, colour_only, expanded.as_ref())
    } else {
        options_parse_style(&mut (*o).style, colour_only, value.to_bytes())
    };
    if !parsed {
        return ptr::null_mut();
    }
    &raw mut (*o).style
}
/// The schema's checks on a string value that has just been stored.
unsafe fn options_from_string_check(definition: Option<&OptionDef>, value: &[u8]) -> Result<(), OptionError> {
    let Some(definition) = definition else {
        return Ok(());
    };
    if definition.name == c"default-shell" && !checkshell_bytes(value) {
        return Err(OptionError::quoting("not a suitable shell", value));
    }
    if let Some(pattern) = definition.pattern
        && fnmatch(pattern.as_ptr(), build_c_string_or_fatal(|message| message.bytes(value)).as_ptr(), 0) != 0
    {
        return Err(OptionError::quoting("value is invalid", value));
    }
    let mut style = Style::default();
    if definition
        .flags
        .contains(OptionFlags::STYLE)
        && !options_has_format(value)
        && style_parse(&mut style, grid_default_cell, value).is_err()
    {
        return Err(OptionError::quoting("invalid style", value));
    }
    if definition
        .flags
        .contains(OptionFlags::COLOUR)
        && !options_has_format(value)
        && style_parse_colour(&mut style, grid_default_cell, value).is_err()
    {
        return Err(OptionError::quoting("invalid colour", value));
    }
    Ok(())
}
/// Sets a flag from `1`/`on`/`yes` or `0`/`off`/`no` (any case); no value
/// toggles it.
fn options_from_string_flag(
    options: &mut OptionStore,
    name: &[u8],
    value: Option<&CStr>,
) -> Result<(), OptionError> {
    let flag = match value.map(CStr::to_bytes) {
        None | Some(b"") => options.number(name) == 0,
        Some(text) if text == b"1" || text.eq_ignore_ascii_case(b"on") || text.eq_ignore_ascii_case(b"yes") => {
            true
        }
        Some(text) if text == b"0" || text.eq_ignore_ascii_case(b"off") || text.eq_ignore_ascii_case(b"no") => {
            false
        }
        Some(text) => return Err(OptionError::quoting("bad value", text)),
    };
    options.set_number(name, i64::from(flag));
    Ok(())
}
/// The index of the choice named `value` in a choice option's schema entry.
pub fn options_find_choice(definition: &OptionDef, value: &[u8]) -> Result<usize, OptionError> {
    // The last match wins, as C's loop kept overwriting its result.
    definition
        .choices
        .iter()
        .rposition(|choice| choice.to_bytes() == value)
        .ok_or_else(|| OptionError::quoting("unknown value", value))
}
/// Sets a choice by name; no value toggles the first two choices and leaves a
/// later one as it is.
fn options_from_string_choice(
    definition: &OptionDef,
    options: &mut OptionStore,
    name: &[u8],
    value: Option<&CStr>,
) -> Result<(), OptionError> {
    let choice = match value {
        None => {
            // C narrows the stored long long to int before toggling a choice.
            let current = options.number(name) as i32;
            if current < 2 { i32::from(current == 0) } else { current }
        }
        Some(value) => options_find_choice(definition, value.to_bytes())? as i32,
    };
    options.set_number(name, i64::from(choice));
    Ok(())
}
/// Parses `value` as the kind of option `name` (`oe` null for a user option) and
/// stores it in `oo`; a string option may `append`. A rejected string value is
/// rolled back. Without a value only a flag (toggled) or choice can be set.
pub unsafe fn options_set_from_string(
    oo: *mut OptionStore,
    oe: *const OptionDef,
    name: *const c_char,
    value: Option<&CStr>,
    append: bool,
) -> Result<(), OptionError> {
    // SAFETY: the caller keeps the option store and NUL-terminated name live for this call.
    let name = CStr::from_ptr(name);
    let definition = oe.as_ref();
    let kind = match definition {
        Some(definition) => definition.kind,
        None if is_user_option(name) => OptionKind::String,
        None => return Err("bad option name".into()),
    };
    let name_bytes = name.to_bytes();
    match (kind, definition) {
        (OptionKind::Flag, _) => return options_from_string_flag(&mut *oo, name_bytes, value),
        (OptionKind::Choice, Some(definition)) => {
            return options_from_string_choice(definition, &mut *oo, name_bytes, value);
        }
        _ => {}
    }
    let Some(value) = value else {
        return Err("empty value".into());
    };
    let text = value.to_bytes();
    if matches!(kind, OptionKind::Command) {
        options_set_command(oo, name.as_ptr(), options_parse_command(value)?);
        return Ok(());
    }
    let options = &mut *oo;
    match kind {
        OptionKind::String => {
            let old = options.string(name_bytes);
            options.set_string(name_bytes, text, append);
            let new = options.string(name_bytes);
            if let Err(error) = options_from_string_check(definition, new.as_ref()) {
                options.set_string(name_bytes, old, false);
                return Err(error);
            }
        }
        OptionKind::Number => {
            let definition = definition.expect("only schema options are numbers");
            let number = strtonum_bytes(text, i64::from(definition.minimum), i64::from(definition.maximum))
                .map_err(|error| {
                    OptionError::new(|message| {
                        message.bytes(b"value is ");
                        message.bytes(error.as_bytes());
                        message.bytes(b": ");
                        message.bytes(text);
                    })
                })?;
            options.set_number(name_bytes, number);
        }
        OptionKind::Key => {
            let key = match Key::from_name(text) {
                Some(key) if key != Key::UNKNOWN => key,
                _ => return Err(OptionError::quoting("bad key", text)),
            };
            // The parsed key's bits fit in i64; C stored them as a long long.
            options.set_number(name_bytes, key.bits() as i64);
        }
        OptionKind::Colour => {
            options.set_number(name_bytes, options_parse_colour(text)?);
        }
        OptionKind::Flag | OptionKind::Choice | OptionKind::Command => unreachable!("handled above"),
    }
    Ok(())
}
/// Calls `visit` for every client, in server order.
unsafe fn each_client(mut visit: impl FnMut(*mut client)) {
    let mut client = server_clients.tqh_first;
    while !client.is_null() {
        visit(client);
        client = (*client)
            .entry
            .tqe_next;
    }
}
/// Calls `visit` for every window.
unsafe fn each_window(mut visit: impl FnMut(*mut window)) {
    let mut window = windows_first();
    while !window.is_null() {
        visit(window);
        window = windows_next(window);
    }
}
/// Calls `visit` for every pane.
unsafe fn each_pane(mut visit: impl FnMut(*mut window_pane)) {
    let mut pane = window_pane_tree_first();
    while !pane.is_null() {
        visit(pane);
        pane = window_pane_tree_next(pane);
    }
}
/// Calls `visit` for every session.
unsafe fn each_session(mut visit: impl FnMut(*mut session)) {
    let mut session = sessions_first();
    while !session.is_null() {
        visit(session);
        session = sessions_next(session);
    }
}
/// Applies a change to option `name` to everything that caches or depends on it,
/// then redraws every attached client.
pub unsafe fn options_push_changes(name: *const c_char) {
    let option = CStr::from_ptr(name).to_bytes();
    crate::log_debug!("options_push_changes: {}", LogBytes(option));
    if option == b"theme" || option.starts_with(b"dark-theme-") || option.starts_with(b"light-theme-") {
        each_client(|client| {
            server_client_update_theme_colours(client);
            if (*client)
                .tty
                .flags
                .contains(TtyFlags::OPENED)
            {
                tty_invalidate(&raw mut (*client).tty);
            }
            server_redraw_client(client);
        });
    }
    if option == b"automatic-rename" {
        each_window(|window_pointer| {
            let window = &*window_pointer;
            let active_pointer = window.active();
            // SAFETY: a registered window owns a live option tree.
            let options = &mut *window.options;
            if !active_pointer.is_null() && options.number(option) != 0 {
                let active_pane = &mut *active_pointer;
                active_pane
                    .flags
                    .insert(crate::mux::window::PaneFlags::CHANGED);
            }
        });
    }
    if option == b"cursor-colour" {
        each_pane(|pane| window_pane_default_cursor(pane));
    }
    if option == b"cursor-style" {
        each_pane(|pane| window_pane_default_cursor(pane));
    }
    if option == b"fill-character" {
        each_window(|window| window_set_fill_cells(window));
    }
    if option == b"key-table" {
        each_client(|client| server_client_set_key_table(client, ptr::null()));
    }
    if option == b"user-keys" {
        each_client(|client| {
            if (*client)
                .tty
                .flags
                .contains(TtyFlags::OPENED)
            {
                tty_keys_build(&raw mut (*client).tty);
            }
        });
    }
    if option == b"status" || option == b"status-interval" {
        status_timer_start_all();
    }
    if matches!(
        option,
        b"status"
            | b"status-position"
            | b"pane-border-indicators"
            | b"pane-border-lines"
            | b"pane-border-status"
            | b"pane-scrollbars"
            | b"pane-scrollbars-timeout"
            | b"pane-scrollbars-position"
            | b"pane-scrollbars-style"
    ) {
        redraw_invalidate_all_scenes();
    }
    if option == b"monitor-silence" {
        alerts_reset_all();
    }
    if option == b"window-style" || option == b"window-active-style" {
        each_pane(|pane| {
            (*pane)
                .flags
                .insert(
                    crate::mux::window::PaneFlags::STYLECHANGED | crate::mux::window::PaneFlags::THEMECHANGED,
                )
        });
    }
    if is_user_option(CStr::from_ptr(name)) {
        each_pane(|pane| {
            (*pane)
                .flags
                .insert(crate::mux::window::PaneFlags::STYLECHANGED)
        });
    }
    if option == b"pane-colours" {
        each_pane(|pane| {
            (*pane)
                .palette
                .update_from_options((*pane).options)
        });
    }
    if matches!(option, b"pane-border-status" | b"pane-scrollbars" | b"pane-scrollbars-position") {
        each_window(|window_pointer| {
            let window = &mut *window_pointer;
            let options = &mut *window.options;
            // C narrows these long long options to the window's int fields.
            window.sb = options.number(b"pane-scrollbars") as i32;
            window.sb_pos = options.number(b"pane-scrollbars-position") as i32;
            layout_fix_panes(window, None);
        });
    }
    if option == b"pane-scrollbars" {
        each_pane(|pane| window_pane_scrollbar_hide(pane));
    }
    if option == b"pane-scrollbars-style" {
        each_pane(|pane| {
            (*pane).scrollbar_style = pane_scrollbar_style(
                (*pane)
                    .model
                    .expect("scrollbar style pane missing model handle"),
                (*pane).options,
            );
        });
        each_window(|window| layout_fix_panes(&mut *window, None));
    }
    if option == b"codepoint-widths" {
        utf8_update_width_cache();
    }
    if option == b"input-buffer-size" {
        // C passes the signed option straight through size_t; a negative value wraps.
        // SAFETY: the server keeps the global option tree live.
        let options = &mut *global_options;
        let buffer_size = options.number(option);
        input_set_buffer_size(buffer_size as usize);
    }
    if option == b"history-limit" {
        each_session(|session| session_update_history(session));
    }
    each_session(|session| status_update_cache(session));
    recalculate_sizes();
    each_client(|client| {
        if !(*client)
            .session
            .is_null()
        {
            server_redraw_client(client);
        }
    });
}
/// Unsets an option: without `key`, a global tree's schema option goes back to
/// its default and anything else is removed; with `key`, that array item is
/// removed.
pub unsafe fn options_remove_or_default(o: *mut OptionEntry, key: Option<&CStr>) -> Result<(), OptionError> {
    if let Some(key) = key {
        return options_array_unset(o, key);
    }
    let oo = (*o).owner;
    let global = oo == global_options || oo == global_s_options || oo == global_w_options;
    if global
        && (*o)
            .definition
            .is_some()
    {
        options_default(oo, options_table_entry(o));
    } else {
        options_remove(o);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    mod byte_api {
        use crate::app::server::tests::message::global_options_guard;

        use super::super::*;

        fn store(parent: Option<OptionParent>) -> Box<OptionStore> {
            Box::new(OptionStore {
                entries: BTreeMap::new(),
                parent,
            })
        }

        fn add_definition(options: &mut OptionStore, definition: OptionDef) -> *mut OptionEntry {
            let definition = Box::leak(Box::new(definition));
            options_add(options, definition.name, Some(definition))
        }

        fn bytes(value: &BString) -> &[u8] {
            value.as_ref()
        }

        #[test]
        fn methods_preserve_byte_names_values_parent_lookup_and_item_ownership() {
            let _guard = global_options_guard();
            unsafe {
                let mut options = store(None);
                let raw_name = [b'@', 0xff, b'n', 0, b'x'];
                let entry = options.set_string(&raw_name, [0xfe, b'v', 0, b'x'], false);
                assert_eq!(bytes(&(*entry).name()), &[b'@', 0xff, b'n']);
                assert_eq!(bytes(&options.string(&raw_name)), &[0xfe, b'v']);
                assert_eq!(options.get(&raw_name), entry);
                assert_eq!(options.get_only(&raw_name), entry);
                assert!(
                    options
                        .get(b"@missing")
                        .is_null()
                );
                assert!(
                    options
                        .get_only(b"")
                        .is_null()
                );

                (*entry).cached = true;
                options.set_string(&raw_name, b"tail", true);
                assert_eq!(bytes(&options.string(&raw_name)), &[0xfe, b'v', b't', b'a', b'i', b'l']);
                assert!(!(*entry).cached, "the shared setter path must invalidate the style cache");
                options.set_string(b"@empty", b"", false);
                assert_eq!(bytes(&options.string(b"@empty")), b"");

                let mut parent = store(None);
                parent.set_string(b"@parent", b"inherited", false);
                let number = add_definition(
                    &mut parent,
                    OptionDef {
                        name: c"test-number",
                        kind: OptionKind::Number,
                        ..OptionDef::UNSPECIFIED
                    },
                );
                parent.set_number(b"test-number\0ignored", -42);
                let command = add_definition(
                    &mut parent,
                    OptionDef {
                        name: c"test-command",
                        kind: OptionKind::Command,
                        ..OptionDef::UNSPECIFIED
                    },
                );
                global_w_options = &raw mut *parent;
                let mut child = store(Some(OptionParent::GlobalWindow));
                assert_eq!(bytes(&child.string(b"@parent")), b"inherited");
                assert_eq!(child.number(b"test-number"), -42);
                assert!(
                    child
                        .command(b"test-command")
                        .is_null()
                );
                assert_eq!(child.get(b"test-number"), number);
                assert_eq!(child.get(b"test-command"), command);
                assert!(
                    child
                        .get_only(b"test-number")
                        .is_null()
                );
                global_w_options = ptr::null_mut();

                let array = add_definition(
                    &mut options,
                    OptionDef {
                        name: c"test-array",
                        flags: OptionFlags::ARRAY,
                        ..OptionDef::UNSPECIFIED
                    },
                );
                let raw_key = options_copied_bytes(&[0xff, b'k']);
                let raw_value = options_copied_bytes(&[0xfe, b'v']);
                options_array_set(array, &raw_key, &raw_value, false).expect("raw array item");
                options_array_set(array, c"0", c"zero", false).expect("indexed array item");
                options_array_set(array, c"empty", c"", false).expect("empty array value");

                let item = (*array).array_item(&[0xff, b'k', 0, b'x']);
                assert!(!item.is_null());
                let owned_key = (*item).key();
                let owned_value = (*item).string();
                assert_eq!(bytes(&owned_key), &[0xff, b'k']);
                assert_eq!(bytes(&owned_value), &[0xfe, b'v']);
                assert_eq!((*array).array_item_at(0), (*array).array_item(b"0"));
                let empty_item = (*array).array_item(b"empty");
                assert!(bytes(&(*empty_item).string()).is_empty());
                assert!(
                    (*array)
                        .array_item(b"")
                        .is_null()
                );
                assert!(
                    (*array)
                        .array_item(b"missing")
                        .is_null()
                );
                assert!(
                    (*array)
                        .array_item_at(1)
                        .is_null()
                );
                options_array_set(array, &raw_key, c"changed", false).expect("replace raw array item");
                assert_eq!(bytes(&owned_key), &[0xff, b'k']);
                assert_eq!(bytes(&owned_value), &[0xfe, b'v']);

                let number_array = add_definition(
                    &mut options,
                    OptionDef {
                        name: c"number-array",
                        kind: OptionKind::Colour,
                        flags: OptionFlags::ARRAY,
                        ..OptionDef::UNSPECIFIED
                    },
                );
                options_array_store(&mut *number_array, ArrayKey::Index(0), OptionValue::Number(7));
                let number_item = (*number_array).array_item_at(0);
                assert_eq!((*number_item).number(), 7);

                let command_array = add_definition(
                    &mut options,
                    OptionDef {
                        name: c"command-array",
                        kind: OptionKind::Command,
                        flags: OptionFlags::ARRAY,
                        ..OptionDef::UNSPECIFIED
                    },
                );
                options_array_store(&mut *command_array, ArrayKey::Index(0), OptionValue::Command(None));
                let command_item = (*command_array).array_item_at(0);
                assert!(
                    (*command_item)
                        .command()
                        .is_null()
                );
            }
        }
    }

    mod option_array_lookup {
        //! Array lookups preserve canonical keys, holes, missing items and non-arrays.

        use core::ffi::c_char;
        use std::ffi::{CStr, CString};

        use crate::app::server::tests::message::{global_options_guard, try_global_options_guard};
        use crate::platform::libc_bindings::snprintf;

        use super::super::*;

        const MAX_INDEX: u32 = u32::MAX;

        fn with_string_array(body: impl FnOnce(*mut OptionEntry)) {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(None);
                assert!(!oo.is_null(), "options_create must yield an object");
                let table = OptionDef {
                    name: c"test-array",
                    flags: OptionFlags::ARRAY,
                    ..OptionDef::UNSPECIFIED
                };
                let o = options_empty(oo, &raw const table);
                assert!(!o.is_null(), "options_empty must yield an array entry");
                body(o);
                options_free(oo);
            }
        }

        #[test]
        fn array_fixtures_hold_the_canonical_global_options_guard() {
            with_string_array(|_| {
                assert!(
                    try_global_options_guard().is_none(),
                    "array fixture did not hold the shared global-options guard"
                );
            });
        }

        unsafe fn set_at(o: *mut OptionEntry, key: &CStr, value: &CStr) {
            if let Err(error) = options_array_set(o, key, value, false) {
                panic!("options_array_set {key:?} failed: {:?}", error.message());
            }
        }

        unsafe fn string_at(item: *mut OptionArrayItem) -> BString {
            assert!(!item.is_null(), "expected an array item");
            // SAFETY: the assertion above established that the stored item is present.
            (&*item).string()
        }

        fn c_percent_u(index: u32) -> Vec<u8> {
            let mut buf = [0 as c_char; 32];
            let written = unsafe { snprintf(buf.as_mut_ptr(), buf.len(), c"%u".as_ptr(), index) };
            assert!(written > 0 && (written as usize) < buf.len(), "C %u for {index} did not fit");
            unsafe { CStr::from_ptr(buf.as_ptr()) }
                .to_bytes()
                .to_vec()
        }

        /// An index key reads back as C's `"%u"`: digits only, no leading zeros.
        #[test]
        fn index_key_spelling_matches_c_percent_u() {
            for index in [0 as u32, 1, 10, MAX_INDEX] {
                let key = CString::from(&ArrayKey::Index(index));
                let expected = c_percent_u(index);
                assert_eq!(key.as_bytes(), expected.as_slice(), "index {index}");
                assert!(
                    expected
                        .iter()
                        .all(u8::is_ascii_digit),
                    "index {index} key {expected:?} is not all digits"
                );
            }
        }

        #[test]
        fn index_zero_and_max_return_the_stored_values() {
            with_string_array(|o| unsafe {
                set_at(o, c"0", c"zero");
                set_at(o, c"4294967295", c"max");

                assert_eq!(string_at((&mut *o).array_item_at(0)), b"zero");
                assert_eq!(string_at((&mut *o).array_item_at(MAX_INDEX)), b"max");
            });
        }

        #[test]
        fn missing_and_hole_return_null() {
            with_string_array(|o| unsafe {
                set_at(o, c"0", c"zero");
                set_at(o, c"2", c"two");

                let entry = &mut *o;
                let hole = entry.array_item_at(1);
                let missing = entry.array_item_at(3);
                assert!(hole.is_null(), "a hole must not invent an item");
                assert!(missing.is_null(), "a missing index must not invent an item");
                assert_eq!(string_at(entry.array_item_at(0)), b"zero");
                assert_eq!(string_at(entry.array_item_at(2)), b"two");
            });
        }

        #[test]
        fn non_array_entry_returns_null() {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(None);
                let table = OptionDef {
                    name: c"not-array",
                    ..OptionDef::UNSPECIFIED
                };
                let o = options_empty(oo, &raw const table);
                let item = (&mut *o).array_item_at(0);
                assert!(item.is_null(), "a non-array entry must not be read as an array");
                options_free(oo);
            }
        }

        /// Numeric keys use `"%u"` spelling, so `"00"` and index 0 find the same item.
        #[test]
        fn numeric_keys_are_canonical_percent_u() {
            with_string_array(|o| unsafe {
                set_at(o, c"00", c"canonical-zero");
                set_at(o, c"0000000001", c"canonical-one");

                let entry = &mut *o;
                let zero = entry.array_item_at(0);
                let one = entry.array_item_at(1);
                assert_eq!(string_at(zero), b"canonical-zero");
                assert_eq!(string_at(one), b"canonical-one");

                let via_get_zero = entry.array_item(b"0");
                let via_get_one = entry.array_item(b"1");
                assert_eq!(zero, via_get_zero, "index 0 must be the canonical item");
                assert_eq!(one, via_get_one, "index 1 must be the canonical item");

                for index in [0 as u32, 1, MAX_INDEX] {
                    let key = CString::new(c_percent_u(index)).expect("%u key is digits");
                    let via_get = entry.array_item(key.as_bytes());
                    let via_index = entry.array_item_at(index);
                    assert_eq!(via_get, via_index, "index {index} diverged from %u get");
                }
            });
        }

        #[test]
        fn parent_is_untouched() {
            let _guard = global_options_guard();
            unsafe {
                let parent = options_create(None);
                global_w_options = parent;
                let options = &mut *options_create(Some(OptionParent::GlobalWindow));
                let table = OptionDef {
                    name: c"test-array",
                    flags: OptionFlags::ARRAY,
                    ..OptionDef::UNSPECIFIED
                };
                let entry = options_empty(options, &raw const table);
                set_at(entry, c"0", c"child");

                assert_eq!(options.parent(), parent);
                assert_eq!(string_at((&mut *entry).array_item_at(0)), b"child");
                assert_eq!(options.parent(), parent, "lookup must not rewrite parent");
                assert!(ptr::eq((*entry).owner, options), "lookup must not rewrite array owner");

                options_free(options);
                options_free(parent);
                global_w_options = ptr::null_mut();
            }
        }

        /// Missing stays a null handle. A stored empty string and a stored number 0
        /// are payloads on an existing item, not sentinels for absence.
        #[test]
        fn accessors_keep_missing_null_string_and_number_zero_distinct() {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(None);
                let mut table = OptionDef {
                    name: c"test-array",
                    flags: OptionFlags::ARRAY,
                    ..OptionDef::UNSPECIFIED
                };
                let o = options_empty(oo, &raw const table);

                let entry = &mut *o;
                let missing = entry.array_item(b"");
                assert!(missing.is_null(), "a bad key must stay missing");

                set_at(o, c"fresh", c"");
                let fresh = entry.array_item(b"fresh");
                assert!(!fresh.is_null(), "a stored empty string is not a missing item");
                assert_eq!(string_at(fresh), b"");

                let raw = CString::from_vec_with_nul(vec![0xff, b'k', 0]).expect("raw key has one NUL");
                set_at(o, raw.as_c_str(), c"raw");
                assert_eq!(string_at(entry.array_item(raw.as_bytes())), b"raw");

                options_free(oo);

                let oo = options_create(None);
                table.name = c"colour-array";
                table.kind = OptionKind::Colour;
                let o = options_empty(oo, &raw const table);
                set_at(o, c"0", c"0");
                let entry = &mut *o;
                let zero = entry.array_item_at(0);
                assert!(!zero.is_null());
                assert_eq!((&*zero).number(), 0);
                let missing = entry.array_item_at(1);
                assert!(missing.is_null(), "a missing index must stay a null handle, not number 0");
                options_free(oo);
            }
        }
    }

    mod options_string {
        //! Rendering options as text, against real `options` objects.
        //!
        //! [`super::super::options_to_string`] and [`super::super::options_default_to_string`] now
        //! hand out an owned value, so these cases cover what the text itself has to
        //! keep: every scalar type, the signed range C printed with `%lld`, the numeric
        //! and named spellings of a flag, array joining and the empty value a missing or
        //! unusable key renders as, raw non-UTF-8 bytes, and the command boundary where
        //! a C printer still produces the text.
        //!
        //! The allocation cases at the end prove the owned value keeps C's policy: a
        //! refused reservation ends the process under the diagnostic of the branch that
        //! asked for it, and nothing partial is returned.

        use std::ffi::{CStr, CString};

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::global_options_guard;
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        use super::super::*;

        const CHILD_ENV: &str = "SOMA_OPTIONS_STRING_ALLOC_CHILD";
        const CHILD_TEST: &str = "config::options::tests::options_string::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-options-string-";
        const PROCEEDED: &str = "proceeded";

        /// The value the copy path is armed against: long enough that its reservation
        /// is not a size the fixture or the log also asks for.
        const COPY_VALUE_LEN: usize = 4099;

        /// A table entry of one type, owned by the test rather than the options table.
        fn table_entry(name: &'static CStr, kind: OptionKind) -> OptionDef {
            OptionDef {
                name,
                kind,
                ..OptionDef::UNSPECIFIED
            }
        }

        /// One entry holding `number`, rendered both ways C could ask for it.
        fn number_entry_text(kind: OptionKind, number: i64) -> (CString, CString) {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(None);
                let table = table_entry(c"test-number", kind);
                let o = options_empty(oo, &raw const table);
                (*o).value = OptionValue::Number(number);
                let plain = options_to_string(o, ptr::null(), 0 as i32);
                let numeric = options_to_string(o, ptr::null(), 1 as i32);
                options_free(oo);
                (plain, numeric)
            }
        }

        /// One string entry holding `value`, rendered as text.
        fn string_entry_text(value: &[u8]) -> CString {
            let _guard = global_options_guard();
            let stored = CString::new(value).expect("stored value has no interior NUL");
            unsafe {
                let oo = options_create(None);
                let table = table_entry(c"test-string", OptionKind::String);
                let o = options_empty(oo, &raw const table);
                (*o).value = OptionValue::String(stored);
                let text = options_to_string(o, ptr::null(), 0 as i32);
                options_free(oo);
                text
            }
        }

        /// A string array holding `elements` in the given key order, plus whatever the
        /// body asks it for.
        fn with_string_array(elements: &[(&CStr, &CStr)], body: impl FnOnce(*mut OptionEntry)) {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(None);
                let mut table = table_entry(c"test-array", OptionKind::String);
                table.flags = OptionFlags::ARRAY;
                let o = options_empty(oo, &raw const table);
                for (key, value) in elements {
                    if let Err(error) = options_array_set(o, key, value, false) {
                        panic!("options_array_set {key:?} failed: {:?}", error.message());
                    }
                }
                body(o);
                options_free(oo);
            }
        }

        #[test]
        fn scalar_types_render_the_way_c_printed_them() {
            assert_eq!(string_entry_text(b"hello").as_bytes(), b"hello");
            assert_eq!(string_entry_text(b"").as_bytes(), b"");

            let (plain, numeric) = number_entry_text(OptionKind::Number, 42);
            assert_eq!(plain.as_bytes(), b"42");
            assert_eq!(numeric.as_bytes(), b"42", "a number ignores the numeric request");

            let (colour, _) = number_entry_text(OptionKind::Colour, 1);
            assert_eq!(colour.as_bytes(), b"red");
        }

        #[test]
        fn numbers_keep_the_whole_signed_range() {
            for number in [i64::MIN, -1, 0, i64::MAX] {
                let (plain, _) = number_entry_text(OptionKind::Number, number);
                assert_eq!(
                    plain.as_bytes(),
                    number
                        .to_string()
                        .as_bytes(),
                    "number {number} did not survive"
                );
            }
        }

        /// A flag is `on`/`off` by name and the stored number when the caller asks for
        /// it numerically, which is what the format tree reads.
        #[test]
        fn flags_keep_both_spellings() {
            let (off, off_numeric) = number_entry_text(OptionKind::Flag, 0);
            assert_eq!(off.as_bytes(), b"off");
            assert_eq!(off_numeric.as_bytes(), b"0");

            let (on, on_numeric) = number_entry_text(OptionKind::Flag, 1);
            assert_eq!(on.as_bytes(), b"on");
            assert_eq!(on_numeric.as_bytes(), b"1");
        }

        #[test]
        fn choices_and_keys_render_their_names() {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(None);
                let mut table = table_entry(c"test-choice", OptionKind::Choice);
                table.choices = &[c"first", c"second"];
                let o = options_empty(oo, &raw const table);
                (*o).value = OptionValue::Number(1);
                let text = options_to_string(o, ptr::null(), 0 as i32);
                assert_eq!(text.as_bytes(), b"second");
                options_free(oo);

                let oo = options_create(None);
                let table = table_entry(c"test-key", OptionKind::Key);
                let o = options_empty(oo, &raw const table);
                (*o).value = OptionValue::Number('a' as i64);
                let text = options_to_string(o, ptr::null(), 0 as i32);
                assert_eq!(
                    text.as_bytes(),
                    &Key::from_char('a').name(false)[..],
                    "a key renders through the same lookup C used"
                );
                options_free(oo);
            }
        }

        /// Raw bytes survive: an option value is not required to be UTF-8, and the
        /// owned value ends where the stored C string ended.
        #[test]
        fn non_utf8_values_are_kept_byte_for_byte() {
            let raw: &[u8] = &[0xff, 0xfe, b'x', 0x80];
            assert_eq!(string_entry_text(raw).as_bytes(), raw);
        }

        #[test]
        fn defaults_render_every_type() {
            let _guard = global_options_guard();
            unsafe {
                let mut string = table_entry(c"d-string", OptionKind::String);
                string.default_string = Some(c"a default");
                assert_eq!(options_default_to_string(&raw const string).as_bytes(), b"a default");

                // A command default is its configured text, not a parsed list.
                let mut command = table_entry(c"d-command", OptionKind::Command);
                command.default_string = Some(c"display-message hi");
                assert_eq!(options_default_to_string(&raw const command).as_bytes(), b"display-message hi");

                let mut number = table_entry(c"d-number", OptionKind::Number);
                number.default_number = i64::MIN;
                assert_eq!(
                    options_default_to_string(&raw const number).as_bytes(),
                    i64::MIN
                        .to_string()
                        .as_bytes()
                );

                let mut flag = table_entry(c"d-flag", OptionKind::Flag);
                flag.default_number = 1;
                assert_eq!(options_default_to_string(&raw const flag).as_bytes(), b"on");
                flag.default_number = 0;
                assert_eq!(options_default_to_string(&raw const flag).as_bytes(), b"off");

                let mut colour = table_entry(c"d-colour", OptionKind::Colour);
                colour.default_number = 1;
                assert_eq!(options_default_to_string(&raw const colour).as_bytes(), b"red");

                let mut choice = table_entry(c"d-choice", OptionKind::Choice);
                choice.choices = &[c"first", c"second"];
                choice.default_number = 0;
                assert_eq!(options_default_to_string(&raw const choice).as_bytes(), b"first");

                let mut key = table_entry(c"d-key", OptionKind::Key);
                key.default_number = 'a' as i64;
                assert_eq!(
                    options_default_to_string(&raw const key).as_bytes(),
                    &Key::from_char('a').name(false)[..]
                );
            }
        }

        /// A command option's text still comes from the C printer, which is copied at
        /// that boundary rather than handed on.
        #[test]
        fn command_options_print_through_the_c_printer() {
            let _guard = global_options_guard();
            unsafe {
                let oo = options_create(None);
                // Parsing the default looks up `command-alias` in the server
                // options, which must exist as they do in tmux.
                global_options = oo;
                let mut table = table_entry(c"test-command", OptionKind::Command);
                table.default_string = Some(c"display-message hi");
                let o = options_default(oo, &raw const table);
                assert!(!o.is_null(), "options_default must yield a command entry");

                let text = options_to_string(o, ptr::null(), 0 as i32);
                let printed = cmd_list_print(
                    (*o).value
                        .command(),
                    0 as i32,
                );
                assert_eq!(
                    text.as_bytes(),
                    CStr::from_ptr(printed).to_bytes(),
                    "the owned value must be the printer's text"
                );
                free(printed as *mut ::core::ffi::c_void);
                global_options = ptr::null_mut();
                options_free(oo);
            }
        }

        #[test]
        fn arrays_join_elements_with_one_space_in_key_order() {
            with_string_array(&[(c"0", c"zero"), (c"2", c"two"), (c"1", c"one")], |o| unsafe {
                let joined = options_to_string(o, ptr::null(), 0 as i32);
                assert_eq!(joined.as_bytes(), b"zero one two");
            });
        }

        /// An element that renders as nothing still takes its place in the join, so the
        /// separators keep counting the elements.
        #[test]
        fn empty_elements_keep_their_place_in_the_join() {
            with_string_array(&[(c"0", c""), (c"1", c"one"), (c"2", c"")], |o| unsafe {
                let joined = options_to_string(o, ptr::null(), 0 as i32);
                assert_eq!(joined.as_bytes(), b" one ");
            });
        }

        #[test]
        fn empty_array_and_unusable_keys_render_as_the_empty_value() {
            with_string_array(&[], |o| unsafe {
                assert_eq!(
                    options_to_string(o, ptr::null(), 0 as i32).as_bytes(),
                    b"",
                    "an array with no elements has no text"
                );
                assert_eq!(
                    options_to_string(o, c"0".as_ptr(), 0 as i32).as_bytes(),
                    b"",
                    "a missing key has no text"
                );
                assert_eq!(
                    options_to_string(o, c"".as_ptr(), 0 as i32).as_bytes(),
                    b"",
                    "an unusable key has no text"
                );
            });

            with_string_array(&[(c"0", c"zero")], |o| unsafe {
                assert_eq!(
                    options_to_string(o, c"0".as_ptr(), 0 as i32).as_bytes(),
                    b"zero",
                    "a present key still renders its element"
                );
            });
        }

        /// The reservation the armed case refuses, taken from the same allocator the
        /// writer uses rather than from the requested length.
        fn reservation_size(bytes: usize) -> usize {
            let mut probe = Vec::<u8>::new();
            probe
                .try_reserve(bytes)
                .expect("probe reserve");
            probe.capacity()
        }

        fn terminated_reservation_size(bytes: usize) -> usize {
            let mut probe = Vec::<u8>::new();
            probe
                .try_reserve_exact(bytes + 1)
                .expect("probe reserve");
            probe.capacity()
        }

        #[test]
        fn copy_allocation_failure_exits_like_xstrdup() {
            // The copied branches are the ones C reached through `xstrdup`.
            prove_fatal(
                "options-string-copy",
                reservation_size(COPY_VALUE_LEN),
                "fatal: Cannot allocate memory: xstrdup",
            );
        }

        #[test]
        fn number_allocation_failure_exits_like_xvasprintf() {
            // The formatted branches are the ones C reached through `xasprintf`.
            prove_fatal(
                "options-string-number",
                reservation_size(
                    i64::MIN
                        .to_string()
                        .len(),
                ),
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        #[test]
        fn array_join_allocation_failure_exits_like_xvasprintf() {
            prove_fatal(
                "options-string-array",
                terminated_reservation_size(ARRAY_JOIN_LEN),
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        /// Negative control: the same child and the same payloads with only the refused
        /// reservation removed, so the fatal exits above are attributable to the
        /// injected failure rather than to the fixture.
        #[test]
        fn rendering_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("options-string-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, reservation_size(COPY_VALUE_LEN), None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "control child never rendered the options",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean options-string allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} proceeded after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean options-string allocation directory");
        }

        /// Elements chosen so the joined length is distinctive, and so the join's own
        /// buffer is the reservation the array case refuses.
        const ARRAY_ELEMENT: &CStr = c"0123456789012345678901234567890123456789012345678901234567890123";
        const ARRAY_JOIN_LEN: usize = 64 * 3 + 2;

        /// Same real options for the injected failures and the control. Arm after the
        /// log and the fixtures are in place so the one-shot refusal hits a rendering
        /// reservation rather than setup.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"options-string".as_ptr());
            }
            // The payload itself is as long as the refused reservation, so it is built
            // before arming: only a rendering allocation may meet the injected failure.
            let payload = vec![b'v'; COPY_VALUE_LEN];
            arm_interposer();

            let copied = string_entry_text(&payload);
            assert_eq!(
                copied
                    .as_bytes()
                    .len(),
                COPY_VALUE_LEN
            );

            let (number, _) = number_entry_text(OptionKind::Number, i64::MIN);
            assert_eq!(
                number.as_bytes(),
                i64::MIN
                    .to_string()
                    .as_bytes()
            );

            with_string_array(
                &[(c"0", ARRAY_ELEMENT), (c"1", ARRAY_ELEMENT), (c"2", ARRAY_ELEMENT)],
                |o| unsafe {
                    let joined = options_to_string(o, ptr::null(), 0 as i32);
                    assert_eq!(
                        joined
                            .as_bytes()
                            .len(),
                        ARRAY_JOIN_LEN
                    );
                },
            );

            std::fs::write(PROCEEDED, b"1").expect("failed to record options-string progress");
        }
    }

    mod option_store_snapshot {
        //! One pass over real option trees built from the whole schema, pinned by a hash
        //! of its rendered text.
        //!
        //! The trees are the ones a server builds (global server, session and window
        //! options, then a session, a window and a pane below them). A corpus of
        //! set/append/unset, array index, array assign, style and lookup operations runs
        //! against them, and every result, error text, listing in name order, array
        //! iteration and parent lookup is written into one transcript. The storage
        //! representation may change underneath; the transcript may not.

        use std::ffi::CStr;
        use std::io::Write as _;

        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options_table::OptionScope;
        use crate::mux::window::window_empty;
        use crate::terminal::style::style_tostring;

        use super::super::*;

        const LABELS: [&str; 6] = ["server", "global-session", "global-window", "session", "window", "pane"];
        const SESSION: usize = 3;
        const WINDOW: usize = 4;
        const PANE: usize = 5;

        /// FNV-1a over the transcript; stable across toolchains, unlike `DefaultHasher`.
        /// Recorded against the C-shaped storage (global side maps and a union)
        /// before it was replaced.
        const TRANSCRIPT_HASH: u64 = 16_937_469_333_577_967_902;

        fn fnv1a(bytes: &[u8]) -> u64 {
            // Wraps like C: FNV-1a multiplies modulo 2^64.
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        /// A pane registered in a registered window that owns `window_options`, so a
        /// pane tree can reach its window's tree the way a real pane does.
        unsafe fn register_pane(model: ModelHandle, window_options: *mut OptionStore) -> PaneKey {
            let mut window = Box::new(window_empty());
            window.model = Some(model);
            window.options = window_options;
            let window_pointer = &raw mut *window;
            let Ok(window_key) = model.with_registry(|registry| registry.try_insert_window(window)) else {
                panic!("window fixture insertion failed");
            };
            (*window_pointer).key = Some(window_key);
            let mut pane = Box::new(window_pane::empty());
            pane.model = Some(model);
            (*&raw mut *pane).set_window(&*window_pointer);
            let Ok(pane_key) = model.with_registry(|registry| registry.try_insert_pane(pane)) else {
                panic!("pane fixture insertion failed");
            };
            pane_key
        }

        /// The trees a server builds from the schema, installed as the process globals
        /// so unset-to-default behaves as it does for real global options.
        unsafe fn build_trees(model: ModelHandle) -> [*mut OptionStore; 6] {
            let server = options_create(None);
            let global_session = options_create(None);
            let global_window = options_create(None);
            // Installed first, as tmux does: parsing command defaults reads
            // `command-alias` from the server options.
            global_options = server;
            global_s_options = global_session;
            global_w_options = global_window;
            for oe in OPTIONS_TABLE {
                if oe
                    .scope
                    .contains(OptionScope::SERVER)
                {
                    options_default(server, oe);
                }
                if oe
                    .scope
                    .contains(OptionScope::SESSION)
                {
                    options_default(global_session, oe);
                }
                if oe
                    .scope
                    .contains(OptionScope::WINDOW)
                {
                    options_default(global_window, oe);
                }
            }
            let session = options_create(Some(OptionParent::GlobalSession));
            let window = options_create(Some(OptionParent::GlobalWindow));
            let pane = options_create(Some(OptionParent::PaneWindow {
                model,
                pane: register_pane(model, window),
            }));
            [server, global_session, global_window, session, window, pane]
        }

        unsafe fn free_trees(trees: [*mut OptionStore; 6]) {
            for oo in trees
                .into_iter()
                .rev()
            {
                options_free(oo);
            }
            global_options = ptr::null_mut();
            global_s_options = ptr::null_mut();
            global_w_options = ptr::null_mut();
        }

        fn label(trees: &[*mut OptionStore; 6], oo: *mut OptionStore) -> &'static str {
            trees
                .iter()
                .position(|tree| ptr::addr_eq(*tree, oo))
                .map_or("unknown", |index| LABELS[index])
        }

        /// A `Result` recorded in the same shape as a C return code and cause.
        fn record_result(out: &mut Vec<u8>, operation: &str, subject: &CStr, result: Result<(), OptionError>) {
            match result {
                Ok(()) => writeln!(out, "{operation} {subject:?} -> 0").unwrap(),
                Err(error) => {
                    writeln!(out, "{operation} {subject:?} -> -1 cause={:?}", error.message()).unwrap()
                }
            }
        }

        unsafe fn set(out: &mut Vec<u8>, oo: *mut OptionStore, name: &CStr, value: Option<&CStr>, append: bool) {
            let result =
                options_set_from_string(oo, options_search(name.as_ptr()), name.as_ptr(), value, append);
            record_result(out, "set", name, result);
        }

        /// The entry `set-option` writes an array item into: this tree's own, created
        /// empty when only a parent holds the option.
        unsafe fn own_array(oo: *mut OptionStore, name: &CStr) -> *mut OptionEntry {
            // SAFETY: snapshot trees stay live for the complete corpus run.
            let options = &mut *oo;
            let o = options.get_only(name.to_bytes());
            if !o.is_null() {
                return o;
            }
            options_empty(oo, options_search(name.as_ptr()))
        }

        unsafe fn array_set(
            out: &mut Vec<u8>,
            o: *mut OptionEntry,
            key: &CStr,
            value: Option<&CStr>,
            append: bool,
        ) {
            let result = match value {
                Some(value) => options_array_set(o, key, value, append),
                None => options_array_unset(o, key),
            };
            record_result(out, "array-set", key, result);
        }

        unsafe fn array_assign(out: &mut Vec<u8>, o: *mut OptionEntry, value: &CStr) {
            record_result(out, "array-assign", value, options_array_assign(o, value));
        }

        unsafe fn unset(out: &mut Vec<u8>, oo: *mut OptionStore, name: &CStr, key: Option<&CStr>) {
            // SAFETY: snapshot trees stay live for the complete corpus run.
            let options = &mut *oo;
            let o = options.get_only(name.to_bytes());
            if o.is_null() {
                writeln!(out, "unset {name:?} -> not set here").unwrap();
                return;
            }
            record_result(out, "unset", name, options_remove_or_default(o, key));
        }

        unsafe fn style(out: &mut Vec<u8>, oo: *mut OptionStore, name: &CStr) {
            let style = options_string_to_style(oo, name.as_ptr(), ptr::null_mut());
            if style.is_null() {
                writeln!(out, "style {name:?} -> invalid").unwrap();
            } else {
                let text = style_tostring(&*style);
                writeln!(out, "style {name:?} -> {:?}", String::from_utf8_lossy(&text)).unwrap();
            }
        }

        /// Every entry in name order; arrays item by item in key order, then joined.
        unsafe fn dump_tree(out: &mut Vec<u8>, name: &str, oo: *mut OptionStore) {
            writeln!(out, "[{name}]").unwrap();
            let mut o = options_first(oo);
            while !o.is_null() {
                let option = (&*o).name();
                if options_is_array(o) != 0 {
                    let mut a = options_array_first(o);
                    while !a.is_null() {
                        let key = (&*a).key();
                        let value =
                            options_to_string(o, build_c_string_or_fatal(|value| value.bytes(&key)).as_ptr(), 0);
                        writeln!(out, "{option:?}[{key:?}] = {value:?}").unwrap();
                        a = options_array_next(a);
                    }
                    let joined = options_to_string(o, ptr::null(), 0);
                    writeln!(out, "{option:?} = {joined:?}").unwrap();
                } else {
                    let plain = options_to_string(o, ptr::null(), 0);
                    let numeric = options_to_string(o, ptr::null(), 1);
                    writeln!(out, "{option:?} = {plain:?} / {numeric:?}").unwrap();
                }
                o = options_next(o);
            }
        }

        unsafe fn lookups(out: &mut Vec<u8>, trees: &[*mut OptionStore; 6], from: usize) {
            for name in [
                c"base-index",
                c"status-left",
                c"@user",
                c"automatic-rename",
                c"pane-colours",
                c"update-environment",
                c"history-limit",
                c"window-status-style",
                c"no-such-option",
            ] {
                let options = &mut *trees[from];
                let o = options.get(name.to_bytes());
                if o.is_null() {
                    writeln!(out, "get {} {name:?} -> missing", LABELS[from]).unwrap();
                    continue;
                }
                let value = options_to_string(o, ptr::null(), 0);
                writeln!(out, "get {} {name:?} -> {} {value:?}", LABELS[from], label(trees, options_owner(o)))
                    .unwrap();
            }
        }

        unsafe fn matches(out: &mut Vec<u8>, trees: &[*mut OptionStore; 6], from: usize) {
            for text in [
                c"automatic-ren",
                c"status-l",
                c"pane-colours[3]",
                c"pane-colours[003]",
                c"update-environment[name]",
                c"pane-colours[]",
                c"@user",
                c"nope",
            ] {
                let found = options_match_get(trees[from], text, false);
                let ambiguous = matches!(found, Err(OptionMatchError::Ambiguous));
                write!(out, "match {} {text:?} -> ambiguous={}", LABELS[from], u8::from(ambiguous)).unwrap();
                if let Ok(Some((o, key))) = found {
                    write!(out, " {:?} in {}", (&*o).name(), label(trees, options_owner(o))).unwrap();
                    if let Some(key) = key {
                        write!(out, " key={key:?}").unwrap();
                    }
                }
                out.push(b'\n');
            }
        }

        unsafe fn run_corpus(out: &mut Vec<u8>, trees: &[*mut OptionStore; 6]) {
            let [server, global_session, global_window, session, window, pane] = *trees;

            // Scalars of every kind, their appends, toggles and rejected values.
            set(out, global_session, c"status-left", Some(c"[#S] x"), false);
            set(out, global_session, c"status-left", Some(c" more"), true);
            set(out, session, c"status-left", Some(c"mine"), false);
            set(out, session, c"base-index", Some(c"3"), false);
            set(out, session, c"base-index", Some(c"-5"), false);
            set(out, session, c"base-index", Some(c"x"), false);
            set(out, session, c"status", Some(c"2"), false);
            set(out, session, c"status", Some(c"sometimes"), false);
            set(out, window, c"mode-keys", None, false);
            set(out, global_session, c"prefix", Some(c"C-a"), false);
            set(out, global_session, c"prefix", Some(c"Nope-Nope"), false);
            set(out, global_session, c"status-bg", Some(c"colour123"), false);
            set(out, global_session, c"status-bg", Some(c"mauve"), false);
            set(out, global_window, c"display-panes-colour", Some(c"red"), false);
            set(out, global_window, c"display-panes-colour", Some(c"mauve"), false);
            set(out, window, c"automatic-rename", None, false);
            set(out, pane, c"automatic-rename", Some(c"yes"), false);
            set(out, pane, c"automatic-rename", Some(c"maybe"), false);
            set(out, server, c"buffer-limit", Some(c"1"), false);
            set(out, server, c"buffer-limit", Some(c"0"), false);
            set(out, global_window, c"window-status-style", Some(c"fg=red,bold"), false);
            set(out, window, c"window-status-style", Some(c"bg=blue"), false);
            set(out, window, c"window-status-style", Some(c"fg=nope"), false);
            set(out, global_session, c"status-left", None, false);
            set(out, pane, c"not-an-option", Some(c"x"), false);

            // User options are strings that append without a separator.
            (&mut *pane).set_string(b"@user", b"v1", false);
            (&mut *pane).set_string(b"@user", b"v2", true);
            (&mut *session).set_string(b"@user", b"s", false);

            // Styles, including the cached second read and a format that cannot be
            // expanded without a tree.
            style(out, window, c"window-status-style");
            style(out, window, c"window-status-style");
            style(out, pane, c"window-status-style");
            (&mut *window).set_string(b"window-status-style", b"#{?pane_active,fg=red,}", false);
            style(out, window, c"window-status-style");
            style(out, window, c"status-left");
            style(out, window, c"no-such-option");

            // A string array: assignment splits on the separator into the first free
            // indexes, and named keys sort after every number.
            let environment = own_array(session, c"update-environment");
            options_array_clear(environment);
            array_assign(out, environment, c"FOO BAR,,BAZ");
            array_set(out, environment, c"7", Some(c"seven"), false);
            array_set(out, environment, c"7", Some(c"+"), true);
            array_set(out, environment, c"8", Some(c"eight"), true);
            array_set(out, environment, c"name", Some(c"named"), false);
            array_set(out, environment, c"Name", Some(c"Named"), false);
            array_set(out, environment, c"010", Some(c"ten"), false);
            array_set(out, environment, c"", Some(c"empty-key"), false);
            array_set(out, environment, c"99999999999", Some(c"too-big"), false);
            array_set(out, environment, c"4294967295", Some(c"max"), false);
            array_set(out, environment, c"1", None, false);
            array_assign(out, environment, c"FILL");
            array_assign(out, environment, c"");
            unset(out, session, c"update-environment", Some(c"8"));
            unset(out, session, c"update-environment", Some(c"x!"));
            unset(out, session, c"update-environment", Some(c""));

            // A colour array and its rejected values.
            let colours = own_array(window, c"pane-colours");
            array_set(out, colours, c"3", Some(c"red"), false);
            array_set(out, colours, c"0", Some(c"colour7"), false);
            array_set(out, colours, c"1", Some(c"mauve"), false);
            array_set(out, colours, c"1", Some(c"blue"), true);
            array_assign(out, colours, c"green,yellow");

            // A hook: an array of commands whose separator is empty, so assignment
            // takes the whole text as one command.
            let hook = own_array(global_session, c"after-bind-key");
            array_assign(out, hook, c"display-message hi; display-message there");
            array_set(out, hook, c"4", Some(c"list-keys"), false);
            array_set(out, hook, c"5", Some(c"display-message \"unterminated"), false);
            array_set(out, hook, c"4", Some(c"list-keys"), true);

            // A scalar option is not an array.
            let scalar = (&mut *session).get_only(b"base-index");
            array_set(out, scalar, c"0", Some(c"x"), false);

            // Unsetting removes a local value and resets a global one to its default.
            unset(out, session, c"base-index", None);
            unset(out, session, c"base-index", None);
            unset(out, global_session, c"status-left", None);
            unset(out, window, c"window-status-style", None);
            unset(out, pane, c"@user", None);
            unset(out, global_window, c"pane-colours", None);
        }

        #[test]
        fn listings_lookups_and_errors_are_unchanged() {
            let _guard = global_options_guard();
            let mut out = Vec::new();
            let owner = Box::new(crate::app::core::CoreState::new());
            unsafe {
                let trees = build_trees(owner.handle());
                run_corpus(&mut out, &trees);
                for (index, name) in LABELS
                    .iter()
                    .enumerate()
                {
                    dump_tree(&mut out, name, trees[index]);
                }
                for from in [SESSION, WINDOW, PANE] {
                    lookups(&mut out, &trees, from);
                    matches(&mut out, &trees, from);
                }
                free_trees(trees);
            }
            let hash = fnv1a(&out);
            assert_eq!(hash, TRANSCRIPT_HASH, "option transcript changed:\n{}", String::from_utf8_lossy(&out));
        }
    }

    mod option_parsing {
        //! Name/key parsing, prefix matching and choice lookup, whose byte-slice
        //! implementations replaced C string scanning.

        use std::ffi::{CStr, CString};

        use super::super::*;

        fn parsed(text: &CStr) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
            options_parse(text).map(|(name, key)| {
                (
                    name.as_bytes()
                        .to_vec(),
                    key.map(|key| {
                        key.as_bytes()
                            .to_vec()
                    }),
                )
            })
        }

        #[test]
        fn names_and_keys_split_like_c() {
            assert_eq!(parsed(c"status"), Some((b"status".to_vec(), None)));
            assert_eq!(parsed(c"pane-colours[007]"), Some((b"pane-colours".to_vec(), Some(b"7".to_vec()))));
            assert_eq!(
                parsed(c"update-environment[DISPLAY]"),
                Some((b"update-environment".to_vec(), Some(b"DISPLAY".to_vec())))
            );
            // A key right after `[` names an empty option, which matching refuses later.
            assert_eq!(parsed(c"[0]"), Some((Vec::new(), Some(b"0".to_vec()))));
            for malformed in [c"", c"a[]", c"a[1", c"a[1]x", c"a[1]]", c"a[99999999999]"] {
                assert_eq!(parsed(malformed), None, "{malformed:?}");
            }
            // The key runs to the first `]`, so a `[` inside it is part of the name.
            assert_eq!(parsed(c"a[b[c]"), Some((b"a".to_vec(), Some(b"b[c".to_vec()))));
            let raw = CString::new(vec![b'@', 0xff, b'[', 0xfe, b']']).unwrap();
            assert_eq!(parsed(&raw), Some((vec![b'@', 0xff], Some(vec![0xfe]))));
        }

        #[test]
        fn matching_prefers_exact_then_unique_prefix() {
            let name = |text: &CStr| options_match_name(text).map(|(name, key)| (name.into_bytes(), key));
            assert_eq!(name(c"status"), Ok((b"status".to_vec(), None)));
            assert_eq!(name(c"pane-colors[2]"), Ok((b"pane-colours".to_vec(), Some(c"2".to_owned()))));
            assert_eq!(name(c"automatic-rename-f"), Ok((b"automatic-rename-format".to_vec(), None)));
            assert_eq!(name(c"automatic-ren"), Err(OptionMatchError::Ambiguous));
            assert_eq!(name(c"status-l"), Err(OptionMatchError::Ambiguous));
            assert_eq!(name(c"[0]"), Err(OptionMatchError::Ambiguous));
            assert_eq!(name(c"nope"), Err(OptionMatchError::Unknown));
            assert_eq!(name(c"status[]"), Err(OptionMatchError::Unknown));
            assert_eq!(name(c"@mine[x]"), Ok((b"@mine".to_vec(), Some(c"x".to_owned()))));
        }

        #[test]
        fn choices_are_found_by_exact_name() {
            let definition = OptionDef {
                name: c"test-choice",
                kind: OptionKind::Choice,
                choices: &[c"off", c"on"],
                ..OptionDef::UNSPECIFIED
            };
            assert_eq!(options_find_choice(&definition, b"on"), Ok(1));
            assert_eq!(options_find_choice(&definition, b"off"), Ok(0));
            assert_eq!(
                options_find_choice(&definition, b"ON").map_err(|error| error
                    .message()
                    .to_owned()),
                Err(c"unknown value: ON".to_owned())
            );
        }
    }
}
