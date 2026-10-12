//! `plum-test`: load a cart headless, print what loaded, hash or dump the picture.
//! Exit status: 0 pass, 1 a check failed (`--expect`), 2 error (bad image, I/O).

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(about = "Plum's headless test harness")]
struct Args {
    /// A cart image (.md, .gen, .smd, or one of them in a .zip).
    image: PathBuf,
    /// Print the boot line and exit.
    #[arg(long)]
    boot: bool,
    /// Frames to run.
    #[arg(long, default_value_t = 60)]
    frames: u32,
    /// Write the final picture as a PNG.
    #[arg(long)]
    png: Option<PathBuf>,
    /// Input script (TOML, see `plum_test::InputScript`).
    #[arg(long)]
    input: Option<PathBuf>,
    /// Also write `<png stem>-<frame>.png` at these frames.
    #[arg(long, value_delimiter = ',')]
    shots: Vec<u32>,
    /// With --shots and --png: also write the 68000's RAM (64 KB) as `<png stem>-<frame>.ram`.
    #[arg(long)]
    ram: bool,
    /// Expected frame hash (16 hex digits); a mismatch exits 1.
    #[arg(long)]
    expect: Option<String>,
    /// Print the CPUs' state at the end.
    #[arg(long)]
    cpu: bool,
    /// Write the sound of the whole run as a WAV file (44.1 kHz stereo).
    #[arg(long)]
    wav: Option<std::path::PathBuf>,
    /// Power cycle after this frame, keeping the cart's backup RAM; frames keep counting.
    #[arg(long)]
    reboot_at: Option<u32>,
    /// Print the VDP's registers and the first VSRAM entries at the end.
    #[arg(long)]
    vdp: bool,
    /// Run as this region (japan, americas, europe) instead of the header's.
    #[arg(long)]
    region: Option<String>,
    /// Disassemble the cart's ROM: `ADDR` or `ADDR:COUNT` (hex address, COUNT instructions,
    /// default 32), then exit.
    #[arg(long)]
    disasm: Option<String>,
}

fn run(args: &Args) -> anyhow::Result<bool> {
    let r = args.region.as_deref().map(plum_test::parse_region).transpose()?;
    let mut g = plum_test::open_in(&args.image, r)?;
    println!("{}", plum_test::boot_line(&args.image, &g));
    if args.boot {
        return Ok(true);
    }
    if let Some(spec) = &args.disasm {
        let (at, count) = spec.split_once(':').unwrap_or((spec, "32"));
        let mut pc = u32::from_str_radix(at.trim_start_matches('$'), 16)?;
        let rom = &g.sys.cart.rom;
        let read = |a: u32| {
            let a = a as usize;
            if a + 1 < rom.len() { u16::from_be_bytes([rom[a], rom[a + 1]]) } else { 0xffff }
        };
        for _ in 0..count.parse::<u32>()? {
            let (text, len) = plum_core::cpu::m68k::disasm::disasm_at(read, pc);
            let words: Vec<String> = (0..len / 2).map(|i| format!("{:04x}", read(pc + i * 2))).collect();
            println!("{pc:06x}  {:<20} {text}", words.join(" "));
            pc += len;
        }
        return Ok(true);
    }
    let script = match &args.input {
        Some(p) => plum_test::InputScript::load(p)?,
        None => plum_test::InputScript::default(),
    };
    let start = std::time::Instant::now();
    let mut shot_err = None;
    let mut sound: Vec<[i16; 2]> = Vec::new();
    let mut each = |f: u32, g: &mut plum_core::Genesis| {
        if args.wav.is_some() {
            g.drain_audio(&mut sound);
        }
        if args.shots.contains(&f) {
            if let Some(base) = &args.png {
                let stem = base.file_stem().unwrap_or_default().to_string_lossy();
                let path = base.with_file_name(format!("{stem}-{f}.png"));
                if let Err(e) = plum_test::write_png(g, &path) {
                    shot_err.get_or_insert(e);
                }
                if args.ram
                    && let Err(e) = std::fs::write(path.with_extension("ram"), &g.sys.ram)
                {
                    shot_err.get_or_insert(e.into());
                }
            }
            println!("shot {f}: {:016x}", plum_test::frame_hash(g));
        }
    };
    match args.reboot_at.filter(|&r| r < args.frames) {
        Some(r) => {
            plum_test::run_with_input(&mut g, &script, r, &mut each)?;
            g = plum_test::power_cycle(&g, &args.image)?;
            println!("power cycle after frame {r}");
            plum_test::run_with_input_from(&mut g, &script, r, args.frames, &mut each)?;
        }
        None => plum_test::run_with_input(&mut g, &script, args.frames, &mut each)?,
    }
    if let Some(e) = shot_err {
        return Err(e);
    }
    if let Some(p) = &args.wav {
        plum_test::write_wav(p, plum_core::AUDIO_RATE, &sound)?;
    }
    let dt = start.elapsed().as_secs_f64();
    if let Some(p) = &args.png {
        plum_test::write_png(&g, p)?;
    }
    let hash = format!("{:016x}", plum_test::frame_hash(&g));
    println!("frames={} hash={hash} pc={:08x} ({:.1} fps)", args.frames, g.cpu.instruction_pc(), args.frames as f64 / dt.max(1e-9));
    if args.vdp {
        let v = &g.sys.vdp;
        let regs: Vec<String> = v.reg.iter().enumerate().map(|(i, r)| format!("{i:02}:{r:02x}")).collect();
        println!("vdp {}", regs.join(" "));
        let vs: Vec<String> = v.vsram.iter().take(20).map(|w| format!("{w:03x}")).collect();
        println!("vsram {}", vs.join(" "));
        let ym = &g.sys.ym.regs;
        println!(
            "ym 24-27 {:02x?} part1 set {} part2 set {}; z80 running {} pc {:04x}",
            &ym[0x24..0x28],
            ym[..256].iter().filter(|&&b| b != 0).count(),
            ym[256..].iter().filter(|&&b| b != 0).count(),
            g.sys.z80_running(),
            g.z80.pc
        );
        // the planes' name tables: which cells of rows 0-31 are not zero (one char per 2 cells)
        for (name, base) in [("A", (v.reg[2] as usize & 0x38) << 10), ("B", (v.reg[4] as usize & 7) << 13)] {
            println!("plane {name} at {base:04x}");
            for row in 0..32 {
                let cells: String = (0..64)
                    .step_by(2)
                    .map(|c| {
                        let a = base + (row * 64 + c) * 2;
                        if v.vram[a] | v.vram[a + 1] | v.vram[a + 2] | v.vram[a + 3] != 0 { '#' } else { '.' }
                    })
                    .collect();
                println!("  {row:02} {cells}");
            }
        }
    }
    if args.cpu {
        let c = &g.cpu;
        println!(
            "68000: sr={:04x} ir={:04x} d={:08x?} a={:08x?} usp={:08x} halted={} stopped={} instructions={}",
            c.sr,
            c.ir,
            c.d,
            c.a,
            c.usp(),
            c.halted,
            c.stopped,
            c.instructions
        );
        println!("z80: pc={:04x} running={} bank={:03x}", g.z80.pc, g.sys.z80_running(), g.sys.z80_bank);
    }
    Ok(match &args.expect {
        Some(want) => {
            let ok = want.eq_ignore_ascii_case(&hash);
            if !ok {
                println!("FAIL: expected {want}");
            }
            ok
        }
        None => true,
    })
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(true) => ExitCode::from(0),
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(2)
        }
    }
}
