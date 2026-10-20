use std::ffi::CStr;

// The fixed Linux baseline's <paths.h> values (`_PATH_BSHELL`, …) that tmux uses. They are C strings because the
// shell path is also the exec fallback.
pub const PATH_BSHELL: &CStr = c"/bin/sh";
pub const PATH_DEFPATH: &CStr = c"/usr/bin:/bin";
pub const PATH_TMP: &CStr = c"/tmp/";
pub const PATH_TTY: &CStr = c"/dev/tty";

#[cfg(test)]
mod tests {
    use super::PATH_BSHELL;
    use crate::config::options::OptionDef;

    /// Given the fixed Linux shell, when the option default is read, then both boundaries use `/bin/sh`.
    #[test]
    fn shell_option_default_is_the_platform_shell() {
        let definition = OptionDef::find(b"default-shell").expect("default-shell is in the option table");
        let default = definition
            .default_string
            .expect("a string option has a default");
        assert_eq!(default.as_bytes(), PATH_BSHELL.to_bytes());
        assert_eq!(default, "/bin/sh", "the option shell changed");
        assert_eq!(PATH_BSHELL.to_bytes_with_nul(), b"/bin/sh\0", "the exec shell changed");
    }

    mod input_buffer_default {
        use super::OptionDef;
        use crate::kernel::input_limit::INPUT_BUF_DEFAULT_SIZE;

        /// Given default input limits, when the schema and parser are queried, then both use one MiB.
        #[test]
        fn option_and_parser_keep_the_same_byte_limit() {
            // Given / When
            let definition = OptionDef::find(b"input-buffer-size").expect("input buffer option exists");
            // Then
            assert_eq!(definition.default_number, 1_048_576, "the option default changed");
            assert_eq!(definition.minimum, 1_048_576, "the minimum allocation changed");
            assert_eq!(INPUT_BUF_DEFAULT_SIZE, 1_048_576, "the parser limit changed");
        }
    }
}
