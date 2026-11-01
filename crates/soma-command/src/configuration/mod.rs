/// Config diagnostics collected while loading and their delivery to clients (tmux `cfg_*_causes`).
pub mod causes;
/// Config text parsing and insertion of its commands into the queue (tmux `load_cfg*`).
pub mod load;
/// Startup configuration loading, command barriers and completion ordering from tmux `cfg.c`.
pub mod startup;
