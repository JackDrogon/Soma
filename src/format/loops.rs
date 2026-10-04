use super::*;
use std::cmp::Ordering;

fn sort_format_keys<K>(keys: &mut [K], criteria: &SortCriteria, mut compare: impl FnMut(&K, &K) -> Ordering) {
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
        let parent = self
            .expander
            .tree();
        let found = parent
            .core()
            .with_registry(|registry| {
                registry
                    .session_key_by_name(&name)
                    .is_some()
            });
        bool_value(found)
    }

    /// Tests whether a window in the target session has the expanded name.
    pub(super) fn window_name(&mut self, input: &[u8]) -> Option<BString> {
        let session_key = self
            .expander
            .tree()
            .session_key()?;
        let name = self
            .expander
            .expand_bytes(input);
        let parent = self
            .expander
            .tree();
        let found = parent
            .core()
            .with_registry(|registry| {
                let session = registry.session(session_key)?;
                Some(
                    session
                        .windows()
                        .values()
                        .any(|key| {
                            let window = registry
                                .winlink(*key)
                                .and_then(WinLink::window_key);
                            window
                                .and_then(|key| registry.window_storage(key))
                                .is_some_and(|window| window.name() == name.as_bstr())
                        }),
                )
            })?;
        Some(bool_value(found))
    }

    fn expand_child(&mut self, child: &mut FormatTree, template: &[u8], output: &mut Vec<u8>) {
        let expanded = Expander::with_state(
            child,
            self.expander
                .state(),
        )
        .expand_bytes(template);
        output.extend_from_slice(&expanded);
    }

    pub(super) fn loop_sessions(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let choices = self
            .expander
            .choose(input);
        let (default_template, active_template) = choices
            .map_or((input, None), |(default_template, active_template)| {
                (default_template, Some(active_template))
            });
        let parent = self
            .expander
            .tree();
        // Snapshot only keys: defaults and recursive expansion may re-enter or change the registry.
        let session_keys = parent
            .core()
            .with_registry(|registry| ordered_session_keys(registry, criteria));
        let mut output = Vec::new();
        for (index, &session_key) in session_keys
            .iter()
            .enumerate()
        {
            let parent = self
                .expander
                .tree();
            // Re-read metadata after the previous item's callbacks; stale keys are skipped.
            let metadata = parent
                .core()
                .with_registry(|registry| {
                    let session = registry.session(session_key)?;
                    let active_session = parent
                        .target_client_key()
                        .and_then(|key| registry.client_session(key));
                    Some((
                        session.id(),
                        active_session.is_some_and(|active_session| active_session.id() == session.id()),
                    ))
                });
            let Some((session_id, is_active)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_sessions", |message| write!(message, "session loop: ${}", session_id.get()));
            let template = if is_active {
                active_template.unwrap_or(default_template)
            } else {
                default_template
            };
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::None);
            child.add_loop_position(index, session_keys.len());
            child.defaults_by_key(parent.target_client_key(), Some(session_key), None, None);
            self.expand_child(&mut child, template, &mut output);
        }
        Some(output.into())
    }

    pub(super) fn loop_windows(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let session_key = self
            .expander
            .tree()
            .session_key()?;
        let choices = self
            .expander
            .choose(input);
        let (default_template, active_template) = choices
            .map_or((input, None), |(default_template, active_template)| {
                (default_template, Some(active_template))
            });
        let parent = self
            .expander
            .tree();
        let window_links = parent
            .core()
            .with_registry(|registry| ordered_window_links(registry, session_key, criteria))?;
        let mut output = Vec::new();
        for (index, &window_link) in window_links
            .iter()
            .enumerate()
        {
            let parent = self
                .expander
                .tree();
            let metadata = parent
                .core()
                .with_registry(|registry| {
                    let link = registry.winlink(window_link)?;
                    let window = registry.window_storage(link.window_key()?)?;
                    Some((
                        link.index(),
                        window.id(),
                        registry
                            .session(session_key)?
                            .current_key(),
                    ))
                });
            let Some((window_index, window_id, active_window_link)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_windows", |message| {
                    write!(message, "window loop: {} @{}", window_index as u32, window_id.get())
                });
            let template = if active_window_link == Some(window_link) {
                active_template.unwrap_or(default_template)
            } else {
                default_template
            };
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::Window(window_id));
            child.add_loop_position(index, window_links.len());
            // Neighbours follow the sorted iteration order, not window indices, and never wrap.
            let previous_window_link = if index > 0 { Some(window_links[index - 1]) } else { None };
            let next_window_link = window_links
                .get(index + 1)
                .copied();
            child.add(b"window_after_active", |message| {
                write!(
                    message,
                    "{}",
                    i32::from(previous_window_link.is_some() && previous_window_link == active_window_link)
                )
            });
            child.add(b"window_before_active", |message| {
                write!(
                    message,
                    "{}",
                    i32::from(next_window_link.is_some() && next_window_link == active_window_link)
                )
            });
            if let Some(next) = next_window_link {
                child.add_window_neighbour(next, active_window_link, b"next");
            }
            if let Some(previous) = previous_window_link {
                child.add_window_neighbour(previous, active_window_link, b"prev");
            }
            child.defaults_by_key(parent.target_client_key(), Some(session_key), Some(window_link), None);
            self.expand_child(&mut child, template, &mut output);
        }
        Some(output.into())
    }

    pub(super) fn loop_panes(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let window_key = self
            .expander
            .tree()
            .window_key()?;
        let choices = self
            .expander
            .choose(input);
        let (default_template, active_template) = choices
            .map_or((input, None), |(default_template, active_template)| {
                (default_template, Some(active_template))
            });
        let parent = self
            .expander
            .tree();
        let pane_keys = parent
            .core()
            .with_registry(|registry| ordered_pane_keys(registry, window_key, criteria))?;
        let mut output = Vec::new();
        for (index, &pane_key) in pane_keys
            .iter()
            .enumerate()
        {
            let parent = self
                .expander
                .tree();
            let metadata = parent
                .core()
                .with_registry(|registry| {
                    Some((
                        registry
                            .pane(pane_key)?
                            .id(),
                        registry
                            .window_storage(window_key)?
                            .active_key()
                            == Some(pane_key),
                    ))
                });
            let Some((pane_id, is_active)) = metadata else {
                continue;
            };
            self.expander
                .log(b"format_loop_panes", |message| write!(message, "pane loop: %{}", pane_id.get()));
            let template = if is_active {
                active_template.unwrap_or(default_template)
            } else {
                default_template
            };
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::Pane(pane_id));
            child.add_loop_position(index, pane_keys.len());
            child.defaults_by_key(
                parent.target_client_key(),
                parent.session_key(),
                parent.winlink_key(),
                Some(pane_key),
            );
            self.expand_child(&mut child, template, &mut output);
        }
        Some(output.into())
    }

    pub(super) fn loop_clients(&mut self, input: &[u8], criteria: &SortCriteria) -> Option<BString> {
        let parent = self
            .expander
            .tree();
        let client_keys = parent
            .core()
            .with_registry(|registry| ordered_client_keys(registry, criteria));
        let mut output = Vec::new();
        for (index, &client_key) in client_keys
            .iter()
            .enumerate()
        {
            let parent = self
                .expander
                .tree();
            let mut child = parent.create_child(Some(client_key), FormatTag::None);
            child.add_loop_position(index, client_keys.len());
            child.defaults_by_key(
                Some(client_key),
                parent.session_key(),
                parent.winlink_key(),
                parent.pane_key(),
            );
            self.expand_child(&mut child, input, &mut output);
        }
        Some(output.into())
    }

    pub(super) fn loop_options(&mut self, input: &[u8], flags: &[u8]) -> Option<BString> {
        let options = snapshot_loop_options(
            self.expander
                .tree(),
            flags,
        );
        let mut output = Vec::new();
        for (index, option) in options
            .iter()
            .enumerate()
        {
            self.expander
                .log(b"format_loop_add_option", |message| {
                    message.bytes(b"option loop: ");
                    message.bytes(&option.name);
                });
            let parent = self
                .expander
                .tree();
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::None);
            // Positions count flattened rows, including the single row for an empty array.
            child.add_loop_position(index, options.len());
            option.add_fields(&mut child);
            self.apply_parent_defaults(&mut child);
            self.expand_child(&mut child, input, &mut output);
        }
        Some(output.into())
    }

    pub(super) fn loop_environ(&mut self, input: &[u8], flags: &[u8]) -> Option<BString> {
        let parent = self
            .expander
            .tree();
        let snapshot = |environment: &crate::environment::Environment| {
            let entries = environment.entries();
            let mut snapshot = Vec::with_capacity(entries.len());
            for entry in entries {
                snapshot.push((BString::from(entry.name()), entry.value(), entry.is_hidden()));
            }
            snapshot
        };
        let entries = match flags {
            b"" | b"s" => parent.with_session(|session| snapshot(session.environ())),
            b"g" => Some(snapshot(
                &parent
                    .core()
                    .global_environment()
                    .borrow(),
            )),
            // Client environment belongs to the job owner, not the target client.
            b"c" => parent
                .with_model(parent.job_client_key(), ModelRegistry::client, |client| snapshot(client.environ())),
            _ => None,
        };
        let Some(entries) = entries else {
            return Some(BString::default());
        };
        let mut output = Vec::new();
        for (index, (name, value, is_hidden)) in entries
            .iter()
            .enumerate()
        {
            self.expander
                .log(b"format_loop_environ", |message| {
                    message.bytes(b"environment loop: ");
                    message.bytes(name);
                });
            let parent = self
                .expander
                .tree();
            let mut child = parent.create_child(parent.job_client_key(), FormatTag::None);
            child.add_loop_position(index, entries.len());
            child.add(b"environ_name", |message| message.bytes(name));
            child.add(b"environ_value", |message| {
                if let Some(value) = value {
                    message.bytes(value);
                }
            });
            child.add(b"environ_hidden", |message| write!(message, "{}", i32::from(*is_hidden)));
            child.add(b"environ_removed", |message| write!(message, "{}", i32::from(value.is_none())));
            self.apply_parent_defaults(&mut child);
            self.expand_child(&mut child, input, &mut output);
        }
        Some(output.into())
    }

    fn apply_parent_defaults(&self, child: &mut FormatTree) {
        let parent = self
            .expander
            .tree();
        // Mode defaults may inspect loop fields, so callers install them before this callback boundary.
        child.defaults_by_key(
            parent.target_client_key(),
            parent.session_key(),
            parent.winlink_key(),
            parent.pane_key(),
        );
    }

    pub(super) fn cycle(&mut self, frames: &[u8], count: u32) -> BString {
        let state = self
            .expander
            .state();
        if frames.is_empty()
            || !self
                .expander
                .tree()
                .flags()
                .contains(FormatFlags::STATUS)
            || state
                .flags
                .contains(ExpandFlags::NO_CYCLE)
        {
            return BString::default();
        }
        let frame_count = frames
            .iter()
            .filter(|byte| **byte == b',')
            .count()
            + 1;
        let index = (state.start_time / u64::from(count * FORMAT_CYCLE_PERIOD) % frame_count as u64) as usize;
        if frame_count > 1 {
            self.arm_cycle_timer();
        }
        BString::from(
            frames
                .split(|byte| *byte == b',')
                .nth(index)
                .expect("cycle frame index"),
        )
    }

    fn arm_cycle_timer(&self) {
        let parent = self
            .expander
            .tree();
        let timer = parent.with_model(parent.job_client_key(), ModelRegistry::client, |client| {
            (
                client
                    .key()
                    .expect("client missing model key"),
                client
                    .format_cycle_deadline_order()
                    .expect("client missing cycle deadline order"),
            )
        });
        let Some((client_key, order)) = timer else { return };
        let core = parent.core();
        let owner = DeadlineOwner::Client(client_key);
        // Repeated status expansions must not postpone an already scheduled redraw.
        if core.is_armed(owner, DeadlineKind::ClientFormatCycle) {
            return;
        }
        core.arm(
            owner,
            DeadlineKind::ClientFormatCycle,
            order,
            Instant::now() + Duration::from_millis(u64::from(FORMAT_CYCLE_PERIOD)),
        );
    }
}

fn ordered_session_keys(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<SessionKey> {
    let mut session_keys = Vec::new();
    let mut next_session = registry.first_session_key();
    while let Some(session_key) = next_session {
        let session = registry
            .session(session_key)
            .expect("indexed session");
        session_keys.push(session_key);
        next_session = registry.next_session_key(session.name());
    }
    sort_format_keys(&mut session_keys, criteria, |left, right| {
        let left = registry
            .session(*left)
            .expect("listed session");
        let right = registry
            .session(*right)
            .expect("listed session");
        let primary = match criteria.order {
            SortOrder::SORT_INDEX => left
                .id()
                .cmp(&right.id()),
            SortOrder::SORT_ACTIVITY => right
                .activity_time()
                .cmp(&left.activity_time()),
            _ => Ordering::Equal,
        };
        primary.then_with(|| {
            left.name()
                .cmp(right.name())
        })
    });
    session_keys
}

fn ordered_window_links(
    registry: &ModelRegistry,
    session_key: SessionKey,
    criteria: &SortCriteria,
) -> Option<Vec<WinLinkKey>> {
    let mut window_links = registry.session_winlink_keys(session_key)?;
    sort_format_keys(&mut window_links, criteria, |left, right| {
        let left = registry
            .winlink(*left)
            .expect("listed winlink");
        let right = registry
            .winlink(*right)
            .expect("listed winlink");
        let left_window_key = left
            .window_key()
            .expect("linked window");
        let right_window_key = right
            .window_key()
            .expect("linked window");
        let left_window = registry
            .window_storage(left_window_key)
            .expect("linked window");
        let right_window = registry
            .window_storage(right_window_key)
            .expect("linked window");
        let primary = match criteria.order {
            SortOrder::SORT_ACTIVITY => right_window
                .activity_time()
                .cmp(&left_window.activity_time()),
            SortOrder::SORT_INDEX => left
                .index()
                .cmp(&right.index()),
            _ => Ordering::Equal,
        };
        primary.then_with(|| {
            left_window
                .name()
                .cmp(right_window.name())
        })
    });
    Some(window_links)
}

fn ordered_pane_keys(
    registry: &ModelRegistry,
    window_key: WindowKey,
    criteria: &SortCriteria,
) -> Option<Vec<PaneKey>> {
    let window = registry.window_storage(window_key)?;
    let mut pane_keys = window
        .panes()
        .to_vec();
    let rank = |pane_key| {
        let pane = registry
            .pane(pane_key)
            .expect("listed pane");
        match criteria.order {
            SortOrder::SORT_INDEX => window
                .pane_index(pane_key, 0)
                .expect("window pane"),
            SortOrder::SORT_Z => pane_loop_zindex(registry, window, pane_key),
            _ => pane
                .id()
                .get(),
        }
    };
    sort_format_keys(&mut pane_keys, criteria, |left, right| {
        rank(*left)
            .cmp(&rank(*right))
            .then_with(|| {
                let left = registry
                    .pane(*left)
                    .expect("listed pane");
                let right = registry
                    .pane(*right)
                    .expect("listed pane");
                left.with_screen(|left_screen| {
                    right.with_screen(|right_screen| {
                        left_screen
                            .title()
                            .cmp(right_screen.title())
                    })
                })
            })
    });
    Some(pane_keys)
}

fn pane_loop_zindex(registry: &ModelRegistry, window: &Window, pane_key: PaneKey) -> u32 {
    let mut index = 0;
    for candidate in window.z_order_keys() {
        // Respawn can temporarily leave a retained pane stacked but outside the index order.
        // Preserve the loop's stop boundary rather than counting past it as pane_zindex does.
        if !window
            .panes()
            .contains(&candidate)
        {
            break;
        }
        let pane = registry
            .pane(candidate)
            .expect("z-order pane");
        let floating = window.pane_is_floating(pane);
        if candidate == pane_key {
            return index + u32::from(!floating);
        }
        index += u32::from(floating);
    }
    index
}

fn ordered_client_keys(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<ClientKey> {
    use crate::app::server_client::ClientFlags;
    let mut client_keys = registry.client_keys();
    client_keys.retain(|key| {
        registry
            .client(*key)
            .is_some_and(|client| {
                let flags = client.flags();
                !flags.intersects(ClientFlags::UNATTACHED) && flags.intersects(ClientFlags::ATTACHED)
            })
    });
    sort_format_keys(&mut client_keys, criteria, |left, right| {
        let left = registry
            .client(*left)
            .expect("listed client");
        let right = registry
            .client(*right)
            .expect("listed client");
        let primary = if criteria.order == SortOrder::SORT_ACTIVITY {
            right
                .activity_time()
                .cmp(&left.activity_time())
        } else {
            Ordering::Equal
        };
        primary.then_with(|| {
            left.name()
                .cmp(right.name())
        })
    });
    client_keys
}

fn snapshot_loop_options(parent: &FormatTree, flags: &[u8]) -> Vec<FormatLoopOption> {
    let flags = if flags.is_empty() { b"s" } else { flags };
    let global = flags.contains(&b'g');
    let core = parent.core();
    let snapshot = |options: &OptionStore| snapshot_option_rows(core.utf8(), options);

    // Scope flags have priority v > w > s > p, regardless of their input order.
    if flags.contains(&b'v') {
        return snapshot(
            &core
                .global_options()
                .borrow(),
        );
    }
    if flags.contains(&b'w') {
        return if global {
            snapshot(
                &core
                    .global_window_options()
                    .borrow(),
            )
        } else {
            parent
                .with_window(|window| snapshot(window.options()))
                .unwrap_or_default()
        };
    }
    // With no recognized scope, g selects global session options; pg still has no source.
    if flags.contains(&b's') || (global && !flags.contains(&b'p')) {
        return if global {
            snapshot(
                &core
                    .global_session_options()
                    .borrow(),
            )
        } else {
            parent
                .with_session(|session| snapshot(session.options()))
                .unwrap_or_default()
        };
    }
    if flags.contains(&b'p') && !global {
        return parent
            .with_pane(|pane| snapshot(pane.options()))
            .unwrap_or_default();
    }
    Vec::new()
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

impl FormatLoopOption {
    fn add_fields(&self, child: &mut FormatTree) {
        child.add(b"option_name", |message| message.bytes(&self.name));
        child.add(b"option_value", |message| message.bytes(&self.value));
        child.add(b"option_is_array", |message| write!(message, "{}", i32::from(self.is_array)));
        let array_key = self
            .array_key
            .as_deref()
            .map_or(b"".as_slice(), |key| key.as_slice());
        child.add(b"option_array_key", |message| message.bytes(array_key));
        // The historical index field is an alias even when the key is not numeric.
        child.add(b"option_array_index", |message| message.bytes(array_key));
        child.add(b"option_array_first", |message| write!(message, "{}", i32::from(self.is_first_array_item)));
        child.add(b"option_array_last", |message| write!(message, "{}", i32::from(self.is_last_array_item)));
        child.add(b"option_array_count", |message| write!(message, "{}", self.array_count));
        child.add(b"option_is_hook", |message| write!(message, "{}", i32::from(self.is_hook)));
        child.add(b"option_is_user", |message| write!(message, "{}", i32::from(self.is_user)));
    }
}

fn snapshot_option_rows(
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
                let key_string = build_c_string(|message| message.bytes(&key));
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
            .message_string()
            .is_none()
            && client
                .prompt()
                .is_none()
        {
            client.request_status_redraw();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    mod value_loops {
        use super::*;
        use crate::config::options::OptionDef;
        use crate::format::test_support::tree;
        use crate::mux::session::fixtures::register_session;
        use crate::mux::window::test_support::pane;

        /// Given distinct option stores, when scope flags overlap, then priority and global selection stay fixed.
        #[test]
        fn option_flags_select_scopes_in_priority_order() {
            let core = crate::app::core::test_support::shared_core();
            let session_key = register_session(&core, 0, b"options", 0);
            let pane_key = pane(&core, crate::geometry::Size::default());
            core.global_options()
                .borrow_mut()
                .set_string(b"@scope", b"server", false);
            core.global_session_options()
                .borrow_mut()
                .set_string(b"@scope", b"global-session", false);
            core.global_window_options()
                .borrow_mut()
                .set_string(b"@scope", b"global-window", false);
            core.with_registry_mut(|registry| {
                let session = registry
                    .session_mut(session_key)
                    .unwrap();
                session
                    .options_mut()
                    .set_string(b"@scope", b"session", false);
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                let window_key = pane
                    .window_key()
                    .unwrap();
                let window = registry
                    .window_mut(window_key)
                    .unwrap();
                window
                    .options_mut()
                    .set_string(b"@scope", b"window", false);
                let pane = registry
                    .pane_mut(pane_key)
                    .unwrap();
                pane.options_mut()
                    .set_string(b"@scope", b"pane", false);
            });
            let mut tree = tree(&core);
            tree.defaults_by_key(None, Some(session_key), None, Some(pane_key));

            for (flags, expected) in [
                (b"".as_slice(), b"session".as_slice()),
                (b"s", b"session"),
                (b"w", b"window"),
                (b"p", b"pane"),
                (b"v", b"server"),
                (b"pswv", b"server"),
                (b"gvwsp", b"server"),
                (b"psw", b"window"),
                (b"gpsw", b"global-window"),
                (b"ps", b"session"),
                (b"gps", b"global-session"),
                (b"sg", b"global-session"),
                (b"wg", b"global-window"),
                (b"pg", b""),
                (b"g", b"global-session"),
                (b"xg", b"global-session"),
                (b"x", b""),
            ] {
                let format = build_bytes(|message| {
                    message.bytes(b"#{O/");
                    message.bytes(flags);
                    message.bytes(b":#{option_value}}");
                });
                assert_eq!(
                    tree.expand(&format)
                        .as_slice(),
                    expected,
                    "flags {flags:?}"
                );
            }
            let mut targetless = crate::format::test_support::tree(&core);
            for format in [b"#{O:x}".as_slice(), b"#{O/s:x}", b"#{O/w:x}", b"#{O/p:x}"] {
                assert_eq!(targetless.expand(format), b"", "unavailable scope {format:?}");
            }
        }

        /// Given scalar, empty and keyed array options, when looped, then every flattened row retains byte metadata.
        #[test]
        fn option_rows_keep_array_metadata_aliases_and_raw_bytes() {
            let core = crate::app::core::test_support::test_core();
            {
                let mut options = core
                    .global_session_options()
                    .borrow_mut();
                options.set_string(b"@raw-\xff", b"value-\xfe", false);
                options.set_default(&core, OptionDef::find(b"after-bind-key").unwrap());
                let array = options.set_default(&core, OptionDef::find(b"update-environment").unwrap());
                array.array_clear();
                array
                    .array_set(&core, b"raw-\xff", b"last-\xfe", false)
                    .unwrap();
                array
                    .array_set(&core, b"2", b"first", false)
                    .unwrap();
            }
            let mut tree = tree(&core);
            let format = concat!(
                "#{O/g:#{option_name}=#{option_value}|#{option_is_array}|",
                "#{option_array_key}=#{option_array_index}|#{option_array_count}|",
                "#{option_array_first}#{option_array_last}|#{option_is_hook}#{option_is_user}|",
                "#{loop_index}#{loop_last_flag};}"
            );
            assert_eq!(
                tree.expand(format.as_bytes()),
                b"@raw-\xff=value-\xfe|0|=|0|00|01|00;after-bind-key=|1|=|0|11|10|10;\
                  update-environment=first|1|2=2|2|10|00|20;\
                  update-environment=last-\xfe|1|raw-\xff=raw-\xff|2|01|00|31;"
            );
        }

        /// Given hidden and cleared byte variables, when global environment is looped, then neither is filtered out.
        #[test]
        fn environment_keeps_hidden_removed_and_raw_values_and_rejects_invalid_scopes() {
            let core = crate::app::core::test_support::test_core();
            {
                let mut environment = core
                    .global_environment()
                    .borrow_mut();
                environment.set(b"RAW-\xff", b"value-\xfe", true);
                environment.set(b"REMOVED", b"before", true);
                environment.clear(b"REMOVED");
                environment.clear(b"UNSET");
            }
            let mut tree = tree(&core);
            assert_eq!(
                tree.expand(
                    concat!(
                        "#{V/g:#{environ_name}=#{environ_value}|#{environ_hidden}#{environ_removed}|",
                        "#{loop_index}#{loop_last_flag};}"
                    )
                    .as_bytes()
                ),
                b"RAW-\xff=value-\xfe|10|00;REMOVED=|11|10;UNSET=|01|21;"
            );
            for format in [b"#{V:x}".as_slice(), b"#{V/s:x}", b"#{V/c:x}", b"#{V/gs:x}", b"#{V/xg:x}"] {
                assert_eq!(tree.expand(format), b"", "invalid or unavailable scope {format:?}");
            }
        }
    }

    mod object_loops {
        use super::*;
        use crate::format::test_support::tree;
        use crate::mux::session::fixtures::register_session;
        use crate::mux::window::test_support::pane;

        /// Given names unlike index order, when sorted, then neighbours and the active template use that order.
        #[test]
        fn window_neighbours_follow_sorted_order_without_wrapping() {
            let core = crate::app::core::test_support::shared_core();
            let session_key = register_session(&core, 0, b"windows", 0);
            for (index, name) in [(3, b"zeta".as_slice()), (7, b"alpha"), (9, b"middle")] {
                let pane_key = pane(&core, crate::geometry::Size::default());
                let window_key = core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane(pane_key)
                        .unwrap();
                    let window_key = pane
                        .window_key()
                        .unwrap();
                    let window = registry
                        .window_mut(window_key)
                        .unwrap();
                    let _ = window.rename(BString::from(name));
                    window_key
                });
                let window_link = core
                    .sessions()
                    .attach(session_key, window_key, index)
                    .unwrap();
                if index == 9 {
                    core.with_registry_mut(|registry| {
                        registry
                            .session_mut(session_key)
                            .unwrap()
                            .set_current_key(Some(window_link))
                    });
                }
            }
            let mut tree = tree(&core);
            tree.defaults_by_key(None, Some(session_key), None, None);
            assert_eq!(
                tree.expand(
                    concat!(
                        "#{W/n:#{window_index}:#{prev_window_index}:#{next_window_index}:",
                        "#{window_after_active}#{window_before_active};,A#{window_index};}"
                    )
                    .as_bytes()
                ),
                b"7::9:01;A9;3:9::10;"
            );
            assert_eq!(
                tree.expand(
                    concat!(
                        "#{W/nr:#{window_index}:#{prev_window_index}:#{next_window_index}:",
                        "#{window_after_active}#{window_before_active};,A#{window_index};}"
                    )
                    .as_bytes()
                ),
                b"3::9:01;A9;7:9::10;"
            );
        }

        /// Given tied tiled panes and one floating pane, when Z-sorted, then tiled ties stay stable both ways.
        #[test]
        fn pane_z_order_preserves_tiled_ties_and_the_respawn_boundary() {
            let core = crate::app::core::test_support::shared_core();
            let first_pane = pane(&core, crate::geometry::Size::default());
            let extra_panes = [1, 2, 3].map(|index| (index, pane(&core, crate::geometry::Size::default())));
            let window_key = core.with_registry_mut(|registry| {
                let pane = registry
                    .pane(first_pane)
                    .unwrap();
                let window_key = pane
                    .window_key()
                    .unwrap();
                for (index, pane_key) in extra_panes {
                    let pane = registry
                        .pane(pane_key)
                        .unwrap();
                    let original_window_key = pane
                        .window_key()
                        .unwrap();
                    let original_window = registry
                        .window_mut(original_window_key)
                        .unwrap();
                    original_window.remove_pane_order(pane_key);
                    original_window.set_active_key(None);
                    registry
                        .pane_mut(pane_key)
                        .unwrap()
                        .move_to_window(window_key);

                    let window = registry
                        .window_mut(window_key)
                        .unwrap();
                    let z_index = if index == 3 { 0 } else { index };
                    window.insert_pane_at(index, z_index, pane_key);
                    if index == 3 {
                        let cell = window
                            .layout_mut()
                            .create(None);
                        window
                            .layout_mut()
                            .set_floating(cell, true);
                        registry
                            .pane_mut(pane_key)
                            .unwrap()
                            .set_layout_cell(Some(cell));
                    }
                }
                window_key
            });
            let mut tree = tree(&core);
            tree.defaults_by_key(None, None, None, Some(first_pane));
            assert_eq!(tree.expand(b"#{P/z:#{pane_id}}"), b"%3%0%1%2");
            assert_eq!(tree.expand(b"#{P/zr:#{pane_id}}"), b"%0%1%2%3");
            assert_eq!(tree.expand(b"#{P/i:#{pane_id}}"), b"%0%1%2%3");

            // Respawn removes the retained pane from index order until the others have been destroyed.
            core.with_registry_mut(|registry| {
                assert_eq!(
                    registry
                        .window_mut(window_key)
                        .unwrap()
                        .take_first_pane(),
                    first_pane
                );
            });
            assert_eq!(tree.expand(b"#{P/z:#{pane_id}}"), b"%3%1%2");
            core.with_registry(|registry| {
                let window = registry
                    .window_storage(window_key)
                    .unwrap();
                let second_pane = window.panes()[0];
                assert_eq!(pane_loop_zindex(registry, window, second_pane), 1);
                assert_eq!(crate::mux::window::WindowRegistry::new(registry).pane_zindex(second_pane), Some(2));
            });
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .unwrap()
                    .restore_first_pane(first_pane)
            });
        }
    }

    mod cycle_deadlines {
        use super::*;
        use crate::app::driver::RoleDriver;
        use crate::app::server_client::create_client;
        use crate::ipc::owned::AcceptedConnection;

        /// Given raw cycle frames, when status is expanded repeatedly, then one timer is armed without resetting it.
        #[test]
        fn multiple_frames_arm_one_timer_and_keep_raw_bytes() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(&core, definition);
            let mut driver = RoleDriver::start(owner).unwrap();
            let (socket, _peer) = tokio::net::UnixStream::pair().unwrap();
            let client = create_client(&core, AcceptedConnection::new(socket), &mut driver);
            let owner = DeadlineOwner::Client(client);
            let mut tree =
                FormatTree::new_no_jobs(&core, Some(client), None, FormatTag::None, FormatFlags::STATUS);

            // When / Then
            assert_eq!(tree.expand(b"#{A:\xff}"), b"\xff");
            assert!(!core.is_armed(owner, DeadlineKind::ClientFormatCycle), "one frame scheduled a cycle");
            let output = tree.expand(b"#{A:\xff,two}");
            assert!(output == b"\xff" || output == b"two", "unexpected frame {output:?}");
            assert!(
                core.is_armed(owner, DeadlineKind::ClientFormatCycle),
                "multiple frames did not arm a cycle"
            );
            let revision = core.deadline_revision_cutoff();
            tree.expand(b"#{A:\xff,two}");
            assert_eq!(core.deadline_revision_cutoff(), revision, "expanding again reset the timer");
        }
    }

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
                assert_eq!(keys, expected, "order={:?}, reversed={reversed}", order.name());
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
