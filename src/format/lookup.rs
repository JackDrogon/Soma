use super::callbacks::*;
use super::*;

fn format_find_option(options: crate::config::options::OptionView<'_>, key: &[u8]) -> Option<BString> {
    let utf8 = options
        .core()
        .utf8();
    options.find_text(key, false, |found| {
        let (option, array_key) = found?;
        let array_key = array_key
            .as_ref()
            .map(|key| key.as_ref());
        Some(option.to_bytes(utf8, array_key, true))
    })
}

// std::path normalizes separators; these byte slices preserve POSIX dirname's special double slash.
fn path_component(path: &[u8], basename: bool) -> &[u8] {
    let path = c_string_bytes(path);
    if path.is_empty() {
        return b".";
    }
    let Some(end) = path
        .iter()
        .rposition(|byte| *byte != b'/')
    else {
        return if !basename && path == b"//" { b"//" } else { b"/" };
    };
    let path = &path[..=end];
    let slash = path
        .iter()
        .rposition(|byte| *byte == b'/');
    if basename {
        return &path[slash.map_or(0, |index| index + 1)..];
    }
    let Some(slash) = slash else {
        return b".";
    };
    let parent = &path[..=slash];
    match parent
        .iter()
        .rposition(|byte| *byte != b'/')
    {
        Some(end) => &parent[..=end],
        None if parent == b"//" => b"//",
        None => b"/",
    }
}

/// Variable lookup and value modifiers over one borrowed tree.
pub(super) struct FormatLookup<'tree, 'core> {
    tree: &'tree mut FormatTree<'core>,
}

impl<'tree, 'core> FormatLookup<'tree, 'core> {
    /// Borrows a tree for lookups that may resolve lazy entries.
    pub(super) fn new(tree: &'tree mut FormatTree<'core>) -> Self {
        Self {
            tree,
        }
    }

    /// Searches the selected pane using the modifier's literal or regex flags.
    pub(super) fn search(&self, modifier: &FormatModifier, text: &[u8]) -> BString {
        let flags = modifier
            .arguments()
            .first()
            .map_or(b"".as_slice(), |flags| flags.as_slice());
        let found = self
            .tree
            .with_pane(|pane| pane.search_visible_line(text, flags.contains(&b'r'), flags.contains(&b'i')))
            .unwrap_or(0);
        composed_value(|message| write!(message, "{found}"))
    }

    pub(super) fn find(
        &mut self,
        key: &[u8],
        modifiers: ModifierFlags,
        time_format: Option<&[u8]>,
    ) -> Option<BString> {
        let tree = &mut *self.tree;
        let key = c_string_bytes(key);
        let core = tree.core();
        let mut option_value = format_find_option(core.options(OptionOwner::Global), key);
        if option_value.is_none()
            && let Some(owner) = tree.with_pane(|pane| OptionOwner::Pane(pane.model_key()))
        {
            option_value = format_find_option(core.options(owner), key);
        }
        if option_value.is_none()
            && let Some(owner) = tree.with_window(Window::option_owner)
        {
            option_value = format_find_option(core.options(owner), key);
        }
        if option_value.is_none() {
            option_value = format_find_option(core.options(OptionOwner::GlobalWindow), key);
        }
        if option_value.is_none()
            && let Some(owner) = tree.with_session(Session::option_owner)
        {
            option_value = format_find_option(core.options(owner), key);
        }
        if option_value.is_none() {
            option_value = format_find_option(core.options(OptionOwner::GlobalSession), key);
        }

        let mut seconds = 0;
        let mut found = if let Some(value) = option_value {
            Some(value)
        } else if let Some(callback) = format_table_get(key).map(|entry| entry.callback) {
            match callback {
                BuiltinCallback::Time(callback) => {
                    seconds = callback(tree).unwrap_or_default();
                    None
                }
                BuiltinCallback::String(callback) => callback(tree),
            }
        } else if tree.has_entry(key) {
            tree.get(key)
        } else {
            let mut value = None;
            if !modifiers.contains(ModifierFlags::TIME_STRING) {
                value = tree
                    .with_session(|session| {
                        session
                            .environ()
                            .find(key)
                            .and_then(|entry| entry.value())
                    })
                    .flatten();
                // Preserve the existing value-missing fallback until its compatibility question is resolved.
                if value.is_none() {
                    value = tree
                        .core()
                        .global_environment()
                        .borrow()
                        .find(key)
                        .and_then(|entry| entry.value());
                }
            }
            Some(value?)
        };
        if modifiers.contains(ModifierFlags::TIME_STRING) {
            if seconds == 0
                && let Some(value) = found.take()
            {
                seconds = strtonum(&value, 0, i64::MAX).unwrap_or_default();
            }
            if seconds == 0 {
                return None;
            }
            let now = jiff::Timestamp::now().as_second();
            if modifiers.contains(ModifierFlags::RELATIVE) {
                return relative_time(seconds, now);
            }
            if modifiers.contains(ModifierFlags::DIFFERENCE) {
                return Some(time_difference(seconds, now));
            }
            if modifiers.contains(ModifierFlags::PRETTY) {
                return Some(
                    PrettyTime::new(seconds, false).format(
                        tree.core()
                            .time_locale(),
                    ),
                );
            }
            if let Some(format) = time_format {
                let format = build_c_string(|message| message.bytes(format));
                let mut buffer = [0u8; 512];
                LocalTime::new(
                    seconds,
                    tree.core()
                        .time_locale(),
                )
                .write(&mut buffer, &format);
                return Some(BString::from(c_string_bytes(&buffer)));
            }
            return Some(clock_string(seconds));
        }
        let mut value = if seconds != 0 { seconds_value(seconds) } else { found? };
        for (flag, is_basename) in [(ModifierFlags::BASENAME, true), (ModifierFlags::DIRNAME, false)] {
            if modifiers.contains(flag) {
                value = BString::from(path_component(&value, is_basename));
            }
        }
        if modifiers.contains(ModifierFlags::QUOTE_SHELL) {
            value = quote_shell(&value);
        }
        if modifiers.contains(ModifierFlags::QUOTE_SHELL_SINGLE) {
            value = quote_shell_single(&value);
        }
        if modifiers.contains(ModifierFlags::QUOTE_STYLE) {
            value = quote_style(&value);
        }
        if modifiers.contains(ModifierFlags::QUOTE_ARGUMENTS) {
            value = args_escape(core.utf8(), &value).into();
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use crate::format::test_support::tree;

    mod pane_search {
        use super::*;
        use crate::terminal::input::test_support::PaneFixture;

        /// Given a pane with multiple lines, when C modifiers search, then the first matching line is one-based.
        #[test]
        fn glob_and_regex_search_preserve_line_numbers_and_case_flags() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            fixture.parse(b"First\r\nAlpha\r\nabc   ");
            let core = fixture.core();
            let mut tree = tree(core);
            core.with_registry(|registry| tree.set_pane(registry.pane(fixture.pane())));
            for (format, expected) in [
                (b"#{C:Alpha}".as_slice(), b"2".as_slice()),
                (b"#{C:alpha}", b"0"),
                (b"#{C/i:alpha}", b"2"),
                (b"#{C/r:^Alpha$}", b"2"),
                (b"#{C/r:^alpha$}", b"0"),
                (b"#{C/ri:^alpha$}", b"2"),
                (b"#{C/r:^abc$}", b"3"),
                (b"#{C/r:x*}", b"1"),
                (b"#{C/r:[}", b"0"),
                (b"#{C:missing}", b"0"),
            ] {
                // When
                let expanded = tree.expand(format);
                // Then
                assert_eq!(expanded.as_slice(), expected, "format {format:?}");
            }
        }
    }

    mod path_bytes {
        use super::*;

        /// Given POSIX paths, when basename and dirname modifiers run, then slash and raw-byte rules survive.
        #[test]
        fn path_components_preserve_posix_slashes_and_non_utf8() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for (path, basename, dirname) in [
                (b"".as_slice(), b".".as_slice(), b".".as_slice()),
                (b"a", b"a", b"."),
                (b"/", b"/", b"/"),
                (b"//", b"/", b"//"),
                (b"///", b"/", b"/"),
                (b"//a", b"a", b"//"),
                (b"a/b///", b"b", b"a"),
                (b"/a//b", b"b", b"/a"),
                (b"a/\xff", b"\xff", b"a"),
                (b"a/b\0ignored", b"b", b"a"),
            ] {
                tree.add(b"path", |message| message.bytes(path));
                // When / Then
                assert_eq!(
                    tree.expand(b"#{b:path}")
                        .as_slice(),
                    basename,
                    "path {path:?}"
                );
                assert_eq!(
                    tree.expand(b"#{d:path}")
                        .as_slice(),
                    dirname,
                    "path {path:?}"
                );
            }
        }
    }

    mod timestamp_values {
        use super::*;

        /// Given timestamp bytes, when a local date modifier runs, then invalid and zero values stay absent.
        #[test]
        fn calendar_lookup_preserves_custom_format_and_missing_time() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for (timestamp, expected) in [(b"86400".as_slice(), b"1970".as_slice()), (b"0", b""), (b"bad", b"")]
            {
                tree.add(b"stamp", |message| message.bytes(timestamp));
                // When / Then
                assert_eq!(
                    tree.expand(b"#{t/f/%Y:stamp}")
                        .as_slice(),
                    expected,
                    "timestamp {timestamp:?}"
                );
            }
        }
    }
}
