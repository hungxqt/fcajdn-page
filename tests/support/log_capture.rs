//! Capture of everything the process logs, for tests that assert on log content (stale-job
//! outcome lines, "no token / link / address in any log").
//!
//! One global `tracing` subscriber is installed lazily. It starts with the filter `off`, so
//! other tests pay nothing; [`start`] switches it to TRACE for all targets (including `sqlx`,
//! `lettre` and `hyper`) and empties the buffer, [`stop`] switches it off again.
// Not every test file uses every helper.
#![allow(dead_code)]

use std::{
    io,
    sync::{Arc, Mutex, OnceLock},
};

use tracing_subscriber::{
    fmt::MakeWriter, layer::SubscriberExt, reload, EnvFilter, Layer, Registry,
};

type Buffer = Arc<Mutex<Vec<u8>>>;

struct Capture {
    buffer: Buffer,
    filter: reload::Handle<EnvFilter, Registry>,
}

static CAPTURE: OnceLock<Option<Capture>> = OnceLock::new();

#[derive(Clone)]
struct SharedWriter(Buffer);

impl io::Write for SharedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for SharedWriter {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn capture() -> &'static Capture {
    CAPTURE
        .get_or_init(|| {
            let buffer: Buffer = Arc::default();
            let (filter, handle) = reload::Layer::new(EnvFilter::new("off"));
            let fmt = tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(SharedWriter(buffer.clone()))
                .boxed();
            let subscriber = Registry::default().with(filter).with(fmt);
            tracing::subscriber::set_global_default(subscriber)
                .ok()
                .map(|()| Capture {
                    buffer,
                    filter: handle,
                })
        })
        .as_ref()
        .expect("a global tracing subscriber is already installed by someone else")
}

/// Empty the buffer and log everything at TRACE until [`stop`].
pub fn start() {
    let c = capture();
    c.buffer.lock().expect("log buffer").clear();
    c.filter
        .modify(|f| *f = EnvFilter::new("trace"))
        .expect("reload filter");
}

/// Stop logging and return what was captured since [`start`].
pub fn stop() -> String {
    let c = capture();
    c.filter
        .modify(|f| *f = EnvFilter::new("off"))
        .expect("reload filter");
    let bytes = c.buffer.lock().expect("log buffer").clone();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// What has been captured so far (capture keeps running).
pub fn snapshot() -> String {
    let c = capture();
    let bytes = c.buffer.lock().expect("log buffer").clone();
    String::from_utf8_lossy(&bytes).into_owned()
}
