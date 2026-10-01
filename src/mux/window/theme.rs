use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColourComponent {
    Foreground,
    Background,
}

pub fn window_pane_get_bg(core: &CoreState, key: PaneKey) -> i32 {
    if let Some(colour) = core.with_registry(|registry| {
        registry
            .pane(key)
            .expect("theme pane disappeared")
            .control_colour(registry, ColourComponent::Background)
    }) {
        return colour.into();
    }
    let default_cell = TtyPaneStyle::new(core, key)
        .colours()
        .0;
    if !default_cell
        .background
        .is_default_or_terminal()
    {
        return default_cell
            .background
            .into();
    }
    core.with_registry(|registry| {
        registry
            .pane(key)
            .expect("theme pane disappeared")
            .client_colour(registry, ColourComponent::Background)
    })
    .map_or(-1, i32::from)
}

pub fn window_pane_get_fg(core: &CoreState, key: PaneKey) -> i32 {
    core.with_registry(|registry| {
        registry
            .pane(key)
            .expect("theme pane disappeared")
            .client_colour(registry, ColourComponent::Foreground)
    })
    .map_or(-1, i32::from)
}

pub fn window_pane_get_fg_control_client(core: &CoreState, key: PaneKey) -> i32 {
    core.with_registry(|registry| {
        registry
            .pane(key)
            .expect("theme pane disappeared")
            .control_colour(registry, ColourComponent::Foreground)
    })
    .map_or(-1, i32::from)
}

pub fn window_pane_get_theme(core: &CoreState, key: Option<PaneKey>) -> ClientTheme {
    let Some(key) = key else {
        return ClientTheme::THEME_UNKNOWN;
    };
    if let Some(theme) = core.with_registry(|registry| {
        registry
            .pane(key)
            .expect("theme pane disappeared")
            .client_theme(registry)
    }) {
        return theme;
    }
    match Colour::try_from(window_pane_get_bg(core, key)) {
        Ok(background) => background.background_theme(),
        Err(_) => ClientTheme::THEME_UNKNOWN,
    }
}

pub(crate) fn window_pane_send_theme_update(core: &CoreState, key: PaneKey) {
    let send_update = core.with_registry(|registry| {
        let pane = registry
            .pane(key)
            .expect("theme pane disappeared");
        if pane.has_exited()
            || !pane
                .flags
                .contains(PaneFlags::THEMECHANGED)
        {
            return false;
        }
        pane.with_screen(|screen| {
            screen
                .mode
                .contains(ScreenMode::THEME_UPDATES)
        })
    });
    if !send_update {
        return;
    }
    let theme = window_pane_get_theme(core, Some(key));
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(key)
            .expect("theme pane disappeared");
        pane.send_theme_update(theme);
    });
}
