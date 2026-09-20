const WINDOW: &str = include_str!("../src/mux/window.rs");

fn section(start: &str, end: &str) -> &'static str {
    WINDOW
        .split_once(start)
        .expect("missing function")
        .1
        .split_once(end)
        .expect("missing function boundary")
        .0
}

#[test]
fn parent_dependent_cleanup_precedes_async_pane_release() {
    let destroy = section(
        "fn window_pane_destroy(",
        "unsafe fn window_pane_prepare_destroy(",
    );
    let cleanup = destroy.find("window_pane_prepare_destroy(wp);").unwrap();
    let close = destroy.find("window_pane_request_final_free(wp)").unwrap();
    assert!(cleanup < close);

    let prepare = section(
        "fn window_pane_prepare_destroy(",
        "unsafe fn window_pane_finish_destroy(",
    );
    for cleanup in [
        "window_pane_clear_prompt(wp)",
        "window_pane_free_modes(wp)",
        "screen_write_clear_dirty(wp)",
        "input_free((*wp).ictx)",
        "event_release(&raw mut (*wp).resize_timer)",
        "event_release(&raw mut (*wp).sync_timer)",
        "event_release(&raw mut (*wp).sb_auto_timer)",
    ] {
        assert!(
            prepare.contains(cleanup),
            "missing synchronous cleanup: {cleanup}"
        );
    }
    let finish = section(
        "fn window_pane_finish_destroy(",
        "unsafe extern \"C\" fn window_pane_free(",
    );
    assert!(finish.contains("window_pane_remove_ref("));
    assert!(!finish.contains("(*wp).window"));
    assert!(!finish.contains("window_pane_free_modes("));

    let pump = section(
        "fn window_pane_lifecycle_dispatch(",
        "pub unsafe extern \"C\" fn window_pane_set_event(",
    );
    assert!(
        pump.find("(*wp).flags & PANE_DESTROYED == 0").unwrap()
            < pump.find("(*(*wp).window).pending_lifecycle").unwrap()
    );
}
