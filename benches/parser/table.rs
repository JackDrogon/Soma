//! Adapter for the frozen table parser; lexer, tables and reductions remain unchanged.

use soma_command::parser::command_parse_input::CommandParseInput;
use soma_kernel::error::Result;

use super::{CoreState, ParseArgument, ParseCommand, ParseContext, ParseSource, ParserInput};
use crate::support::ParserNode as Node;

pub(crate) struct Input<'a> {
    context: ParserInput<'a>,
    source: Option<ParseSource<'a>>,
}

impl<'a> Input<'a> {
    pub(crate) fn new(core: &'a CoreState, bytes: &'a [u8], input: &'a CommandParseInput) -> Self {
        Self {
            context: ParserInput::new(core, input),
            source: Some(ParseSource::Buffer {
                bytes,
                offset: 0,
            }),
        }
    }

    pub(crate) fn parse(&mut self) -> Result<Ast> {
        let source = self
            .source
            .take()
            .expect("one parse per prepared input");
        ParseContext::parse(source, &mut self.context).map(Ast)
    }
}

pub(crate) struct Ast(Vec<ParseCommand>);

impl Ast {
    pub(crate) fn topology(&self) -> Vec<Node> {
        let mut nodes = Vec::new();
        let mut pending = vec![(
            self.0
                .as_slice(),
            0,
        )];
        while let Some((commands, depth)) = pending.pop() {
            for command in commands {
                nodes.push(Node::Command(
                    depth,
                    command
                        .arguments
                        .len(),
                ));
                for argument in &command.arguments {
                    match argument {
                        ParseArgument::String(text) => nodes.push(Node::Text(text.to_vec())),
                        ParseArgument::Commands(block) => {
                            nodes.push(Node::Block(depth + 1, block.len()));
                            pending.push((block, depth + 1));
                        }
                        ParseArgument::ParsedCommands(_) => unreachable!("buffer parsing does not hold CmdList"),
                    }
                }
            }
        }
        nodes
    }
}
