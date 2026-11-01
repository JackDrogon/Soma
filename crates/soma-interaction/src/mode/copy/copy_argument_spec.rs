use soma_kernel::error::Result;
use soma_language::args::Args;
use soma_language::argument_parse_spec::ArgumentParseSpec;

/// Copy-controller flag grammar and positional bounds, independent of the command parser.
#[derive(Clone, Copy)]
pub(crate) struct CopyArgumentSpec {
    pub template: &'static str,
    pub lower: u32,
    pub upper: u32,
}

/// Projects copy-owned grammar onto the language parser without special argument callbacks.
fn copy_argument_parse_spec(spec: CopyArgumentSpec) -> ArgumentParseSpec {
    ArgumentParseSpec {
        template: spec.template,
        lower: spec.lower,
        upper: spec.upper,
        cb: None,
    }
}

/// Copies values only at the original copy dispatch parse point; binding flags remain borrowed.
pub(super) fn parse_copy(args: &Args, spec: CopyArgumentSpec, command_name: &[u8]) -> Result<Args> {
    let mut values = args
        .values()
        .to_vec();
    copy_argument_parse_spec(spec).parse(&mut values, command_name, b"")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copy-mode grammar keeps its bounds and never enables special positional callbacks.
    #[test]
    fn copy_grammar_projects_without_special_callbacks() {
        let spec = CopyArgumentSpec {
            template: "CP",
            lower: 0,
            upper: 2,
        };
        let parsed = copy_argument_parse_spec(spec);
        assert_eq!(parsed.template, spec.template);
        assert_eq!((parsed.lower, parsed.upper), (spec.lower, spec.upper));
        assert!(
            parsed
                .cb
                .is_none()
        );
    }
}
