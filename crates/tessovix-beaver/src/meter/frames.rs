//! Zstandard frames, one after the other, as one stream.

use std::io::{self, BufRead, Read};

use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};

#[cfg(test)]
mod tests;

/// The largest window that a frame can ask for. It limits the memory of the decoder.
const MAX_WINDOW_BYTES: u64 = 32 * 1024 * 1024;

/// Decompresses each frame of `source` in turn. A bad or truncated frame gives an error.
pub(super) struct Frames<R> {
    source: R,
    decoder: FrameDecoder,
    in_frame: bool,
}

/// The decoder errors can quote data of the file, so the meter drops them.
fn bad_frame() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}

impl<R: BufRead> Frames<R> {
    pub(super) fn new(source: R) -> Self {
        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(MAX_WINDOW_BYTES);
        Self {
            source,
            decoder,
            in_frame: false,
        }
    }

    /// Reads the header of the next frame. A skippable frame holds no log data.
    fn start_frame(&mut self) -> io::Result<()> {
        match self.decoder.reset(&mut self.source) {
            Ok(()) => self.in_frame = true,
            Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                length,
                ..
            })) => {
                let length = u64::from(length);
                let mut content = Read::take(&mut self.source, length);
                if io::copy(&mut content, &mut io::sink())? != length {
                    return Err(bad_frame());
                }
            }
            Err(_) => return Err(bad_frame()),
        }
        Ok(())
    }

    /// Reads the next bytes of the current frame. 0 shows its end.
    fn read_frame(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.decoder.can_collect() == 0 && !self.decoder.is_finished() {
            self.decoder
                .decode_blocks(&mut self.source, BlockDecodingStrategy::UptoBlocks(1))
                .map_err(|_| bad_frame())?;
        }
        let count = self.decoder.read(buffer)?;
        let stored = self.decoder.get_checksum_from_data();
        if count == 0 && stored.is_some() && stored != self.decoder.get_calculated_checksum() {
            return Err(bad_frame());
        }
        Ok(count)
    }
}

impl<R: BufRead> Read for Frames<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            if self.in_frame {
                let count = self.read_frame(buffer)?;
                if count > 0 {
                    return Ok(count);
                }
                self.in_frame = false;
            }
            if self.source.fill_buf()?.is_empty() {
                return Ok(0);
            }
            self.start_frame()?;
        }
    }
}
