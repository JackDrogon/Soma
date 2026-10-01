use super::*;

#[derive(Clone, Copy)]
pub(super) struct FormatExpandState {
    depth: u32,
    pub(super) start_time: u64,
    pub(super) flags: i32,
    time: i64,
    calendar: Option<LocalTime>,
}

/// Borrows one format tree for recursive byte expansion.
pub(crate) struct Expander<'tree, 'core> {
    tree: &'tree mut FormatTree<'core>,
    state: FormatExpandState,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server::tests::message::global_options_guard;
    use crate::format::test_support::tree;

    mod single_expansion {
        use super::*;

        /// Given a targetless root, when single expansion reads its environment, then raw bytes and NUL limits survive.
        #[test]
        fn targetless_single_expansion_keeps_root_bytes_and_missing_targets() {
            // Given
            let core = crate::app::core::test_core();
            core.global_environment()
                .borrow_mut()
                .set(b"RAW", b"value-\xff", false);

            // When
            let expanded = FormatTree::expand_single(
                &core,
                None,
                b"#{RAW}:#{pane_id}:tail\0ignored",
                None,
                None,
                None,
                None,
            );

            // Then
            assert_eq!(expanded, b"value-\xff::tail", "single expansion must preserve byte boundaries");
        }
    }

    mod calendar_expansion {
        use super::*;

        /// Given escaped percent and raw variable bytes, when time-expanded, then strftime precedes variables.
        #[test]
        fn calendar_expansion_preserves_raw_bytes_and_the_buffer_limit() {
            // Given
            let core = crate::app::core::test_core();
            let mut tree = tree(&core);
            tree.add(b"raw", |message| message.bytes(b"\xfe"));
            // When / Then
            assert_eq!(tree.expand_time(b"%%-\xff-#{raw}"), b"%-\xff-\xfe");
            let mut too_long = vec![b'x'; 8192];
            too_long.extend_from_slice(b"%%");
            assert!(
                tree.expand_time(&too_long)
                    .is_empty(),
                "strftime must retain its fixed output bound"
            );
        }
    }

    #[test]
    fn expansion_methods_keep_raw_bytes_and_c_string_boundaries() {
        let core = crate::app::core::test_core();
        let _guard = global_options_guard();
        let mut format_tree = tree(&core);
        format_tree.add(b"raw", |message| message.bytes(b"caf\xe9 \xff"));
        assert_eq!(
            format_tree
                .expand(b"")
                .as_slice(),
            b""
        );
        assert_eq!(
            format_tree
                .expand(b"#{raw}")
                .as_slice(),
            b"caf\xe9 \xff"
        );
        assert_eq!(
            format_tree
                .expand(b"#{q:raw}")
                .as_slice(),
            b"caf\xe9\\ \xff"
        );
        assert_eq!(
            format_tree
                .expand(b"#{?raw,yes,no}")
                .as_slice(),
            b"yes"
        );
        assert_eq!(
            format_tree
                .expand(b"head\0#{raw}tail")
                .as_slice(),
            b"head"
        );
        assert_eq!(
            format_tree
                .expand(b"#{missing}")
                .as_slice(),
            b""
        );
        // A key named like a modifier that takes arguments ends the text right after it.
        format_tree.add(b"V", |message| message.bytes(b"#0"));
        assert_eq!(
            format_tree
                .expand(b"#{V} #{w:V}")
                .as_slice(),
            b"#0 2"
        );
        assert_eq!(
            format_tree
                .expand_time(b"")
                .as_slice(),
            b""
        );
        assert_eq!(
            format_tree
                .expand_time(b"\xff")
                .as_slice(),
            b"\xff"
        );
        assert_eq!(
            format_tree
                .expand_time(b"head\0tail")
                .as_slice(),
            b"head"
        );
        assert_eq!(
            format_tree
                .expand_time(b"#{missing}")
                .as_slice(),
            b""
        );
    }

    #[test]
    fn borrowed_expander_keeps_limits_partial_output_and_short_circuiting() {
        let core = crate::app::core::test_core();
        let _guard = global_options_guard();
        let mut tree = tree(&core);
        tree.add(b"nested", |message| message.bytes(b"#{E:nested}"));
        assert_eq!(tree.expand(b"prefix#{E:nested}suffix"), b"prefixsuffix");
        assert_eq!(tree.expand(b"prefix#{W:missing}suffix"), b"prefix");
        assert_eq!(tree.expand(b"prefix#{unfinished"), b"prefix");
        assert_eq!(tree.expand(b"#{&&:0,#(printf should-not-run)}"), b"0");
        assert_eq!(tree.expand(b"#{||:1,#(printf should-not-run)}"), b"1");
        assert_eq!(
            tree.core()
                .with_registry(|registry| registry
                    .format_job_keys_all()
                    .count()),
            0
        );
        let mut expander = Expander::new(&mut tree, 0);
        expander
            .state
            .depth = FORMAT_LOOP_LIMIT as u32;
        assert!(
            expander
                .expand_bytes(b"nonempty")
                .is_empty()
        );
        expander
            .state
            .depth = 0;
        expander
            .state
            .start_time -= FORMAT_TIME_LIMIT as u64;
        assert!(
            expander
                .expand_bytes(b"nonempty")
                .is_empty()
        );
        assert_eq!(
            expander
                .state
                .depth,
            0
        );
    }
}

fn format_alias(byte: u8) -> Option<&'static [u8]> {
    match byte {
        b'D' => Some(b"pane_id"),
        b'F' => Some(b"window_flags"),
        b'H' => Some(b"host"),
        b'I' => Some(b"window_index"),
        b'P' => Some(b"pane_index"),
        b'S' => Some(b"session_name"),
        b'T' => Some(b"pane_title"),
        b'W' => Some(b"window_name"),
        b'h' => Some(b"host_short"),
        _ => None,
    }
}

impl<'tree, 'core> Expander<'tree, 'core> {
    /// Reuses the parent expansion's limits and flags for a child operation.
    pub(super) fn with_state(tree: &'tree mut FormatTree<'core>, state: FormatExpandState) -> Self {
        Self {
            tree,
            state,
        }
    }

    pub(super) fn tree(&self) -> &FormatTree<'core> {
        self.tree
    }

    pub(super) fn tree_mut(&mut self) -> &mut FormatTree<'core> {
        self.tree
    }

    pub(super) fn state(&self) -> FormatExpandState {
        self.state
    }

    pub(super) fn log(&self, from: &[u8], build: impl FnOnce(&mut ByteWriter)) {
        let tree = &self.tree;
        const SPACES: &[u8; 10] = b"          ";
        if !tree.is_logging() {
            return;
        }
        let message_bytes = build_c_string_or_fatal(build);
        crate::log_debug!("{}: {}", LogBytes(from), LogBytes(message_bytes.as_bytes()));
        if matches!(tree.context(), FormatContext::Jobs)
            && let Some(item) = tree.queue_item()
            && tree.flags() & FORMAT_VERBOSE != 0
        {
            tree.core()
                .command_queues()
                .item(item)
                .print_fmt(|message| {
                    message.bytes(b"#");
                    // C reads the depth as signed precision and clamps the indentation to SPACES.
                    message.bytes_precision(
                        SPACES,
                        self.state
                            .depth as i32,
                    );
                    message.bytes(message_bytes.as_bytes());
                });
        }
    }

    pub(super) fn check_time(&mut self, check: Option<&mut u32>) -> bool {
        if let Some(check) = check {
            *check += 1;
            if *check % FORMAT_TIME_LOOP_CHECK as u32 != 0 {
                return true;
            }
        }
        let elapsed = get_timer()
            - self
                .state
                .start_time;
        if elapsed < FORMAT_TIME_LIMIT as u64 {
            return true;
        }
        self.log(b"format_check_time", |message| write!(message, "reached time limit ({elapsed})"));
        false
    }

    pub(super) fn unescape_bytes(&mut self, input: &[u8]) -> BString {
        let mut output = Vec::with_capacity(input.len());
        let mut brackets = 0;
        let mut offset = 0;
        let mut check = 0;
        while offset < input.len() {
            if !self.check_time(Some(&mut check)) {
                return BString::default();
            }
            if input[offset..].starts_with(b"#{") {
                brackets += 1;
            }
            if brackets == 0
                && input[offset] == b'#'
                && input
                    .get(offset + 1)
                    .is_some_and(|byte| b",#{}:".contains(byte))
            {
                offset += 1;
                output.push(input[offset]);
            } else {
                if input[offset] == b'}' {
                    brackets -= 1;
                }
                output.push(input[offset]);
            }
            offset += 1;
        }
        output.into()
    }

    pub(super) fn strip_bytes(&mut self, input: &[u8]) -> BString {
        let mut output = Vec::with_capacity(input.len());
        let mut brackets = 0;
        let mut offset = 0;
        let mut check = 0;
        while offset < input.len() {
            if !self.check_time(Some(&mut check)) {
                return BString::default();
            }
            if input[offset..].starts_with(b"#{") {
                brackets += 1;
            }
            if input[offset] == b'#'
                && input
                    .get(offset + 1)
                    .is_some_and(|byte| b",#{}:".contains(byte))
            {
                if brackets != 0 {
                    output.push(input[offset]);
                }
            } else {
                if input[offset] == b'}' {
                    brackets -= 1;
                }
                output.push(input[offset]);
            }
            offset += 1;
        }
        output.into()
    }

    pub(super) fn choose<'input>(&mut self, text: &'input [u8]) -> Option<(&'input [u8], &'input [u8])> {
        let separator = format_skip_bytes(Some(self), text, 0, b",")?;
        Some((&text[..separator], &text[separator + 1..]))
    }

    pub(super) fn expand_choice(&mut self, text: &[u8]) -> Option<(BString, BString)> {
        let (left, right) = self.choose(text)?;
        Some((self.expand_bytes(left), self.expand_bytes(right)))
    }

    pub(super) fn boolean(&mut self, input: &[u8], and: bool) -> BString {
        let mut result = and;
        let mut remaining = input;
        while result == and {
            let choices = self.choose(remaining);
            let operand = choices.map_or(remaining, |(operand, _)| operand);
            let expanded = self.expand_bytes(operand);
            self.log(b"format_bool_op_n", |message| {
                message.bytes(b"operator ");
                message.bytes(if and { b"&&" } else { b"||" });
                message.bytes(b" has operand: ");
                message.bytes(&expanded);
            });
            result = format_true(&expanded);
            let Some((_, next)) = choices else {
                break;
            };
            remaining = next;
        }
        bool_value(result)
    }

    pub(super) fn new(tree: &'tree mut FormatTree<'core>, flags: i32) -> Self {
        Self {
            tree,
            state: FormatExpandState {
                depth: 0,
                start_time: get_timer(),
                flags,
                time: 0,
                calendar: None,
            },
        }
    }

    pub(super) fn expand_bytes(&mut self, input: &[u8]) -> BString {
        let input = c_string_bytes(input);
        if input.is_empty() || !self.check_time(None) {
            return BString::default();
        }
        if self
            .state
            .depth
            == FORMAT_LOOP_LIMIT as u32
        {
            self.log(b"format_expand1", |message| {
                write!(message, "reached loop limit ({})", FORMAT_LOOP_LIMIT as u32);
            });
            return BString::default();
        }

        self.state
            .depth += 1;
        self.log(b"format_expand1", |message| {
            message.bytes(b"expanding format: ");
            message.bytes(input);
        });

        let mut time_expanded = [0u8; 8192];
        let input = if self
            .state
            .flags
            & FORMAT_EXPAND_TIME
            != 0
            && input.contains(&b'%')
        {
            let format = build_c_string_or_fatal(|message| message.bytes(input));
            if self
                .state
                .time
                == 0
            {
                self.state
                    .time = rustix::time::clock_gettime(rustix::time::ClockId::Realtime).tv_sec;
                self.state
                    .calendar = Some(LocalTime::new(
                    self.state
                        .time,
                ));
            }
            let written = self
                .state
                .calendar
                .as_ref()
                .expect("expansion initialized its calendar")
                .write(&mut time_expanded, &format);
            if written == 0 {
                self.log(b"format_expand1", |message| message.bytes(b"format is too long"));
                self.state
                    .depth -= 1;
                return BString::default();
            }
            let expanded = c_string_bytes(&time_expanded);
            if self
                .tree
                .is_logging()
                && expanded != input
            {
                self.log(b"format_expand1", |message| {
                    message.bytes(b"after time expanded: ");
                    message.bytes(expanded);
                });
            }
            expanded
        } else {
            input
        };

        let mut buffer = Vec::with_capacity(input.len());
        let mut offset = 0;
        let mut style_end = None;
        while offset < input.len() {
            if input[offset] != b'#' {
                buffer.push(input[offset]);
                offset += 1;
                continue;
            }
            offset += 1;
            if offset == input.len() {
                break;
            }

            let byte = input[offset];
            offset += 1;
            match byte {
                b'(' => {
                    let command_start = offset;
                    let mut brackets = 1;
                    while offset < input.len() && brackets != 0 {
                        match input[offset] {
                            b'(' => brackets += 1,
                            b')' => brackets -= 1,
                            _ => {}
                        }
                        offset += 1;
                    }
                    if brackets != 0 {
                        break;
                    }
                    let command = &input[command_start..offset - 1];
                    self.log(b"format_expand1", |message| {
                        message.bytes(b"found #(): ");
                        message.bytes(command);
                    });
                    if self
                        .tree
                        .flags()
                        & FORMAT_NOJOBS
                        == 0
                        && self
                            .state
                            .flags
                            & FORMAT_EXPAND_NOJOBS
                            == 0
                    {
                        let output = jobs::JobExpander::new(self).output(command);
                        buffer.extend_from_slice(&output);
                    } else {
                        self.log(b"format_expand1", |message| message.bytes(b"#() is disabled"));
                    }
                    continue;
                }
                b'{' => {
                    let Some(end) = format_skip_bytes(Some(self), input, offset - 2, b"}") else {
                        break;
                    };
                    let key = &input[offset..end];
                    self.log(b"format_expand1", |message| {
                        message.bytes(b"found #{}: ");
                        message.bytes(key);
                    });
                    if replace::ReplacementExpander::new(self)
                        .replace(key, &mut buffer)
                        .is_err()
                    {
                        break;
                    }
                    offset = end + 1;
                    continue;
                }
                b'[' | b'#' => {
                    let mut marker = offset - usize::from(byte == b'[');
                    let mut marker_len = 2 - usize::from(byte == b'[');
                    while input.get(marker) == Some(&b'#') {
                        marker += 1;
                        marker_len += 1;
                    }
                    if input.get(marker) == Some(&b'[') {
                        style_end = format_skip_bytes(Some(self), input, offset - 2, b"]");
                        self.log(b"format_expand1", |message| write!(message, "found #*{marker_len}["));
                        buffer.extend_from_slice(&input[offset - 2..offset - 2 + marker_len + 1]);
                        offset = marker + 1;
                        continue;
                    }
                }
                b'}' | b',' => {}
                _ => {
                    let alias = style_end
                        .is_none_or(|end| offset > end)
                        .then(|| format_alias(byte))
                        .flatten();
                    if let Some(alias) = alias {
                        self.log(b"format_expand1", |message| {
                            message.bytes(b"found #");
                            message.bytes(&[byte]);
                            message.bytes(b": ");
                            message.bytes(alias);
                        });
                        if replace::ReplacementExpander::new(self)
                            .replace(alias, &mut buffer)
                            .is_err()
                        {
                            break;
                        }
                        continue;
                    }
                    buffer.extend_from_slice(&[b'#', byte]);
                    continue;
                }
            }
            self.log(b"format_expand1", |message| {
                message.bytes(b"found #");
                message.bytes(&[byte]);
            });
            buffer.push(byte);
        }

        self.log(b"format_expand1", |message| {
            message.bytes(b"result is: ");
            message.bytes(&buffer);
        });
        self.state
            .depth -= 1;
        buffer.into()
    }
}

/// Expands one format using the queue target and owns the result.
pub(crate) fn format_single_from_target(
    core: &CoreState,
    item: impl Into<FormatQueueItem>,
    format: &[u8],
) -> BString {
    FormatTree::from_target(core, item).expand(format)
}
