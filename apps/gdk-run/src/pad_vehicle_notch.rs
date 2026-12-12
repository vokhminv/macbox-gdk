//! The throttle trigger's bump in vehicles, as a title's build for a pad with
//! adaptive triggers sets it (`MACBOX_TITLE_HOOKS`, `[pad_vehicle_notch]`;
//! `MACBOX_PAD_EFFECTS=0` leaves it out).
//!
//! A title may keep a per-frame vehicle trigger producer that drives its
//! trigger-effect sources by name, and on the console whose pad has no
//! adaptive triggers only turn the "notch" source off. The profile names the
//! producer's call and the title functions the other build's block uses; the
//! call is wrapped by [`producer`], which runs the title's producer and then,
//! while a connected controller has adaptive triggers, does what that block
//! does:
//!
//! - only for vehicle classes other than 8, with the producer's gate and the
//!   vehicle's flag component's byte `+0x14d` (no component counts as set);
//! - classes 9 to 11 take the profile the chooser picks as it is;
//! - otherwise the profile holds while the vehicle's gear component has both
//!   words at `+0x5d0` and `+0x5d8` set, recording the throttle each frame;
//!   without them it holds only while the throttle stays within 0.1 of the
//!   recorded value, and is dropped (the record reset to -1) once it moves
//!   further.
//!
//! The throttle is the pad's right trigger after its dead zone (the pad
//! object's `+0x4c`), the trigger the bump is shown on. The block, the
//! objects' offsets and the decision are the ones larp's `vehicle_notch.rs`
//! runs (GPL-3.0).

/// Whether the profile is applied this frame; `recorded` is the stored
/// throttle.
#[cfg(any(windows, test))]
fn decide(class: u8, gated: bool, geared: bool, throttle: f32, recorded: &mut f32) -> bool {
    if !gated {
        return false;
    }
    if (9..=11).contains(&class) {
        return true;
    }
    if geared {
        *recorded = throttle;
        return true;
    }
    if *recorded + 0.1 > throttle && throttle > *recorded - 0.1 {
        return true;
    }
    *recorded = -1.0;
    false
}

#[cfg(windows)]
mod host {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

    use gdk_core::title_hooks::PadVehicleNotch;

    use super::decide;

    type Producer = extern "system" fn(usize, usize) -> u8;
    type Lookup = extern "system" fn(u32) -> usize;
    type Mode = extern "system" fn(usize) -> u32;
    type Chooser = extern "system" fn(usize, *mut u32, *mut u32, u8) -> u64;
    type Gate = extern "system" fn(u32, u64, u8) -> u8;
    type Find = extern "system" fn(usize, *mut [u8; 4], u32) -> u64;
    type Get = extern "system" fn(usize, *mut [usize; 2], *const [u8; 4]) -> u64;
    type IsType = extern "system" fn(usize, u32) -> u8;
    type SetKey = extern "system" fn(usize, u32);

    /// The profile and the image's base.
    static SITE: OnceLock<(usize, PadVehicleNotch)> = OnceLock::new();
    /// The recorded throttle, as f32 bits; -1 at start.
    static RECORDED: AtomicU32 = AtomicU32::new(0xbf80_0000);

    /// The title function at `rva`.
    fn at<T>(base: usize, rva: usize) -> T {
        let address = base + rva;
        // SAFETY: `T` is the function pointer type of the title function the
        // profile names at `rva`.
        unsafe { std::mem::transmute_copy(&address) }
    }

    /// The right trigger, 0 to 1 after the pad's dead zone, or -1 without a
    /// pad.
    fn throttle() -> f32 {
        let pad = crate::pad_effects::pad();
        if pad == 0 {
            return -1.0;
        }
        // SAFETY: the pad object the title passed its apply function; it
        // lives as long as the pad does.
        let v = unsafe { std::ptr::read_unaligned((pad + 0x4c) as *const f32) };
        if v.is_finite() { v.clamp(-1.0, 1.0) } else { -1.0 }
    }

    extern "system" fn producer(owner: usize, player: usize) -> u8 {
        let Some(&(base, site)) = SITE.get() else {
            return 0;
        };
        let original: Producer = at(base, site.producer_rva);
        let result = original(owner, player);
        if crate::pad_effects::has_triggers() {
            // SAFETY: where the title calls its producer, with its arguments.
            unsafe { notch(base, &site, owner, player) };
        }
        result
    }

    /// The other build's block for the notch source, after the producer.
    ///
    /// # Safety
    /// `owner` and `player` are what the title passes its vehicle producer.
    unsafe fn notch(base: usize, site: &PadVehicleNotch, owner: usize, player: usize) {
        if owner == 0 || player == 0 {
            return;
        }
        // SAFETY: (whole block) the reads follow the producer's own; the
        // calls are the title functions it and the other build's block call,
        // on the title's thread, with the arguments they are given there.
        unsafe {
            let player_id = *((player + 156) as *const u32);
            let holder = at::<Lookup>(base, site.player_vehicle_rva)(player_id);
            if holder == 0 || *((holder + 16) as *const u8) & 0x20 == 0 {
                return;
            }
            let vehicle = *((holder + 2200) as *const usize);
            if vehicle == 0 {
                return;
            }
            let class = *((vehicle + 250) as *const u8);
            if class == 8 {
                return;
            }
            let vehicle_id = *((vehicle + 156) as *const u32);
            let mode = at::<Mode>(base, site.control_mode_rva)(player);
            let simple = (mode & !2) == 0 || mode == 3;
            let (mut key, mut other) = (0u32, 0u32);
            at::<Chooser>(base, site.profile_chooser_rva)(vehicle, &mut key, &mut other, u8::from(simple));
            let gate = at::<Gate>(base, site.producer_gate_rva)(player_id, u64::from(vehicle_id), class) != 0;
            let flagged = match at::<Lookup>(base, site.flag_component_rva)(vehicle_id) {
                0 => true,
                c => *((c + 0x14d) as *const u8) != 0,
            };
            let geared = match at::<Lookup>(base, site.gear_component_rva)(vehicle_id) {
                0 => false,
                c => {
                    std::ptr::read_unaligned((c + 0x5d0) as *const u16) != 0xffff
                        && std::ptr::read_unaligned((c + 0x5d8) as *const u16) != 0xffff
                }
            };
            let mut recorded = f32::from_bits(RECORDED.load(Ordering::Relaxed));
            let apply = decide(class, gate && flagged, geared, throttle(), &mut recorded);
            RECORDED.store(recorded.to_bits(), Ordering::Relaxed);

            let registry = owner + 704;
            let mut handle = [0u8; 4];
            at::<Find>(base, site.source_find_rva)(registry, &mut handle, site.notch_source);
            if handle[2] == 0 || u16::from_le_bytes([handle[0], handle[1]]) == 0 {
                return;
            }
            let key_handle = [handle[0], handle[1], handle[2], 0];
            let mut got = [0usize; 2];
            at::<Get>(base, site.source_get_rva)(registry, &mut got, &key_handle);
            let (refs, source) = (got[0], got[1]);
            if source == 0 {
                return;
            }
            let table = *(source as *const *const usize);
            let is_type: IsType = std::mem::transmute(*table);
            let busy = &*((owner + 744) as *const AtomicI32);
            if is_type(source, site.source_type) != 0 {
                busy.fetch_add(1, Ordering::SeqCst);
                (*(refs as *const AtomicI32)).fetch_sub(1, Ordering::SeqCst);
                if apply {
                    let set_key: SetKey = std::mem::transmute(*table.add(10));
                    set_key(source, key);
                } else {
                    *((source + 24) as *mut u8) = 0;
                }
                busy.fetch_sub(1, Ordering::SeqCst);
            } else {
                (*(refs as *const AtomicI32)).fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    /// Wraps the producer's call if it is the call the profile names. Before
    /// any title thread runs.
    pub(crate) fn install(image_base: usize, image_size: usize, site: PadVehicleNotch) -> bool {
        if crate::pad_effects::off() {
            return false;
        }
        let functions = [
            site.producer_rva,
            site.player_vehicle_rva,
            site.control_mode_rva,
            site.profile_chooser_rva,
            site.producer_gate_rva,
            site.source_find_rva,
            site.source_get_rva,
            site.flag_component_rva,
            site.gear_component_rva,
        ];
        if functions.iter().any(|&rva| rva >= image_size) || site.call_site_rva.saturating_add(5) > image_size {
            tracing::warn!("title-hooks: the vehicle notch's addresses are outside the image");
            return false;
        }
        if SITE.set((image_base, site)).is_err() {
            return false;
        }
        // SAFETY: inside the mapped image, `producer` has the producer's
        // signature, and nothing of the image runs yet; `call_site` checks
        // that the call is the producer's.
        match unsafe {
            gdk_loader::detour::call_site(
                image_base,
                image_size,
                image_base + site.call_site_rva,
                image_base + site.producer_rva,
                producer as *const () as usize,
            )
        } {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "title-hooks: the vehicle notch's call is not this build's");
                false
            }
        }
    }
}

#[cfg(windows)]
pub(crate) use host::install;

#[cfg(test)]
mod tests {
    use super::decide;

    #[test]
    fn decisions() {
        let mut r = -1.0;
        assert!(!decide(0, false, true, 0.5, &mut r));
        assert_eq!(r, -1.0);
        assert!(decide(10, true, false, 0.9, &mut r));
        assert_eq!(r, -1.0);
        assert!(decide(0, true, true, 0.4, &mut r));
        assert_eq!(r, 0.4);
        assert!(decide(0, true, false, 0.45, &mut r));
        assert!(decide(0, true, false, 0.35, &mut r));
        assert!(!decide(0, true, false, 0.55, &mut r));
        assert_eq!(r, -1.0);
        assert!(!decide(0, true, false, 0.0, &mut r));
        assert!(decide(0, true, false, -1.0, &mut r));
    }

    #[test]
    fn the_window_leaves_out_both_of_its_ends() {
        let mut recorded = 0.4;
        assert!(decide(0, true, false, 0.499, &mut recorded));
        let mut recorded = 0.4;
        assert!(!decide(0, true, false, 0.5, &mut recorded));
        assert_eq!(recorded, -1.0);
        let mut recorded = 0.4;
        assert!(!decide(0, true, false, 0.3, &mut recorded));
    }
}
