use super::*;
use crate::error::FormatError;

// Keep syntax errors distinct from valid empty expansions; callers retain their output prefix.

struct Replacement<'modifiers> {
    flags: ModifierFlags,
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
            flags: ModifierFlags::empty(),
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
                    ModifierFlags::empty()
                }
                b"||" | b"&&" => {
                    replacement.boolean = Some(modifier);
                    ModifierFlags::empty()
                }
                b"C" => {
                    replacement.search = Some(modifier);
                    ModifierFlags::empty()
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
                    ModifierFlags::empty()
                }
                b"e" => {
                    if (1..=3).contains(
                        &modifier
                            .arguments()
                            .len(),
                    ) {
                        replacement.expression = Some(modifier);
                    }
                    ModifierFlags::empty()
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
                    ModifierFlags::empty()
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
                    ModifierFlags::empty()
                }
                b"A" => {
                    if !modifier
                        .arguments()
                        .is_empty()
                    {
                        replacement.cycle_count = strtonum(flags, 1, 100).unwrap_or(1) as u32;
                    }
                    ModifierFlags::CYCLE
                }
                b"!" => ModifierFlags::NOT,
                b"!!" => ModifierFlags::NOT_NOT,
                b"w" => ModifierFlags::WIDTH,
                b"l" => ModifierFlags::LITERAL,
                b"a" => ModifierFlags::CHARACTER,
                b"b" => ModifierFlags::BASENAME,
                b"d" => ModifierFlags::DIRNAME,
                b"n" => ModifierFlags::LENGTH,
                b"c" => {
                    if flags.contains(&b'f') {
                        replacement.flags |= ModifierFlags::COLOUR_ESC_FG;
                    }
                    if flags.contains(&b'b') {
                        replacement.flags |= ModifierFlags::COLOUR_ESC_BG;
                    }
                    ModifierFlags::COLOUR
                }
                b"I" => {
                    if flags.contains(&b'f') {
                        replacement.flags |= ModifierFlags::CLIENT_TERMFEAT;
                    }
                    if flags.contains(&b'c') {
                        replacement.flags |= ModifierFlags::CLIENT_TERMCAP;
                    }
                    if flags.contains(&b'e') {
                        replacement.flags |= ModifierFlags::CLIENT_ENVIRON;
                    }
                    ModifierFlags::empty()
                }
                b"t" => {
                    if flags.contains(&b'p') {
                        replacement.flags |= ModifierFlags::PRETTY;
                    } else if flags.contains(&b'r') {
                        replacement.flags |= ModifierFlags::RELATIVE;
                    } else if flags.contains(&b'd') {
                        replacement.flags |= ModifierFlags::DIFFERENCE;
                    } else if flags.contains(&b'f')
                        && modifier
                            .arguments()
                            .len()
                            >= 2
                    {
                        replacement.time_format = Some(expander.strip_bytes(modifier.argument(1)));
                    }
                    ModifierFlags::TIME_STRING
                }
                b"q" => {
                    if modifier
                        .arguments()
                        .is_empty()
                    {
                        ModifierFlags::QUOTE_SHELL
                    } else if flags.contains(&b's') {
                        ModifierFlags::QUOTE_SHELL_SINGLE
                    } else if flags.contains(&b'e') || flags.contains(&b'h') {
                        ModifierFlags::QUOTE_STYLE
                    } else if flags.contains(&b'a') {
                        ModifierFlags::QUOTE_ARGUMENTS
                    } else {
                        ModifierFlags::empty()
                    }
                }
                b"E" => ModifierFlags::EXPAND,
                b"T" => ModifierFlags::EXPAND_TIME,
                b"N" => {
                    if modifier
                        .arguments()
                        .is_empty()
                        || flags.contains(&b'w')
                    {
                        ModifierFlags::WINDOW_NAME
                    } else if flags.contains(&b's') {
                        ModifierFlags::SESSION_NAME
                    } else {
                        ModifierFlags::empty()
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
                        b"S" => ModifierFlags::SESSIONS,
                        b"W" => ModifierFlags::WINDOWS,
                        b"P" => ModifierFlags::PANES,
                        _ => ModifierFlags::CLIENTS,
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
                        ModifierFlags::OPTIONS
                    } else {
                        ModifierFlags::ENVIRON
                    }
                }
                b"R" => ModifierFlags::REPEAT,
                _ => ModifierFlags::empty(),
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

    fn condition(&mut self, expression: &[u8], modifiers: ModifierFlags, time_format: Option<&[u8]>) -> BString {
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

    pub(super) fn replace(&mut self, key: &[u8], buffer: &mut Vec<u8>) -> crate::error::Result<()> {
        let (list, offset) = modifiers::ModifierParser::new(self.expander).parse(key);
        let replacement = Replacement::parse(self.expander, &list);
        let flags = replacement.flags;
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
        if flags.contains(ModifierFlags::EXPAND) {
            value = self
                .expander
                .expand_bytes(&value);
        } else if flags.contains(ModifierFlags::EXPAND_TIME) {
            let mut state = self
                .expander
                .state();
            state.flags |= ExpandFlags::TIME;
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
            value = substitution.substitute(&value, &pattern, &replacement);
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
        if flags.contains(ModifierFlags::LENGTH) {
            value = composed_value(|message| write!(message, "{}", value.len()));
            self.expander
                .log(b"format_replace", |message| {
                    message.bytes(b"replacing with length: ");
                    message.bytes(&value);
                });
        }
        if flags.contains(ModifierFlags::WIDTH) {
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
    ) -> crate::error::Result<BString> {
        let flags = replacement.flags;
        if flags.intersects(
            ModifierFlags::CLIENT_TERMCAP | ModifierFlags::CLIENT_TERMFEAT | ModifierFlags::CLIENT_ENVIRON,
        ) {
            return Ok(self
                .expander
                .tree()
                .with_target_client(|client| {
                    if !client
                        .tty()
                        .has_term()
                        || client
                            .flags()
                            .intersects(crate::app::server_client::ClientFlags::UNATTACHED)
                    {
                        return BString::default();
                    }
                    let mut value = BString::default();
                    if flags.contains(ModifierFlags::CLIENT_TERMCAP) {
                        value = bool_value(
                            client
                                .tty()
                                .term()
                                .has_name(input),
                        );
                    }
                    if flags.contains(ModifierFlags::CLIENT_TERMFEAT) {
                        value = bool_value(tty_feature_present(
                            client
                                .tty()
                                .term(),
                            client.flags(),
                            input,
                        ));
                    }
                    if flags.contains(ModifierFlags::CLIENT_ENVIRON) {
                        value = client
                            .environ()
                            .find(input)
                            .and_then(|entry| entry.value())
                            .unwrap_or_default();
                    }
                    value
                })
                .unwrap_or_default());
        }
        if flags.contains(ModifierFlags::CYCLE) {
            return Ok(loops::LoopExpander::new(self.expander).cycle(input, replacement.cycle_count));
        }
        if flags.contains(ModifierFlags::LITERAL) {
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
        if flags.contains(ModifierFlags::CHARACTER) {
            let expanded = self
                .expander
                .expand_bytes(input);
            return Ok(match strtonum(&expanded, 32, 126) {
                Ok(character) => BString::from(vec![character as u8]),
                Err(_) => BString::default(),
            });
        }
        if flags.contains(ModifierFlags::COLOUR) {
            let expanded = self
                .expander
                .expand_bytes(input);
            if flags.intersects(ModifierFlags::COLOUR_ESC_FG | ModifierFlags::COLOUR_ESC_BG) {
                if expanded.eq_ignore_ascii_case(b"none") {
                    return Ok(BString::from(b"\x1b[0m"));
                }
                let Ok(colour) = Colour::try_from(expanded.as_slice()) else {
                    return Ok(BString::default());
                };
                let background = flags.contains(ModifierFlags::COLOUR_ESC_BG);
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
        if flags.contains(ModifierFlags::SESSIONS) {
            return loops::LoopExpander::new(self.expander)
                .loop_sessions(input, &replacement.criteria)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::WINDOWS) {
            return loops::LoopExpander::new(self.expander)
                .loop_windows(input, &replacement.criteria)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::PANES) {
            return loops::LoopExpander::new(self.expander)
                .loop_panes(input, &replacement.criteria)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::CLIENTS) {
            return loops::LoopExpander::new(self.expander)
                .loop_clients(input, &replacement.criteria)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::OPTIONS) {
            return loops::LoopExpander::new(self.expander)
                .loop_options(input, replacement.loop_flags)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::ENVIRON) {
            return loops::LoopExpander::new(self.expander)
                .loop_environ(input, replacement.loop_flags)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::WINDOW_NAME) {
            return loops::LoopExpander::new(self.expander)
                .window_name(input)
                .ok_or_else(|| FormatError::ExpressionInvalid.into());
        }
        if flags.contains(ModifierFlags::SESSION_NAME) {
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
        if flags.contains(ModifierFlags::REPEAT) {
            let (value, count) = self
                .expander
                .expand_choice(input)
                .ok_or(FormatError::ExpressionInvalid)?;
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
                    return Err(FormatError::ExpressionInvalid.into());
                }
                repeated.extend_from_slice(&value);
            }
            return Ok(repeated.into());
        }
        if flags.contains(ModifierFlags::NOT) {
            return Ok(bool_value(!format_true(
                &self
                    .expander
                    .expand_bytes(input),
            )));
        }
        if flags.contains(ModifierFlags::NOT_NOT) {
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
                .ok_or(FormatError::ExpressionInvalid)?;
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
                return Ok(compare.match_value(
                    self.expander
                        .tree()
                        .core(),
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

#[cfg(test)]
mod tests {
    use crate::format::test_support::tree;

    mod modifier_sets {
        use super::*;

        /// Given raw entries and combined modifiers, when expanded, then modifier selection and order stay intact.
        #[test]
        fn combined_modifiers_keep_byte_results_and_precedence() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            tree.add(b"path", |message| message.bytes(b"dir/a b"));
            tree.add(b"nested", |message| message.bytes(b"#{path}"));
            tree.add(b"calendar", |message| message.bytes(b"%% #{path}"));
            tree.add(b"style", |message| message.bytes(b"#[]"));
            tree.add(b"wide", |message| message.bytes("界".as_bytes()));
            for (format, expected) in [
                (b"#{b;d:path}".as_slice(), b".".as_slice()),
                (b"#{b;q:path}", b"a\\ b"),
                (b"#{b;q/s:path}", b"'a b'"),
                (b"#{q/e:style}", b"##[]"),
                (b"#{E:nested}", b"dir/a b"),
                (b"#{T:calendar}", b"% dir/a b"),
                (b"#{n:wide}", b"3"),
                (b"#{w:wide}", b"2"),
                (b"#{n;w:wide}", b"1"),
                (b"#{l:path}", b"path"),
                (b"#{a:65}", b"A"),
                (b"#{c:#010203}", b"010203"),
                (b"#{c/f:none}", b"\x1b[0m"),
                (b"#{c/b:none}", b"\x1b[0m"),
                (b"#{R:x,3}", b"xxx"),
                (b"#{!:0}", b"1"),
                (b"#{!!:0}", b"0"),
                (b"#{!;!!:0}", b"1"),
                (b"#{=3:path}", b"dir"),
                (b"#{=-3:path}", b"a b"),
                (b"#{p5;b:path}", b"a b  "),
            ] {
                // When
                let result = tree.expand(format);
                // Then
                assert_eq!(result.as_slice(), expected, "format {format:?}");
            }
        }

        /// Given a global environment with raw bytes, when the high-bit environment modifier loops, then bytes survive.
        #[test]
        fn environment_loop_keeps_high_bit_modifier_and_raw_values() {
            // Given
            let core = crate::app::core::test_support::test_core();
            core.global_environment()
                .borrow_mut()
                .set(b"RAW", b"value-\xff", false);
            let mut tree = tree(&core);
            // When
            let result = tree.expand(b"#{V/g:#{environ_name}=#{environ_value};}");
            // Then
            assert_eq!(result, b"RAW=value-\xff;", "{result:?}");
        }
    }

    mod client_terminal {
        use super::*;
        use crate::app::server_client::ClientFlags;
        use crate::app::server_client::test_support::register_test_client_with_flags;
        use crate::terminal::tty_term::TermCaps;

        /// Given absent, attached and unattached terminal descriptions, when querying a capability,
        /// then only an attached description supplies a value.
        #[test]
        fn capability_queries_require_an_attached_terminal_description() {
            // Given
            for (has_term, flags, expected) in [
                (false, ClientFlags::empty(), b"|".as_slice()),
                (true, ClientFlags::empty(), b"1|0"),
                (true, ClientFlags::UNATTACHED, b"|"),
            ] {
                let core = crate::app::core::test_support::test_core();
                let client = register_test_client_with_flags(&core, b"terminal", flags);
                if has_term {
                    let mut term = Box::new(TermCaps::new(None, b"test", None));
                    term.apply(b"cup=cursor", false);
                    core.with_registry_mut(|registry| {
                        registry
                            .client_mut(client)
                            .unwrap()
                            .tty_mut()
                            .install_term(term)
                    });
                }
                let mut tree = tree(&core);
                tree.defaults_by_key(Some(client), None, None, None);

                // When / Then
                assert_eq!(tree.expand(b"#{I/c:cup}|#{I/c:missing}"), expected, "{has_term} {flags:?}");
            }
        }
    }

    mod substitution {
        use super::*;

        /// Given non-UTF-8 input and replacement bytes, when substituting, then every unmatched byte survives.
        #[test]
        fn substitution_preserves_non_utf8_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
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
            let core = crate::app::core::test_support::test_core();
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
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            // When
            let result = tree.expand(b"\xff#{W:missing}tail");
            // Then
            assert_eq!(result, b"\xff", "{result:?}");
        }
    }
}
