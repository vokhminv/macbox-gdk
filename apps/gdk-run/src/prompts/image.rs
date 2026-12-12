//! The mapped title image, as the prompt hook asks it for addresses.

use std::sync::atomic::AtomicUsize;

/// Why an address in an image could not be used for a hook.
#[derive(Debug, thiserror::Error)]
pub enum SlotError {
    #[error("{rva:#x} is outside the image")]
    OutsideImage { rva: u32 },
    #[error("the pointer slot at {rva:#x} is not 8-byte aligned")]
    Misaligned { rva: u32 },
    #[error("the pointer slot at {rva:#x} could not be written")]
    Unwritable { rva: u32 },
}

/// The image's base and size.
#[derive(Debug, Clone, Copy)]
pub struct LoadedImage {
    base: usize,
    size: usize,
}

impl LoadedImage {
    pub fn new(base: usize, size: usize) -> Self {
        Self { base, size }
    }

    pub fn base(&self) -> usize {
        self.base
    }

    /// The address of the code at `rva`.
    pub fn code_address(&self, rva: u32) -> Result<usize, SlotError> {
        if (rva as usize) < self.size {
            Ok(self.base + rva as usize)
        } else {
            Err(SlotError::OutsideImage { rva })
        }
    }

    fn slot(&self, rva: u32) -> Result<usize, SlotError> {
        if (rva as usize).saturating_add(size_of::<usize>()) > self.size {
            return Err(SlotError::OutsideImage { rva });
        }
        if rva % 8 != 0 {
            return Err(SlotError::Misaligned { rva });
        }
        Ok(self.base + rva as usize)
    }

    /// The pointer in the slot at `rva`.
    ///
    /// # Safety
    /// The image is mapped and no title thread writes the slot.
    pub unsafe fn read_pointer(&self, rva: u32) -> Result<usize, SlotError> {
        let slot = self.slot(rva)?;
        // SAFETY: inside the mapped image and aligned, checked above.
        Ok(unsafe { std::ptr::read_volatile(slot as *const usize) })
    }

    /// Puts `value` in the slot at `rva`.
    ///
    /// # Safety
    /// The image is mapped and no title thread runs.
    pub unsafe fn write_pointer(&self, rva: u32, value: usize) -> Result<(), SlotError> {
        // SAFETY: as this function's contract.
        let old = unsafe { self.read_pointer(rva) }?;
        if gdk_loader::patch_code(self.base as u64, rva, &old.to_le_bytes(), &value.to_le_bytes()) {
            Ok(())
        } else {
            Err(SlotError::Unwritable { rva })
        }
    }

    /// Detours the function at `at`, whose first bytes are `entry` (whole
    /// instructions with no relative operand), to `hook`; `original` takes
    /// the way to the function as it was.
    ///
    /// # Safety
    /// `at` is the start of a function of the image, `hook` has its
    /// signature, and no title thread runs.
    pub unsafe fn detour(
        &self,
        at: usize,
        entry: &[u8],
        hook: usize,
        original: &AtomicUsize,
    ) -> Result<(), gdk_loader::detour::DetourError> {
        // SAFETY: as this function's contract.
        unsafe { gdk_loader::detour::detour(self.base, self.size, at, entry, &[], hook, original) }
    }
}
