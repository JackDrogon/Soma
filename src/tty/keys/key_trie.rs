use super::parse_result::{ParseResult, Parsed, Unparsed};
use super::tables::{RAW_KEYS, TERMINFO_KEYS, XTERM_KEY_TEMPLATES, XTERM_MODIFIERS};
use crate::config::options::ArrayKey;
use crate::kernel::key::{KEYC_NUSER, Key};
use crate::log_debug;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::{LoggedCharacterTable, Utf8CharExt};
use crate::text::c_string_bytes;
use crate::text::utf8::{Utf8Char, Utf8DecodeStatus};
use crate::text::width::WidthTable;
use crate::tty::Tty;
use crate::tty::term::TermCaps;
use bstr::BString;

/// The sequences a client terminal sends for keys, matched against the start
/// of its input. Each tty builds its own from the built-in tables, its terminfo
/// keys and `user-keys`.
///
/// Children stay in the order they were added: the "keys in list" log line
/// walks each node's first child, as C walked the root of each level of its
/// ternary tree, which was the first node added there.
/// Owns the nodes corresponding to the terminal's upstream `struct tty_key` tree;
/// only insertion mutates them, and decoding never exposes their representation.
#[derive(Default)]
pub struct KeyTrie {
    roots: Vec<KeyTrieNode>,
}

/// One byte of the stored sequences; `key` is set where a sequence ends.
/// Owns its ordered children, replacing the links of upstream `struct tty_key`.
struct KeyTrieNode {
    byte: u8,
    key: Option<Key>,
    children: Vec<KeyTrieNode>,
}

impl KeyTrieNode {
    /// The nodes for `sequence` (not empty), ending in `key`.
    /// Ports the node allocation in `tty_keys_add1()`; the caller supplies a nonempty suffix.
    #[must_use]
    fn path(sequence: &[u8], key: Key) -> Self {
        let (last, leading) = sequence
            .split_last()
            .expect("a stored sequence is not empty");
        let leaf = Self {
            byte: *last,
            key: Some(key),
            children: Vec::new(),
        };
        leading
            .iter()
            .rev()
            .fold(leaf, |child, byte| Self {
                byte: *byte,
                key: None,
                children: vec![child],
            })
    }

    /// A key that no longer sequence continues ends a match even when more
    /// input follows.
    /// Mirrors the terminal-node stopping rule in `tty_keys_find1()`.
    #[inline]
    fn ends_match(&self) -> bool {
        self.children
            .is_empty()
            && self
                .key
                .is_some()
    }
}

impl KeyTrie {
    /// Prepares the complete key table before the terminal is installed in its client.
    /// Ports `tty_keys_build()` in xterm/raw/terminfo/user order, borrowing configuration
    /// and capabilities without retaining them. Empty sequences are ignored; additions are logged.
    pub fn for_terminal(
        characters: &LoggedCharacterTable,
        user_keys: Vec<(ArrayKey, BString)>,
        term: &TermCaps,
    ) -> Self {
        let mut keys = KeyTrie::default();
        for template in &XTERM_KEY_TEMPLATES {
            for (parameter, modifiers) in XTERM_MODIFIERS
                .iter()
                .enumerate()
                .skip(2)
            {
                let digit = b'0' + parameter as u8;
                let sequence: Vec<u8> = template
                    .template
                    .iter()
                    .map(|byte| if *byte == b'_' { digit } else { *byte })
                    .collect();
                keys.add(characters, &sequence, template.key | *modifiers);
            }
        }
        for raw in &RAW_KEYS {
            keys.add(characters, raw.sequence, raw.key);
        }
        for terminfo in &TERMINFO_KEYS {
            let sequence = term.string(terminfo.code);
            keys.add(characters, sequence, terminfo.key);
        }
        for (key, sequence) in user_keys {
            let ArrayKey::Index(index) = key else {
                continue;
            };
            if index <= KEYC_NUSER {
                keys.add(characters, &sequence, Key::from(u64::from(Key::USER) + u64::from(index)));
            }
        }
        keys
    }

    /// Matches the start of `input`, returning the node reached and the bytes
    /// it took. The walk stops at the end of `input` (the node may have no key
    /// yet, or continue) or at a leaf with a key. A byte no sequence continues
    /// with is no match at all, even past a shorter key.
    /// Port of `tty_keys_find()` / `tty_keys_find1()`; empty input also returns `None`.
    #[must_use]
    fn find(&self, input: &[u8]) -> Option<(&KeyTrieNode, usize)> {
        let mut level = &self.roots;
        for (index, byte) in input
            .iter()
            .enumerate()
        {
            let node = level
                .iter()
                .find(|node| node.byte == *byte)?;
            let size = index + 1;
            if size == input.len() || node.ends_match() {
                return Some((node, size));
            }
            level = &node.children;
        }
        None
    }

    /// Port of `tty_keys_next1()`: matches a stored key before falling back to UTF-8.
    /// `input` must be nonempty. Returns `Partial` for an unfinished character or a
    /// key with descendants before the escape timer expires; expiry resolves the
    /// shorter key but makes truncated UTF-8 `NoMatch`. Invalid UTF-8 or an unknown
    /// sequence is also `NoMatch`. Prefix nodes without a key wait until expiry too.
    /// Unicode packing may intern a character, but terminal state is not committed here.
    pub(super) fn tty_keys_lookup(
        &self,
        tables: (&WidthTable, &LoggedCharacterTable),
        input: &[u8],
        expired: bool,
        client_name: &[u8],
    ) -> ParseResult<Key> {
        let (widths, characters) = tables;
        let name = LogBytes::new(client_name);
        log_debug!(
            "{name}: next key is {} ({}) (expired={})",
            input.len(),
            LogBytes::new(c_string_bytes(input)),
            i32::from(expired),
            name = name,
        );
        let found = self.find(input);
        if let Some((node, matched)) = found
            && let Some(key) = node.key
        {
            for link in std::iter::successors(Some(node), |link| {
                link.children
                    .first()
            }) {
                let listed = link
                    .key
                    .unwrap_or(Key::UNKNOWN);
                log_debug!("{name}: keys in list: {:#x}", u64::from(listed), name = name);
            }
            if !node
                .children
                .is_empty()
                && !expired
            {
                return Err(Unparsed::Partial);
            }
            return Ok(Parsed {
                size: matched,
                value: key,
            });
        }
        if found.is_some() && !expired {
            return Err(Unparsed::Partial);
        }

        let mut character = Utf8Char::EMPTY;
        if character.open(input[0]) != Utf8DecodeStatus::UTF8_MORE {
            return Err(Unparsed::NoMatch);
        }
        let Some(bytes) = input.get(..character.len()) else {
            return Err(if expired { Unparsed::NoMatch } else { Unparsed::Partial });
        };
        let mut state = Utf8DecodeStatus::UTF8_MORE;
        for &byte in &bytes[1..] {
            state = character.append(widths, byte);
        }
        // Only a complete character may be packed: an invalid one has no usable width.
        if state != Utf8DecodeStatus::UTF8_DONE {
            return Err(Unparsed::NoMatch);
        }
        let (packed_state, packed) = characters.pack_or_blank(&character);
        if packed_state != Utf8DecodeStatus::UTF8_DONE {
            return Err(Unparsed::NoMatch);
        }
        let key = Key::from(u64::from(packed));
        log_debug!(
            "{name}: UTF-8 key {} {:#x}",
            LogBytes::new(c_string_bytes(character.as_bytes())),
            u64::from(key),
            name = name
        );
        Ok(Parsed {
            size: character.len(),
            value: key,
        })
    }

    /// Stores `key` for `sequence`. Where a lookup of `sequence` stops at an
    /// existing node, that node's key is replaced instead -- including a leaf
    /// that `sequence` extends, as C did.
    /// Port of `tty_keys_add()`: ignores empty sequences and logs insertions or replacements.
    fn add(&mut self, characters: &LoggedCharacterTable, sequence: &[u8], key: Key) {
        // C read past the terminator of an empty sequence; no lookup matches one.
        if sequence.is_empty() {
            return;
        }
        let replaced = self.insert(sequence, key);
        let action = if replaced { "replacing" } else { "new" };
        crate::log_debug!(
            "{action} key {}: {:#x} ({})",
            LogBytes::new(sequence),
            u64::from(key),
            LogBytes::new(&key.name(characters, true)),
        );
    }

    /// Ports `tty_keys_add1()` with `tty_keys_add()`'s existing-match replacement rule.
    /// Requires a nonempty sequence; returns whether an existing node's key was replaced.
    fn insert(&mut self, sequence: &[u8], key: Key) -> bool {
        let mut level = &mut self.roots;
        for (index, byte) in sequence
            .iter()
            .enumerate()
        {
            let Some(position) = level
                .iter()
                .position(|node| node.byte == *byte)
            else {
                level.push(KeyTrieNode::path(&sequence[index..], key));
                return false;
            };
            let node = &mut level[position];
            if index + 1 == sequence.len() || node.ends_match() {
                node.key = Some(key);
                return true;
            }
            level = &mut node.children;
        }
        unreachable!("add rejects empty sequences")
    }
}

/// Rebuilds the tty's key table: the xterm modifier variants, the raw
/// sequences, the terminfo keys and then `user-keys`, each later sequence
/// replacing an earlier key it collides with.
/// Port of `tty_keys_build()`; replaces the terminal's owned trie after construction and logs its entries.
pub fn tty_keys_build(
    characters: &LoggedCharacterTable,
    user_keys: Vec<(ArrayKey, BString)>,
    terminal: &mut Tty,
) {
    terminal.replace_key_trie(KeyTrie::for_terminal(characters, user_keys, terminal.term()));
}

#[cfg(test)]
pub(super) mod tests {
    use super::{Key, KeyTrie, LoggedCharacterTable};
    use bstr::BString;

    /// DIFF.md: an empty `user-keys` entry adds nothing, where C read past its
    /// terminator.
    #[test]
    fn an_empty_key_sequence_is_not_stored() {
        let utf8 = LoggedCharacterTable::default();
        let mut keys = KeyTrie::default();
        keys.add(&utf8, b"", Key::USER);
        assert!(
            keys.roots
                .is_empty()
        );
        keys.add(&utf8, b"zz", Key::USER);
        assert_eq!(
            keys.roots
                .len(),
            1
        );
    }

    mod key_lookup_snapshot {
        //! What a terminal's key table resolves: every sequence it stores (the
        //! built-in tables, the terminfo keys of a few descriptions and
        //! `user-keys`) with each prefix, a trailing byte and a meta prefix,
        //! looked up both before and after the escape timer expires.
        //!
        //! The transcript hash was recorded from the C-shaped `tty_key` tree
        //! before its representation changed.

        use std::collections::BTreeSet;
        use std::fmt::Write as _;

        use crate::config::options::OptionDef;
        use crate::tty::TtyFlags;
        use crate::tty::test_support::TtyFixture;

        use super::super::*;
        use super::BString;

        /// The FNV-1a hash of the transcript the C-shaped `tty_key` tree produced under the UTF-8 `LC_CTYPE`
        /// tmux selects.
        const EXPECTED_TRANSCRIPT_HASH: u64 = 1_962_715_412_364_172_734;

        /// Set to a file path to keep the transcript for inspection.
        const TRANSCRIPT_ENV: &str = "SOMA_TTY_KEYS_SNAPSHOT_TRANSCRIPT";

        const XTERM_KEYS: &[&[u8]] = &[
            b"kf1=\x1bOP",
            b"kf2=\x1bOQ",
            b"kf5=\x1b[15~",
            b"kf13=\x1b[1;2P",
            b"kf63=\x1b[1;4R",
            b"kcuu1=\x1bOA",
            b"kcud1=\x1bOB",
            b"kcuf1=\x1bOC",
            b"kcub1=\x1bOD",
            b"khome=\x1bOH",
            b"kend=\x1bOF",
            b"kich1=\x1b[2~",
            b"kdch1=\x1b[3~",
            b"knp=\x1b[6~",
            b"kpp=\x1b[5~",
            b"kcbt=\x1b[Z",
            b"kUP=\x1b[1;2A",
            b"kUP5=\x1b[1;5A",
            b"kLFT=\x1b[1;2D",
            b"kri=\x1b[1;2A",
            b"kind=\x1b[1;2B",
        ];

        const RXVT_KEYS: &[&[u8]] = &[
            b"kf1=\x1b[11~",
            b"kf2=\x1b[12~",
            b"khome=\x1b[7~",
            b"kend=\x1b[8~",
            b"kcuu1=\x1b[A",
            b"kcud1=\x1b[B",
            b"kUP=\x1b[a",
            b"kDC=\x1b[3$",
            b"kcbt=\x1b[Z",
        ];

        /// Terminfo keys that collide with the built-in tables in every way the
        /// tree distinguishes.
        const COLLIDING_KEYS: &[&[u8]] = &[
            // ESC alone becomes a key that longer sequences continue from.
            b"kf1=\x1b",
            // An interior node of the xterm keys.
            b"kf2=\x1b[1;5",
            // Extends a stored leaf.
            b"kf3=\x1b[1;5AB",
            b"kf4=x",
            b"kf5=\xc3\xa9",
            // The same sequence as a built-in key, added later.
            b"kf6=\x1b[1;5A",
            b"kf7=\x1bOP",
        ];

        const USER_KEYS: [&str; 5] = [
            // An xterm key.
            "\x1b[1;5A",
            // Extends the terminfo leaf `kf1`.
            "\x1bOPx",
            // An interior node.
            "\x1b[",
            "zz",
            // The same sequence again, at a later index.
            "\x1b[1;5A",
        ];

        const EXTRA_PROBES: &[&[u8]] = &[
            b"\x1b",
            b"\x1b\x1b",
            b"\x1b\x1bOA",
            b"\x1bO",
            b"\x1b[",
            b"\x1b[1;",
            b"\x1b[200~",
            b"\x1b[201~",
            b"\xc3\xa9",
            b"\xc3",
            b"\xe2\x82",
            b"\xff",
            b"a",
            b"\x7f",
            b"\x00",
        ];

        fn escaped(bytes: &[u8]) -> String {
            bytes
                .iter()
                .flat_map(|byte| std::ascii::escape_default(*byte))
                .map(char::from)
                .collect()
        }

        struct Terminal {
            tty: Box<Tty>,
        }

        impl Terminal {
            /// A client terminal with the description `name` has, and its keys built.
            fn open(fixture: &TtyFixture, name: &str, keys: &[&[u8]]) -> Self {
                let mut tty = Box::new(Tty::new());
                let capabilities: Vec<BString> = [b"clear=\x1b[H\x1b[2J".as_slice(), b"cup=\x1b[%i%p1%d;%p2%dH"]
                    .iter()
                    .chain(keys)
                    .map(|value| BString::from(*value))
                    .collect();
                fixture.identify(&mut tty);
                let term = fixture
                    .create_term(name.as_bytes(), &capabilities)
                    .expect("the corpus terminal supports clear and cup");
                tty.install_term(term);
                let globals = fixture
                    .mux()
                    .globals();
                let user_keys = globals
                    .global_options()
                    .borrow()
                    .array_items(b"user-keys");
                tty_keys_build(
                    fixture
                        .emulator()
                        .characters(),
                    user_keys,
                    &mut tty,
                );
                Self {
                    tty,
                }
            }

            fn tty(&mut self) -> &mut Tty {
                &mut self.tty
            }
        }

        impl Drop for Terminal {
            fn drop(&mut self) {
                drop(
                    self.tty
                        .take_term(),
                );
            }
        }

        /// Every sequence the table stores a key for, in byte order.
        fn stored_keys(terminal: &mut Tty) -> Vec<(Vec<u8>, Key)> {
            fn walk(nodes: &[KeyTrieNode], prefix: &mut Vec<u8>, out: &mut Vec<(Vec<u8>, Key)>) {
                for node in nodes {
                    prefix.push(node.byte);
                    if let Some(key) = node.key {
                        out.push((prefix.clone(), key));
                    }
                    walk(&node.children, prefix, out);
                    prefix.pop();
                }
            }
            let mut out = Vec::new();
            let (trie, _, _, _) = terminal.key_decoder_parts();
            walk(&trie.roots, &mut Vec::new(), &mut out);
            out.sort_by(|left, right| {
                left.0
                    .cmp(&right.0)
            });
            out
        }

        /// The table lookup `tty_keys_lookup` starts from: the bytes matched,
        /// whether longer sequences continue, and the keys its "keys in list"
        /// log line walks.
        fn describe_find(terminal: &mut Tty, bytes: &[u8]) -> String {
            let (trie, _, _, _) = terminal.key_decoder_parts();
            let Some((node, size)) = trie.find(bytes) else {
                return "none".into();
            };
            let chain: Vec<String> = std::iter::successors(Some(node), |link| {
                link.children
                    .first()
            })
            .map(|link| {
                format!(
                    "{:#x}",
                    u64::from(
                        link.key
                            .unwrap_or(Key::UNKNOWN)
                    )
                )
            })
            .collect();
            format!(
                "size={size} more={} chain=[{}]",
                !node
                    .children
                    .is_empty(),
                chain.join(",")
            )
        }

        /// One `tty_keys_lookup` call, starting with bracketed paste `pasting`.
        fn describe_next(
            tables: (&WidthTable, &LoggedCharacterTable),
            tty: &mut Tty,
            bytes: &[u8],
            expired: bool,
            pasting: bool,
        ) -> String {
            if pasting {
                tty.insert_flags(TtyFlags::BRACKET_PASTE);
            } else {
                tty.remove_flags(TtyFlags::BRACKET_PASTE);
            }
            let (trie, _, _, _) = tty.key_decoder_parts();
            let result = trie.tty_keys_lookup(tables, bytes, expired, b"keys");
            let pasting = tty
                .flags()
                .contains(TtyFlags::BRACKET_PASTE);
            // The transcript keeps C's result codes: 0, 1 and -1.
            match result {
                Ok(Parsed {
                    size,
                    value: key,
                }) => {
                    format!("key={:#x} size={size} paste={pasting}", u64::from(key))
                }
                Err(Unparsed::Partial) => format!("partial paste={pasting}"),
                Err(Unparsed::NoMatch) => format!("-1 paste={pasting}"),
            }
        }

        fn render(
            tables: (&WidthTable, &LoggedCharacterTable),
            out: &mut String,
            label: &str,
            terminal: &mut Terminal,
            extra: &[&[u8]],
        ) {
            let tty = terminal.tty();
            let stored = stored_keys(tty);
            let _ = writeln!(out, "== {label}: {} keys ==", stored.len());
            let mut probes = BTreeSet::new();
            for (sequence, key) in &stored {
                let _ = writeln!(out, "{} -> {:#x}", escaped(sequence), u64::from(*key));
                for end in 1..=sequence.len() {
                    probes.insert(sequence[..end].to_vec());
                }
                for suffix in [b"x".as_slice(), b"\x1b", b"A"] {
                    probes.insert([sequence.as_slice(), suffix].concat());
                }
                probes.insert([b"\x1b".as_slice(), sequence].concat());
            }
            probes.extend(
                EXTRA_PROBES
                    .iter()
                    .chain(extra)
                    .map(|probe| probe.to_vec()),
            );
            for probe in &probes {
                let _ = writeln!(
                    out,
                    "{}: find {} | live {} | expired {}",
                    escaped(probe),
                    describe_find(tty, probe),
                    describe_next(tables, tty, probe, false, false),
                    describe_next(tables, tty, probe, true, true),
                );
            }
        }

        fn fnv1a(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // FNV-1a mix is modular by definition.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
                })
        }

        /// A client of its own whose server holds the default `terminal-overrides` and `terminal-features`.
        /// Discovered features accumulate per client, so terminals sharing one would carry
        /// `rxvt*:ignorefkeys` into the next description and strip its function keys.
        fn client_with_default_terminal_options() -> TtyFixture {
            let fixture = TtyFixture::new();
            {
                let mux = fixture.mux();
                let globals = mux.globals();
                let mut global_options = globals
                    .global_options()
                    .borrow_mut();
                for name in ["terminal-overrides", "terminal-features"] {
                    let definition = OptionDef::find(name.as_bytes()).expect("terminal option is in the schema");
                    global_options.set_default(definition, None);
                }
            }
            fixture
        }

        #[test]
        fn lookup_transcript_matches_the_c_shaped_tree() {
            let mut transcript = String::new();

            let cases: [(&str, &[&[u8]]); 3] = [
                ("xterm-256color", XTERM_KEYS),
                ("rxvt-unicode-256color", RXVT_KEYS),
                ("snap-colliding", COLLIDING_KEYS),
            ];
            let mut clients = Vec::new();
            for (name, keys) in cases {
                let fixture = client_with_default_terminal_options();
                let mut terminal = Terminal::open(&fixture, name, keys);
                render(
                    (
                        fixture
                            .mux()
                            .widths(),
                        fixture
                            .emulator()
                            .characters(),
                    ),
                    &mut transcript,
                    name,
                    &mut terminal,
                    &[],
                );
                // The terminal goes before its client's stores, as it did before the root.
                clients.push((terminal, fixture));
            }

            // `user-keys` changes rebuild the table of an open terminal.
            {
                let (terminal, fixture) = &mut clients[0];
                let mux = fixture.mux();
                let emulator = fixture.emulator();
                let globals = mux.globals();
                {
                    let mut global_options = globals
                        .global_options()
                        .borrow_mut();
                    let definition = OptionDef::find(b"user-keys").expect("user-keys is in the schema");
                    let user_keys = global_options.set_default(definition, None);
                    for (index, value) in USER_KEYS
                        .iter()
                        .enumerate()
                    {
                        let index = index.to_string();
                        user_keys
                            .array_set(index.as_bytes(), value.as_bytes(), false)
                            .unwrap();
                    }
                }
                let user_probes: Vec<&[u8]> = USER_KEYS
                    .iter()
                    .map(|value| value.as_bytes())
                    .collect();
                let user_keys = globals
                    .global_options()
                    .borrow()
                    .array_items(b"user-keys");
                tty_keys_build(emulator.characters(), user_keys, &mut terminal.tty);
                render(
                    (mux.widths(), emulator.characters()),
                    &mut transcript,
                    "xterm-256color with user-keys",
                    terminal,
                    &user_probes,
                );
            }

            drop(clients);

            if let Some(path) = std::env::var_os(TRANSCRIPT_ENV) {
                std::fs::write(path, &transcript).expect("failed to write the transcript");
            }
            assert_eq!(
                fnv1a(transcript.as_bytes()),
                EXPECTED_TRANSCRIPT_HASH,
                "key lookup transcript changed; set {TRANSCRIPT_ENV} to inspect it",
            );
        }
    }
}
