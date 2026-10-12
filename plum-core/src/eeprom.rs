//! Serial EEPROMs on the cart (the 24Cxx family's I2C protocol, from the Xicor/Atmel 24C01-24C16
//! datasheets): a clock line (SCL) and an open-drain data line (SDA) the game drives through
//! cart addresses. Its memory is the cart's backup memory (`System::sram`).
//!
//! A transfer starts with SDA falling while SCL is high and stops with SDA rising while SCL is
//! high. Bytes go most significant bit first, sampled on SCL rising; the receiver pulls SDA low
//! for a ninth clock to acknowledge. The device byte is 1010 A10 A9 A8 R/W: a write sends the
//! word address next, then data bytes (a page wraps inside its page); a read sends data from the
//! current address until the master does not acknowledge.
//!
//! Which cart addresses and bits carry SCL and SDA is wired per cart, and nothing in the header
//! says so: [`spec_for`] knows the carts Plum has traced (see docs/COMPAT.md).

/// Where a cart wires its EEPROM, and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct EepromSpec {
    /// SCL: the address and bit the game writes.
    pub scl: (u32, u8),
    /// SDA as the game writes it, and as it reads it back.
    pub sda_out: (u32, u8),
    pub sda_in: (u32, u8),
    /// Bytes, and the page a write wraps in.
    pub size: usize,
    pub page: usize,
}

/// The EEPROM wiring of a cart, by its header serial ("GM T-81406 -00" -> "T-81406").
pub fn spec_for(serial: &str) -> Option<EepromSpec> {
    let id = serial.split_whitespace().nth(1).unwrap_or("");
    match id {
        // NBA Jam Tournament Edition (Acclaim): SCL $200000 bit 0, SDA $200001 bit 0 (its routines
        // at $AC4-$CE0 traced in Plum: device byte A0 | A10-A8). It reads word addresses 0-3FCh
        // at boot (and 400h once, wrapping): 1 KB, a 24C08.
        "T-81406" => Some(EepromSpec { scl: (0x20_0000, 0), sda_out: (0x20_0001, 0), sda_in: (0x20_0001, 0), size: 1024, page: 16 }),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
enum State {
    Idle,
    Device,
    Word,
    Write,
    Read,
}

/// The EEPROM's bus state (its memory is passed in).
#[derive(Clone, Debug)]
#[cfg_attr(feature = "savestate", derive(serde::Serialize, serde::Deserialize))]
pub struct Eeprom {
    pub spec: EepromSpec,
    scl: bool,
    sda: bool,
    /// What the EEPROM drives on SDA (true: released).
    out: bool,
    state: State,
    /// The state after the acknowledge in progress.
    next: State,
    bit: u8,
    shift: u8,
    acking: bool,
    addr: usize,
    hi: usize,
}

impl Eeprom {
    pub fn new(spec: EepromSpec) -> Eeprom {
        Eeprom {
            spec,
            scl: true,
            sda: true,
            out: true,
            state: State::Idle,
            next: State::Idle,
            bit: 0,
            shift: 0,
            acking: false,
            addr: 0,
            hi: 0,
        }
    }

    /// SCL and SDA as the game last set them.
    pub fn lines(&self) -> (bool, bool) {
        (self.scl, self.sda)
    }

    /// SDA as the game reads it: the line is low if either side pulls it low.
    pub fn sda_line(&self) -> bool {
        self.sda && self.out
    }

    /// The game set the lines; returns whether the memory changed.
    pub fn set_lines(&mut self, scl: bool, sda: bool, mem: &mut [u8]) -> bool {
        let mut wrote = false;
        if self.scl && scl && self.sda != sda {
            if !sda {
                self.state = State::Device;
                self.bit = 0;
                self.shift = 0;
                self.acking = false;
            } else {
                self.state = State::Idle;
            }
            self.out = true;
        } else if !self.scl && scl {
            self.rising(sda);
        } else if self.scl && !scl {
            wrote = self.falling(mem);
        }
        self.scl = scl;
        self.sda = sda;
        wrote
    }

    fn rising(&mut self, sda: bool) {
        match self.state {
            State::Device | State::Word | State::Write if self.bit < 8 => {
                self.shift = self.shift << 1 | sda as u8;
                self.bit += 1;
            }
            // the master's acknowledge: none ends the read
            State::Read if self.bit == 8 && sda => self.state = State::Idle,
            _ => {}
        }
    }

    fn falling(&mut self, mem: &mut [u8]) -> bool {
        let mask = self.spec.size - 1;
        match self.state {
            State::Device | State::Word | State::Write if self.bit == 8 => {
                if !self.acking {
                    let mut wrote = false;
                    match self.state {
                        State::Device => {
                            if self.shift >> 4 != 0b1010 {
                                self.state = State::Idle;
                                return false;
                            }
                            self.hi = (self.shift as usize >> 1 & 7) << 8;
                            self.next = if self.shift & 1 != 0 { State::Read } else { State::Word };
                        }
                        State::Word => {
                            self.addr = (self.hi | self.shift as usize) & mask;
                            self.next = State::Write;
                        }
                        _ => {
                            if mem[self.addr] != self.shift {
                                mem[self.addr] = self.shift;
                                wrote = true;
                            }
                            let page = self.spec.page - 1;
                            self.addr = (self.addr & !page) | ((self.addr + 1) & page);
                            self.next = State::Write;
                        }
                    }
                    self.acking = true;
                    self.out = false;
                    return wrote;
                }
                // the acknowledge clock is over
                self.acking = false;
                self.out = true;
                self.bit = 0;
                self.shift = 0;
                self.state = self.next;
                if self.state == State::Read {
                    self.out = mem[self.addr] & 0x80 != 0;
                }
                false
            }
            State::Read => {
                if self.bit < 7 {
                    self.bit += 1;
                    self.out = mem[self.addr] >> (7 - self.bit) & 1 != 0;
                } else if self.bit == 7 {
                    self.bit = 8;
                    self.out = true;
                } else {
                    self.addr = (self.addr + 1) & mask;
                    self.bit = 0;
                    self.out = mem[self.addr] & 0x80 != 0;
                }
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: EepromSpec = EepromSpec { scl: (0x20_0000, 0), sda_out: (0x20_0001, 0), sda_in: (0x20_0001, 0), size: 1024, page: 16 };

    /// A master on the two lines, as a game's routines drive them.
    struct Master<'a> {
        e: Eeprom,
        mem: &'a mut [u8],
    }

    impl Master<'_> {
        fn lines(&mut self, scl: bool, sda: bool) {
            self.e.set_lines(scl, sda, self.mem);
        }
        fn start(&mut self) {
            self.lines(true, true);
            self.lines(true, false);
            self.lines(false, false);
        }
        fn stop(&mut self) {
            self.lines(false, false);
            self.lines(true, false);
            self.lines(true, true);
        }
        /// Sends a byte; returns whether it was acknowledged.
        fn send(&mut self, b: u8) -> bool {
            for i in (0..8).rev() {
                let bit = b >> i & 1 != 0;
                self.lines(false, bit);
                self.lines(true, bit);
                self.lines(false, bit);
            }
            self.lines(false, true);
            self.lines(true, true);
            let ack = !self.e.sda_line();
            self.lines(false, true);
            ack
        }
        fn recv(&mut self, ack: bool) -> u8 {
            let mut b = 0;
            for _ in 0..8 {
                self.lines(false, true);
                self.lines(true, true);
                b = b << 1 | self.e.sda_line() as u8;
                self.lines(false, true);
            }
            self.lines(false, !ack);
            self.lines(true, !ack);
            self.lines(false, !ack);
            b
        }
    }

    #[test]
    fn write_then_random_read() {
        let mut mem = vec![0xFF; 1024];
        let mut m = Master { e: Eeprom::new(SPEC), mem: &mut mem };
        m.start();
        assert!(m.send(0xA2), "device, A8 = 1, write");
        assert!(m.send(0x34), "word address");
        assert!(m.send(0x11));
        assert!(m.send(0x22));
        m.stop();
        assert_eq!(&m.mem[0x134..0x136], &[0x11, 0x22]);
        m.start();
        assert!(m.send(0xA2));
        assert!(m.send(0x34));
        m.start();
        assert!(m.send(0xA3), "device, read");
        assert_eq!(m.recv(true), 0x11);
        assert_eq!(m.recv(false), 0x22);
        m.stop();
    }

    #[test]
    fn another_device_is_not_answered() {
        let mut mem = vec![0; 1024];
        let mut m = Master { e: Eeprom::new(SPEC), mem: &mut mem };
        m.start();
        assert!(!m.send(0x52));
    }

    #[test]
    fn a_page_write_wraps_in_its_page() {
        let mut mem = vec![0; 1024];
        let mut m = Master { e: Eeprom::new(SPEC), mem: &mut mem };
        m.start();
        m.send(0xA0);
        m.send(0x0F);
        m.send(1);
        m.send(2);
        m.stop();
        assert_eq!((m.mem[0x0F], m.mem[0x00]), (1, 2));
    }

    #[test]
    fn nba_jam_te_is_known() {
        assert_eq!(spec_for("GM T-81406 -00"), Some(SPEC));
        assert_eq!(spec_for("GM MK-1307 -00"), None);
    }
}
