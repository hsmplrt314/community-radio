use std::{
    fs,
    io::{self, Read, Write},
    os::unix::{
        fs::{FileTypeExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::Duration,
};

const SOCKET_NAME: &str = "admin.sock";
const QUEUE_CAPACITY: usize = 4;
const TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) struct Removal {
    pub request_id: i64,
    pub response: SyncSender<u8>,
}

fn socket_path(database_path: &Path) -> io::Result<PathBuf> {
    let directory =
        database_path.parent().ok_or_else(|| io::Error::other("Missing database directory"))?;

    Ok(directory.join(SOCKET_NAME))
}

pub(crate) fn start(database_path: &Path) -> io::Result<Receiver<Removal>> {
    let path = socket_path(database_path)?;

    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.file_type().is_socket() {
                return Err(io::Error::other("Invalid administration socket path"))
            }

            match UnixStream::connect(&path) {
                Ok(_) => return Err(io::Error::other("Administration socket already active")),

                Err(err) if err.kind() == io::ErrorKind::ConnectionRefused => {
                    fs::remove_file(&path)?;
                }

                Err(err) => return Err(err),
            }
        }

        Err(err) if err.kind() == io::ErrorKind::NotFound => {}

        Err(err) => return Err(err),
    }

    let listener = UnixListener::bind(&path)?;

    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;

    let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);

    thread::Builder::new().name("radio-admin".into()).spawn(move || {
        for connection in listener.incoming() {
            match connection {
                Ok(stream) => {
                    if let Err(err) = handle(stream, &sender) {
                        tracing::warn!("Administration request failed: {err}");
                    }
                }

                Err(err) => {
                    tracing::warn!("Administration socket failed: {err}");

                    break
                }
            }
        }
    })?;

    Ok(receiver)
}

fn handle(mut stream: UnixStream, sender: &SyncSender<Removal>) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;

    let mut bytes = [0u8; 8];

    stream.read_exact(&mut bytes)?;

    let request_id = i64::from_le_bytes(bytes);

    if request_id <= 0 {
        return stream.write_all(&[1])
    }

    let (response, receiver) = mpsc::sync_channel(1);

    if sender.try_send(Removal { request_id, response }).is_err() {
        return stream.write_all(&[2])
    }

    let status = receiver.recv_timeout(TIMEOUT).unwrap_or(3);

    stream.write_all(&[status])
}

pub fn remove(database_path: &Path, request_id: i64) -> io::Result<()> {
    if request_id <= 0 {
        return Err(io::Error::other("Invalid request ID"))
    }

    let mut stream = UnixStream::connect(socket_path(database_path)?)?;

    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    stream.set_write_timeout(Some(TIMEOUT))?;

    stream.write_all(&request_id.to_le_bytes())?;

    let mut response = [0u8; 1];

    stream.read_exact(&mut response)?;

    match response[0] {
        0 => Ok(()),

        1 => Err(io::Error::other("Recording is active, missing or not cached")),

        2 => Err(io::Error::other("Administration queue busy")),

        3 => Err(io::Error::other("Removal outcome unknown; inspect recording before retrying")),

        _ => Err(io::Error::other("Recording eviction failed")),
    }
}
