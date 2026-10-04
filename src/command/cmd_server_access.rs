use crate::platform::account;
use rustix::process::getuid;

use crate::app::server_acl::{ServerAcl, ServerAclPrincipal};
use crate::command::cmd::{CmdFlow, CmdResult, Command};
use crate::error::{AclPrincipalKind, CommandError, Error, ServerError};
use crate::format::FormatTree;

pub use crate::command::arguments::ArgumentParseSpec;
pub use crate::command::cmd::{CommandEntry, CommandTargetSpec};

use crate::command::cmd::CmdEntryFlags;
pub static CMD_SERVER_ACCESS_ENTRY: CommandEntry = CommandEntry {
    name: c"server-access",
    alias: None,
    args: ArgumentParseSpec {
        template: c"adglrw",
        lower: 0,
        upper: 1,
        cb: None,
    },
    usage: c"[-adglrw] [-t target-pane] [user|group]",
    source: CommandTargetSpec::NONE,
    target: CommandTargetSpec::NONE,
    flags: CmdEntryFlags::CLIENT_CAN_FAIL,
    exec: cmd_server_access_exec,
};
fn cmd_server_access_exec(command: &Command, ctx: &mut crate::command::cmd_queue::CmdCtx<'_, '_>) -> CmdResult {
    let arguments = command.args();
    if arguments.flag_count(b'l') != 0 {
        ctx.core()
            .server_acl()
            .display(ctx.item_id());
        return Ok(CmdFlow::Normal);
    }
    if arguments.count() == 0 {
        let error = Error::from(CommandError::ArgumentsUserOrGroupMissing);
        ctx.report(&error);
        return Err(error);
    }
    let argument = FormatTree::expand_single(
        ctx.core(),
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
    if matches!(principal, ServerAclPrincipal::User(uid) if uid.is_root() || uid == getuid()) {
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
    let acl = ServerAcl::new(ctx.core());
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
    // Permission updates add a missing principal first; denial never grants access.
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
    Ok(CmdFlow::Normal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::server_client::ClientFlags;
    use crate::command::cmd::CmdList;
    use crate::command::cmd_queue::{QueueState, QueueStateFlags, cmdq_get_command, cmdq_next};
    use crate::error::Message;
    use std::rc::Rc;

    mod access_text {
        use super::*;

        /// Given user and group access, when listed, then root is hidden and permission labels keep their bytes.
        #[test]
        fn listing_keeps_user_group_order_and_permission_labels() {
            crate::app::driver::run_role(|| async {
                // Given
                let core = crate::app::core::test_support::test_core();
                let acl = core.server_acl();
                acl.init();
                let (uid, name) = account::user_by_name(b"nobody").expect("nobody account exists");
                let (gid, group) = account::group_by_name(b"root").expect("root group exists");
                acl.allow(ServerAclPrincipal::User(uid));
                acl.set_read_only(ServerAclPrincipal::User(uid), true);
                acl.allow(ServerAclPrincipal::Group(gid));
                let client = crate::control::test_support::queued_client(&core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                });
                let list = CmdList::parse(&core, b"server-access -l", None)
                    .unwrap_or_else(|error| panic!("ACL command: {:?}", error.message()));
                core.command_queues()
                    .append(Some(client), cmdq_get_command(list, None));
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).unwrap();

                // When
                cmdq_next(Some(client), &mut driver.io_context());

                // Then
                let replies = crate::control::test_support::replies(&root, client);
                let lines: Vec<_> = replies
                    .iter()
                    .filter(|line| !line.starts_with(b"%"))
                    .collect();
                let mut expected = Vec::new();
                let owner = getuid();
                if !owner.is_root() {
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
            crate::app::driver::run_role(|| async {
                // Given
                let core = crate::app::core::test_support::test_core();
                core.global_options()
                    .borrow_mut()
                    .set_default(&core, crate::config::options::OptionDef::find(b"message-limit").unwrap());
                core.server_acl()
                    .init();
                let (gid, _) = account::group_by_name(b"root").expect("root group exists");
                core.server_acl()
                    .allow(ServerAclPrincipal::Group(gid));
                let client = crate::control::test_support::queued_client(&core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL | ClientFlags::UTF8, ClientFlags::empty());
                });
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).unwrap();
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
                    let list = CmdList::parse(&root, command, None)
                        .unwrap_or_else(|error| panic!("ACL command: {:?}", error.message()));
                    // These cases exercise command errors, not hook dispatch or its startup option table.
                    let state = Rc::new(QueueState::new(&root, None, None, QueueStateFlags::NO_HOOKS));
                    root.command_queues()
                        .append(Some(client), cmdq_get_command(list, Some(state)));

                    // When
                    cmdq_next(Some(client), &mut driver.io_context());

                    // Then
                    let replies = crate::control::test_support::replies(&root, client);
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
