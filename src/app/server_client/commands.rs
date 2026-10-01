use super::*;

fn server_client_read_only(item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    io.core()
        .command_queues()
        .item(item)
        .error_fmt(|message| message.bytes(b"client is read-only"));
    Err(CmdError)
}

fn server_client_default_command(item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    let client_key = io
        .core()
        .command_queues()
        .item(item)
        .client_key()
        .expect("default command missing client");
    let cmdlist = option_command(io.core(), OptionOwner::Global, b"default-client-command")
        .expect("default-client-command is set");
    let read_only = io
        .core()
        .with_registry(|registry| {
            registry
                .client(client_key)
                .expect("command client disappeared")
                .flags
                .contains(ClientFlags::READ_ONLY)
        });
    let new_item = if read_only && !cmdlist.all_have(CmdEntryFlags::READ_ONLY) {
        QueueItemBatch::callback(b"server_client_read_only", server_client_read_only)
    } else {
        cmdq_get_command(cmdlist, None)
    };
    io.core()
        .command_queues()
        .insert_after(item, new_item);
    Ok(CmdFlow::Normal)
}

fn server_client_command_done(item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    let core = io.core();
    let client_key = core
        .command_queues()
        .item(item)
        .client_key()
        .expect("command completion missing client");
    let flags = core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(client_key)
            .expect("command client disappeared");
        if !client
            .flags
            .contains(ClientFlags::ATTACHED)
        {
            client
                .flags
                .insert(ClientFlags::EXIT);
        }
        client.flags
    });
    if !flags.contains(ClientFlags::EXIT) {
        if flags.contains(ClientFlags::CONTROL) {
            core.control_clients()
                .context(client_key)
                .ready();
        }
        TtyClient::new(core, client_key).send_requests();
    }
    Ok(CmdFlow::Normal)
}

fn queue_command_error(core: &CoreState, client: ClientKey, message: &[u8]) {
    core.command_queues()
        .append(Some(client), cmdq_get_error(message));
    core.with_registry_mut(|registry| {
        registry
            .client_mut(client)
            .expect("command client disappeared")
            .flags
            .insert(ClientFlags::EXIT);
    });
}

pub(super) fn server_client_dispatch_command(
    core: &CoreState,
    client: ClientKey,
    message: &PeerMessage,
) -> ClientMessageResult {
    let flags = core.with_registry(|registry| {
        registry
            .client(client)
            .expect("command client disappeared")
            .flags
    });
    if flags.contains(ClientFlags::EXIT) {
        return Ok(());
    }

    let command = match CommandMessage::decode(message) {
        Ok(command) => command,
        Err(CommandMessageDecodeError::InvalidPayload) => return Err(InvalidClientMessage),
        Err(CommandMessageDecodeError::InvalidArguments(_)) => {
            queue_command_error(core, client, b"command too long");
            return Ok(());
        }
    };

    let new_item = if command
        .arguments()
        .is_empty()
    {
        QueueItemBatch::callback(b"server_client_default_command", |item, io| {
            server_client_default_command(item, io)
        })
    } else {
        let values: Vec<ArgValue> = command
            .arguments()
            .iter()
            .cloned()
            .map(ArgValue::String)
            .collect();
        let list = match cmd_parse_from_arguments(core, &values, None) {
            Ok(list) => list,
            Err(error) => {
                queue_command_error(
                    core,
                    client,
                    error
                        .message()
                        .to_bytes(),
                );
                return Ok(());
            }
        };
        if flags.contains(ClientFlags::READ_ONLY) && !list.all_have(CmdEntryFlags::READ_ONLY) {
            QueueItemBatch::callback(b"server_client_read_only", server_client_read_only)
        } else {
            cmdq_get_command(list, None)
        }
    };
    core.command_queues()
        .append(Some(client), new_item);
    let done = QueueItemBatch::callback(b"server_client_command_done", server_client_command_done);
    core.command_queues()
        .append(Some(client), done);
    Ok(())
}
