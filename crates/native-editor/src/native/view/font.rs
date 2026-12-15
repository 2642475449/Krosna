//! Use the same bundled face as the workbench without installing fonts on the machine.
use windows::{
    core::{w, Interface, Result},
    Win32::{Foundation::BOOL, Graphics::DirectWrite::*},
};

const GEIST: &[u8] =
    include_bytes!("../../../../../src/assets/fonts/geist-mono-latin-400-normal.woff2");

struct Registration {
    dw: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
}
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            let _ = self.dw.UnregisterFontFileLoader(&self.loader);
        }
    }
}

pub(super) struct CodeFont {
    pub collection: IDWriteFontCollection,
    _registration: Registration,
}

impl CodeFont {
    pub fn load(factory: &IDWriteFactory) -> Result<Self> {
        unsafe {
            let dw = factory.cast::<IDWriteFactory5>()?;
            let stream = dw.UnpackFontFile(
                DWRITE_CONTAINER_TYPE_WOFF2,
                GEIST.as_ptr().cast(),
                GEIST.len() as u32,
            )?;
            let size = stream.GetFileSize()?;
            let loader = dw.CreateInMemoryFontFileLoader()?;
            dw.RegisterFontFileLoader(&loader)?;
            let registration = Registration { dw, loader };
            let mut data = std::ptr::null_mut();
            let mut context = std::ptr::null_mut();
            stream.ReadFileFragment(&mut data, 0, size, &mut context)?;
            // No owner object: DirectWrite copies the fragment before returning.
            let file = registration.loader.CreateInMemoryFontFileReference(
                factory,
                data,
                size as u32,
                None,
            );
            stream.ReleaseFileFragment(context);
            let builder = registration.dw.CreateFontSetBuilder()?;
            builder.AddFontFile(&file?)?;
            let collection: IDWriteFontCollection = registration
                .dw
                .CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?
                .cast()?;
            let mut found = BOOL(0);
            let mut index = 0;
            collection.FindFamilyName(w!("Geist Mono"), &mut index, &mut found)?;
            if !found.as_bool() {
                return Err(windows::core::Error::from(
                    windows::Win32::Foundation::E_FAIL,
                ));
            }
            Ok(Self {
                collection,
                _registration: registration,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_webfont_is_a_directwrite_family() {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).unwrap();
            if factory.cast::<IDWriteFactory5>().is_ok() {
                CodeFont::load(&factory).unwrap();
            }
        }
    }
}
