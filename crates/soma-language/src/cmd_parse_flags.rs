bitflags::bitflags! {
    /// Shared command and configuration parsing rules, with tmux's bit values.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct CmdParseFlags: u32 {
        /// Suppresses missing-file and glob diagnostics when loading configuration sources.
        const QUIET = 0x1;
        /// Validates configuration without applying assignments or enqueueing its commands.
        const PARSE_ONLY = 0x2;
        /// Skips configured command-alias expansion, including while building an alias's own commands.
        const NO_ALIAS = 0x4;
        /// Requests parsed command-group diagnostics when a queue item provides an output destination.
        const VERBOSE = 0x8;
        /// Keeps commands on different source lines in one command group.
        const ONE_GROUP = 0x10;
    }
}
