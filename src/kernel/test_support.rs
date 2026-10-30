use super::colour::{AnsiColour, Colour, ThemeColour};
use super::link::LinkId;
use super::packed_char::{CharacterTable, PackedUtf8Char};
use super::style::{StyleLinkSnapshot, StyleLinks};
use super::utf8::TextDiagnostics;
use crate::text::utf8::Utf8Char;
use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;

/// The rejection `CompanionSlots::register` returns, for tests of crates that may not depend on `soma-slots`; production
/// code never names it.
pub use soma_slots::CompanionError;

/// Packs `character` into `table` without the blank fallback production uses, so a test sees registry exhaustion
/// as `None`.
pub fn pack<D: TextDiagnostics>(table: &CharacterTable<D>, character: &Utf8Char) -> Option<PackedUtf8Char> {
    table.pack(character)
}

/// Isolated raw targets for parser tests; escaping and eviction belong to emulator tests.
#[derive(Default)]
pub struct StyleLinkFixture {
    targets: RefCell<Vec<Rc<[u8]>>>,
    traces: RefCell<Vec<Vec<u8>>>,
}

impl StyleLinkFixture {
    /// The style text of every parse traced so far, in order.
    pub fn traces(&self) -> Ref<'_, Vec<Vec<u8>>> {
        self.traces
            .borrow()
    }
}

impl StyleLinks for StyleLinkFixture {
    type Snapshot = Rc<[u8]>;

    fn put(&self, uri: &[u8]) -> Option<LinkId> {
        let mut targets = self
            .targets
            .borrow_mut();
        let index = match targets
            .iter()
            .position(|target| target.as_ref() == uri)
        {
            Some(index) => index,
            None => {
                targets.push(Rc::from(uri));
                targets.len() - 1
            }
        };
        Some(LinkId::try_from((index + 1) as u32).unwrap())
    }

    fn resolve(&self, id: LinkId) -> Option<Self::Snapshot> {
        self.targets
            .borrow()
            .get(u32::from(id) as usize - 1)
            .cloned()
    }

    fn trace_parse(&self, text: &[u8]) {
        self.traces
            .borrow_mut()
            .push(text.to_vec());
    }
}

impl StyleLinkSnapshot for [u8] {
    fn uri(&self) -> &[u8] {
        self
    }
}

/// Creates an independent link fixture without an emulator registry.
pub fn style_links() -> StyleLinkFixture {
    StyleLinkFixture::default()
}

/// Every colour except the 16.7M RGB values, which are sampled.
pub fn sample_colours() -> Vec<Colour> {
    let mut colours = vec![Colour::Default, Colour::Terminal];
    colours.extend(AnsiColour::ALL.map(Colour::Basic));
    colours.extend(AnsiColour::ALL.map(Colour::Bright));
    colours.extend((0..=255).map(Colour::Palette));
    colours.extend(ThemeColour::ALL.map(Colour::Theme));
    colours.extend(
        [(0, 0, 0), (0xff, 0xff, 0xff), (0x0a, 0xb0, 0xff), (0x12, 0x34, 0x56)]
            .map(|(red, green, blue)| Colour::Rgb(red, green, blue)),
    );
    colours
}

/// Drop counter shared by the kernel's owner-container tests.
#[derive(Debug)]
pub struct Fixture {
    drops: Rc<Cell<usize>>,
}

impl Fixture {
    /// A value that counts its drop into `drops`.
    pub fn new(drops: Rc<Cell<usize>>) -> Self {
        Self {
            drops,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.drops
            .set(
                self.drops
                    .get()
                    + 1,
            );
    }
}
