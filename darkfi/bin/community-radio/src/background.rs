use std::{
    io,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::Duration,
};

use tracing::info;

use crate::worker::{Outcome, ResolutionWorker, WorkerError};

const IDLE_INTERVAL: Duration = Duration::from_secs(1);

pub struct BackgroundWorker {
    shutdown: Sender<()>,
    thread: JoinHandle<Result<(), WorkerError>>,
}

impl BackgroundWorker {
    pub fn start(worker: ResolutionWorker) -> io::Result<Self> {
        let (shutdown, receiver) = mpsc::channel();

        let thread = thread::Builder::new()
            .name("radio-resolver".into())
            .spawn(move || run(worker, receiver, IDLE_INTERVAL))?;

        Ok(Self { shutdown, thread })
    }

    pub fn is_finished(&self) -> bool {
        self.thread.is_finished()
    }

    pub fn stop(self) -> thread::Result<Result<(), WorkerError>> {
        let _ = self.shutdown.send(());

        self.thread.join()
    }
}

fn run(
    mut worker: ResolutionWorker,
    shutdown: Receiver<()>,
    idle_interval: Duration,
) -> Result<(), WorkerError> {
    loop {
        match shutdown.try_recv() {
            Ok(()) | Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            Err(mpsc::TryRecvError::Empty) => {}
        }

        match worker.process_next()? {
            Outcome::Idle => match shutdown.recv_timeout(idle_interval) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            },

            Outcome::Resolved(id) => {
                info!(request_id = id, "Source resolved");
            }

            Outcome::Failed(id) => {
                info!(request_id = id, "Source resolution failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    use crate::{
        database::Database,
        resolver::{MetadataPolicy, ResolveError, Resolver, TrackMetadata},
        source::{SourcePolicy, SourceUrl},
    };

    struct TestResolver {
        completed: Sender<String>,
    }

    impl Resolver for TestResolver {
        fn resolve(&self, source: &SourceUrl) -> crate::resolver::Result<TrackMetadata> {
            self.completed
                .send(source.as_str().into())
                .map_err(|_| ResolveError::BackendFailure)?;

            if source.as_str() == "https://example.org/missing" {
                return Err(ResolveError::Unavailable)
            }

            TrackMetadata::new("test".into(), "track-1".into(), "Example Track".into(), None, 240)
        }
    }

    fn worker(urls: &[&str]) -> (ResolutionWorker, Receiver<String>) {
        let database = Database::open_in_memory().unwrap();

        for url in urls {
            database.insert_request(url, "alice", 1000).unwrap();
        }

        let (completed, receiver) = mpsc::channel();

        let worker = ResolutionWorker::new(
            database,
            Box::new(TestResolver { completed }),
            SourcePolicy::new(vec!["example.org".into()]),
            MetadataPolicy::default(),
        );

        (worker, receiver)
    }

    #[test]
    fn starts_and_stops_background_worker() {
        let (worker, _receiver) = worker(&[]);

        let background = BackgroundWorker::start(worker).unwrap();

        assert!(!background.is_finished());

        background.stop().unwrap().unwrap();
    }

    #[test]
    fn processes_pending_request_in_background() {
        let (worker, receiver) = worker(&["https://example.org/track"]);

        let background = BackgroundWorker::start(worker).unwrap();

        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
            "https://example.org/track"
        );

        background.stop().unwrap().unwrap();
    }

    #[test]
    fn processes_multiple_requests_in_order() {
        let (worker, receiver) =
            worker(&["https://example.org/first", "https://example.org/second"]);

        let background = BackgroundWorker::start(worker).unwrap();

        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
            "https://example.org/first"
        );

        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
            "https://example.org/second"
        );

        background.stop().unwrap().unwrap();
    }

    #[test]
    fn continues_after_failed_resolution() {
        let (worker, receiver) =
            worker(&["https://example.org/missing", "https://example.org/track"]);

        let background = BackgroundWorker::start(worker).unwrap();

        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
            "https://example.org/missing"
        );

        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
            "https://example.org/track"
        );

        background.stop().unwrap().unwrap();
    }

    #[test]
    fn stops_without_waiting_for_idle_interval() {
        let (worker, _receiver) = worker(&[]);
        let (shutdown, receiver) = mpsc::channel();

        let thread = thread::spawn(move || run(worker, receiver, Duration::from_secs(60)));

        let started = Instant::now();

        shutdown.send(()).unwrap();

        thread.join().unwrap().unwrap();

        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn stops_when_shutdown_sender_is_dropped() {
        let (worker, _receiver) = worker(&[]);
        let (shutdown, receiver) = mpsc::channel();

        drop(shutdown);

        assert!(run(worker, receiver, IDLE_INTERVAL).is_ok());
    }
}
