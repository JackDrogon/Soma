use crate::config::options::OptionScope;

/// The exact global or live local option store selected for a monitored hook.
/// Replaces `hooks_data.oo` without retaining an option-store borrow across callbacks.
#[derive(Clone, Copy)]
pub(super) enum HookOptionTarget {
    Global(OptionScope),
    Local(OptionScope),
}
