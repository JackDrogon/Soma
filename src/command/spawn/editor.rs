use std::cell::RefCell;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::rc::Rc;

use bstr::{BStr, BString};

use crate::command::CommandBorrow;
use crate::config::options::OptionOwner;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::mux::layout::layout_floating_pane;
use crate::mux::spawn::SpawnFlags;
use crate::mux::window::LayoutGeometry;
use crate::platform::PATH_TMP;
use crate::process::EditorFile;
use crate::server::pane_editor::EditorDelivery;
use crate::text::c_string_bytes;
use crate::ui::pane::editor_completion::{EditorContinuation, SpawnEditorState};

use super::{SpawnContext, spawn_pane};

/// Opens the client's editor in a modal pane, with temporary-file cleanup owned by the pane state.
/// Port of `spawn_editor()`; the client must have a live session and current window.
/// Returns `None` for an existing modal pane, empty input, temporary-file/write
/// failure, or pane-spawn failure without delivering the continuation. Restores saved
/// zoom after spawning; success installs path ownership in the pane and returns a
/// pathless cancellation handle sharing the one-shot completion slot.
pub(crate) fn spawn_editor(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    buffer: &[u8],
    continuation: EditorContinuation,
) -> Option<Box<SpawnEditorState>> {
    open_editor(command, client_key, buffer, None, continuation)
}

/// Opens copy output with an explicit editor command, or the global editor when none is supplied.
/// Completion and temporary-file ownership are identical to the default editor entry.
pub(crate) fn open_editor(
    command: CommandBorrow<'_>,
    client_key: ClientKey,
    buffer: &[u8],
    editor_command: Option<&BStr>,
    continuation: EditorContinuation,
) -> Option<Box<SpawnEditorState>> {
    // Step 1: decline before any file exists when the client's window already has a modal pane.
    let target = editor_target(command, client_key)?;

    // Step 2: the temporary file must hold the input before the pane can open it.
    let (mut file, path) = create_editor_file().ok()?;
    let completion = Rc::new(RefCell::new(Some(continuation)));
    let editor_file = Box::new(EditorFile::new(Some(path), -1));
    // fwrite(buf, 0, 1, file) failed in the original entry; an empty input must still decline editing.
    if buffer.is_empty()
        || file
            .write_all(buffer)
            .is_err()
    {
        return None;
    }
    drop(file);

    // Step 3: spawn the floating modal pane over a temporarily zoomed window, then restore the zoom.
    crate::server::window_zoom::push_zoom(command.server(), target.window, false, true);
    let (layout_cell, active_pane) = command
        .mux()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(target.window)
                .expect("editor window is live");
            (layout_floating_pane(window, None, target.geometry), window.active_key())
        });
    let argv = editor_argv(command, editor_command, &editor_file);
    let mut context = SpawnContext::default();
    context.set_session_key(Some(target.session));
    context.set_winlink_key(Some(target.winlink));
    context.set_pane_key(active_pane);
    context.set_layout_cell(Some(layout_cell));
    context.set_argv(vec![argv]);
    context.set_cwd(Some(BString::from(PATH_TMP)));
    context.set_flags(SpawnFlags::FLOATING | SpawnFlags::MODAL | SpawnFlags::FLOATOVERZOOM);
    let pane = spawn_pane(command, &mut context, None, Some(client_key));
    crate::server::window_zoom::pop_zoom(command.server(), target.window);
    let pane_key = pane.ok()?;

    // Step 4: the pane owns the file and completion slot; the caller keeps only a pathless handle.
    let pid = install_editor_file(command, pane_key, editor_file);
    let replaced = command
        .ui()
        .with_pane_ui_mut(pane_key, |ui| ui.install_editor_completion(Rc::clone(&completion)))
        .expect("editor pane ui is live");
    drop(replaced);
    Some(Box::new(SpawnEditorState::new(pid, completion)))
}

/// Interprets detached editor output at the original completion point, then releases the unlink owner.
pub fn deliver_editor(command: CommandBorrow<'_>, delivery: EditorDelivery) {
    let EditorDelivery {
        continuation,
        bytes,
        file,
    } = delivery;
    match continuation {
        EditorContinuation::BufferEdit(edit) => {
            crate::command::interaction::mode::buffer::window_buffer_edit_close_cb(command, bytes, edit);
        }
        EditorContinuation::CustomizeEdit(edit) => {
            crate::command::interaction::mode::customize::window_customize_edit_close_cb(command, bytes, edit);
        }
        EditorContinuation::Discard => {}
        EditorContinuation::Probe(observer) => {
            crate::server::pane_editor::editor_probe::run(command.server(), bytes, observer)
        }
    }
    drop(file);
}

/// Session, link and window an editor opens over, with its centered floating geometry.
struct EditorTarget {
    session: SessionKey,
    winlink: WinLinkKey,
    window: WindowKey,
    geometry: LayoutGeometry,
}

/// Resolves the client's current window, returning `None` when it already has a modal pane.
/// # Panics
/// The client must have a live session with a current link and window.
fn editor_target(command: CommandBorrow<'_>, client_key: ClientKey) -> Option<EditorTarget> {
    command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let session = clients
                .client_session(models, client_key)
                .expect("editor client has a session");
            let session_key = session
                .key()
                .expect("editor session is registered");
            let winlink_key = session
                .current_key()
                .expect("editor session has a current link");
            let winlink = models
                .winlink(winlink_key)
                .expect("editor link is live");
            let window_key = winlink
                .window_key()
                .expect("editor link has a window");
            let window = models
                .window(window_key)
                .expect("editor window is live");
            if window
                .modal_key()
                .is_some()
            {
                return None;
            }
            // 90% of the window, centered. The half-size cannot exceed the window's half-size.
            let size = window.size();
            let width = size.width * 9 / 10;
            let height = size.height * 9 / 10;
            Some(EditorTarget {
                session: session_key,
                winlink: winlink_key,
                window: window_key,
                geometry: LayoutGeometry {
                    sx: width,
                    sy: height,
                    xoff: (size.width / 2 - width / 2) as i32,
                    yoff: (size.height / 2 - height / 2) as i32,
                },
            })
        })
}

/// Builds the single shell-command word `<editor> <path>`, with the editor bytes stopping at NUL.
fn editor_argv(command: CommandBorrow<'_>, editor_command: Option<&BStr>, editor_file: &EditorFile) -> BString {
    let editor = match editor_command {
        Some(editor) => BString::from(editor),
        None => command
            .formats()
            .options(OptionOwner::Global)
            .string(b"editor"),
    };
    let editor = c_string_bytes(editor.as_slice());
    let path = editor_file
        .path()
        .expect("editor owns its temporary path");
    let mut command = Vec::with_capacity(editor.len() + path.len() + 1);
    command.extend_from_slice(editor);
    command.push(b' ');
    command.extend_from_slice(path);
    BString::from(command)
}

/// Keeps the editor pane after exit and transfers file ownership to its process, returning the pid.
/// A replaced editor file is dropped (unlinked) only after the registry borrow ends.
fn install_editor_file(command: CommandBorrow<'_>, pane_key: PaneKey, mut editor_file: Box<EditorFile>) -> i32 {
    let (pid, replaced) = command
        .mux()
        .with_registry_and_pane_process_mut(|registry, processes| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("editor pane is live");
            pane.options_mut()
                .set_number(b"remain-on-exit", 0);
            let process = processes
                .get_mut(pane_key)
                .expect("editor pane process is live")
                .process_mut();
            editor_file.set_pid(process.pid());
            let pid = editor_file.pid();
            (pid, process.install_editor(editor_file))
        });
    drop(replaced);
    pid
}

// Isolates the exclusive temporary-file creation boundary from editor-pane setup.
/// Creates `spawn_editor()`'s private mode-0600 file with mkstemp-compatible naming.
/// Owns the returned descriptor and raw path; the caller must install path cleanup.
/// Retries only name collisions (bounded by glibc's TMP_MAX) and interrupted entropy
/// reads. Other entropy/open/fd-flag errors propagate; fd-flag failure unlinks the file,
/// and exhausting collision retries returns `AlreadyExists`.
fn create_editor_file() -> io::Result<(std::fs::File, BString)> {
    const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut name = *b"/tmp/tmux.XXXXXXXX";
    let mut options = std::fs::OpenOptions::new();
    options
        .read(true)
        .write(true);
    options
        .create_new(true)
        .mode(0o600);
    // glibc's TMP_MAX bounds collision retries; only a collision retries creation.
    for _ in 0..238_328 {
        let mut random = [0; 8];
        let mut filled = 0;
        while filled < random.len() {
            match rustix::rand::getrandom(&mut random[filled..], rustix::rand::GetRandomFlags::empty())
                .map_err(io::Error::from)
            {
                Ok(length) => filled += length,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        for (character, random) in name[10..]
            .iter_mut()
            .zip(random)
        {
            *character = ALPHABET[usize::from(random) % ALPHABET.len()];
        }
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&name));
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        // OpenOptions sets CLOEXEC; mkstemp did not, even though the editor closes this fd before fork.
        if let Err(error) = rustix::io::fcntl_setfd(&file, rustix::io::FdFlags::empty()) {
            let _ = std::fs::remove_file(path);
            return Err(error.into());
        }
        return Ok((file, BString::from(name.as_slice())));
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Given editor input, when its temporary file is created, then the name, mode and bytes retain mkstemp's contract.
    #[test]
    fn exclusive_file_has_eight_alphanumeric_characters_and_private_permissions() {
        // Given / When
        let (mut file, path_bytes) = create_editor_file().expect("create editor file");
        let owner = EditorFile::new(Some(path_bytes.clone()), -1);
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&path_bytes));
        // Then
        assert_eq!(path.parent(), Some(std::path::Path::new("/tmp")));
        let name = path
            .file_name()
            .unwrap()
            .as_bytes();
        let suffix = name
            .strip_prefix(b"tmux.")
            .expect("editor filename prefix");
        assert_eq!(suffix.len(), 8, "editor filename: {path:?}");
        assert!(
            suffix
                .iter()
                .all(u8::is_ascii_alphanumeric),
            "editor filename: {path:?}"
        );
        assert_eq!(
            file.metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let collision = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path);
        assert!(collision.is_err());
        file.write_all(b"raw-\xff\0")
            .unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"raw-\xff\0");
        drop(file);
        drop(owner);
        assert!(!path.exists(), "editor temporary file survived its owner");
    }
}
