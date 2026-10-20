use super::attach_request::AttachRequest;
use crate::client::{ClientView, server_client_get_cwd};
use crate::command::session::attach::cmd_attach_session;
use crate::command::target::{FindFlags, FindState};
use crate::config::environment::{UPDATE_ENVIRONMENT, update_environment};
use crate::config::options::OptionStore;
use crate::fatal;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::environment::Environment;
use crate::kernel::error::{ClientError, CommandError, Error, MuxError, NumberArgument, Result, TtyError};
use crate::kernel::model_key::{SessionGroupKey, SessionKey};
use crate::language::{ArgValue, Args};
use crate::mux::session::{SessionGroups, SessionInit, Sessions};
use crate::platform::bytes::c_string_bytes;
pub use crate::process::MessageType;
use crate::server::window_resizes::parse_window_size;
use rustix::termios::{Termios, tcgetattr};
use std::ffi::CStr;
use std::ptr;

use crate::command::table::{CmdExec, CmdResult};
use crate::format::FormatTree;
use crate::kernel::queue_item::QueueFlow;
use crate::language::Command;
use crate::language::catalogue::session::CMD_HAS_SESSION_ENTRY;

use crate::kernel::name::check_name;
use crate::platform::text_diagnostics::clean_name;

use crate::command::configuration::cfg_show_causes;
use crate::command::queue::CmdCtx;
use crate::command::spawn::{SpawnContext, spawn_window};
use crate::config::options::{OptionOwner, OptionScope};
use crate::events::{Notification, NotificationData};
use crate::queue::QueueStateFlags;
use crate::server::{session_groups, session_links, set_client_session};
use bstr::BString;

/// Command-local group selection from `cmd_new_session_exec()`, not a registry owner.
/// Borrows the requested name and owns its cleaned naming prefix; optional keys identify the
/// resolved target and group. Resolution never changes membership, and joining requires a spawned
/// current window so synchronization can replace it safely.
struct SessionGrouping<'a> {
    name: &'a [u8],
    target_session: Option<SessionKey>,
    existing_group: Option<SessionGroupKey>,
    prefix: Option<BString>,
}

impl<'a> SessionGrouping<'a> {
    /// Resolves `-t` as target session, its group, or a named group, without mutating the registry.
    /// Extracted from `cmd_new_session_exec()`; only an unrecognized group name is validated and
    /// cleaned. Invalid names are reported here, before any terminal I/O or session creation.
    fn resolve(ctx: &CmdCtx<'_, '_>, name: &'a [u8]) -> Result<Self> {
        let command = ctx.command_borrow();
        let (target_session, existing_group, mut prefix) = command
            .mux()
            .with_registry(|registry| {
                let session = ctx
                    .target()
                    .session_in(registry);
                let session_key = session.and_then(|session| session.key());
                let group_key = match session_key {
                    Some(key) => registry
                        .session_records()
                        .group_for(key),
                    None => registry.group_key(c_string_bytes(name)),
                };
                let prefix = match group_key {
                    Some(key) => Some(
                        registry
                            .group(key)
                            .expect("indexed group is registered")
                            .name()
                            .into(),
                    ),
                    None => session.map(|session| {
                        session
                            .name()
                            .to_owned()
                    }),
                };
                (session_key, group_key, prefix)
            });
        if prefix.is_none() {
            if !check_name(name) {
                let error = Error::from(MuxError::SessionGroupNameInvalid {
                    name: BString::from(name),
                });
                ctx.report(&error);
                return Err(error);
            }
            prefix = clean_name(
                command
                    .mux()
                    .widths(),
                name,
                false,
            );
        }
        Ok(Self {
            name,
            target_session,
            existing_group,
            prefix,
        })
    }

    /// Commits the group phase of `cmd_new_session_exec()` after the initial window is spawned.
    /// Ensures a missing group, adds the target before the new session, synchronizes to the new
    /// member, then selects its first window. Membership and synchronization may notify/re-enter,
    /// so each registry borrow ends before the corresponding group or session operation.
    fn join(&self, ctx: &CmdCtx<'_, '_>, session_key: SessionKey) {
        let command = ctx.command_borrow();
        let group_key = match self.existing_group {
            Some(key) => key,
            None => match self.target_session {
                Some(target) => {
                    let name = command
                        .mux()
                        .with_registry(|registry| {
                            registry
                                .session(target)
                                .expect("group target is registered")
                                .name()
                                .to_owned()
                        });
                    let key = SessionGroups::new(command.mux()).ensure(&name);
                    session_groups::add(command.server(), key, target);
                    key
                }
                None => SessionGroups::new(command.mux()).ensure(self.name),
            },
        };
        session_groups::add(command.server(), group_key, session_key);
        session_groups::synchronize_to(command.server(), session_key);
        let first_index = command
            .mux()
            .with_registry(|registry| {
                let session = registry
                    .session(session_key)
                    .expect("created session is registered");
                let first = session
                    .winlink_keys()
                    .next()
                    .expect("spawned session has a window");
                registry
                    .winlink(first)
                    .expect("first winlink is registered")
                    .index()
            });
        session_links::select(command.server(), session_key, first_index);
    }
}

pub const NEW_SESSION_TEMPLATE: &CStr = c"#{session_name}:";
pub(in crate::command) const CMD_NEW_SESSION_EXEC: CmdExec = cmd_new_session_exec;

/// Creates a session and its initial window, or delegates `-A` to the existing attach command.
/// Port of `cmd_new_session_exec()`; `has-session` relies on the queue's prior target validation.
/// Name and group refusals precede terminal setup, which precedes dimension parsing. Spawn failure
/// destroys the new session before reporting; success synchronizes groups before notifying clients.
/// READY precedes client session assignment, printing precedes marking attached, and the new current
/// target is committed before the hook and any finished-configuration causes are displayed.
/// # Panics
/// Panics if required target/client/TTY resources or parsed environment values are absent; tcgetattr failure is fatal.
/// # Errors
/// Reports name/group/terminal/size/spawn refusals and propagates the existing-session attach result.
fn cmd_new_session_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let current = ctx.current_target();
    let client_key = ctx.client_key();
    let client_view = client_key.map(|key| ClientView::new(command_pack.clients(), key));
    if ptr::eq(command.entry(), &CMD_HAS_SESSION_ENTRY) {
        return Ok(QueueFlow::Normal);
    }
    // Step 1: validate names before attach-existing, duplicate lookup or group resolution.
    let (window_name, session_name) = new_session_names(command, ctx)?;
    if arguments.flag_count(b'A') != 0
        && let Some(result) = attach_existing_session(command, ctx, session_name.as_ref())
    {
        return result;
    }
    if let Some(duplicate_name) = &session_name
        && Sessions::new(command_pack.mux())
            .find(duplicate_name)
            .is_some()
    {
        let error = Error::from(MuxError::SessionDuplicate {
            name: duplicate_name.clone(),
        });
        ctx.report(&error);
        return Err(error);
    }
    let grouping = match arguments.get(b't') {
        Some(group) => Some(SessionGrouping::resolve(ctx, group)?),
        None => None,
    };
    // Step 2: save original terminal settings and open it before reading dimensions or creating state.
    let detached = arguments.flag_count(b'd') != 0 || client_key.is_none();
    let (is_control, already_attached, session_cwd, session_termios) =
        prepare_new_session_terminal(command, ctx, client_view.as_ref(), detached)?;
    let size = new_session_size(arguments, ctx, client_view.as_ref(), detached, is_control)?;
    let session_key = create_new_session(
        command,
        ctx,
        grouping.as_ref(),
        session_name.as_ref(),
        &session_cwd,
        session_termios,
        size,
    );
    // Step 3: retain spawn inputs through publication; destroy the new session before reporting failure.
    let mut spawn = initial_window_context(command, ctx, session_key, window_name);
    let spawn_client = if detached { None } else { client_key };
    if let Err(cause) = spawn_window(command_pack, &mut spawn, Some(ctx.item_id()), spawn_client) {
        session_links::destroy(command_pack.server(), session_key, false, "cmd_new_session_exec");
        let error = Error::from(MuxError::WindowCreate {
            cause: Box::new(cause),
        });
        ctx.report(&error);
        return Err(error);
    }
    // Step 4: synchronize groups only after the initial window exists, then notify and attach.
    if let Some(group) = &grouping {
        group.join(ctx, session_key);
    }
    publish_new_session(command, ctx, session_key, detached, already_attached, client_view.as_ref(), current);
    Ok(QueueFlow::Normal)
}

/// Validates and expands names from `cmd_new_session_exec()` before target lookup or terminal work.
/// Returns cleaned window/session names in that order, retaining distinct refusal text for each kind.
/// # Errors
/// Reports a command/name with `-t`, or the first invalid expanded window/session name.
fn new_session_names(command: &Command, ctx: &CmdCtx<'_, '_>) -> Result<(Option<BString>, Option<BString>)> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let client_key = ctx.client_key();
    let item = ctx.item_id();
    let expand_name_format =
        |format| FormatTree::expand_single(command_pack.formats(), item, format, client_key, None, None, None);
    let mut window_name: Option<BString> = None;
    let mut session_name: Option<BString> = None;
    let count = arguments.count();
    if arguments.flag_count(b't') != 0 && (count != 0 || arguments.flag_count(b'n') != 0) {
        let error = Error::from(CommandError::ArgumentsTargetConflict);
        ctx.report(&error);
        return Err(error);
    }
    if let Some(name_format) = arguments.get(b'n') {
        let expanded = expand_name_format(name_format);
        if !check_name(&expanded) {
            let error = Error::from(MuxError::WindowNameInvalid {
                name: expanded,
            });
            ctx.report(&error);
            return Err(error);
        }
        window_name = clean_name(
            command_pack
                .mux()
                .widths(),
            &expanded,
            false,
        );
    }
    if let Some(name_format) = arguments.get(b's') {
        let expanded = expand_name_format(name_format);
        if !check_name(&expanded) {
            let error = Error::from(MuxError::SessionNameInvalid {
                name: expanded,
            });
            ctx.report(&error);
            return Err(error);
        }
        session_name = clean_name(
            command_pack
                .mux()
                .widths(),
            &expanded,
            false,
        );
    }
    Ok((window_name, session_name))
}

/// Tries the `-A` delegation section of `cmd_new_session_exec()` after name validation.
/// A miss leaves creation to the caller; a hit returns the complete attach result without creating state.
/// # Panics
/// Panics if a matched existing session disappears before its name is read.
fn attach_existing_session(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    session_name: Option<&BString>,
) -> Option<CmdResult> {
    let arguments = command.args();
    let target = ctx.target();
    let command_pack = ctx.command_borrow();
    let existing_session = if let Some(name) = session_name {
        Sessions::new(command_pack.mux()).find(name)
    } else {
        command_pack
            .mux()
            .with_registry(|registry| {
                target
                    .session_in(registry)
                    .and_then(|session| session.key())
            })
    };
    if let Some(session) = existing_session {
        let session_name = command_pack
            .mux()
            .with_registry(|registry| {
                registry
                    .session(session)
                    .expect("existing session is live")
                    .name()
                    .to_owned()
            });
        return Some(cmd_attach_session(
            ctx,
            AttachRequest {
                target: Some(&session_name),
                detach_others: arguments.flag_count(b'D') != 0,
                kill_others: arguments.flag_count(b'X') != 0,
                cwd: arguments
                    .get(b'c')
                    .map(AsRef::as_ref),
                keep_environment: arguments.flag_count(b'E') != 0,
                flags: arguments
                    .get(b'f')
                    .map(AsRef::as_ref),
                ..Default::default()
            },
        ));
    }
    None
}

/// Captures cwd and original terminal settings, then opens a fresh client as in `cmd_new_session_exec()`.
/// Must precede dimension reads because opening the terminal can update its size.
/// # Panics
/// Panics if a fresh attached client's TTY resource or descriptor is missing; tcgetattr failure is fatal.
/// # Errors
/// Reports and returns nested-client or terminal-open refusal without creating a session.
fn prepare_new_session_terminal(
    command: &Command,
    ctx: &mut CmdCtx<'_, '_>,
    client_view: Option<&ClientView<'_>>,
    detached: bool,
) -> Result<(bool, bool, BString, Option<Termios>)> {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let client_key = ctx.client_key();
    let (is_control, previous_session, client_fd, tty_resource) = match client_view {
        Some(view) => view.read(|client| {
            (
                client
                    .flags()
                    .contains(ClientFlags::CONTROL),
                client.session_key(),
                client.fd(),
                client
                    .tty()
                    .native()
                    .resource(),
            )
        }),
        None => (false, None, None, None),
    };
    let mux = command_pack.mux();
    let already_attached = mux.with_registry(|registry| {
        previous_session
            .and_then(|key| registry.session(key))
            .is_some()
    });
    let session_cwd = match arguments.get(b'c') {
        Some(cwd_format) => FormatTree::expand_single(
            command_pack.formats(),
            ctx.item_id(),
            cwd_format,
            client_key,
            None,
            None,
            None,
        ),
        None => server_client_get_cwd(command_pack.clients(), client_key, None),
    };
    let save_termios = !detached && !already_attached && client_fd.is_some() && !is_control;
    if save_termios
        && client_view
            .expect("attached client exists")
            .is_nested()
    {
        let error = Error::from(ClientError::ConnectionNested);
        ctx.report(&error);
        return Err(error);
    }

    // Capture the original settings before open prepares the terminal with tcsetattr.
    let session_termios = if save_termios {
        let resources = ctx
            .io()
            .io()
            .resources();
        let fd = resources
            .descriptor(tty_resource.expect("live client fd has a TTY resource"))
            .expect("client TTY resource has a descriptor");
        Some(match tcgetattr(fd) {
            Ok(settings) => settings,
            Err(error) => fatal!(error, "tcgetattr failed"),
        })
    } else {
        None
    };
    if !detached && !already_attached {
        let key = client_key.expect("attached client exists");
        if let Err(open_cause) = crate::server::client_terminal::open(command_pack.server(), key) {
            let error = Error::from(TtyError::TerminalOpen {
                cause: Box::new(open_cause),
            });
            ctx.report(&error);
            return Err(error);
        }
    }
    Ok((is_control, already_attached, session_cwd, session_termios))
}

/// Creates option/environment owners and registers the session from `cmd_new_session_exec()`.
/// Receives dimensions captured after terminal opening; explicit environment values apply after inheritance.
/// # Panics
/// Panics if a parsed environment flag does not contain text.
fn create_new_session(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    grouping: Option<&SessionGrouping<'_>>,
    session_name: Option<&BString>,
    session_cwd: &[u8],
    session_termios: Option<Termios>,
    (sx, sy, mut dsx, mut dsy): (u32, u32, u32, u32),
) -> SessionKey {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let client_view = ctx
        .client_key()
        .map(|key| ClientView::new(command_pack.clients(), key));
    let mut options = Box::new(OptionStore::new(Some(OptionScope::SESSION)));
    if arguments.flag_count(b'x') != 0 || arguments.flag_count(b'y') != 0 {
        if arguments.flag_count(b'x') == 0 {
            dsx = sx;
        }
        if arguments.flag_count(b'y') == 0 {
            dsy = sy;
        }
        let default_size = format!("{dsx}x{dsy}");
        options.set_string(b"default-size", default_size.as_bytes(), false);
    }
    let mut environment = Box::<Environment>::default();
    if let Some(view) = &client_view
        && arguments.flag_count(b'E') == 0
    {
        view.read(|client| {
            command_pack
                .formats()
                .options(OptionOwner::GlobalSession)
                .with_entry(UPDATE_ENVIRONMENT, |entry| {
                    update_environment(&mut environment, entry, client.environ());
                });
        });
    }
    for value in arguments.flag_values(b'e') {
        let variable = value
            .string()
            .expect("environment flag must be a string");
        environment.put(variable, false);
    }
    crate::server::session_lifecycle::create_session(
        command_pack.server(),
        SessionInit {
            prefix: grouping
                .and_then(|group| {
                    group
                        .prefix
                        .as_ref()
                })
                .map(|value| value.as_slice()),
            name: session_name.map(|value| value.as_slice()),
            cwd: Some(session_cwd),
            environment,
            options,
            termios: session_termios,
        },
    )
}

/// Owns the initial-window spawn inputs from `cmd_new_session_exec()` for the newly registered session.
/// The caller retains this context until all creation notifications and output complete.
/// # Panics
/// Panics if the newly registered session is absent.
fn initial_window_context(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    session_key: SessionKey,
    window_name: Option<BString>,
) -> SpawnContext {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mut spawn = command_pack
        .mux()
        .with_registry(|registry| {
            SpawnContext::new(Some(
                registry
                    .session(session_key)
                    .expect("new session is registered"),
            ))
        });
    spawn.set_name(window_name);
    spawn.set_arguments(
        arguments.count(),
        arguments
            .values()
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                if matches!(value, ArgValue::None) {
                    return None;
                }
                arguments
                    .string(index)
                    .map(AsRef::as_ref)
            }),
    );
    spawn.set_index(None);
    spawn.set_cwd(
        arguments
            .get(b'c')
            .map(BString::from),
    );
    spawn.set_flags(Default::default());
    spawn
}

/// Publishes the successful creation tail of `cmd_new_session_exec()` after spawn/group synchronization.
/// Preserves created notification, READY/session assignment, printing, attached marking, current target and hook order.
/// # Panics
/// Panics if an attached creation lacks its client view or the new session is absent.
fn publish_new_session(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    session_key: SessionKey,
    detached: bool,
    already_attached: bool,
    client_view: Option<&ClientView<'_>>,
    mut current: FindState,
) {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let mux = command_pack.mux();
    let mut hook_target = FindState::default();
    // Step 1: notify creation and make the client ready before assigning its new session.
    crate::server::event_dispatch::fire(
        command_pack.server(),
        Notification::SessionCreated(NotificationData::for_session(mux, session_key)),
    );
    if !detached {
        let view = client_view.expect("attached client exists");
        let key = ctx
            .client_key()
            .expect("attached client exists");
        if let Some(flags) = arguments.get(b'f') {
            crate::server::client_flags::set_flags(command_pack.server(), key, flags);
        }
        if already_attached {
            let previous = view.read(|client| client.session_key());
            let previous = mux.with_registry(|registry| {
                previous.and_then(|key| {
                    registry
                        .session(key)?
                        .key()
                })
            });
            if previous.is_some() {
                view.update(|client| client.set_last_session_key(previous));
            }
        } else if !view.read(|client| {
            client
                .flags()
                .contains(ClientFlags::CONTROL)
        }) {
            let _ = view.send(MessageType::MSG_READY, &[]);
        }
        set_client_session(command_pack.server(), key, Some(session_key));
        if !ctx
            .flags()
            .contains(QueueStateFlags::REPEAT)
        {
            view.set_key_table(None);
        }
    }
    // Step 2: print before marking attached so output observes the original attachment state.
    if arguments.flag_count(b'P') != 0 {
        print_new_session(command, ctx, session_key);
    }
    if !detached {
        client_view
            .as_ref()
            .expect("attached client exists")
            .update(|client| {
                client.mark_attached(true);
            });
    }
    // Step 3: commit current before inserting the hook and displaying finished configuration causes.
    if arguments.flag_count(b'd') == 0 {
        mux.with_registry(|registry| current.fill_from_session(registry, session_key, FindFlags::empty()));
        ctx.set_current_target(current);
    }
    mux.with_registry(|registry| hook_target.fill_from_session(registry, session_key, FindFlags::empty()));
    ctx.insert_hook(Some(&hook_target), |name| name.bytes(b"after-new-session"));
    let config = command_pack
        .clients()
        .config();
    if config.is_finished() {
        cfg_show_causes(command_pack, Some(session_key));
    }
}

/// Prints the optional new-session identity from `cmd_new_session_exec()` before attached marking.
/// # Panics
/// Panics if the newly created session has disappeared before its current link is read.
fn print_new_session(command: &Command, ctx: &CmdCtx<'_, '_>, session_key: SessionKey) {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let client_key = ctx.client_key();
    let template = arguments
        .get(b'F')
        .map_or(NEW_SESSION_TEMPLATE.to_bytes(), AsRef::as_ref);
    let current_winlink = command_pack
        .mux()
        .with_registry(|registry| {
            registry
                .session(session_key)
                .expect("new session is registered")
                .current_key()
        });
    let expanded = FormatTree::expand_single(
        command_pack.formats(),
        ctx.item_id(),
        template,
        client_key,
        Some(session_key),
        current_winlink,
        None,
    );
    ctx.print_data(&expanded);
}

/// Resolves initial and option-default dimensions in cells, as in `cmd_new_session_exec()`.
/// The caller must open a new client's terminal first. Width is parsed before height and refusals
/// are reported without creating a session. Attached non-control clients use their TTY size minus
/// status; other clients use global default-size with explicit overrides. Initial dimensions are
/// clamped to one, while the returned `-x`/`-y` defaults retain the unclamped `-` values.
fn new_session_size(
    arguments: &Args,
    ctx: &CmdCtx<'_, '_>,
    client_view: Option<&ClientView<'_>>,
    detached: bool,
    is_control: bool,
) -> Result<(u32, u32, u32, u32)> {
    let command = ctx.command_borrow();
    let (client_width, client_height) = match client_view {
        Some(view) => view.read(|client| {
            let size = client
                .tty()
                .size();
            (size.width, size.height)
        }),
        None => (80, 24),
    };
    let parse_dimension = |flag, default_value, client_value, argument| -> Result<u32> {
        let parsed = if arguments.flag_count(flag) == 0 {
            Ok(default_value)
        } else if matches!(arguments.get(flag), Some(value) if value == b"-") {
            Ok(client_value)
        } else {
            arguments
                .number(flag, 1, i64::from(u16::MAX))
                .map(|value| value as u32)
        };
        parsed.map_err(|refusal| {
            let error = Error::from(CommandError::ArgumentsNumber {
                argument,
                refusal,
            });
            ctx.report(&error);
            error
        })
    };
    let dsx = parse_dimension(b'x', 80, client_width, NumberArgument::Width)?;
    let dsy = parse_dimension(b'y', 24, client_height, NumberArgument::Height)?;
    let (mut sx, mut sy) = (0u32, 0u32);
    if !detached && !is_control {
        sx = client_width;
        sy = client_height;
        if sy > 0
            && command
                .formats()
                .options(OptionOwner::GlobalSession)
                .number(b"status")
                != 0
        {
            sy -= 1;
        }
    } else {
        let default_size = command
            .formats()
            .options(OptionOwner::GlobalSession)
            .string(b"default-size");
        let parsed = parse_window_size(&default_size);
        if let Some(size) = parsed {
            sx = size.width;
            sy = size.height;
        }
        if parsed.is_none() || arguments.flag_count(b'x') != 0 {
            sx = dsx;
        }
        if parsed.is_none() || arguments.flag_count(b'y') != 0 {
            sy = dsy;
        }
    }
    Ok((sx.max(1), sy.max(1), dsx, dsy))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::core::test_support::test_core;
    use crate::client::test_support::session;
    use crate::kernel::error::Message;

    pub(crate) mod session_grouping {
        use super::super::SessionGrouping;
        use crate::app::core::test_support::test_core;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::client::ClientView;
        use crate::client::test_support::session;
        use crate::command::queue::cmdq_next;
        use crate::command::session::new::new_session_size;
        use crate::command::table::CmdExec;
        use crate::command::target::{FindFlags, TargetKind};
        use crate::command::test_support::initialize_options;
        use crate::control::test_support::queued_client;
        use crate::kernel::geometry::Size;
        use crate::kernel::queue_item::QueueFlow;
        use crate::language::{ArgString, ArgValue, Args, ArgumentParseSpec};
        use crate::language::{CmdEntryFlags, CmdList, Command, CommandId, CommandSpec, CommandTargetSpec};
        use crate::mux::layout::test_support::split_window;
        use crate::mux::session::Sessions;
        use crate::queue::cmdq_get_command;
        use std::rc::Rc;

        static PHASE_ENTRY: CommandSpec = CommandSpec {
            id: CommandId::NewSession,
            name: c"test-new-session-phases",
            description: c"",
            alias: None,
            args: ArgumentParseSpec {
                template: c"t:",
                lower: 0,
                upper: 0,
                cb: None,
            },
            usage: c"",
            source: CommandTargetSpec::NONE,
            target: CommandTargetSpec {
                flag: Some(b't'),
                r#type: TargetKind::Session,
                flags: FindFlags::empty(),
            },
            flags: CmdEntryFlags::empty(),
        };
        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&PHASE_ENTRY, |_, ctx| {
            let command = ctx.command_borrow();
            let client = ClientView::new(
                command.clients(),
                ctx.client_key()
                    .unwrap(),
            );
            client.update(|client| {
                client
                    .tty_mut()
                    .set_size(
                        Size {
                            width: 120,
                            height: 50,
                        },
                        Size::default(),
                    );
            });
            let mut arguments = Args::default();
            assert_eq!(new_session_size(&arguments, ctx, Some(&client), false, false)?, (120, 49, 80, 24));
            assert_eq!(new_session_size(&arguments, ctx, Some(&client), false, true)?, (90, 40, 80, 24));
            assert_eq!(new_session_size(&arguments, ctx, None, true, false)?, (90, 40, 80, 24));
            arguments.set(b'x', Some(ArgValue::String(ArgString::from(b"-".as_slice()))), false);
            assert_eq!(new_session_size(&arguments, ctx, Some(&client), true, false)?, (120, 40, 120, 24));
            assert_eq!(new_session_size(&arguments, ctx, None, true, false)?, (80, 40, 80, 24));
            let globals = command
                .mux()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_string(b"default-size", b"bad", false);
            assert_eq!(new_session_size(&arguments, ctx, None, true, false)?, (80, 24, 80, 24));
            client.update(|client| {
                client
                    .tty_mut()
                    .set_size(Size::default(), Size::default());
            });
            assert_eq!(new_session_size(&arguments, ctx, Some(&client), false, false)?, (1, 1, 0, 24));

            let source = Sessions::new(command.mux())
                .find(b"group-source")
                .unwrap();
            let member = Sessions::new(command.mux())
                .find(b"group-member")
                .unwrap();
            let group = SessionGrouping::resolve(ctx, b"group-source")?;
            assert_eq!(group.target_session, Some(source));
            assert_eq!(group.existing_group, None);
            assert_eq!(
                group
                    .prefix
                    .as_ref()
                    .map(|prefix| prefix.as_slice()),
                Some(b"group-source".as_slice())
            );
            group.join(ctx, member);
            let resolved = SessionGrouping::resolve(ctx, b"group-source")?;
            command
                .mux()
                .with_registry(|registry| {
                    let group_key = registry
                        .session_records()
                        .group_for(source)
                        .unwrap();
                    assert_eq!(resolved.existing_group, Some(group_key));
                    assert_eq!(
                        registry
                            .session_records()
                            .group_for(member),
                        Some(group_key)
                    );
                    let source_link = registry
                        .session(source)
                        .unwrap()
                        .current_key()
                        .unwrap();
                    let member_link = registry
                        .session(member)
                        .unwrap()
                        .current_key()
                        .unwrap();
                    let source_window = registry
                        .winlink(source_link)
                        .unwrap()
                        .window_key();
                    let member_window = registry
                        .winlink(member_link)
                        .unwrap()
                        .window_key();
                    assert_eq!(member_window, source_window);
                    assert_eq!(
                        registry
                            .winlink(member_link)
                            .unwrap()
                            .index(),
                        3
                    );
                });
            Ok(QueueFlow::Normal)
        })];

        /// Given a real command context, size policies and group commit preserve defaults and window identity.
        #[test]
        fn size_policy_and_group_commit_keep_phase_results() {
            run_role(|| async {
                let owner = test_core();
                let core = owner.shared_state();
                initialize_options(&core);
                let mux = core.mux_borrow();
                let options = mux
                    .globals()
                    .global_session_options();
                options
                    .borrow_mut()
                    .set_string(b"default-size", b"90x40", false);
                for (name, index) in [(b"group-source".as_slice(), 3), (b"group-member".as_slice(), 7)] {
                    let key = session(&core, name);
                    let (window, _, _) = split_window(&core, 80, 24);
                    let link =
                        crate::server::session_links::attach(core.server_borrow(), key, window, index).unwrap();
                    mux.with_registry_mut(|registry| {
                        registry
                            .session_mut(key)
                            .unwrap()
                            .set_current_key(Some(link));
                    });
                }
                let client = queued_client(&core);
                let mut arguments = Args::default();
                arguments.set(b't', Some(ArgValue::String(ArgString::from(b"group-source".as_slice()))), false);
                let mut list = CmdList::new(
                    core.client_borrow()
                        .queue()
                        .list_groups(),
                    mux.widths(),
                );
                list.append(Command::new(&PHASE_ENTRY, arguments, None, 0, Default::default()));
                core.client_borrow()
                    .admission()
                    .append(Some(client), cmdq_get_command(Rc::new(list), None));
                let mut driver = RoleDriver::start(owner).unwrap();
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod command_errors {
        use super::*;
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::parse_command;
        use crate::language::ArgString;
        use crate::language::{ArgValue, CmdList};
        use crate::queue::QueueState;
        use crate::queue::cmdq_get_command;
        use std::rc::Rc;

        /// Runs argv against a real queue and observes the public control error frame and message bytes.
        fn assert_failures(cases: &[(Vec<&[u8]>, &[u8])], flags: ClientFlags, populated: bool) {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(&core);
                let mux = core.mux_borrow();
                let clients = core.client_borrow();
                if !flags.contains(ClientFlags::CONTROL) {
                    let options = mux
                        .globals()
                        .global_session_options();
                    options
                        .borrow_mut()
                        .set_number(b"display-time", 0);
                }
                let client = crate::control::test_support::queued_client(&core);
                let mut target = FindState::default();
                if populated {
                    let session = session(&core, b"existing");
                    let (window, _, _) = crate::mux::layout::test_support::split_window(&core, 80, 24);
                    let link =
                        crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                    mux.with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link));
                    });
                    set_client_session(core.server_borrow(), client, Some(session));
                    mux.with_registry(|registry| target.fill_from_winlink(registry, link, FindFlags::empty()));
                }
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(flags | ClientFlags::UTF8, ClientFlags::empty());
                });
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                for (argv, expected) in cases {
                    let before = crate::control::test_support::replies(&core, client).len();
                    let mut values: Vec<_> = argv
                        .iter()
                        .map(|word| ArgValue::String(ArgString::from(*word)))
                        .collect();
                    let command = parse_command(&mut values, None, 0, Default::default()).unwrap();
                    let mut list = CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        mux.widths(),
                    );
                    list.append(command);
                    let state = Rc::new(mux.with_registry(|registry| {
                        QueueState::new(target.live_snapshot(registry), None, QueueStateFlags::NO_HOOKS)
                    }));
                    clients
                        .admission()
                        .append(Some(client), cmdq_get_command(Rc::new(list), Some(state)));

                    // When
                    assert_eq!(
                        cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()),
                        1,
                        "{argv:?}"
                    );

                    // Then
                    let replies = crate::control::test_support::replies(&core, client);
                    let replies = &replies[before..];
                    if flags.contains(ClientFlags::CONTROL) {
                        assert!(
                            replies
                                .iter()
                                .any(|line| line.as_slice() == *expected),
                            "{argv:?}: {replies:?}"
                        );
                        assert!(
                            replies
                                .iter()
                                .any(|line| line.starts_with(b"%error ")),
                            "{argv:?}: {replies:?}"
                        );
                    } else {
                        let mut status_text = expected.to_vec();
                        status_text[0].make_ascii_uppercase();
                        core.ui_borrow()
                            .with_client_and_view_mut(client, |client, view| {
                                assert_eq!(
                                    view.message_string()
                                        .map(AsRef::as_ref),
                                    Some(status_text.as_slice())
                                );
                                assert_eq!(client.exit_status(), 0);
                            })
                            .unwrap();
                    }
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given invalid names and conflicts, when session commands run, then their original bytes are reported.
        #[test]
        fn names_and_conflicts_keep_bytes() {
            assert_failures(
                &[
                    (
                        vec![b"new-session".as_slice(), b"-t", b"existing", b"-n", b"window"],
                        b"command or window name given with target".as_slice(),
                    ),
                    (vec![b"new-session", b"-n", b"bad-\xff"], b"invalid window name: bad-\xff"),
                    (
                        vec![b"new-session", b"-n", b"bad-\xff", b"-s", b"bad:\xff"],
                        b"invalid window name: bad-\xff",
                    ),
                    (vec![b"new-session", b"-s", b"bad:\xff"], b"invalid session name: bad:\xff"),
                    (vec![b"new-session", b"-s", b"existing"], b"duplicate session: existing"),
                    (vec![b"new-session", b"-t", b"bad:\xff"], b"invalid session group name: bad:\xff"),
                    (
                        vec![b"new-session", b"-t", b"bad:\xff", b"-x", b"0"],
                        b"invalid session group name: bad:\xff",
                    ),
                    (vec![b"rename-session", b"bad:\xff"], b"invalid session name: bad:\xff"),
                ],
                ClientFlags::CONTROL,
                true,
            );
        }

        /// Given malformed sort, numeric and size arguments, when queued, then errors retain their framing.
        #[test]
        fn argument_errors_keep_frames() {
            assert_failures(
                &[
                    (vec![b"list-sessions".as_slice(), b"-O", b"invalid"], b"invalid sort order".as_slice()),
                    (vec![b"list-clients", b"-O", b"invalid"], b"invalid sort order"),
                    (vec![b"switch-client", b"-O", b"invalid"], b"invalid sort order"),
                    (vec![b"switch-client", b"-T", b"missing-\xff"], b"table missing-\xff doesn't exist"),
                    (vec![b"switch-client", b"-l"], b"can't find last session"),
                    (vec![b"kill-session", b"-f", b"1"], b"-f only valid with -a"),
                    (vec![b"refresh-client", b"-C", b"bad"], b"bad size argument"),
                    (vec![b"refresh-client", b"-C", b"0,24"], b"size too small or too big"),
                    (vec![b"refresh-client", b"-c", b"0"], b"adjustment too small"),
                    (vec![b"new-session", b"-x", b"0"], b"width too small"),
                    (vec![b"new-session", b"-x", b"0", b"-y", b"bad"], b"width too small"),
                    (vec![b"new-session", b"-y", b"bad"], b"height invalid"),
                ],
                ClientFlags::CONTROL,
                true,
            );
        }

        /// Given no sessions, when attaching, then the command reports no sessions and fails.
        #[test]
        fn empty_server_refuses_attach() {
            assert_failures(&[(vec![b"attach-session"], b"no sessions")], ClientFlags::CONTROL, false);
        }

        /// Given a read-only client, when detaching all peers, then the restriction is reported without detaching.
        #[test]
        fn read_only_detach_refused() {
            assert_failures(
                &[(vec![b"detach-client", b"-a"], b"client is read-only")],
                ClientFlags::CONTROL | ClientFlags::READ_ONLY,
                true,
            );
        }

        /// Given a non-control client, when setting control dimensions, then the command fails with the original text.
        #[test]
        fn control_client_required() {
            assert_failures(
                &[(vec![b"refresh-client", b"-C", b"80,24"], b"not a control client")],
                ClientFlags::empty(),
                true,
            );
        }
    }

    mod terminal_capture {
        use super::*;
        use crate::app::driver::dispatch_server_client_frame as server_client_dispatch;
        use crate::command::queue::cmdq_next;
        use crate::config::test_support::finish_loading;
        use crate::ipc::codec::WIRE_HEADER_LEN;
        use crate::ipc::{PeerMessage, PeerMessageHeader};
        use crate::process::MessageType;
        use crate::queue::cmdq_get_command;
        use crate::runtime::witness::Descriptor;
        use std::os::fd::AsRawFd;

        /// Given a live PTY on a nonterminal client, when creating a session, then termios is read before open fails.
        #[test]
        fn a_live_pty_reaches_the_terminal_open_error_without_creating_a_session() {
            crate::app::driver::run_role(|| async {
                // Given
                let core = test_core();
                let root = core.shared_state();
                crate::command::test_support::initialize_options(&root);
                let client = crate::control::test_support::queued_client(&root);
                let (_master, slave) = crate::platform::pty::open_pty(None, None)
                    .unwrap()
                    .into_parts();
                let fd = slave.as_raw_fd();
                let mut driver = crate::app::driver::RoleDriver::start(core).unwrap();
                finish_loading(&root, &mut driver.io_context());
                for (message_type, descriptor) in [
                    (MessageType::MSG_IDENTIFY_STDIN, Some(Descriptor::owned(slave))),
                    (MessageType::MSG_IDENTIFY_DONE, None),
                ] {
                    let mut message = PeerMessage::from_parts(
                        PeerMessageHeader {
                            message_type: u32::from(message_type),
                            encoded_len: WIRE_HEADER_LEN as u32,
                            peer_id: 0,
                            process_id: 0,
                        },
                        Vec::new(),
                        descriptor,
                    );
                    server_client_dispatch(
                        &root,
                        client,
                        Some(&mut message),
                        driver
                            .io_context()
                            .process_io(),
                    );
                }
                let clients = root.client_borrow();
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(client)
                        .unwrap();
                    assert_eq!(client.fd(), Some(fd), "identify did not register the PTY");
                    assert!(
                        client
                            .tty()
                            .native()
                            .resource()
                            .is_some(),
                        "identify left no TTY resource"
                    );
                    client.apply_flags(ClientFlags::empty(), ClientFlags::TERMINAL);
                });
                let commands = crate::command::parser::parse(
                    root.command_borrow(),
                    b"new-session -s termios-capture -X",
                    None,
                )
                .unwrap_or_else(|error| panic!("new-session fixture: {:?}", error.message()));
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(commands, None));
                // When
                let completed = cmdq_next(root.command_borrow(), Some(client), &mut driver.io_context());
                // Then
                assert_eq!(completed, 1, "new-session did not finish its open failure");
                assert_eq!(Sessions::new(root.mux_borrow()).find(b"termios-capture"), None);
                clients.with_clients(|clients| {
                    assert_eq!(
                        clients
                            .client(client)
                            .unwrap()
                            .exit_status(),
                        1,
                        "open failure did not set exit status"
                    );
                });
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod session_lookup {
        use super::*;
        use crate::kernel::target::ResolvedTarget;

        /// Given a non-UTF-8 session name, when looking it up, then bytes and C-string termination are preserved.
        #[test]
        fn lookup_preserves_name_bytes_and_stops_at_nul() {
            // Given
            let core = test_core();
            let mux = core.mux_borrow();
            let key = session(&core, b"named-\xff");

            // When / Then
            assert_eq!(Sessions::new(mux).find(b"named-\xff"), Some(key));
            assert_eq!(Sessions::new(mux).find(b"named-\xff\0ignored"), Some(key));
            assert_eq!(Sessions::new(mux).find(b"missing"), None);
        }

        /// Given an empty or populated target, when resolving a session, then only the registered target exists.
        #[test]
        fn session_target_resolves_only_registered_sessions() {
            // Given
            let core = test_core();
            let key = session(&core, b"group-source");
            let mux = core.mux_borrow();
            let mut target = FindState::EMPTY;
            assert!(mux.with_registry(|registry| {
                target
                    .session_in(registry)
                    .is_none()
            }));

            // When
            mux.with_registry(|registry| {
                target.import_target(ResolvedTarget {
                    session: registry
                        .session(key)
                        .and_then(|session| session.key()),
                    ..ResolvedTarget::ZEROED
                });
            });

            // Then
            mux.with_registry(|registry| {
                let resolved = target
                    .session_in(registry)
                    .expect("target session exists");
                assert_eq!(resolved.key(), Some(key));
                assert_eq!(resolved.name(), b"group-source");
                assert_eq!(
                    registry
                        .session_records()
                        .group_for(key),
                    None
                );
            });
        }
    }
}
