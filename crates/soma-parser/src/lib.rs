//! Resumable command-language parsing, with caller-owned evaluation and output boundaries.
#![feature(portable_simd)]

pub mod context;
pub mod grammar;
pub mod lexer;
pub mod parse_tree;

#[cfg(test)]
mod test_fixtures;
