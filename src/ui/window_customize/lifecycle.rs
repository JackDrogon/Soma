use super::*;

const WINDOW_CUSTOMIZE_MENU_ITEMS: [(&[u8], Key); 11] = [
    (b"Select", Key::from_char('\r')),
    (b"Edit", Key::from_char('e')),
    (b"Expand", Key::RIGHT),
    (b"", Key::NONE),
    (b"Tag", Key::from_char('t')),
    (b"Tag All", Key::from_char('\u{14}')),
    (b"Tag None", Key::from_char('T')),
    (b"", Key::NONE),
    (b"Changed Only", Key::from_char('C')),
    (b"", Key::NONE),
    (b"Cancel", Key::from_char('q')),
];
pub static window_customize_mode: WindowModeDescriptor = {
    let mut descriptor = WindowModeDescriptor::native(
        c"options-mode",
        Some(WINDOW_CUSTOMIZE_DEFAULT_FORMAT),
        0,
        window_customize_init,
        window_customize_mode_teardown,
    );
    descriptor.resize = Some(window_customize_mode_resize);
    descriptor.update = Some(window_customize_mode_update);
    descriptor.key = Some(window_customize_mode_key);
    descriptor
};

pub(super) fn window_customize_height(_height: u32) -> u32 {
    return 12 as u32;
}
pub(super) const WINDOW_CUSTOMIZE_HELP_LINES: [&[u8]; 12] = [
    b"#[fg=themelightgrey]   Enter, s #[#{E:tree-mode-border-style},acs]x#[default] Set %1 value",
    b"#[fg=themelightgrey]          S #[#{E:tree-mode-border-style},acs]x#[default] Set global %1 value",
    b"#[fg=themelightgrey]          w #[#{E:tree-mode-border-style},acs]x#[default] Set window %1 value",
    b"#[fg=themelightgrey]          d #[#{E:tree-mode-border-style},acs]x#[default] Set to default value",
    b"#[fg=themelightgrey]          D #[#{E:tree-mode-border-style},acs]x#[default] Set tagged %1s to default value",
    b"#[fg=themelightgrey]          u #[#{E:tree-mode-border-style},acs]x#[default] Unset an %1",
    b"#[fg=themelightgrey]          U #[#{E:tree-mode-border-style},acs]x#[default] Unset tagged %1s",
    b"#[fg=themelightgrey]          a #[#{E:tree-mode-border-style},acs]x#[default] Change array key",
    b"#[fg=themelightgrey]          e #[#{E:tree-mode-border-style},acs]x#[default] Open %1 value in editor",
    b"#[fg=themelightgrey]          f #[#{E:tree-mode-border-style},acs]x#[default] Enter a filter",
    b"#[fg=themelightgrey]          C #[#{E:tree-mode-border-style},acs]x#[default] Toggle only changed items",
    b"#[fg=themelightgrey]          v #[#{E:tree-mode-border-style},acs]x#[default] Toggle information",
];
pub(super) fn window_customize_init(context: &mut ModeCtx<'_>, init: ModeInitArgs<'_>) -> bool {
    let target = init
        .target
        .expect("customize mode requires a command target");
    let arguments = init
        .arguments
        .expect("customize mode requires command arguments");
    let tree = ModeTree::for_mode::<CustomizeModeState>(context, Some(arguments), &WINDOW_CUSTOMIZE_MENU_ITEMS);
    let mut state = CustomizeModeState {
        pane: tree.pane_handle(),
        tree: tree.clone(),
        weak: Weak::new(),
        editor: None,
        presentation: CustomizePresentation::new(arguments.get(b'F')),
        prompt_flags: 0,
        menu_items: WINDOW_CUSTOMIZE_MENU_ITEMS,
        fs: *target,
        change: CustomizeChange::Unset,
    };
    if arguments.flag_count(b'y') != 0 {
        state.prompt_flags = PROMPT_ACCEPT;
    }
    let state = context.install_state(state, false);
    state
        .borrow_mut()
        .weak = Rc::downgrade(&state);
    tree.zoom(context.core(), Some(arguments));
    tree.rebuild(context.core());
    tree.draw(context.core());
    true
}

pub(super) fn window_customize_mode_teardown(context: &mut ModeCtx<'_>, _args: ()) {
    let state = context.state::<CustomizeModeState>();
    let (tree, editor) = {
        let mut state = state.borrow_mut();
        (
            state
                .tree
                .clone(),
            state
                .editor
                .take(),
        )
    };
    tree.close(context.core());
    if let Some(editor) = editor.as_deref() {
        spawn_cancel_editor(Some(editor));
    }
}

pub(super) fn window_customize_mode_resize(context: &mut ModeCtx<'_>, (sx, sy): (u32, u32)) {
    let tree = context
        .state::<CustomizeModeState>()
        .borrow()
        .tree
        .clone();
    tree.resize(context.core(), sx, sy);
}

pub(super) fn window_customize_mode_update(context: &mut ModeCtx<'_>, _args: ()) {
    window_customize_draw_waiting(context);
}
pub(super) fn window_customize_item_state(
    core: &CoreState,
    item: &CustomizeItem,
) -> Option<Rc<RefCell<CustomizeModeState>>> {
    let state = item
        .mode
        .upgrade()?;
    let tree = state
        .borrow()
        .tree
        .clone();
    if !tree.is_live(core) {
        return None;
    }
    Some(state)
}
