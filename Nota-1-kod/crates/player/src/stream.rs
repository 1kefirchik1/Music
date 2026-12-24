//! Буфер, который наполняется из сети, пока декодер уже читает из него.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Сколько читатель ждёт новых данных, прежде чем сдаться.
const STALL_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Default)]
struct State {
    data: Vec<u8>,
    total: Option<u64>,
    done: bool,
    failed: bool,
    aborted: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Clone, Default)]
pub struct StreamBuffer(Arc<Shared>);

impl StreamBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Готовый буфер для трека из кэша.
    pub fn complete(data: Vec<u8>) -> Self {
        let buffer = Self::new();
        {
            let mut state = buffer.lock();
            state.total = Some(data.len() as u64);
            state.data = data;
            state.done = true;
        }
        buffer
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.lock());
        self.0.changed.notify_all();
    }

    pub fn set_total(&self, total: u64) {
        self.update(|s| {
            s.total = Some(total);
            s.data.reserve(total.min(64 * 1024 * 1024) as usize);
        });
    }

    pub fn push(&self, chunk: &[u8]) {
        self.update(|s| s.data.extend_from_slice(chunk));
    }

    pub fn finish(&self) {
        self.update(|s| {
            s.done = true;
            s.total = Some(s.data.len() as u64);
        });
    }

    pub fn fail(&self) {
        self.update(|s| s.failed = true);
    }

    /// Будит и освобождает читателя: трек больше не нужен.
    pub fn abort(&self) {
        self.update(|s| s.aborted = true);
    }

    pub fn len(&self) -> usize {
        self.lock().data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn total(&self) -> Option<u64> {
        self.lock().total
    }

    pub fn is_done(&self) -> bool {
        self.lock().done
    }

    pub fn is_failed(&self) -> bool {
        self.lock().failed
    }

    /// Доля загруженного, от 0 до 1.
    pub fn progress(&self) -> f32 {
        let state = self.lock();
        match state.total {
            _ if state.done => 1.0,
            Some(total) if total > 0 => (state.data.len() as f32 / total as f32).min(1.0),
            _ => 0.0,
        }
    }

    /// Копия целого файла, если он скачан без ошибок.
    pub fn completed_data(&self) -> Option<Vec<u8>> {
        let state = self.lock();
        (state.done && !state.failed).then(|| state.data.clone())
    }

    pub fn reader(&self) -> StreamReader {
        StreamReader {
            buffer: self.clone(),
            position: 0,
            timeout: STALL_TIMEOUT,
        }
    }
}

pub struct StreamReader {
    buffer: StreamBuffer,
    position: u64,
    timeout: Duration,
}

impl Read for StreamReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let shared = &self.buffer.0;
        let mut state = self.buffer.lock();
        loop {
            if state.aborted {
                return Ok(0);
            }
            let start = self.position.min(usize::MAX as u64) as usize;
            if start < state.data.len() {
                let n = out.len().min(state.data.len() - start);
                out[..n].copy_from_slice(&state.data[start..start + n]);
                self.position += n as u64;
                return Ok(n);
            }
            if state.done {
                return Ok(0);
            }
            if state.failed {
                return Err(io::Error::other("обрыв загрузки"));
            }
            let (guard, wait) = shared
                .changed
                .wait_timeout(state, self.timeout)
                .unwrap_or_else(|e| e.into_inner());
            state = guard;
            if wait.timed_out() && start >= state.data.len() && !state.done {
                state.failed = true;
                return Err(io::Error::new(io::ErrorKind::TimedOut, "сеть не отвечает"));
            }
        }
    }
}

impl Seek for StreamReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        let position = match target {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(d) => self.position.checked_add_signed(d),
            SeekFrom::End(d) => {
                let total = self.buffer.total().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "длина потока неизвестна")
                })?;
                total.checked_add_signed(d)
            }
        };
        self.position = position
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek до начала"))?;
        Ok(self.position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_waits_for_data() {
        let buffer = StreamBuffer::new();
        let writer = buffer.clone();
        let thread = std::thread::spawn(move || {
            for chunk in [b"abc", b"def"] {
                std::thread::sleep(Duration::from_millis(20));
                writer.push(chunk);
            }
            writer.finish();
        });
        let mut out = Vec::new();
        buffer.reader().read_to_end(&mut out).unwrap();
        thread.join().unwrap();
        assert_eq!(out, b"abcdef");
        assert_eq!(buffer.completed_data().unwrap(), b"abcdef");
    }

    #[test]
    fn abort_releases_blocked_reader() {
        let buffer = StreamBuffer::new();
        let other = buffer.clone();
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            other.abort();
        });
        assert_eq!(buffer.reader().read(&mut [0; 4]).unwrap(), 0);
        thread.join().unwrap();
    }

    #[test]
    fn seeks() {
        let mut reader = StreamBuffer::complete(b"0123456789".to_vec()).reader();
        reader.seek(SeekFrom::End(-3)).unwrap();
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        assert_eq!(out, "789");
        assert!(reader.seek(SeekFrom::Current(-100)).is_err());
    }
}
