use super::ServerBorrow;
use crate::kernel::model_key::PaneKey;
use crate::mux::window::{PaneFlags, Panes};
use crate::process::EditorFile;
use crate::ui::pane::EditorContinuation;
use crate::ui::pane::editor_completion::probe;
use nix::sys::signal::Signal;

/// Owned output and continuation whose file must remain linked through command-side delivery.
pub struct EditorDelivery {
    pub continuation: EditorContinuation,
    pub bytes: Vec<u8>,
    pub file: Box<EditorFile>,
}

/// Port of `spawn_editor_finish()`: detaches owners and closes the mode latch before returning business output.
/// Empty or discarded output releases its owners here; successful business output retains the file until delivery.
pub fn finish_editor(server: ServerBorrow<'_>, pane: PaneKey) -> Option<EditorDelivery> {
    // Step 1: take both owners before file I/O or a reentrant completion callback.
    let (file, flags, exit_status) = Panes::new(server.mux()).finish_editor(pane)?;
    let ui = server.ui();
    let completion = ui
        .with_pane_ui_mut(pane, |ui| ui.take_editor_completion())
        .flatten()
        .expect("editor completion is installed");

    // Step 2: preserve the original wait-status decoding and fixed-length file read.
    let mut status = 128 + Signal::SIGHUP as i32;
    if flags.contains(PaneFlags::STATUSREADY) {
        if exit_status & 0x7f == 0 {
            status = (exit_status & 0xff00) >> 8;
        } else if ((exit_status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
            status = (exit_status & 0x7f) + 128;
        }
    }
    let continuation = completion
        .borrow_mut()
        .take();
    let Some(continuation) = continuation else {
        drop(file);
        return None;
    };
    let bytes = if status == 0 {
        file.read_buffer()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    // Step 3: cleanup precedes business delivery, and every completion precedes unlink.
    server
        .ui()
        .with_mode(|input| continuation.close(input));
    if bytes.is_empty() {
        match continuation {
            EditorContinuation::Probe(observer) => probe::run(server, bytes, observer),
            continuation => drop(continuation),
        }
        drop(file);
        return None;
    }
    if matches!(continuation, EditorContinuation::Discard) {
        drop(continuation);
        drop(bytes);
        drop(file);
        return None;
    }
    Some(EditorDelivery {
        continuation,
        bytes,
        file,
    })
}

/// Abandons an editor at teardown without dispatching command business work.
/// STATUSREADY is only set by record_exit_status, immediately followed by the app's finish_editor;
/// therefore production teardown cannot have an undelivered nonempty business result.
pub(crate) fn abandon_editor(server: ServerBorrow<'_>, pane: PaneKey) {
    drop(finish_editor(server, pane));
}
