//! Plum's C ABI for the Fruit Basket iOS and Android apps. CORE-ABI v1.3 lands at M6; until
//! then this crate only proves that plum-core builds for the apps' targets.

/// The ABI revision this library implements (0 until M6).
#[unsafe(no_mangle)]
pub extern "C" fn fb_plum_abi_version() -> u32 {
    0
}
