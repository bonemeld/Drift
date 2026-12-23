//! What the Windows Runtime pieces share: joining its apartment, and bytes as one of its streams.

use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::Result;

/// Readies the calling thread to use the runtime.
pub fn ready() {
    // SAFETY: joining the thread's multithreaded apartment has no preconditions; one it already joined says so.
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
}

pub fn stream(bytes: &[u8]) -> Result<InMemoryRandomAccessStream> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    Ok(stream)
}
