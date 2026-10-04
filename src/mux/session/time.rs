pub use jiff::Timestamp as SessionTime;

#[cfg(test)]
mod tests {
    use super::*;

    mod ordering {
        use super::*;

        /// Given two samples in the same second, when compared, then microseconds determine their order.
        #[test]
        fn wall_clock_order_retains_microseconds() {
            // Given
            let earlier = SessionTime::new(123, 1_000).unwrap();
            let later = SessionTime::new(123, 2_000).unwrap();

            // When / Then
            assert!(earlier < later, "{earlier:?} is not before {later:?}");
            assert_eq!((later.as_second(), later.subsec_microsecond()), (123, 2), "sample {later:?}");
        }
    }
}
