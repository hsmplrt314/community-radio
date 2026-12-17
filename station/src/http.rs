use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{
    broadcast::Broadcast,
    hub::{BroadcastEvent, SubscriptionError},
    stream::ListenerStream,
};

use tracing::{info, warn};

const HTML: &str = include_str!("../assets/radio.html");
const BACKGROUND: &[u8] = include_bytes!("../assets/background.webp");
const GRAFFITI: &[u8] = include_bytes!("../assets/graffiti.svg");
const PAINTER: &[u8] = include_bytes!("../assets/painter.webp");

const MAX_REQUEST_SIZE: usize = 8192;

const AUDIO_HEADERS: &[u8] = b"HTTP/1.0 200 OK\r\n\
    Content-Type: audio/ogg\r\n\
    Cache-Control: no-store\r\n\
    X-Content-Type-Options: nosniff\r\n\
    Connection: close\r\n\r\n";

const SOCKET_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Default)]
pub(crate) struct HttpStatistics {
    clients: Arc<AtomicUsize>,
    rejections: Arc<AtomicUsize>,
}

impl HttpStatistics {
    pub(crate) fn connections(&self) -> usize {
        self.clients.load(Ordering::Relaxed)
    }

    pub(crate) fn rejections(&self) -> usize {
        self.rejections.load(Ordering::Relaxed)
    }
}

struct ClientGuard(Arc<AtomicUsize>);

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(crate) struct HttpServer {
    listener: TcpListener,
    address: SocketAddr,
    max_listeners: usize,
    max_connections: usize,
    statistics: HttpStatistics,
}

impl HttpServer {
    pub(crate) fn bind(
        address: SocketAddr,
        max_listeners: usize,
        max_connections: usize,
    ) -> io::Result<Self> {
        Ok(Self {
            listener: TcpListener::bind(address)?,
            address,
            max_listeners,
            max_connections,
            statistics: HttpStatistics::default(),
        })
    }

    pub(crate) fn statistics(&self) -> HttpStatistics {
        self.statistics.clone()
    }

    pub(crate) fn run(self, broadcast: Arc<Mutex<Broadcast>>) -> io::Result<()> {
        let max_listeners = self.max_listeners;

        info!(address = %self.address, "Radio server started");

        for connection in self.listener.incoming() {
            let stream = match connection {
                Ok(stream) => stream,

                Err(err) => {
                    warn!("Connection failed: {err}");
                    continue
                }
            };

            if self.statistics.connections() >= self.max_connections {
                self.statistics.rejections.fetch_add(1, Ordering::Relaxed);

                continue
            }

            self.statistics.clients.fetch_add(1, Ordering::Relaxed);

            let guard = ClientGuard(self.statistics.clients.clone());
            let broadcast = broadcast.clone();

            thread::spawn(move || {
                let _guard = guard;

                if let Err(err) = serve(stream, broadcast, max_listeners) {
                    if !matches!(
                        err.kind(),
                        io::ErrorKind::BrokenPipe |
                            io::ErrorKind::ConnectionReset |
                            io::ErrorKind::ConnectionAborted |
                            io::ErrorKind::UnexpectedEof |
                            io::ErrorKind::TimedOut |
                            io::ErrorKind::WouldBlock
                    ) {
                        warn!("Client connection ended: {err}");
                    }
                }
            });
        }

        Ok(())
    }
}

fn serve(
    mut stream: TcpStream,
    broadcast: Arc<Mutex<Broadcast>>,
    max_listeners: usize,
) -> io::Result<()> {
    stream.set_read_timeout(Some(SOCKET_TIMEOUT))?;
    stream.set_write_timeout(Some(SOCKET_TIMEOUT))?;

    let (head, request) = read_request(&mut stream)?;

    if head {
        if request != "/radio.ogg" {
            return stream.write_all(
                b"HTTP/1.1 405 Method Not Allowed\r\n\
                  Allow: GET\r\n\
                  Connection: close\r\n\r\n",
            )
        }

        let hub = broadcast.lock().unwrap().hub.clone();
        let full = hub.lock().unwrap().sync_subscriber_count() >= max_listeners;

        if full {
            return stream.write_all(
                b"HTTP/1.1 503 Service Unavailable\r\n\
                  Content-Type: text/plain\r\n\
                  Connection: close\r\n\r\n",
            )
        }

        return stream.write_all(AUDIO_HEADERS)
    }

    match request.as_str() {
        "/" => respond(&mut stream, "200 OK", "text/html; charset=utf-8", HTML.as_bytes()),

        "/background.webp" => respond(&mut stream, "200 OK", "image/webp", BACKGROUND),

        "/graffiti.svg" => respond(&mut stream, "200 OK", "image/svg+xml", GRAFFITI),

        "/painter.webp" => respond(&mut stream, "200 OK", "image/webp", PAINTER),

        "/radio.m3u" => {
            let playlist = String::from("#EXTM3U\nradio.ogg\n");

            respond(&mut stream, "200 OK", "audio/x-mpegurl", playlist.as_bytes())
        }

        "/status.json" => {
            let status = {
                let state = broadcast.lock().unwrap();

                state.status_json()
            };

            let body = serde_json::to_vec(&status).map_err(io::Error::other)?;

            respond(&mut stream, "200 OK", "application/json", &body)
        }

        "/radio.ogg" => stream_audio(&mut stream, &broadcast, max_listeners),

        path if path == "/library.json" || path.starts_with("/library.json?") => {
            serve_library(&mut stream, &broadcast, path)
        }

        _ => respond(&mut stream, "404 Not Found", "text/plain", b"Not found\n"),
    }
}

fn serve_library(
    stream: &mut TcpStream,
    broadcast: &Mutex<Broadcast>,
    path: &str,
) -> io::Result<()> {
    let mut offset = 0usize;
    let mut search = String::new();

    if let Some((_, query)) = path.split_once('?') {
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "offset" => {
                    offset = match value.parse::<usize>() {
                        Ok(offset) => offset,
                        Err(_) => {
                            return respond(
                                stream,
                                "400 Bad Request",
                                "text/plain",
                                b"Invalid library offset\n",
                            )
                        }
                    };
                }

                "q" => {
                    if value.len() > 256 {
                        return respond(
                            stream,
                            "400 Bad Request",
                            "text/plain",
                            b"Search query too long\n",
                        )
                    }

                    search = value.into_owned();
                }

                _ => {}
            }
        }
    }

    let catalog = {
        let state = broadcast.lock().unwrap();
        state.catalog.clone()
    };

    let page = catalog.lock().unwrap().page(offset, &search);

    let body = serde_json::to_vec(&page).map_err(io::Error::other)?;

    respond(stream, "200 OK", "application/json", &body)
}

fn read_request(stream: &mut TcpStream) -> io::Result<(bool, String)> {
    let mut request = Vec::new();
    let mut buffer = [0u8; 1];
    let started = Instant::now();

    while request.len() < MAX_REQUEST_SIZE {
        if started.elapsed() >= SOCKET_TIMEOUT {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "HTTP request timed out"))
        }

        stream.read_exact(&mut buffer)?;
        request.push(buffer[0]);

        if request.ends_with(b"\r\n\r\n") {
            let request = std::str::from_utf8(&request).map_err(io::Error::other)?;

            let line = request.lines().next().unwrap_or_default();

            let parts: Vec<&str> = line.split_ascii_whitespace().collect();

            if parts.len() != 3 ||
                !matches!(parts[0], "GET" | "HEAD") ||
                !matches!(parts[2], "HTTP/1.0" | "HTTP/1.1")
            {
                return Err(io::Error::other("Invalid HTTP request"))
            }

            return Ok((parts[0] == "HEAD", parts[1].to_owned()))
        }
    }

    Err(io::Error::other("HTTP request exceeds size limit"))
}

fn respond(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Connection: close\r\n\r\n",
        body.len()
    )?;

    stream.write_all(body)
}

fn stream_audio(
    stream: &mut TcpStream,
    broadcast: &Mutex<Broadcast>,
    max_listeners: usize,
) -> io::Result<()> {
    let hub = broadcast.lock().unwrap().hub.clone();

    let subscription = hub.lock().unwrap().subscribe(max_listeners);

    let receiver = match subscription {
        Ok(receiver) => receiver,

        Err(SubscriptionError::CapacityReached) => {
            return respond(
                stream,
                "503 Service Unavailable",
                "text/plain",
                b"Radio temporarily unavailable\n",
            )
        }

        Err(err) => return Err(io::Error::other(err)),
    };

    stream.write_all(AUDIO_HEADERS)?;

    let mut listener_stream = None;

    while let Ok(event) = receiver.recv() {
        match event {
            BroadcastEvent::Start { serial, headers } => {
                let mut logical_stream = ListenerStream::new(serial, headers[0].serial());

                for header in headers {
                    let page = logical_stream.header(&header).map_err(io::Error::other)?;

                    stream.write_all(page.bytes())?;
                }

                listener_stream = Some(logical_stream);
            }

            BroadcastEvent::Audio { page, previous_granule } => {
                let Some(logical_stream) = &mut listener_stream else { continue };

                let rewritten =
                    logical_stream.audio(&page, previous_granule).map_err(io::Error::other)?;

                if let Some(page) = rewritten {
                    stream.write_all(page.bytes())?;
                }
            }
        }
    }

    Ok(())
}
