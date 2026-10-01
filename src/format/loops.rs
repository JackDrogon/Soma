use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    mod ordering {
        use super::*;

        /// Given keys in source order, when no explicit sort is requested, then reversal only reverses that order.
        #[test]
        fn source_order_and_reverse_do_not_compare_keys() {
            // Given
            for (order, reversed, expected) in [
                (SortOrder::SORT_ORDER, 0, [3, 1, 2]),
                (SortOrder::SORT_ORDER, 1, [2, 1, 3]),
                (SortOrder::SORT_END, 1, [3, 1, 2]),
            ] {
                let mut keys = [3, 1, 2];
                let criteria = SortCriteria {
                    order,
                    reversed,
                    order_seq: &[],
                };
                // When
                sort_format_keys(&mut keys, &criteria, |_, _| panic!("source order must not compare"));
                // Then
                assert_eq!(keys, expected, "order={}, reversed={reversed}", order.0);
            }
        }

        /// Given equal sort ranks, when sorting in either direction, then ties retain their source order.
        #[test]
        fn equal_ranks_keep_source_order_in_both_directions() {
            // Given
            for reversed in [0, 1] {
                let mut keys = [(2, b'a'), (1, b'b'), (2, b'c'), (1, b'd')];
                let criteria = SortCriteria {
                    order: SortOrder::SORT_INDEX,
                    reversed,
                    order_seq: &[],
                };
                // When
                sort_format_keys(&mut keys, &criteria, |left, right| {
                    left.0
                        .cmp(&right.0)
                });
                // Then
                let expected = if reversed == 0 {
                    [(1, b'b'), (1, b'd'), (2, b'a'), (2, b'c')]
                } else {
                    [(2, b'a'), (2, b'c'), (1, b'b'), (1, b'd')]
                };
                assert_eq!(keys, expected, "reversed={reversed}");
            }
        }
    }
}

fn sort_format_keys<K>(
    keys: &mut [K],
    criteria: &SortCriteria,
    mut compare: impl FnMut(&K, &K) -> std::cmp::Ordering,
) {
    if criteria.order == SortOrder::SORT_END {
        return;
    }
    if criteria.order == SortOrder::SORT_ORDER {
        if criteria.reversed != 0 {
            keys.reverse();
        }
        return;
    }
    keys.sort_by(|left, right| {
        let order = compare(left, right);
        if criteria.reversed != 0 { order.reverse() } else { order }
    });
}

/// Object and value loops borrow the engine without owning expansion state.
pub(super) struct LoopExpander<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

impl<'e, 'tree, 'core> LoopExpander<'e, 'tree, 'core> {
    /// Borrows the recursive engine without allocating another expansion state.
    pub(super) fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    /// Tests whether the expanded name identifies an existing session.
    pub(super) fn session_name(&mut self, input: &[u8]) -> BString {
        let name = self
            .expander
            .expand_bytes(input);
        bool_value(
            self.expander
                .tree()
                .core()
                .with_registry(|registry| {
                    registry
                        .session_key_by_name(&name)
                        .is_some()
                }),
        )
    }

    /// Tests whether a window in the target session has the expanded name.
    pub(super) fn window_name(&mut self, input: &[u8]) -> Option<BString> {
        let session = self
            .expander
            .tree()
            .session_key()?;
        let name = self
            .expander
            .expand_bytes(input);
        let found = self
            .expander
            .tree()
            .core()
            .with_registry(|registry| {
                let session = registry.session(session)?;
                Some(
                    session
                        .windows
                        .values()
                        .any(|key| {
                            let window = registry
                                .winlink(*key)
                                .and_then(WinLink::window_key);
                            window
                                .and_then(|key| registry.window_storage(key))
                                .is_some_and(|window| window.name == name)
                        }),
                )
            })?;
        Some(bool_value(found))
    }

    fn expand_child(&mut self, child: &mut FormatTree, input: &[u8], buffer: &mut Vec<u8>) {
        let expanded = Expander::with_state(
            child,
            self.expander
                .state(),
        )
        .expand_bytes(input);
        buffer.extend_from_slice(&expanded);
    }

    pub(super) fn loop_sessions(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let choices = self
            .expander
            .choose(input);
        let (all, active) = choices.map_or((input, None), |(all, active)| (all, Some(active)));
        let sessions = self
            .expander
            .tree()
            .core()
            .with_registry(|registry| {
                let mut keys = Vec::new();
                let mut next = registry.first_session_key();
                while let Some(key) = next {
                    let session = registry
                        .session(key)
                        .expect("indexed session");
                    keys.push(key);
                    next = registry.next_session_key(&session.name);
                }
                sort_format_keys(&mut keys, criteria, |left, right| {
                    let left = registry
                        .session(*left)
                        .expect("listed session");
                    let right = registry
                        .session(*right)
                        .expect("listed session");
                    let primary = match criteria.order {
                        SortOrder::SORT_INDEX => left
                            .id
                            .cmp(&right.id),
                        SortOrder::SORT_ACTIVITY => right
                            .activity_time
                            .cmp(&left.activity_time),
                        _ => std::cmp::Ordering::Equal,
                    };
                    primary.then_with(|| {
                        left.name
                            .cmp(&right.name)
                    })
                });
                keys
            });
        let mut buffer = Vec::new();
        for (index, &session) in sessions
            .iter()
            .enumerate()
        {
            let metadata = self
                .expander
                .tree()
                .core()
                .with_registry(|registry| {
                    let object = registry.session(session)?;
                    let active = self
                        .expander
                        .tree()
                        .target_client_key()
                        .and_then(|key| registry.client_session(key));
                    Some((object.id, active.is_some_and(|active| active.id == object.id)))
                });
            let Some((id, is_active)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_sessions", |message| write!(message, "session loop: ${}", id.get()));
            let selected = if is_active { active.unwrap_or(all) } else { all };
            let mut child = self
                .expander
                .tree()
                .create_child(
                    self.expander
                        .tree()
                        .job_client_key(),
                    FORMAT_NONE as u32,
                );
            child.add_loop_position(index, sessions.len());
            child.defaults_by_key(
                self.expander
                    .tree()
                    .target_client_key(),
                Some(session),
                None,
                None,
            );
            self.expand_child(&mut child, selected, &mut buffer);
        }
        Some(buffer.into())
    }

    pub(super) fn loop_windows(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let session = self
            .expander
            .tree()
            .session_key()?;
        let choices = self
            .expander
            .choose(input);
        let (all, active) = choices.map_or((input, None), |(all, active)| (all, Some(active)));
        let winlinks = self
            .expander
            .tree()
            .core()
            .with_registry(|registry| {
                let mut keys = registry.session_winlink_keys(session)?;
                sort_format_keys(&mut keys, criteria, |left, right| {
                    let left = registry
                        .winlink(*left)
                        .expect("listed winlink");
                    let right = registry
                        .winlink(*right)
                        .expect("listed winlink");
                    let left_window = registry
                        .window_storage(
                            left.window_key()
                                .expect("linked window"),
                        )
                        .expect("linked window");
                    let right_window = registry
                        .window_storage(
                            right
                                .window_key()
                                .expect("linked window"),
                        )
                        .expect("linked window");
                    let primary = match criteria.order {
                        SortOrder::SORT_ACTIVITY => (
                            right_window
                                .activity_time
                                .tv_sec,
                            right_window
                                .activity_time
                                .tv_usec,
                        )
                            .cmp(&(
                                left_window
                                    .activity_time
                                    .tv_sec,
                                left_window
                                    .activity_time
                                    .tv_usec,
                            )),
                        SortOrder::SORT_INDEX => left
                            .idx
                            .cmp(&right.idx),
                        _ => std::cmp::Ordering::Equal,
                    };
                    primary.then_with(|| {
                        left_window
                            .name
                            .cmp(&right_window.name)
                    })
                });
                Some(keys)
            })?;
        let mut buffer = Vec::new();
        for (index, &winlink) in winlinks
            .iter()
            .enumerate()
        {
            let metadata = self
                .expander
                .tree()
                .core()
                .with_registry(|registry| {
                    let link = registry.winlink(winlink)?;
                    let window = registry.window_storage(link.window_key()?)?;
                    Some((
                        link.idx,
                        window.id,
                        registry
                            .session(session)?
                            .current_key(),
                    ))
                });
            let Some((window_index, id, current)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_windows", |message| {
                    write!(message, "window loop: {} @{}", window_index as u32, id.get())
                });
            let selected = if current == Some(winlink) {
                active.unwrap_or(all)
            } else {
                all
            };
            let mut child = self
                .expander
                .tree()
                .create_child(
                    self.expander
                        .tree()
                        .job_client_key(),
                    FORMAT_WINDOW | id.get(),
                );
            child.add_loop_position(index, winlinks.len());
            child.add(b"window_after_active", |message| {
                write!(message, "{}", i32::from(index > 0 && Some(winlinks[index - 1]) == current))
            });
            child.add(b"window_before_active", |message| {
                write!(
                    message,
                    "{}",
                    i32::from(
                        winlinks
                            .get(index + 1)
                            .copied()
                            .is_some_and(|key| Some(key) == current)
                    )
                )
            });
            if let Some(next) = winlinks.get(index + 1) {
                child.add_window_neighbour(*next, current, b"next");
            }
            if index > 0 {
                child.add_window_neighbour(winlinks[index - 1], current, b"prev");
            }
            child.defaults_by_key(
                self.expander
                    .tree()
                    .target_client_key(),
                Some(session),
                Some(winlink),
                None,
            );
            self.expand_child(&mut child, selected, &mut buffer);
        }
        Some(buffer.into())
    }

    pub(super) fn loop_panes(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let window = self
            .expander
            .tree()
            .window_key()?;
        let choices = self
            .expander
            .choose(input);
        let (all, active) = choices.map_or((input, None), |(all, active)| (all, Some(active)));
        let panes = self
            .expander
            .tree()
            .core()
            .with_registry(|registry| {
                let object = registry.window_storage(window)?;
                let mut keys = Vec::with_capacity(
                    object
                        .panes
                        .len(),
                );
                keys.extend_from_slice(&object.panes);
                sort_format_keys(&mut keys, criteria, |left_key, right_key| {
                    let rank = |key| {
                        let pane = registry
                            .pane(key)
                            .expect("listed pane");
                        match criteria.order {
                            SortOrder::SORT_INDEX => object
                                .panes
                                .iter()
                                .position(|candidate| *candidate == key)
                                .expect("window pane")
                                as u32,
                            SortOrder::SORT_Z => {
                                let mut index = 0;
                                for &candidate in &object.z_order {
                                    if !object
                                        .panes
                                        .contains(&candidate)
                                    {
                                        break;
                                    }
                                    let pane = registry
                                        .pane(candidate)
                                        .expect("z-order pane");
                                    let floating = pane
                                        .layout_cell()
                                        .is_some_and(|cell| {
                                            object
                                                .layout
                                                .is_floating(cell)
                                        });
                                    if candidate == key {
                                        if !floating {
                                            index += 1;
                                        }
                                        break;
                                    }
                                    if floating {
                                        index += 1;
                                    }
                                }
                                index
                            }
                            _ => pane
                                .id
                                .get(),
                        }
                    };
                    rank(*left_key)
                        .cmp(&rank(*right_key))
                        .then_with(|| {
                            let left = registry
                                .pane(*left_key)
                                .expect("listed pane");
                            let right = registry
                                .pane(*right_key)
                                .expect("listed pane");
                            left.with_screen(|left| {
                                right.with_screen(|right| {
                                    left.title
                                        .cmp(&right.title)
                                })
                            })
                        })
                });
                Some(keys)
            })?;
        let mut buffer = Vec::new();
        for (index, &pane) in panes
            .iter()
            .enumerate()
        {
            let metadata = self
                .expander
                .tree()
                .core()
                .with_registry(|registry| {
                    Some((
                        registry
                            .pane(pane)?
                            .id,
                        registry
                            .window_storage(window)?
                            .active_key()
                            == Some(pane),
                    ))
                });
            let Some((id, is_active)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_panes", |message| write!(message, "pane loop: %{}", id.get()));
            let selected = if is_active { active.unwrap_or(all) } else { all };
            let mut child = self
                .expander
                .tree()
                .create_child(
                    self.expander
                        .tree()
                        .job_client_key(),
                    FORMAT_PANE | id.get(),
                );
            child.add_loop_position(index, panes.len());
            child.defaults_by_key(
                self.expander
                    .tree()
                    .target_client_key(),
                self.expander
                    .tree()
                    .session_key(),
                self.expander
                    .tree()
                    .winlink_key(),
                Some(pane),
            );
            self.expand_child(&mut child, selected, &mut buffer);
        }
        Some(buffer.into())
    }

    pub(super) fn loop_clients(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        use crate::app::server_client::ClientFlags;
        let clients = self
            .expander
            .tree()
            .core()
            .with_registry(|registry| {
                let mut keys = registry.client_keys();
                keys.retain(|key| {
                    registry
                        .client(*key)
                        .is_some_and(|client| {
                            !client
                                .flags
                                .intersects(ClientFlags::UNATTACHED)
                                && client
                                    .flags
                                    .intersects(ClientFlags::ATTACHED)
                        })
                });
                sort_format_keys(&mut keys, criteria, |left, right| {
                    let left = registry
                        .client(*left)
                        .expect("listed client");
                    let right = registry
                        .client(*right)
                        .expect("listed client");
                    let primary = if criteria.order == SortOrder::SORT_ACTIVITY {
                        (
                            right
                                .activity_time
                                .tv_sec,
                            right
                                .activity_time
                                .tv_usec,
                        )
                            .cmp(&(
                                left.activity_time
                                    .tv_sec,
                                left.activity_time
                                    .tv_usec,
                            ))
                    } else {
                        std::cmp::Ordering::Equal
                    };
                    primary.then_with(|| {
                        left.name()
                            .cmp(right.name())
                    })
                });
                keys
            });
        let mut buffer = Vec::new();
        for (index, &client) in clients
            .iter()
            .enumerate()
        {
            let mut child = self
                .expander
                .tree()
                .create_child(Some(client), FORMAT_NONE as u32);
            child.add_loop_position(index, clients.len());
            child.defaults_by_key(
                Some(client),
                self.expander
                    .tree()
                    .session_key(),
                self.expander
                    .tree()
                    .winlink_key(),
                self.expander
                    .tree()
                    .pane_key(),
            );
            self.expand_child(&mut child, input, &mut buffer);
        }
        Some(buffer.into())
    }

    pub(super) fn loop_options(&mut self, input: &[u8], flags: &[u8]) -> Option<BString> {
        let flags = if flags.is_empty() { b"s" } else { flags };
        let global = flags.contains(&b'g');
        let core = self
            .expander
            .tree()
            .core();
        let snapshot = if flags.contains(&b'v') {
            format_loop_option_snapshot(
                core.utf8(),
                &core
                    .global_options()
                    .borrow(),
            )
        } else if flags.contains(&b'w') {
            if global {
                format_loop_option_snapshot(
                    core.utf8(),
                    &core
                        .global_window_options()
                        .borrow(),
                )
            } else {
                self.expander
                    .tree()
                    .with_window(|window| format_loop_option_snapshot(core.utf8(), &window.options))
                    .unwrap_or_default()
            }
        } else if flags.contains(&b's') {
            if global {
                format_loop_option_snapshot(
                    core.utf8(),
                    &core
                        .global_session_options()
                        .borrow(),
                )
            } else {
                self.expander
                    .tree()
                    .with_session(|session| format_loop_option_snapshot(core.utf8(), &session.options))
                    .unwrap_or_default()
            }
        } else if flags.contains(&b'p') {
            if global {
                Vec::new()
            } else {
                self.expander
                    .tree()
                    .with_pane(|pane| format_loop_option_snapshot(core.utf8(), &pane.options))
                    .unwrap_or_default()
            }
        } else if global {
            format_loop_option_snapshot(
                core.utf8(),
                &core
                    .global_session_options()
                    .borrow(),
            )
        } else {
            Vec::new()
        };
        let mut buffer = Vec::new();
        for (index, option) in snapshot
            .iter()
            .enumerate()
        {
            self.expander
                .log(b"format_loop_add_option", |message| {
                    message.bytes(b"option loop: ");
                    message.bytes(&option.name);
                });
            let mut child = self
                .expander
                .tree()
                .create_child(
                    self.expander
                        .tree()
                        .job_client_key(),
                    FORMAT_NONE as u32,
                );
            child.add_loop_position(index, snapshot.len());
            child.add(b"option_name", |message| message.bytes(&option.name));
            child.add(b"option_value", |message| message.bytes(&option.value));
            child.add(b"option_is_array", |message| write!(message, "{}", i32::from(option.is_array)));
            let array_key = option
                .array_key
                .as_deref()
                .map_or(b"".as_slice(), |key| key.as_slice());
            child.add(b"option_array_key", |message| message.bytes(array_key));
            child.add(b"option_array_index", |message| message.bytes(array_key));
            child.add(b"option_array_first", |message| {
                write!(message, "{}", i32::from(option.is_first_array_item))
            });
            child.add(b"option_array_last", |message| {
                write!(message, "{}", i32::from(option.is_last_array_item))
            });
            child.add(b"option_array_count", |message| write!(message, "{}", option.array_count));
            child.add(b"option_is_hook", |message| write!(message, "{}", i32::from(option.is_hook)));
            child.add(b"option_is_user", |message| write!(message, "{}", i32::from(option.is_user)));
            child.defaults_by_key(
                self.expander
                    .tree()
                    .target_client_key(),
                self.expander
                    .tree()
                    .session_key(),
                self.expander
                    .tree()
                    .winlink_key(),
                self.expander
                    .tree()
                    .pane_key(),
            );
            self.expand_child(&mut child, input, &mut buffer);
        }
        Some(buffer.into())
    }

    pub(super) fn loop_environ(&mut self, input: &[u8], flags: &[u8]) -> Option<BString> {
        let snapshot = |environment: &crate::environment::Environment| {
            let entries = environment.entries();
            let mut snapshot = Vec::with_capacity(entries.len());
            for entry in entries {
                snapshot.push((BString::from(entry.name()), entry.value(), entry.is_hidden()));
            }
            snapshot
        };
        let entries = match flags {
            b"" | b"s" => self
                .expander
                .tree()
                .with_session(|session| snapshot(&session.environ)),
            b"g" => Some(snapshot(
                &self
                    .expander
                    .tree()
                    .core()
                    .global_environment()
                    .borrow(),
            )),
            b"c" => self
                .expander
                .tree()
                .with_model(
                    self.expander
                        .tree()
                        .job_client_key(),
                    ModelRegistry::client,
                    |client| snapshot(&client.environ),
                ),
            _ => None,
        };
        let Some(entries) = entries else {
            return Some(BString::default());
        };
        let mut buffer = Vec::new();
        for (index, (name, value, is_hidden)) in entries
            .iter()
            .enumerate()
        {
            self.expander
                .log(b"format_loop_environ", |message| {
                    message.bytes(b"environment loop: ");
                    message.bytes(name);
                });
            let mut child = self
                .expander
                .tree()
                .create_child(
                    self.expander
                        .tree()
                        .job_client_key(),
                    FORMAT_NONE as u32,
                );
            child.add_loop_position(index, entries.len());
            child.add(b"environ_name", |message| message.bytes(name));
            child.add(b"environ_value", |message| {
                if let Some(value) = value {
                    message.bytes(value);
                }
            });
            child.add(b"environ_hidden", |message| write!(message, "{}", i32::from(*is_hidden)));
            child.add(b"environ_removed", |message| write!(message, "{}", i32::from(value.is_none())));
            child.defaults_by_key(
                self.expander
                    .tree()
                    .target_client_key(),
                self.expander
                    .tree()
                    .session_key(),
                self.expander
                    .tree()
                    .winlink_key(),
                self.expander
                    .tree()
                    .pane_key(),
            );
            self.expand_child(&mut child, input, &mut buffer);
        }
        Some(buffer.into())
    }

    pub(super) fn cycle(&mut self, frames: &[u8], count: u32) -> BString {
        if frames.is_empty()
            || self
                .expander
                .tree()
                .flags()
                & FORMAT_STATUS
                == 0
            || self
                .expander
                .state()
                .flags
                & FORMAT_EXPAND_NOCYCLE
                != 0
        {
            return BString::default();
        }
        let frame_count = frames
            .iter()
            .filter(|byte| **byte == b',')
            .count()
            + 1;
        let index = (self
            .expander
            .state()
            .start_time
            / u64::from(count * FORMAT_CYCLE_PERIOD as u32)
            % frame_count as u64) as usize;
        if frame_count > 1 {
            let timer = self
                .expander
                .tree()
                .with_model(
                    self.expander
                        .tree()
                        .job_client_key(),
                    ModelRegistry::client,
                    |client| {
                        (
                            client
                                .model_key
                                .expect("client missing model key"),
                            client
                                .format_cycle_deadline_order
                                .expect("client missing cycle deadline order"),
                        )
                    },
                );
            if let Some((client, order)) = timer {
                let core = self
                    .expander
                    .tree()
                    .core();
                let owner = DeadlineOwner::Client(client);
                if !core.is_armed(owner, DeadlineKind::ClientFormatCycle) {
                    core.try_arm(
                        owner,
                        DeadlineKind::ClientFormatCycle,
                        order,
                        Instant::now() + Duration::from_millis(FORMAT_CYCLE_PERIOD as u64),
                    )
                    .unwrap_or_else(|_| crate::fatalx!("format cycle deadline registration failed"));
                }
            }
        }
        BString::from(
            frames
                .split(|byte| *byte == b',')
                .nth(index)
                .expect("cycle frame index"),
        )
    }
}

struct FormatLoopOption {
    name: BString,
    value: BString,
    array_key: Option<BString>,
    array_count: u32,
    is_array: bool,
    is_hook: bool,
    is_user: bool,
    is_first_array_item: bool,
    is_last_array_item: bool,
}

fn format_loop_option_snapshot(
    utf8: &crate::terminal::utf8::Utf8State,
    options: &OptionStore,
) -> Vec<FormatLoopOption> {
    let mut snapshot = Vec::new();
    for entry in options.entries() {
        let definition = entry.definition();
        let is_array = entry.is_array();
        let is_hook = definition.is_some_and(|definition| {
            definition
                .flags
                .contains(OptionFlags::HOOK)
        });
        let array_count = entry
            .array_items()
            .count() as u32;
        if array_count == 0 {
            snapshot.push(FormatLoopOption {
                name: BString::from(entry.name()),
                value: entry.to_bytes(utf8, None, false),
                array_key: None,
                array_count,
                is_array,
                is_hook,
                is_user: definition.is_none(),
                is_first_array_item: is_array,
                is_last_array_item: is_array,
            });
        } else {
            for (index, item) in entry
                .array_items()
                .enumerate()
            {
                let key = item.key();
                let key_string = build_c_string_or_fatal(|message| message.bytes(&key));
                snapshot.push(FormatLoopOption {
                    name: BString::from(entry.name()),
                    value: entry.to_bytes(utf8, Some(key_string.to_bytes()), false),
                    array_key: Some(key),
                    array_count,
                    is_array,
                    is_hook,
                    is_user: definition.is_none(),
                    is_first_array_item: index == 0,
                    is_last_array_item: index + 1 == array_count as usize,
                });
            }
        }
    }
    snapshot
}

pub(crate) fn format_handle_cycle_due(core: &CoreState, key: ClientKey, due: DueDeadline) {
    assert_eq!(due.owner, DeadlineOwner::Client(key), "format cycle deadline owner changed");
    assert_eq!(due.kind, DeadlineKind::ClientFormatCycle, "format cycle deadline kind changed");
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(key)
            .expect("format cycle client is registered");
        if client
            .message_string
            .is_none()
            && client
                .prompt
                .is_none()
        {
            client
                .flags
                .insert(crate::app::server_client::ClientFlags::REDRAW_STATUS);
        }
    });
}
