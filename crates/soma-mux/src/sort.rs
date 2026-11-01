use std::cmp::Reverse;
use std::collections::BTreeMap;

use bstr::BString;
use soma_kernel::model_key::{PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::sort::{Primary, Rank, SortCriteria, SortOrder, keys_from_ranks};

use crate::model_registry::ModelRegistry;
use crate::mux_state::MuxState;

/// Returns indexed sessions in tmux's byte-name, primary and reverse order.
/// Captures owned comparison values in one registry borrow, which ends before sorting;
/// detached session storage is excluded and model storage is not reordered.
///
/// # Panics
/// Panics if an indexed session is missing, on an exclusive registry borrow conflict,
/// or on any nested model borrow in debug builds.
pub fn sort_get_sessions(mux: &MuxState, criteria: &SortCriteria) -> Vec<SessionKey> {
    let ranked = {
        let registry = mux.borrow_registry();
        rank_keys(session_keys_by_name(&registry), &registry, criteria, session_rank)
    };
    keys_from_ranks(ranked, criteria)
}

/// Builds owned comparison snapshots in input order during one registry borrow.
/// Calls the supplied rank function once per key; keys must satisfy its liveness
/// requirements. Sorting and criterion reversal are left to the caller.
pub fn rank_keys<K: Copy>(
    keys: Vec<K>,
    registry: &ModelRegistry,
    criteria: &SortCriteria,
    rank: impl Fn(&ModelRegistry, K, &SortCriteria) -> Rank,
) -> Vec<(K, Rank)> {
    let mut ranked = Vec::with_capacity(keys.len());
    for key in keys {
        ranked.push((key, rank(registry, key, criteria)));
    }
    ranked
}

/// Snapshots publicly indexed sessions in raw byte-name order, excluding detached storage.
/// Mirrors the session traversal in `sort_get_sessions()`; indexed owners must be live.
pub(crate) fn session_keys_by_name(registry: &ModelRegistry) -> Vec<SessionKey> {
    let mut keys = Vec::new();
    let mut key = registry.first_session_key();
    while let Some(current) = key {
        let name = {
            let session = registry.session(current);
            let session = session.expect("listed session");
            BString::from(session.name())
        };
        keys.push(current);
        key = registry.next_session_key(&name);
    }
    keys
}

/// Captures `sort_session_cmp()`'s primary value and owned byte-name tie breaker.
/// Requires a registered session. Activity is newest first; unsupported criteria
/// compare names only, and reversal is applied later by the sorting caller.
pub(crate) fn session_rank(registry: &ModelRegistry, key: SessionKey, criteria: &SortCriteria) -> Rank {
    let session = registry.session(key);
    let session = session.expect("listed session");
    let id = session.id();
    let created = session.creation_time();
    let active = session.activity_time();
    let name = BString::from(session.name());
    // Activity is newest first; the criteria reverse the finished order.
    let primary = match criteria.order() {
        SortOrder::SORT_INDEX => Primary::U32(id.get()),
        SortOrder::SORT_CREATION => Primary::Created(created),
        SortOrder::SORT_ACTIVITY => Primary::Activity(Reverse(active)),
        _ => Primary::Empty,
    };
    (primary, name)
}

/// Captures `sort_winlink_cmp()`'s session index or window metadata with a name tie breaker.
/// The link and its live window must exist. Activity is newest first; size is cell
/// area, unsupported criteria compare names only, and reversal is left to the caller.
pub fn winlink_rank(registry: &ModelRegistry, key: WinLinkKey, criteria: &SortCriteria) -> Rank {
    let (index, window_key) = {
        let winlink = registry
            .winlink(key)
            .expect("listed winlink");
        (
            winlink.index(),
            winlink
                .window_key()
                .expect("linked window"),
        )
    };
    let window = registry.window(window_key);
    let window = window.expect("linked window");
    let created = window.creation_time();
    let active = window.activity_time();
    let size = window.size();
    let area = size.width * size.height;
    let name = BString::from(window.name());
    let primary = match criteria.order() {
        SortOrder::SORT_INDEX => Primary::I32(index),
        SortOrder::SORT_CREATION => Primary::Created(created),
        SortOrder::SORT_ACTIVITY => Primary::Activity(Reverse(active)),
        SortOrder::SORT_SIZE => Primary::U32(area),
        _ => Primary::Empty,
    };
    (primary, name)
}

/// Snapshots all session links and ranks without deduplicating shared windows.
/// Mirrors `sort_get_winlinks()`'s enumeration: sessions by name, then links by
/// window index. All indexed sessions, their links, and linked windows must be live.
pub fn winlink_ranks(registry: &ModelRegistry, criteria: &SortCriteria) -> Vec<(WinLinkKey, Rank)> {
    let mut links = Vec::new();
    for session_key in session_keys_by_name(registry) {
        let session_links = registry.session_winlink_keys(session_key);
        links.extend(session_links.expect("listed session"));
    }
    rank_keys(links, registry, criteria, winlink_rank)
}

/// Computes the pane index and floating-aware z index used by `sort_pane_cmp()`.
/// Mirrors `window_pane_index()` and `window_pane_zindex()` without option queries;
/// the pane must belong to the registered window, whose base index must be supplied.
fn pane_positions(
    registry: &ModelRegistry,
    key: PaneKey,
    window_key: WindowKey,
    base_indices: &BTreeMap<WindowKey, u32>,
) -> (u32, u32) {
    let window = registry.window_storage(window_key);
    let window = window.expect("pane window");
    let mut index = base_indices[&window_key];
    let panes = window.panes();
    let z_order = window.z_order();
    for candidate in panes {
        if *candidate == key {
            break;
        }
        index += 1;
    }
    let mut zindex = 0;
    for candidate in z_order {
        if !panes.contains(candidate) {
            break;
        }
        let floating = window.pane_is_floating(
            registry
                .pane(*candidate)
                .expect("z-order pane"),
        );
        if *candidate == key {
            if !floating {
                zindex += 1;
            }
            break;
        }
        if floating {
            zindex += 1;
        }
    }
    (index, zindex)
}

/// Captures `sort_pane_cmp()`'s primary value and an owned active-screen title tie breaker.
/// Requires a registered pane, its window, and a base index for that window.
/// Activity uses the pane's active-point counter, creation uses its public ID,
/// and unsupported criteria compare titles only. No reversal or model mutation occurs.
pub fn pane_sort_key(
    registry: &ModelRegistry,
    key: PaneKey,
    criteria: &SortCriteria,
    base_indices: &BTreeMap<WindowKey, u32>,
    visible_title: BString,
) -> Rank {
    let (active_point, id, size, window_key) = {
        let pane = registry.pane(key);
        let pane = pane.expect("listed pane");
        let window_key = pane.window_key();
        let size = pane.size();
        (pane.active_point(), pane.id(), size.width * size.height, window_key.expect("pane window"))
    };
    let (index, zindex) = pane_positions(registry, key, window_key, base_indices);
    let primary = match criteria.order() {
        SortOrder::SORT_ACTIVITY => Primary::U32(active_point),
        SortOrder::SORT_CREATION => Primary::U32(id.get()),
        SortOrder::SORT_SIZE => Primary::U32(size),
        SortOrder::SORT_INDEX => Primary::U32(index),
        SortOrder::SORT_Z => Primary::U32(zindex),
        _ => Primary::Empty,
    };
    (primary, visible_title)
}
