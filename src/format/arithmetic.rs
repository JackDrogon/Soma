use super::*;
use crate::platform::parse_c_float;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArithmeticOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulus,
    Equal,
    NotEqual,
    GreaterThan,
    GreaterThanEqual,
    LessThan,
    LessThanEqual,
}

impl ArithmeticOperator {
    fn evaluate(self, left: f64, right: f64) -> f64 {
        match self {
            Self::Add => left + right,
            Self::Subtract => left - right,
            Self::Multiply => left * right,
            Self::Divide => left / right,
            Self::Modulus => left % right,
            Self::Equal => f64::from((left - right).abs() < 1e-9),
            Self::NotEqual => f64::from((left - right).abs() > 1e-9),
            Self::GreaterThan => f64::from(left > right),
            Self::GreaterThanEqual => f64::from(left >= right),
            Self::LessThan => f64::from(left < right),
            Self::LessThanEqual => f64::from(left <= right),
        }
    }
}

/// Arithmetic modifier evaluation over a borrowed recursive expander.
pub(super) struct ArithmeticExpander<'e, 'tree, 'core> {
    expander: &'e mut Expander<'tree, 'core>,
}

impl<'e, 'tree, 'core> ArithmeticExpander<'e, 'tree, 'core> {
    /// Borrows the engine for arithmetic operands and diagnostics.
    pub(super) fn new(expander: &'e mut Expander<'tree, 'core>) -> Self {
        Self {
            expander,
        }
    }

    /// Expands both operands, evaluates the operator and preserves C's numeric formatting.
    pub(super) fn expression(&mut self, modifier: &FormatModifier, input: &[u8]) -> Option<BString> {
        let operator = match modifier.argument(0) {
            b"+" => ArithmeticOperator::Add,
            b"-" => ArithmeticOperator::Subtract,
            b"*" => ArithmeticOperator::Multiply,
            b"/" => ArithmeticOperator::Divide,
            b"%" | b"m" => ArithmeticOperator::Modulus,
            b"==" => ArithmeticOperator::Equal,
            b"!=" => ArithmeticOperator::NotEqual,
            b">" => ArithmeticOperator::GreaterThan,
            b"<" => ArithmeticOperator::LessThan,
            b">=" => ArithmeticOperator::GreaterThanEqual,
            b"<=" => ArithmeticOperator::LessThanEqual,
            _ => {
                self.expander
                    .log(b"format_replace_expression", |message| {
                        message.bytes(b"expression has no valid operator: '");
                        message.bytes(modifier.argument(0));
                        message.bytes(b"'");
                    });
                return None;
            }
        };
        let uses_float = modifier
            .arguments()
            .get(1)
            .is_some_and(|flags| flags.contains(&b'f'));
        let mut precision = if uses_float { 2 } else { 0 };
        if let Some(argument) = modifier
            .arguments()
            .get(2)
        {
            precision =
                match strtonum(argument, -i64::from(FORMAT_MAX_PRECISION), i64::from(FORMAT_MAX_PRECISION)) {
                    Ok(precision) => precision as u32,
                    Err(error) => {
                        self.expander
                            .log(b"format_replace_expression", |message| {
                                message.bytes(b"expression precision ");
                                message.bytes(error.as_bytes());
                                message.bytes(b": ");
                                message.bytes(argument);
                            });
                        return None;
                    }
                };
        }
        let Some((left, right)) = self
            .expander
            .expand_choice(input)
        else {
            self.expander
                .log(b"format_replace_expression", |message| message.bytes(b"expression syntax error"));
            return None;
        };
        let left = c_string_bytes(&left);
        let right = c_string_bytes(&right);
        let Some(mut left_number) = parse_c_float(left) else {
            self.expander
                .log(b"format_replace_expression", |message| {
                    message.bytes(b"expression left side is invalid: ");
                    message.bytes(left);
                });
            return None;
        };
        let Some(mut right_number) = parse_c_float(right) else {
            self.expander
                .log(b"format_replace_expression", |message| {
                    message.bytes(b"expression right side is invalid: ");
                    message.bytes(right);
                });
            return None;
        };
        if !uses_float {
            left_number = left_number as i64 as f64;
            right_number = right_number as i64 as f64;
        }
        self.expander
            .log(b"format_replace_expression", |message| {
                message.bytes(b"expression left side is: ");
                append_fixed_float(message, precision, left_number);
            });
        self.expander
            .log(b"format_replace_expression", |message| {
                message.bytes(b"expression right side is: ");
                append_fixed_float(message, precision, right_number);
            });
        let result = operator.evaluate(left_number, right_number);
        let displayed = if uses_float { result } else { result as i64 as f64 };
        let value = composed_value(|message| append_fixed_float(message, precision, displayed));
        self.expander
            .log(b"format_replace_expression", |message| {
                message.bytes(b"expression result is ");
                message.bytes(&value);
            });
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use crate::format::test_support::tree;

    mod expressions {
        use super::*;

        /// Given fractional operands, when integer arithmetic is selected, then both operands truncate first.
        #[test]
        fn integer_operands_truncate_before_calculation() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            // When
            let result = tree.expand(b"#{e/+:2.9,3.9}");
            // Then
            assert_eq!(result, b"5", "{result:?}");
        }

        /// Given float division by zero, when expanded, then the signed infinity spelling is preserved.
        #[test]
        fn division_by_zero_keeps_float_infinity() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for (input, expected) in [
                (b"#{e|/|f:1,0}".as_slice(), b"inf".as_slice()),
                (b"#{e|/|f:-1,0}".as_slice(), b"-inf".as_slice()),
            ] {
                // When
                let result = tree.expand(input);
                // Then
                assert_eq!(result.as_slice(), expected, "input {input:?}: {result:?}");
            }
        }

        /// Given a halfway float and explicit precision, when formatted, then ties round to even.
        #[test]
        fn float_precision_keeps_rounding_and_trailing_zeroes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for (input, expected) in [
                (b"#{e|+|f|1:1.25,0}".as_slice(), b"1.2".as_slice()),
                (b"#{e|+|f:1,2}".as_slice(), b"3.00".as_slice()),
            ] {
                // When
                let result = tree.expand(input);
                // Then
                assert_eq!(result.as_slice(), expected, "input {input:?}: {result:?}");
            }
        }

        /// Given an invalid operand or operator, when expanded, then the expression contributes no bytes.
        #[test]
        fn invalid_expressions_keep_the_surrounding_output() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for input in [b"head#{e/+:no,2}tail".as_slice(), b"head#{e/x:1,2}tail".as_slice()] {
                // When
                let result = tree.expand(input);
                // Then
                assert_eq!(result, b"headtail", "input {input:?}: {result:?}");
            }
        }

        /// Given C numeric spellings, when operands are read, then hex and empty values stay accepted.
        #[test]
        fn c_numeric_spellings_keep_their_byte_contract() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for (input, expected) in [
                (b"#{e/+:0x1p2,2}".as_slice(), b"6".as_slice()),
                (b"#{e/+:,2}", b"2"),
                (b"#{e/+: 2,3}", b"5"),
                (b"head#{e/+:2 ,3}tail", b"headtail"),
                (b"head#{e/+:2\xff,3}tail", b"headtail"),
            ] {
                // When
                let actual = tree.expand(input);
                // Then
                assert_eq!(actual.as_slice(), expected, "input {input:?}: {actual:?}");
            }
        }

        /// Given libc float spellings, when expanded, then special values and parse boundaries stay unchanged.
        #[test]
        fn libc_float_classes_keep_their_output_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut tree = tree(&core);
            for (input, expected) in [
                (b"#{e|+|f:0x1.8p+2,0}".as_slice(), b"6.00".as_slice()),
                (b"#{e|+|f:\t\n\x0b\x0c\r +2.5,0}", b"2.50"),
                (b"#{e|+|f:-2.5,0}", b"-2.50"),
                (b"#{e|+|f:INF,0}", b"inf"),
                (b"#{e|+|f:-infinity,0}", b"-inf"),
                (b"#{e|+|f:nan(payload),0}", b"nan"),
                (b"#{e|+|f:1e9999,0}", b"inf"),
                (b"#{e|+|f:1e-9999,0}", b"0.00"),
                (b"#{e|+|f:,0}", b"0.00"),
                (b"head#{e|+|f: ,0}tail", b"headtail"),
                (b"head#{e|+|f:2.5suffix,0}tail", b"headtail"),
                (b"head#{e|+|f:1e+,0}tail", b"headtail"),
                (b"head#{e|+|f:+,0}tail", b"headtail"),
                (b"head#{e|+|f:0,2\xff}tail", b"headtail"),
            ] {
                // When
                let actual = tree.expand(input);
                // Then
                assert_eq!(actual.as_slice(), expected, "input {input:?}: {actual:?}");
            }
        }
    }
}
