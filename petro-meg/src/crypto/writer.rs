//! Provides the [`Key`] type for dealing with encrypted MEGA files.

use std::io::{self, Write};

use aes::cipher::{BlockEncryptMut as _, KeyIvInit as _};

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

use super::Key;

/// 128 bit AES block size.
const BLOCK_SIZE: usize = 16;

/// Rounds the given value up to the next multiple of the block size. Panics on overflow.
pub(crate) fn round_up_to_block(n: u64) -> u64 {
    n.checked_next_multiple_of(BLOCK_SIZE as u64)
        .expect("Rounding up to a multiple of the block size overflowed")
}

/// Round the number down to the next smaller multiple of the block size.
fn round_down_to_block(n: usize) -> usize {
    n - (n % BLOCK_SIZE)
}

/// Default buffer size for the encrypting writer.
const DEFAULT_BUFFER_SIZE: usize = BLOCK_SIZE * 256;

/// Encrypts all bytes written inside `f` with AES-128-CBC using `key`, automatically padding any
/// trailing partial block and flushing `inner` when `f` returns `Ok`.
///
/// If `f` returns an `Err` (or panics), any unencrypted partial-block bytes remaining in the
/// internal buffer are dropped without panicking so the original error propagates cleanly.
pub(crate) fn with_encrypting_writer<W, T, F>(inner: W, key: &Key, f: F) -> io::Result<T>
where
    W: Write,
    F: FnOnce(&mut EncryptingWriter<W>) -> io::Result<T>,
{
    with_encrypting_writer_capacity(inner, key, DEFAULT_BUFFER_SIZE, f)
}

/// Like [`with_encrypting_writer`], but sizes the internal encryption buffer for `capacity`
/// unencrypted bytes (rounded up to the next AES block multiple).
pub(crate) fn with_encrypting_writer_capacity<W, T, F>(
    inner: W,
    key: &Key,
    capacity: usize,
    f: F,
) -> io::Result<T>
where
    W: Write,
    F: FnOnce(&mut EncryptingWriter<W>) -> io::Result<T>,
{
    let mut enc = EncryptingWriter::new_with_capacity(inner, key, capacity);
    let out = f(&mut enc)?;
    enc.pad();
    enc.flush()?;
    Ok(out)
}

/// Writer which encrypts bytes as they are written.
///
/// This acts as a type of `BufWriter`, but with AES-128-CBC encryption applied to each complete
/// 16-byte block.
///
/// Callers use `EncryptingWriter` via [`with_encrypting_writer`], which guarantees that the final
/// partial block is padded and flushed on success.
pub(crate) struct EncryptingWriter<W: ?Sized + Write> {
    /// Encrypter to use to encrypt the file contents.
    enc: Aes128CbcEnc,
    /// Buffer used for encryption. Any complete blocks in the buffer are encrypted. Any incomplete
    /// blocks, which cannot be flushed mid-stream, are unencrypted.
    buf: Vec<u8>,
    /// Inner writer. Placed last to allow unsized.
    inner: W,
}

impl<W: Write> EncryptingWriter<W> {
    fn new_with_capacity(inner: W, key: &Key, capacity: usize) -> Self {
        assert!(capacity > 0, "must have positive capacity in order to encrypt");
        let capacity = round_up_to_block(capacity as u64);
        assert!(capacity <= usize::MAX as u64, "Next block size above capacity exceeds usize max");
        Self {
            enc: Aes128CbcEnc::new((&key.key).into(), (&key.iv).into()),
            buf: Vec::with_capacity(capacity as usize),
            inner,
        }
    }
}

impl<W: ?Sized + Write> EncryptingWriter<W> {
    /// Gets the number of bytes that can be written without reallocating.
    fn available(&self) -> usize {
        self.buf.capacity() - self.buf.len()
    }

    /// Get the number of bytes in the buffer that are already encrypted.
    fn encrypted(&self) -> usize {
        round_down_to_block(self.buf.len())
    }

    /// Pad out the buffer to a full multiple of the block size.
    fn pad(&mut self) {
        let encrypted = self.encrypted();
        if encrypted == self.buf.len() {
            // If all data is already blocked for encryption, no need to pad.
            return;
        }
        let block_end = encrypted + BLOCK_SIZE;
        let needed_fill = block_end - self.buf.len();
        for _ in 0..needed_fill {
            self.buf.push(needed_fill as u8);
        }
        // Now encrypt the newly padded block.
        let block = &mut self.buf[encrypted..block_end];
        self.enc.encrypt_block_mut(block.into());
    }

    /// Flush any complete encrypted blocks to the inner writer.
    fn flush_buf(&mut self) -> io::Result<()> {
        /// Helper struct to ensure the buffer is updated after all the writes
        /// are complete. It tracks the number of written bytes and drains them
        /// all from the front of the buffer when dropped.
        struct BufGuard<'a> {
            buffer: &'a mut Vec<u8>,
            /// Number of bytes in the buffer that are encrypted.
            encrypted: usize,
            written: usize,
        }

        impl<'a> BufGuard<'a> {
            fn new(buffer: &'a mut Vec<u8>, encrypted: usize) -> Self {
                Self { buffer, encrypted, written: 0 }
            }

            /// The unwritten part of the buffer
            fn remaining(&self) -> &[u8] {
                &self.buffer[self.written..self.encrypted]
            }

            /// Flag some bytes as removed from the front of the buffer
            fn consume(&mut self, amt: usize) {
                self.written += amt;
            }

            /// true if all of the bytes have been written
            fn done(&self) -> bool {
                self.written >= self.encrypted
            }
        }

        impl Drop for BufGuard<'_> {
            fn drop(&mut self) {
                if self.written > 0 {
                    self.buffer.drain(..self.written);
                }
            }
        }

        let encrypted = self.encrypted();
        let mut guard = BufGuard::new(&mut self.buf, encrypted);
        while !guard.done() {
            match self.inner.write(guard.remaining()) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write the buffered data",
                    ));
                }
                Ok(n) => guard.consume(n),
                Err(ref e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

impl<W: ?Sized + Write> Write for EncryptingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.available() == 0 {
            self.flush_buf()?;
        }
        // Unlike BufWriter, which can avoid copying large inputs into its internal buffer in some
        // cases, since we have to encrypt the data, there is no case where we want to skip the
        // internal buffer.

        // Remember where we were encrypted up to so we can start encryption from there without
        // double-encrypting anything.
        let mut already_encrypted = self.encrypted();
        // Copy as many bytes as possible into the buffer.
        let to_write = buf.len().min(self.available());
        self.buf.extend_from_slice(&buf[..to_write]);

        while let next_block_end = already_encrypted + BLOCK_SIZE
            && next_block_end <= self.buf.len()
        {
            let block = &mut self.buf[already_encrypted..next_block_end];
            self.enc.encrypt_block_mut(block.into());
            already_encrypted = next_block_end;
        }
        Ok(to_write)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_buf().and_then(|_| self.inner.flush())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static KEY: Key = Key::new([0; 16], [0; 16]);

    #[test]
    fn write_encrypt() {
        let mut inner = Vec::new();
        with_encrypting_writer(&mut inner, &KEY, |enc| write!(enc, "Hello World!")).unwrap();
        assert_eq!(
            inner,
            [
                252, 4, 25, 116, 88, 31, 59, 254, 222, 88, 183, 38, 180, 248, 137, 65
            ]
        );
    }

    #[test]
    fn write_encrypt_with_unaligned_capacity() {
        let payload = *b"18-byte V3 record!";
        let mut default_out = Vec::new();
        with_encrypting_writer(&mut default_out, &KEY, |enc| enc.write_all(&payload)).unwrap();

        let mut sized_out = Vec::new();
        with_encrypting_writer_capacity(&mut sized_out, &KEY, payload.len(), |enc| {
            enc.write_all(&payload)
        })
        .unwrap();

        assert_eq!(sized_out.len(), 32);
        assert_eq!(sized_out, default_out);
    }

    #[test]
    fn early_error_does_not_panic_on_partial_block() {
        let mut inner = Vec::new();
        let err = with_encrypting_writer(&mut inner, &KEY, |enc| -> io::Result<()> {
            enc.write_all(b"Hello")?;
            Err(io::Error::other("simulated read error"))
        })
        .unwrap_err();

        assert_eq!(err.to_string(), "simulated read error");
        assert!(inner.is_empty());
    }

    #[test]
    fn panic_unwinds_without_double_panic() {
        let result = std::panic::catch_unwind(|| {
            let mut inner = Vec::new();
            let _ = with_encrypting_writer(&mut inner, &KEY, |enc| -> io::Result<()> {
                enc.write_all(b"Hello")?;
                panic!("simulated panic");
            });
        });

        assert!(result.is_err());
    }
}
