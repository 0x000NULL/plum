//! Plum: Fruit Basket No. 11, a Genesis / Mega Drive emulator. The desktop player for plum-core.
//!
//! M0 has the headless paths only; the windowed player (library, game window, save states,
//! settings, couch mode on the fruit-basket crates) lands at M3.
//!
//! `--headless --frames N [--input s.toml] [--dump out.png] <cart>` runs without a window and
//! prints the frame hash (`plum-test`'s; exit code 0, or 2 on an error); `--bench N [--input
//! s.toml] <cart>` measures the core's speed in one line: `bench <title> frames=N fps=F speed=Sx
//! worst=Wms worst60=Wms p99=Wms p999=Wms hash=H` (worst60, p99 and p999 over frames 61..N).

use anyhow::{Result, anyhow};
use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "plum", about = "Plum, a Genesis / Mega Drive emulator (Fruit Basket No. 11)")]
struct Cli {
    /// A cart image (.md, .gen, .smd, or one of them in a .zip).
    rom: Option<PathBuf>,
    /// Run without a window: --frames, then print the frame hash.
    #[arg(long)]
    headless: bool,
    /// Frames to run headless.
    #[arg(long, default_value_t = 60)]
    frames: u32,
    /// With --headless: write the last frame as a PNG.
    #[arg(long)]
    dump: Option<PathBuf>,
    /// Input script (TOML, plum-test's format).
    #[arg(long)]
    input: Option<PathBuf>,
    /// Measure the core's speed over N frames.
    #[arg(long)]
    bench: Option<u32>,
    /// Accepted for the launcher contract; there is no sound yet.
    #[arg(long)]
    no_audio: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let r = if cli.headless {
        headless(&cli)
    } else if cli.bench.is_some() {
        bench(&cli)
    } else {
        Err(anyhow!("the windowed player arrives at M3: use --headless or --bench"))
    };
    match r {
        Ok(()) => ExitCode::from(0),
        Err(e) => {
            eprintln!("plum: {e:#}");
            ExitCode::from(2)
        }
    }
}

fn input_script(cli: &Cli) -> Result<plum_test::InputScript> {
    Ok(match &cli.input {
        Some(p) => plum_test::InputScript::load(p)?,
        None => plum_test::InputScript::default(),
    })
}

/// `--headless`: run the cart for `--frames`, print the frame hash, optionally dump the picture.
fn headless(cli: &Cli) -> Result<()> {
    let rom = cli.rom.as_ref().ok_or_else(|| anyhow!("--headless needs a cart image"))?;
    let mut g = plum_test::open(rom)?;
    let script = input_script(cli)?;
    plum_test::run_with_input(&mut g, &script, cli.frames, |_, _| {})?;
    if let Some(p) = &cli.dump {
        plum_test::write_png(&g, p)?;
    }
    println!("{:016x}", plum_test::frame_hash(&g));
    Ok(())
}

/// `--bench N`: N frames unpaced (the picture taken every frame, as when playing), then one line.
fn bench(cli: &Cli) -> Result<()> {
    let rom = cli.rom.as_ref().ok_or_else(|| anyhow!("--bench needs a cart image"))?;
    let frames = cli.bench.unwrap_or(600);
    let mut g = plum_test::open(rom)?;
    let script = input_script(cli)?;
    let mut px = Vec::new();
    let (mut worst, mut worst60) = (0f64, 0f64);
    let mut steady = Vec::with_capacity(frames as usize);
    let t0 = Instant::now();
    let mut last = t0;
    for f in 1..=frames {
        g.set_buttons(0, script.buttons(1, f - 1)?);
        g.set_buttons(1, script.buttons(2, f - 1)?);
        g.run_frame();
        g.display_rgba(&mut px);
        let now = Instant::now();
        let dt = (now - last).as_secs_f64();
        worst = worst.max(dt);
        if f > 60 {
            worst60 = worst60.max(dt);
            steady.push(dt);
        }
        last = now;
    }
    let dt = t0.elapsed().as_secs_f64();
    steady.sort_by(f64::total_cmp);
    let pct = |p: f64| -> f64 {
        if steady.is_empty() {
            return 0.0;
        }
        let i = ((steady.len() as f64 * p).ceil() as usize).clamp(1, steady.len()) - 1;
        steady[i] * 1000.0
    };
    let title = rom.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let hz = if g.sys.region.pal() { 50.0 } else { 59.922_743 };
    println!(
        "bench {title:?} frames={frames} fps={:.1} speed={:.2}x worst={:.2}ms worst60={:.2}ms p99={:.2}ms p999={:.2}ms hash={:016x}",
        frames as f64 / dt,
        frames as f64 / dt / hz,
        worst * 1000.0,
        worst60 * 1000.0,
        pct(0.99),
        pct(0.999),
        plum_test::frame_hash(&g)
    );
    Ok(())
}
