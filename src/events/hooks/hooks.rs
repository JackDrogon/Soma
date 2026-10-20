//! `Hooks`: hook entry points and option selection over live event inputs (tmux `hooks.c`).
//!
//! Commands are snapshotted before option borrows end, then parsed for immediate server admission
//! with recursive hook firing disabled; monitored hooks (`set-hook -B`) register through `add_monitor`.

use super::hook_monitor_state::{HookMonitorState, release_hook_monitor};
use super::hook_options::HookOptionTarget;
use crate::config::option_monitor::OptionMonitor;
use crate::config::options::{OptionDef, OptionEntry, OptionFlags, OptionOwner, OptionScope, OptionStore};
use crate::events::monitor::{MonitorNotifyFlags, MonitorRef, MonitorSet, MonitorTargetKind};
use crate::events::payload::Notification;
use crate::events::{Events, EventsBorrow, SinkKind};
use crate::format::{FormatContext, FormatFlags, FormatTag, FormatTree, format_true};
use crate::kernel::error::{Error, Message, Result};
use crate::kernel::model_key::{ClientKey, SessionKey};
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::ResolvedTarget;
use crate::language::{CmdList, CmdParseFlags};
use crate::log_debug;
use crate::mux::SessionChoice;
use crate::parser::context::{BuildReply, BuildStep, Builder, Context as ParseContext};
use crate::parser::grammar::{GrammarState, GrammarStep, Parser};
use crate::parser::lexer::Source;
use crate::parser::parse_tree::ParseTree;
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::LoggedCharacterTable;
use crate::queue::{QueueOwner, QueueState, QueueStateFlags};
use bstr::BString;
use std::cell::Cell as ValueCell;
use std::rc::Rc;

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
    pub anchor: Option<QueueItemId>,
    pub state: Rc<QueueState>,
    pub steps: Vec<HookStep>,
}

/// One ordered `hooks_insert()` effect; parsing has already finished at the hook origin.
pub enum HookStep {
    Insert(Rc<CmdList>),
    Report(Error),
}

/// Borrowed subscription metadata consumed by `hooks_monitor_add()`'s registration path.
/// The option-owned monitor copies the format; `id` is -1 for session and all-target subscriptions.
pub struct HookMonitorSpec<'a> {
    pub name: &'a [u8],
    pub kind: MonitorTargetKind,
    pub id: i32,
    pub format: &'a [u8],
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
        data: &HookData,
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
    fn collect_hook_actions_from(&self, owner: OptionOwner, data: &HookData) -> Option<Vec<HookAction>> {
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
            crate::mux::session::Sessions::new(core.mux()),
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
        formats: &mut FormatTree,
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
        formats: &FormatTree,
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
    fn parse_command(&self, target: &ResolvedTarget, formats: &FormatTree, value: &[u8]) -> Result<Rc<CmdList>> {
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
        let Some(alias) = crate::config::options::command_alias(aliases, name) else {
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
    use super::{Events, FormatFlags, FormatTag, FormatTree, Hooks};
    use crate::config::options::OptionOwner;
    use crate::events::payload::NotificationData;

    mod admission {
        use super::super::HookParser;
        use crate::kernel::error::Message;
        use crate::language::CmdListPrint;

        /// The old hook port used default command parse input, including the alias/condition environment boundary.
        #[test]
        fn hook_driver_matches_default_command_input_for_conditions_aliases_and_errors() {
            for bytes in [
                b"".as_slice(),
                b"display-message before\0not-a-command",
                b"HOOK_SEEN=before\n%if #{==:$HOOK_SEEN,before}\nprobe\n%else\ndisplay-message wrong\n%endif",
                b"%if 0\ndisplay-message skipped\n%elif 1\nprobe\n%endif",
                b"HOOK_SEEN=failed\nif -x {",
                b"%if 1\nnot-a-command\n%endif",
            ] {
                let hook_core = crate::app::core::test_support::test_core();
                let command_core = crate::app::core::test_support::test_core();
                for core in [&hook_core, &command_core] {
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let mut options = globals
                        .global_options()
                        .borrow_mut();
                    let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
                    options
                        .set_default(definition, None)
                        .array_set(b"100", b"probe=display-message $HOOK_SEEN", false)
                        .unwrap();
                }
                let hook = HookParser::new(hook_core.events_borrow()).compile(bytes);
                let old = crate::command::parser::parse(command_core.command_borrow(), bytes, None);
                let printed = |result: crate::kernel::error::Result<std::rc::Rc<crate::language::CmdList>>| {
                    result
                        .map(|list| list.print(CmdListPrint::empty()))
                        .map_err(|error| error.message())
                };
                assert_eq!(printed(hook), printed(old), "input {bytes:?}");
                let hook_globals = hook_core
                    .mux_borrow()
                    .globals();
                let hook_environment = hook_globals
                    .global_environment()
                    .borrow();
                let command_globals = command_core
                    .mux_borrow()
                    .globals();
                let old_environment = command_globals
                    .global_environment()
                    .borrow();
                let hook_seen = hook_environment
                    .find(b"HOOK_SEEN")
                    .map(|entry| entry.value());
                let old_seen = old_environment
                    .find(b"HOOK_SEEN")
                    .map(|entry| entry.value());
                assert_eq!(hook_seen, old_seen, "environment after {bytes:?}");
            }
        }
    }

    pub(crate) mod queue_witnesses {
        use super::*;
        use crate::app::core::CoreState;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::queue::cmdq_next;
        use crate::command::queue::queues::CommandQueues;
        use crate::command::table::CmdExec;
        use crate::command::target::{FindFlags, TargetKind};
        use crate::command::test_support::{recorded_runs, synthetic_command};
        use crate::control::test_support::{queued_client, replies};
        use crate::events::{Notification, probe};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::queue_item::QueueFlow;
        use crate::language::{ArgValue, Args, ArgumentParseSpec};
        use crate::language::{CmdEntryFlags, CmdList, Command, CommandId, CommandSpec, CommandTargetSpec};
        use crate::queue::cmdq_get_command;
        use crate::queue::{QueueState, QueueStateFlags};
        use std::cell::Cell;
        use std::rc::Rc;

        /// Installs a live fallback target and a buffered control client without transport I/O.
        fn control_target(core: &CoreState) -> crate::kernel::model_key::ClientKey {
            crate::command::test_support::initialize_options(core);
            let session = crate::client::test_support::session(core, b"hook-order");
            crate::command::test_support::link_window(core, session, 0, b"hook-window");
            let client = queued_client(core);
            core.client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    client.set_session(models.session(session));
                    client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                });
            client
        }

        pub(crate) mod selection_and_origins {
            use super::*;
            use crate::client::ClientView;
            use crate::config::options::{OptionDef, OptionScope};
            use crate::events::hooks::hook_options::HookOptionTarget;
            use crate::events::hooks::hooks::{HookAction, HookData};
            use crate::kernel::target::ResolvedTarget;

            fn selected_raw(
                core: &CoreState,
                target: ResolvedTarget,
                selected: Option<HookOptionTarget>,
            ) -> Option<bstr::BString> {
                let data = HookData {
                    core: core.events_borrow(),
                    name: b"@selection",
                    target,
                    client: None,
                    expand: false,
                };
                let actions =
                    Hooks::new(core.events_borrow()).collect_selected_hook_actions(&data, &target, selected)?;
                let [HookAction::Unparsed(value)] = actions.as_slice() else {
                    panic!("one raw user hook expected");
                };
                Some(value.clone())
            }

            /// C selects session inheritance before pane/window and uses only the explicitly selected store (hooks.c:124-146).
            #[test]
            fn session_inheritance_precedes_pane_window_and_exact_monitor_store() {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let core = crate::app::core::test_support::test_core();
                let client = control_target(&core);
                let target = ClientView::new(core.client_borrow(), client).notification_target();
                let hooks = Hooks::new(core.events_borrow());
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
                assert_eq!(selected_raw(&core, target, Some(scopes[2])), Some(b"pane".into()));
                for (index, (store, expected)) in scopes
                    .into_iter()
                    .zip([b"session".as_slice(), b"global-session", b"pane", b"window", b"global-window"])
                    .enumerate()
                {
                    assert_eq!(
                        selected_raw(&core, target, None)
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
                            selected_raw(&core, target, Some(store)),
                            None,
                            "an exact store must not inherit the window hook"
                        );
                        let no_pane = ResolvedTarget {
                            pane: None,
                            ..target
                        };
                        assert_eq!(selected_raw(&core, no_pane, None), Some(b"window".into()));
                    }
                }
                assert_eq!(selected_raw(&core, target, None), None);
            }

            /// C counts an existing empty hook as fired without falling back to a lower-priority option (hooks.c:142-146,170-193).
            #[test]
            fn empty_session_hook_counts_a_fire_without_window_fallback() {
                let runtime = crate::runtime::build_current_thread().unwrap();
                let _entered = runtime.enter();
                let core = crate::app::core::test_support::test_core();
                let client = control_target(&core);
                let target = ClientView::new(core.client_borrow(), client).notification_target();
                let hooks = Hooks::new(core.events_borrow());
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
                    core: core.events_borrow(),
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

            /// C keeps a valid hook target but replaces empty or invalid targets before selecting options (hooks.c:118-132).
            #[test]
            fn invocation_target_is_validated_before_option_selection() {
                run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    let client = control_target(&core);
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let recent = core
                        .mux_borrow()
                        .with_registry_mut(|registry| {
                            crate::command::test_support::insert_session(registry, b"recent", 0, 2_000_000_000)
                        });
                    crate::command::test_support::link_window(&core, recent, 0, b"recent-window");
                    for (session, command) in [
                        (
                            target
                                .session
                                .unwrap(),
                            b"set-buffer -b selected saved".as_slice(),
                        ),
                        (recent, b"set-buffer -b selected recent"),
                    ] {
                        core.mux_borrow()
                            .with_registry_mut(|registry| {
                                registry
                                    .session_mut(session)
                                    .unwrap()
                                    .options_mut()
                                    .set_string(b"@target", command, false);
                            });
                    }
                    let mut driver = RoleDriver::start(owner).unwrap();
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
                            core: core.events_borrow(),
                            name: b"@target",
                            target: invocation,
                            client: None,
                            expand: false,
                        };
                        let mut formats = FormatTree::new_no_jobs(
                            core.format_borrow(),
                            None,
                            None,
                            FormatTag::None,
                            FormatFlags::NO_JOBS,
                        );
                        if let Some(invocation) = data.insert(None, &mut formats, None) {
                            crate::server::hook_invocations::execute(core.server_borrow(), invocation);
                        }
                        assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                        let buffers = core
                            .format_borrow()
                            .buffers();
                        assert_eq!(
                            buffers
                                .get(b"selected")
                                .unwrap()
                                .data(),
                            expected
                        );
                    }
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// C inserts each sparse hook array entry after the preceding list's returned tail (hooks.c:183-193).
            #[test]
            fn sparse_hook_lists_use_the_previous_tail_before_the_existing_successor() {
                run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    control_target(&core);
                    {
                        let globals = core
                            .mux_borrow()
                            .globals();
                        let mut options = globals
                            .global_session_options()
                            .borrow_mut();
                        let option = options.entry_or_insert(OptionDef::find(b"alert-bell").unwrap());
                        option
                            .array_set_command(
                                b"9",
                                crate::command::parser::parse(
                                    core.command_borrow(),
                                    b"set-buffer -ab tail D; set-buffer -ab tail E",
                                    None,
                                )
                                .unwrap(),
                            )
                            .unwrap();
                        option
                            .array_set_command(
                                b"2",
                                crate::command::parser::parse(
                                    core.command_borrow(),
                                    b"set-buffer -ab tail B; set-buffer -ab tail C",
                                    None,
                                )
                                .unwrap(),
                            )
                            .unwrap();
                    }
                    let anchor = core
                        .client_borrow()
                        .admission()
                        .append(
                            None,
                            cmdq_get_command(
                                crate::command::parser::parse(
                                    core.command_borrow(),
                                    b"set-buffer -b tail A",
                                    None,
                                )
                                .unwrap(),
                                None,
                            ),
                        );
                    core.client_borrow()
                        .admission()
                        .append(
                            None,
                            cmdq_get_command(
                                crate::command::parser::parse(
                                    core.command_borrow(),
                                    b"set-buffer -ab tail F",
                                    None,
                                )
                                .unwrap(),
                                None,
                            ),
                        );
                    if let Some(invocation) = Hooks::new(core.events_borrow()).run(anchor, b"alert-bell") {
                        crate::server::hook_invocations::execute(core.server_borrow(), invocation);
                    }
                    let mut driver = RoleDriver::start(owner).unwrap();
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 6);
                    let buffers = core
                        .format_borrow()
                        .buffers();
                    assert_eq!(
                        buffers
                            .get(b"tail")
                            .unwrap()
                            .data(),
                        b"ABCDEF"
                    );
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            static ENTRY: CommandSpec = CommandSpec {
                id: CommandId::AttachSession,
                name: c"test-running-hook",
                description: c"",
                alias: None,
                args: ArgumentParseSpec {
                    template: c"",
                    lower: 0,
                    upper: 0,
                    cb: None,
                },
                usage: c"",
                source: CommandTargetSpec::NONE,
                target: CommandTargetSpec::NONE,
                flags: CmdEntryFlags::empty(),
            };
            pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&ENTRY, |_, context| {
                let command = context.command_borrow();
                crate::server::event_dispatch::fire(
                    command.server(),
                    Notification::custom(b"@running", NotificationData::new()),
                );
                let mux = command.mux();
                let environment = mux
                    .globals()
                    .global_environment();
                assert!(
                    environment
                        .borrow()
                        .find(b"RUNNING_HOOK")
                        .is_none()
                );
                let list = CmdList::new(
                    command
                        .clients()
                        .queue()
                        .list_groups(),
                    command
                        .mux()
                        .widths(),
                );
                let origin = command
                    .clients()
                    .admission()
                    .append(None, cmdq_get_command(Rc::new(list), None));
                let mut payload = NotificationData::new();
                payload.set_queue_item(origin);
                crate::server::event_dispatch::fire(
                    command.server(),
                    Notification::custom(b"@running", payload),
                );
                assert!(
                    environment
                        .borrow()
                        .find(b"RUNNING_HOOK")
                        .is_some()
                );
                Ok(QueueFlow::Normal)
            })];
            /// C checks global running NOHOOKS only without an explicit payload queue origin (hooks.c:237-248).
            #[test]
            fn explicit_origin_wins_over_the_running_global_no_hooks_item() {
                run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    control_target(&core);
                    let mux = core.mux_borrow();
                    let globals = mux.globals();
                    globals
                        .global_session_options()
                        .borrow_mut()
                        .set_string(b"@running", b"RUNNING_HOOK=visible; set-buffer -b running ran", false);
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_hook(b"@running");
                    let mut list = CmdList::new(
                        core.client_borrow()
                            .queue()
                            .list_groups(),
                        mux.widths(),
                    );
                    list.append(Command::new(&ENTRY, Args::default(), None, 0, Default::default()));
                    let state = Rc::new(QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(Rc::new(list), Some(state)));
                    let mut driver = RoleDriver::start(owner).unwrap();
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 3);
                    let buffers = core
                        .format_borrow()
                        .buffers();
                    assert_eq!(
                        buffers
                            .get(b"running")
                            .unwrap()
                            .data(),
                        b"ran"
                    );
                    core.options(OptionOwner::GlobalSession)
                        .with_entry(b"@running", |entry| {
                            assert_eq!(
                                entry
                                    .unwrap()
                                    .fire_count(),
                                1
                            )
                        });
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// C logs user-hook parse failures but reports expanded non-user failures at the queue origin before returning (hooks.c:156-179).
            #[test]
            fn parse_errors_keep_their_queue_origin_before_the_next_sink() {
                run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    let client = control_target(&core);
                    let globals = core
                        .mux_borrow()
                        .globals();
                    globals
                        .global_session_options()
                        .borrow_mut()
                        .set_string(b"@invalid", b"not-an-event-command", false);
                    globals
                        .global_window_options()
                        .borrow_mut()
                        .entry_or_insert(OptionDef::find(b"terminal-overrides").unwrap())
                        .array_set(b"0", b"not-an-event-command", false)
                        .unwrap();
                    let origin = core
                        .client_borrow()
                        .admission()
                        .append(Some(client), crate::command::test_support::empty_command(&core));
                    let mut driver = RoleDriver::start(owner).unwrap();
                    crate::command::configuration::finish_startup(core.command_borrow());
                    for (name, item, selected, expected_client_errors) in [
                        (b"@invalid".as_slice(), Some(origin), None, 0),
                        (
                            b"terminal-overrides",
                            Some(origin),
                            Some(HookOptionTarget::Global(OptionScope::WINDOW)),
                            1,
                        ),
                        (b"terminal-overrides", None, Some(HookOptionTarget::Global(OptionScope::WINDOW)), 1),
                    ] {
                        let events = Events::new(
                            core.events_borrow()
                                .dispatch(),
                        );
                        let parser = events.add_sink(
                            name,
                            probe::sink(move |context| {
                                let server = context.server();
                                if let Some(invocation) = Hooks::new(
                                    server
                                        .control()
                                        .events(),
                                )
                                .insert_event(item, context, selected, true)
                                {
                                    crate::server::hook_invocations::execute(server, invocation);
                                }
                            }),
                        );
                        let observed = Rc::new(Cell::new(false));
                        let after = Rc::clone(&observed);
                        let sink = events.add_sink(
                            name,
                            probe::sink(move |context| {
                                let server = context.server();
                                let clients = server.clients();
                                let controls = server
                                    .control()
                                    .store();
                                assert_eq!(
                                    crate::control::test_support::reply_lines(clients, controls, client).len(),
                                    expected_client_errors
                                );
                                if expected_client_errors != 0 {
                                    assert_eq!(
                                        crate::control::test_support::reply_lines(clients, controls, client)[0],
                                        b"unknown command: not-an-event-command"
                                    );
                                }
                                after.set(true);
                            }),
                        );
                        let target = ClientView::new(core.client_borrow(), client).notification_target();
                        let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                        if let Some(item) = item {
                            payload.set_queue_item(item);
                        }
                        crate::server::event_dispatch::fire(
                            core.server_borrow(),
                            Notification::custom(name, payload),
                        );
                        assert!(observed.get());
                        events.remove_sink(sink);
                        events.remove_sink(parser);
                    }
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        b"message: unknown command: not-an-event-command"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        1,
                        "failed parses add no commands"
                    );
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        mod payload_lifetime {
            use super::{CoreState, Notification, NotificationData, control_target, replies};
            use crate::app::driver::{RoleDriver, run_role};
            use crate::client::ClientView;
            use crate::command::queue::cmdq_next;
            use crate::config::options::{OptionDef, OptionOwner};
            use crate::control::ControlClients;
            use crate::events::{Events, probe};
            use crate::kernel::model_key::{ClientKey, PaneKey, WindowKey};
            use crate::kernel::target::ResolvedTarget;
            use crate::mux::window::{PaneFlags, Windows};
            use crate::ui::pane::prompt::PanePrompt;
            use crate::ui::prompt::options::PromptOptions;
            use crate::ui::prompt::{
                Prompt, PromptContinuation, PromptFlags, PromptKind, PromptResult,
                continuation::probe::PromptProbe,
            };
            use std::cell::{Cell, RefCell};
            use std::rc::Rc;
            use std::sync::Arc;

            fn rename_hook(core: &CoreState, command: &[u8]) {
                let globals = core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_session_options()
                    .borrow_mut();
                options
                    .entry_or_insert(OptionDef::find(b"window-renamed").unwrap())
                    .array_set_command(
                        b"0",
                        crate::command::parser::parse(core.command_borrow(), command, None).unwrap(),
                    )
                    .unwrap();
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_hook(b"window-renamed");
            }

            fn pin_counts(core: &CoreState, client: ClientKey, target: ResolvedTarget) -> [usize; 4] {
                let client = core
                    .client_borrow()
                    .with_clients(|clients| clients.client_pins(client))
                    .unwrap();
                core.mux_borrow()
                    .with_registry(|registry| {
                        [
                            client,
                            registry
                                .session_pins(
                                    target
                                        .session
                                        .unwrap(),
                                )
                                .unwrap(),
                            registry
                                .window_usage(
                                    target
                                        .window
                                        .unwrap(),
                                )
                                .unwrap()
                                .pins,
                            registry
                                .pane_pins(
                                    target
                                        .pane
                                        .unwrap(),
                                )
                                .unwrap(),
                        ]
                    })
            }

            // A real teardown callback witnesses semantic destruction, not just a missing public index.
            fn orphan_with_destroy_trace(
                core: &Arc<CoreState>,
                trace: &Rc<RefCell<Vec<(&'static str, WindowKey)>>>,
            ) -> (WindowKey, PaneKey) {
                let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 8, 4, 0, 0);
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                let cleanup = Arc::downgrade(core);
                let trace = Rc::clone(trace);
                let ui = core.ui_borrow();
                let prompt = Prompt::new(
                    ui.prompt(),
                    PromptOptions {
                        flags: PromptFlags::NO_FORMAT,
                        continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                            Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                            Some(Box::new(move || {
                                let core = cleanup
                                    .upgrade()
                                    .unwrap();
                                crate::events::events::tests::assert_idle_dispatch(Events::new(
                                    core.events_borrow()
                                        .dispatch(),
                                ));
                                core.mux_borrow()
                                    .with_registry(|registry| {
                                        let owner = registry
                                            .window_storage(window)
                                            .unwrap();
                                        assert_eq!(registry.window_key_by_id(owner.id()), None);
                                        assert_eq!(
                                            registry
                                                .window_usage(window)
                                                .unwrap()
                                                .pins,
                                            0
                                        );
                                        assert!(
                                            registry
                                                .pane(pane)
                                                .unwrap()
                                                .flags()
                                                .contains(PaneFlags::DESTROYED)
                                        );
                                    });
                                trace
                                    .borrow_mut()
                                    .push(("destroy", window));
                            })),
                        ))),
                        ..PromptOptions::default()
                    },
                );
                let metadata = Rc::new(PanePrompt::new(None, PromptKind::default()));
                assert!(
                    ui.with_pane_ui_mut(pane, |ui| ui.install_prompt(prompt, metadata))
                        .unwrap()
                        .is_none()
                );
                (window, pane)
            }

            /// C queues hooks and only reads control data during dispatch (events.c:104-113; hooks.c:74-77; control-notify.c:185-201).
            #[test]
            fn every_hook_and_control_sink_keeps_objects_live_until_their_owner_releases() {
                run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    let mux = core.mux_borrow();
                    let client = control_target(&core);
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let trace = Rc::new(RefCell::new(Vec::new()));
                    let (window, pane) = orphan_with_destroy_trace(&core, &trace);
                    // Production unlinked windows always have an owner; this test holds that reference itself.
                    Windows::new(mux).retain_window(window, b"hook payload test");
                    let window_id = mux.with_registry(|registry| {
                        registry
                            .window(window)
                            .unwrap()
                            .id()
                    });
                    let completed = Rc::new(Cell::new(0));

                    // Place a probe immediately after each production sink without replacing its work.
                    let probe = || {
                        let completed = Rc::clone(&completed);
                        let trace = Rc::clone(&trace);
                        move |context: &crate::events::probe::EventContext<'_>| {
                            let mux = context
                                .server()
                                .mux();
                            mux.with_registry(|registry| {
                                assert!(
                                    registry
                                        .session_records()
                                        .is_alive(
                                            target
                                                .session
                                                .unwrap()
                                        )
                                );
                                assert!(
                                    !registry
                                        .window_storage(window)
                                        .unwrap()
                                        .destroyed()
                                );
                                assert!(
                                    !registry
                                        .pane(pane)
                                        .unwrap()
                                        .flags()
                                        .contains(PaneFlags::DESTROYED)
                                );
                                assert!(
                                    !registry
                                        .window_storage(
                                            target
                                                .window
                                                .unwrap()
                                        )
                                        .unwrap()
                                        .destroyed()
                                );
                                assert!(
                                    !registry
                                        .pane(
                                            target
                                                .pane
                                                .unwrap()
                                        )
                                        .unwrap()
                                        .flags()
                                        .contains(PaneFlags::DESTROYED)
                                );
                                assert_eq!(
                                    registry
                                        .window_usage(window)
                                        .unwrap()
                                        .pins,
                                    1
                                );
                            });
                            assert!(
                                trace
                                    .borrow()
                                    .is_empty(),
                                "sink destroyed an object inline"
                            );
                            completed.set(completed.get() + 1);
                        }
                    };
                    ControlClients::new(core.control_borrow()).build_events();
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(b"window-renamed", probe::sink(probe()));
                    rename_hook(&core, b"kill-pane -t hook-order:0.1");
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(b"window-renamed", probe::sink(probe()));
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                    payload.set_window_key(mux, b"window", window);
                    payload.set_pane_key(mux, b"pane", pane);
                    payload.set(b"new_name", b"sampled");

                    crate::server::event_dispatch::fire(
                        core.server_borrow(),
                        Notification::WindowRenamed(payload),
                    );

                    assert_eq!(completed.get(), 2, "both production sinks must have run");
                    assert!(
                        trace
                            .borrow()
                            .is_empty(),
                        "the payload must not own the window"
                    );
                    crate::server::window_lifecycle::release_window(
                        core.server_borrow(),
                        window,
                        b"hook payload test",
                    );
                    assert_eq!(*trace.borrow(), [("destroy", window)]);
                    assert_eq!(
                        replies(&core, client),
                        [format!("%unlinked-window-renamed {window_id} sampled").into_bytes()]
                    );
                    mux.with_registry(|registry| {
                        assert!(
                            registry
                                .session_records()
                                .is_alive(
                                    target
                                        .session
                                        .unwrap()
                                )
                        );
                        assert!(
                            registry
                                .window_storage(window)
                                .unwrap()
                                .destroyed()
                        );
                        assert!(
                            registry
                                .pane(pane)
                                .unwrap()
                                .flags()
                                .contains(PaneFlags::DESTROYED)
                        );
                    });
                    core.options(OptionOwner::GlobalSession)
                        .with_entry(b"window-renamed", |entry| {
                            assert_eq!(
                                entry
                                    .unwrap()
                                    .fire_count(),
                                1
                            );
                        });
                    // The observations are complete; drain the queue before its empty-on-drop boundary.
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }

            /// C copies hook formats and control bytes without retaining the payload (hooks.c:148-154,196,211-227; control-notify.c:185-201).
            #[test]
            fn queued_hook_and_control_bytes_leave_reference_counts_unchanged() {
                run_role(|| async {
                    let owner = crate::app::core::test_support::test_core();
                    let core = owner.shared_state();
                    let client = control_target(&core);
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    ControlClients::new(core.control_borrow()).build_events();
                    rename_hook(&core, b"set-option -sgF @payload-snapshot '#{hook_new_name}'");
                    let mut driver = RoleDriver::start(owner).unwrap();
                    let baseline = pin_counts(&core, client, target);
                    let target = ClientView::new(core.client_borrow(), client).notification_target();
                    let mut payload = NotificationData::for_client(core.events_borrow(), client, target);
                    payload.set(b"new_name", b"sampled");
                    assert_eq!(pin_counts(&core, client, target), baseline, "payload construction took a pin");

                    crate::server::event_dispatch::fire(
                        core.server_borrow(),
                        Notification::WindowRenamed(payload),
                    );

                    assert_eq!(pin_counts(&core, client, target), baseline, "a sink retained an object pin");
                    core.options(OptionOwner::Global)
                        .with_entry(b"@payload-snapshot", |entry| assert!(entry.is_none()));
                    let window_id = core
                        .mux_borrow()
                        .with_registry(|registry| {
                            registry
                                .window(
                                    target
                                        .window
                                        .unwrap(),
                                )
                                .unwrap()
                                .id()
                        });
                    let expected = [format!("%window-renamed {window_id} sampled").into_bytes()];
                    assert_eq!(
                        replies(&core, client),
                        expected,
                        "control output must remain queued as owned bytes"
                    );
                    assert_eq!(
                        cmdq_next(core.command_borrow(), None, &mut driver.io_context()),
                        1,
                        "the hook must have been queued, not run"
                    );
                    assert_eq!(
                        core.options(OptionOwner::Global)
                            .string(b"@payload-snapshot"),
                        b"sampled"
                    );
                    assert_eq!(pin_counts(&core, client, target), baseline);
                    assert_eq!(replies(&core, client), expected);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                })
                .unwrap();
            }
        }

        /// C hooks_parse compiles raw user hooks synchronously before the next event sink (hooks.c:156-166).
        #[test]
        fn raw_hook_environment_is_visible_before_the_next_sink_but_commands_wait() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(&core);
                let mut driver = RoleDriver::start(owner).unwrap();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(
                        b"@raw-order",
                        b"HOOK_PARSE_ORDER=visible; set-option -sg @hook-executed yes",
                        false,
                    );
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                events.add_hook(b"@raw-order");
                let observed = Rc::new(Cell::new(0));
                let sink_observed = Rc::clone(&observed);
                let sink = events.add_sink(
                    b"@raw-order",
                    probe::sink(move |context| {
                        let server = context.server();
                        let mux = server.mux();
                        let formats = server.formats();
                        let environment = mux
                            .globals()
                            .global_environment()
                            .borrow();
                        assert_eq!(
                            environment
                                .find(b"HOOK_PARSE_ORDER")
                                .unwrap()
                                .value(),
                            Some(bstr::BString::from(b"visible"))
                        );
                        formats
                            .options(OptionOwner::Global)
                            .with_entry(b"@hook-executed", |entry| assert!(entry.is_none()));
                        sink_observed.set(sink_observed.get() + 1);
                    }),
                );
                let recursive = Rc::new(Cell::new(0));
                let recursive_observed = Rc::clone(&recursive);
                let after = events.add_sink(
                    b"after-set-option",
                    probe::sink(move |_| {
                        recursive_observed.set(recursive_observed.get() + 1);
                    }),
                );

                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::custom(b"@raw-order", NotificationData::new()),
                );

                assert_eq!(observed.get(), 1);
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@hook-executed"),
                    b"yes"
                );
                assert_eq!(recursive.get(), 0, "hook commands must suppress recursive after-hooks");
                events.remove_sink(after);
                events.remove_sink(sink);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C control_error emits exactly one matching begin, parse diagnostic and error when its callback runs (control.c:673-683).
        #[test]
        fn control_parse_error_is_deferred_and_framed_once() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let client = control_target(&core);
                let mut driver = RoleDriver::start(owner).unwrap();

                CommandQueues::new(core.command_borrow()).submit_control_line(client, b"not-a-hook-command");
                assert!(replies(&core, client).is_empty());
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                let lines = replies(&core, client);
                assert_eq!(lines.len(), 3);
                let identity = lines[0]
                    .strip_prefix(b"%begin ")
                    .unwrap();
                assert!(identity.ends_with(b" 1"));
                assert_eq!(lines[1], b"parse error: unknown command: not-a-hook-command");
                assert_eq!(lines[2], [b"%error ".as_slice(), identity].concat());
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                assert_eq!(replies(&core, client), lines);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        static ENTRY: CommandSpec = CommandSpec {
            id: CommandId::AttachSession,
            name: c"test-hook-order",
            description: c"",
            alias: None,
            args: ArgumentParseSpec {
                template: c"c:s:t:",
                lower: 0,
                upper: 0,
                cb: None,
            },
            usage: c"",
            source: CommandTargetSpec {
                flag: Some(b's'),
                r#type: TargetKind::Pane,
                flags: FindFlags::empty(),
            },
            target: CommandTargetSpec {
                flag: Some(b't'),
                r#type: TargetKind::Pane,
                flags: FindFlags::empty(),
            },
            flags: CmdEntryFlags::CLIENT_C_FLAG.union(CmdEntryFlags::AFTER_HOOK),
        };
        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&ENTRY, |_, context| {
            assert!(
                context
                    .client_key()
                    .is_some()
            );
            assert!(
                context
                    .target_client_key()
                    .is_some()
            );
            assert_ne!(
                context
                    .source()
                    .pane_key(),
                context
                    .target()
                    .pane_key()
            );
            context.print_data(b"exec");
            Ok(QueueFlow::Normal)
        })];
        /// C cmdq_fire_command resolves client, source and target before exec, restoring a temporary client before error/end (cmd-queue.c:594-655).
        #[test]
        fn lookup_precedence_and_temporary_client_restoration_precede_completion() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let client = control_target(&core);
                let mut driver = RoleDriver::start(owner).unwrap();
                let calls = Rc::new(Cell::new(0));
                let after_calls = Rc::clone(&calls);
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let after = events.add_sink(
                    b"after-test-hook-order",
                    probe::sink(move |context| {
                        let server = context.server();
                        let clients = server.clients();
                        let item = context
                            .data()
                            .queue_item()
                            .unwrap();
                        assert_eq!(
                            clients
                                .queue()
                                .with_item(item, |item| item.client()),
                            Some(client)
                        );
                        assert_eq!(
                            crate::control::test_support::reply_lines(
                                clients,
                                server
                                    .control()
                                    .store(),
                                client
                            )
                            .last()
                            .unwrap(),
                            b"exec"
                        );
                        after_calls.set(after_calls.get() + 1);
                    }),
                );
                let errors = Rc::new(Cell::new(0));
                let error_calls = Rc::clone(&errors);
                let error = events.add_sink(
                    b"command-error",
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        let item = context
                            .data()
                            .queue_item()
                            .unwrap();
                        assert_eq!(
                            clients
                                .queue()
                                .with_item(item, |item| item.client()),
                            None
                        );
                        error_calls.set(error_calls.get() + 1);
                    }),
                );
                for (client_name, source, target, expected) in [
                    (
                        "absent-client",
                        "absent-source",
                        "absent-target",
                        Some("can't find client: absent-client"),
                    ),
                    (
                        "control-ordering",
                        "absent-source",
                        "absent-target",
                        Some("can't find pane: absent-source"),
                    ),
                    (
                        "control-ordering",
                        "hook-order:0.1",
                        "absent-target",
                        Some("can't find pane: absent-target"),
                    ),
                    ("control-ordering", "hook-order:0.1", "hook-order:0.2", None),
                ] {
                    let mut args = Args::default();
                    for (flag, value) in [(b'c', client_name), (b's', source), (b't', target)] {
                        args.set(
                            flag,
                            Some(ArgValue::String(
                                value
                                    .as_bytes()
                                    .into(),
                            )),
                            false,
                        );
                    }
                    let mut list = CmdList::new(
                        core.client_borrow()
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                    );
                    list.append(Command::new(&ENTRY, args, None, 0, Default::default()));
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(Rc::new(list), None));
                    assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                    if let Some(expected) = expected {
                        let messages = core
                            .ui_borrow()
                            .message_log()
                            .newest_first();
                        assert_eq!(
                            messages[0]
                                .text
                                .as_slice(),
                            [b"control-ordering message: ".as_slice(), expected.as_bytes()].concat()
                        );
                    }
                }
                assert_eq!((errors.get(), calls.get()), (3, 1));
                assert_eq!(
                    replies(&core, client),
                    [
                        b"can't find client: absent-client".to_vec(),
                        b"can't find pane: absent-source".to_vec(),
                        b"can't find pane: absent-target".to_vec(),
                        b"exec".to_vec(),
                    ],
                    "restored clientless items must not emit end guards to the temporary client"
                );
                events.remove_sink(error);
                events.remove_sink(after);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C hooks_insert_event rejects a NOHOOKS origin before recording a fire or parsing its hook (hooks.c:208-209).
        #[test]
        fn event_origin_no_hooks_prevents_parsing_and_firing() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let globals = mux.globals();
                crate::command::test_support::initialize_options(&core);
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@suppressed", b"SUPPRESSED_HOOK=unexpected", false);
                let mut driver = RoleDriver::start(owner).unwrap();
                let list =
                    crate::command::parser::parse(core.command_borrow(), b"set-buffer origin", None).unwrap();
                let state =
                    mux.with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::NO_HOOKS));
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, cmdq_get_command(list, Some(Rc::new(state))));
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_hook(b"@suppressed");
                let mut payload = NotificationData::new();
                payload.set_queue_item(item);

                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::custom(b"@suppressed", payload),
                );

                {
                    let environment = globals
                        .global_environment()
                        .borrow();
                    assert!(
                        environment
                            .find(b"SUPPRESSED_HOOK")
                            .is_none()
                    );
                }
                core.options(OptionOwner::GlobalSession)
                    .with_entry(b"@suppressed", |entry| {
                        assert_eq!(
                            entry
                                .unwrap()
                                .fire_count(),
                            0
                        )
                    });
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        static COMPLETION_TAIL: CommandSpec = CommandSpec {
            name: c"test-hook-completion-tail",
            args: ArgumentParseSpec {
                template: c"",
                lower: 3,
                upper: 3,
                cb: None,
            },
            ..crate::command::test_support::WAIT_ENTRY
        };
        pub(crate) static TAIL_HANDLERS: &[(&CommandSpec, CmdExec)] =
            &[(&COMPLETION_TAIL, |command, context| {
                assert_eq!(recorded_runs(context.state(), b"hook"), 1);
                let args = command.args();
                let before = std::str::from_utf8(
                    args.string(0)
                        .unwrap(),
                )
                .unwrap()
                .parse::<usize>()
                .unwrap();
                let buffer = args
                    .string(1)
                    .unwrap();
                let fails = args
                    .string(2)
                    .unwrap()
                    == b"error";
                let command = context.command_borrow();
                let buffers = command
                    .formats()
                    .buffers();
                assert_eq!(
                    buffers
                        .get(buffer)
                        .is_some(),
                    !fails
                );
                let lines = crate::control::test_support::reply_lines(
                    command.clients(),
                    command
                        .server()
                        .control()
                        .store(),
                    context
                        .client_key()
                        .unwrap(),
                );
                let identity = lines[before]
                    .strip_prefix(b"%begin ")
                    .unwrap();
                let closing = if fails {
                    b"%error ".as_slice()
                } else {
                    b"%end ".as_slice()
                };
                assert_eq!(lines[before + if fails { 2 } else { 1 }], [closing, identity].concat());
                Ok(QueueFlow::Normal)
            })];

        /// C cmdq_fire_command fires after/error hooks before closing guards, then cmdq_next prunes failed groups (cmd-queue.c:629-655,756-757).
        #[test]
        fn completion_hooks_precede_guards_and_failed_group_pruning() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let client = control_target(&core);
                let mut driver = RoleDriver::start(owner).unwrap();
                for (command, hook, buffer, fails) in [
                    (
                        b"set-option -sg @guard-test yes; set-buffer -b success ran".as_slice(),
                        b"after-set-option".as_slice(),
                        b"success".as_slice(),
                        false,
                    ),
                    (
                        b"delete-buffer -b absent; set-buffer -b failure forbidden".as_slice(),
                        b"command-error".as_slice(),
                        b"failure".as_slice(),
                        true,
                    ),
                ] {
                    let before = replies(&core, client).len();
                    let observed = Rc::new(QueueState::default());
                    let hook_observed = Rc::clone(&observed);
                    let sink = Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        hook,
                        probe::sink(move |context| {
                            let server = context.server();
                            let formats = server.formats();
                            let lines = crate::control::test_support::reply_lines(
                                server.clients(),
                                server
                                    .control()
                                    .store(),
                                client,
                            );
                            assert!(lines[before].starts_with(b"%begin "));
                            assert_eq!(lines.len() - before, if fails { 2 } else { 1 });
                            assert!(
                                formats
                                    .buffers()
                                    .get(buffer)
                                    .is_none()
                            );
                            let runs = recorded_runs(&hook_observed, b"hook") + 1;
                            hook_observed.add_format(b"hook", |value| {
                                value.bytes(
                                    runs.to_string()
                                        .as_bytes(),
                                )
                            });
                        }),
                    );
                    CommandQueues::new(core.command_borrow()).submit_control_line(client, command);
                    core.client_borrow()
                        .admission()
                        .append(
                            Some(client),
                            synthetic_command(
                                &core,
                                &COMPLETION_TAIL,
                                &[
                                    before
                                        .to_string()
                                        .as_bytes(),
                                    buffer,
                                    if fails { b"error" } else { b"normal" },
                                ],
                                Some(Rc::clone(&observed)),
                            ),
                        );

                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        if fails { 2 } else { 3 }
                    );
                    assert_eq!(recorded_runs(&observed, b"hook"), 1);
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .remove_sink(sink);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod hook_actions {
        use super::super::{HookAction, HookActions, OptionStore};
        use crate::config::options::OptionDef;
        use std::rc::Rc;

        mod array_order {
            use super::{HookAction, HookActions, OptionDef, OptionStore, Rc};
            use crate::language::CmdListPrint;

            /// Given sparse hook entries inserted out of order, when collected,
            /// then command lists are shared in array order and survive replacement.
            #[test]
            fn commands_share_lists_in_array_order_after_replacement() {
                // Given
                let _core = crate::app::core::test_support::test_core();
                let mut options = OptionStore::new(None);
                let definition = OptionDef::find(b"alert-bell").unwrap();
                let option = options.entry_or_insert(definition);
                option
                    .array_set_command(
                        b"2",
                        crate::command::parser::parse(_core.command_borrow(), b"display-message second", None)
                            .unwrap(),
                    )
                    .unwrap();
                option
                    .array_set_command(
                        b"0",
                        crate::command::parser::parse(_core.command_borrow(), b"display-message first", None)
                            .unwrap(),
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
                    _core
                        .format_borrow()
                        .characters(),
                    current_time,
                    b"alert-bell",
                    false,
                );
                option
                    .array_set_command(
                        b"0",
                        crate::command::parser::parse(_core.command_borrow(), b"display-message replaced", None)
                            .unwrap(),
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
            use super::{HookAction, HookActions, OptionStore};

            /// Given non-UTF-8 user hook bytes, when collected, then they remain raw
            /// and increment the hook's fire counter once.
            #[test]
            fn user_hook_keeps_raw_bytes_and_marks_one_fire() {
                // Given
                let _core = crate::app::core::test_support::test_core();
                let mut options = OptionStore::new(None);
                let option = options.set_string(b"@raw-hook", b"display-message \xff", false);

                // When
                let current_time = 456;
                let actions = HookActions::new(option).collect(
                    _core
                        .format_borrow()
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

    mod explicit_run {
        use super::{Hooks, OptionOwner};
        use crate::command::queue::cmdq_next;
        use crate::events::hooks::HookMonitor;
        use crate::events::monitor::MonitorRef;

        #[test]
        fn fired_hook_keeps_its_snapshot_until_queued_execution() {
            crate::app::driver::run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let globals = core
                    .mux_borrow()
                    .globals();
                crate::config::test_support::install_non_command_defaults(&core);
                let original: std::rc::Rc<crate::language::CmdList> = {
                    let mut options = globals
                        .global_session_options()
                        .borrow_mut();
                    let option =
                        options.entry_or_insert(crate::config::options::OptionDef::find(b"alert-bell").unwrap());
                    option
                        .array_set_command(
                            b"0",
                            crate::command::parser::parse(
                                core.command_borrow(),
                                b"set-option -sg @fired-hook original",
                                None,
                            )
                            .unwrap(),
                        )
                        .unwrap();
                    option
                        .array_item_at(0)
                        .unwrap()
                        .command()
                        .unwrap()
                };
                let old = std::rc::Rc::downgrade(&original);
                drop(original);
                let anchor = core
                    .client_borrow()
                    .admission()
                    .append(None, crate::command::test_support::empty_command(&core));
                if let Some(invocation) = Hooks::new(core.events_borrow()).run(anchor, b"alert-bell") {
                    crate::server::hook_invocations::execute(core.server_borrow(), invocation);
                }
                globals
                    .global_session_options()
                    .borrow_mut()
                    .get_only_mut(b"alert-bell")
                    .unwrap()
                    .array_set_command(
                        b"0",
                        crate::command::parser::parse(
                            core.command_borrow(),
                            b"set-option -sg @fired-hook replacement",
                            None,
                        )
                        .unwrap(),
                    )
                    .unwrap();
                assert_eq!(old.strong_count(), 1, "firing must have queued the original allocation");
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
                assert_eq!(
                    core.options(OptionOwner::Global)
                        .string(b"@fired-hook"),
                    b"original"
                );
                assert!(
                    old.upgrade()
                        .is_none(),
                    "the fired snapshot must drop after execution"
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a named hook, when explicitly run with a NUL suffix, then only that hook records one fire.
        #[test]
        fn named_run_records_a_fire_without_creating_monitor_statistics() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let mut io = driver.io_context();
                crate::config::test_support::install_non_command_defaults(core);
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"@run", b"display-message pinned", false);
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, crate::command::test_support::empty_command(core));

                // When
                if let Some(invocation) = Hooks::new(core.events_borrow()).run(item, b"@run\0ignored") {
                    crate::server::hook_invocations::execute(core.server_borrow(), invocation);
                }

                // Then
                core.options(OptionOwner::GlobalSession)
                    .with_entry(b"@run", |option| {
                        let option = option.expect("named hook still exists");
                        let monitor = option
                            .monitor()
                            .and_then(|monitor| {
                                HookMonitor::new(
                                    core.events_borrow()
                                        .hook_monitors(),
                                    monitor,
                                )?
                                .key()
                            })
                            .map(|key| MonitorRef::new(core.monitor_borrow(), key));
                        assert_eq!(option.fire_count(), 1, "explicit hook did not fire once");
                        assert_eq!(
                            monitor.map_or(0, |monitor| monitor.fire_count(option.name())),
                            0,
                            "ordinary hook gained monitor count"
                        );
                        assert_eq!(
                            monitor.map_or(0, |monitor| monitor.fire_time(option.name())),
                            0,
                            "ordinary hook gained monitor time"
                        );
                    });
                // Queue ownership requires draining the origin and inserted commands before root cleanup.
                cmdq_next(core.command_borrow(), None, &mut io);
            })
            .expect("role runtime starts");
        }
    }

    mod argument_formats {
        use super::{FormatFlags, FormatTag, FormatTree, NotificationData};

        /// Given a no-job hook format, when expanded, then shell jobs stay empty and raw values survive.
        #[test]
        fn no_job_formats_do_not_expand_shell_jobs() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut formats =
                FormatTree::new_no_jobs(core.format_borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS);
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
            let core = crate::app::core::test_support::test_core();
            let mut payload = NotificationData::new();
            payload.set(b"value", b"raw-\xff");
            payload.set(b"last", b"");
            payload.set_int(b"window_index", 7);
            payload.set(b"_private", b"hidden");
            let mut formats =
                FormatTree::new_no_jobs(core.format_borrow(), None, None, FormatTag::None, FormatFlags::NO_JOBS);
            payload.add_formats(core.events_borrow(), &mut formats, b"hook_");
            formats.add(b"hook", |out| out.bytes(b"@argument-test"));

            // When
            let arguments =
                formats.expand(b"#{hook}|#{hook_value}|#{hook_last}|#{hook_window_index}|#{hook__private}");

            // Then
            assert_eq!(arguments, b"@argument-test|raw-\xff||7|", "{arguments:?}");
        }
    }

    pub(crate) mod reentrant_hook {
        use std::ffi::CStr;
        use std::rc::Rc;

        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::queue::cmdq_next;
        use crate::command::table::CmdExec;
        use crate::command::test_support::{queue_trace, record_trace, synthetic_batch};
        use crate::kernel::pane_id::PaneId;
        use crate::kernel::queue_item::QueueFlow;
        use crate::language::CommandSpec;
        use crate::queue::QueueState;

        use crate::events::{Events, Notification, NotificationData, probe};

        const EVENT: &CStr = c"pane-killing-hook-test";

        static KILL: CommandSpec = CommandSpec {
            name: c"test-hook-kill",
            ..crate::command::test_support::WAIT_ENTRY
        };
        static FOLLOWUP: CommandSpec = CommandSpec {
            name: c"test-hook-followup",
            ..KILL
        };
        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[
            (&KILL, |_, context| {
                let pane = context
                    .state()
                    .current_target()
                    .pane
                    .unwrap();
                record_trace(context.state(), "hook-kill");
                context
                    .command_borrow()
                    .mux()
                    .with_registry_mut(|registry| registry.detach_pane_index(pane));
                crate::mux::window::Panes::new(
                    context
                        .command_borrow()
                        .mux(),
                )
                .release_pane(pane, b"pane-killing hook test");
                Ok(QueueFlow::Normal)
            }),
            (&FOLLOWUP, |_, context| {
                assert_eq!(
                    context
                        .command_borrow()
                        .mux()
                        .with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                    None
                );
                record_trace(context.state(), "hook-followup");
                Ok(QueueFlow::Normal)
            }),
        ];

        #[test]
        fn pane_killing_hook_keeps_dispatch_and_followup_order() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mux = core.mux_borrow();
                let mut driver = RoleDriver::start(owner).expect("failed to start hook test driver");
                let pane_key = {
                    crate::config::test_support::install_non_command_defaults(core);
                    let window =
                        crate::server::window_lifecycle::create_window(core.server_borrow(), 1, 1, 0, 0);
                    mux.with_registry_mut(|registry| {
                        for _ in 0..81 {
                            registry.allocate_pane_id();
                        }
                    });
                    let key = crate::server::pane_create::add_pane(
                        core.server_borrow(),
                        window,
                        None,
                        0,
                        Default::default(),
                    );
                    mux.with_registry_mut(|registry| {
                        // Insertion already holds the pane's own reference.
                        assert_eq!(registry.pane_pins(key), Some(1));
                        assert_eq!(
                            registry.index_pane(key),
                            Some(key),
                            "production construction already indexed the pane"
                        );
                        key
                    })
                };
                let log = Rc::new(QueueState::new(
                    Some(crate::kernel::target::ResolvedTarget {
                        pane: Some(pane_key),
                        ..crate::kernel::target::ResolvedTarget::EMPTY
                    }),
                    None,
                    crate::queue::QueueStateFlags::empty(),
                ));
                let events = Events::new(
                    core.events_borrow()
                        .dispatch(),
                );
                let before = events.add_sink(
                    EVENT.to_bytes(),
                    probe::sink({
                        let log = Rc::clone(&log);
                        move |notification| {
                            let mux = notification
                                .server()
                                .mux();
                            let payload = notification.data();
                            assert_eq!(payload.pane_key(b"pane"), Some(pane_key));
                            assert_eq!(
                                mux.with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))),
                                Some(pane_key)
                            );
                            record_trace(&log, "notification-before");
                        }
                    }),
                );
                events.add_sink(
                    EVENT.to_bytes(),
                    probe::sink({
                        let log = Rc::clone(&log);
                        move |context| {
                            let clients = context
                                .server()
                                .clients();
                            record_trace(&log, "hook-enqueued");
                            let kill = synthetic_batch(clients, &KILL, &[], Some(Rc::clone(&log)));
                            clients
                                .admission()
                                .append(None, kill);
                            let followup = synthetic_batch(clients, &FOLLOWUP, &[], Some(Rc::clone(&log)));
                            clients
                                .admission()
                                .append(None, followup);
                        }
                    }),
                );
                let after = events.add_sink(
                    EVENT.to_bytes(),
                    probe::sink({
                        let log = Rc::clone(&log);
                        move |notification| {
                            let payload = notification.data();
                            assert_eq!(payload.pane_key(b"pane"), Some(pane_key));
                            record_trace(&log, "notification-after");
                        }
                    }),
                );

                let mut payload = NotificationData::new();
                payload.set_pane_key(mux, b"pane", pane_key);
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::custom(EVENT.to_bytes(), payload),
                );
                record_trace(&log, "caller-after-fire");
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 2);
                record_trace(&log, "caller-after-queue");

                events.remove_sink(after);
                events.remove_sink(before);

                assert_eq!(
                    queue_trace(&log),
                    [
                        "notification-before",
                        "hook-enqueued",
                        "notification-after",
                        "caller-after-fire",
                        "hook-kill",
                        "hook-followup",
                        "caller-after-queue",
                    ],
                );
                assert_eq!(mux.with_registry(|registry| registry.pane_key_by_id(PaneId::new(81))), None,);

                driver
                    .shutdown()
                    .await
                    .expect("hook test driver shutdown failed");
            })
            .expect("failed to create hook test runtime");
        }
    }
}
