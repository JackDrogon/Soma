use super::*;
use crate::ui::window_panes::WindowPanesFlags;

pub(crate) type ModeCallback<Args, Output = ()> = for<'a> fn(&mut ModeCtx<'a>, Args) -> Output;
pub(crate) type ModeInit = for<'root, 'args> fn(&mut ModeCtx<'root>, ModeInitArgs<'args>) -> bool;
pub(crate) type ModeKeyCallback = for<'root, 'args> fn(&mut ModeCtx<'root>, ModeKeyArgs<'args>);
pub(crate) type ModeCommandCallback = for<'root, 'args> fn(&mut ModeCtx<'root>, ModeCommandArgs<'args>);
pub(crate) type ModeFormatsCallback = for<'root, 'tree> fn(&mut ModeCtx<'root>, &'tree mut FormatTree);

pub(crate) struct ModeInitArgs<'a> {
    pub(crate) item: Option<QueueItemId>,
    pub(crate) target: Option<&'a FindState>,
    pub(crate) arguments: Option<&'a mut Args>,
}

pub(crate) struct ModeKeyArgs<'a> {
    pub(crate) client: Option<ClientKey>,
    pub(crate) key: Key,
    pub(crate) mouse: Option<&'a mut MouseEvent>,
}

pub(crate) struct ModeCommandArgs<'a> {
    pub(crate) client: Option<ClientKey>,
    pub(crate) session: Option<SessionKey>,
    pub(crate) winlink: Option<WinLinkKey>,
    pub(crate) arguments: &'a Args,
    pub(crate) mouse: Option<&'a mut MouseEvent>,
}

/// Immutable metadata and initializer; its address identifies a mode across panes.
pub struct WindowModeDescriptor {
    pub name: &'static CStr,
    pub default_format: Option<&'static CStr>,
    pub(crate) flags: WindowPanesFlags,
    pub(crate) init: ModeInit,
    pub(crate) free: ModeCallback<()>,
    pub(crate) resize: Option<ModeCallback<(u32, u32)>>,
    pub(crate) update: Option<ModeCallback<()>>,
    pub(crate) style_changed: Option<ModeCallback<()>>,
    pub(crate) key: Option<ModeKeyCallback>,
    pub(crate) key_table: Option<ModeCallback<(), &'static CStr>>,
    pub(crate) command: Option<ModeCommandCallback>,
    pub(crate) formats: Option<ModeFormatsCallback>,
    pub(crate) screen: Option<ModeCallback<(), Rc<Screen>>>,
}

impl WindowModeDescriptor {
    /// Creates metadata for a mode whose initializer directly owns its Rust state.
    pub(crate) const fn native(
        name: &'static CStr,
        default_format: Option<&'static CStr>,
        flags: WindowPanesFlags,
        init: ModeInit,
        free: ModeCallback<()>,
    ) -> Self {
        Self {
            name,
            default_format,
            flags,
            init,
            free,
            resize: None,
            update: None,
            style_changed: None,
            key: None,
            key_table: None,
            command: None,
            formats: None,
            screen: None,
        }
    }
}
