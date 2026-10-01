use super::*;

#[cfg(test)]
mod tests {
    use crate::format::test_support::tree;

    mod substitution {
        use super::*;

        /// Given non-UTF-8 input and replacement bytes, when substituting, then every unmatched byte survives.
        #[test]
        fn substitution_preserves_non_utf8_bytes() {
            // Given
            let core = crate::app::core::test_core();
            let mut tree = tree(&core);
            tree.add(b"raw", |message| message.bytes(b"a\xfea"));
            // When
            let result = tree.expand(b"#{s/a/\xff/:raw}");
            // Then
            assert_eq!(result, b"\xff\xfe\xff", "{result:?}");
        }

        /// Given two substitutions, when applied, then the second sees the first one's raw byte result.
        #[test]
        fn substitutions_run_in_modifier_order() {
            // Given
            let core = crate::app::core::test_core();
            let mut tree = tree(&core);
            tree.add(b"raw", |message| message.bytes(b"a\xff"));
            // When
            let result = tree.expand(b"#{s/a/b/;s/b/c/:raw}");
            // Then
            assert_eq!(result, b"c\xff", "{result:?}");
        }

        /// Given a malformed replacement and an existing prefix, when expanded, then the prefix is retained.
        #[test]
        fn missing_loop_target_retains_only_the_prefix() {
            // Given
            let core = crate::app::core::test_core();
            let mut tree = tree(&core);
            // When
            let result = tree.expand(b"\xff#{W:missing}tail");
            // Then
            assert_eq!(result, b"\xff", "{result:?}");
        }
    }
}

// Keep syntax errors distinct from valid empty expansions; callers retain their output prefix.

#[derive(Debug)]
pub(super) struct ExpandError;

impl std::fmt::Display for ExpandError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("invalid format expression")
    }
}

impl std::error::Error for ExpandError {}

struct Replacement<'modifiers> {
    flags: u64,
    criteria: SortCriteria,
    limit: i32,
    width: i32,
    marker: Option<&'modifiers [u8]>,
    time_format: Option<BString>,
    loop_flags: &'modifiers [u8],
    cycle_count: u32,
    compare: Option<&'modifiers FormatModifier>,
    search: Option<&'modifiers FormatModifier>,
    expression: Option<&'modifiers FormatModifier>,
    boolean: Option<&'modifiers FormatModifier>,
    substitutions: Vec<&'modifiers FormatModifier>,
}

impl<'modifiers> Replacement<'modifiers> {
    fn parse(expander: &mut Expander<'_, '_>, list: &'modifiers [FormatModifier]) -> Self {
        let mut replacement = Self {
            flags: 0,
            criteria: SortCriteria {
                order: SortOrder::SORT_ORDER,
                reversed: 0,
                order_seq: &[],
            },
            limit: 0,
            width: 0,
            marker: None,
            time_format: None,
            loop_flags: b"",
            cycle_count: 1,
            compare: None,
            search: None,
            expression: None,
            boolean: None,
            substitutions: Vec::with_capacity(list.len()),
        };
        for (index, modifier) in list
            .iter()
            .enumerate()
        {
            expander.log(b"format_replace", |message| {
                write!(message, "modifier {index} is ");
                message.bytes(modifier.name());
            });
            for (argument_index, argument) in modifier
                .arguments()
                .iter()
                .enumerate()
            {
                expander.log(b"format_replace", |message| {
                    write!(message, "modifier {index} argument {argument_index}: ");
                    message.bytes(argument);
                });
            }
            let flags = modifier
                .arguments()
                .first()
                .map_or(b"".as_slice(), |argument| argument.as_slice());
            let bit = match modifier.name() {
                b"m" | b"<" | b">" | b"==" | b"!=" | b">=" | b"<=" => {
                    replacement.compare = Some(modifier);
                    0
                }
                b"||" | b"&&" => {
                    replacement.boolean = Some(modifier);
                    0
                }
                b"C" => {
                    replacement.search = Some(modifier);
                    0
                }
                b"s" => {
                    if modifier
                        .arguments()
                        .len()
                        >= 2
                    {
                        replacement
                            .substitutions
                            .push(modifier);
                    }
                    0
                }
                b"e" => {
                    if (1..=3).contains(
                        &modifier
                            .arguments()
                            .len(),
                    ) {
                        replacement.expression = Some(modifier);
                    }
                    0
                }
                b"=" => {
                    if !modifier
                        .arguments()
                        .is_empty()
                    {
                        replacement.limit =
                            strtonum(flags, -i64::from(FORMAT_MAX_WIDTH), i64::from(FORMAT_MAX_WIDTH))
                                .unwrap_or_default() as i32;
                        replacement.marker = modifier
                            .arguments()
                            .get(1)
                            .map(|marker| marker.as_slice());
                    }
                    0
                }
                b"p" => {
                    if !modifier
                        .arguments()
                        .is_empty()
                    {
                        replacement.width =
                            strtonum(flags, -i64::from(FORMAT_MAX_WIDTH), i64::from(FORMAT_MAX_WIDTH))
                                .unwrap_or_default() as i32;
                    }
                    0
                }
                b"A" => {
                    if !modifier
                        .arguments()
                        .is_empty()
                    {
                        replacement.cycle_count = strtonum(flags, 1, 100).unwrap_or(1) as u32;
                    }
                    FORMAT_CYCLE
                }
                b"!" => FORMAT_NOT as u64,
                b"!!" => FORMAT_NOT_NOT as u64,
                b"w" => FORMAT_WIDTH as u64,
                b"l" => FORMAT_LITERAL as u64,
                b"a" => FORMAT_CHARACTER as u64,
                b"b" => FORMAT_BASENAME as u64,
                b"d" => FORMAT_DIRNAME as u64,
                b"n" => FORMAT_LENGTH as u64,
                b"c" => {
                    if flags.contains(&b'f') {
                        replacement.flags |= FORMAT_COLOUR_ESC_FG as u64;
                    }
                    if flags.contains(&b'b') {
                        replacement.flags |= FORMAT_COLOUR_ESC_BG as u64;
                    }
                    FORMAT_COLOUR as u64
                }
                b"I" => {
                    if flags.contains(&b'f') {
                        replacement.flags |= FORMAT_CLIENT_TERMFEAT as u64;
                    }
                    if flags.contains(&b'c') {
                        replacement.flags |= FORMAT_CLIENT_TERMCAP as u64;
                    }
                    if flags.contains(&b'e') {
                        replacement.flags |= FORMAT_CLIENT_ENVIRON as u64;
                    }
                    0
                }
                b"t" => {
                    if flags.contains(&b'p') {
                        replacement.flags |= FORMAT_PRETTY as u64;
                    } else if flags.contains(&b'r') {
                        replacement.flags |= FORMAT_RELATIVE as u64;
                    } else if flags.contains(&b'd') {
                        replacement.flags |= FORMAT_DIFFERENCE;
                    } else if flags.contains(&b'f')
                        && modifier
                            .arguments()
                            .len()
                            >= 2
                    {
                        replacement.time_format = Some(expander.strip_bytes(modifier.argument(1)));
                    }
                    FORMAT_TIMESTRING as u64
                }
                b"q" => {
                    if modifier
                        .arguments()
                        .is_empty()
                    {
                        FORMAT_QUOTE_SHELL as u64
                    } else if flags.contains(&b's') {
                        FORMAT_QUOTE_SHELL_SQ as u64
                    } else if flags.contains(&b'e') || flags.contains(&b'h') {
                        FORMAT_QUOTE_STYLE as u64
                    } else if flags.contains(&b'a') {
                        FORMAT_QUOTE_ARGUMENTS as u64
                    } else {
                        0
                    }
                }
                b"E" => FORMAT_EXPAND as u64,
                b"T" => FORMAT_EXPANDTIME as u64,
                b"N" => {
                    if modifier
                        .arguments()
                        .is_empty()
                        || flags.contains(&b'w')
                    {
                        FORMAT_WINDOW_NAME as u64
                    } else if flags.contains(&b's') {
                        FORMAT_SESSION_NAME as u64
                    } else {
                        0
                    }
                }
                b"S" | b"W" | b"P" | b"L" => {
                    replacement
                        .criteria
                        .order = match modifier.name() {
                        b"S" => {
                            if flags.contains(&b'n') && !flags.contains(&b'i') {
                                SortOrder::SORT_NAME
                            } else if flags.contains(&b't') && !flags.contains(&b'i') {
                                SortOrder::SORT_ACTIVITY
                            } else {
                                SortOrder::SORT_INDEX
                            }
                        }
                        b"P" => {
                            if flags.contains(&b'i') {
                                SortOrder::SORT_INDEX
                            } else if flags.contains(&b'z') {
                                SortOrder::SORT_Z
                            } else {
                                SortOrder::SORT_CREATION
                            }
                        }
                        _ => {
                            if flags.contains(&b'n') && !flags.contains(&b'i') {
                                SortOrder::SORT_NAME
                            } else if flags.contains(&b't') && !flags.contains(&b'i') {
                                SortOrder::SORT_ACTIVITY
                            } else {
                                SortOrder::SORT_ORDER
                            }
                        }
                    };
                    replacement
                        .criteria
                        .reversed = i32::from(flags.contains(&b'r'));
                    match modifier.name() {
                        b"S" => FORMAT_SESSIONS as u64,
                        b"W" => FORMAT_WINDOWS as u64,
                        b"P" => FORMAT_PANES as u64,
                        _ => FORMAT_CLIENTS as u64,
                    }
                }
                b"O" | b"V" => {
                    if modifier
                        .arguments()
                        .len()
                        == 1
                    {
                        replacement.loop_flags = flags;
                    }
                    if modifier.name() == b"O" {
                        FORMAT_OPTIONS as u64
                    } else {
                        FORMAT_ENVIRON
                    }
                }
                b"R" => FORMAT_REPEAT as u64,
                _ => 0,
            };
            replacement.flags |= bit;
        }
        replacement
    }
}

/// Applies one replacement's modifiers using the caller's recursive engine.
pub(super) struct ReplacementExpander<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

impl<'e, 'tree, 'core> ReplacementExpander<'e, 'tree, 'core> {
    /// Borrows the engine for one expression's ordered modifier execution.
    pub(super) fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    fn condition(&mut self, expression: &[u8], modifiers: u64, time_format: Option<&[u8]>) -> BString {
        let mut remaining = &expression[1..];
        loop {
            let Some((condition, rest)) = self
                .expander
                .choose(remaining)
            else {
                self.expander
                    .log(b"format_replace", |message| {
                        message.bytes(b"no condition matched in '");
                        message.bytes(&expression[1..]);
                        message.bytes(b"'; using last arg");
                    });
                return self
                    .expander
                    .expand_bytes(remaining);
            };
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"condition is: ");
                    message.bytes(condition);
                });
            let found = match lookup::FormatLookup::new(
                self.expander
                    .tree_mut(),
            )
            .find(condition, modifiers, time_format)
            {
                Some(found) => {
                    self.expander
                        .log(b"format_replace", |message| {
                            message.bytes(b"condition '");
                            message.bytes(condition);
                            message.bytes(b"' found: ");
                            message.bytes(&found);
                        });
                    found
                }
                None => {
                    let expanded = self
                        .expander
                        .expand_bytes(condition);
                    if expanded.as_slice() == condition {
                        self.expander
                            .log(b"format_replace", |message| {
                                message.bytes(b"condition '");
                                message.bytes(condition);
                                message.bytes(b"' not found; assuming false");
                            });
                        BString::default()
                    } else {
                        expanded
                    }
                }
            };
            let choices = self
                .expander
                .choose(rest);
            let is_true = format_true(&found);
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"condition '");
                    message.bytes(condition);
                    message.bytes(if is_true { b"' is true" } else { b"' is false" });
                });
            if is_true {
                return self
                    .expander
                    .expand_bytes(choices.map_or(rest, |(selected, _)| selected));
            }
            let Some((_, next)) = choices else {
                self.expander
                    .log(b"format_replace", |message| {
                        message.bytes(b"no condition matched in '");
                        message.bytes(&expression[1..]);
                        message.bytes(b"'; using empty string");
                    });
                return BString::default();
            };
            remaining = next;
        }
    }

    pub(super) fn replace(&mut self, key: &[u8], buffer: &mut Vec<u8>) -> Result<(), ExpandError> {
        let (list, offset) = modifiers::ModifierParser::new(self.expander).parse(key);
        let replacement = Replacement::parse(self.expander, &list);
        let input = &key[offset..];
        let mut value = match self.replacement_value(input, &replacement) {
            Ok(value) => value,
            Err(error) => {
                self.expander
                    .log(b"format_replace", |message| {
                        message.bytes(b"failed ");
                        message.bytes(key);
                    });
                return Err(error);
            }
        };
        if replacement.flags & FORMAT_EXPAND as u64 != 0 {
            value = self
                .expander
                .expand_bytes(&value);
        } else if replacement.flags & FORMAT_EXPANDTIME as u64 != 0 {
            let mut state = self
                .expander
                .state();
            state.flags |= FORMAT_EXPAND_TIME;
            value = Expander::with_state(
                self.expander
                    .tree_mut(),
                state,
            )
            .expand_bytes(&value);
        }
        for substitution in &replacement.substitutions {
            let pattern = self
                .expander
                .expand_bytes(substitution.argument(0));
            let replacement = self
                .expander
                .expand_bytes(substitution.argument(1));
            value = format_sub(substitution, &value, &pattern, &replacement);
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"substitute '");
                    message.bytes(&pattern);
                    message.bytes(b"' to '");
                    message.bytes(&replacement);
                    message.bytes(b"': ");
                    message.bytes(&value);
                });
        }
        let core = self
            .expander
            .tree()
            .core();
        if replacement.limit != 0 {
            let trimmed = if replacement.limit > 0 {
                format_trim_left(core.utf8(), &value, replacement.limit as u32)
            } else {
                format_trim_right(
                    core.utf8(),
                    &value,
                    replacement
                        .limit
                        .unsigned_abs(),
                )
            };
            let changed = trimmed != value;
            value = trimmed;
            if let Some(marker) = replacement
                .marker
                .filter(|_| changed)
            {
                let mut marked = Vec::with_capacity(value.len() + marker.len());
                if replacement.limit < 0 {
                    marked.extend_from_slice(marker);
                }
                marked.extend_from_slice(&value);
                if replacement.limit > 0 {
                    marked.extend_from_slice(marker);
                }
                value = marked.into();
            }
            self.expander
                .log(b"format_replace", |message| {
                    write!(message, "applied length limit {}: ", replacement.limit);
                    message.bytes(&value);
                });
        }
        if replacement.width != 0 {
            let utf8 = core.utf8();
            let width = replacement
                .width
                .unsigned_abs();
            let padded = if replacement.width > 0 {
                utf8.pad(&value, width)
            } else {
                utf8.rpad(&value, width)
            };
            value = padded.into();
            self.expander
                .log(b"format_replace", |message| {
                    write!(message, "applied padding width {}: ", replacement.width);
                    message.bytes(&value);
                });
        }
        if replacement.flags & FORMAT_LENGTH as u64 != 0 {
            value = composed_value(|message| write!(message, "{}", value.len()));
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"replacing with length: ");
                    message.bytes(&value);
                });
        }
        if replacement.flags & FORMAT_WIDTH as u64 != 0 {
            let width = format_width(core.utf8(), &value);
            value = composed_value(|message| write!(message, "{width}"));
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"replacing with width: ");
                    message.bytes(&value);
                });
        }
        buffer.extend_from_slice(c_string_bytes(&value));
        self.expander
            .log(b"format_replace", |message| {
                message.bytes(b"replaced '");
                message.bytes(key);
                message.bytes(b"' with '");
                message.bytes(&value);
                message.bytes(b"'");
            });
        Ok(())
    }

    fn replacement_value(
        &mut self,
        input: &[u8],
        replacement: &Replacement<'_>,
    ) -> Result<BString, ExpandError> {
        let flags = replacement.flags;
        if flags & (FORMAT_CLIENT_TERMCAP | FORMAT_CLIENT_TERMFEAT | FORMAT_CLIENT_ENVIRON) as u64 != 0 {
            return Ok(self
                .expander
                .tree()
                .with_target_client(|client| {
                    if client
                        .tty
                        .term
                        .is_none()
                        || client
                            .flags
                            .intersects(crate::app::server_client::ClientFlags::UNATTACHED)
                    {
                        return BString::default();
                    }
                    let mut value = BString::default();
                    if flags & FORMAT_CLIENT_TERMCAP as u64 != 0 {
                        value = bool_value(tty_term_has_name(
                            client
                                .tty
                                .term(),
                            input,
                        ));
                    }
                    if flags & FORMAT_CLIENT_TERMFEAT as u64 != 0 {
                        value = bool_value(tty_feature_present(
                            client
                                .tty
                                .term(),
                            client.flags,
                            input,
                        ));
                    }
                    if flags & FORMAT_CLIENT_ENVIRON as u64 != 0 {
                        value = client
                            .environ
                            .find(input)
                            .and_then(|entry| entry.value())
                            .unwrap_or_default();
                    }
                    value
                })
                .unwrap_or_default());
        }
        if flags & FORMAT_CYCLE != 0 {
            return Ok(loops::LoopExpander::new(self.expander).cycle(input, replacement.cycle_count));
        }
        if flags & FORMAT_LITERAL as u64 != 0 {
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"literal string is '");
                    message.bytes(input);
                    message.bytes(b"'");
                });
            return Ok(self
                .expander
                .unescape_bytes(input));
        }
        if flags & FORMAT_CHARACTER as u64 != 0 {
            let expanded = self
                .expander
                .expand_bytes(input);
            return Ok(match strtonum(&expanded, 32, 126) {
                Ok(character) => BString::from(vec![character as u8]),
                Err(_) => BString::default(),
            });
        }
        if flags & FORMAT_COLOUR as u64 != 0 {
            let expanded = self
                .expander
                .expand_bytes(input);
            if flags & (FORMAT_COLOUR_ESC_FG | FORMAT_COLOUR_ESC_BG) as u64 != 0 {
                if expanded.eq_ignore_ascii_case(b"none") {
                    return Ok(BString::from(b"\x1b[0m"));
                }
                let Ok(colour) = Colour::try_from(expanded.as_slice()) else {
                    return Ok(BString::default());
                };
                let background = flags & FORMAT_COLOUR_ESC_BG as u64 != 0;
                let tree = self
                    .expander
                    .tree();
                let client = tree.target_client_key();
                let escape = tree
                    .core()
                    .with_registry(|registry| {
                        colour.to_escape(client.and_then(|key| registry.client(key)), background)
                    });
                return Ok(BString::from(escape.unwrap_or_default()));
            }
            let rgb = match Colour::try_from(expanded.as_slice()) {
                Ok(colour) => colour.to_rgb(),
                Err(_) => None,
            };
            return Ok(match rgb {
                Some((red, green, blue)) => {
                    composed_value(|message| write!(message, "{red:02x}{green:02x}{blue:02x}"))
                }
                None => BString::default(),
            });
        }
        if flags & FORMAT_SESSIONS as u64 != 0 {
            return loops::LoopExpander::new(self.expander)
                .loop_sessions(input, &replacement.criteria)
                .ok_or(ExpandError);
        }
        if flags & FORMAT_WINDOWS as u64 != 0 {
            return loops::LoopExpander::new(self.expander)
                .loop_windows(input, &replacement.criteria)
                .ok_or(ExpandError);
        }
        if flags & FORMAT_PANES as u64 != 0 {
            return loops::LoopExpander::new(self.expander)
                .loop_panes(input, &replacement.criteria)
                .ok_or(ExpandError);
        }
        if flags & FORMAT_CLIENTS as u64 != 0 {
            return loops::LoopExpander::new(self.expander)
                .loop_clients(input, &replacement.criteria)
                .ok_or(ExpandError);
        }
        if flags & FORMAT_OPTIONS as u64 != 0 {
            return loops::LoopExpander::new(self.expander)
                .loop_options(input, replacement.loop_flags)
                .ok_or(ExpandError);
        }
        if flags & FORMAT_ENVIRON != 0 {
            return loops::LoopExpander::new(self.expander)
                .loop_environ(input, replacement.loop_flags)
                .ok_or(ExpandError);
        }
        if flags & FORMAT_WINDOW_NAME as u64 != 0 {
            return loops::LoopExpander::new(self.expander)
                .window_name(input)
                .ok_or(ExpandError);
        }
        if flags & FORMAT_SESSION_NAME as u64 != 0 {
            return Ok(loops::LoopExpander::new(self.expander).session_name(input));
        }
        if let Some(search) = replacement.search {
            let expanded = self
                .expander
                .expand_bytes(input);
            return Ok(lookup::FormatLookup::new(
                self.expander
                    .tree_mut(),
            )
            .search(search, &expanded));
        }
        if flags & FORMAT_REPEAT as u64 != 0 {
            let (value, count) = self
                .expander
                .expand_choice(input)
                .ok_or(ExpandError)?;
            let Ok(count) = strtonum(&count, 1, i64::from(FORMAT_MAX_REPEAT)) else {
                return Ok(BString::default());
            };
            let mut repeated = Vec::with_capacity(value.len() * count as usize);
            let mut check = 0;
            for _ in 0..count {
                if !self
                    .expander
                    .check_time(Some(&mut check))
                {
                    return Err(ExpandError);
                }
                repeated.extend_from_slice(&value);
            }
            return Ok(repeated.into());
        }
        if flags & FORMAT_NOT as u64 != 0 {
            return Ok(bool_value(!format_true(
                &self
                    .expander
                    .expand_bytes(input),
            )));
        }
        if flags & FORMAT_NOT_NOT as u64 != 0 {
            return Ok(bool_value(format_true(
                &self
                    .expander
                    .expand_bytes(input),
            )));
        }
        if let Some(boolean) = replacement.boolean {
            return Ok(self
                .expander
                .boolean(input, boolean.name() == b"&&"));
        }
        if let Some(compare) = replacement.compare {
            let (left, right) = self
                .expander
                .expand_choice(input)
                .ok_or(ExpandError)?;
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"compare ");
                    message.bytes(compare.name());
                    message.bytes(b" left is: ");
                    message.bytes(&left);
                });
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"compare ");
                    message.bytes(compare.name());
                    message.bytes(b" right is: ");
                    message.bytes(&right);
                });
            if compare.name() == b"m" {
                return Ok(format_match(
                    self.expander
                        .tree()
                        .core(),
                    compare,
                    &left,
                    &right,
                ));
            }
            let order = left.cmp(&right);
            return Ok(bool_value(match compare.name() {
                b"==" => order.is_eq(),
                b"!=" => order.is_ne(),
                b"<" => order.is_lt(),
                b">" => order.is_gt(),
                b"<=" => order.is_le(),
                b">=" => order.is_ge(),
                _ => false,
            }));
        }
        let time_format = replacement
            .time_format
            .as_ref()
            .map(|format| format.as_slice());
        if input.first() == Some(&b'?') {
            return Ok(self.condition(input, flags, time_format));
        }
        if let Some(expression) = replacement.expression {
            return Ok(arithmetic::ArithmeticExpander::new(self.expander)
                .expression(expression, input)
                .unwrap_or_default());
        }
        if has_format(input) {
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"expanding inner format '");
                    message.bytes(input);
                    message.bytes(b"'");
                });
            return Ok(self
                .expander
                .expand_bytes(input));
        }
        let value = lookup::FormatLookup::new(
            self.expander
                .tree_mut(),
        )
        .find(input, flags, time_format);
        self.expander
            .log(b"format_replace", |message| {
                message.bytes(b"format '");
                message.bytes(input);
                match &value {
                    Some(value) => {
                        message.bytes(b"' found: ");
                        message.bytes(value);
                    }
                    None => message.bytes(b"' not found"),
                }
            });
        Ok(value.unwrap_or_default())
    }
}
