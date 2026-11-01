// The fixed Linux baseline's <paths.h> values (`_PATH_BSHELL`, …) that tmux uses.
/// Fallback command shell from the fixed Linux `_PATH_BSHELL` value.
pub const PATH_BSHELL: &str = "/bin/sh";
/// Default executable search path from Linux `_PATH_DEFPATH`, used when preparing pane environments.
pub const PATH_DEFPATH: &str = "/usr/bin:/bin";
/// Temporary directory from Linux `_PATH_TMP`, including the trailing slash used for editor jobs.
pub const PATH_TMP: &str = "/tmp/";
/// Controlling-terminal device path from Linux `_PATH_TTY`, recognized during client terminal setup.
pub const PATH_TTY: &str = "/dev/tty";
