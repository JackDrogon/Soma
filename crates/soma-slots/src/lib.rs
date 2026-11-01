//! Typed generational slot maps and companion values, using only `std`.
//!
//! Declare opaque identities with [`key_type!`], then let [`SlotMap`](slot_map::SlotMap) issue keys when storing
//! values. Removing
//! a value preserves its slot's generation; reusing the lowest free slot advances that generation, so a stale
//! key never reaches the replacement. Exhausted generations are permanently retired. Iteration visits slot
//! order, while key ordering compares generation first, then slot.
//!
//! [`CompanionSlots`](companion_slots::CompanionSlots) attaches values to keys from an issuer without retaining its values or issuing keys.
//! The caller explicitly takes an old companion before attaching a reused slot's new generation. Keys are
//! non-owning and local to the issuing map; different maps of the same key type may issue equal keys.
//!
//! # Examples
//!
//! ```
//! use soma_slots::companion_slots::CompanionSlots;
//! use soma_slots::key::Key;
//! use soma_slots::key_type;
//! use soma_slots::slot_map::SlotMap;
//!
//! key_type! {
//!     /// Identity of an item in its issuing map.
//!     struct ItemKey;
//! }
//!
//! let mut items = SlotMap::<ItemKey, &str>::new();
//! let mut labels = CompanionSlots::default();
//! let old = items.insert("first");
//! labels
//!     .register(old, "first label")
//!     .unwrap();
//! assert_eq!(items.remove(old), Some("first"));
//!
//! // Reusing storage never makes a stale key reach the replacement.
//! let new = items.insert("second");
//! assert_eq!(
//!     new.data()
//!         .slot(),
//!     old.data()
//!         .slot()
//! );
//! assert_ne!(
//!     new.data()
//!         .generation(),
//!     old.data()
//!         .generation()
//! );
//! assert_eq!(items.get(old), None);
//! assert!(items.is_removed(old));
//! assert_eq!(items.get(new), Some(&"second"));
//!
//! // Companion lifetime is explicit and independent of the issuer's removal.
//! assert_eq!(labels.take(old), Some("first label"));
//! labels
//!     .register(new, "second label")
//!     .unwrap();
//! assert_eq!(labels.get(new), Some(&"second label"));
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Values attached to keys another table issues: [`CompanionSlots`](companion_slots::CompanionSlots).
pub mod companion_slots;
/// Opaque typed keys: [`Key`](key::Key), [`KeyData`](key::KeyData) and the `key_type!` declaration macro.
pub mod key;
/// The generational slot table that issues keys: [`SlotMap`](slot_map::SlotMap).
pub mod slot_map;
