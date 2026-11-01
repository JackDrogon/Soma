//! `Hooks`: hook entry points and option selection over live event inputs (tmux `hooks.c`).
//!
//! Commands are snapshotted before option borrows end, then parsed for immediate server admission
//! with recursive hook firing disabled; monitored hooks (`set-hook -B`) register through `add_monitor`.

use std::cell::Cell as ValueCell;
use std::rc::Rc;

use bstr::BString;
use soma_config::option_monitor::OptionMonitor;
use soma_config::options;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_entry::OptionEntry;
use soma_config::options::option_owner::OptionOwner;
use soma_config::options::option_store::OptionStore;
use soma_config::options::schema::{OptionFlags, OptionScope};
use soma_format::format_tree::{FormatContext, FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::error::{Error, Message, Result};
use soma_kernel::model_key::{ClientKey, SessionKey};
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::target::ResolvedTarget;
use soma_language::cmd_list::CmdList;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_mux::target_navigator::SessionChoice;
use soma_parser::context::{BuildReply, BuildStep, Builder, Context as ParseContext};
use soma_parser::grammar::{GrammarState, GrammarStep, Parser};
use soma_parser::lexer::Source;
use soma_parser::parse_tree::ParseTree;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log_debug;
use soma_platform::text_diagnostics::LoggedCharacterTable;
use soma_queue::queue_owner::QueueOwner;
use soma_queue::queue_state::{QueueState, QueueStateFlags};
use soma_text::c_string::c_string_bytes;

use super::hook_monitor_state::{HookMonitorState, release_hook_monitor};
use super::hook_options::HookOptionTarget;
use crate::event_registry::SinkKind;
use crate::events::Events;
use crate::events_borrow::EventsBorrow;
use crate::monitor::monitor_ref::MonitorRef;
use crate::monitor::monitor_set::MonitorSet;
use crate::monitor::subscription::{MonitorNotifyFlags, MonitorTargetKind};
use crate::payload::notification::Notification;

/// Hook option selection over live event inputs; collected actions outlive every store borrow.
#[derive(Clone, Copy)]
pub struct Hooks<'a> {
    core: EventsBorrow<'a>,
}

/// One hook invocation's live inputs and name with an owned target snapshot.
/// Mirrors `struct hooks_data`; option borrows never survive into parsing or queue insertion.
struct HookData<'a> {
    core: EventsBorrow<'a>,
    name: &'a [u8],
    target: ResolvedTarget,
    client: Option<ClientKey>,
    expand: bool,
}

/// A hook entry borrowed only while its commands are snapshotted, never during execution.
struct HookActions<'a> {
    option: &'a mut OptionEntry,
}

/// Raw bytes are a deferred action, not a failure; parse them after the option borrow ends.
enum HookAction {
    Command(Rc<CmdList>),
    Unparsed(BString),
}

/// Prepared insertion and report sequence from one `hooks_insert()` call.
pub struct HookInvocation {
    /// Queue item after which commands are inserted; `None` appends to the global queue.
    pub anchor: Option<QueueItemId>,
    /// Shared target and format state for inserted commands, with recursive hooks disabled.
    pub state: Rc<QueueState>,
    /// Command insertions and parse-error reports in hook-option order.
    pub steps: Vec<HookStep>,
}

/// One ordered `hooks_insert()` effect; parsing has already finished at the hook origin.
pub enum HookStep {
    /// Admits a parsed command list after the current insertion anchor.
    Insert(Rc<CmdList>),
    /// Reports a parse failure using the current anchor's client and command provenance.
    Report(Error),
}

/// Borrowed subscription metadata consumed by `hooks_monitor_add()`'s registration path.
/// The option-owned monitor copies the format; `id` is -1 for session and all-target subscriptions.
pub struct HookMonitorSpec<'a> {
    /// Hook option name whose existing monitor lease will be replaced.
    pub name: &'a [u8],
    /// Selects session, individual pane/window, or all-target format expansion.
    pub kind: MonitorTargetKind,
    /// Public pane/window ID, or -1 for session and all-target scopes.
    pub id: i32,
    /// Raw format bytes copied into the monitor for repeated change detection.
    pub format: &'a [u8],
    /// Controls first-observation reports and suppression of false format values.
    pub flags: MonitorNotifyFlags,
}

impl<'a> Hooks<'a> {
    /// Borrows live event inputs for hook selection without sampling them.
    pub fn new(core: EventsBorrow<'a>) -> Self {
        Self {
            core,
        }
    }

    /// Port of `hooks_run()`: prepares the NUL-bounded named hook after a live queue item.
    /// Copies its target and client, uses no-job formats and disables recursive hooks in the inserted state.
    /// Missing hooks do nothing; parsing ends here and the caller immediately executes the returned steps.
    pub fn run(&self, item_id: QueueItemId, name: &[u8]) -> Option<HookInvocation> {
        let core = self.core;
        let (hook_target, client) = core
            .queue()
            .with_item(item_id, |item| (item.target(), item.client()));
        let data = HookData {
            core,
            name: c_string_bytes(name),
            target: hook_target,
            client,
            expand: false,
        };
        let mut formats =
            FormatTree::new_no_jobs(core.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS);
        let tree = &mut *formats;
        tree.add(b"hook", |message| message.bytes(data.name));
        tree.log_debug(b"hooks_run");
        data.insert(Some(item_id), tree, None)
    }

    /// Port of `hooks_insert_event()`: builds hook-prefixed formats and the payload target before insertion.
    /// A supplied `NO_HOOKS` item suppresses insertion; payload and target keys must belong to this root.
    /// Formats disable shell jobs, and selected monitor stores control whether command bytes are expanded.
    pub(super) fn insert_event(
        &self,
        item: Option<QueueItemId>,
        notification: &Notification,
        selected: Option<HookOptionTarget>,
        expand: bool,
    ) -> Option<HookInvocation> {
        let core = self.core;
        if item.is_some_and(|item| {
            core.queue()
                .with_item(item, |item| {
                    item.state()
                        .flags()
                        .contains(QueueStateFlags::NO_HOOKS)
                })
        }) {
            return None;
        }
        let payload = notification.data();
        let client_key = payload.client_key(b"client");
        let context = if item.is_some() {
            FormatContext::Jobs
        } else {
            FormatContext::NoJobs
        };
        let mut formats = FormatTree::new_for_keys(
            core.formats(),
            context,
            client_key,
            item,
            FormatTag::None,
            FormatFlags::NO_JOBS,
        );
        payload.add_formats(core, &mut formats, b"hook_");
        let name = notification.name();
        formats.add(b"hook", |message| message.bytes(name));
        formats.log_debug(b"hooks_insert_event");
        let mut target = ResolvedTarget::ZEROED;
        payload.get_target(core.mux(), &mut target);
        let data = HookData {
            core,
            name,
            target,
            client: client_key,
            expand,
        };
        data.insert(item, &mut formats, selected)
    }

    /// Implements `hooks_insert()`'s option selection: exact monitor store or session, pane, then window.
    /// Returns `None` only when no selected entry exists; an empty action list still counts as a fire.
    /// Snapshots commands and raw bytes before releasing every option and registry borrow.
    fn collect_selected_hook_actions(
        &self,
        data: &HookData<'_>,
        target: &ResolvedTarget,
        selected: Option<HookOptionTarget>,
    ) -> Option<Vec<HookAction>> {
        if let Some(selected) = selected {
            return self.with_monitor_options(target, selected, |options| {
                let mut actions = HookActions::from_store(options, data.name)?;
                let core = self.core;
                let current_time = core
                    .turn_clock()
                    .now();
                Some(
                    actions.collect(
                        core.formats()
                            .characters(),
                        current_time,
                        data.name,
                        data.expand,
                    ),
                )
            });
        }

        let session_owner = self
            .core
            .mux()
            .with_registry(|registry| {
                let session = registry.session(target.session?)?;
                Some(session.option_owner())
            });
        let mut actions = if let Some(owner) = session_owner {
            self.collect_hook_actions_from(owner, data)
        } else {
            self.collect_hook_actions_from(OptionOwner::GlobalSession, data)
        };
        let pane_owner = self
            .core
            .mux()
            .with_registry(|registry| {
                let pane = registry.pane(target.pane?)?;
                Some(OptionOwner::Pane(pane.model_key()))
            });
        if actions.is_none()
            && let Some(owner) = pane_owner
        {
            actions = self.collect_hook_actions_from(owner, data);
        }
        let window_owner = self
            .core
            .mux()
            .with_registry(|registry| {
                let winlink = registry.winlink(target.winlink?)?;
                Some(OptionOwner::Window(winlink.window_key()?))
            });
        if actions.is_none()
            && let Some(owner) = window_owner
        {
            actions = self.collect_hook_actions_from(owner, data);
        }
        actions
    }

    /// Records a hook fire and snapshots its inherited actions while borrowing the owner's entry.
    /// Returns `None` when the hook is absent; parsing and command execution occur after this borrow ends.
    fn collect_hook_actions_from(&self, owner: OptionOwner, data: &HookData<'_>) -> Option<Vec<HookAction>> {
        self.core
            .formats()
            .options(owner)
            .with_entry_mut(data.name, |option| {
                let mut actions = HookActions::new(option?);
                let core = self.core;
                let current_time = core
                    .turn_clock()
                    .now();
                Some(
                    actions.collect(
                        core.formats()
                            .characters(),
                        current_time,
                        data.name,
                        data.expand,
                    ),
                )
            })
    }

    /// Port of `hooks_monitor_add()`: replaces a hook monitor in the selected global or live local store.
    /// Releases the previous lease after the store borrow ends, before registering the new set and sink.
    /// Installs the option lease before subscribing and arming checks; callbacks carry only generation keys.
    pub fn add_monitor(
        &self,
        spec: HookMonitorSpec<'_>,
        target: ResolvedTarget,
        session: Option<SessionKey>,
        scope: OptionScope,
        global: bool,
    ) {
        let option_target = if global {
            HookOptionTarget::Global(scope)
        } else {
            HookOptionTarget::Local(scope)
        };
        let HookMonitorSpec {
            name,
            kind,
            id,
            format,
            flags,
        } = spec;
        let core = self.core;
        // Step 1: detach the old lease without releasing it inside the option-store borrow.
        let previous_monitor = self.with_monitor_options(&target, option_target, |options| {
            if options
                .get_only(name)
                .is_none()
            {
                options.set_string(name, b"", false);
            }
            options
                .get_only_mut(name)
                .expect("the hook option exists")
                .take_monitor()
        });
        if let Some(previous) = previous_monitor {
            release_hook_monitor(core, previous);
        }
        // Step 2: issue the registration identity before installing its non-owning callbacks.
        let registration = core
            .hook_monitors()
            .insert(HookMonitorState::new(
                option_target,
                ValueCell::new(None),
                ValueCell::new(None),
                target,
                kind,
                id,
                c_string_bytes(format).into(),
            ));
        let key = MonitorSet::for_session(
            soma_mux::session::sessions::Sessions::new(core.mux()),
            core.monitors()
                .monitors(),
            core.mux()
                .deadlines(),
            session,
            registration,
        );
        let sink = Events::new(core.dispatch()).add_sink(name, SinkKind::HookMonitor(registration));
        {
            let monitor = core
                .hook_monitors()
                .get(registration)
                .expect("new hook monitor is registered");
            monitor.set_monitor(Some(key));
            monitor.set_sink(Some(sink));
        }
        // Step 3: publish the sole option lease before subscribing can fire an initial notification.
        self.with_monitor_options(&target, option_target, |options| {
            options
                .get_only_mut(name)
                .expect("registration preparation created the hook option")
                .set_monitor(OptionMonitor::new(registration));
        });
        MonitorRef::new(core.monitors(), key).subscribe(name, kind, id, format, flags);
    }

    /// Borrows the exact store selected for a monitor, without inherited option lookup.
    /// Local targets must still be live; the closure must not re-enter the borrowed store or registry.
    fn with_monitor_options<R>(
        &self,
        target: &ResolvedTarget,
        selected: HookOptionTarget,
        use_options: impl FnOnce(&mut OptionStore) -> R,
    ) -> R {
        let core = self.core;
        match selected {
            HookOptionTarget::Global(scope) => {
                let cell = match scope {
                    OptionScope::SERVER => core
                        .mux()
                        .globals()
                        .global_options(),
                    OptionScope::SESSION => core
                        .mux()
                        .globals()
                        .global_session_options(),
                    _ => core
                        .mux()
                        .globals()
                        .global_window_options(),
                };
                let mut options = cell.borrow_mut();
                use_options(options.as_mut())
            }
            HookOptionTarget::Local(scope) => core
                .mux()
                .with_registry_mut(|registry| {
                    let options = match scope {
                        OptionScope::SESSION => target
                            .session
                            .and_then(|key| registry.session_mut(key))
                            .map(|session| session.options_mut()),
                        OptionScope::PANE => target
                            .pane
                            .and_then(|key| registry.pane_mut(key))
                            .map(|pane| pane.options_mut()),
                        _ => target
                            .window
                            .and_then(|key| registry.window_mut(key))
                            .map(|window| window.options_mut()),
                    }
                    .expect("hook monitor target is no longer live");
                    use_options(options)
                }),
        }
    }
}
impl HookData<'_> {
    /// Port of `hooks_insert()`: resolves a usable target, snapshots actions, then parses in order.
    /// The queue state disables recursive hooks; missing hooks do nothing. User-hook parse errors are logged,
    /// Built-in errors become ordered report steps; the caller executes them before selecting the next sink.
    fn insert(
        &self,
        item: Option<QueueItemId>,
        formats: &mut FormatTree<'_>,
        selected: Option<HookOptionTarget>,
    ) -> Option<HookInvocation> {
        log_debug!("hooks_insert: inserting hook {}", LogBytes::new(self.name));
        // Step 1: choose a live invocation target before reading its hook options.
        let empty_target = self
            .target
            .session
            .is_none()
            && self
                .target
                .winlink
                .is_none()
            && self
                .target
                .window
                .is_none()
            && self
                .target
                .pane
                .is_none();
        let target = if empty_target
            || !self
                .core
                .mux()
                .with_registry(|registry| registry.target_is_live(&self.target))
        {
            self.core
                .mux()
                .with_registry(|registry| {
                    registry
                        .targets()
                        .default_target(SessionChoice::MostRecent)
                })
                .unwrap_or(ResolvedTarget {
                    index: None,
                    ..ResolvedTarget::ZEROED
                })
        } else {
            self.target
        };
        // Step 2: snapshot commands and shared queue state before any expansion or parsing can reenter.
        let Some(actions) = Hooks::new(self.core).collect_selected_hook_actions(self, &target, selected) else {
            log_debug!("hooks_insert: hook {} not found", LogBytes::new(self.name));
            return None;
        };
        let state = self.new_state(item, target, formats);
        // Step 3: finish parsing at this sink, preserving insertion and report order for its executor.
        let mut steps = Vec::with_capacity(actions.len());
        for action in actions {
            let command = match action {
                HookAction::Command(command) => Ok(command),
                HookAction::Unparsed(value) => self.parse_command(&target, formats, &value),
            };
            match command {
                Ok(command) => steps.push(HookStep::Insert(command)),
                Err(error)
                    if self
                        .name
                        .first()
                        == Some(&b'@') =>
                {
                    log_debug!(
                        "hooks_insert: can't parse hook {}: {}",
                        LogBytes::new(self.name),
                        LogBytes::new(&error.message()),
                    );
                }
                Err(error) => steps.push(HookStep::Report(error)),
            }
        }
        Some(HookInvocation {
            anchor: item,
            state,
            steps,
        })
    }

    /// Copies `hooks_insert()`'s event and validated target into one recursion-disabled state.
    fn new_state(
        &self,
        item: Option<QueueItemId>,
        target: ResolvedTarget,
        formats: &FormatTree<'_>,
    ) -> Rc<QueueState> {
        let core = self.core;
        let event = item.map(|item| {
            core.queue()
                .with_item(item, |item| {
                    item.state()
                        .event()
                        .clone()
                })
        });
        let state = Rc::new(
            core.mux()
                .with_registry(|registry| {
                    let current = registry
                        .target_is_live(&target)
                        .then_some(target);
                    QueueState::new(current, event.as_ref(), QueueStateFlags::NO_HOOKS)
                }),
        );
        let entries = formats
            .resolved_entries()
            .map(|(key, value)| (key.clone(), value.clone()));
        state.add_format_entries(entries);
        state
    }

    /// Port of `hooks_parse()`: optionally expands raw hook bytes against the target before parsing.
    /// Called after option borrows end; returns parser errors without reporting or queueing commands.
    fn parse_command(
        &self,
        target: &ResolvedTarget,
        formats: &FormatTree<'_>,
        value: &[u8],
    ) -> Result<Rc<CmdList>> {
        if !self.expand {
            return HookParser::new(self.core).compile(value);
        }
        let core = self.core;
        // The expansion client is a target, not the job-cache owner, when no queue item is supplied.
        let mut tree = FormatTree::new(core.formats(), None, None, FormatTag::None, FormatFlags::empty());
        tree.defaults_by_key(self.client, target.session, target.winlink, target.pane);
        tree.merge(formats);
        let expanded = tree.expand(value);
        HookParser::new(core).compile(&expanded)
    }
}

/// Synchronous hook admission; all grammar, alias guards and grouping remain in the parser.
struct HookParser<'a> {
    core: EventsBorrow<'a>,
    state: ParseContext<'a>,
}

impl<'a> HookParser<'a> {
    /// Hooks previously used default parse input: one group, no source/item/client and no verbose output.
    fn new(core: EventsBorrow<'a>) -> Self {
        Self {
            core,
            state: ParseContext::new(
                core.mux()
                    .globals()
                    .global_environment(),
                core.mux()
                    .widths(),
                core.queue()
                    .list_groups(),
                CmdParseFlags::ONE_GROUP,
                None,
                0,
                false,
            ),
        }
    }

    /// Completes every suspension before returning to the current hook action or the next event sink.
    fn compile(mut self, bytes: &[u8]) -> Result<Rc<CmdList>> {
        let bytes = c_string_bytes(bytes);
        if bytes.is_empty() {
            return Ok(Rc::new(CmdList::new(
                self.state
                    .groups(),
                self.state
                    .widths(),
            )));
        }
        let tree = self.parse_tree(bytes)?;
        let mut builder = Builder::new(&self.state, tree);
        let mut reply = BuildReply::Start;
        loop {
            reply = match builder.step(&mut self.state, reply) {
                BuildStep::NeedAlias(name) => BuildReply::Alias(self.parse_alias(&name)),
                // No queue item or VERBOSE flag is admitted by hooks, as with the old default parse input.
                BuildStep::EmitDiagnostic(_) => unreachable!("hook parsing does not enable verbose diagnostics"),
                BuildStep::Done(result) => return result,
            };
        }
    }

    /// Ends the live alias lookup borrow before grammar can change the environment or expand a condition.
    fn parse_alias(&mut self, name: &[u8]) -> Result<Option<ParseTree>> {
        let aliases = {
            let globals = self
                .core
                .mux()
                .globals();
            globals
                .global_options()
                .borrow()
                .array_items(b"command-alias")
        };
        let Some(alias) = options::option_store::command_alias(aliases, name) else {
            return Ok(None);
        };
        log_debug!(
            "cmd_parse_expand_alias: {} alias {} = {}",
            self.state
                .line(),
            LogBytes::new(name),
            LogBytes::new(&alias)
        );
        self.parse_tree(&alias)
            .map(Some)
    }

    /// Answers conditions at their token boundary with the old default-input format context.
    fn parse_tree(&mut self, bytes: &[u8]) -> Result<ParseTree> {
        let Source::Buffer(source) = Source::buffer(bytes) else {
            unreachable!("hook and alias inputs are buffers");
        };
        let mut parser = Parser::new(source, &self.state);
        let mut grammar = GrammarState::new(&parser);
        let mut reply = None;
        loop {
            match parser.step(&mut grammar, reply.take()) {
                GrammarStep::NeedFormat(bytes) => {
                    let target = self
                        .core
                        .mux()
                        .with_registry(|registry| {
                            registry
                                .targets()
                                .default_target(SessionChoice::MostRecent)
                        })
                        .unwrap_or(ResolvedTarget::EMPTY);
                    let mut tree = FormatTree::new_no_jobs(
                        self.core
                            .formats(),
                        None,
                        None,
                        FormatTag::None,
                        FormatFlags::NO_JOBS,
                    );
                    tree.defaults(None, target.session, target.winlink, target.pane);
                    reply = Some(format_true(&tree.expand(&bytes)));
                }
                GrammarStep::Done(result) => {
                    self.state
                        .set_line(parser.line());
                    return result;
                }
            }
        }
    }
}

impl<'a> HookActions<'a> {
    /// Borrows the entry whose firing counter and commands belong to this hook.
    fn new(option: &'a mut OptionEntry) -> Self {
        Self {
            option,
        }
    }

    /// Selects a hook defined in this store, without walking parent stores.
    fn from_store(options: &'a mut OptionStore, name: &[u8]) -> Option<Self> {
        Some(Self::new(options.get_only_mut(name)?))
    }

    /// Records one fire and snapshots actions in option-array order.
    /// The live character table is borrowed, not snapshotted; user-hook rendering follows the statistic update.
    fn collect(
        &mut self,
        characters: &LoggedCharacterTable,
        current_time: i64,
        name: &[u8],
        expand: bool,
    ) -> Vec<HookAction> {
        self.option
            .hook_fired(current_time);
        if name.first() == Some(&b'@') {
            return vec![HookAction::Unparsed(
                self.option
                    .to_bytes(characters, None, false),
            )];
        }

        let mut actions = Vec::with_capacity(
            self.option
                .array_items()
                .count(),
        );
        for item in self
            .option
            .array_items()
        {
            if expand {
                actions.push(HookAction::Unparsed(item.string()));
            } else if let Some(command) = item.command() {
                actions.push(HookAction::Command(command));
            }
        }
        actions
    }
}

/// Port of `hooks_event_cb()`: routes ordinary notifications to their queue origin or the global hook queue.
/// Ignores monitor-tagged payloads and honors the running item's recursion guard when no origin is supplied.
/// Dispatch holds no registry borrow; hook insertion may borrow options and report parsing failures.
pub fn hooks_event(core: EventsBorrow<'_>, notification: &Notification) -> Option<HookInvocation> {
    let payload = notification.data();
    if payload
        .hook_monitor()
        .is_some()
    {
        return None;
    }
    if let Some(item) = payload.queue_item() {
        return Hooks::new(core).insert_event(Some(item), notification, None, false);
    }
    let item = core
        .queue()
        .running(QueueOwner::Global);
    if item.is_some_and(|item| {
        core.queue()
            .with_item(item, |item| {
                item.state()
                    .flags()
                    .contains(QueueStateFlags::NO_HOOKS)
            })
    }) {
        return None;
    }
    Hooks::new(core).insert_event(None, notification, None, false)
}
/// Port of `hooks_valid_event_name()`: accepts custom `@` events or exact schema hook names before the first NUL.
/// Performs no registration or dispatch; unknown names and non-hook options return `false`.
pub fn hooks_valid_event_name(name: &[u8]) -> bool {
    let name = c_string_bytes(name);
    if name.first() == Some(&b'@') {
        return true;
    }
    OptionDef::find(name).is_some_and(|definition| {
        definition
            .flags
            .contains(OptionFlags::HOOK)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{FormatFlags, FormatTag, FormatTree, Hooks};
    use crate::payload::notification_data::NotificationData;
    use crate::test_fixtures::EventsFixture;

    /// Hook selection must validate the invocation target before consulting its local options.
    #[test]
    fn invocation_target_is_validated_before_option_selection() {
        use soma_language::cmd_list::CmdListPrint;
        use soma_mux::session::session::SessionTime;
        use soma_mux::session::sessions::Sessions;

        use super::{HookData, HookStep, ResolvedTarget};
        use crate::test_fixtures::install_non_command_defaults;

        let fixture = EventsFixture::new();
        let events = fixture.borrow();
        let mux = events.mux();
        install_non_command_defaults(mux.globals());
        let saved = fixture.session(b"saved");
        let link = fixture.link_window(saved, 0, b"saved-window");
        let target = mux.with_registry(|models| {
            models
                .targets()
                .winlink_target(link)
        });
        let recent = fixture.session(b"recent");
        fixture.link_window(recent, 0, b"recent-window");
        let sessions = Sessions::new(mux);
        sessions.update_activity(saved, Some(SessionTime::from_second(1).unwrap()));
        sessions.update_activity(recent, Some(SessionTime::from_second(2_000_000_000).unwrap()));
        for (session, command) in
            [(saved, b"set-buffer -b selected saved".as_slice()), (recent, b"set-buffer -b selected recent")]
        {
            mux.with_registry_mut(|models| {
                models
                    .session_mut(session)
                    .unwrap()
                    .options_mut()
                    .set_string(b"@target", command, false);
            });
        }
        for (invocation, expected) in [
            (target, b"saved".as_slice()),
            (ResolvedTarget::EMPTY, b"recent"),
            (
                ResolvedTarget {
                    session: target.session,
                    ..ResolvedTarget::EMPTY
                },
                b"recent",
            ),
        ] {
            let data = HookData {
                core: events,
                name: b"@target",
                target: invocation,
                client: None,
                expand: false,
            };
            let mut formats =
                FormatTree::new_no_jobs(events.formats(), None, None, FormatTag::None, FormatFlags::NO_JOBS);
            let invocation = data
                .insert(None, &mut formats, None)
                .unwrap();
            let [HookStep::Insert(list)] = invocation
                .steps
                .as_slice()
            else {
                panic!("selected hook must produce exactly one command");
            };
            assert_eq!(
                list.print(CmdListPrint::empty()),
                [b"set-buffer -b selected ".as_slice(), expected].concat()
            );
            assert_eq!(
                list.commands()[0]
                    .args()
                    .string(0)
                    .unwrap(),
                expected
            );
        }
    }

    pub(crate) mod queue_witnesses {
        use soma_kernel::client_flags::ClientFlags;

        use super::*;
        use crate::events_borrow::EventsBorrow;

        pub(crate) mod selection_and_origins {
            use soma_client::client_view::ClientView;
            use soma_config::options::option_def::OptionDef;
            use soma_config::options::schema::OptionScope;
            use soma_kernel::target::ResolvedTarget;

            use super::*;
            use crate::hooks::hook_options::HookOptionTarget;
            use crate::hooks::hooks::{HookAction, HookData};

            fn selected_raw(
                events: EventsBorrow<'_>,
                target: ResolvedTarget,
                selected: Option<HookOptionTarget>,
            ) -> Option<bstr::BString> {
                let data = HookData {
                    core: events,
                    name: b"@selection",
                    target,
                    client: None,
                    expand: false,
                };
                let actions = Hooks::new(events).collect_selected_hook_actions(&data, &target, selected)?;
                let [HookAction::Unparsed(value)] = actions.as_slice() else {
                    panic!("one raw user hook expected");
                };
                Some(value.clone())
            }

            /// C selects session inheritance before pane/window and uses only the explicitly selected store (hooks.c:124-146).
            #[test]
            fn session_inheritance_precedes_pane_window_and_exact_monitor_store() {
                use soma_runtime::runtime_startup;

                use crate::test_fixtures::install_non_command_defaults;
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = EventsFixture::new();
                install_non_command_defaults(
                    fixture
                        .borrow()
                        .mux()
                        .globals(),
                );
                let session = fixture.session(b"hook-order");
                fixture.link_window(session, 0, b"hook-window");
                let client = fixture.client(b"control-ordering");
                fixture
                    .borrow()
                    .clients()
                    .with_registry_and_clients_mut(|models, clients| {
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        client.set_session(models.session(session));
                        client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let target = ClientView::new(
                    fixture
                        .borrow()
                        .clients(),
                    client,
                )
                .notification_target();
                let hooks = Hooks::new(fixture.borrow());
                let scopes = [
                    HookOptionTarget::Local(OptionScope::SESSION),
                    HookOptionTarget::Global(OptionScope::SESSION),
                    HookOptionTarget::Local(OptionScope::PANE),
                    HookOptionTarget::Local(OptionScope::WINDOW),
                    HookOptionTarget::Global(OptionScope::WINDOW),
                ];
                for (store, value) in scopes
                    .into_iter()
                    .zip([b"session".as_slice(), b"global-session", b"pane", b"window", b"global-window"])
                {
                    hooks.with_monitor_options(&target, store, |options| {
                        options.set_string(b"@selection", value, false);
                    });
                }
                assert_eq!(selected_raw(fixture.borrow(), target, Some(scopes[2])), Some(b"pane".into()));
                for (index, (store, expected)) in scopes
                    .into_iter()
                    .zip([b"session".as_slice(), b"global-session", b"pane", b"window", b"global-window"])
                    .enumerate()
                {
                    assert_eq!(
                        selected_raw(fixture.borrow(), target, None)
                            .as_ref()
                            .map(|value| value.as_slice()),
                        Some(expected)
                    );
                    hooks.with_monitor_options(&target, store, |options| {
                        assert_eq!(
                            options
                                .get_only(b"@selection")
                                .unwrap()
                                .fire_count(),
                            if index == 2 || index == 3 { 2 } else { 1 }
                        );
                        options.remove(b"@selection");
                    });
                    if index == 2 {
                        assert_eq!(
                            selected_raw(fixture.borrow(), target, Some(store)),
                            None,
                            "an exact store must not inherit the window hook"
                        );
                        let no_pane = ResolvedTarget {
                            pane: None,
                            ..target
                        };
                        assert_eq!(selected_raw(fixture.borrow(), no_pane, None), Some(b"window".into()));
                    }
                }
                assert_eq!(selected_raw(fixture.borrow(), target, None), None);
            }

            /// C counts an existing empty hook as fired without falling back to a lower-priority option (hooks.c:142-146,170-193).
            #[test]
            fn empty_session_hook_counts_a_fire_without_window_fallback() {
                use soma_runtime::runtime_startup;

                use crate::test_fixtures::install_non_command_defaults;
                let runtime = runtime_startup::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let fixture = EventsFixture::new();
                install_non_command_defaults(
                    fixture
                        .borrow()
                        .mux()
                        .globals(),
                );
                let session = fixture.session(b"hook-order");
                fixture.link_window(session, 0, b"hook-window");
                let client = fixture.client(b"control-ordering");
                fixture
                    .borrow()
                    .clients()
                    .with_registry_and_clients_mut(|models, clients| {
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        client.set_session(models.session(session));
                        client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                let target = ClientView::new(
                    fixture
                        .borrow()
                        .clients(),
                    client,
                )
                .notification_target();
                let hooks = Hooks::new(fixture.borrow());
                let definition = OptionDef::find(b"alert-bell").unwrap();
                for store in [
                    HookOptionTarget::Global(OptionScope::SESSION),
                    HookOptionTarget::Local(OptionScope::WINDOW),
                ] {
                    hooks.with_monitor_options(&target, store, |options| {
                        options.entry_or_insert(definition);
                    });
                }
                let data = HookData {
                    core: fixture.borrow(),
                    name: b"alert-bell",
                    target,
                    client: None,
                    expand: false,
                };
                let actions = hooks
                    .collect_selected_hook_actions(&data, &target, None)
                    .unwrap();
                assert!(actions.is_empty());
                hooks.with_monitor_options(&target, HookOptionTarget::Global(OptionScope::SESSION), |options| {
                    assert_eq!(
                        options
                            .get_only(b"alert-bell")
                            .unwrap()
                            .fire_count(),
                        1
                    );
                });
                hooks.with_monitor_options(&target, HookOptionTarget::Local(OptionScope::WINDOW), |options| {
                    assert_eq!(
                        options
                            .get_only(b"alert-bell")
                            .unwrap()
                            .fire_count(),
                        0
                    );
                });
            }
        }
    }

    mod hook_actions {
        use std::rc::Rc;

        use soma_config::options::option_def::OptionDef;

        use super::super::{HookAction, HookActions, OptionStore};
        use super::EventsFixture;

        mod array_order {
            use soma_language::cmd_list::CmdListPrint;

            use super::{EventsFixture, HookAction, HookActions, OptionDef, OptionStore, Rc};
            use crate::test_fixtures::command_list;

            /// Given sparse hook entries inserted out of order, when collected,
            /// then command lists are shared in array order and survive replacement.
            #[test]
            fn commands_share_lists_in_array_order_after_replacement() {
                // Given
                let fixture = EventsFixture::new();
                let events = fixture.borrow();
                let queue = events.queue();
                let mux = events.mux();
                let mut options = OptionStore::new(None);
                let definition = OptionDef::find(b"alert-bell").unwrap();
                let option = options.entry_or_insert(definition);
                option
                    .array_set_command(
                        b"2",
                        command_list(queue.list_groups(), mux.widths(), &[b"display-message", b"second"]),
                    )
                    .unwrap();
                option
                    .array_set_command(
                        b"0",
                        command_list(queue.list_groups(), mux.widths(), &[b"display-message", b"first"]),
                    )
                    .unwrap();
                let first_item = option
                    .array_item(b"0")
                    .unwrap();
                let first = first_item
                    .command()
                    .unwrap();
                let second_item = option
                    .array_item(b"2")
                    .unwrap();
                let second = second_item
                    .command()
                    .unwrap();

                // When
                let current_time = 123;
                let actions = HookActions::new(option).collect(
                    events
                        .formats()
                        .characters(),
                    current_time,
                    b"alert-bell",
                    false,
                );
                option
                    .array_set_command(
                        b"0",
                        command_list(queue.list_groups(), mux.widths(), &[b"display-message", b"replaced"]),
                    )
                    .unwrap();

                // Then
                assert_eq!(actions.len(), 2);
                let HookAction::Command(first_action) = &actions[0] else {
                    panic!("first hook was not parsed")
                };
                let HookAction::Command(second_action) = &actions[1] else {
                    panic!("second hook was not parsed")
                };
                assert!(Rc::ptr_eq(first_action, &first), "first command was copied");
                assert!(Rc::ptr_eq(second_action, &second), "second command was copied");
                assert_eq!(option.fire_count(), 1);
                assert_eq!(option.fire_time(), current_time);
                assert_eq!(first_action.print(CmdListPrint::empty()), b"display-message first");
            }
        }

        mod raw_user_hooks {
            use super::{EventsFixture, HookAction, HookActions, OptionStore};

            /// Given non-UTF-8 user hook bytes, when collected, then they remain raw
            /// and increment the hook's fire counter once.
            #[test]
            fn user_hook_keeps_raw_bytes_and_marks_one_fire() {
                // Given
                let fixture = EventsFixture::new();
                let mut options = OptionStore::new(None);
                let option = options.set_string(b"@raw-hook", b"display-message \xff", false);

                // When
                let current_time = 456;
                let actions = HookActions::new(option).collect(
                    fixture
                        .borrow()
                        .formats()
                        .characters(),
                    current_time,
                    b"@raw-hook",
                    false,
                );

                // Then
                assert_eq!(actions.len(), 1);
                let HookAction::Unparsed(value) = &actions[0] else {
                    panic!("user hooks are collected as raw command bytes")
                };
                assert_eq!(value.as_slice(), b"display-message \xff");
                assert_eq!(option.fire_count(), 1);
                assert_eq!(option.fire_time(), current_time);
            }
        }
    }

    mod argument_formats {
        use super::{EventsFixture, FormatFlags, FormatTag, FormatTree, NotificationData};

        /// Given a no-job hook format, when expanded, then shell jobs stay empty and raw values survive.
        #[test]
        fn no_job_formats_do_not_expand_shell_jobs() {
            // Given
            let fixture = EventsFixture::new();
            let mut formats = FormatTree::new_no_jobs(
                fixture
                    .borrow()
                    .formats(),
                None,
                None,
                FormatTag::None,
                FormatFlags::NO_JOBS,
            );
            formats.add(b"hook_value", |out| out.bytes(b"raw-\xff"));

            // When
            let expanded = formats.expand(b"#(printf unexpected)|#{hook_value}");

            // Then
            assert_eq!(expanded, b"|raw-\xff");
        }

        /// Given public and internal payload items, when a hook argument expands,
        /// then the public prefix preserves raw bytes and empty values only.
        #[test]
        fn hook_arguments_keep_raw_bytes_and_hide_internal_values() {
            // Given
            let fixture = EventsFixture::new();
            let mut payload = NotificationData::new();
            payload.set(b"value", b"raw-\xff");
            payload.set(b"last", b"");
            payload.set_int(b"window_index", 7);
            payload.set(b"_private", b"hidden");
            let mut formats = FormatTree::new_no_jobs(
                fixture
                    .borrow()
                    .formats(),
                None,
                None,
                FormatTag::None,
                FormatFlags::NO_JOBS,
            );
            payload.add_formats(fixture.borrow(), &mut formats, b"hook_");
            formats.add(b"hook", |out| out.bytes(b"@argument-test"));

            // When
            let arguments =
                formats.expand(b"#{hook}|#{hook_value}|#{hook_last}|#{hook_window_index}|#{hook__private}");

            // Then
            assert_eq!(arguments, b"@argument-test|raw-\xff||7|", "{arguments:?}");
        }
    }
}
