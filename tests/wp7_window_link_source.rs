const WINDOW: &str = include_str!("../src/mux/window.rs");

fn function(name: &str) -> &'static str {
    let needle = format!("fn {name}(");
    let start = WINDOW
        .find(&needle)
        .unwrap_or_else(|| panic!("missing `{needle}`"));
    let open = start + WINDOW[start..].find('{').unwrap();
    let mut depth = 0;

    for (offset, byte) in WINDOW.as_bytes()[open..].iter().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &WINDOW[start..=open + offset];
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
fn swapped_winlinks_preserve_their_authoritative_key() {
    let current_key = function("winlink_current_window_key");
    let pointer = position(current_key, "let w = (*wl).window;");
    let key = position(current_key, "let key = (*wl).window_key.expect(");
    let validate = position(current_key, "window_model_for_key(w, key)");
    assert!(pointer < key);
    assert!(key < validate);
    assert!(!current_key.contains("(*wl).window_key ="));

    for (source, link, target) in [
        (
            include_str!("../src/command/cmd_swap_window.rs"),
            "wl_dst",
            "w_src",
        ),
        (
            include_str!("../src/command/cmd_swap_window.rs"),
            "wl_src",
            "w_dst",
        ),
        (
            include_str!("../src/ui/window_tree.rs"),
            "other_winlink",
            "cur_window",
        ),
        (
            include_str!("../src/ui/window_tree.rs"),
            "cur_winlink",
            "other_window",
        ),
    ] {
        assert!(source.contains(&format!(
            "(*{link}).window = {target};\n    (*{link}).window_key = (*{target}).key;"
        )));
    }

    let set = function("winlink_set_window");
    assert!(set.contains("let old_key = winlink_current_window_key(wl);"));

    let remove = function("winlink_remove");
    assert!(remove.contains("let key = winlink_current_window_key(wl);"));
}
