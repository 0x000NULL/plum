//! The VDP (315-5313), from Charles MacDonald's Sega Genesis VDP documentation, the Genesis
//! Software Manual and Nemesis' hardware findings (SpritesMind, "VDP Internals"; his VDP FIFO
//! Testing ROM's expected results): the ports and the 2-word command latch, the 4-entry write
//! FIFO, VRAM/CRAM/VSRAM, the registers, the status register, DMA (68000 to VDP, fill, copy)
//! paced by the access slots, and a per-scanline renderer: planes A and B, the window,
//! full/cell/line horizontal and full/2-cell vertical scrolling, sprites (the link list, the
//! per-line sprite and pixel limits, masking), priorities, shadow/highlight, H32/H40, 224/240
//! lines and interlace mode 2's 8x16 cells.
//!
//! Port timing. The 68000's data-port writes go into a 4-entry FIFO, each entry with its own
//! access code and address; the VDP empties it in its external access slots (a VRAM word takes
//! two, a byte each; CRAM and VSRAM one). A write to a full FIFO, and a read (which waits for the
//! FIFO to empty), hold the 68000 until a slot frees it. DMA fill and copy run in the slots the
//! FIFO leaves; a 68000-to-VDP DMA fills the FIFO from the 68000's bus while the 68000 is held.
//! Slots per line (MacDonald's DMA rates): 18 (H40) or 16 (H32) on an active line, 205 or 167
//! on a blank one (all but the refresh slots). Within an active line the slots are spread
//! evenly; the hardware's exact slot positions are not modelled.
//!
//! Allocation-free after construction: the line buffers are fixed-size.

/// The frame buffer's largest size (H40, 240 lines, doubled by interlace mode 2).
pub const MAX_W: usize = 320;
pub const MAX_H: usize = 480;

/// Master clocks per scanline (the system's line).
const LINE: u64 = 3420;

/// A pixel being composed: colour index (palette * 16 + entry) in bits 0-5, the cell's priority
/// in bit 6 (kept for transparent pixels too: shadow/highlight reads it), "opaque" in bit 7.
const PRIO: u8 = 0x40;
const OPAQUE: u8 = 0x80;

/// One FIFO entry: a word on its way to VRAM, CRAM or VSRAM with the access code and address
/// it was written with. The data stays after the entry is written out: the bits CRAM and VSRAM
/// do not store read back from the entry the next write will use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct FifoEntry {
    pub code: u8,
    pub addr: u16,
    pub data: u16,
    /// A VRAM entry's first byte is written (it takes two slots).
    pub half: bool,
}

/// A DMA in progress. Its length, source and destination live in the registers and the address
/// counter, which it updates as it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub enum Dma {
    /// 68000 memory to the FIFO, `source` the next byte address (the 68000 is held meanwhile).
    Bus { source: u32 },
    /// Set up; starts with the next data-port write.
    FillPending,
    /// Writing the fill data, one byte (VRAM) or word (CRAM/VSRAM) a slot, once the FIFO is empty.
    Fill,
    /// VRAM to VRAM, a byte per two slots (read, then write): `byte` the one read.
    Copy { byte: Option<u8> },
}

#[derive(Clone)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Vdp {
    pub vram: Vec<u8>,
    /// 64 colours, 9-bit (----bbb-ggg-rrr-).
    pub cram: Vec<u16>,
    /// 40 vertical scroll words.
    pub vsram: Vec<u16>,
    pub reg: [u8; 24],
    /// The command latch: the first word written, waiting for the second.
    pending: Option<u16>,
    /// The access code (CD5-CD0) and address the data port uses.
    pub code: u8,
    pub addr: u16,
    /// The write FIFO: `fifo_wr` the entry the next write fills, `fifo_len` how many wait.
    pub fifo: [FifoEntry; 4],
    pub fifo_wr: u8,
    pub fifo_len: u8,
    /// The DMA in progress, if any.
    pub dma: Option<Dma>,
    /// The master clock of the next access slot not yet run.
    pub slot_clock: u64,
    /// The width the next frame draws at, sampled on the line before line 0 (see `run_frame`).
    pub next_h40: Option<bool>,
    /// The last register 12 write: its clock and the value before it (to read the register as it
    /// was at an earlier clock).
    pub reg12_write: (u64, u8),
    /// The current frame's line 0 and its line count (the system's), for the slot timing.
    pub frame_start: u64,
    pub lines: u32,
    /// The picture the last frame drew, RGBA8 as u32 (R in the low byte).
    #[cfg_attr(feature = "savestate", serde(skip, default = "blank_frame"))]
    pub frame: Vec<u32>,
    pub frame_w: usize,
    pub frame_h: usize,
    /// V-interrupt pending (status bit 7, F).
    pub vint_pending: bool,
    /// H-interrupt pending.
    pub hint_pending: bool,
    /// The H-interrupt counter.
    pub hint_counter: i32,
    /// In V-blank (status bit 3) and H-blank (bit 2).
    pub vblank: bool,
    pub hblank: bool,
    /// Sprite overflow (bit 6) and collision (bit 5), cleared by a status read.
    pub sprite_overflow: bool,
    pub sprite_collision: bool,
    /// The interlace field (status bit 4).
    pub odd_frame: bool,
    pub pal: bool,
    // line buffers (not state)
    #[cfg_attr(feature = "savestate", serde(skip, default = "line_buf"))]
    line_a: Vec<u8>,
    #[cfg_attr(feature = "savestate", serde(skip, default = "line_buf"))]
    line_b: Vec<u8>,
    #[cfg_attr(feature = "savestate", serde(skip, default = "line_buf"))]
    line_s: Vec<u8>,
}

#[cfg(feature = "savestate")]
fn blank_frame() -> Vec<u32> {
    vec![0xFF00_0000; MAX_W * MAX_H]
}

#[cfg(feature = "savestate")]
fn line_buf() -> Vec<u8> {
    vec![0; MAX_W]
}

impl Default for Vdp {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Vdp {
    pub fn new(pal: bool) -> Vdp {
        Vdp {
            vram: vec![0; 0x10000],
            cram: vec![0; 64],
            vsram: vec![0; 40],
            reg: [0; 24],
            pending: None,
            code: 0,
            addr: 0,
            fifo: [FifoEntry::default(); 4],
            fifo_wr: 0,
            fifo_len: 0,
            dma: None,
            slot_clock: 0,
            next_h40: None,
            reg12_write: (0, 0),
            frame_start: 0,
            lines: if pal { 313 } else { 262 },
            frame: vec![0xFF00_0000; MAX_W * MAX_H],
            frame_w: 320,
            frame_h: 224,
            vint_pending: false,
            hint_pending: false,
            hint_counter: 0,
            vblank: false,
            hblank: false,
            sprite_overflow: false,
            sprite_collision: false,
            odd_frame: false,
            pal,
            line_a: vec![0; MAX_W],
            line_b: vec![0; MAX_W],
            line_s: vec![0; MAX_W],
        }
    }

    // ---- mode bits ----

    /// H40 (320 pixels wide).
    pub fn h40(&self) -> bool {
        self.reg[12] & 0x81 != 0
    }
    /// V30 (240 lines; PAL only).
    pub fn v30(&self) -> bool {
        self.reg[1] & 0x08 != 0
    }
    /// The display is enabled (register 1 bit 6).
    pub fn display_on(&self) -> bool {
        self.reg[1] & 0x40 != 0
    }
    /// V-interrupts enabled (register 1 bit 5).
    pub fn vint_enabled(&self) -> bool {
        self.reg[1] & 0x20 != 0
    }
    /// H-interrupts enabled (register 0 bit 4).
    pub fn hint_enabled(&self) -> bool {
        self.reg[0] & 0x10 != 0
    }
    /// DMA enabled (register 1 bit 4).
    pub fn dma_enabled(&self) -> bool {
        self.reg[1] & 0x10 != 0
    }
    /// Interlace mode 2 (double resolution, 8x16 cells).
    pub fn interlace2(&self) -> bool {
        self.reg[12] & 0x06 == 0x06
    }
    /// Shadow/highlight.
    fn shadow_highlight(&self) -> bool {
        self.reg[12] & 0x08 != 0
    }
    /// Active display lines.
    pub fn active_lines(&self) -> u32 {
        if self.pal && self.v30() { 240 } else { 224 }
    }

    // ---- access slots ----

    /// The first external access slot at or after master clock `t`.
    fn next_slot(&self, t: u64) -> u64 {
        let rel = t.saturating_sub(self.frame_start);
        let (mut line, mut pos) = (rel / LINE, rel % LINE);
        let mut base = t - pos;
        loop {
            // the line before line 0 (where the V-blank flag has cleared) already has the active
            // display's slots: the VDP is fetching line 0's sprites
            let l = (line % self.lines as u64) as u32;
            let active = (l < self.active_lines() || l == self.lines - 1) && self.display_on();
            let at = match (active, self.h40()) {
                (true, true) => {
                    let k = pos.saturating_sub(95).div_ceil(190);
                    (k < 18).then_some(95 + k * 190)
                }
                (true, false) => {
                    let k = pos.saturating_sub(100).div_ceil(213);
                    (k < 16).then_some(100 + k * 213)
                }
                // 210 slots of 3420/210 clocks; every 42nd is a refresh
                (false, true) => {
                    let mut k = (pos * 7).div_ceil(114);
                    if k % 42 == 0 {
                        k += 1;
                    }
                    (k < 210).then_some(k * 114 / 7)
                }
                // 171 slots of 20 clocks; every 43rd is a refresh
                (false, false) => {
                    let mut k = pos.div_ceil(20);
                    if k % 43 == 0 {
                        k += 1;
                    }
                    (k < 171).then_some(k * 20)
                }
            };
            if let Some(at) = at {
                return base + at;
            }
            line += 1;
            base += LINE;
            pos = 0;
        }
    }

    /// Takes the next slot: returns the clock just after it.
    fn take_slot(&mut self) -> u64 {
        let t = self.next_slot(self.slot_clock);
        self.slot_clock = t + 1;
        self.slot_clock
    }

    /// Nothing waits for a slot (a bus DMA moves only while the system runs it).
    fn idle(&self) -> bool {
        self.fifo_len == 0 && !matches!(self.dma, Some(Dma::Fill | Dma::Copy { .. }))
    }

    /// Runs the access slots before master clock `now`.
    pub fn run(&mut self, now: u64) {
        while self.slot_clock < now {
            if self.idle() {
                self.slot_clock = now;
                return;
            }
            let t = self.next_slot(self.slot_clock);
            if t >= now {
                self.slot_clock = now;
                return;
            }
            self.slot_clock = t + 1;
            self.slot();
        }
    }

    /// One external access slot: the FIFO's oldest entry, else a fill or copy step.
    fn slot(&mut self) {
        if self.fifo_len > 0 {
            self.commit();
            return;
        }
        match self.dma {
            Some(Dma::Fill) => self.fill_step(),
            Some(Dma::Copy { byte }) => self.copy_step(byte),
            _ => {}
        }
    }

    /// The FIFO's oldest entry, its index.
    fn fifo_head(&self) -> usize {
        (self.fifo_wr as usize + 4 - self.fifo_len as usize) & 3
    }

    /// Writes (part of) the FIFO's oldest entry.
    fn commit(&mut self) {
        let i = self.fifo_head();
        let e = self.fifo[i];
        match e.code & 0x0F {
            1 => {
                // VRAM is byte-addressed: the high byte to the even address, then the low byte
                // (an odd address swaps them)
                let a = e.addr as usize;
                let (hi, lo) = if a & 1 == 0 { ((e.data >> 8) as u8, e.data as u8) } else { (e.data as u8, (e.data >> 8) as u8) };
                if !e.half {
                    self.vram[a & 0xFFFE] = hi;
                    self.fifo[i].half = true;
                    return;
                }
                self.vram[(a & 0xFFFE) | 1] = lo;
            }
            3 => self.cram[(e.addr as usize >> 1) & 63] = e.data & 0x0EEE,
            5 => {
                let i = (e.addr as usize >> 1) & 63;
                if i < 40 {
                    self.vsram[i] = e.data & 0x07FF;
                }
            }
            _ => {}
        }
        self.fifo_len -= 1;
    }

    /// Puts a word in the FIFO at the current code and address, advancing the address.
    fn push(&mut self, data: u16) {
        let i = self.fifo_wr as usize;
        self.fifo[i] = FifoEntry { code: self.code, addr: self.addr, data, half: false };
        self.fifo_wr = (self.fifo_wr + 1) & 3;
        self.fifo_len += 1;
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
    }

    // ---- DMA ----

    fn dma_length(&self) -> u16 {
        (self.reg[20] as u16) << 8 | self.reg[19] as u16
    }

    /// Counts one unit off the length register; true when that was the last (a length of 0
    /// means 65536).
    fn dma_count(&mut self) -> bool {
        let n = self.dma_length().wrapping_sub(1);
        self.reg[19] = n as u8;
        self.reg[20] = (n >> 8) as u8;
        n == 0
    }

    fn dma_done(&mut self) {
        self.dma = None;
        self.code &= !0x20;
    }

    /// Advances the source register (bits 1-16 of the address: it wraps inside 128 KB).
    fn dma_source_step(&mut self) {
        let s = ((self.reg[22] as u16) << 8 | self.reg[21] as u16).wrapping_add(1);
        self.reg[21] = s as u8;
        self.reg[22] = (s >> 8) as u8;
    }

    fn start_dma(&mut self) {
        self.dma = Some(match self.reg[23] >> 6 {
            0 | 1 => Dma::Bus { source: ((self.reg[23] as u32 & 0x7F) << 17 | (self.reg[22] as u32) << 9 | (self.reg[21] as u32) << 1) & 0xFF_FFFE },
            2 => Dma::FillPending,
            _ => Dma::Copy { byte: None },
        });
    }

    /// A 68000-to-VDP DMA is waiting for the system to run it.
    pub fn bus_dma_pending(&self) -> bool {
        matches!(self.dma, Some(Dma::Bus { .. }))
    }

    /// Runs a 68000-to-VDP DMA from master clock `now`, `read` reading the 68000's bus: a word
    /// into the FIFO whenever it has room, the FIFO emptied in the slots. Returns the clock when
    /// the last word is in the FIFO (the 68000 is held until then).
    pub fn run_bus_dma(&mut self, now: u64, mut read: impl FnMut(u32) -> u16) -> u64 {
        self.run(now);
        let mut t = now;
        while let Some(Dma::Bus { source }) = self.dma {
            if self.fifo_len < 4 {
                let v = read(source);
                self.push(v);
                self.dma_source_step();
                let next = (source & 0xFE_0000) | (source + 2) & 0x1_FFFE;
                self.dma = Some(Dma::Bus { source: next });
                if self.dma_count() {
                    self.dma_done();
                    break;
                }
            }
            t = self.take_slot();
            self.commit_if_any();
        }
        t
    }

    fn commit_if_any(&mut self) {
        if self.fifo_len > 0 {
            self.commit();
        }
    }

    /// The word a fill writes. VRAM: the newest FIFO entry's high byte. CRAM and VSRAM: the
    /// entry the next write will fill (the VDP Internals findings: their fills read a different
    /// FIFO entry; the test ROM's expected values place it).
    fn fill_data(&self) -> u16 {
        match self.code & 0x0F {
            1 => self.fifo[(self.fifo_wr as usize + 3) & 3].data,
            _ => self.fifo[self.fifo_wr as usize].data,
        }
    }

    fn fill_step(&mut self) {
        let v = self.fill_data();
        match self.code & 0x0F {
            1 => self.vram[self.addr as usize ^ 1] = (v >> 8) as u8,
            3 => self.cram[(self.addr as usize >> 1) & 63] = v & 0x0EEE,
            5 => {
                let i = (self.addr as usize >> 1) & 63;
                if i < 40 {
                    self.vsram[i] = v & 0x07FF;
                }
            }
            _ => {}
        }
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
        self.dma_source_step();
        if self.dma_count() {
            self.dma_done();
        }
    }

    fn copy_step(&mut self, byte: Option<u8>) {
        let src = (self.reg[22] as u16) << 8 | self.reg[21] as u16;
        match byte {
            None => self.dma = Some(Dma::Copy { byte: Some(self.vram[src as usize ^ 1]) }),
            Some(b) => {
                self.vram[self.addr as usize ^ 1] = b;
                self.dma_source_step();
                self.addr = self.addr.wrapping_add(self.reg[15] as u16);
                self.dma = Some(Dma::Copy { byte: None });
                if self.dma_count() {
                    self.dma_done();
                }
            }
        }
    }

    // ---- ports ----

    /// The status register at master clock `now`; `open_bus` is the last word on the 68000's
    /// data bus, which bits 15-10 show. Reading it clears the command latch and the sprite flags.
    pub fn status(&mut self, now: u64, open_bus: u16) -> u16 {
        self.run(now);
        let mut s = open_bus & 0xFC00;
        if self.fifo_len == 0 {
            s |= 0x0200;
        }
        if self.fifo_len == 4 {
            s |= 0x0100;
        }
        if self.vint_pending {
            s |= 0x80;
        }
        if self.sprite_overflow {
            s |= 0x40;
        }
        if self.sprite_collision {
            s |= 0x20;
        }
        if self.odd_frame && self.reg[12] & 0x02 != 0 {
            s |= 0x10;
        }
        if self.vblank || !self.display_on() {
            s |= 0x08;
        }
        if self.hblank {
            s |= 0x04;
        }
        // DMA busy: from the command (a fill waiting for its data too) to the last unit
        if matches!(self.dma, Some(Dma::FillPending | Dma::Fill | Dma::Copy { .. })) {
            s |= 0x02;
        }
        if self.pal {
            s |= 0x01;
        }
        self.pending = None;
        self.sprite_overflow = false;
        self.sprite_collision = false;
        s
    }

    /// A word written to the control port.
    pub fn write_control(&mut self, v: u16) {
        if let Some(first) = self.pending.take() {
            self.code = (self.code & 0x03) | ((v >> 2) & 0x3C) as u8;
            self.addr = (first & 0x3FFF) | (v & 3) << 14;
            if self.code & 0x20 != 0 && self.dma_enabled() {
                self.start_dma();
            }
            return;
        }
        if v & 0xC000 == 0x8000 {
            // a register write also loads the code register's low bits (10: no target), and in
            // Mode 4 (register 1 bit 2 clear) only registers 0-10 exist
            let r = ((v >> 8) & 0x1F) as usize;
            if r < 24 && (r <= 10 || self.reg[1] & 0x04 != 0) {
                if r == 12 {
                    self.reg12_write = (self.slot_clock, self.reg[12]);
                }
                self.reg[r] = v as u8;
            }
            self.code = (self.code & 0x3C) | 0x02;
            return;
        }
        self.pending = Some(v);
        self.code = (self.code & 0x3C) | (v >> 14) as u8;
        self.addr = (self.addr & 0xC000) | (v & 0x3FFF);
    }

    /// A word written to the data port at master clock `now`. Returns the clock when the 68000
    /// is released (later than `now` when the FIFO was full).
    pub fn write_data(&mut self, v: u16, now: u64) -> u64 {
        self.pending = None;
        self.run(now);
        let mut t = now;
        while self.fifo_len == 4 {
            t = self.take_slot();
            self.slot();
        }
        self.push(v);
        if self.dma == Some(Dma::FillPending) {
            self.dma = Some(Dma::Fill);
        }
        t
    }

    /// A word read from the data port at master clock `now`: the word, and the clock when the
    /// 68000 is released (the read waits for the FIFO to empty, then for its slots).
    pub fn read_data(&mut self, now: u64) -> (u16, u64) {
        self.pending = None;
        self.run(now);
        let mut t = now;
        while self.fifo_len > 0 {
            t = self.take_slot();
            self.slot();
        }
        let stale = self.fifo[self.fifo_wr as usize].data;
        let a = self.addr as usize;
        let v = match self.code & 0x0F {
            0 => {
                t = self.take_slot();
                t = t.max(self.take_slot());
                (self.vram[a & 0xFFFE] as u16) << 8 | self.vram[a | 1] as u16
            }
            8 => {
                t = self.take_slot();
                self.cram[(a >> 1) & 63] & 0x0EEE | stale & !0x0EEE
            }
            // past the 40 entries: the entry the VDP's scroll fetch last latched (the first; the
            // fetch runs on every line, display on or off)
            4 => {
                t = self.take_slot();
                let i = (a >> 1) & 63;
                let v = if i < 40 { self.vsram[i] } else { self.vsram[0] };
                v & 0x07FF | stale & !0x07FF
            }
            // an undocumented code: the byte at the address, in the low half
            0xC => {
                t = self.take_slot();
                stale & 0xFF00 | self.vram[a ^ 1] as u16
            }
            _ => stale,
        };
        self.addr = self.addr.wrapping_add(self.reg[15] as u16);
        (v, t)
    }

    // ---- timing ----

    /// Sets the frame's size from the mode registers (at the start of a frame).
    /// H40 as register 12 was at master clock `t` (the last write's previous value if it came
    /// later).
    pub fn h40_at(&self, t: u64) -> bool {
        let r = if self.reg12_write.0 > t { self.reg12_write.1 } else { self.reg[12] };
        r & 0x81 != 0
    }

    pub fn latch_mode(&mut self) {
        self.frame_w = if self.next_h40.take().unwrap_or(self.h40()) { 320 } else { 256 };
        let lines = self.active_lines() as usize;
        self.frame_h = if self.interlace2() { lines * 2 } else { lines };
    }

    /// The H-interrupt counter at `line` (0 = the first active line): decremented on every
    /// active line and the first blank one, reloaded on the others; an underflow raises the
    /// H-interrupt.
    pub fn hint_line(&mut self, line: u32) {
        if line <= self.active_lines() {
            self.hint_counter -= 1;
            if self.hint_counter < 0 {
                self.hint_counter = self.reg[10] as i32;
                self.hint_pending = true;
            }
        } else {
            self.hint_counter = self.reg[10] as i32;
        }
    }

    // ---- rendering ----

    #[inline]
    fn word(&self, a: usize) -> u16 {
        (self.vram[a & 0xFFFF] as u16) << 8 | self.vram[(a + 1) & 0xFFFF] as u16
    }

    /// A tile's pixel: 4bpp, `h` the cell height (8, or 16 in interlace mode 2).
    #[inline]
    fn tile_px(&self, tile: u32, x: u32, y: u32, h: u32) -> u8 {
        let a = (tile * h * 4 + y * 4 + x / 2) as usize & 0xFFFF;
        let b = self.vram[a];
        if x & 1 == 0 { b >> 4 } else { b & 15 }
    }

    /// A name-table entry's pixel at (x, y) within its cell.
    #[inline]
    fn entry_px(&self, e: u16, x: u32, y: u32, h: u32) -> u8 {
        let x = if e & 0x0800 != 0 { 7 - x } else { x };
        let y = if e & 0x1000 != 0 { h - 1 - y } else { y };
        let c = self.tile_px((e & 0x7FF) as u32, x, y, h);
        let prio = if e & 0x8000 != 0 { PRIO } else { 0 };
        if c == 0 {
            return prio;
        }
        OPAQUE | prio | (((e >> 13) & 3) as u8) << 4 | c
    }

    fn plane_size(&self) -> (u32, u32) {
        let size = |b: u8| match b & 3 {
            1 => 64,
            3 => 128,
            _ => 32,
        };
        let w = size(self.reg[16]);
        let mut h = size(self.reg[16] >> 4);
        // the name table holds at most 4096 cells
        if w * h > 4096 {
            h = 4096 / w;
        }
        (w, h)
    }

    /// Draws a scrolled plane's line (plane A: `a`).
    fn draw_plane(&mut self, a: bool, line: u32, width: u32, cell_h: u32) {
        let base = if a { (self.reg[2] as usize & 0x38) << 10 } else { (self.reg[4] as usize & 7) << 13 };
        let (pw, ph) = self.plane_size();
        let hs_base = (self.reg[13] as usize & 0x3F) << 10;
        // the H-scroll table is indexed by the displayed line (pairs in interlace mode 2)
        let screen_line = if cell_h == 16 { line / 2 } else { line };
        let hs_line = match self.reg[11] & 3 {
            0 => 0,
            1 => screen_line & 7,
            2 => screen_line & !7,
            _ => screen_line,
        } as usize;
        let hs = (self.word(hs_base + hs_line * 4 + if a { 0 } else { 2 }) & 0x3FF) as u32;
        let column_vscroll = self.reg[11] & 4 != 0;
        let (pw_px, ph_px) = (pw * 8, ph * cell_h);
        let vmask = if cell_h == 16 { 0x7FF } else { 0x3FF };
        let full_vs = self.vsram[if a { 0 } else { 1 }] as u32 & vmask;
        for x in 0..width {
            let vs = if column_vscroll {
                let col = (x / 16) as usize;
                self.vsram[(col * 2 + if a { 0 } else { 1 }).min(39)] as u32 & vmask
            } else {
                full_vs
            };
            let px = x.wrapping_sub(hs) & (pw_px - 1);
            let py = (line + vs) % ph_px;
            let e = self.word(base + (((py / cell_h) * pw + px / 8) as usize) * 2);
            let p = self.entry_px(e, px & 7, py % cell_h, cell_h);
            if a {
                self.line_a[x as usize] = p;
            } else {
                self.line_b[x as usize] = p;
            }
        }
    }

    /// Whether screen column `x` on cell row `row` (in 8-line units) is in the window.
    fn in_window(&self, x: u32, row: u32) -> bool {
        let wv = (self.reg[18] & 0x1F) as u32;
        let in_v = if self.reg[18] & 0x80 != 0 { row >= wv } else { row < wv };
        if in_v {
            return true;
        }
        let wh = (self.reg[17] & 0x1F) as u32 * 16;
        if self.reg[17] & 0x80 != 0 { x >= wh } else { x < wh }
    }

    /// Replaces plane A with the window where the window is.
    fn draw_window(&mut self, line: u32, width: u32, cell_h: u32) {
        // the frame's width as latched (`latch_mode`), not the live register
        let h40 = self.frame_w == 320;
        let base = if h40 { (self.reg[3] as usize & 0x3C) << 10 } else { (self.reg[3] as usize & 0x3E) << 10 };
        let wcells = if h40 { 64 } else { 32 };
        let screen_line = if cell_h == 16 { line / 2 } else { line };
        let row = screen_line / 8;
        for x in 0..width {
            if !self.in_window(x, row) {
                continue;
            }
            let e = self.word(base + ((line / cell_h * wcells + x / 8) as usize) * 2);
            self.line_a[x as usize] = self.entry_px(e, x & 7, line % cell_h, cell_h);
        }
    }

    /// Evaluates and draws the sprites on `line` into `line_s`.
    fn draw_sprites(&mut self, line: u32, width: u32, cell_h: u32) {
        self.line_s[..width as usize].fill(0);
        // the frame's width as latched (`latch_mode`), not the live register
        let h40 = self.frame_w == 320;
        let base = if h40 { (self.reg[5] as usize & 0x7E) << 9 } else { (self.reg[5] as usize & 0x7F) << 9 };
        let (max_sprites, max_line, max_px) = if h40 { (80, 20, 320) } else { (64, 16, 256) };
        let interlace = cell_h == 16;
        let y_line = line as i32 + if interlace { 256 } else { 128 };
        let mut idx = 0usize;
        let mut count = 0;
        let mut dots = 0u32;
        let mut masked = false;
        let mut seen_nonzero_x = false;
        for _ in 0..max_sprites {
            let a = base + idx * 8;
            let ypos = (self.word(a) & if interlace { 0x3FF } else { 0x1FF }) as i32;
            let size = self.vram[(a + 2) & 0xFFFF];
            let link = (self.vram[(a + 3) & 0xFFFF] & 0x7F) as usize;
            let hs = ((size >> 2) & 3) as u32 + 1;
            let vs = (size & 3) as u32 + 1;
            let hpx = vs * cell_h;
            if y_line >= ypos && y_line < ypos + hpx as i32 {
                count += 1;
                if count > max_line {
                    self.sprite_overflow = true;
                    break;
                }
                let attr = self.word(a + 4);
                let xpos = (self.word(a + 6) & 0x1FF) as i32;
                // masking: an x = 0 sprite hides the line's later sprites, once a sprite with
                // x != 0 came before it on the line
                if xpos == 0 {
                    if seen_nonzero_x {
                        masked = true;
                    }
                } else {
                    seen_nonzero_x = true;
                }
                let row = (y_line - ypos) as u32;
                let row = if attr & 0x1000 != 0 { hpx - 1 - row } else { row };
                let (cell_y, py) = (row / cell_h, row % cell_h);
                let pal = ((attr >> 13) & 3) as u8;
                let prio = if attr & 0x8000 != 0 { PRIO } else { 0 };
                let hflip = attr & 0x0800 != 0;
                for sx in 0..hs * 8 {
                    if dots >= max_px {
                        self.sprite_overflow = true;
                        break;
                    }
                    dots += 1;
                    if masked {
                        continue;
                    }
                    let x = xpos - 128 + sx as i32;
                    if x < 0 || x >= width as i32 {
                        continue;
                    }
                    let tx = if hflip { hs * 8 - 1 - sx } else { sx };
                    let tile = (attr as u32 & 0x7FF) + (tx / 8) * vs + cell_y;
                    let c = self.tile_px(tile, tx & 7, py, cell_h);
                    if c == 0 {
                        continue;
                    }
                    let p = &mut self.line_s[x as usize];
                    if *p & OPAQUE != 0 {
                        self.sprite_collision = true;
                    } else {
                        *p = OPAQUE | prio | pal << 4 | c;
                    }
                }
                if dots >= max_px {
                    break;
                }
            }
            if link == 0 || link >= max_sprites {
                break;
            }
            idx = link;
        }
    }

    /// Draws line `y` of the active display (in interlace mode 2, `y` counts the doubled lines).
    pub fn render_line(&mut self, y: usize) {
        if y >= self.frame_h {
            return;
        }
        let w = self.frame_w;
        let row = y * w;
        let backdrop = self.reg[7] & 63;
        // register 0 bit 0 blanks the picture too (r57shell's VDP Blink Test: "You MUST SEE
        // blinking of whole screen")
        if !self.display_on() || self.reg[0] & 0x01 != 0 {
            let c = rgba(self.cram[backdrop as usize]);
            self.frame[row..row + w].fill(c);
            return;
        }
        let cell_h = if self.interlace2() { 16 } else { 8 };
        let line = y as u32;
        self.draw_plane(false, line, w as u32, cell_h);
        self.draw_plane(true, line, w as u32, cell_h);
        self.draw_window(line, w as u32, cell_h);
        self.draw_sprites(line, w as u32, cell_h);
        let sh = self.shadow_highlight();
        let left_blank = self.reg[0] & 0x20 != 0;
        for x in 0..w {
            let (a, b, s) = (self.line_a[x], self.line_b[x], self.line_s[x]);
            self.frame[row + x] =
                if left_blank && x < 8 { rgba(self.cram[backdrop as usize]) } else { self.compose(a, b, s, backdrop, sh) };
        }
    }

    /// One pixel: the highest of sprite-high, A-high, B-high, sprite-low, A-low, B-low, the
    /// backdrop; with shadow/highlight, the shadow and highlight operators (palette 3 colours
    /// 14 and 15 in sprites) and the planes' priority decide the level.
    #[inline]
    fn compose(&self, a: u8, b: u8, s: u8, backdrop: u8, sh: bool) -> u32 {
        let key = |p: u8, rank: u8| -> i32 { if p & OPAQUE == 0 { -1 } else { ((p & PRIO != 0) as i32) * 3 + rank as i32 } };
        let (kb, ka, ks) = (key(b, 0), key(a, 1), key(s, 2));
        let (mut kp, mut c) = (-1, backdrop);
        if kb > kp {
            kp = kb;
            c = b & 63;
        }
        if ka > kp {
            kp = ka;
            c = a & 63;
        }
        if !sh {
            if ks > kp {
                c = s & 63;
            }
            return rgba(self.cram[c as usize]);
        }
        // normal where a plane cell has priority, else shadowed
        let mut level = ((a | b) & PRIO != 0) as u8;
        if ks > kp {
            match s & 63 {
                0x3E => level += 1,
                0x3F => level = 0,
                sc => {
                    c = sc;
                    if s & PRIO != 0 || sc & 15 == 14 {
                        level = 1;
                    }
                }
            }
        }
        rgba_level(self.cram[c as usize], level.min(2))
    }
}

/// A CRAM colour as RGBA8.
pub fn rgba(c: u16) -> u32 {
    rgba_level(c, 1)
}

/// A CRAM colour at a shadow/highlight level (0 shadow, 1 normal, 2 highlight), on the 15-step
/// scale of the VDP's DAC: shadow c, normal 2c, highlight 7 + c (c the 3-bit channel).
pub fn rgba_level(c: u16, level: u8) -> u32 {
    let ch = |v: u16| -> u32 {
        let v = (v & 7) as u32;
        let step = match level {
            0 => v,
            1 => 2 * v,
            _ => 7 + v,
        };
        (step * 255 + 7) / 14
    };
    0xFF00_0000 | ch(c >> 9) << 16 | ch(c >> 5) << 8 | ch(c >> 1)
}
