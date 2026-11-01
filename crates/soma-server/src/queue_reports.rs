//! Queue error delivery at the command or hook origin (tmux `cmd-queue.c`).

use bstr::BString;
use soma_client::file::client_files::{ClientFiles, FileOutput};
use soma_control::control_clients::ControlClients;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error::bytes::{ByteWriter, build_bytes};
use soma_kernel::model_key::ClientKey;
use soma_language::command::Command;
use soma_platform::bytes::built_bytes;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::text_diagnostics::WidthTableExt;
use soma_text::c_string::c_string_bytes;
use soma_ui::status::status_line::status_message_plain;

use super::server_borrow::ServerBorrow;

/// Port of `cmdq_error()`: builds an error before choosing its source, direct-output or status-line sink.
pub fn report_error(
    server: ServerBorrow<'_>,
    client: Option<ClientKey>,
    command: Option<&Command>,
    build: impl FnOnce(&mut ByteWriter),
) {
    // Step 1: finish the original byte message before sampling its recipient.
    let message = built_bytes(build);
    let text = message.as_slice();
    soma_platform::log_debug!("cmdq_error: {}", LogBytes::new(text));
    let direct_output = server
        .clients()
        .with_registry_and_clients(|models, clients| {
            let key = client?;
            let client = clients.client(key)?;
            Some(
                clients
                    .client_session(models, key)
                    .is_none()
                    || client
                        .flags()
                        .intersects(ClientFlags::CONTROL),
            )
        });

    // Step 2: preserve source attribution or deliver to the client's selected sink.
    let (Some(client), Some(direct_output)) = (client, direct_output) else {
        record_source_error(server, command, text);
        return;
    };
    if direct_output {
        write_client_error(server, client, text);
        return;
    }
    status_message_plain(server.ui(), Some(client), |line| {
        if let Some((&first, rest)) = text.split_first() {
            line.narrow_char(i32::from(first.to_ascii_uppercase()));
            line.bytes(rest);
        }
    });
}

/// Keeps `cmdq_error()` source errors as config causes until startup ends, then as server messages.
fn record_source_error(server: ServerBorrow<'_>, command: Option<&Command>, text: &[u8]) {
    let clients = server.clients();
    let write_source = |message: &mut ByteWriter| {
        if let Some(file) = command.and_then(Command::file) {
            message.bytes(file);
            write!(message, ":{}: ", command.map_or(0, Command::line));
        }
        message.bytes(text);
    };
    if !clients
        .config()
        .is_finished()
    {
        clients
            .config()
            .push_cause(build_bytes(write_source));
        return;
    }
    server
        .ui()
        .message_log()
        .add(clients.options(), |message| {
            message.bytes(b"message: ");
            write_source(message);
        });
}

/// Delivers `cmdq_error()` direct errors, logging raw bytes before sanitization and setting failure status.
fn write_client_error(server: ServerBorrow<'_>, client_key: ClientKey, text: &[u8]) {
    let clients = server.clients();
    let formats = server.formats();
    // Step 1: log the original bytes before any client-specific sanitization.
    let (name, flags, can_print) = clients.with_clients(|clients| {
        let client = clients
            .client(client_key)
            .expect("queue-retained client is live");
        (BString::from(client.name()), client.flags(), client.can_print_file())
    });
    server
        .ui()
        .message_log()
        .add(clients.options(), |message| {
            message.bytes(&name);
            message.bytes(b" message: ");
            message.bytes(text);
        });
    // A client that never announced UTF-8 support gets a sanitized copy.
    let sanitized = (!flags.intersects(ClientFlags::UTF8)).then(|| {
        formats
            .widths()
            .sanitize(text)
    });
    let text = match sanitized.as_ref() {
        Some(sanitized) => sanitized.as_slice(),
        None => text,
    };

    // Step 2: write the client protocol and record the same failure status even without printable files.
    if flags.intersects(ClientFlags::CONTROL) {
        ControlClients::new(server.control())
            .context(client_key)
            .write_fmt(|line| line.bytes(text));
    } else if can_print {
        let message = build_bytes(|message| {
            message.bytes(text);
            message.bytes(b"\n");
        });
        ClientFiles::new(clients).print_file_bytes(client_key, FileOutput::Stderr, c_string_bytes(&message));
    }
    clients.with_clients_mut(|clients| {
        clients
            .client_mut(client_key)
            .expect("queue-retained client is live")
            .set_exit_status(1);
    });
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_language::arg_value::ArgValue;
    use soma_language::catalogue::registration::append_parsed;
    use soma_language::cmd_list::CmdList;
    use soma_language::list_group_issuer::ListGroupIssuer;
    use soma_text::width::width_table::WidthTable;

    use super::*;
    use crate::test_fixtures as S;

    /// Given a source command, when a clientless error is reported, then its position and raw bytes survive.
    #[test]
    fn source_position_and_nul_cut_are_preserved() {
        use soma_config::options;
        use soma_test_harness::local_runtime;
        local_runtime::run_local(|| async {
            // Given
            let fixture = S::ServerFixture::new();
            let globals = fixture
                .borrow()
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"history-file").unwrap(), None);
            globals.set_cfg_client(None);
            let config = fixture
                .borrow()
                .clients()
                .config();
            assert!(config.mark_started());
            assert!(config.mark_finished());
            globals
                .global_options()
                .borrow_mut()
                .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
            let mut commands = CmdList::new(&ListGroupIssuer::default(), &Rc::new(WidthTable::default()));
            append_parsed(
                &mut commands,
                &mut [ArgValue::from("display-message")],
                Some(Rc::from(b"source-\xff.conf".as_slice())),
                17,
                Default::default(),
            )
            .unwrap();
            let command = &commands.commands()[0];

            // When
            report_error(fixture.borrow(), None, Some(command), |message| message.bytes(b"bad-\xfe\0hidden"));

            // Then
            let messages = fixture
                .borrow()
                .ui()
                .message_log()
                .newest_first();
            assert_eq!(
                messages[0]
                    .text
                    .as_slice(),
                b"message: source-\xff.conf:17: bad-\xfe"
            );
        })
        .unwrap();
    }
}
