const WINDOW: &str = include_str!("../src/mux/window.rs");
const SPAWN: &str = include_str!("../src/mux/spawn.rs");
const RESPAWN_PANE: &str = include_str!("../src/command/cmd_respawn_pane.rs");
const RESPAWN_WINDOW: &str = include_str!("../src/command/cmd_respawn_window.rs");

fn function<'a>(source: &'a str, name: &str) -> &'a str {
    let needle = format!("fn {name}(");
    let start = source
        .find(&needle)
        .unwrap_or_else(|| panic!("missing `{needle}`"));
    let open = start + source[start..].find('{').unwrap();
    let mut depth = 0;

    for (offset, byte) in source.as_bytes()[open..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..=open + offset];
                }
            }
            _ => {}
        }
    }
    panic!("unterminated function `{name}`");
}

fn position(source: &str, needle: &str) -> usize {
    source
        .find(needle)
        .unwrap_or_else(|| panic!("missing `{needle}`"))
}

#[test]
fn respawn_commands_transfer_owned_inputs_and_wait_for_deferred_completion() {
    for source in [RESPAWN_PANE, RESPAWN_WINDOW] {
        assert!(source.contains("prepare_respawn_request"));
        assert!(source.contains("commit_respawn_request_now(request)"));
        assert!(source.contains("cmdq_defer_completion(item)"));
        assert!(source.contains("CMD_RETURN_WAIT"));
        assert!(!source.contains("if spawn_pane("));
        assert!(!source.contains("if spawn_window("));
    }

    assert!(SPAWN.contains("struct OwnedRespawnArgv"));
    assert!(SPAWN.contains("struct OwnedRespawnEnvironment"));
    assert!(SPAWN.contains("cwd: Option<CString>"));
    assert!(SPAWN.contains("session: SessionKey"));
    assert!(SPAWN.contains("window: WindowKey"));
    assert!(SPAWN.contains("pane: Option<PaneKey>"));
}

#[test]
fn already_closed_targets_complete_eagerly_without_missing_the_client_exit_turn() {
    for (source, close_check) in [
        (RESPAWN_PANE, "window_pane_respawn_needs_close(wp)"),
        (RESPAWN_WINDOW, "window_respawn_needs_close((*wl).window)"),
    ] {
        let check = position(source, close_check);
        let eager = position(source, "commit_respawn_request_now(request)");
        let defer = position(source, "cmdq_defer_completion(item)");
        assert!(check < eager);
        assert!(eager < defer);
    }
}

#[test]
fn pane_respawn_commits_only_after_close_barrier_completion() {
    let step = function(WINDOW, "window_pane_lifecycle_step");
    let dispatch = function(WINDOW, "window_pane_lifecycle_dispatch");

    let begin = position(step, "begin_close_set(io, &endpoints)");
    let complete = position(step, "Ok(CoreStep::Complete)");
    let take_action = position(step, ".action\n        .take()");
    assert!(begin < complete);
    assert!(complete < take_action);

    let finish_close = position(dispatch, "window_pane_finish_close_set");
    let commit = position(dispatch, "commit_respawn_request");
    assert!(finish_close < commit);
}

#[test]
fn window_respawn_closes_every_pane_before_destroying_or_spawning() {
    let step = function(WINDOW, "window_respawn_lifecycle_step");
    assert!(step.contains("window_close_set"));
    assert!(step.contains("begin_close_set"));
    assert!(step.contains("poll_close_set"));

    let finish_close = position(step, "window_finish_close_set");
    let commit = position(step, "commit_respawn_request");
    assert!(finish_close < commit);

    let spawn_window = function(SPAWN, "spawn_window");
    let destroy = position(spawn_window, "window_destroy_panes(w);");
    let spawn = position(spawn_window, "wp = spawn_pane(sc, cause);");
    assert!(destroy < spawn);
}

#[test]
fn same_target_conflicts_queue_and_each_request_completes_once() {
    assert!(WINDOW.contains("VecDeque<PaneCloseAction>"));
    assert!(WINDOW.contains("VecDeque<WindowQueuedAction>"));
    assert!(WINDOW.contains("queued.push_back"));

    let commit = function(SPAWN, "commit_respawn_request");
    assert_eq!(commit.matches("cmdq_complete_pending(").count(), 1);
    let item = position(commit, "let item = request.item;");
    let drop_request = position(commit, "drop(request);");
    let complete = position(commit, "cmdq_complete_pending(item, retval, io)");
    assert!(item < drop_request);
    assert!(drop_request < complete);
}
