// Lets Windows read a file that is still being downloaded.
use crate::download::Download;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use windows::{
    Foundation::{IClosable, IClosable_Impl},
    Storage::Streams::*,
    Win32::{
        Foundation::{E_ABORT, E_NOTIMPL},
        System::WinRT::IBufferByteAccess,
    },
    core::{AgileReference, Interface, Ref, Result, implement},
};
use windows_future::{IAsyncOperation, IAsyncOperationWithProgress};

#[implement(IRandomAccessStream, IInputStream, IOutputStream, IClosable)]
struct Growing {
    download: Arc<Download>,
    position: AtomicU64,
}

pub fn stream(download: &Arc<Download>) -> IRandomAccessStream {
    at(download, 0)
}

fn at(download: &Arc<Download>, position: u64) -> IRandomAccessStream {
    Growing {
        download: download.clone(),
        position: position.into(),
    }
    .into()
}

impl IClosable_Impl for Growing_Impl {
    fn Close(&self) -> Result<()> {
        Ok(())
    }
}

impl IInputStream_Impl for Growing_Impl {
    fn ReadAsync(
        &self,
        buffer: Ref<IBuffer>,
        count: u32,
        _: InputStreamOptions,
    ) -> Result<IAsyncOperationWithProgress<IBuffer, u32>> {
        let buffer = buffer.ok()?;
        let count = count.min(buffer.Capacity()?);
        let buffer = AgileReference::new(buffer)?;
        let download = self.download.clone();
        let position = self.position.fetch_add(count.into(), Ordering::Relaxed);
        // The wait for the network happens on a thread of the Windows pool.
        Ok(IAsyncOperationWithProgress::spawn(move || {
            let buffer = buffer.resolve()?;
            let bytes = unsafe {
                let data = buffer.cast::<IBufferByteAccess>()?.Buffer()?;
                std::slice::from_raw_parts_mut(data, count as usize)
            };
            let read = download.read(position, bytes).map_err(|_| E_ABORT)?;
            buffer.SetLength(read as u32)?;
            Ok(buffer)
        }))
    }
}

impl IOutputStream_Impl for Growing_Impl {
    fn WriteAsync(&self, _: Ref<IBuffer>) -> Result<IAsyncOperationWithProgress<u32, u32>> {
        Err(E_NOTIMPL.into())
    }
    fn FlushAsync(&self) -> Result<IAsyncOperation<bool>> {
        Err(E_NOTIMPL.into())
    }
}

impl IRandomAccessStream_Impl for Growing_Impl {
    fn Size(&self) -> Result<u64> {
        Ok(self.download.len())
    }
    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetInputStreamAt(&self, position: u64) -> Result<IInputStream> {
        at(&self.download, position).cast()
    }
    fn GetOutputStreamAt(&self, _: u64) -> Result<IOutputStream> {
        Err(E_NOTIMPL.into())
    }
    fn Position(&self) -> Result<u64> {
        Ok(self.position.load(Ordering::Relaxed))
    }
    fn Seek(&self, position: u64) -> Result<()> {
        self.position.store(position, Ordering::Relaxed);
        Ok(())
    }
    fn CloneStream(&self) -> Result<IRandomAccessStream> {
        Ok(at(&self.download, 0))
    }
    fn CanRead(&self) -> Result<bool> {
        Ok(true)
    }
    fn CanWrite(&self) -> Result<bool> {
        Ok(false)
    }
}
