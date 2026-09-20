const ENDPOINT: &str = include_str!("../src/app/endpoint.rs");
const PIPE_PANE: &str = include_str!("../src/command/cmd_pipe_pane.rs");
const WINDOW: &str = include_str!("../src/mux/window.rs");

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
fn pipe_command_owns_formatted_input_before_deferring() {
    assert!(PIPE_PANE.contains("struct OwnedPipePaneRequest"));
    assert!(PIPE_PANE.contains("command: Option<CString>"));
    assert!(PIPE_PANE.contains("pane: PaneKey"));

    let exec = function(PIPE_PANE, "cmd_pipe_pane_exec");
    let format = position(exec, "format_expand_time(");
    let prepare = position(exec, "prepare_pipe_pane_request(");
    let defer = position(exec, "cmdq_defer_completion(item)");
    let enqueue = position(exec, "window_pane_request_pipe_command(wp, request)");
    assert!(format < prepare);
    assert!(prepare < defer);
    assert!(defer < enqueue);
    assert!(exec.contains("CMD_RETURN_WAIT"));
}

#[test]
fn replacement_uses_pipe_only_close_set_and_commits_after_barrier() {
    assert!(WINDOW.contains("PaneCloseAction::PipeCommand"));
    assert!(WINDOW.contains("PaneCloseAction::PipeClose"));
    assert!(WINDOW.contains("PaneCloseSet::pipe_from_owner(wp)"));

    let step = function(WINDOW, "window_pane_lifecycle_step");
    let begin = position(step, "begin_close_set(io, &endpoints)");
    let complete = position(step, "Ok(CoreStep::Complete)");
    let take_action = position(step, ".action\n        .take()");
    assert!(begin < complete);
    assert!(complete < take_action);

    let dispatch = function(WINDOW, "window_pane_lifecycle_dispatch");
    let finish = position(dispatch, "window_pane_finish_close_set");
    let commit = position(dispatch, "commit_pipe_pane_request");
    assert!(finish < commit);

    let commit = function(PIPE_PANE, "commit_pipe_pane_request");
    assert_eq!(commit.matches("cmdq_complete_pending(").count(), 1);
}

#[test]
fn endpoint_production_has_no_retirement_owner() {
    for retired in [
        "static mut RETIRED",
        "NativeEndpoint::retire",
        "observe_retired_event",
        "bridge_failure_reported",
    ] {
        assert!(
            !ENDPOINT.contains(retired),
            "retirement bridge remains: {retired}"
        );
        assert!(
            !WINDOW.contains(retired),
            "window retirement call remains: {retired}"
        );
        assert!(
            !PIPE_PANE.contains(retired),
            "pipe retirement call remains: {retired}"
        );
    }
}
