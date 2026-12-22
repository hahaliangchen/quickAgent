//! 100% original, hand-assembled 6502 NROM `.nes` cartridge generator (`QuickAgent 2P Arcade Demo`).
//!
//! Zero copyrighted assets or external binaries:
//! - Standard 16-byte iNES header (Mapper 0 NROM, 16 KiB PRG-ROM, 8 KiB CHR-ROM)
//! - Crisp custom 8x8 pixel CHR tiles (arena brick, checkered floor, P1 hero, P2 partner, star)
//! - Real 6502 machine code with NMI 60 Hz game loop:
//!   - Reads Controller 1 (`$4016`) -> moves P1 sprite freely & triggers APU Pulse 1 jump chime on A/B
//!   - Reads Controller 2 (`$4017`) -> moves P2 sprite independently & triggers APU Pulse 2 chime on A/B
//!   - Animates bouncing retro star sprites on screen so even idle frames are visibly alive!

/// Build a complete, valid 24,592-byte iNES `.nes` ROM in memory.
pub fn build_demo_nes_rom() -> Vec<u8> {
    let mut rom = Vec::with_capacity(16 + 16384 + 8192);

    // 1. iNES Header (16 bytes): NROM-128 (1x16KB PRG, 1x8KB CHR, horizontal mirroring)
    rom.extend_from_slice(&[
        b'N', b'E', b'S', 0x1A,
        1,    // 1 x 16 KiB PRG-ROM
        1,    // 1 x 8 KiB CHR-ROM
        0x00, // Mapper 0, horizontal mirroring
        0x00, 0, 0, 0, 0, 0, 0, 0, 0,
    ]);

    // 2. PRG-ROM (16 KiB mapped at $C000-$FFFF, mirrored at $8000-$BFFF)
    let mut prg = vec![0xEAu8; 16384]; // fill unused with NOP
    assemble_prg(&mut prg);
    rom.extend_from_slice(&prg);

    // 3. CHR-ROM (8 KiB: Pattern Table 0 = BG + Sprites)
    let mut chr = vec![0u8; 8192];
    build_chr_tiles(&mut chr);
    rom.extend_from_slice(&chr);

    rom
}

struct Asm<'a> {
    buf: &'a mut [u8],
    pc: usize, // offset inside 16 KiB PRG (CPU address = 0xC000 + pc)
}

impl<'a> Asm<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pc: 0 }
    }

    fn addr(&self) -> u16 {
        0xC000u16.wrapping_add(self.pc as u16)
    }

    fn emit(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.buf[self.pc] = b;
            self.pc += 1;
        }
    }

    fn emit_u16(&mut self, v: u16) {
        self.emit(&[(v & 0xFF) as u8, (v >> 8) as u8]);
    }

    /// Emit a relative branch instruction and return the patch index of its 1-byte signed offset.
    fn branch_fwd(&mut self, opcode: u8) -> usize {
        self.emit(&[opcode, 0x00]);
        self.pc - 1
    }

    fn patch_branch(&mut self, patch_idx: usize) {
        let rel = (self.pc as isize) - ((patch_idx + 1) as isize);
        assert!((-128..=127).contains(&rel), "branch out of range: {rel}");
        self.buf[patch_idx] = (rel as i8) as u8;
    }

    fn branch_back(&mut self, opcode: u8, target_pc: usize) {
        let rel = (target_pc as isize) - ((self.pc + 2) as isize);
        assert!((-128..=127).contains(&rel), "back branch out of range: {rel}");
        self.emit(&[opcode, (rel as i8) as u8]);
    }
}

fn assemble_prg(prg: &mut [u8]) {
    // Zero-page variables:
    // $00 = P1 X, $01 = P1 Y, $02 = P1 pad byte
    // $03 = P2 X, $04 = P2 Y, $05 = P2 pad byte
    // $06 = Star X, $07 = Star Y, $08 = Star VX, $09 = Star VY
    // $0A = frame counter, $0B = temp loop counter
    // $0C = prev P1 pad, $0D = prev P2 pad
    // OAM shadow buffer at $0200..$02FF (4 sprites = 16 bytes)

    // Data tables placed near end of PRG at $FC00 (offset 0x3C00)
    const PALETTE_OFF: usize = 0x3C00;
    const PALETTE_ADDR: u16 = 0xC000 + PALETTE_OFF as u16;
    let palette: [u8; 32] = [
        // Background palettes (4 x 4):
        0x0F, 0x11, 0x21, 0x30, // BG0: deep navy/black, blue, sky blue, white
        0x0F, 0x16, 0x27, 0x37, // BG1: Famicom burgundy brick, gold highlight, cream
        0x0F, 0x1A, 0x2A, 0x3A, // BG2: emerald/mint accent
        0x0F, 0x00, 0x10, 0x30, // BG3: neutral grays
        // Sprite palettes (4 x 4):
        0x0F, 0x16, 0x27, 0x30, // SP0 (P1): Famicom red, warm gold, cream white
        0x0F, 0x1A, 0x2A, 0x30, // SP1 (P2): QuickAgent mint-emerald, bright mint, white
        0x0F, 0x28, 0x38, 0x30, // SP2 (Star): golden yellow, pale gold, white
        0x0F, 0x12, 0x2C, 0x30, // SP3 (Accent): royal blue, cyan, white
    ];
    prg[PALETTE_OFF..PALETTE_OFF + 32].copy_from_slice(&palette);

    let mut a = Asm::new(prg);

    // ===== RESET ($C000) =====
    let reset_addr = a.addr();
    a.emit(&[
        0x78,       // SEI
        0xD8,       // CLD
        0xA2, 0x40, // LDX #$40
        0x8E, 0x17, 0x40, // STX $4017 (disable APU frame IRQ)
        0xA2, 0xFF, // LDX #$FF
        0x9A,       // TXS
        0xE8,       // INX (X = 0)
        0x8E, 0x00, 0x20, // STX $2000 (disable NMI)
        0x8E, 0x01, 0x20, // STX $2001 (disable rendering)
        0x8E, 0x10, 0x40, // STX $4010 (disable DMC IRQs)
    ]);

    // Wait VBlank 1
    a.emit(&[0x2C, 0x02, 0x20]); // BIT $2002
    let vb1 = a.pc;
    a.emit(&[0x2C, 0x02, 0x20]); // BIT $2002
    a.branch_back(0x10, vb1); // BPL vb1

    // Clear RAM $0000-$07FF and set OAM $0200-$02FF to $FE (off-screen)
    let clr = a.pc;
    a.emit(&[
        0xA9, 0x00, // LDA #$00
        0x95, 0x00, // STA $00,X
        0x9D, 0x00, 0x01, // STA $0100,X
        0x9D, 0x00, 0x03, // STA $0300,X
        0x9D, 0x00, 0x04, // STA $0400,X
        0x9D, 0x00, 0x05, // STA $0500,X
        0x9D, 0x00, 0x06, // STA $0600,X
        0x9D, 0x00, 0x07, // STA $0700,X
        0xA9, 0xFE, // LDA #$FE
        0x9D, 0x00, 0x02, // STA $0200,X (hide OAM sprites)
        0xE8, // INX
    ]);
    a.branch_back(0xD0, clr); // BNE clr

    // Wait VBlank 2
    let vb2 = a.pc;
    a.emit(&[0x2C, 0x02, 0x20]); // BIT $2002
    a.branch_back(0x10, vb2); // BPL vb2

    // Load 32-byte palette to PPU $3F00
    a.emit(&[
        0x2C, 0x02, 0x20, // BIT $2002
        0xA9, 0x3F, 0x8D, 0x06, 0x20, // LDA #$3F; STA $2006
        0xA9, 0x00, 0x8D, 0x06, 0x20, // LDA #$00; STA $2006
        0xA2, 0x00, // LDX #$00
    ]);
    let pal_lp = a.pc;
    a.emit(&[0xBD]);
    a.emit_u16(PALETTE_ADDR); // LDA palette,X
    a.emit(&[
        0x8D, 0x07, 0x20, // STA $2007
        0xE8,             // INX
        0xE0, 0x20,       // CPX #$20
    ]);
    a.branch_back(0xD0, pal_lp);

    // Draw Nametable 0 ($2000): 30 rows x 32 cols with brick border + subtle retro grid floor
    a.emit(&[
        0x2C, 0x02, 0x20, // BIT $2002
        0xA9, 0x20, 0x8D, 0x06, 0x20, // PPUADDR = $2000
        0xA9, 0x00, 0x8D, 0x06, 0x20,
        0xA0, 0x00, // LDY #$00 (row 0..29)
    ]);
    let row_lp = a.pc;
    a.emit(&[0xA2, 0x00]); // LDX #$00 (col 0..31)
    let col_lp = a.pc;
    // Check top/bottom border (row <= 1 or row >= 28) or left/right border (col == 0 or col == 31)
    a.emit(&[0xC0, 0x02]); // CPY #$02
    let is_border1 = a.branch_fwd(0x90); // BCC is_border
    a.emit(&[0xC0, 0x1C]); // CPY #$1C (28)
    let is_border2 = a.branch_fwd(0xB0); // BCS is_border
    a.emit(&[0xE0, 0x01]); // CPX #$01
    let is_border3 = a.branch_fwd(0x90); // BCC is_border
    a.emit(&[0xE0, 0x1F]); // CPX #$1F (31)
    let is_border4 = a.branch_fwd(0xB0); // BCS is_border

    // Interior: draw subtle center arena platform on row 15 cols 10..21, else starry floor tile 5
    a.emit(&[0xC0, 0x0F]); // CPY #$0F
    let not_plat1 = a.branch_fwd(0xD0); // BNE
    a.emit(&[0xE0, 0x0A]); // CPX #$0A
    let not_plat2 = a.branch_fwd(0x90); // BCC
    a.emit(&[0xE0, 0x16]); // CPX #$16
    let not_plat3 = a.branch_fwd(0xB0); // BCS
    // Platform brick tile 1
    let is_border_lbl = a.pc;
    a.patch_branch(is_border1);
    a.patch_branch(is_border2);
    a.patch_branch(is_border3);
    a.patch_branch(is_border4);
    a.emit(&[0xA9, 0x01]); // LDA #$01 (brick tile)
    let write_tile = a.branch_fwd(0xD0); // BNE write_tile (always taken since A=1)

    a.patch_branch(not_plat1);
    a.patch_branch(not_plat2);
    a.patch_branch(not_plat3);
    a.emit(&[0xA9, 0x05]); // LDA #$05 (floor tile)

    a.patch_branch(write_tile);
    a.emit(&[
        0x8D, 0x07, 0x20, // STA $2007
        0xE8,             // INX
        0xE0, 0x20,       // CPX #$20 (32)
    ]);
    a.branch_back(0xD0, col_lp);
    a.emit(&[
        0xC8,       // INY
        0xC0, 0x1E, // CPY #$1E (30)
    ]);
    a.branch_back(0xD0, row_lp);

    // Fill Attribute Table ($23C0..$23FF, 64 bytes) with palette 1 on borders/center ($55)
    a.emit(&[0xA2, 0x00, 0xA9, 0x55]); // LDX #0; LDA #$55
    let attr_lp = a.pc;
    a.emit(&[
        0x8D, 0x07, 0x20, // STA $2007
        0xE8,
        0xE0, 0x40,
    ]);
    a.branch_back(0xD0, attr_lp);

    // Initialize P1, P2, and Star positions + enable APU Pulse 1 & 2
    a.emit(&[
        0xA9, 0x50, 0x85, 0x00, // P1 X = 80
        0xA9, 0x80, 0x85, 0x01, // P1 Y = 128
        0xA9, 0xA8, 0x85, 0x03, // P2 X = 168
        0xA9, 0x80, 0x85, 0x04, // P2 Y = 128
        0xA9, 0x7C, 0x85, 0x06, // Star X = 124
        0xA9, 0x48, 0x85, 0x07, // Star Y = 72
        0xA9, 0x01, 0x85, 0x08, // Star VX = +1
        0xA9, 0x01, 0x85, 0x09, // Star VY = +1
        0xA9, 0x03, 0x8D, 0x15, 0x40, // Enable APU Pulse 1 & Pulse 2 ($4015 = 0x03)
    ]);

    // Reset scroll & enable NMI + BG + Sprites
    a.emit(&[
        0xA9, 0x00,
        0x8D, 0x05, 0x20, // PPUSCROLL X = 0
        0x8D, 0x05, 0x20, // PPUSCROLL Y = 0
        0xA9, 0x80, 0x8D, 0x00, 0x20, // PPUCTRL = NMI on
        0xA9, 0x1E, 0x8D, 0x01, 0x20, // PPUMASK = show BG + Sprites + left 8px
    ]);

    // Idle loop forever (all work happens cleanly on NMI at 60 Hz)
    let forever = a.addr();
    a.emit(&[0x4C]);
    a.emit_u16(forever);

    // ===== NMI HANDLER =====
    let nmi_addr = a.addr();
    a.emit(&[
        0x48, 0x8A, 0x48, 0x98, 0x48, // PHA; TXA; PHA; TYA; PHA
        // OAM DMA $0200 -> $4014
        0xA9, 0x00, 0x8D, 0x03, 0x20,
        0xA9, 0x02, 0x8D, 0x14, 0x40,
        // Reset scroll
        0xA9, 0x00, 0x8D, 0x05, 0x20, 0x8D, 0x05, 0x20,
        0xE6, 0x0A, // INC frame_counter ($0A)
    ]);

    // Save previous pads
    a.emit(&[
        0xA5, 0x02, 0x85, 0x0C, // prev_p1 = p1
        0xA5, 0x05, 0x85, 0x0D, // prev_p2 = p2
    ]);

    // Strobe controllers ($4016 = 1 then 0)
    a.emit(&[
        0xA9, 0x01, 0x8D, 0x16, 0x40,
        0xA9, 0x00, 0x8D, 0x16, 0x40,
    ]);

    // Read 8 bits of Controller 1 -> $02 (bit7=A, bit6=B, bit5=Sel, bit4=Start, bit3=Up, bit2=Down, bit1=Left, bit0=Right)
    a.emit(&[0xA9, 0x01, 0x85, 0x02]); // ring counter sentinel
    let rd1 = a.pc;
    a.emit(&[
        0xAD, 0x16, 0x40, // LDA $4016
        0x4A,             // LSR A -> carry
        0x26, 0x02,       // ROL $02
    ]);
    a.branch_back(0x90, rd1); // BCC rd1

    // Read 8 bits of Controller 2 -> $05
    a.emit(&[0xA9, 0x01, 0x85, 0x05]);
    let rd2 = a.pc;
    a.emit(&[
        0xAD, 0x17, 0x40, // LDA $4017
        0x4A,
        0x26, 0x05,
    ]);
    a.branch_back(0x90, rd2);

    // Move P1 ($00=X, $01=Y) according to $02 (speed 2px/frame)
    emit_move_player(&mut a, 0x02, 0x00, 0x01);
    // Move P2 ($03=X, $04=Y) according to $05
    emit_move_player(&mut a, 0x05, 0x03, 0x04);

    // P1 A/B rising edge -> playful 8-bit chiptune beep on Pulse 1 ($4000-$4003)
    a.emit(&[0xA5, 0x0C, 0x49, 0xFF, 0x25, 0x02, 0x29, 0xC0]); // (~prev_p1) & p1 & (A|B)
    let no_p1_sfx = a.branch_fwd(0xF0);
    a.emit(&[
        0xA9, 0x8A, 0x8D, 0x00, 0x40, // duty 50%, decay env
        0xA9, 0x00, 0x8D, 0x01, 0x40, // no sweep
        0xA9, 0xD5, 0x8D, 0x02, 0x40, // ~C5 tone low
        0xA9, 0x28, 0x8D, 0x03, 0x40, // length + trigger
    ]);
    a.patch_branch(no_p1_sfx);

    // P2 A/B rising edge -> higher harmonious chime on Pulse 2 ($4004-$4007)
    a.emit(&[0xA5, 0x0D, 0x49, 0xFF, 0x25, 0x05, 0x29, 0xC0]);
    let no_p2_sfx = a.branch_fwd(0xF0);
    a.emit(&[
        0xA9, 0x8A, 0x8D, 0x04, 0x40,
        0xA9, 0x00, 0x8D, 0x05, 0x40,
        0xA9, 0x9F, 0x8D, 0x06, 0x40, // ~E5 tone
        0xA9, 0x28, 0x8D, 0x07, 0x40,
    ]);
    a.patch_branch(no_p2_sfx);

    // Bounce animated Star ($06=X, $07=Y, $08=VX, $09=VY) inside arena [16..232, 24..208]
    a.emit(&[0x18, 0xA5, 0x06, 0x65, 0x08, 0x85, 0x06]); // X += VX
    a.emit(&[0xC9, 0x10]); // CMP #16
    let sx_ok1 = a.branch_fwd(0xB0);
    a.emit(&[0xA9, 0x01, 0x85, 0x08]);
    a.patch_branch(sx_ok1);
    a.emit(&[0xA5, 0x06, 0xC9, 0xE8]); // CMP #232
    let sx_ok2 = a.branch_fwd(0x90);
    a.emit(&[0xA9, 0xFF, 0x85, 0x08]);
    a.patch_branch(sx_ok2);

    a.emit(&[0x18, 0xA5, 0x07, 0x65, 0x09, 0x85, 0x07]); // Y += VY
    a.emit(&[0xC9, 0x18]); // CMP #24
    let sy_ok1 = a.branch_fwd(0xB0);
    a.emit(&[0xA9, 0x01, 0x85, 0x09]);
    a.patch_branch(sy_ok1);
    a.emit(&[0xA5, 0x07, 0xC9, 0xD0]); // CMP #208
    let sy_ok2 = a.branch_fwd(0x90);
    a.emit(&[0xA9, 0xFF, 0x85, 0x09]);
    a.patch_branch(sy_ok2);

    // Write 6 OAM sprites to $0200 (2x2 P1 hero = 16x16? Let's do crisp 8x8 P1, P2, Star, + 2nd orbiting star!)
    // Sprite 0: P1 (tile 2, pal 0)
    a.emit(&[
        0xA5, 0x01, 0x8D, 0x00, 0x02, // Y
        0xA9, 0x02, 0x8D, 0x01, 0x02, // Tile 2
        0xA9, 0x00, 0x8D, 0x02, 0x02, // Attr pal 0
        0xA5, 0x00, 0x8D, 0x03, 0x02, // X
        // Sprite 1: P2 (tile 3, pal 1)
        0xA5, 0x04, 0x8D, 0x04, 0x02,
        0xA9, 0x03, 0x8D, 0x05, 0x02,
        0xA9, 0x01, 0x8D, 0x06, 0x02,
        0xA5, 0x03, 0x8D, 0x07, 0x02,
        // Sprite 2: Bouncing Star 1 (tile 4, pal 2)
        0xA5, 0x07, 0x8D, 0x08, 0x02,
        0xA9, 0x04, 0x8D, 0x09, 0x02,
        0xA9, 0x02, 0x8D, 0x0A, 0x02,
        0xA5, 0x06, 0x8D, 0x0B, 0x02,
        // Sprite 3: Mirror Star 2 (tile 4, pal 3)
        0xA9, 0xE8, 0x38, 0xE5, 0x07, 0x8D, 0x0C, 0x02, // 232 - starY
        0xA9, 0x04, 0x8D, 0x0D, 0x02,
        0xA9, 0x03, 0x8D, 0x0E, 0x02,
        0xA9, 0xF8, 0x38, 0xE5, 0x06, 0x8D, 0x0F, 0x02, // 248 - starX
    ]);

    // RTI
    a.emit(&[0x68, 0xA8, 0x68, 0xAA, 0x68, 0x40]);

    let irq_addr = a.addr();
    a.emit(&[0x40]); // RTI

    let _ = is_border_lbl;

    // Interrupt vectors at $FFFA-$FFFF (offsets 0x3FFA..0x3FFF)
    prg[0x3FFA] = (nmi_addr & 0xFF) as u8;
    prg[0x3FFB] = (nmi_addr >> 8) as u8;
    prg[0x3FFC] = (reset_addr & 0xFF) as u8;
    prg[0x3FFD] = (reset_addr >> 8) as u8;
    prg[0x3FFE] = (irq_addr & 0xFF) as u8;
    prg[0x3FFF] = (irq_addr >> 8) as u8;
}

fn emit_move_player(a: &mut Asm<'_>, pad_zp: u8, x_zp: u8, y_zp: u8) {
    // Up (bit 3 = 0x08)
    a.emit(&[0xA5, pad_zp, 0x29, 0x08]);
    let no_u = a.branch_fwd(0xF0);
    a.emit(&[0xA5, y_zp, 0xC9, 0x16]);
    let cl_u = a.branch_fwd(0x90);
    a.emit(&[0xC6, y_zp, 0xC6, y_zp]);
    a.patch_branch(cl_u);
    a.patch_branch(no_u);

    // Down (bit 2 = 0x04)
    a.emit(&[0xA5, pad_zp, 0x29, 0x04]);
    let no_d = a.branch_fwd(0xF0);
    a.emit(&[0xA5, y_zp, 0xC9, 0xD2]);
    let cl_d = a.branch_fwd(0xB0);
    a.emit(&[0xE6, y_zp, 0xE6, y_zp]);
    a.patch_branch(cl_d);
    a.patch_branch(no_d);

    // Left (bit 1 = 0x02)
    a.emit(&[0xA5, pad_zp, 0x29, 0x02]);
    let no_l = a.branch_fwd(0xF0);
    a.emit(&[0xA5, x_zp, 0xC9, 0x0E]);
    let cl_l = a.branch_fwd(0x90);
    a.emit(&[0xC6, x_zp, 0xC6, x_zp]);
    a.patch_branch(cl_l);
    a.patch_branch(no_l);

    // Right (bit 0 = 0x01)
    a.emit(&[0xA5, pad_zp, 0x29, 0x01]);
    let no_r = a.branch_fwd(0xF0);
    a.emit(&[0xA5, x_zp, 0xC9, 0xE8]);
    let cl_r = a.branch_fwd(0xB0);
    a.emit(&[0xE6, x_zp, 0xE6, x_zp]);
    a.patch_branch(cl_r);
    a.patch_branch(no_r);
}

fn write_tile(chr: &mut [u8], tile_idx: usize, rows: [&str; 8]) {
    let base = tile_idx * 16;
    for (y, row) in rows.iter().enumerate() {
        let mut lo = 0u8;
        let mut hi = 0u8;
        for (x, ch) in row.bytes().take(8).enumerate() {
            let v = match ch {
                b'1' => 1,
                b'2' => 2,
                b'3' => 3,
                _ => 0,
            };
            let bit = 7 - x;
            lo |= (v & 1) << bit;
            hi |= ((v >> 1) & 1) << bit;
        }
        chr[base + y] = lo;
        chr[base + 8 + y] = hi;
    }
}

fn build_chr_tiles(chr: &mut [u8]) {
    // Tile 1: Retro Famicom Brick
    write_tile(
        chr,
        1,
        [
            "33333330",
            "32222210",
            "32222210",
            "11111110",
            "00000000",
            "22103333",
            "22103221",
            "11101111",
        ],
    );
    // Tile 2: P1 Cute Chipmunk / Arcade Hero
    write_tile(
        chr,
        2,
        [
            ".11..11.",
            "12211221",
            "12322321",
            "12222221",
            ".123321.",
            ".112211.",
            "12111121",
            ".11..11.",
        ],
    );
    // Tile 3: P2 Cute Co-op Partner
    write_tile(
        chr,
        3,
        [
            ".22..22.",
            "23322332",
            "23133132",
            "23333332",
            ".231132.",
            ".223322.",
            "23222232",
            ".22..22.",
        ],
    );
    // Tile 4: Sparkling Arcade Star
    write_tile(
        chr,
        4,
        [
            "...33...",
            "...23...",
            ".322223.",
            "32233223",
            ".322223.",
            "..2222..",
            ".22..22.",
            "2......2",
        ],
    );
    // Tile 5: Subtle deep-navy starry arena floor
    write_tile(
        chr,
        5,
        [
            "........",
            "........",
            "........",
            "...1....",
            "........",
            "........",
            "........",
            "........",
        ],
    );
}
