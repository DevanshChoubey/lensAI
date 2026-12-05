//! Bounded bridges between an async stream and a blocking reader or writer (rules D1, D3).

use std::io::{self, Read, Write};
use tokio::sync::mpsc;

/// How many chunks wait between the two sides. With [`CHUNK`] this bounds the memory of a copy.
pub(super) const CHUNKS: usize = 16;
/// The size of one chunk.
pub(super) const CHUNK: usize = 64 * 1024;

/// A blocking reader over chunks an async task sends. Ends when the sender is dropped.
pub(super) struct ChunkReader {
    rx: mpsc::Receiver<Vec<u8>>,
    chunk: Vec<u8>,
    at: usize,
}

impl ChunkReader {
    pub(super) fn new(rx: mpsc::Receiver<Vec<u8>>) -> Self {
        Self {
            rx,
            chunk: Vec::new(),
            at: 0,
        }
    }
}

impl Read for ChunkReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at >= self.chunk.len() {
            match self.rx.blocking_recv() {
                Some(chunk) => {
                    self.chunk = chunk;
                    self.at = 0;
                }
                None => return Ok(0),
            }
        }
        let rest = self.chunk.get(self.at..).unwrap_or_default();
        let n = rest.len().min(buf.len());
        for (to, from) in buf.iter_mut().zip(rest) {
            *to = *from;
        }
        self.at = self.at.saturating_add(n);
        Ok(n)
    }
}

/// A blocking writer whose chunks an async task receives. Fails once the receiver is gone, so a
/// dropped connection stops the reading of local files.
pub(super) struct ChunkWriter {
    tx: mpsc::Sender<Vec<u8>>,
}

impl ChunkWriter {
    pub(super) fn new(tx: mpsc::Sender<Vec<u8>>) -> Self {
        Self { tx }
    }
}

impl Write for ChunkWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let part = buf.get(..buf.len().min(CHUNK)).unwrap_or_default();
        self.tx
            .blocking_send(part.to_vec())
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(part.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
