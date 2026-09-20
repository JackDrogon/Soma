const CMD_QUEUE: &str = include_str!("../src/command/cmd_queue.rs");
const RUN_SHELL: &str = include_str!("../src/command/cmd_run_shell.rs");

fn function(name: &str) -> &'static str {
    let needle = format!("fn {name}(");
    let start = CMD_QUEUE
        .find(&needle)
        .unwrap_or_else(|| panic!("missing `{needle}`"));
    let open = start + CMD_QUEUE[start..].find('{').unwrap();
    let mut depth = 0;

    for (offset, byte) in CMD_QUEUE.as_bytes()[open..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &CMD_QUEUE[start..=open + offset];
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
fn deferred_completion_is_item_owned_and_opt_in() {
    let item_start = position(CMD_QUEUE, "pub struct cmdq_item {");
    let item_end = item_start + position(&CMD_QUEUE[item_start..], "pub type cmdq_cb");
    let item = &CMD_QUEUE[item_start..item_end];
    let defer = function("cmdq_defer_completion");

    assert!(item.contains("completion_client: *mut client"));
    assert!(defer.contains("CMDQ_COMPLETION_PENDING"));
    assert!(defer.contains("(*completion_client).references += 1"));
    assert!(defer.contains("(*item).completion_client = completion_client"));
    assert!(!RUN_SHELL.contains("cmdq_defer_completion"));
    assert!(!RUN_SHELL.contains("cmdq_complete_pending"));
}

#[test]
fn ordinary_wait_keeps_existing_eager_completion_path() {
    let fire = function("cmdq_fire_command");
    let next = function("cmdq_next");
    let continue_item = function("cmdq_continue");

    let deferred_return = position(
        fire,
        "retval.0 == cmd_retval::CMD_RETURN_WAIT.0 && (*item).flags & CMDQ_COMPLETION_PENDING != 0",
    );
    let finish = position(
        fire,
        "cmdq_finish_command(item, retval, completion_client, true);",
    );
    assert!(deferred_return < finish);

    assert!(next.contains(
        "retval.0 == cmd_retval::CMD_RETURN_ERROR.0\n                            && (*item).flags & CMDQ_COMPLETION_PENDING == 0"
    ));
    assert!(next.contains("if retval.0 == cmd_retval::CMD_RETURN_WAIT.0"));
    assert!(next.contains("(*item).flags |= CMDQ_WAITING"));

    assert!(continue_item.contains("(*item).flags &= !CMDQ_WAITING"));
    assert!(!continue_item.contains("CMDQ_COMPLETION_PENDING"));
    assert!(!continue_item.contains("cmdq_finish_command"));
}

#[test]
fn pending_completion_finalizes_once_before_resuming_queue() {
    let complete = function("cmdq_complete_pending");

    assert!(complete.contains("retval.0 == cmd_retval::CMD_RETURN_WAIT.0"));
    let reject = position(complete, "return false;");
    let clear = position(complete, "(*item).flags &= !CMDQ_COMPLETION_PENDING;");
    let finish = position(
        complete,
        "cmdq_finish_command(item, retval, completion_client, false);",
    );
    let remove_group = position(complete, "cmdq_remove_group(item);");
    let release = position(complete, "cmdq_release_completion_client(item);");
    let resume = position(complete, "cmdq_continue(item);");
    let drain = position(complete, "cmdq_next(queue_client, io);");
    let release_queue_client = position(complete, "server_client_unref(queue_client);");

    assert!(reject < clear);
    assert!(clear < finish);
    assert!(finish < remove_group);
    assert!(remove_group < release);
    assert!(release < resume);
    assert!(resume < drain);
    assert!(drain < release_queue_client);
}

#[test]
fn executable_queue_state_suite_is_compiled_with_the_product_module() {
    assert!(CMD_QUEUE.contains("mod completion_behavior_tests"));
    assert!(CMD_QUEUE.contains("fn deferred_completion_exercises_real_queue_state_transitions"));
    assert!(CMD_QUEUE.contains("cmdq_next(client, &mut driver.io_context())"));
    assert!(CMD_QUEUE.contains("(*error_item).target.s = dangling"));
}
