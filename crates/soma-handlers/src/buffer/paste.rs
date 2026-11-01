use std::borrow::Cow;

use bstr::BString;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_emulator::screen::screen::ScreenMode;
use soma_kernel::error::{Error, MuxError, PasteBufferLookup, ServerError};
use soma_kernel::model_key::PaneKey;
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_mux::window::flags::PaneFlags;
use soma_platform::text_diagnostics::WidthTableExt;
use soma_process::pane::pane_io::PaneIo;
use soma_process::process_state::ProcessState;
use soma_text::vis::VisFlags;
use soma_text::width::width_table::WidthTable;
use soma_ui::pane::visible_screen::VisibleScreens;

pub(crate) const CMD_PASTE_BUFFER_EXEC: CmdExec = cmd_paste_buffer_exec;

/// Reads bracketed-paste mode from the pane's visible screen; C re-checks it at each marker.
fn bracket_paste_active(screens: VisibleScreens<'_>, key: PaneKey) -> bool {
    screens
        .read(key, |screen| {
            screen
                .mode()
                .contains(ScreenMode::BRACKET_PASTE)
        })
        .expect("paste pane disappeared")
}

/// Writes paste bytes to an existing pane, escaping unsafe bytes unless literal output was requested.
fn write_paste_bytes(widths: &WidthTable, process: &ProcessState, key: PaneKey, bytes: &[u8], literal: bool) {
    let bytes = if literal {
        Cow::Borrowed(bytes)
    } else {
        Cow::Owned(widths.strvis(bytes, VisFlags::SAFE | VisFlags::NOSLASH))
    };
    process.assert_pane_process_unborrowed();
    let mut processes = process
        .pane_process()
        .borrow_mut();
    if let Some(record) = processes.get_mut(key) {
        record
            .io_mut()
            .write(&bytes);
    }
}
/// Executes `paste-buffer`, port of `cmd_paste_buffer_exec()` in `cmd-paste-buffer.c`.
/// Selects `-b` or the newest buffer for the resolved `-t` pane; `-s`/`-r` control newlines, `-S`
/// preserves literal bytes, `-p` enables supported bracketed paste, and `-d` deletes after processing.
/// Reports exited panes or missing named buffers; input-disabled panes receive no bytes.
fn cmd_paste_buffer_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let server = command_pack.server();
    let mux = command_pack.mux();
    let formats = command_pack.formats();
    let key = ctx
        .target()
        .pane_key()
        .expect("paste target has a pane");
    let (exited, flags) = mux.with_registry_and_pane_process(|registry, processes| {
        let pane = registry
            .pane(key)
            .expect("paste pane disappeared");
        let empty = PaneIo::default();
        let io = processes
            .get(key)
            .map_or(&empty, |record| record.io());
        (pane.has_exited(io), pane.flags())
    });
    if exited {
        let error = Error::from(MuxError::PaneExited);
        ctx.report(&error);
        return Err(error);
    }
    let buffer = match arguments.get(b'b') {
        None => formats
            .buffers()
            .get_top(),
        Some(buffer_name) => {
            let Some(buffer) = formats
                .buffers()
                .get(buffer_name)
            else {
                let error = Error::from(ServerError::PasteBufferMissing {
                    lookup: PasteBufferLookup::Named(BString::from(buffer_name)),
                });
                ctx.report(&error);
                return Err(error);
            };
            Some(buffer)
        }
    };
    let Some(buffer) = buffer else {
        return Ok(QueueFlow::Normal);
    };
    if !flags.contains(PaneFlags::INPUTOFF) {
        let separator: &[u8] = match arguments.get(b's') {
            Some(value) => value,
            None if arguments.flag_count(b'r') != 0 => b"\n",
            None => b"\r",
        };
        let literal = arguments.flag_count(b'S') != 0;
        let bracket_paste = |marker: &[u8]| {
            if arguments.flag_count(b'p') != 0 && bracket_paste_active(server.visible_screens(), key) {
                write_paste_bytes(mux.widths(), mux.process(), key, marker, true);
            }
        };
        bracket_paste(b"\x1B[200~");
        let data = buffer.data();
        for line in data.split_inclusive(|byte| *byte == b'\n') {
            let has_separator = line.ends_with(b"\n");
            let text = if has_separator { &line[..line.len() - 1] } else { line };
            write_paste_bytes(mux.widths(), mux.process(), key, text, literal);
            if has_separator {
                write_paste_bytes(mux.widths(), mux.process(), key, separator, true);
            }
        }
        bracket_paste(b"\x1B[201~");
    }
    if arguments.flag_count(b'd') != 0 {
        server
            .buffer_use_case()
            .free(buffer.name(), buffer.order());
    }
    Ok(QueueFlow::Normal)
}

#[cfg(test)]
mod tests {
    use std::future::poll_fn;
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::time::Duration;

    use soma_kernel::model_key::PaneKey;
    use soma_process::pane::pane_process_registry::PaneProcessRecord;
    use soma_process::process_state::ProcessState;
    use soma_runtime::io_resources::io_resources::IoResources;
    use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
    use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
    use soma_runtime::runtime_startup::build_current_thread;
    use soma_slots::slot_map::SlotMap;
    use soma_text::width::width_table::WidthTable;
    use tokio::time;

    use super::write_paste_bytes;

    /// Observes the ordinary companion write through a real endpoint and its peer, without a root host.
    fn assert_written(bytes: &[u8], literal: bool, expected: &[u8]) {
        let widths = WidthTable::default();
        let process = ProcessState::new();
        let mut panes = SlotMap::<PaneKey, ()>::new();
        let key = panes.insert(());
        let (stream, mut peer) = UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut record = PaneProcessRecord::default();
        record
            .io_mut()
            .install_endpoint(NativeEndpoint::create(stream.into(), false, true));
        process
            .pane_process()
            .borrow_mut()
            .register(key, record)
            .unwrap();

        write_paste_bytes(&widths, &process, key, bytes, literal);

        let mut record = process
            .pane_process()
            .borrow_mut()
            .take(key)
            .unwrap();
        let endpoint = record
            .io_mut()
            .endpoint_mut()
            .unwrap();
        assert_eq!(endpoint.pending_write_bytes(), expected.len());
        let runtime = build_current_thread().unwrap();
        runtime.block_on(async {
            let mut resources = IoResources::default();
            let ready = Arc::new(EndpointReadyQueue::default());
            endpoint.open(&mut resources, &ready);
            time::timeout(Duration::from_secs(1), async {
                while endpoint.pending_write_bytes() != 0 {
                    poll_fn(|context| ready.poll_ready(context)).await;
                    while let Some(source) = ready.pop() {
                        assert!(endpoint.is_source(source));
                        let _ = endpoint.service();
                    }
                }
            })
            .await
            .expect("paste output was not flushed");
            NativeEndpoint::begin_close_set(&mut resources, &mut [endpoint]).unwrap();
        });
        let mut received = Vec::new();
        peer.read_to_end(&mut received)
            .unwrap();
        assert_eq!(received, expected);
    }

    #[test]
    fn literal_output_preserves_raw_bytes() {
        for bytes in [b"".as_slice(), b"plain \\\t\n\r\0\x1b\xff\xc2\xe4\xb8"] {
            assert_written(bytes, true, bytes);
        }
    }

    #[test]
    fn nonliteral_output_escapes_unsafe_bytes_and_preserves_safe_text() {
        assert_written(b"", false, b"");
        assert_written(b"\0\x1b\xff\xc2\xe4\xb8", false, b"^@^[M^?M-BM-dM-8");
        assert_written(
            "plain \\\t\n\r\u{7}\u{8} café 世界".as_bytes(),
            false,
            "plain \\\t\n\r\u{7}\u{8} café 世界".as_bytes(),
        );
    }

    #[test]
    fn missing_process_record_is_a_no_op() {
        let widths = WidthTable::default();
        let process = ProcessState::new();
        let mut panes = SlotMap::<PaneKey, ()>::new();
        let key = panes.insert(());
        write_paste_bytes(&widths, &process, key, b"\0\x1b\xff", false);
        write_paste_bytes(&widths, &process, key, b"\0\x1b\xff", true);
        assert!(
            process
                .pane_process()
                .borrow()
                .get(key)
                .is_none()
        );
    }
}
