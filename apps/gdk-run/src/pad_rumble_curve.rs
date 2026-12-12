//! Single-strength rumble split between the two motors as a title's build
//! for a pad with adaptive triggers splits it (`MACBOX_TITLE_HOOKS`,
//! `[pad_rumble_curve]`; `MACBOX_PAD_EFFECTS=0` leaves it out).
//!
//! A title's pad manager may hold two rumble emitters: one with a level for
//! each motor, and one with a single strength that it splits between them by
//! a curve made for the console's own pad. The profile names the table entry
//! that holds the single-strength emitter, that emitter, and the two-motor
//! emitter with its object's table. The entry is pointed at [`single`], which
//! splits the strength by the other pad's curve and hands the result to the
//! two-motor emitter, as the title's emitter does with its own split; while
//! no connected controller has adaptive triggers it calls the title's
//! emitter unchanged.
//!
//! With strength `v` from 0 to 1: below 0.1 only the small motor runs, at
//! `5.8333 v + 0.41667`; from 0.1 the large motor runs at `0.925 v + 0.075`,
//! and from 0.9 the small motor also runs at full. The curve and the objects'
//! layout (the strength at `+0x10`, the id at `+8`; the two-motor object's
//! small and large levels at `+0x10` and `+0x14`) are the ones larp's
//! `ps5_rumble.rs` uses (GPL-3.0).

/// The split of strength `x`: (large motor, small motor).
#[cfg(any(windows, test))]
fn split(x: f32) -> (f32, f32) {
    let v = if x.is_nan() || x < 0.0 { 0.0 } else { x.min(1.0) };
    if v == 0.0 {
        (0.0, 0.0)
    } else if v < 0.1 {
        (0.0, v * 5.833_333_5 + 0.416_666_7)
    } else if v < 0.9 {
        (v * 0.925 + 0.075, 0.0)
    } else {
        (v * 0.925 + 0.075, 1.0)
    }
}

#[cfg(windows)]
mod host {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gdk_core::title_hooks::PadRumbleCurve;

    use super::split;

    type Single = extern "system" fn(*const u8, usize, usize);
    type Dual = extern "system" fn(*mut u8, usize, usize);

    static SINGLE: AtomicUsize = AtomicUsize::new(0);
    static DUAL: AtomicUsize = AtomicUsize::new(0);
    static DUAL_TABLE: AtomicUsize = AtomicUsize::new(0);

    extern "system" fn single(this: *const u8, arg: usize, sink: usize) {
        if !crate::pad_effects::has_triggers() {
            // SAFETY: the emitter the entry held until `install` replaced it.
            let original: Single = unsafe { std::mem::transmute(SINGLE.load(Ordering::Relaxed)) };
            original(this, arg, sink);
            return;
        }
        if sink == 0 || this.is_null() {
            return;
        }
        // SAFETY: `this` is the title's single-strength emitter object; the
        // object built here is what the title's emitter builds for its
        // two-motor emitter.
        unsafe {
            let strength = std::ptr::read_unaligned(this.add(0x10).cast::<f32>());
            let (large, small) = split(strength);
            let mut dual = [0u8; 0x18];
            dual[..8].copy_from_slice(&DUAL_TABLE.load(Ordering::Relaxed).to_le_bytes());
            dual[8..12].copy_from_slice(&std::ptr::read_unaligned(this.add(8).cast::<[u8; 4]>()));
            dual[0x10..0x14].copy_from_slice(&small.to_le_bytes());
            dual[0x14..0x18].copy_from_slice(&large.to_le_bytes());
            let emit: Dual = std::mem::transmute(DUAL.load(Ordering::Relaxed));
            emit(dual.as_mut_ptr(), arg, sink);
        }
    }

    /// Points the profile's table entry at [`single`] if it holds the emitter
    /// the profile names. Before any title thread runs.
    pub(crate) fn install(image_base: usize, image_size: usize, curve: PadRumbleCurve) -> bool {
        if crate::pad_effects::off() {
            return false;
        }
        let inside = [curve.single_rva, curve.dual_rva, curve.dual_table_rva]
            .iter()
            .all(|&rva| rva < image_size)
            && curve.slot_rva.saturating_add(size_of::<usize>()) <= image_size;
        let (Ok(slot), true) = (u32::try_from(curve.slot_rva), inside) else {
            tracing::warn!("title-hooks: the rumble curve's addresses are outside the image");
            return false;
        };
        let original = image_base + curve.single_rva;
        SINGLE.store(original, Ordering::Relaxed);
        DUAL.store(image_base + curve.dual_rva, Ordering::Relaxed);
        DUAL_TABLE.store(image_base + curve.dual_table_rva, Ordering::Relaxed);
        let hook = single as *const () as usize;
        if !gdk_loader::patch_code(image_base as u64, slot, &original.to_le_bytes(), &hook.to_le_bytes()) {
            tracing::warn!("title-hooks: the rumble curve's table entry does not hold this build's emitter");
            return false;
        }
        true
    }
}

#[cfg(windows)]
pub(crate) use host::install;

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn the_split_follows_the_curve() {
        assert_eq!(split(0.0), (0.0, 0.0));
        assert_eq!(split(-1.0), (0.0, 0.0));
        let (large, small) = split(0.05);
        assert_eq!(large, 0.0);
        assert!((small - 0.708_333).abs() < 1e-4);
        let (large, small) = split(0.5);
        assert!((large - 0.5375).abs() < 1e-6);
        assert_eq!(small, 0.0);
        let (large, small) = split(2.0);
        assert!((large - 1.0).abs() < 1e-6);
        assert_eq!(small, 1.0);
    }

    #[test]
    fn the_split_keeps_the_curve_at_both_thresholds() {
        let (large, small) = split(0.1);
        assert!((large - 0.1675).abs() < 1e-6);
        assert_eq!(small, 0.0);
        let (large, small) = split(0.9);
        assert!((large - 0.9075).abs() < 1e-6);
        assert_eq!(small, 1.0);
    }

    #[test]
    fn strengths_that_are_no_number_are_nothing() {
        assert_eq!(split(f32::NAN), (0.0, 0.0));
        assert_eq!(split(f32::NEG_INFINITY), (0.0, 0.0));
        assert_eq!(split(f32::INFINITY), (1.0, 1.0));
    }
}
