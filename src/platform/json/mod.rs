mod node;
mod parser;

pub use node::Node;
pub use parser::parse;

const PARSE_DEPTH_MAX: usize = 200;
