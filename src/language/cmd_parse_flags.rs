bitflags::bitflags! {
    /// Shared command and configuration parsing rules, with tmux's bit values.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct CmdParseFlags: u32 {
        const QUIET = 0x1;
        const PARSE_ONLY = 0x2;
        const NO_ALIAS = 0x4;
        const VERBOSE = 0x8;
        const ONE_GROUP = 0x10;
    }
}
