//! Plum's test harness library: loading carts, running, hashing and dumping the picture, for the
//! headless runner, the `plum-test` CLI and the integration tests.

pub mod cpm;

use plum_core::Genesis;
use plum_core::cart::{Cart, Format, Region};
use std::io::Read;
use std::path::{Path, PathBuf};

/// A directory from env var `var`, relative paths taken from the workspace root. `None` when
/// unset (tests skip), unless `PLUM_TESTS_REQUIRED=1`, which makes a missing test directory a
/// failure (CI sets it). `PLUM_ROMS` (commercial carts) is never required.
fn env_dir(var: &str, required: bool) -> Option<PathBuf> {
    match std::env::var_os(var) {
        Some(d) => {
            let p = PathBuf::from(d);
            Some(if p.is_relative() { Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(p) } else { p })
        }
        None => {
            if required && std::env::var("PLUM_TESTS_REQUIRED").as_deref() == Ok("1") {
                panic!("{var} is unset and PLUM_TESTS_REQUIRED=1");
            }
            None
        }
    }
}

/// `PLUM_TESTS_REQUIRED=1`: missing test data is a failure, not a skip (CI).
pub fn tests_required() -> bool {
    std::env::var("PLUM_TESTS_REQUIRED").as_deref() == Ok("1")
}

/// The test directory (`PLUM_TESTS_DIR`, filled by `scripts/fetch-tests.ps1`).
pub fn tests_dir() -> Option<PathBuf> {
    env_dir("PLUM_TESTS_DIR", true)
}

/// The commercial cart directory (`PLUM_ROMS`). Read only: never write files beside the carts.
pub fn roms_dir() -> Option<PathBuf> {
    env_dir("PLUM_ROMS", false)
}

/// The cart image extensions Plum claims (never `.bin`: other fruits own it).
pub const EXTENSIONS: [&str; 3] = ["md", "gen", "smd"];

fn ext_of(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn format_of(name: &str) -> Format {
    if ext_of(name) == "smd" { Format::Interleaved } else { Format::Raw }
}

/// Reads a cart image: `.md`, `.gen`, `.smd`, or the first of those inside a `.zip`. Returns the
/// bytes and the format their name implies (an interleaved image is also recognised by its
/// header whatever its name).
pub fn read_image(path: &Path) -> anyhow::Result<(Vec<u8>, Format)> {
    let name = path.to_string_lossy();
    let ext = ext_of(&name);
    if ext == "zip" {
        let file = std::fs::File::open(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file))?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let inner = entry.name()?.to_string();
            if entry.is_file() && EXTENSIONS.contains(&ext_of(&inner).as_str()) {
                let mut bytes = Vec::with_capacity(entry.size() as usize);
                entry.read_to_end(&mut bytes)?;
                return Ok((bytes, format_of(&inner)));
            }
        }
        anyhow::bail!("{}: no .md, .gen or .smd inside", path.display());
    }
    if !EXTENSIONS.contains(&ext.as_str()) {
        anyhow::bail!("{}: not a cart image (.md, .gen, .smd, or one of them in a .zip)", path.display());
    }
    let bytes = std::fs::read(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    Ok((bytes, format_of(&name)))
}

/// Loads a cart image.
pub fn load_cart(path: &Path) -> anyhow::Result<Cart> {
    let (bytes, format) = read_image(path)?;
    let format = if plum_core::cart::looks_interleaved(&bytes) { Format::Interleaved } else { format };
    Cart::load_as(&bytes, format).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

/// A region by name: japan, americas (usa, us, u) or europe (eu, e, pal).
pub fn parse_region(name: &str) -> anyhow::Result<Region> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "japan" | "j" | "jp" => Region::Japan,
        "americas" | "usa" | "us" | "u" => Region::Americas,
        "europe" | "eu" | "e" | "pal" => Region::Europe,
        _ => anyhow::bail!("region {name:?}: japan, americas or europe"),
    })
}

/// Opens a cart and powers on, in `region` or the one its header prefers.
pub fn open_in(path: &Path, region: Option<Region>) -> anyhow::Result<Genesis> {
    Ok(Genesis::new(load_cart(path)?, region))
}

/// Opens a cart and powers on.
pub fn open(path: &Path) -> anyhow::Result<Genesis> {
    open_in(path, None)
}

/// Powers the console off and on again with the cart at `path` (the same one `g` plays), in
/// `g`'s region, keeping the cart's backup RAM as a frontend keeps its save file.
pub fn power_cycle(g: &Genesis, path: &Path) -> anyhow::Result<Genesis> {
    let mut new = open_in(path, Some(g.sys.region))?;
    if let Some(sram) = g.sram() {
        new.load_sram(sram);
    }
    Ok(new)
}

/// Writes stereo 16-bit samples at `rate` as a WAV file.
pub fn write_wav(path: &Path, rate: u32, samples: &[[i16; 2]]) -> anyhow::Result<()> {
    let data = samples.len() as u32 * 4;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s[0].to_le_bytes());
        b.extend_from_slice(&s[1].to_le_bytes());
    }
    std::fs::write(path, b).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

/// Opens a cart and runs it for `frames` frames with no input.
pub fn run(path: &Path, frames: u32) -> anyhow::Result<Genesis> {
    let mut g = open(path)?;
    for _ in 0..frames {
        g.run_frame();
    }
    Ok(g)
}

/// The displayed picture: width, height, RGBA8.
pub fn picture(g: &Genesis) -> (u32, u32, Vec<u8>) {
    let (w, h) = g.display_size();
    let mut px = Vec::new();
    g.display_rgba(&mut px);
    (w, h, px)
}

/// xxh3-64 of the displayed picture (width and height as u32 LE, then RGBA8 rows), the
/// golden-file hash.
pub fn frame_hash(g: &Genesis) -> u64 {
    let (w, h, px) = picture(g);
    let mut bytes = Vec::with_capacity(8 + px.len());
    bytes.extend_from_slice(&w.to_le_bytes());
    bytes.extend_from_slice(&h.to_le_bytes());
    bytes.extend_from_slice(&px);
    xxhash_rust::xxh3::xxh3_64(&bytes)
}

/// Writes the displayed picture as an RGB PNG at its native size.
pub fn write_png(g: &Genesis, path: &Path) -> anyhow::Result<()> {
    let (w, h, px) = picture(g);
    let rgb: Vec<u8> = px.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgb)?;
    Ok(())
}

/// The line `plum-test` prints about what it loaded.
pub fn boot_line(path: &Path, g: &Genesis) -> String {
    let h = &g.sys.cart.header;
    let (ssp, pc) = g.sys.cart.reset_vectors();
    format!(
        "{}\t{:?}\tssp={ssp:08x}\tpc={pc:08x}\tregion={} ({:?})\tsram={}\t{}",
        path.display(),
        h.title(),
        h.region_field,
        g.sys.region,
        h.sram.map(|s| format!("{:06x}-{:06x}/{:02x}", s.start, s.end, s.kind)).unwrap_or_else(|| "none".into()),
        h.product
    )
}

/// An input script: buttons held from frame `at` (0-based, the frame they are held during) for
/// `frames` frames. With `every = N` the step repeats every N frames until frame `until`
/// (exclusive). `pad = 2` puts the step on pad 2.
///
/// ```toml
/// [[step]]
/// at = 300
/// buttons = ["START"]
/// frames = 4
/// ```
#[derive(serde::Deserialize, Default, Clone)]
pub struct InputScript {
    #[serde(default)]
    pub step: Vec<Step>,
}

#[derive(serde::Deserialize, Clone)]
pub struct Step {
    pub at: u32,
    #[serde(default)]
    pub buttons: Vec<String>,
    #[serde(default = "one")]
    pub frames: u32,
    /// Repeat every this many frames ...
    pub every: Option<u32>,
    /// ... up to this frame (exclusive; required with `every`).
    pub until: Option<u32>,
    /// The pad (1 or 2).
    #[serde(default = "one")]
    pub pad: u32,
}

impl Step {
    /// The step is held during `frame`.
    pub fn covers(&self, frame: u32) -> bool {
        match (self.every, self.until) {
            (Some(n), Some(end)) if n > 0 => frame >= self.at && frame < end && (frame - self.at) % n < self.frames,
            _ => frame >= self.at && frame < self.at + self.frames,
        }
    }
}

fn one() -> u32 {
    1
}

impl InputScript {
    pub fn load(path: &Path) -> anyhow::Result<InputScript> {
        let text = std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        Ok(toml::from_str(&text)?)
    }

    /// The buttons held on pad `pad` (1 or 2) during `frame` (see [`button_bit`]).
    pub fn buttons(&self, pad: u32, frame: u32) -> anyhow::Result<u16> {
        let mut held = 0;
        for s in &self.step {
            if s.pad == pad && s.covers(frame) {
                for b in &s.buttons {
                    held |= button_bit(b).ok_or_else(|| anyhow::anyhow!("unknown button {b}"))?;
                }
            }
        }
        Ok(held)
    }
}

/// The pad's buttons as `Genesis::set_buttons` takes them: UP DOWN LEFT RIGHT B C A START (bits
/// 0-7), Z Y X MODE (bits 8-11). Active-high.
pub fn button_bit(name: &str) -> Option<u16> {
    const NAMES: [&str; 12] = ["UP", "DOWN", "LEFT", "RIGHT", "B", "C", "A", "START", "Z", "Y", "X", "MODE"];
    let i = NAMES.iter().position(|&n| n.eq_ignore_ascii_case(name))?;
    Some(1 << i)
}

/// Runs `frames` frames with an input script, calling `each(frame_number, g)` after each one
/// (frame numbers start at 1).
pub fn run_with_input(g: &mut Genesis, script: &InputScript, frames: u32, each: impl FnMut(u32, &mut Genesis)) -> anyhow::Result<()> {
    run_with_input_from(g, script, 0, frames, each)
}

/// The same, from frame `start` (a machine that has already run `start` frames: a reboot or a
/// loaded state); frame numbers and the script's keep counting from there.
pub fn run_with_input_from(
    g: &mut Genesis,
    script: &InputScript,
    start: u32,
    frames: u32,
    mut each: impl FnMut(u32, &mut Genesis),
) -> anyhow::Result<()> {
    for f in start..frames {
        g.set_buttons(0, script.buttons(1, f)?);
        g.set_buttons(1, script.buttons(2, f)?);
        g.run_frame();
        each(f + 1, g);
    }
    Ok(())
}

/// Plum's own test ROMs directory (`tests/roms/bin`).
pub fn own_roms() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/roms/bin")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeating_steps_and_pads() {
        let s: InputScript = toml::from_str(
            "[[step]]\nat = 10\nbuttons = [\"a\"]\nframes = 2\nevery = 5\nuntil = 21\n\
             [[step]]\nat = 3\nbuttons = [\"START\", \"MODE\"]\nframes = 2\n\
             [[step]]\nat = 3\nbuttons = [\"B\"]\npad = 2\n",
        )
        .unwrap();
        let held: Vec<u32> = (0..30).filter(|&f| s.buttons(1, f).unwrap() != 0).collect();
        assert_eq!(held, [3, 4, 10, 11, 15, 16, 20]);
        assert_eq!(s.buttons(1, 3).unwrap(), 1 << 7 | 1 << 11);
        assert_eq!(s.buttons(1, 10).unwrap(), 1 << 6);
        assert_eq!(s.buttons(2, 3).unwrap(), 1 << 4);
    }
}
