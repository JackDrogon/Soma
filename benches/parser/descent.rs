// Private parser child: return the owned tree so Criterion can destroy it after stopping the timer.

use super::tree::ParseArgument;
use super::*;

/// Exact, non-rendered AST comparison, used only by untimed preflight.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Node {
    Command(usize, usize),
    Text(Vec<u8>),
    Block(usize, usize),
}

pub(crate) struct Input<'a> {
    context: Context<'a>,
    source: Option<Source<'a>>,
}

impl<'a> Input<'a> {
    pub(crate) fn new(core: &'a CoreState, bytes: &'a [u8], input: &'a CommandParseInput) -> Self {
        Self {
            context: Context::new(core, input),
            source: Some(Source::buffer(bytes)),
        }
    }

    pub(crate) fn parse(&mut self) -> crate::error::Result<Ast> {
        let source = self
            .source
            .take()
            .expect("one parse per prepared input");
        self.context
            .parse(source)
            .map(Ast)
    }
}

/// The field stays private so the pure-parser routine cannot accidentally build a CmdList.
pub(crate) struct Ast(ParseTree);

/// A fresh raw AST and build context; prepare this before starting the build timer.
pub(crate) struct BuildInput<'a> {
    context: Context<'a>,
    commands: Option<ParseTree>,
}

impl<'a> BuildInput<'a> {
    pub(crate) fn new(
        core: &'a CoreState,
        bytes: &'a [u8],
        input: &'a CommandParseInput,
    ) -> crate::error::Result<Self> {
        let ast = Input::new(core, bytes, input).parse()?;
        Ok(Self {
            context: Context::new(core, input),
            commands: Some(ast.0),
        })
    }

    pub(crate) fn build(&mut self) -> crate::error::Result<CmdList> {
        let commands = self
            .commands
            .take()
            .expect("one build per prepared AST");
        self.context
            .build(commands)
    }
}

impl Ast {
    pub(crate) fn topology(&self) -> Vec<Node> {
        let mut nodes = Vec::new();
        let tree = &self.0;
        let mut pending = vec![(
            tree.root
                .clone(),
            0,
        )];
        while let Some((commands, depth)) = pending.pop() {
            for command in &tree.commands[commands] {
                nodes.push(Node::Command(
                    depth,
                    command
                        .words
                        .len(),
                ));
                for argument in &tree.arguments[command
                    .words
                    .clone()]
                {
                    match argument {
                        ParseArgument::Value(ArgValue::String(text)) => nodes.push(Node::Text(text.to_vec())),
                        ParseArgument::Commands(block) => {
                            nodes.push(Node::Block(depth + 1, block.len()));
                            pending.push((block.clone(), depth + 1));
                        }
                        ParseArgument::Value(ArgValue::Commands(_)) => {
                            unreachable!("buffer parsing does not hold CmdList")
                        }
                        ParseArgument::Empty | ParseArgument::Value(ArgValue::None) => {
                            unreachable!("preflight precedes building")
                        }
                    }
                }
            }
        }
        nodes
    }
}
