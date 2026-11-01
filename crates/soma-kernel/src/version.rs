/// Port of `getversion()`: the fixed upstream version bytes used by CLI and format output.
pub fn getversion() -> &'static [u8] {
    b"next-3.9"
}
