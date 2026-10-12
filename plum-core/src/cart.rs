//! Cartridges: the image formats (`.md`/`.gen` raw, `.smd` interleaved), the header at $100
//! (Genesis Software Manual, "ROM header") and what Plum takes from it: the region and the
//! backup RAM declaration.

use std::fmt;

/// A loaded cartridge.
#[derive(Clone)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Cart {
    /// The ROM, de-interleaved, padded to an even length.
    #[cfg_attr(feature = "savestate", serde(skip))]
    pub rom: Vec<u8>,
    pub header: Header,
}

/// What the ROM header says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Header {
    /// "SEGA MEGA DRIVE", "SEGA GENESIS" or whatever the cart has at $100 (16 bytes, trimmed).
    pub system: String,
    pub domestic_title: String,
    pub overseas_title: String,
    /// "GM XXXXXXXX-XX" and the like.
    pub product: String,
    pub checksum: u16,
    /// The device support string at $190 (J = 3-button pad, 6 = 6-button pad, ...).
    pub devices: String,
    /// The region field at $1F0 as written (old style "JUE", new style one hex digit).
    pub region_field: String,
    pub regions: Regions,
    /// Backup RAM declared at $1B0, if any.
    pub sram: Option<SramDecl>,
}

/// Regions a cart runs in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Regions {
    pub japan: bool,
    pub americas: bool,
    pub europe: bool,
}

/// A console region: what the version register reports and the video standard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub enum Region {
    /// Japan: NTSC, domestic.
    Japan,
    /// Americas: NTSC, overseas.
    Americas,
    /// Europe: PAL, overseas.
    Europe,
}

impl Region {
    pub fn pal(self) -> bool {
        self == Region::Europe
    }
    pub fn overseas(self) -> bool {
        self != Region::Japan
    }
}

impl Regions {
    /// The region to run as: the Americas if the cart allows it, then Europe, then Japan
    /// (a cart that declares nothing runs as Americas).
    pub fn preferred(self) -> Region {
        if self.americas || (!self.japan && !self.europe) {
            Region::Americas
        } else if self.europe {
            Region::Europe
        } else {
            Region::Japan
        }
    }

    /// Reads the region field: old-style letters (J, U, E; also 'A' Asia as Japan, 'B' Brazil as
    /// Americas, '4' Brazil and Americas), or new-style one hex digit (bit 0 Japan, bit 2
    /// Americas, bit 3 Europe).
    pub fn parse(field: &str) -> Regions {
        let mut r = Regions::default();
        let f = field.trim();
        let letters = f.chars().any(|c| matches!(c, 'J' | 'U' | 'E'));
        if !letters
            && f.len() == 1
            && let Some(d) = f.chars().next().and_then(|c| c.to_digit(16))
        {
            return Regions { japan: d & 1 != 0, americas: d & 4 != 0, europe: d & 8 != 0 };
        }
        for c in f.chars() {
            match c {
                'J' | 'A' => r.japan = true,
                'U' | 'B' | '4' => r.americas = true,
                'E' => r.europe = true,
                _ => {}
            }
        }
        r
    }
}

/// Backup RAM from the header ("RA" at $1B0): the address range and how it sits on the bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct SramDecl {
    pub start: u32,
    pub end: u32,
    /// The type byte at $1B2: bit 6 set = battery-backed; bits 4-3: 10 even bytes, 11 odd bytes,
    /// 00 both (16-bit).
    pub kind: u8,
}

impl SramDecl {
    /// Only odd addresses (the common case: an 8-bit RAM on D7-D0).
    pub fn odd_only(&self) -> bool {
        (self.kind >> 3) & 3 == 3
    }
    /// Only even addresses.
    pub fn even_only(&self) -> bool {
        (self.kind >> 3) & 3 == 2
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CartError {
    TooSmall(usize),
    TooLarge(usize),
}

impl fmt::Display for CartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CartError::TooSmall(n) => write!(f, "{n} bytes is too small for a cartridge (the header ends at $200)"),
            CartError::TooLarge(n) => write!(f, "{n} bytes is larger than the 10 MB a mapper can address"),
        }
    }
}

impl std::error::Error for CartError {}

/// The image formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// `.md`, `.gen`: the ROM as the 68000 sees it, big-endian words.
    Raw,
    /// `.smd`: a 512-byte header, then 16 KB blocks each holding the block's odd bytes
    /// followed by its even bytes.
    Interleaved,
}

/// Whether `data` looks like an interleaved (SMD) image: a 512-byte copier header whose byte 8
/// and 9 are $AA $BB, with the rest a whole number of 16 KB blocks.
pub fn looks_interleaved(data: &[u8]) -> bool {
    data.len() > 512 && (data.len() - 512).is_multiple_of(0x4000) && data[8] == 0xAA && data[9] == 0xBB
}

/// De-interleaves an SMD image (with its 512-byte header).
pub fn deinterleave(data: &[u8]) -> Vec<u8> {
    let body = &data[512..];
    let mut out = vec![0u8; body.len()];
    for (b, block) in body.chunks(0x4000).enumerate() {
        let half = block.len() / 2;
        let base = b * 0x4000;
        for i in 0..half {
            out[base + 2 * i + 1] = block[i];
            out[base + 2 * i] = block[half + i];
        }
    }
    out
}

fn text(rom: &[u8], at: usize, len: usize) -> String {
    let bytes = &rom[at..at + len];
    let s: String = bytes.iter().map(|&b| if (0x20..0x7F).contains(&b) { b as char } else { ' ' }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn be32(rom: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(rom[at..at + 4].try_into().unwrap())
}

impl Header {
    /// Reads the header of a de-interleaved ROM (at least $200 bytes).
    pub fn parse(rom: &[u8]) -> Header {
        let region_field = text(rom, 0x1F0, 3);
        let sram = if &rom[0x1B0..0x1B2] == b"RA" {
            let start = be32(rom, 0x1B4);
            let end = be32(rom, 0x1B8);
            (end >= start && start >= 0x20_0000 && end < 0x40_0000).then_some(SramDecl { start, end, kind: rom[0x1B2] })
        } else {
            None
        };
        Header {
            system: text(rom, 0x100, 16),
            domestic_title: text(rom, 0x120, 48),
            overseas_title: text(rom, 0x150, 48),
            product: text(rom, 0x180, 14),
            checksum: u16::from_be_bytes([rom[0x18E], rom[0x18F]]),
            devices: text(rom, 0x190, 16),
            regions: Regions::parse(&region_field),
            region_field,
            sram,
        }
    }

    /// The title to show: the overseas title, else the domestic one.
    pub fn title(&self) -> &str {
        if self.overseas_title.is_empty() { &self.domestic_title } else { &self.overseas_title }
    }
}

impl Cart {
    /// Loads an image, detecting an interleaved (SMD) one by its header whatever its name.
    pub fn load(data: &[u8]) -> Result<Cart, CartError> {
        let format = if looks_interleaved(data) { Format::Interleaved } else { Format::Raw };
        Cart::load_as(data, format)
    }

    /// Loads an image in a given format.
    pub fn load_as(data: &[u8], format: Format) -> Result<Cart, CartError> {
        let mut rom = match format {
            Format::Raw => data.to_vec(),
            Format::Interleaved => {
                if data.len() <= 512 {
                    return Err(CartError::TooSmall(data.len()));
                }
                deinterleave(data)
            }
        };
        if rom.len() < 0x200 {
            return Err(CartError::TooSmall(rom.len()));
        }
        if rom.len() > 10 * 1024 * 1024 {
            return Err(CartError::TooLarge(rom.len()));
        }
        if rom.len() % 2 != 0 {
            rom.push(0xFF);
        }
        let header = Header::parse(&rom);
        Ok(Cart { rom, header })
    }

    /// The checksum the header should hold: the 16-bit sum of the words from $200 to the end.
    pub fn computed_checksum(&self) -> u16 {
        self.rom[0x200..].chunks(2).fold(0u16, |s, w| s.wrapping_add(u16::from_be_bytes([w[0], *w.get(1).unwrap_or(&0)])))
    }

    /// The initial SSP and PC (vectors 0 and 1).
    pub fn reset_vectors(&self) -> (u32, u32) {
        (be32(&self.rom, 0), be32(&self.rom, 4))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn rom_with(region: &[u8], sram: Option<(u8, u32, u32)>) -> Vec<u8> {
        let mut r = vec![0u8; 0x400];
        r[0..4].copy_from_slice(&0x00FF_FE00u32.to_be_bytes());
        r[4..8].copy_from_slice(&0x0000_0200u32.to_be_bytes());
        r[0x100..0x110].copy_from_slice(b"SEGA GENESIS    ");
        r[0x150..0x158].copy_from_slice(b"TEST CRT");
        r[0x1F0..0x1F0 + region.len()].copy_from_slice(region);
        if let Some((kind, start, end)) = sram {
            r[0x1B0] = b'R';
            r[0x1B1] = b'A';
            r[0x1B2] = kind;
            r[0x1B3] = 0x20;
            r[0x1B4..0x1B8].copy_from_slice(&start.to_be_bytes());
            r[0x1B8..0x1BC].copy_from_slice(&end.to_be_bytes());
        }
        r
    }

    #[test]
    fn regions_old_and_new_style() {
        assert_eq!(Regions::parse("JUE"), Regions { japan: true, americas: true, europe: true });
        assert_eq!(Regions::parse("U"), Regions { japan: false, americas: true, europe: false });
        assert_eq!(Regions::parse("E  "), Regions { japan: false, americas: false, europe: true });
        assert_eq!(Regions::parse("4"), Regions { japan: false, americas: true, europe: false });
        assert_eq!(Regions::parse("F"), Regions { japan: true, americas: true, europe: true });
        assert_eq!(Regions::parse("8"), Regions { japan: false, americas: false, europe: true });
        assert_eq!(Regions::parse("1"), Regions { japan: true, americas: false, europe: false });
        assert_eq!(Regions::parse("JU").preferred(), Region::Americas);
        assert_eq!(Regions::parse("E").preferred(), Region::Europe);
        assert_eq!(Regions::parse("J").preferred(), Region::Japan);
        assert_eq!(Regions::parse("").preferred(), Region::Americas);
    }

    #[test]
    fn header_and_sram() {
        let c = Cart::load(&rom_with(b"JUE", Some((0xF8, 0x20_0001, 0x20_3FFF)))).unwrap();
        assert_eq!(c.header.system, "SEGA GENESIS");
        assert_eq!(c.header.title(), "TEST CRT");
        assert_eq!(c.reset_vectors(), (0x00FF_FE00, 0x200));
        let s = c.header.sram.unwrap();
        assert!(s.odd_only() && s.kind & 0x40 != 0);
        assert_eq!((s.start, s.end), (0x20_0001, 0x20_3FFF));
        assert!(Cart::load(&rom_with(b"U", None)).unwrap().header.sram.is_none());
    }

    #[test]
    fn smd_deinterleaves() {
        let raw: Vec<u8> = (0..0x8000u32).map(|i| (i * 7 + i / 256) as u8).collect();
        let mut smd = vec![0u8; 512];
        smd[0] = 2;
        smd[8] = 0xAA;
        smd[9] = 0xBB;
        for block in raw.chunks(0x4000) {
            smd.extend(block.iter().skip(1).step_by(2));
            smd.extend(block.iter().step_by(2));
        }
        assert!(looks_interleaved(&smd));
        assert!(!looks_interleaved(&raw));
        assert_eq!(Cart::load(&smd).unwrap().rom, raw);
    }

    #[test]
    fn too_small() {
        assert_eq!(Cart::load(&[0; 0x100]).err(), Some(CartError::TooSmall(0x100)));
    }
}
