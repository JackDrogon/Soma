use std::ptr;

use bstr::BString;
use soma_client::client_flags::ClientFlags;
use soma_client::file::client_files::{ClientFiles, FileWriteMode};
use soma_command::pending::file_operation::FileOperation;
use soma_command::pending::file_wait::FileWait;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::cmd_cx::CmdCx;
use soma_command::queue::executor::{CmdAsync, CommandResult};
use soma_error::error::{Error, PasteBufferLookup, Result, ServerError};
use soma_format::expander::format_single_from_target;
use soma_language::catalogue::buffer::CMD_SHOW_BUFFER_ENTRY;

/// Builds save-buffer and show-buffer's output flow in their command task.
pub(crate) const SAVE_BUFFER: CmdAsync = |cx| Box::pin(save_buffer(cx));

/// Missing buffers fail in the initial block; file errors report after the wait and then continue.
async fn save_buffer(cx: CmdCx) -> CommandResult {
    // Step 1: resolve the buffer and either print immediately or start its file write.
    let SaveBufferOutput::File(wait) = cx
        .step(SaveBufferOutput::start)
        .await?
    else {
        return Ok(());
    };

    // Step 2: terminal delivery owns the path even after the file record has been released.
    let done = wait.await;

    done.into_bytes()?;
    Ok(())
}

/// Selects direct queue output or an awaited file without retaining any buffer-store borrow.
enum SaveBufferOutput {
    Printed,
    File(FileWait),
}

impl SaveBufferOutput {
    /// Ports cmd_save_buffer_exec's first-poll output decision; the file service owns any pending bytes.
    fn start(ctx: &mut CmdCtx<'_, '_>) -> Result<Self> {
        let cmd = ctx.command();
        let arguments = cmd.args();
        let command = ctx.command_borrow();
        let formats = command.formats();
        let client = ctx.client_key();

        // Step 1: resolve the buffer before expanding a path or starting client file work.
        let buffer_name = arguments.get(b'b');
        let buffer = match buffer_name {
            None => formats
                .buffers()
                .get_top(),
            Some(name) => formats
                .buffers()
                .get(name),
        };
        let Some(buffer) = buffer else {
            let error = Error::from(ServerError::PasteBufferMissing {
                lookup: match buffer_name {
                    None => PasteBufferLookup::All,
                    Some(name) => PasteBufferLookup::Named(BString::from(name)),
                },
            });
            return Err(error);
        };
        let buffer_data = buffer.data();

        // Step 2: attached show-buffer prints directly; other paths use the file completion protocol.
        let path = if ptr::eq(cmd.entry(), &CMD_SHOW_BUFFER_ENTRY) {
            // A client with a session, or in control mode, reads the buffer from the queue; a plain command-line
            // client gets it on stdout through the file protocol.
            let key = client.expect("show-buffer requires a client");
            let prints_to_queue = command
                .clients()
                .with_registry_and_clients(|models, clients| {
                    let is_control_client = clients
                        .client(key)
                        .expect("queued client disappeared")
                        .flags()
                        .intersects(ClientFlags::CONTROL);
                    clients
                        .client_session(models, key)
                        .is_some()
                        || is_control_client
                });
            if prints_to_queue {
                ctx.print_data(buffer_data);
                return Ok(Self::Printed);
            }
            BString::from("-")
        } else {
            format_single_from_target(
                command.formats(),
                ctx.item_id(),
                arguments
                    .string(0)
                    .expect("save-buffer requires a path"),
            )
        };

        // Step 3: the task, rather than a callback owner, awaits terminal file delivery.
        let mode = if arguments.flag_count(b'a') != 0 {
            FileWriteMode::Append
        } else {
            FileWriteMode::Truncate
        };
        let admission = ClientFiles::new(command.clients()).write(
            client,
            &path,
            mode,
            buffer_data,
            /* continuation */ true,
        );
        Ok(Self::File(FileOperation::awaited(command, client, admission)))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use soma_client::client_flags::ClientFlags;
    use soma_client::client_view::ClientView;
    use soma_client::file::client_file_registry::FileScope;
    use soma_client::file::client_files::ClientFiles;
    use soma_command::pending::file_operation;
    use soma_test_harness::local_runtime;

    use crate::test_fixtures;
    use crate::test_fixtures::buffer_files::BufferFileScene;
    use crate::test_fixtures::root::clients;

    #[test]
    fn writes_truncate_or_append_and_wait_before_running_the_tail() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            scene
                .core
                .server_borrow()
                .buffer_use_case()
                .set(b"value-\xff".to_vec(), Some(b"raw"))
                .unwrap();
            let path = scene.write(b"output", b"old");
            for (flag, expected) in [("", b"value-\xff".as_slice()), ("-a", b"value-\xffvalue-\xff")] {
                scene.enqueue(
                    format!("save-buffer {flag} -b raw '{}'; display-message -p tail", path.display())
                        .as_bytes(),
                );
                assert_eq!(scene.drain(), 0);
                let mut task = scene.admitted();
                assert!(
                    scene
                        .poll(&mut task)
                        .is_pending()
                );
                scene.deliver_local();
                scene.finish(task);
                assert_eq!(fs::read(&path).unwrap(), expected);
                assert_eq!(scene.drain(), 1);
            }
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn missing_buffers_report_once_in_the_block_and_prune_the_group() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            for (source, message) in [
                (b"save-buffer unused".as_slice(), b"no buffers".as_slice()),
                (b"show-buffer", b"no buffers"),
                (b"save-buffer -b missing-\xfe -", b"no buffer missing-_"),
                (b"show-buffer -b missing-name", b"no buffer missing-name"),
            ] {
                let before = scene
                    .replies()
                    .len();
                let text = [source, b"; display-message -p pruned"].concat();
                scene.enqueue(&text);
                assert_eq!(scene.drain(), 1);
                let replies = scene.replies();
                let lines = &replies[before..];
                assert_eq!(lines.len(), 3, "begin, diagnostic, error: {lines:?}");
                assert_eq!(lines[1], message);
                assert!(lines[2].starts_with(b"%error "));
                assert!(
                    ClientFiles::new(
                        scene
                            .core
                            .client_borrow()
                    )
                    .keys(FileScope::Role)
                    .is_empty()
                );
            }
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn write_failure_reports_once_after_the_block_and_keeps_the_group() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            scene
                .core
                .server_borrow()
                .buffer_use_case()
                .set(b"value".to_vec(), None)
                .unwrap();
            let path = scene
                .directory
                .join("absent/output");
            scene.enqueue(format!("save-buffer '{}'; display-message -p tail", path.display()).as_bytes());
            assert_eq!(scene.drain(), 0);
            let task = scene.admitted();
            scene.deliver_local();
            scene.finish(task);
            assert_eq!(scene.drain(), 1);
            let replies = scene.replies();
            let message = format!("No such file or directory: {}", path.display()).into_bytes();
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| **line == message)
                    .count(),
                1
            );
            assert!(replies[1].starts_with(b"%end "));
            assert_eq!(replies[2], message);
            assert!(
                !replies
                    .iter()
                    .any(|line| line.starts_with(b"%error "))
            );
            assert!(
                replies
                    .iter()
                    .any(|line| line == b"tail")
            );
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn show_prints_for_control_and_attached_clients_without_starting_a_file() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            scene
                .core
                .server_borrow()
                .buffer_use_case()
                .set(b"value".to_vec(), None)
                .unwrap();
            ClientView::new(
                scene
                    .core
                    .client_borrow(),
                scene.client,
            )
            .update(|client| {
                client.apply_flags(ClientFlags::empty(), ClientFlags::ATTACHED);
            });
            scene.enqueue(b"show-buffer; display-message -p tail");
            assert_eq!(scene.drain(), 2);
            assert!(
                scene
                    .replies()
                    .iter()
                    .any(|line| line == b"value")
            );
            assert!(
                ClientFiles::new(
                    scene
                        .core
                        .client_borrow()
                )
                .keys(FileScope::Role)
                .is_empty()
            );
            assert!(
                ClientFiles::new(
                    scene
                        .core
                        .client_borrow()
                )
                .keys(FileScope::Client(scene.client))
                .is_empty()
            );
            let session = clients::session(&scene.core, b"attached");
            test_fixtures::link_window(
                scene
                    .core
                    .server_borrow(),
                session,
                0,
                b"attached",
            );
            scene
                .core
                .client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    let client = clients
                        .client_mut(scene.client)
                        .unwrap();
                    client.set_session(Some(
                        models
                            .session(session)
                            .unwrap(),
                    ));
                    client.apply_flags(ClientFlags::ATTACHED, ClientFlags::CONTROL);
                });
            scene.enqueue(b"show-buffer");
            assert_eq!(scene.drain(), 1);
            assert!(
                ClientFiles::new(
                    scene
                        .core
                        .client_borrow()
                )
                .keys(FileScope::Role)
                .is_empty()
            );
            assert!(
                ClientFiles::new(
                    scene
                        .core
                        .client_borrow()
                )
                .keys(FileScope::Client(scene.client))
                .is_empty()
            );
            assert!(
                scene
                    .core
                    .command_borrow()
                    .command_state()
                    .tasks()
                    .take_admitted()
                    .is_none()
            );
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn detached_show_writes_stdout_and_waits_for_its_terminal_delivery() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            scene
                .core
                .server_borrow()
                .buffer_use_case()
                .set(b"value".to_vec(), None)
                .unwrap();
            ClientView::new(
                scene
                    .core
                    .client_borrow(),
                scene.client,
            )
            .update(|client| {
                client.apply_flags(ClientFlags::empty(), ClientFlags::ATTACHED | ClientFlags::CONTROL);
            });
            scene.enqueue(b"show-buffer");
            assert_eq!(scene.drain(), 0);
            let mut task = scene.admitted();
            assert!(
                scene
                    .poll(&mut task)
                    .is_pending()
            );
            let file = scene.file(FileScope::Client(scene.client));
            assert_eq!(
                ClientFiles::new(
                    scene
                        .core
                        .client_borrow()
                )
                .pending_bytes(file),
                b"value".len()
            );
            assert!(file_operation::deliver_completion(
                scene
                    .core
                    .command_borrow(),
                file
            ));
            scene.finish(task);
            assert_eq!(scene.drain(), 0);
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }

    #[test]
    fn refused_write_reports_in_the_first_block_and_prunes_the_group() {
        local_runtime::run_local(|| async {
            let mut scene = BufferFileScene::new();
            scene
                .core
                .server_borrow()
                .buffer_use_case()
                .set(b"value".to_vec(), None)
                .unwrap();
            scene
                .core
                .begin_shutdown();
            scene.enqueue(b"save-buffer /refused; display-message -p pruned");
            assert_eq!(scene.drain(), 1);
            let replies = scene.replies();
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.starts_with(b"Interrupted system call: /refused"))
                    .count(),
                1
            );
            assert_eq!(
                replies
                    .iter()
                    .filter(|line| line.starts_with(b"%error "))
                    .count(),
                1
            );
            assert!(
                !replies
                    .iter()
                    .any(|line| line == b"pruned")
            );
            scene
                .driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
