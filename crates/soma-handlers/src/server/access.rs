use bstr::BString;
use rustix::process::getuid;
use soma_command::queue::cmd_ctx::CmdCtx;
use soma_command::queue::executor::{CmdExec, CmdResult};
use soma_command::queue::queues::CommandQueues;
use soma_format::format_tree::FormatTree;
use soma_kernel::error::{AclPrincipalKind, CommandError, Error, ServerError};
use soma_kernel::queue_item::QueueFlow;
use soma_language::command::Command;
use soma_platform::account;
use soma_server::acl::server_acl::ServerAcl;
use soma_server::acl::server_acl_principal::ServerAclPrincipal;

pub(crate) const CMD_SERVER_ACCESS_EXEC: CmdExec = cmd_server_access_exec;
/// Executes `server-access`, port of `cmd_server_access_exec()` in `cmd-server-access.c`.
/// Lists (`-l`) or resolves an expanded user/group (`-g`), allowing (`-a`), denying (`-d`), or changing
/// read/write permissions (`-r`/`-w`). Reports missing/unknown/protected/duplicate principals and flag
/// conflicts; permission changes add missing principals first, while denial never grants access.
/// # Panics
/// Panics if argument validation counted a missing principal string.
/// # Errors
/// Reports principal lookup, owner protection, flag conflicts or ACL update refusals.
fn cmd_server_access_exec(command: &Command, ctx: &mut CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    if arguments.flag_count(b'l') != 0 {
        let item = ctx.item_id();
        ServerAcl::new(
            command_pack
                .server()
                .state(),
            command_pack
                .clients()
                .clients(),
        )
        .display(|build| {
            CommandQueues::new(command_pack)
                .item(item)
                .print_fmt(build);
        });
        return Ok(QueueFlow::Normal);
    }
    if arguments.count() == 0 {
        let error = Error::from(CommandError::ArgumentsUserOrGroupMissing);
        ctx.report(&error);
        return Err(error);
    }
    // Step 1: resolve the expanded principal before checking protected owners or conflicting flags.
    let argument = FormatTree::expand_single(
        command_pack.formats(),
        ctx.item_id(),
        arguments
            .string(0)
            .expect("server-access requires a user or group"),
        ctx.target_client_key(),
        None,
        None,
        None,
    );
    let (kind, principal) = if arguments.flag_count(b'g') != 0 {
        let account = account::group_by_name(&argument);
        let principal = account.map(|(gid, name)| (ServerAclPrincipal::Group(gid), name));
        (AclPrincipalKind::Group, principal)
    } else {
        let account = account::user_by_name(&argument);
        let principal = account.map(|(uid, name)| (ServerAclPrincipal::User(uid), name));
        (AclPrincipalKind::User, principal)
    };
    let Some((principal, name)) = principal else {
        let error = Error::from(ServerError::AclPrincipalUnknown {
            principal: kind,
            name: argument,
        });
        ctx.report(&error);
        return Err(error);
    };
    if matches!(principal, ServerAclPrincipal::User(uid) if uid == 0 || uid == getuid().as_raw()) {
        let error = Error::from(ServerError::AclOwnerAccess {
            name,
        });
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'a') != 0 && arguments.flag_count(b'd') != 0 {
        let error = Error::from(CommandError::ArgumentsFlagsConflict {
            first: b'a',
            second: b'd',
        });
        ctx.report(&error);
        return Err(error);
    }
    if arguments.flag_count(b'w') != 0 && arguments.flag_count(b'r') != 0 {
        let error = Error::from(CommandError::ArgumentsFlagsConflict {
            first: b'r',
            second: b'w',
        });
        ctx.report(&error);
        return Err(error);
    }
    // Step 2: add missing permission targets before changing rights, but never grant on a deny path.
    apply_access_change(command, ctx, kind, principal, name)
}

/// Applies the ACL mutation section of `cmd_server_access_exec()` to a validated principal.
/// Denial never creates access; permission changes may create it before changing read-only state.
/// # Errors
/// Reports and returns duplicate-add or missing-principal failures without further mutation.
fn apply_access_change(
    command: &Command,
    ctx: &CmdCtx<'_, '_>,
    kind: AclPrincipalKind,
    principal: ServerAclPrincipal,
    name: BString,
) -> CmdResult {
    let arguments = command.args();
    let command_pack = ctx.command_borrow();
    let acl = ServerAcl::new(
        command_pack
            .server()
            .state(),
        command_pack
            .clients()
            .clients(),
    );
    let denying = arguments.flag_count(b'd') != 0;
    let read_only = arguments.flag_count(b'r') != 0;
    let changing_permissions = read_only || arguments.flag_count(b'w') != 0;
    if !denying && arguments.flag_count(b'a') != 0 {
        if acl.contains(principal) {
            let error = Error::from(ServerError::AclPrincipalDuplicate {
                principal: kind,
                name,
            });
            ctx.report(&error);
            return Err(error);
        }
        acl.allow(principal);
    } else if !denying && changing_permissions && !acl.contains(principal) {
        acl.allow(principal);
    }
    if (denying || changing_permissions) && !acl.contains(principal) {
        let error = Error::from(ServerError::AclPrincipalNotFound {
            principal: kind,
            name,
        });
        ctx.report(&error);
        return Err(error);
    }
    if denying {
        acl.deny(principal);
    } else if changing_permissions {
        acl.set_read_only(principal, read_only);
    }
    Ok(QueueFlow::Normal)
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use soma_command::queue::queues::cmdq_next;
    use soma_kernel::client_flags::ClientFlags;
    use soma_kernel::error::Message;
    use soma_queue::queue_item_batch::cmdq_get_command;
    use soma_queue::queue_state::{QueueState, QueueStateFlags};

    use super::*;

    mod access_text {
        use super::*;

        /// Given user and group access, when listed, then root is hidden and permission labels keep their bytes.
        #[test]
        fn listing_keeps_user_group_order_and_permission_labels() {
            use soma_command::parser;
            use soma_test_harness::local_runtime;

            use crate::test_fixtures;
            use crate::test_fixtures::root::control;
            local_runtime::run_local(|| async {
                // Given
                let core = test_fixtures::test_core();
                let clients = core.client_borrow();
                let acl = ServerAcl::new(
                    core.server_borrow()
                        .state(),
                    clients.clients(),
                );
                acl.init();
                let (uid, name) = account::user_by_name(b"nobody").expect("nobody account exists");
                let (gid, group) = account::group_by_name(b"root").expect("root group exists");
                acl.allow(ServerAclPrincipal::User(uid));
                acl.set_read_only(ServerAclPrincipal::User(uid), true);
                acl.allow(ServerAclPrincipal::Group(gid));
                let client = control::queued_client(&core);
                clients.with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                });
                let list = parser::entry::parse(core.command_borrow(), b"server-access -l", None)
                    .unwrap_or_else(|error| panic!("ACL command: {:?}", error.message()));
                clients
                    .admission()
                    .append(Some(client), cmdq_get_command(list, None));
                let root = core.shared_state();
                let mut driver = test_fixtures::IoFixture::start(core).unwrap();

                // When
                cmdq_next(root.command_borrow(), Some(client), &mut driver.io_context());

                // Then
                let replies = control::replies(&root, client);
                let lines: Vec<_> = replies
                    .iter()
                    .filter(|line| !line.starts_with(b"%"))
                    .collect();
                let mut expected = Vec::new();
                let owner = getuid().as_raw();
                if owner != 0 {
                    expected.push(
                        [
                            account::user_name(owner)
                                .unwrap()
                                .as_slice(),
                            b" (U,W)",
                        ]
                        .concat(),
                    );
                }
                expected.push([name.as_slice(), b" (U,R)"].concat());
                expected.push([group.as_slice(), b" (G,W)"].concat());
                assert_eq!(
                    lines,
                    expected
                        .iter()
                        .collect::<Vec<_>>()
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given invalid ACL updates, when executed, then lookup and owner denial messages stay byte-identical.
        #[test]
        fn denial_messages_keep_bytes() {
            use soma_command::parser;
            use soma_config::options;
            use soma_test_harness::local_runtime;

            use crate::test_fixtures;
            use crate::test_fixtures::root::control;
            local_runtime::run_local(|| async {
                // Given
                let core = test_fixtures::test_core();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(options::option_def::OptionDef::find(b"message-limit").unwrap(), None);
                let acl = ServerAcl::new(
                    core.server_borrow()
                        .state(),
                    core.client_borrow()
                        .clients(),
                );
                acl.init();
                let (gid, _) = account::group_by_name(b"root").expect("root group exists");
                acl.allow(ServerAclPrincipal::Group(gid));
                let client = control::queued_client(&core);
                core.client_borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(client)
                            .unwrap()
                            .apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                    });
                let root = core.shared_state();
                let mut driver = test_fixtures::IoFixture::start(core).unwrap();
                for (command, expected) in [
                    (b"server-access -a".as_slice(), b"missing user or group argument".as_slice()),
                    (b"server-access -a soma-no-such-acl-user", b"unknown user: soma-no-such-acl-user"),
                    (b"server-access -g -a soma-no-such-acl-group", b"unknown group: soma-no-such-acl-group"),
                    (b"server-access -r root", b"root owns the server, can't change access"),
                    (b"server-access -d nobody", b"user nobody not found"),
                    (b"server-access -adg root", b"-a and -d cannot be used together"),
                    (b"server-access -rwg root", b"-r and -w cannot be used together"),
                    (b"server-access -ag root", b"group root is already added"),
                ] {
                    let list = parser::entry::parse(root.command_borrow(), command, None)
                        .unwrap_or_else(|error| panic!("ACL command: {:?}", error.message()));
                    // These cases exercise command errors, not hook dispatch or its startup option table.
                    let state = Rc::new(
                        root.mux_borrow()
                            .with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::NO_HOOKS)),
                    );
                    root.client_borrow()
                        .admission()
                        .append(Some(client), cmdq_get_command(list, Some(state)));

                    // When
                    cmdq_next(root.command_borrow(), Some(client), &mut driver.io_context());

                    // Then
                    let replies = control::replies(&root, client);
                    assert!(
                        replies
                            .iter()
                            .any(|line| line == expected),
                        "{command:?}: {replies:?}"
                    );
                    assert!(
                        replies
                            .iter()
                            .any(|line| line.starts_with(b"%error ")),
                        "{replies:?}"
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
