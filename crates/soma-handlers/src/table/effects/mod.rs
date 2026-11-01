//! Queue and interaction rules observed through a real command's effect. They need the real execution table, which
//! only the command handler layer binds, so they run here rather than beside the rule they check; each file mirrors
//! the module whose rule it witnesses.

pub(crate) mod key_dispatch;
pub(crate) mod mode;
pub(crate) mod prompt;
pub(crate) mod queue_item_handle;
pub(crate) mod queues;
