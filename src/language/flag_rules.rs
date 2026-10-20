use std::ffi::CStr;

/// Compiled template rules shared by the command registry, replacing `args_parse_flags()`'s lookup.
/// Only ASCII alphanumeric flags reach these raw-byte masks; the first template occurrence wins.
#[derive(Clone, Copy)]
pub(crate) struct FlagRules {
    known: u128,
    takes_value: u128,
    optional_value: u128,
}

impl FlagRules {
    /// Returns the mask of recognized ASCII flags.
    pub(crate) fn known(&self) -> u128 {
        self.known
    }

    /// Returns the mask of flags that accept a value.
    pub(crate) fn takes_value(&self) -> u128 {
        self.takes_value
    }

    /// Returns the mask of flags whose value may be omitted.
    pub(crate) fn optional_value(&self) -> u128 {
        self.optional_value
    }

    /// Compiles a static template without allocation, preserving `args_parse_flags()`'s first-match rule.
    /// Non-alphanumeric template bytes do not become flags; colons affect only the preceding occurrence.
    pub(crate) const fn new(template: &CStr) -> Self {
        let template = template.to_bytes();
        let mut rules = Self {
            known: 0,
            takes_value: 0,
            optional_value: 0,
        };
        let mut index = 0;
        // Step 1: inspect occurrences in template order so the first spelling wins.
        while index < template.len() {
            let flag = template[index];
            index += 1;
            if !flag.is_ascii_alphanumeric() {
                continue;
            }
            let bit = 1 << flag;
            // Linear lookup used the first occurrence, even if a later one has different colons.
            if rules.known & bit != 0 {
                continue;
            }
            rules.known |= bit;
            // Step 2: attach value requirements only to this first occurrence, not later duplicates.
            if index < template.len() && template[index] == b':' {
                rules.takes_value |= bit;
                if index + 1 < template.len() && template[index + 1] == b':' {
                    rules.optional_value |= bit;
                }
            }
        }
        rules
    }
}
