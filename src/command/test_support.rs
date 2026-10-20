use crate::app::driver::{RoleDriver, run_role};
use crate::app::{CoreOwner, core::CoreState};
use crate::command::queue::cmdq_next;
use crate::command::table::CmdExec;
use crate::command::target::FindState;
use crate::config::options::{OPTIONS_TABLE, OptionScope, OptionStore};
use crate::kernel::environment::Environment;
use crate::kernel::geometry::Size;
use crate::kernel::model_key::{SessionKey, WinLinkKey, WindowKey};
use crate::kernel::queue_item::QueueFlow;
use crate::kernel::queue_item::QueueItemId;
use crate::language::{
    ArgString, ArgValue, ArgumentParseSpec, CmdEntryFlags, CmdList, Command, CommandId, CommandSpec,
    CommandTargetSpec,
};
use crate::mux::ModelRegistry;
use crate::mux::session::{Session, SessionInit, SessionTime};
use crate::queue::QueueState;
use crate::queue::{QueueItemBatch, cmdq_get_command};
use bstr::BString;
use std::rc::Rc;

pub(crate) use super::configuration::startup::tests::HANDLERS as CONFIG_QUEUE_HANDLERS;
pub(crate) use super::parser::command_parse_input::tests::benchmark_adapter::{
    ParserAst, ParserBuildInput, ParserInput, ParserNode,
};
pub(crate) use crate::language::cmd_list::tests::parse_command;

/// Snapshots causes through the public data steps, restoring their order before any effects run.
pub(crate) fn config_causes(core: &CoreState) -> Vec<Vec<u8>> {
    let state = core
        .client_borrow()
        .config();
    let causes = state.take_causes();
    let bytes: Vec<_> = causes
        .iter()
        .map(|cause| cause.to_vec())
        .collect();
    for cause in causes {
        state.push_cause(cause.into());
    }
    bytes
}

/// Records raw config diagnostics through their production data boundary.
pub(crate) fn record_config_cause(
    core: &CoreState,
    build: impl FnOnce(&mut crate::kernel::error::bytes::ByteWriter),
) {
    core.client_borrow()
        .config()
        .push_cause(crate::kernel::error::bytes::build_bytes(build));
}

/// Creates an attached session with a current window and active pane for config cause routing.
pub(crate) fn config_cause_target(
    core: &CoreState,
    name: &[u8],
) -> (SessionKey, crate::kernel::model_key::PaneKey) {
    let session = core
        .mux_borrow()
        .with_registry_mut(|registry| insert_session(registry, name, 1, 0));
    let link = link_window(core, session, 0, name);
    let pane = core
        .mux_borrow()
        .with_registry(|registry| {
            let target = registry
                .targets()
                .winlink_target(link);
            target
                .pane
                .unwrap()
        });
    (session, pane)
}

/// A private directory for one config use-case test's files.
pub(crate) fn config_scratch_directory(case: &str) -> std::path::PathBuf {
    let directory = std::path::Path::new(env!("SOMA_REPO_ROOT"))
        .join("_ref/tmp")
        .join(format!("cfg-{case}-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("failed to create cfg scratch directory");
    directory
}

/// Synthetic specs are outside the production catalogue; their execution bindings stay in test-only tables.
/// Pointer identity keeps fixture names, flags and argument metadata in their sole spec definitions.
/// Catalogue specs return `None` and run through the production identity dispatch.
pub(crate) fn synthetic_handler(spec: &'static CommandSpec) -> Option<CmdExec> {
    let tables = [
        HANDLERS,
        CONFIG_QUEUE_HANDLERS,
        super::prompt::command::tests::HANDLERS,
        super::prompt::confirm::tests::HANDLERS,
        super::buffer::load::tests::HANDLERS,
        super::interaction::key_dispatch::tests::dispatch_witnesses::HANDLERS,
        super::args::prepared_command_state::tests::preparation::HANDLERS,
        super::flow::if_shell::tests::HANDLERS,
        super::configuration::load::tests::HANDLERS,
        super::pane::pipe::owned_pipe_pane_request::tests::completion_order::HANDLERS,
        super::pane::pipe::owned_pipe_pane_request::tests::replacement_order::HANDLERS,
        super::queue::queue_item_handle::tests::completion_behavior_tests::HANDLERS,
        super::queue::queues::tests::lifecycle_traces::HANDLERS,
        super::session::new::tests::session_grouping::HANDLERS,
        crate::events::hooks::hooks::tests::queue_witnesses::HANDLERS,
        crate::events::hooks::hooks::tests::queue_witnesses::TAIL_HANDLERS,
        crate::events::hooks::hooks::tests::reentrant_hook::HANDLERS,
        crate::events::hooks::hooks::tests::queue_witnesses::selection_and_origins::HANDLERS,
    ];
    tables
        .into_iter()
        .flatten()
        .find(|(entry, _)| std::ptr::eq(*entry, spec))
        .map(|&(_, exec)| exec)
}

pub(crate) static WAIT_ENTRY: CommandSpec = CommandSpec {
    id: CommandId::AttachSession,
    name: c"test-queue-wait",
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

static RECORD_ENTRY: CommandSpec = CommandSpec {
    name: c"test-queue-record",
    args: ArgumentParseSpec {
        template: c"",
        lower: 1,
        upper: 1,
        cb: None,
    },
    ..WAIT_ENTRY
};
static TRACE_ENTRY: CommandSpec = CommandSpec {
    name: c"test-queue-trace",
    ..RECORD_ENTRY
};

static HANDLERS: &[(&CommandSpec, CmdExec)] = &[
    (&WAIT_ENTRY, |_, _| Ok(QueueFlow::Wait)),
    (&RECORD_ENTRY, |command, context| {
        let key = command
            .args()
            .string(0)
            .unwrap();
        let runs = recorded_runs(context.state(), key) + 1;
        context
            .state()
            .add_format(key, |value| {
                value.bytes(
                    runs.to_string()
                        .as_bytes(),
                )
            });
        Ok(QueueFlow::Normal)
    }),
    (&TRACE_ENTRY, |command, context| {
        let label = command
            .args()
            .string(0)
            .unwrap();
        record_trace(context.state(), std::str::from_utf8(label).unwrap());
        Ok(QueueFlow::Normal)
    }),
];

/// Builds a synthetic command through the same argument and list ownership paths as real commands.
pub(crate) fn synthetic_command(
    core: &CoreState,
    spec: &'static CommandSpec,
    words: &[&[u8]],
    state: Option<Rc<QueueState>>,
) -> QueueItemBatch {
    synthetic_batch(core.client_borrow(), spec, words, state)
}

/// Builds fixture language and queue values from live lower-context inputs, without executing commands.
pub(crate) fn synthetic_batch(
    inputs: crate::client::ClientBorrow<'_>,
    spec: &'static CommandSpec,
    words: &[&[u8]],
    state: Option<Rc<QueueState>>,
) -> QueueItemBatch {
    let mut values = vec![ArgValue::from(spec.name)];
    values.extend(
        words
            .iter()
            .map(|word| ArgValue::String(ArgString::from(*word))),
    );
    let args = spec
        .args
        .parse(
            &mut values,
            spec.name
                .to_bytes(),
            spec.usage
                .to_bytes(),
        )
        .unwrap();
    let mut list = CmdList::new(
        inputs
            .queue()
            .list_groups(),
        inputs
            .mux()
            .widths(),
    );
    list.append(Command::new(spec, args, None, 0, Default::default()));
    cmdq_get_command(Rc::new(list), state)
}

/// A waiting command with no effects or deferred-completion owner.
pub(crate) fn waiting_command(core: &CoreState) -> QueueItemBatch {
    synthetic_command(core, &WAIT_ENTRY, &[], None)
}

/// Counts executions under an argument-selected key in the item's shared queue state.
pub(crate) fn recording_command(core: &CoreState, state: Rc<QueueState>, key: &[u8]) -> QueueItemBatch {
    synthetic_command(core, &RECORD_ENTRY, &[key], Some(state))
}

/// Reads a synthetic recorder's count without retaining a queue-storage borrow.
pub(crate) fn recorded_runs(state: &QueueState, key: &[u8]) -> usize {
    let formats = state.formats();
    match formats.get(key) {
        Some(value) => std::str::from_utf8(value)
            .unwrap()
            .parse()
            .unwrap(),
        None => 0,
    }
}

/// Records ordered observations from handlers and synchronous event sinks in one shared state.
pub(crate) fn record_trace(state: &QueueState, label: &str) {
    let mut trace = {
        let formats = state.formats();
        formats
            .get(b"queue-test-trace".as_slice())
            .cloned()
            .unwrap_or_default()
    };
    trace.extend_from_slice(label.as_bytes());
    trace.push(b'\n');
    state.add_format(b"queue-test-trace", |value| value.bytes(&trace));
}

/// Returns the trace at the current observation point, without borrowing it across effects.
pub(crate) fn queue_trace(state: &QueueState) -> Vec<String> {
    let formats = state.formats();
    let Some(trace) = formats.get(b"queue-test-trace".as_slice()) else {
        return Vec::new();
    };
    let text = std::str::from_utf8(trace).unwrap();
    text.lines()
        .map(str::to_owned)
        .collect()
}

/// A synthetic command whose trace label is an argument, not a captured value.
pub(crate) fn tracing_command(core: &CoreState, state: Rc<QueueState>, label: &str) -> QueueItemBatch {
    synthetic_command(core, &TRACE_ENTRY, &[label.as_bytes()], Some(state))
}

/// The production empty-list continuation, retaining neither a command list nor caller state.
pub(crate) fn empty_command(core: &CoreState) -> QueueItemBatch {
    let list = CmdList::new(
        core.client_borrow()
            .queue()
            .list_groups(),
        core.mux_borrow()
            .widths(),
    );
    cmdq_get_command(Rc::new(list), None)
}

/// Whether no identity is stored, regardless of flags, index or registry liveness.
pub(crate) fn has_no_identity(state: &FindState) -> bool {
    let target = state.snapshot();
    target
        .session
        .is_none()
        && target
            .winlink
            .is_none()
        && target
            .window
            .is_none()
        && target
            .pane
            .is_none()
}

/// Runs pending global callbacks before releasing their role root.
pub(crate) fn drain_global_queue(owner: CoreOwner) {
    run_role(|| async move {
        let core = owner.shared_state();
        let mut driver = RoleDriver::start(owner).unwrap();
        cmdq_next(core.command_borrow(), None, &mut driver.io_context());
        driver
            .shutdown()
            .await
            .unwrap();
    })
    .unwrap();
}

/// A real identity whose callback has completed, for stale-item and value-collection tests.
pub(crate) fn completed_item() -> QueueItemId {
    let [item] = completed_items();
    item
}

/// Allocates all collection-test identities with one role driver, then completes their callbacks.
pub(crate) fn completed_items<const N: usize>() -> [QueueItemId; N] {
    let core = crate::app::core::test_support::test_core();
    let items = std::array::from_fn(|_| {
        core.client_borrow()
            .admission()
            .append(None, empty_command(&core))
    });
    drain_global_queue(core);
    items
}

/// Executes a regression in a child process with a bounded worker stack.
pub(crate) fn run_deep_stack(test: &'static str, case: fn()) {
    const CHILD_ENV: &str = "SOMA_DEEP_STACK_CASE";
    if std::env::var_os(CHILD_ENV).as_deref() == Some(std::ffi::OsStr::new(test)) {
        std::thread::Builder::new()
            .name("deep-stack-worker".to_owned())
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                eprintln!("TRACE worker before case={test} stack=2097152");
                case();
                eprintln!("TRACE worker after case={test}");
            })
            .expect("spawn bounded-stack worker")
            .join()
            .expect("bounded-stack worker completes");
        return;
    }

    // libtest names omit the crate prefix that module_path! includes.
    let (_, filter) = test
        .split_once("::")
        .expect("test module path includes its crate");
    let executable = std::env::current_exe().expect("unit-test executable");
    let output = std::process::Command::new("/usr/bin/timeout")
        .args(["--signal=TERM", "--kill-after=1s", "30s", "/usr/bin/prlimit", "--core=0:0", "--cpu=30:30", "--"])
        .arg(executable)
        .args(["--exact", filter, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, test)
        .env("LC_ALL", "C")
        .current_dir(std::path::Path::new(env!("SOMA_REPO_ROOT")).join("_ref/tmp"))
        .output()
        .expect("launch bounded deep-stack child");
    eprintln!(
        "TRACE child case={test} status={}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output
            .status
            .success(),
        "deep-stack child must succeed: {test}: {}",
        output.status
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("test result: ok. 1 passed;"),
        "exact child filter must run one test"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("TRACE worker after"),
        "child must execute the worker branch"
    );
}

/// A registered window with the inherited defaults needed by production pane construction.
pub(crate) fn window(core: &CoreState, size: Size) -> WindowKey {
    initialize_options(core);
    crate::server::window_lifecycle::create_window(core.server_borrow(), size.width, size.height, 0, 0)
}

/// Registers and name-indexes a byte-named session with controlled attachment count and activity.
pub(crate) fn insert_session(registry: &mut ModelRegistry, name: &[u8], attached: u32, time: i64) -> SessionKey {
    let mut session = Session::create(
        SessionInit {
            prefix: None,
            name: None,
            cwd: None,
            environment: Box::<Environment>::default(),
            options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
            termios: None,
        },
        registry.allocate_session_id(),
        BString::from(name),
        SessionTime::default(),
    );
    session.touch_activity(SessionTime::from_second(time).unwrap());
    for _ in 0..attached {
        session.note_attached_client();
    }
    let key = registry.insert_session(Box::new(session));
    registry
        .session_mut(key)
        .unwrap()
        .bind_key(key);
    assert_eq!(registry.index_session(key), None);
    key
}

/// Three indexed panes with the first active and the second remembered as the last pane.
pub(crate) fn link_window(core: &CoreState, session: SessionKey, index: i32, name: &[u8]) -> WinLinkKey {
    let window = window(
        core,
        Size {
            width: 80,
            height: 24,
        },
    );
    let mut previous = None;
    for _ in 0..3 {
        previous = Some(crate::server::pane_create::add_pane(
            core.server_borrow(),
            window,
            previous,
            0,
            Default::default(),
        ));
    }
    core.mux_borrow()
        .with_registry_mut(|registry| {
            let state = registry
                .window_mut(window)
                .unwrap();
            state.rename(BString::from(name));
            state
                .options_mut()
                .set_number(b"pane-base-index", 1);
            state
                .options_mut()
                .set_number(b"pane-border-status", 0);
            let first = state.panes()[0];
            let second = state.panes()[1];
            state.set_active(Some(first));
            state
                .last_panes_mut()
                .push(second);
        });
    let link = crate::server::session_links::attach(core.server_borrow(), session, window, index).unwrap();
    core.mux_borrow()
        .with_registry_mut(|registry| {
            let owner = registry
                .session_mut(session)
                .unwrap();
            if owner
                .current_key()
                .is_none()
            {
                owner.set_current_key(Some(link));
            }
        });
    link
}

/// Non-command defaults can be installed directly, without parsing while an option store is borrowed.
pub(crate) fn initialize_options(core: &CoreState) {
    let mux = core.mux_borrow();
    for definition in OPTIONS_TABLE {
        if definition
            .kind
            .is_command()
        {
            continue;
        }
        let options = if definition
            .scope
            .contains(OptionScope::SERVER)
        {
            mux.globals()
                .global_options()
        } else if definition
            .scope
            .contains(OptionScope::SESSION)
        {
            mux.globals()
                .global_session_options()
        } else {
            mux.globals()
                .global_window_options()
        };
        options
            .borrow_mut()
            .set_default(definition, None);
    }
}
