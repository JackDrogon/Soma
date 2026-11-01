/// Flags, minimum byte width and E/O modifier for one strftime conversion.
/// Zero-valued fields mean the default rules; width is capped at the glibc integer limit.
#[derive(Clone, Copy, Default)]
pub(super) struct Spec {
    pub pad: u8,
    pub width: usize,
    pub uppercase: bool,
    pub swap_case: bool,
    pub modifier: u8,
}

impl Spec {
    /// Consumes glibc flags, decimal width and one E/O modifier after a percent byte.
    /// Advances `position` to the conversion byte or input end without consuming that byte.
    pub(super) fn parse(format: &[u8], position: &mut usize) -> Self {
        let mut spec = Self::default();
        while let Some(&flag) = format.get(*position) {
            match flag {
                b'-' | b'_' | b'0' => spec.pad = flag,
                b'^' => spec.uppercase = true,
                b'#' => spec.swap_case = true,
                _ => break,
            }
            *position += 1;
        }
        while let Some(&digit) = format.get(*position) {
            if !digit.is_ascii_digit() {
                break;
            }
            spec.width = (spec.width * 10 + usize::from(digit - b'0')).min(i32::MAX as usize);
            *position += 1;
        }
        if let Some(&modifier @ (b'E' | b'O')) = format.get(*position) {
            spec.modifier = modifier;
            *position += 1;
        }
        spec
    }
}
