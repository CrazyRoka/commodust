use std::array;

use crate::{
    VideoStandard,
    address_generator::{Address, AddressGenerator},
    border::BorderUnit,
    raster::RasterBeam,
    registers::Registers,
    sequencer::Sequencer,
    sprite::Sprite,
};

/// First cycle of the video-matrix (c-access) fetch phase on bad lines.
const C_ACCESS_FIRST_CYCLE: u8 = 15;
/// Last cycle of the c-access fetch phase (column 39 is fetched here).
const C_ACCESS_LAST_CYCLE: u8 = 54;
/// First display cycle of the 40-column window (CSEL=1): shows column 0.
const DISPLAY_FIRST_CYCLE: u8 = 16;
/// Last display cycle of the 40-column window: shows column 39.
const DISPLAY_LAST_CYCLE: u8 = 55;

pub struct VicII {
    raster: RasterBeam,
    registers: Registers,
    sequencer: Sequencer,
    border_unit: BorderUnit,
    address_generator: AddressGenerator,
    framebuffer: Box<[u8]>,
    frame_ready: bool,
    sprites: [Sprite; 8],
    fg_line: [bool; 520],
    sprite_ba_low: bool,
}

impl VicII {
    pub fn new(standard: VideoStandard) -> Self {
        let height = standard.total_lines() as usize;
        let width = standard.cycles_per_line() as usize * 8;
        Self {
            raster: RasterBeam::new(standard),
            registers: Registers::new(),
            sequencer: Sequencer::new(),
            border_unit: BorderUnit::new(),
            address_generator: AddressGenerator::new(),
            framebuffer: vec![0; height * width].into_boxed_slice(),
            frame_ready: false,
            sprites: array::from_fn(|_| Sprite::new()),
            fg_line: [false; 520],
            sprite_ba_low: false,
        }
    }

    pub fn tick(&mut self, vic_bank: u8, ram: &[u8], char_rom: &[u8], color_ram: &[u8]) {
        let cycle = self.raster.cycle();
        let line = self.raster.line();

        self.border_unit.tick(
            cycle,
            line,
            self.registers.rsel(),
            self.registers.csel(),
            self.registers.den(),
        );

        self.address_generator.set_bank(vic_bank);

        if cycle == 0 {
            self.fg_line.fill(false);
        }

        if cycle == 15 {
            for sprite in &mut self.sprites {
                sprite.advance_mc_base();
            }
        }

        if cycle == 55 {
            for (idx, sprite) in &mut self.sprites.iter_mut().enumerate() {
                sprite.eval_y_expansion_and_dma_start(
                    self.registers.sprite_enabled(idx),
                    self.registers.sprite_y(idx),
                    line,
                    self.registers.sprite_y_expand(idx),
                );
            }
        }

        if cycle >= 55 || cycle <= 10 {
            let total = self.raster.standard().cycles_per_line();
            self.sprite_ba_low = false;
            for (idx, sprite) in &mut self.sprites.iter_mut().enumerate() {
                if sprite.is_dma_active()
                    && (cycle + total - ((55 + 2 * idx as u8) % total)) % total < 5
                {
                    self.sprite_ba_low = true;
                    break;
                }
            }
        } else {
            self.sprite_ba_low = false;
        }

        if cycle == 58 {
            for (idx, sprite) in &mut self.sprites.iter_mut().enumerate() {
                sprite.prepare_display(self.registers.sprite_y(idx), line);
                if sprite.is_dma_active() {
                    let sprite_ptr = match self
                        .address_generator
                        .convert_address(self.registers.video_matrix_base() + 0x03F8 + idx as u16)
                    {
                        Address::CharacterRom(addr) => char_rom[addr as usize],
                        Address::Ram(addr) => ram[addr as usize],
                    };
                    let bytes: [u8; 3] = array::from_fn(|k| {
                        match self.address_generator.convert_address(
                            sprite_ptr as u16 * 64 + ((sprite.mc() as u16 + k as u16) & 63),
                        ) {
                            Address::CharacterRom(addr) => char_rom[addr as usize],
                            Address::Ram(addr) => ram[addr as usize],
                        }
                    });
                    sprite.load_row_bytes(bytes);
                }
            }
        }

        // TODO: can we use sequencer is c access method?
        if (C_ACCESS_FIRST_CYCLE..=C_ACCESS_LAST_CYCLE).contains(&cycle)
            && self.sequencer.is_bad_line()
        {
            let vc = self.sequencer.vc();
            let char_code = match self
                .address_generator
                .c_access_address(self.registers.video_matrix_base(), vc)
            {
                Address::CharacterRom(addr) => char_rom[addr as usize],
                Address::Ram(addr) => ram[addr as usize],
            };
            let color = color_ram[vc as usize & 0x3FF] & 0x0F;
            self.sequencer.store_c_access(char_code, color);
        }

        let offset = line as usize * self.raster.standard().cycles_per_line() as usize * 8
            + cycle as usize * 8;

        let dest = offset + self.registers.xscroll() as usize;
        if self.sequencer.is_display_state() // TODO: should we remove next line?
                && (DISPLAY_FIRST_CYCLE..=DISPLAY_LAST_CYCLE).contains(&cycle)
        {
            let col = cycle - DISPLAY_FIRST_CYCLE;
            if col == 0 && self.registers.xscroll() > 0 {
                self.framebuffer[offset..dest].fill(self.registers.background_colors(0));
            }

            let (char_code, color) = self.sequencer.char_and_color_at(col);
            let cell_vc = (self.sequencer.vcbase() + col as u16) & 0x3FF;

            match (
                self.registers.bmm(),
                self.registers.mcm(),
                self.registers.ecm(),
            ) {
                (false, false, false) => {
                    let glyph = match self.address_generator.g_access_address(
                        self.registers.char_base(),
                        char_code,
                        self.sequencer.rc(),
                    ) {
                        Address::CharacterRom(addr) => char_rom[addr as usize],
                        Address::Ram(addr) => ram[addr as usize],
                    };
                    let background = self.registers.background_colors(0);
                    for idx in 0..8 {
                        let x = cycle as usize * 8 + self.registers.xscroll() as usize + idx;
                        (self.framebuffer[dest + idx], self.fg_line[x]) =
                            if (0x80 >> idx) & glyph != 0 {
                                (color & 0x0F, true)
                            } else {
                                (background, false)
                            };
                    }
                }
                (false, true, false) => {
                    let glyph = match self.address_generator.g_access_address(
                        self.registers.char_base(),
                        char_code,
                        self.sequencer.rc(),
                    ) {
                        Address::CharacterRom(addr) => char_rom[addr as usize],
                        Address::Ram(addr) => ram[addr as usize],
                    };

                    if color & 0x08 != 0 {
                        for pair in 0..4 {
                            let (result, fg) = match (glyph >> (6 - pair * 2)) & 0b11 {
                                0b00 => (self.registers.background_colors(0), false),
                                0b01 => (self.registers.background_colors(1), false),
                                0b10 => (self.registers.background_colors(2), true),
                                0b11 => (color & 0x07, true),
                                _ => unreachable!("It's impossible to reach this branch"),
                            };
                            for idx in (pair * 2)..=(pair * 2 + 1) {
                                let x =
                                    cycle as usize * 8 + self.registers.xscroll() as usize + idx;
                                self.framebuffer[dest + idx] = result;
                                self.fg_line[x] = fg;
                            }
                        }
                    } else {
                        let background = self.registers.background_colors(0);
                        for idx in 0..8 {
                            let x = cycle as usize * 8 + self.registers.xscroll() as usize + idx;
                            (self.framebuffer[dest + idx], self.fg_line[x]) =
                                if (0x80 >> idx) & glyph != 0 {
                                    (color & 0x07, true)
                                } else {
                                    (background, false)
                                };
                        }
                    }
                }
                (false, false, true) => {
                    let glyph = match self.address_generator.g_access_address(
                        self.registers.char_base(),
                        char_code & 0x3F,
                        self.sequencer.rc(),
                    ) {
                        Address::CharacterRom(addr) => char_rom[addr as usize],
                        Address::Ram(addr) => ram[addr as usize],
                    };
                    let background = self
                        .registers
                        .background_colors((char_code >> 6) as usize & 0x03);
                    for idx in 0..8 {
                        let x = cycle as usize * 8 + self.registers.xscroll() as usize + idx;
                        (self.framebuffer[dest + idx], self.fg_line[x]) =
                            if (0x80 >> idx) & glyph != 0 {
                                (color & 0x0F, true)
                            } else {
                                (background, false)
                            };
                    }
                }
                (true, false, false) => {
                    let glyph = match self.address_generator.bitmap_address(
                        self.registers.bitmap_base(),
                        cell_vc,
                        self.sequencer.rc(),
                    ) {
                        Address::CharacterRom(addr) => char_rom[addr as usize],
                        Address::Ram(addr) => ram[addr as usize],
                    };
                    for idx in 0..8 {
                        let x = cycle as usize * 8 + self.registers.xscroll() as usize + idx;
                        (self.framebuffer[dest + idx], self.fg_line[x]) =
                            if (0x80 >> idx) & glyph != 0 {
                                ((char_code >> 4) & 0x0F, true)
                            } else {
                                (char_code & 0x0F, false)
                            };
                    }
                }
                (true, true, false) => {
                    let glyph = match self.address_generator.bitmap_address(
                        self.registers.bitmap_base(),
                        cell_vc,
                        self.sequencer.rc(),
                    ) {
                        Address::CharacterRom(addr) => char_rom[addr as usize],
                        Address::Ram(addr) => ram[addr as usize],
                    };

                    for pair in 0..4 {
                        let (result, fg) = match (glyph >> (6 - pair * 2)) & 0b11 {
                            0b00 => (self.registers.background_colors(0), false),
                            0b01 => ((char_code >> 4) & 0x0F, false),
                            0b10 => (char_code & 0x0F, true),
                            0b11 => (color & 0x0F, true),
                            _ => unreachable!("It's impossible to reach this branch"),
                        };
                        for idx in (pair * 2)..=(pair * 2 + 1) {
                            let x = cycle as usize * 8 + self.registers.xscroll() as usize + idx;
                            self.framebuffer[dest + idx] = result;
                            self.fg_line[x] = fg;
                        }
                    }
                }
                (_, _, true) => {
                    self.framebuffer[dest..(dest + 8)].fill(0x00);
                }
            }
        } else {
            let range = dest..(dest + 8).min(self.framebuffer.len());
            self.framebuffer[range].fill(self.registers.background_colors(0));
        }

        if self.sprites.iter().any(|s| s.is_display_active()) {
            let line_width = self.raster.standard().cycles_per_line() as usize * 8;
            for p in 0..8 {
                let fb_x = cycle as usize * 8 + p;
                let vic_x = if fb_x >= 104 {
                    fb_x - 104
                } else {
                    fb_x + (line_width - 104)
                } as u16;
                let mut opaque_mask = 0u8;

                for (idx, sprite) in self.sprites.iter_mut().enumerate() {
                    if let Some(color) = sprite.clock_pixel(
                        vic_x,
                        self.registers.sprite_x(idx),
                        self.registers.sprite_x_expand(idx),
                        self.registers.sprite_multicolor(idx),
                        self.registers.sprite_colors(idx),
                        self.registers.sprite_multicolor_0(),
                        self.registers.sprite_multicolor_1(),
                    ) {
                        opaque_mask |= 1 << idx;

                        if opaque_mask.count_ones() == 1
                            && !(self.registers.sprite_behind_bg(idx) && self.fg_line[fb_x])
                        {
                            self.framebuffer[offset + p] = color;
                        }
                    }
                }

                if opaque_mask.count_ones() >= 2 {
                    self.registers.set_sprite_sprite_collision(opaque_mask);
                }
                if opaque_mask != 0 && self.fg_line[fb_x] {
                    self.registers.set_sprite_bg_collision(opaque_mask);
                }
            }
        }

        if self.border_unit.is_border_active() {
            self.framebuffer[offset..offset + 8].fill(self.registers.border_color());
        }

        self.sequencer
            .tick(cycle, line, self.registers.yscroll(), self.registers.den());

        if self.raster.tick() {
            self.registers.check_raster_match(self.raster.line());
            if self.raster.line() == 0 {
                self.frame_ready = true;
            }
        }
    }

    pub fn read(&self, offset: u8) -> u8 {
        self.registers.read(offset, self.raster.line())
    }

    pub fn write(&mut self, offset: u8, value: u8) {
        self.registers.write(offset, value);
    }

    pub fn ba(&self) -> bool {
        self.sequencer.ba() && !self.sprite_ba_low
    }

    pub fn irq(&self) -> bool {
        self.registers.is_irq_asserted()
    }

    pub fn framebuffer(&self) -> &[u8] {
        self.framebuffer.as_ref()
    }

    pub fn frame_ready(&self) -> bool {
        self.frame_ready
    }

    pub fn clear_frame_ready(&mut self) {
        self.frame_ready = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // =====================================================================
    // CONTRACT — the behaviour pinned down by these tests.
    //
    // 1. INITIAL / RESET STATE
    //    * ba() = true (bus available to CPU).
    //    * irq() = false (no interrupts asserted).
    //    * frame_ready() = false.
    //    * framebuffer is allocated and initialized.
    //
    // 2. REGISTER DELEGATION
    //    * read(offset) delegates to Registers with the current beam line.
    //    * write(offset, val) delegates to Registers.
    //    * Writing $D020 updates border color; writing $D021 updates background.
    //    * Reading $D012 returns lower 8 bits of current raster line.
    //
    // 3. BUS ARBITRATION (BA Line)
    //    * On Bad Lines, ba() drops to false at cycle 12.
    //    * ba() returns to true at cycle 55.
    //    * On Non-Bad Lines, ba() remains true throughout.
    //
    // 4. INTERRUPTS & KERNAL PAL BOOT
    //    * When the raster line matches raster compare, and the mask in $D01A
    //      is enabled, irq() asserts true.
    //    * Kernal CINT boot test: raster compare at line 311 asserts irq()
    //      when line 311 is reached.
    //
    // 5. FRAME COMPLETION LIFECYCLE
    //    * frame_ready() becomes true when the beam wraps around to line 0, cycle 0.
    //    * clear_frame_ready() resets it back to false.
    //
    // 6. END-TO-END PIXEL RENDERING (Standard Text Mode)
    //    * Top/Bottom borders (lines 0..=50, 251..=311) fill all 504 pixels
    //      with border_color ($D020).
    //    * Display lines (lines 51..=250):
    //      - Cycles 0..=15 (pixels 0..=127): border_color.
    //      - Cycle 16 (first character column): renders 8 pixels based on
    //        the glyph byte from Character ROM:
    //        * bit 1 -> foreground color (from Color RAM via c-access).
    //        * bit 0 -> background color ($D021).
    //      - Cycles 56..=62 (pixels 448..=503): border_color.
    //
    // 7. SCREEN BLANKING (DEN = 0)
    //    * When DEN is 0, the entire screen renders as border_color.
    // =====================================================================

    struct TestHarness {
        vic: VicII,
        ram: [u8; 65536],
        char_rom: [u8; 4096],
        color_ram: [u8; 1024],
    }

    impl TestHarness {
        fn new() -> Self {
            Self {
                vic: VicII::new(VideoStandard::Pal),
                ram: [0; 65536],
                char_rom: [0; 4096],
                color_ram: [0; 1024],
            }
        }

        fn tick(&mut self, vic_bank: u8) {
            self.vic
                .tick(vic_bank, &self.ram, &self.char_rom, &self.color_ram);
        }

        fn tick_scanline(&mut self, vic_bank: u8) {
            for _ in 0..63 {
                self.tick(vic_bank);
            }
        }

        fn tick_full_pal_frame(&mut self, vic_bank: u8) {
            for _ in 0..(312 * 63) {
                self.tick(vic_bank);
            }
        }
    }

    // ---------------------------------------------------------------------
    // 1. Initial State
    // ---------------------------------------------------------------------

    #[test]
    fn new_vic_starts_with_clean_signals_and_unready_frame() {
        let h = TestHarness::new();
        assert!(h.vic.ba(), "BA must be high initially");
        assert!(!h.vic.irq(), "IRQ must be inactive initially");
        assert!(!h.vic.frame_ready(), "Frame must not be ready initially");
        assert_eq!(h.vic.framebuffer().len(), 504 * 312);
    }

    // ---------------------------------------------------------------------
    // 2. Register Delegation & Forwarding
    // ---------------------------------------------------------------------

    #[test]
    fn read_and_write_delegate_to_registers() {
        let mut h = TestHarness::new();

        // Write border color to Light Red ($0A)
        h.vic.write(0x20, 0x0A);
        assert_eq!(h.vic.read(0x20) & 0x0F, 0x0A);

        // Write raster compare low byte
        h.vic.write(0x12, 0x55);

        // Reading $D012 returns the live beam line (currently line 0), NOT compare!
        assert_eq!(h.vic.read(0x12), 0x00);
    }

    // ---------------------------------------------------------------------
    // 3. Raster IRQ & Kernal PAL Boot Detection
    // ---------------------------------------------------------------------

    #[test]
    fn raster_interrupt_asserts_irq_pin() {
        let mut h = TestHarness::new();

        // Set raster compare to line 50 ($32)
        h.vic.write(0x12, 50);
        h.vic.write(0x11, h.vic.read(0x11) & !0x80); // compare bit 8 = 0
        // Enable raster compare interrupt mask in $D01A (bit 0)
        h.vic.write(0x1A, 0x01);

        assert!(!h.vic.irq());

        // Step up to line 49
        for _ in 0..50 {
            h.tick_scanline(0);
        }

        h.tick(0);
        // On line 50, IRQ must assert!
        assert!(
            h.vic.irq(),
            "IRQ pin must assert when beam reaches compare line"
        );

        // Acknowledge interrupt by writing 1 to $D019 bit 0
        h.vic.write(0x19, 0x01);
        assert!(!h.vic.irq(), "Writing 1 to $D019 must de-assert IRQ pin");
    }

    #[test]
    fn kernal_cint_line_311_pal_boot_detection() {
        let mut h = TestHarness::new();

        // Kernal CINT ($FF5B) sequence:
        // Sets raster compare line 311 ($137 -> $D012 = $37, $D011 bit 7 = 1)
        h.vic.write(0x12, 0x37);
        h.vic.write(0x11, h.vic.read(0x11) | 0x80);
        // Enable raster compare interrupt mask
        h.vic.write(0x1A, 0x01);
        // Clear flags
        h.vic.write(0x19, 0x0F);

        assert!(!h.vic.irq());

        // Run 310 full lines (lines 0 through 309).
        // Must NOT trigger IRQ on any of these lines!
        for _ in 0..310 {
            h.tick_scanline(0);
            assert!(!h.vic.irq(), "Must not trigger before line 311");
        }

        // Run line 310: at the end of line 310, the beam enters line 311
        h.tick_scanline(0);
        assert!(
            h.vic.irq(),
            "PAL line 311 match must assert IRQ to pass Kernal CINT detection"
        );
    }

    // ---------------------------------------------------------------------
    // 4. BA Bus Stealing on Bad Lines
    // ---------------------------------------------------------------------

    #[test]
    fn ba_drops_on_bad_lines_and_rises_at_cycle_55() {
        let mut h = TestHarness::new();

        // Explicitly set YSCROLL to 0 (default in $D011 is 3!)
        let d011 = h.vic.read(0x11) & !0x07;
        h.vic.write(0x11, d011);

        // Advance to line 0x30 (which is now a Bad Line because line & 7 == 0 == yscroll)
        for _ in 0..0x30 {
            h.tick_scanline(0);
        }

        // Cycles 0..=11: BA is high
        for _ in 0..12 {
            h.tick(0);
            assert!(h.vic.ba());
        }

        // Cycle 12: BA drops low
        h.tick(0);
        assert!(!h.vic.ba(), "BA must drop at cycle 12 of Bad Line");

        // Cycles 13..=54: BA stays low
        for _ in 13..=54 {
            h.tick(0);
            assert!(!h.vic.ba());
        }

        // Cycle 55: BA returns high
        h.tick(0);
        assert!(h.vic.ba(), "BA must return high at cycle 55");
    }

    // ---------------------------------------------------------------------
    // 5. Frame Completion Lifecycle
    // ---------------------------------------------------------------------

    #[test]
    fn frame_ready_signals_at_start_of_new_frame() {
        let mut h = TestHarness::new();

        // Run 311 full lines (lines 0..311)
        for _ in 0..311 {
            h.tick_scanline(0);
            assert!(!h.vic.frame_ready());
        }

        // Run line 311 up to the last cycle
        for _ in 0..62 {
            h.tick(0);
            assert!(!h.vic.frame_ready());
        }

        // Final tick wraps to line 0, cycle 0: frame is complete!
        h.tick(0);
        assert!(
            h.vic.frame_ready(),
            "frame_ready must be true on frame wrap"
        );

        h.vic.clear_frame_ready();
        assert!(
            !h.vic.frame_ready(),
            "clear_frame_ready must reset the flag"
        );
    }

    // ---------------------------------------------------------------------
    // 6. End-to-End Pixel Rendering: Borders
    // ---------------------------------------------------------------------

    #[test]
    fn top_border_lines_are_100_percent_border_color() {
        let mut h = TestHarness::new();
        let border_color = 0x0E; // Light Blue default
        h.vic.write(0x20, border_color);

        // Render lines 0 through 50 (top border)
        for _ in 0..=50 {
            h.tick_scanline(0);
        }

        let fb = h.vic.framebuffer();
        // Check every pixel on lines 0..=50:
        for line in 0..=50 {
            for pixel in 0..504 {
                let color = fb[line * 504 + pixel];
                assert_eq!(
                    color, border_color,
                    "Pixel on line {} col {} must be border color",
                    line, pixel
                );
            }
        }
    }

    #[test]
    fn display_line_renders_border_margins_around_graphics() {
        let mut h = TestHarness::new();
        let border_color = 0x02; // Red border
        h.vic.write(0x20, border_color);

        // Step past top border up to line 51
        for _ in 0..=50 {
            h.tick_scanline(0);
        }

        // Render line 51
        h.tick_scanline(0);

        let fb = h.vic.framebuffer();
        let line_offset = 51 * 504;

        // Left border: Cycles 0..=15 = Pixels 0..=127
        for x in 0..128 {
            assert_eq!(
                fb[line_offset + x],
                border_color,
                "Left border pixel {} must be border color",
                x
            );
        }

        // Right border: Cycles 56..=62 = Pixels 448..=503
        for x in 448..504 {
            assert_eq!(
                fb[line_offset + x],
                border_color,
                "Right border pixel {} must be border color",
                x
            );
        }
    }

    // ---------------------------------------------------------------------
    // 7. End-to-End Text Mode Character Rendering
    // ---------------------------------------------------------------------

    #[test]
    fn standard_text_mode_renders_character_glyph_from_char_rom() {
        let mut h = TestHarness::new();

        // 1. Setup Colors:
        // Border: 14 (Light Blue)
        // Background 0: 6 (Dark Blue)
        // Foreground: 1 (White)
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.color_ram[0] = 1; // First character position color = White

        // 2. Setup Screen Memory:
        // Default video matrix is at $0400. Put Screen Code 1 ('A') at column 0 ($0400):
        h.ram[0x0400] = 1;

        // 3. Setup Character ROM:
        // Screen code 1 ('A'), row 0 is at offset: 1 * 8 + 0 = 8.
        // Let's define the top row of 'A' as: 0b00011100 (dots in the middle)
        let glyph_row_byte = 0b00011100;
        h.char_rom[8] = glyph_row_byte;

        // 4. Run lines 0..=50 (top border)
        for _ in 0..=50 {
            h.tick_scanline(0);
        }

        // 5. Line 51 is the first display line (Row Counter RC = 0):
        // Run cycles 0..15 (left border)
        for _ in 0..16 {
            h.tick(0);
        }

        // Run cycle 16 (where column 0 is displayed as pixels 128..=135)
        h.tick(0);

        let fb = h.vic.framebuffer();
        let pixel_start = (51 * 504) + (16 * 8); // 128
        let rendered_pixels = &fb[pixel_start..pixel_start + 8];

        // 0b00011100:
        // bit 7: 0 -> Background (6)
        // bit 6: 0 -> Background (6)
        // bit 5: 0 -> Background (6)
        // bit 4: 1 -> Foreground (1)
        // bit 3: 1 -> Foreground (1)
        // bit 2: 1 -> Foreground (1)
        // bit 1: 0 -> Background (6)
        // bit 0: 0 -> Background (6)
        let expected_pixels = [6, 6, 6, 1, 1, 1, 6, 6];
        assert_eq!(
            rendered_pixels, expected_pixels,
            "Rendered 8 pixels must match the Character ROM glyph row and color attributes"
        );
    }

    // ---------------------------------------------------------------------
    // 8. Screen Blanking (DEN = 0)
    // ---------------------------------------------------------------------

    #[test]
    fn screen_blanking_den_zero_renders_entire_screen_as_border() {
        let mut h = TestHarness::new();
        let border_color = 0x05; // Green
        h.vic.write(0x20, border_color);

        // Turn display OFF by clearing DEN bit (bit 4 of $D011)
        let d011 = h.vic.read(0x11) & !0x10;
        h.vic.write(0x11, d011);

        // Run full frame
        h.tick_full_pal_frame(0);

        let fb = h.vic.framebuffer();
        for &pixel in fb.iter() {
            assert_eq!(
                pixel, border_color,
                "Every single pixel must be border color when DEN=0"
            );
        }
    }

    // ---------------------------------------------------------------------
    // 7b. Fetch/display pipeline: column <-> cycle mapping
    // ---------------------------------------------------------------------

    #[test]
    fn second_scanline_of_character_row_renders_the_next_glyph_row() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.color_ram[0] = 1;
        h.ram[0x0400] = 1; // screen code 1 ('A') in column 0
        h.char_rom[8] = 0b00011100; // RC=0 -> rendered on line 51
        h.char_rom[9] = 0b00110011; // RC=1 -> rendered on line 52

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        h.tick_scanline(0); // line 51: bad line, fetches the row, RC = 0
        for _ in 0..16 {
            h.tick(0);
        } // line 52 cycles 0..=15 (left border)
        h.tick(0); // cycle 16: column 0 again, glyph row RC=1
        // (line 52 is NOT a bad line: the line buffer persists)

        let fb = h.vic.framebuffer();
        let rendered = &fb[52 * 504 + 128..52 * 504 + 136];
        assert_eq!(rendered, [6u8, 6, 1, 1, 6, 6, 1, 1]);
    }

    #[test]
    fn last_display_column_is_fetched_at_cycle_54_and_shown_at_cycle_55() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.ram[0x0400 + 39] = 1; // screen code 1 in column 39
        h.color_ram[39] = 1;
        h.char_rom[8] = 0b10000001; // glyph row 0 of screen code 1

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..55 {
            h.tick(0);
        } // cycles 0..=54 (column 39 fetched at 54)
        h.tick(0); // cycle 55 displays column 39 (pixels 440..=447)

        let fb = h.vic.framebuffer();
        let rendered = &fb[51 * 504 + 440..51 * 504 + 448];
        assert_eq!(rendered, [1u8, 6, 6, 6, 6, 6, 6, 1]);
    }

    #[test]
    fn second_character_row_fetches_screen_codes_from_vcbase_40() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.ram[0x0400 + 40] = 1; // row 1, column 0 (VCBASE = 40)
        h.color_ram[40] = 1;
        h.char_rom[8] = 0b00011100;

        for _ in 0..=58 {
            h.tick_scanline(0);
        } // row 0 (VCBASE 0 -> 40 at line 58)
        for _ in 0..16 {
            h.tick(0);
        } // line 59 cycles 0..=15
        h.tick(0); // cycle 16: column 0 of row 1 (VC = 40)

        let fb = h.vic.framebuffer();
        let rendered = &fb[59 * 504 + 128..59 * 504 + 136];
        assert_eq!(rendered, [6u8, 6, 6, 1, 1, 1, 6, 6]);
    }

    #[test]
    fn csel0_38_column_window_cuts_columns_0_and_39() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.vic.write(0x16, 0x00); // CSEL=0: 38 columns
        h.color_ram[0] = 1;
        h.color_ram[1] = 1;
        h.ram[0x0400] = 1; // column 0
        h.ram[0x0401] = 2; // column 1
        h.char_rom[8] = 0b11111111; // glyph row 0 of screen code 1
        h.char_rom[16] = 0b00011000; // glyph row 0 of screen code 2

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..17 {
            h.tick(0);
        } // cycle 16 is still border in 38-col mode
        h.tick(0); // cycle 17 shows character column 1

        let fb = h.vic.framebuffer();
        let line = 51 * 504;
        for x in 128..136 {
            assert_eq!(fb[line + x], 14, "cycle 16 must remain border (pixel {x})");
        }
        assert_eq!(&fb[line + 136..line + 144], &[6u8, 6, 6, 1, 1, 6, 6, 6]);
    }

    #[test]
    fn opened_side_border_displays_background_color() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..56 {
            h.tick(0);
        } // cycles 0..=55 of line 51

        // Side-border removal: 38 columns just before the cycle-56 comparison.
        h.vic.write(0x16, 0x00); // CSEL = 0
        h.tick(0); // cycle 56: border open, no character column -> background

        let fb = h.vic.framebuffer();
        for x in 448..456 {
            assert_eq!(fb[51 * 504 + x], 6, "opened border must show background");
        }
    }

    #[test]
    fn multiple_full_pal_frames_render_without_panicking() {
        // Regression for the OOB line buffer access at cycle 55 of every
        // display line.
        let mut h = TestHarness::new();
        for frame in 0..3 {
            h.tick_full_pal_frame(0);
            assert!(h.vic.frame_ready(), "frame {frame} completed");
            h.vic.clear_frame_ready();
            assert!(!h.vic.frame_ready());
        }
        // Display window produced graphics (glyph $00 -> background, not border):
        assert_eq!(h.vic.framebuffer()[51 * 504 + 128], 6);
        assert_eq!(h.vic.framebuffer()[51 * 504], 14);
        assert_eq!(h.vic.framebuffer()[51 * 504 + 448], 14);
    }

    // ---------------------------------------------------------------------
    // 9. NTSC Frame Lifecycle & Dimensions
    // ---------------------------------------------------------------------

    #[test]
    fn ntsc_full_frame_renders_with_520_pixel_width_without_shearing() {
        let mut h = TestHarness {
            vic: VicII::new(VideoStandard::Ntsc),
            ram: [0; 65536],
            char_rom: [0; 4096],
            color_ram: [0; 1024],
        };

        let width = 520;
        let height = 263;
        assert_eq!(h.vic.framebuffer().len(), width * height);

        // Run 1 complete NTSC frame (263 lines * 65 cycles)
        for _ in 0..(263 * 65) {
            h.tick(0);
        }

        assert!(
            h.vic.frame_ready(),
            "NTSC must signal frame_ready on line wrap"
        );
        h.vic.clear_frame_ready();
        assert!(!h.vic.frame_ready());
    }

    #[test]
    fn ntsc_fails_line_311_test_allowing_kernal_to_detect_ntsc() {
        // The inverse of the PAL boot test: On NTSC, line 311 is NEVER reached,
        // so the IRQ must NEVER fire. This is how the Kernal auto-detects NTSC!
        let mut h = TestHarness {
            vic: VicII::new(VideoStandard::Ntsc),
            ram: [0; 65536],
            char_rom: [0; 4096],
            color_ram: [0; 1024],
        };

        // Set compare line 311
        h.vic.write(0x12, 0x37);
        h.vic.write(0x11, h.vic.read(0x11) | 0x80);
        h.vic.write(0x1A, 0x01); // Enable mask
        h.vic.write(0x19, 0x0F); // Clear flags

        // Run through TWO entire NTSC frames (2 * 263 lines)
        for _ in 0..(263 * 65 * 2) {
            h.tick(0);
            assert!(!h.vic.irq(), "IRQ must NEVER fire on NTSC for line 311");
        }
    }

    // ---------------------------------------------------------------------
    // 10. Per-Column Color Attributes from Color RAM
    // ---------------------------------------------------------------------

    #[test]
    fn adjacent_character_columns_display_independent_colors() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14); // Border = 14
        h.vic.write(0x21, 0); // Background = 0 (Black)

        // Column 0: Character 'A' (1), Color = 2 (Red)
        h.ram[0x0400] = 1;
        h.color_ram[0] = 2;

        // Column 1: Character 'A' (1), Color = 7 (Yellow)
        h.ram[0x0401] = 1;
        h.color_ram[1] = 7;

        // Solid glyph row: all 1s (0b11111111)
        h.char_rom[8] = 0b11111111;

        // Step up to display line 51
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        } // cycles 0..=15 (border)

        h.tick(0); // cycle 16 displays column 0 (pixels 128..=135)
        h.tick(0); // cycle 17 displays column 1 (pixels 136..=143)

        let fb = h.vic.framebuffer();
        let line = 51 * 504;

        // Column 0 must be all Red (2)
        assert_eq!(&fb[line + 128..line + 136], &[2u8; 8]);
        // Column 1 must be all Yellow (7)
        assert_eq!(&fb[line + 136..line + 144], &[7u8; 8]);
    }

    // ---------------------------------------------------------------------
    // 11. Relocated Video Matrix & Character ROM Base via $D018
    // ---------------------------------------------------------------------

    #[test]
    fn switching_d018_to_lowercase_fetches_from_rom_set_2() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.color_ram[0] = 1;

        // Switch to lowercase character set (POKE 53272, 23 -> $D018 = $17)
        // VM = $0400, CB = $1800 (Set 2)
        h.vic.write(0x18, 0x17);

        h.ram[0x0400] = 1; // Screen code 1
        // In Set 2 ($1800), screen code 1 row 0 is at offset: $0800 + 8 = $0808
        h.char_rom[0x0808] = 0b10101010;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // cycle 16

        let fb = h.vic.framebuffer();
        let rendered = &fb[51 * 504 + 128..51 * 504 + 136];
        assert_eq!(rendered, &[1u8, 6, 1, 6, 1, 6, 1, 6]);
    }

    // ---------------------------------------------------------------------
    // 12. Bad-Line Window & Latching (full line range, DEN, latch)
    // ---------------------------------------------------------------------

    #[test]
    fn ba_stays_high_on_every_cycle_of_a_non_bad_display_line() {
        // Pins contract §3 "On Non-Bad Lines, ba() remains true throughout"
        // (currently only asserted for cycles 0..=11 of a bad line).
        let mut h = TestHarness::new();
        for _ in 0..=51 {
            h.tick_scanline(0);
        }
        for cycle in 0..63 {
            h.tick(0);
            assert!(
                h.vic.ba(),
                "BA must stay high on non-bad display line 52 (cycle {cycle})"
            );
        }
    }

    #[test]
    fn lines_below_48_matching_yscroll_are_never_bad_lines() {
        let mut h = TestHarness::new();
        // YSCROLL=0: lines 0,8,16,24,32,40 match (line & 7) == yscroll,
        // but bad lines require line >= $30.
        h.vic.write(0x11, h.vic.read(0x11) & !0x07);
        for line in 0..=47 {
            for _ in 0..63 {
                h.tick(0);
                assert!(h.vic.ba(), "BA must stay high below line $30 (line {line})");
            }
        }
    }

    #[test]
    fn lower_border_lines_matching_yscroll_never_steal_the_bus() {
        // ⚠ Pins real-hardware behaviour: bad lines are bounded by the display
        // line window. Lines 251, 259, ... still match (line & 7) == 3 with the
        // default YSCROLL, but BA must stay high. If this fails, the sequencer
        // is missing the upper bound (see finding #2).
        let mut h = TestHarness::new();
        for _ in 0..=250 {
            h.tick_scanline(0);
        }
        for line in 251..=311 {
            for _ in 0..63 {
                h.tick(0);
                assert!(
                    h.vic.ba(),
                    "BA must stay high in the lower border (line {line})"
                );
            }
        }
    }

    #[test]
    fn den_zero_suppresses_bad_lines_completely() {
        // Complements the DEN=0 pixel test: no bus stealing either.
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) & !0x17); // YSCROLL=0 and DEN=0
        for _ in 0..=47 {
            h.tick_scanline(0);
        }
        for _ in 0..63 {
            h.tick(0);
            assert!(h.vic.ba(), "no bad line may occur while DEN=0");
        }
    }

    #[test]
    fn bad_line_condition_is_latched_by_cycle_12() {
        // ⚠ Reference behaviour: the condition is sampled early in the line;
        // clearing DEN after cycle 12 must not cancel the in-flight DMA.
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) & !0x07); // YSCROLL=0 -> line 48 is bad
        for _ in 0..48 {
            h.tick_scanline(0);
        }
        for _ in 0..13 {
            h.tick(0); // cycles 0..=12, bad line latched during cycle 12
        }
        assert!(!h.vic.ba());
        h.vic.write(0x11, h.vic.read(0x11) & !0x10); // clear DEN at cycle 13
        for cycle in 13..=55u8 {
            h.tick(0);
            assert_eq!(
                h.vic.ba(),
                cycle >= 55,
                "cycle {cycle}: latched bad line must survive a late DEN clear"
            );
        }
    }

    // ---------------------------------------------------------------------
    // 13. Row Grid: all 25 rows across the full 200-line window
    // ---------------------------------------------------------------------

    #[test]
    fn every_display_line_shows_its_own_row_across_the_full_window() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 0);
        for row in 0u16..25 {
            h.ram[0x0400 + (row * 40) as usize] = 1; // solid glyph
            h.color_ram[(row * 40) as usize] = (row % 15) as u8 + 1; // unique per row
        }
        for rc in 0..8 {
            h.char_rom[8 + rc] = 0xFF;
        }
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for line in 51..=250u16 {
            h.tick_scanline(0);
            let row = (line - 51) / 8;
            assert_eq!(
                h.vic.framebuffer()[line as usize * 504 + 128],
                (row % 15) as u8 + 1,
                "line {line} (row {row}) must render that row's color RAM entry"
            );
        }
        h.tick_scanline(0); // line 251
        assert_eq!(
            h.vic.framebuffer()[251 * 504 + 128],
            14,
            "window is exactly 200 lines"
        );
    }

    #[test]
    fn bottom_border_lines_are_100_percent_border_color() {
        // Mirror of the top-border test (only the top half is pinned today).
        let mut h = TestHarness::new();
        h.vic.write(0x20, 0x0A);
        h.tick_full_pal_frame(0);
        let fb = h.vic.framebuffer();
        for line in 251..=311 {
            for pixel in 0..504 {
                assert_eq!(fb[line * 504 + pixel], 0x0A, "line {line} pixel {pixel}");
            }
        }
    }

    // ---------------------------------------------------------------------
    // 14. Border Geometry: RSEL, CSEL right edge, YSCROLL independence
    // ---------------------------------------------------------------------

    #[test]
    fn rsel0_shrinks_the_window_to_24_rows() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);

        // Populate column 0 for ALL 25 rows (including row 0 at line 55 and row 24 at line 246!)
        for row in 0..25 {
            h.ram[0x0400 + row * 40] = 1;
            h.color_ram[row * 40] = 1;
        }

        for rc in 0..8 {
            h.char_rom[8 + rc] = 0xFF;
        }
        h.vic.write(0x11, h.vic.read(0x11) & !0x08); // RSEL=0

        h.tick_full_pal_frame(0);
        let fb = h.vic.framebuffer();
        for line in 51..=54 {
            for x in 0..504 {
                assert_eq!(
                    fb[line * 504 + x],
                    14,
                    "RSEL=0: line {line} must be top border"
                );
            }
        }
        assert_eq!(
            &fb[55 * 504 + 128..55 * 504 + 136],
            &[1u8; 8],
            "line 55 is the first display line"
        );
        assert_eq!(fb[246 * 504 + 128], 1, "line 246 is the last display line");
        for line in 247..=311 {
            for x in 0..504 {
                assert_eq!(
                    fb[line * 504 + x],
                    14,
                    "RSEL=0: line {line} must be bottom border"
                );
            }
        }
    }

    #[test]
    fn csel0_closes_the_right_display_edge_at_cycle_55() {
        // Complements the existing CSEL=0 test, which only pins the left edge.
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.vic.write(0x16, 0x00); // CSEL=0: 38 columns
        h.ram[0x0400 + 38] = 1; // column 38 is the last visible one
        h.color_ram[38] = 1;
        h.char_rom[8] = 0xFF;
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..54 {
            h.tick(0); // cycles 0..=53
        }
        h.tick(0); // cycle 54: last visible column (pixels 432..=439)
        h.tick(0); // cycle 55: right border
        let fb = h.vic.framebuffer();
        let line = 51 * 504;
        assert_eq!(
            &fb[line + 432..line + 440],
            &[1u8; 8],
            "cycle 54 must show column 38"
        );
        for x in 440..448 {
            assert_eq!(fb[line + x], 14, "cycle 55 must be border (pixel {x})");
        }
    }

    #[test]
    fn yscroll_zero_shifts_rows_up_but_leaves_the_border_where_it_is() {
        // ⚠ Pins that YSCROLL moves the character row grid, NOT the border
        // (this is what makes FLD work). With YSCROLL=0 the first bad line is
        // line 48 (inside the top border) and line 51 shows RC=3 of row 0.
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.ram[0x0400] = 1;
        h.color_ram[0] = 1;
        h.char_rom[8] = 0b1000_0000; // RC=0 -> rendered on line 48 (hidden)
        h.char_rom[8 + 3] = 0b0100_0000; // RC=3 -> rendered on line 51 (visible)
        h.vic.write(0x11, h.vic.read(0x11) & !0x07);

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        let fb = h.vic.framebuffer();
        for line in 48..=50 {
            for x in 0..504 {
                assert_eq!(fb[line * 504 + x], 14, "line {line} must stay top border");
            }
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // cycle 16 of line 51
        assert_eq!(
            &h.vic.framebuffer()[51 * 504 + 128..51 * 504 + 136],
            &[6u8, 1, 6, 6, 6, 6, 6, 6],
            "line 51 must show glyph row RC=3"
        );
    }

    #[test]
    fn rsel_switch_after_line_247_opens_the_bottom_border() {
        // ⚠ Classic open-border trick: with RSEL=0 the border-set comparison for
        // line 247 has already passed; switching 1->0 during lines 248..=250
        // means no set condition ever matches. Lines 248..250 still show row 24
        // through the open border; after the RC wrap it's background.
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.ram[0x0400 + 960] = 1; // row 24, column 0
        h.color_ram[960] = 1;
        for rc in 0..8 {
            h.char_rom[8 + rc] = 0xFF;
        }
        for _ in 0..=247 {
            h.tick_scanline(0);
        }
        h.vic.write(0x11, h.vic.read(0x11) & !0x08); // RSEL=0 during line 248
        for line in 248..=250u16 {
            h.tick_scanline(0);
            assert_eq!(
                h.vic.framebuffer()[line as usize * 504 + 128],
                1,
                "line {line} must still show row 24 through the open border"
            );
        }
        for _ in 0..10 {
            h.tick_scanline(0); // lines 251..=260: display state off
        }
        let fb = h.vic.framebuffer();
        let line = 260 * 504;
        for x in 0..128 {
            assert_eq!(fb[line + x], 14, "left border stays (pixel {x})");
        }
        for x in 128..448 {
            assert_eq!(
                fb[line + x],
                6,
                "open vertical border shows background (pixel {x})"
            );
        }
        for x in 448..504 {
            assert_eq!(fb[line + x], 14, "right border stays (pixel {x})");
        }
    }

    // ---------------------------------------------------------------------
    // 15. Mid-Frame DEN (display-state persistence)
    // ---------------------------------------------------------------------

    #[test]
    fn den_cleared_mid_frame_blanks_only_after_the_row_counter_wraps() {
        // ⚠ Reference behaviour (finding #4): the current row finishes; from the
        // next would-be bad line on, the display area shows background — NOT
        // border — and the lower border still starts at line 251.
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.ram[0x0400] = 1;
        h.color_ram[0] = 1;
        for rc in 0..8 {
            h.char_rom[8 + rc] = 0xFF;
        }
        for _ in 0..=52 {
            h.tick_scanline(0); // lines 0..=52 (RC 0 and 1 of row 0)
        }
        h.vic.write(0x11, h.vic.read(0x11) & !0x10); // clear DEN during line 53
        for line in 53..=59u16 {
            h.tick_scanline(0);
            let expected = if line <= 58 { 1u8 } else { 6 };
            assert_eq!(
                h.vic.framebuffer()[line as usize * 504 + 128],
                expected,
                "line {line}: row must finish before blanking"
            );
        }
        for _ in 0..192 {
            h.tick_scanline(0); // up to and including line 251
        }
        assert_eq!(
            h.vic.framebuffer()[251 * 504 + 128],
            14,
            "lower border must set regardless of DEN"
        );
    }

    // ---------------------------------------------------------------------
    // 16. Data Sources: RAM charset, VIC banks, color RAM masking
    // ---------------------------------------------------------------------

    #[test]
    fn custom_charset_in_ram_at_2000_is_used_for_glyphs() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.ram[0x0400] = 1;
        h.color_ram[0] = 1;
        h.vic.write(0x18, 0x18); // VM=$0400, CB=$2000 (RAM charset)
        h.ram[0x2008] = 0b0001_1100; // screen code 1, row 0
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);
        assert_eq!(
            &h.vic.framebuffer()[51 * 504 + 128..51 * 504 + 136],
            &[6u8, 6, 6, 1, 1, 1, 6, 6]
        );
    }

    #[test]
    fn color_ram_entries_are_masked_to_the_low_nibble() {
        // ⚠ EXPECTED TO FAIL against the current code (finding #1): the color
        // byte is used unmasked as the pixel value. If your intended contract is
        // "color_ram contains pre-masked nibbles", keep this test but move the
        // guarantee to a debug_assert in tick().
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.ram[0x0400] = 1;
        h.color_ram[0] = 0x21; // low nibble says color 1, high bits are garbage
        h.char_rom[8] = 0xFF;
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);
        assert_eq!(
            &h.vic.framebuffer()[51 * 504 + 128..51 * 504 + 136],
            &[1u8; 8]
        );
    }

    #[test]
    fn bank_1_fetches_screen_and_glyphs_from_ram() {
        // First vic-level test with bank != 0. Screen at CPU $4400, char base
        // $1000 -> CPU $5000: everything is RAM, the ROM overlay must NOT apply.
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.color_ram[0] = 1;
        h.ram[0x4400] = 1;
        h.ram[0x5008] = 0b0001_1000;
        for _ in 0..=50 {
            h.tick_scanline(1);
        }
        for _ in 0..16 {
            h.tick(1);
        }
        h.tick(1);
        assert_eq!(
            &h.vic.framebuffer()[51 * 504 + 128..51 * 504 + 136],
            &[6u8, 6, 6, 1, 1, 6, 6, 6]
        );
    }

    #[test]
    fn bank_2_uses_character_rom_for_glyphs_and_ram_for_the_screen() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 6);
        h.color_ram[0] = 1;
        h.ram[0x8400] = 1; // screen at CPU $8400
        h.char_rom[8] = 0b1000_0001; // glyphs must come from the ROM overlay
        h.ram[0x9008] = 0xFF; // decoy: the RAM behind the overlay
        for _ in 0..=50 {
            h.tick_scanline(2);
        }
        for _ in 0..16 {
            h.tick(2);
        }
        h.tick(2);
        assert_eq!(
            &h.vic.framebuffer()[51 * 504 + 128..51 * 504 + 136],
            &[1u8, 6, 6, 6, 6, 6, 6, 1]
        );
    }

    #[test]
    fn d020_and_d021_writes_are_masked_to_the_low_nibble_when_rendered() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 0xF2); // border: $02 with garbage high bits
        h.vic.write(0x21, 0xD6); // background: $06 with garbage high bits
        h.ram[0x0400] = 1;
        h.color_ram[0] = 1;
        h.char_rom[8] = 0x00; // empty glyph -> background pixels
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);
        let fb = h.vic.framebuffer();
        assert_eq!(fb[51 * 504], 0x02, "border color must be masked to $02");
        assert_eq!(
            fb[51 * 504 + 128],
            0x06,
            "background color must be masked to $06"
        );
    }

    // ---------------------------------------------------------------------
    // 17. Register Readback & IRQ Latch Semantics
    // ---------------------------------------------------------------------

    #[test]
    fn d012_and_d011_bit7_report_the_beam_above_line_255() {
        let mut h = TestHarness::new();
        for _ in 0..100 {
            h.tick_scanline(0);
        }
        assert_eq!(h.vic.read(0x12), 100);
        assert_eq!(h.vic.read(0x11) & 0x80, 0x00);
        for _ in 0..200 {
            h.tick_scanline(0); // now on line 300
        }
        assert_eq!(h.vic.read(0x12), (300 - 256) as u8);
        assert_eq!(h.vic.read(0x11) & 0x80, 0x80);
    }

    #[test]
    fn raster_flag_latches_with_mask_off_and_enabling_the_mask_asserts_irq() {
        // ⚠ Reference behaviour: the pending flag in $D019 is set on a match even
        // when the mask is disabled, and enabling the mask afterwards asserts the
        // IRQ pin immediately.
        let mut h = TestHarness::new();
        h.vic.write(0x12, 100);
        h.vic.write(0x11, h.vic.read(0x11) & !0x80);
        h.vic.write(0x1A, 0x00); // mask off
        for _ in 0..101 {
            h.tick_scanline(0);
        }
        assert!(!h.vic.irq(), "IRQ output must be gated by the mask");
        assert_eq!(
            h.vic.read(0x19) & 0x01,
            0x01,
            "pending flag must be readable via $D019"
        );
        h.vic.write(0x1A, 0x01); // enable the mask late
        assert!(
            h.vic.irq(),
            "enabling the mask with a pending flag must assert IRQ"
        );
        h.vic.write(0x19, 0x01);
        assert!(!h.vic.irq());
    }

    #[test]
    fn raster_irq_fires_again_on_every_frame_after_ack() {
        let mut h = TestHarness::new();
        h.vic.write(0x12, 100);
        h.vic.write(0x11, h.vic.read(0x11) & !0x80);
        h.vic.write(0x1A, 0x01);
        for _ in 0..101 {
            h.tick_scanline(0);
        }
        assert!(h.vic.irq());
        h.vic.write(0x19, 0x01);
        assert!(!h.vic.irq());
        for _ in 0..312 {
            h.tick_scanline(0); // one full frame, back past line 100
        }
        assert!(h.vic.irq(), "the raster compare must fire every frame");
    }

    // ---------------------------------------------------------------------
    // 18. Mid-Scanline Register Writes
    // ---------------------------------------------------------------------

    #[test]
    fn mid_line_border_color_write_takes_effect_from_the_next_cycle() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 0x02);
        for _ in 0..=10 {
            h.tick_scanline(0); // now on line 11 (top border)
        }
        for _ in 0..30 {
            h.tick(0); // cycles 0..=29 rendered with $02
        }
        h.vic.write(0x20, 0x0A); // border color change mid-line
        h.tick(0); // cycle 30 -> pixels 240..=247
        let fb = h.vic.framebuffer();
        for x in 0..240 {
            assert_eq!(fb[11 * 504 + x], 0x02, "pixel {x} precedes the write");
        }
        for x in 240..248 {
            assert_eq!(fb[11 * 504 + x], 0x0A, "pixel {x} follows the write");
        }
    }

    // ---------------------------------------------------------------------
    // 19. Frame-to-Frame Consistency
    // ---------------------------------------------------------------------

    #[test]
    fn video_matrix_counters_reset_between_frames() {
        // ⚠ Distinct content per row (finding #3): if VC/VCBASE don't reset at
        // the frame boundary, the second frame renders shifted/wrapped rows.
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14);
        h.vic.write(0x21, 0);
        for row in 0u16..25 {
            h.ram[0x0400 + (row * 40) as usize] = 1;
            h.color_ram[(row * 40) as usize] = (row % 15) as u8 + 1;
        }
        for rc in 0..8 {
            h.char_rom[8 + rc] = 0xFF;
        }
        let row_sample = |h: &TestHarness| -> Vec<u8> {
            (0..25usize)
                .map(|row| h.vic.framebuffer()[(51 + row * 8) * 504 + 128])
                .collect()
        };
        h.tick_full_pal_frame(0);
        let first = row_sample(&h);
        for (row, &first_item) in first.iter().enumerate().take(25) {
            assert_eq!(first_item, (row % 15) as u8 + 1, "frame 1, row {row}");
        }
        h.tick_full_pal_frame(0);
        assert_eq!(row_sample(&h), first, "rows must not drift between frames");
    }

    #[test]
    fn identical_sequences_produce_identical_framebuffers() {
        let run = || {
            let mut h = TestHarness::new();
            h.vic.write(0x20, 14);
            h.vic.write(0x21, 6);
            h.ram[0x0400] = 1;
            h.color_ram[0] = 1;
            h.char_rom[8] = 0b1010_1010;
            h.tick_full_pal_frame(0);
            h.vic.framebuffer().to_vec()
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn standard_bitmap_renders_pixels_from_video_matrix_nibbles() {
        let mut h = TestHarness::new();

        // 1. Enable Standard Bitmap Mode: BMM=1, MCM=0, ECM=0
        h.vic.write(0x11, h.vic.read(0x11) | 0x20); // BMM = 1
        h.vic.write(0x16, h.vic.read(0x16) & !0x10); // MCM = 0

        // 2. Setup memory pointers ($D018):
        // Video matrix at $0400 (bits 4-7 = 0x01)
        // Bitmap at $2000 (bit 3 = 1) -> $D018 = 0x18
        h.vic.write(0x18, 0x18);

        // 3. Setup Colors for Cell (col 0, row 0):
        // Video Matrix byte at $0400: High nibble = 2 (Red/FG), Low nibble = 7 (Yellow/BG)
        h.ram[0x0400] = 0x27;

        // Set decoy values in Color RAM and $D021 to ensure they are NOT used
        h.color_ram[0] = 0x01; // White
        h.vic.write(0x21, 0x00); // Black
        h.vic.write(0x20, 0x0E); // Border Light Blue

        // 4. Setup Bitmap Data:
        // Top row of cell (col 0, RC 0) is at $2000:
        // 0b10110001 -> FG, BG, FG, FG, BG, BG, BG, FG
        h.ram[0x2000] = 0b10110001;

        // 5. Advance beam to line 51 (first display line)
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        // Advance to cycle 16 (display window start)
        for _ in 0..16 {
            h.tick(0);
        }
        // Render cycle 16 (column 0)
        h.tick(0);

        let fb = h.vic.framebuffer();
        let pixel_start = 51 * 504 + 128;
        let rendered = &fb[pixel_start..pixel_start + 8];

        let expected = [2, 7, 2, 2, 7, 7, 7, 2];
        assert_eq!(
            rendered, expected,
            "Standard bitmap must map bit 1 to VM high nibble and bit 0 to VM low nibble"
        );
    }

    #[test]
    fn standard_bitmap_progresses_through_rc_and_vc() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) | 0x20); // BMM = 1
        h.vic.write(0x18, 0x18); // VM $0400, Bitmap $2000

        h.ram[0x0400] = 0x16; // Column 0: FG=1 (White), BG=6 (Blue)
        h.ram[0x0401] = 0x35; // Column 1: FG=3 (Cyan), BG=5 (Green)

        // Column 0, scanline 0 (RC 0) at $2000
        h.ram[0x2000] = 0xFF; // All FG (White)
        // Column 0, scanline 1 (RC 1) at $2001
        h.ram[0x2001] = 0x00; // All BG (Blue)
        // Column 1, scanline 0 (RC 0) at $2008
        h.ram[0x2008] = 0xAA; // 0b10101010 -> FG, BG alternating

        // Render line 51 (RC = 0)
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // col 0
        h.tick(0); // col 1

        let l51 = 51 * 504;
        assert_eq!(
            &h.vic.framebuffer()[l51 + 128..l51 + 136],
            &[1u8; 8],
            "Line 51 Col 0 must be White"
        );
        assert_eq!(
            &h.vic.framebuffer()[l51 + 136..l51 + 144],
            &[3, 5, 3, 5, 3, 5, 3, 5],
            "Line 51 Col 1 must be alternating Cyan/Green"
        );

        // Finish line 51 and run line 52 up to col 0 (RC = 1)
        for _ in 18..63 {
            h.tick(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // col 0 on line 52

        let fb = h.vic.framebuffer();
        let l52 = 52 * 504;
        assert_eq!(
            &fb[l52 + 128..l52 + 136],
            &[6u8; 8],
            "Line 52 Col 0 must be Blue from address $2001 (RC 1)"
        );
    }

    #[test]
    fn multicolor_bitmap_renders_four_color_sources_with_double_width_pixels() {
        let mut h = TestHarness::new();

        // 1. Enable Multicolor Bitmap Mode: BMM=1, MCM=1
        h.vic.write(0x11, h.vic.read(0x11) | 0x20); // BMM = 1
        h.vic.write(0x16, h.vic.read(0x16) | 0x10); // MCM = 1
        h.vic.write(0x18, 0x18); // VM $0400, Bitmap $2000

        // 2. Setup the four color sources:
        // 00 -> $D021
        h.vic.write(0x21, 0x00); // 0 (Black)
        // 01 -> VM high nibble; 10 -> VM low nibble
        h.ram[0x0400] = 0x25; // 01 = 2 (Red), 10 = 5 (Green)
        // 11 -> Color RAM
        h.color_ram[0] = 0x07; // 11 = 7 (Yellow)

        // 3. Setup Bitmap byte at $2000:
        // Bit pairs: [00, 01, 10, 11] -> 0b00_01_10_11 = 0x1B
        h.ram[0x2000] = 0b00_01_10_11;

        // 4. Advance beam to line 51, cycle 16
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // render column 0

        let fb = h.vic.framebuffer();
        let pixel_start = 51 * 504 + 128;
        let rendered = &fb[pixel_start..pixel_start + 8];

        // Each bit-pair produces 2 adjacent pixels:
        // pair 0 (00) -> [0, 0]
        // pair 1 (01) -> [2, 2]
        // pair 2 (10) -> [5, 5]
        // pair 3 (11) -> [7, 7]
        let expected = [0, 0, 2, 2, 5, 5, 7, 7];
        assert_eq!(
            rendered, expected,
            "Multicolor bitmap must expand bit-pairs into double-width pixels using all 4 color sources"
        );
    }

    #[test]
    fn multicolor_bitmap_masks_color_ram_to_low_nibble() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) | 0x20); // BMM = 1
        h.vic.write(0x16, h.vic.read(0x16) | 0x10); // MCM = 1
        h.vic.write(0x18, 0x18);

        h.ram[0x0400] = 0x00;
        // High bits in Color RAM must be ignored:
        h.color_ram[0] = 0xF3; // Color 3 (Cyan) with noisy upper nibble
        h.ram[0x2000] = 0b11_11_11_11; // All pair '11'

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);

        let fb = h.vic.framebuffer();
        let rendered = &fb[51 * 504 + 128..51 * 504 + 136];
        assert_eq!(rendered, &[3u8; 8], "Color RAM high nibble must be masked");
    }

    #[test]
    fn bank_0_bitmap_at_0000_reads_char_rom_for_row_groups_in_overlay() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) | 0x20); // BMM = 1
        h.vic.write(0x16, h.vic.read(0x16) & !0x10); // MCM = 0
        h.vic.write(0x18, 0x10); // VM $0400, Bitmap $0000

        // Row group 12 (VC = 512, row line 0) is at offset: 512 * 8 = $1000.
        // In Bank 0, $1000 is inside Character ROM overlay!
        h.char_rom[0x0000] = 0b10101010; // ROM overlay content at offset 0
        h.ram[0x1000] = 0xFF; // Decoy in RAM behind ROM overlay

        // Video matrix byte for VC 512:
        h.ram[0x0400 + 512] = 0x27; // FG=2, BG=7

        // Row 12 starts at line: 51 + (12 * 8) = line 147
        for _ in 0..147 {
            h.tick_scanline(0);
        }
        // Advance to column 32 (VC = 40 * 12 + 32 = 512): cycle 16 + 32 = cycle 48
        for _ in 0..48 {
            h.tick(0);
        }
        h.tick(0); // display column 32

        let fb = h.vic.framebuffer();
        let pixel_start = 147 * 504 + 48 * 8;
        let rendered = &fb[pixel_start..pixel_start + 8];

        assert_eq!(
            rendered,
            &[2, 7, 2, 7, 2, 7, 2, 7],
            "Bitmap at $0000 in Bank 0 must read from Character ROM at $1000..$1FFF"
        );
    }

    #[test]
    fn bank_1_bitmap_at_0000_reads_ram_at_5000_without_overlay() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) | 0x20); // BMM = 1
        h.vic.write(0x18, 0x10); // VM $0400 (Bank 1: $4400), Bitmap $0000 (Bank 1: $4000)

        // In Bank 1, VIC offset $1000 is physical RAM $5000 (no ROM overlay!)
        h.ram[0x5000] = 0b11110000;
        h.char_rom[0x0000] = 0xAA; // Decoy in Character ROM
        h.ram[0x4400 + 512] = 0x36; // FG=3, BG=6

        // Line 147, column 32 (VC = 512)
        for _ in 0..147 {
            h.tick_scanline(1);
        }
        for _ in 0..48 {
            h.tick(1);
        }
        h.tick(1);

        let fb = h.vic.framebuffer();
        let pixel_start = 147 * 504 + 48 * 8;
        let rendered = &fb[pixel_start..pixel_start + 8];

        assert_eq!(
            rendered,
            &[3, 3, 3, 3, 6, 6, 6, 6],
            "Bank 1 must read physical RAM at $5000 without Character ROM interference"
        );
    }

    #[test]
    fn switching_between_text_and_bitmap_mid_frame() {
        let mut h = TestHarness::new();
        h.vic.write(0x18, 0x18); // VM $0400, Charset $2000 / Bitmap $2000
        h.vic.write(0x21, 6); // BG Blue

        // Setup both Text and Bitmap data at cell (0, 0):
        h.ram[0x0400] = 0x01; // Text mode: Screen code 1. Bitmap mode: FG=0, BG=1.
        h.color_ram[0] = 2; // Text mode: Red foreground

        // In Text mode, Screen code 1 at char_base $2000 is at $2008
        h.ram[0x2008] = 0b11110000;
        // In Bitmap mode, cell (0, 0) row 0 is at $2000
        h.ram[0x2000] = 0b00001111;

        // Line 51: Text Mode (BMM = 0)
        h.vic.write(0x11, h.vic.read(0x11) & !0x20);
        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // col 0 text mode

        let fb = h.vic.framebuffer();
        let l51 = 51 * 504 + 128;
        assert_eq!(
            &fb[l51..l51 + 8],
            &[2, 2, 2, 2, 6, 6, 6, 6],
            "Line 51 must render text mode glyph"
        );

        // Switch to Standard Bitmap Mode during line 51:
        h.vic.write(0x11, h.vic.read(0x11) | 0x20);

        // Advance to line 52 (RC = 1). Bitmap address is $2001.
        h.ram[0x2001] = 0b11001100;
        for _ in 17..63 {
            h.tick(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // col 0 bitmap mode

        let fb = h.vic.framebuffer();
        let l52 = 52 * 504 + 128;
        // VM byte $0400 is 0x01: FG=0, BG=1
        assert_eq!(
            &fb[l52..l52 + 8],
            &[0, 0, 1, 1, 0, 0, 1, 1],
            "Line 52 must render bitmap mode pixels following dynamic mode switch"
        );
    }

    #[test]
    fn csel0_38_column_window_clips_bitmap_mode() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14); // Border Light Blue
        h.vic.write(0x11, h.vic.read(0x11) | 0x20); // BMM = 1
        h.vic.write(0x16, 0x00); // CSEL=0: 38 columns
        h.vic.write(0x18, 0x18);

        h.ram[0x0400] = 0x12; // col 0: FG=1, BG=2
        h.ram[0x0401] = 0x34; // col 1: FG=3, BG=4
        h.ram[0x2000] = 0xFF;
        h.ram[0x2008] = 0xFF;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // Cycle 16: must be border in 38-column mode!
        h.tick(0); // Cycle 17: Column 1 displayed

        let fb = h.vic.framebuffer();
        let l51 = 51 * 504;
        for x in 128..136 {
            assert_eq!(
                fb[l51 + x],
                14,
                "Cycle 16 (Col 0) must be clipped to border color in 38-column bitmap mode"
            );
        }
        assert_eq!(
            &fb[l51 + 136..l51 + 144],
            &[3u8; 8],
            "Cycle 17 (Col 1) must display bitmap graphics"
        );
    }

    #[test]
    fn bad_line_ba_bus_stealing_occurs_in_bitmap_mode() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, (h.vic.read(0x11) | 0x20) & !0x07); // BMM = 1, YSCROLL = 0

        // Line 0x30 is a Bad Line
        for _ in 0..0x30 {
            h.tick_scanline(0);
        }
        for _ in 0..12 {
            h.tick(0);
            assert!(h.vic.ba());
        }
        h.tick(0);
        assert!(!h.vic.ba(), "BA must drop at cycle 12 in bitmap mode");

        for _ in 13..=54 {
            h.tick(0);
            assert!(!h.vic.ba());
        }
        h.tick(0);
        assert!(h.vic.ba(), "BA must return high at cycle 55 in bitmap mode");
    }

    // =========================================================================
    // MULTICOLOR TEXT MODE (ECM=0, BMM=0, MCM=1)
    // =========================================================================

    #[test]
    fn multicolor_text_renders_standard_glyph_when_color_ram_bit3_is_zero() {
        let mut h = TestHarness::new();
        // Enable Multicolor Text Mode: BMM=0, MCM=1, ECM=0
        h.vic.write(0x11, h.vic.read(0x11) & !0x60);
        h.vic.write(0x16, h.vic.read(0x16) | 0x10);

        h.vic.write(0x21, 6); // Background 0 = Dark Blue (6)
        h.color_ram[0] = 0x02; // Bit 3 is 0 -> Standard character! Color = Red (2)
        h.ram[0x0400] = 1; // Screen code 1
        h.char_rom[8] = 0b10101010;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // display column 0

        let fb = h.vic.framebuffer();
        let rendered = &fb[51 * 504 + 128..51 * 504 + 136];
        assert_eq!(
            rendered,
            &[2, 6, 2, 6, 2, 6, 2, 6],
            "Multicolor text with Color RAM bit 3 = 0 must render as standard 8-pixel character"
        );
    }

    #[test]
    fn multicolor_text_renders_multicolor_glyph_when_color_ram_bit3_is_one() {
        let mut h = TestHarness::new();
        // Enable Multicolor Text Mode: BMM=0, MCM=1, ECM=0
        h.vic.write(0x11, h.vic.read(0x11) & !0x60);
        h.vic.write(0x16, h.vic.read(0x16) | 0x10);

        // Setup the 4 color sources:
        h.vic.write(0x21, 0); // 00 -> Background 0 = Black (0)
        h.vic.write(0x22, 2); // 01 -> Background 1 = Red (2)
        h.vic.write(0x23, 5); // 10 -> Background 2 = Green (5)
        // Bit 3 is 1 -> Multicolor! Bits 0..2 = 3 (Cyan) -> 11
        h.color_ram[0] = 0x0B;

        h.ram[0x0400] = 1;
        // 4 bit pairs: 00, 01, 10, 11
        h.char_rom[8] = 0b00_01_10_11;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);

        let fb = h.vic.framebuffer();
        let rendered = &fb[51 * 504 + 128..51 * 504 + 136];
        let expected = [0, 0, 2, 2, 5, 5, 3, 3];
        assert_eq!(
            rendered, expected,
            "Multicolor text must expand bit pairs into double-width pixels using BG0..BG2 and Color RAM bits 0..2"
        );
    }

    #[test]
    fn multicolor_text_foreground_color_masks_bit_3() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) & !0x60);
        h.vic.write(0x16, h.vic.read(0x16) | 0x10);

        // Color RAM has 0x0E (bit 3 = 1 -> multicolor; bits 0..2 = 6, Dark Blue)
        // If bit 3 was not masked, color would be 14 (Light Blue) instead of 6
        h.color_ram[0] = 0x0E;
        h.ram[0x0400] = 1;
        h.char_rom[8] = 0b11_11_11_11; // All pair '11'

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);

        let fb = h.vic.framebuffer();
        let rendered = &fb[51 * 504 + 128..51 * 504 + 136];
        assert_eq!(
            rendered, &[6u8; 8],
            "Multicolor text pair 11 must use Color RAM bits 0..2 only"
        );
    }

    #[test]
    fn multicolor_text_adjacent_standard_and_multicolor_characters() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) & !0x60);
        h.vic.write(0x16, h.vic.read(0x16) | 0x10);

        h.vic.write(0x21, 0); // BG 0 = Black
        h.vic.write(0x22, 2); // BG 1 = Red
        h.vic.write(0x23, 5); // BG 2 = Green

        // Column 0: Standard character (bit 3 = 0, color = Yellow 7)
        h.color_ram[0] = 0x07;
        h.ram[0x0400] = 1;
        h.char_rom[8] = 0b11110000;

        // Column 1: Multicolor character (bit 3 = 1, FG = Cyan 3)
        h.color_ram[1] = 0x0B;
        h.ram[0x0401] = 2;
        h.char_rom[16] = 0b01_10_11_00;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // col 0
        h.tick(0); // col 1

        let fb = h.vic.framebuffer();
        let line = 51 * 504;
        assert_eq!(
            &fb[line + 128..line + 136],
            &[7, 7, 7, 7, 0, 0, 0, 0],
            "Col 0 must render as standard character"
        );
        assert_eq!(
            &fb[line + 136..line + 144],
            &[2, 2, 5, 5, 3, 3, 0, 0],
            "Col 1 must render as multicolor character"
        );
    }

    // =========================================================================
    // EXTENDED COLOR MODE TEXT (ECM=1, BMM=0, MCM=0)
    // =========================================================================

    #[test]
    fn ecm_text_selects_background_color_via_screen_code_bits_6_and_7() {
        let mut h = TestHarness::new();
        // Enable ECM Text Mode: ECM=1, BMM=0, MCM=0
        h.vic.write(0x11, (h.vic.read(0x11) | 0x40) & !0x20);
        h.vic.write(0x16, h.vic.read(0x16) & !0x10);

        // Background color registers 0..3:
        h.vic.write(0x21, 0); // 00 -> Black
        h.vic.write(0x22, 2); // 01 -> Red
        h.vic.write(0x23, 5); // 10 -> Green
        h.vic.write(0x24, 7); // 11 -> Yellow

        // All 4 columns use White foreground
        for col in 0..4 {
            h.color_ram[col] = 1;
        }

        // Screen codes:
        // Col 0: %00_000000 -> BG 0 (0)
        // Col 1: %01_000000 -> BG 1 (2)
        // Col 2: %10_000000 -> BG 2 (5)
        // Col 3: %11_000000 -> BG 3 (7)
        h.ram[0x0400] = 0;
        h.ram[0x0401] = 64;
        h.ram[0x0402] = 128;
        h.ram[0x0403] = 192;

        // All 4 cells display character 0: left 4 pixels FG, right 4 pixels BG
        h.char_rom[0] = 0b11110000;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        for _ in 0..4 {
            h.tick(0); // render cols 0..3
        }

        let fb = h.vic.framebuffer();
        let line = 51 * 504;
        assert_eq!(
            &fb[line + 128..line + 136],
            &[1, 1, 1, 1, 0, 0, 0, 0],
            "Col 0 must use BG0 (Black)"
        );
        assert_eq!(
            &fb[line + 136..line + 144],
            &[1, 1, 1, 1, 2, 2, 2, 2],
            "Col 1 must use BG1 (Red)"
        );
        assert_eq!(
            &fb[line + 144..line + 152],
            &[1, 1, 1, 1, 5, 5, 5, 5],
            "Col 2 must use BG2 (Green)"
        );
        assert_eq!(
            &fb[line + 152..line + 160],
            &[1, 1, 1, 1, 7, 7, 7, 7],
            "Col 3 must use BG3 (Yellow)"
        );
    }

    #[test]
    fn ecm_text_restricts_character_set_to_64_characters() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, (h.vic.read(0x11) | 0x40) & !0x20);
        h.vic.write(0x16, h.vic.read(0x16) & !0x10);

        h.vic.write(0x21, 0); // BG 0 = Black
        h.vic.write(0x22, 2); // BG 1 = Red
        h.color_ram[0] = 1; // FG = White

        // Screen code 65 (%01_000001):
        // Bits 6-7 select BG 1 (Red).
        // Bits 0-5 select character 1 ('A')!
        h.ram[0x0400] = 65;

        // Character 1 glyph:
        h.char_rom[8] = 0b10101010;
        // Character 65 in ROM (at 65 * 8 = 520) contains decoy data:
        h.char_rom[520] = 0xFF;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);

        let fb = h.vic.framebuffer();
        let rendered = &fb[51 * 504 + 128..51 * 504 + 136];
        assert_eq!(
            rendered,
            &[1, 2, 1, 2, 1, 2, 1, 2],
            "ECM screen code 65 must wrap to character 1 and use BG 1"
        );
    }

    #[test]
    fn ecm_text_uses_full_4_bit_color_ram_for_foreground() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, (h.vic.read(0x11) | 0x40) & !0x20);
        h.vic.write(0x16, h.vic.read(0x16) & !0x10);

        h.vic.write(0x21, 0);
        // Foreground color = Light Blue (14). Bit 3 is 1; in ECM, all 16 colors are legal!
        h.color_ram[0] = 14;
        h.ram[0x0400] = 0;
        h.char_rom[0] = 0xFF;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);

        let fb = h.vic.framebuffer();
        assert_eq!(
            &fb[51 * 504 + 128..51 * 504 + 136],
            &[14u8; 8],
            "ECM text allows all 16 colors for foreground"
        );
    }

    // =========================================================================
    // INVALID DISPLAY MODES (ECM + BMM or ECM + MCM)
    // =========================================================================

    #[test]
    fn invalid_bitmap_mode_ecm_with_bmm_renders_black_pixels() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 2); // Border = Red
        // Enable ECM + BMM (Invalid Bitmap mode)
        h.vic.write(0x11, h.vic.read(0x11) | 0x60); // BMM=1, ECM=1
        h.vic.write(0x16, h.vic.read(0x16) & !0x10); // MCM=0

        h.ram[0x0400] = 0xFF; // Video matrix
        h.color_ram[0] = 0x01;
        h.ram[0x2000] = 0xFF;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // display column 0

        let fb = h.vic.framebuffer();
        let line = 51 * 504;
        assert_eq!(
            &fb[line + 128..line + 136],
            &[0u8; 8],
            "Invalid mode ECM+BMM must display black pixels (color 0)"
        );
        // Border must remain unaffected
        assert_eq!(fb[line], 2, "Border must remain normal color");
    }

    #[test]
    fn invalid_text_mode_ecm_with_mcm_renders_black_pixels() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 5); // Border = Green
        // Enable ECM + MCM with BMM=0 (Invalid Text mode)
        h.vic.write(0x11, (h.vic.read(0x11) | 0x40) & !0x20); // ECM=1, BMM=0
        h.vic.write(0x16, h.vic.read(0x16) | 0x10); // MCM=1

        h.ram[0x0400] = 1;
        h.color_ram[0] = 1;
        h.char_rom[8] = 0xFF;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0);

        let fb = h.vic.framebuffer();
        let line = 51 * 504;
        assert_eq!(
            &fb[line + 128..line + 136],
            &[0u8; 8],
            "Invalid mode ECM+MCM must display black pixels (color 0)"
        );
        assert_eq!(fb[line], 5, "Border must remain normal color");
    }

    // =========================================================================
    // HORIZONTAL FINE SCROLLING (XSCROLL)
    // =========================================================================

    #[test]
    fn xscroll_shifts_graphics_to_the_right_by_x_pixels() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14); // Border Light Blue
        h.vic.write(0x21, 6); // Background Dark Blue
        h.color_ram[0] = 1; // White
        h.ram[0x0400] = 1; // Screen code 1
        h.char_rom[8] = 0b10000000; // First pixel is set

        // Set XSCROLL = 3 (bits 0-2 of $D016)
        h.vic.write(0x16, 0x08 | 3); // CSEL=1, XSCROLL=3

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // display column 0 (cycle 16)

        let fb = h.vic.framebuffer();
        let l51 = 51 * 504;

        // Pixels 128..130 must be Background (6) due to XSCROLL shift
        assert_eq!(
            &fb[l51 + 128..l51 + 131],
            &[6, 6, 6],
            "Pixels before shifted column must be background color"
        );
        // Pixel 131 (128 + 3) must be the first pixel of the glyph (White = 1)
        assert_eq!(
            fb[l51 + 131],
            1,
            "Shifted glyph pixel 0 must appear at 128 + XSCROLL"
        );
        // Pixels 132..136 are the remaining background pixels of the glyph
        assert_eq!(
            &fb[l51 + 132..l51 + 136],
            &[6, 6, 6, 6],
            "Remaining glyph pixels must follow consecutively"
        );
    }

    #[test]
    fn xscroll_shifts_all_values_0_through_7_correctly() {
        for shift in 0..=7u8 {
            let mut h = TestHarness::new();
            h.vic.write(0x21, 0); // Background Black
            h.color_ram[0] = 7; // Yellow
            h.ram[0x0400] = 1;
            h.char_rom[8] = 0b10000000; // Only bit 7 is set

            h.vic.write(0x16, 0x08 | shift); // CSEL=1, XSCROLL=shift

            for _ in 0..=50 {
                h.tick_scanline(0);
            }
            for _ in 0..16 {
                h.tick(0);
            }
            h.tick(0); // cycle 16

            let fb = h.vic.framebuffer();
            let l51 = 51 * 504;

            // Pixels 128 .. 128 + shift must be Background
            for px in 0..shift as usize {
                assert_eq!(
                    fb[l51 + 128 + px],
                    0,
                    "Shift={}: pixel {} must be background",
                    shift,
                    128 + px
                );
            }
            // Pixel 128 + shift must be Yellow (7)
            assert_eq!(
                fb[l51 + 128 + shift as usize],
                7,
                "Shift={}: first glyph pixel must land at 128 + shift",
                shift
            );
        }
    }

    #[test]
    fn xscroll_spills_adjacent_columns_contiguously_across_cycle_boundaries() {
        let mut h = TestHarness::new();
        h.vic.write(0x21, 0); // Background Black (0)
        h.color_ram[0] = 1; // Col 0 = White (1)
        h.color_ram[1] = 2; // Col 1 = Red (2)

        h.ram[0x0400] = 1;
        h.ram[0x0401] = 2;

        // Solid characters
        h.char_rom[8] = 0xFF; // Col 0: 8 White pixels
        h.char_rom[16] = 0xFF; // Col 1: 8 Red pixels

        // XSCROLL = 5
        h.vic.write(0x16, 0x08 | 5);

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // cycle 16 (Col 0)
        h.tick(0); // cycle 17 (Col 1)

        let fb = h.vic.framebuffer();
        let l51 = 51 * 504;

        // 128..133: 5 pixels of background
        assert_eq!(&fb[l51 + 128..l51 + 133], &[0u8; 5]);

        // 133..141: 8 White pixels of Col 0 (spans 133..135 of cycle 16 and 136..140 of cycle 17)
        assert_eq!(
            &fb[l51 + 133..l51 + 141],
            &[1u8; 8],
            "Col 0 must span across the cycle boundary without interruption"
        );

        // 141..149: 8 Red pixels of Col 1 (spans 141..143 of cycle 17 and 144..148 of cycle 18)
        assert_eq!(
            &fb[l51 + 141..l51 + 149],
            &[2u8; 8],
            "Col 1 must immediately follow Col 0 with no gaps"
        );
    }

    #[test]
    fn xscroll_in_38_column_mode_clips_column_0_behind_left_border() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14); // Border Light Blue (14)
        h.vic.write(0x21, 6); // Background Dark Blue (6)

        h.color_ram[0] = 1; // Col 0 = White (1)
        h.ram[0x0400] = 1;
        h.char_rom[8] = 0xFF; // Solid 8 pixels White

        // 38-column mode (CSEL=0) with XSCROLL = 4
        h.vic.write(0x16, 4);

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // cycle 16 (Left border in 38-col mode)
        h.tick(0); // cycle 17 (First visible column)

        let fb = h.vic.framebuffer();
        let l51 = 51 * 504;

        // Left border in 38-col mode extends through cycle 16 (pixels 128..=135)
        for x in 128..136 {
            assert_eq!(
                fb[l51 + x],
                14,
                "Pixel {x} must be border color in 38-column mode"
            );
        }

        // Col 0 starts at 128 + 4 = 132.
        // Pixels 132..135 were hidden behind the border.
        // The remaining 4 pixels (136..139) emerge from behind the border as White (1)!
        assert_eq!(
            &fb[l51 + 136..l51 + 140],
            &[1, 1, 1, 1],
            "The shifted tail of Column 0 must emerge from behind the 38-column left border"
        );
    }

    #[test]
    fn xscroll_right_edge_is_clipped_by_border_in_40_column_mode() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14); // Border Light Blue (14)
        h.vic.write(0x21, 0); // Background Black (0)

        h.color_ram[39] = 2; // Col 39 = Red (2)
        h.ram[0x0400 + 39] = 1;
        h.char_rom[8] = 0xFF; // Solid Red

        // XSCROLL = 4 in 40-column mode (CSEL=1)
        h.vic.write(0x16, 0x08 | 4);

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        // Run cycles 0 through 56
        for _ in 0..=56 {
            h.tick(0);
        }

        let fb = h.vic.framebuffer();
        let l51 = 51 * 504;

        // Col 39 starts at 440 + 4 = 444.
        // Pixels 444..447 are visible Red (2)
        assert_eq!(
            &fb[l51 + 444..l51 + 448],
            &[2, 2, 2, 2],
            "First 4 pixels of Col 39 must be visible before right border"
        );

        // Pixels 448..455 are cycle 56 (Right border in 40-column mode)
        // Col 39's remaining 4 pixels (448..451) must be overwritten by the border!
        for x in 448..456 {
            assert_eq!(fb[l51 + x], 14, "Pixel {x} must be clipped to border color");
        }
    }

    #[test]
    fn xscroll_works_identically_in_standard_bitmap_mode() {
        let mut h = TestHarness::new();
        h.vic.write(0x11, h.vic.read(0x11) | 0x20); // BMM = 1
        h.vic.write(0x18, 0x18); // Bitmap at $2000
        h.vic.write(0x16, 0x08 | 3); // CSEL=1, XSCROLL=3
        h.vic.write(0x21, 0);

        h.ram[0x0400] = 0x27; // FG=2 (Red), BG=7 (Yellow)
        h.ram[0x2000] = 0b10000000;

        for _ in 0..=50 {
            h.tick_scanline(0);
        }
        for _ in 0..16 {
            h.tick(0);
        }
        h.tick(0); // cycle 16

        let fb = h.vic.framebuffer();
        let l51 = 51 * 504;

        // Pixels 128..130 are Background 0 ($D021 = 0)
        assert_eq!(&fb[l51 + 128..l51 + 131], &[0, 0, 0]);
        // Pixel 131 is shifted FG (Red = 2)
        assert_eq!(fb[l51 + 131], 2);
        // Pixels 132..136 are cell BG (Yellow = 7)
        assert_eq!(&fb[l51 + 132..l51 + 136], &[7, 7, 7, 7]);
    }

    // =========================================================================
    // STAGE 2: VIC-II SPRITE INTEGRATION TESTS
    // =========================================================================

    #[test]
    fn sprite_renders_hires_at_exact_screen_coordinates_24_50() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14); // Border = Light Blue
        h.vic.write(0x21, 6); // Background = Blue

        // Sprite 0 pointer at $07F8 = 13 -> data at 13 * 64 = $0340.
        h.ram[0x07F8] = 13;
        for row in 0..21usize {
            h.ram[0x0340 + row * 3] = 0xFF;
            h.ram[0x0340 + row * 3 + 1] = 0xFF;
            h.ram[0x0340 + row * 3 + 2] = 0xFF;
        }

        h.vic.write(0x00, 24); // Sprite 0 X = 24 (exact left edge of display -> fb_x = 128)
        h.vic.write(0x01, 50); // Sprite 0 Y = 50 (displays on lines 51..=71)
        h.vic.write(0x27, 1); // Sprite 0 color = White (1)
        h.vic.write(0x15, 0x01); // Enable Sprite 0

        for _ in 0..75 {
            h.tick_scanline(0);
        }

        let fb = h.vic.framebuffer();
        // Line 50 is border (14), not sprite.
        assert_eq!(fb[50 * 504 + 128], 14);
        // Lines 51..=71: fb_x 128..152 are White (1), fb_x 152 is Background (6).
        for line in 51..=71usize {
            assert_eq!(fb[line * 504 + 127], 14, "line {line} left border");
            assert!(
                fb[line * 504 + 128..line * 504 + 152]
                    .iter()
                    .all(|&c| c == 1),
                "line {line} must show 24px White sprite"
            );
            assert_eq!(
                fb[line * 504 + 152],
                6,
                "line {line} past sprite right edge"
            );
        }
        // Line 72: sprite finished -> back to Background (6).
        assert_eq!(fb[72 * 504 + 128], 6);
    }

    #[test]
    fn sprite_uses_video_matrix_pointer_and_vic_bank_with_char_rom_overlay() {
        let mut h = TestHarness::new();
        h.vic.write(0x21, 0); // Background = Black

        // Case 1: VIC Bank 1 ($4000..$7FFF), video matrix at $0400 -> physical $4400.
        // Sprite 2 pointer at $4400 + $03F8 + 2 = $47FA -> pointer 10 -> physical $4000 + 640 = $4280.
        h.ram[0x47FA] = 10;
        h.ram[0x4280] = 0b1000_0000;
        h.vic.write(0x04, 24); // Sprite 2 X = 24
        h.vic.write(0x05, 50); // Sprite 2 Y = 50
        h.vic.write(0x29, 7); // Sprite 2 color = Yellow (7)
        h.vic.write(0x15, 1 << 2);

        for _ in 0..55 {
            h.tick_scanline(1);
        }
        assert_eq!(h.vic.framebuffer()[51 * 504 + 128], 7);
        assert_eq!(h.vic.framebuffer()[51 * 504 + 129], 0);

        // Case 2: VIC Bank 0, pointer 64 ($1000) hits Character ROM overlay at char_rom[0]!
        let mut h2 = TestHarness::new();
        h2.vic.write(0x21, 0);
        h2.ram[0x07F8] = 64; // 64 * 64 = $1000 -> CharacterRom(0) in Bank 0
        h2.char_rom[0] = 0b1100_0000;
        h2.ram[0x1000] = 0x00; // RAM underneath is empty
        h2.vic.write(0x00, 24);
        h2.vic.write(0x01, 50);
        h2.vic.write(0x27, 5); // Green
        h2.vic.write(0x15, 0x01);

        for _ in 0..55 {
            h2.tick_scanline(0);
        }
        assert_eq!(
            &h2.vic.framebuffer()[51 * 504 + 128..51 * 504 + 131],
            &[5, 5, 0]
        );
    }

    #[test]
    fn sprite_to_sprite_priority_lower_index_wins() {
        let mut h = TestHarness::new();
        h.vic.write(0x21, 0);

        // Sprite 0: bit 0 set (1000_0000), Color White (1).
        // Sprite 3: bits 0..1 set (1100_0000), Color Red (2).
        h.ram[0x07F8] = 13;
        h.ram[0x0340] = 0b1000_0000;
        h.ram[0x07FB] = 14;
        h.ram[0x0380] = 0b1100_0000;

        h.vic.write(0x00, 24);
        h.vic.write(0x01, 50);
        h.vic.write(0x27, 1);

        h.vic.write(0x06, 24);
        h.vic.write(0x07, 50);
        h.vic.write(0x2A, 2);

        h.vic.write(0x15, (1 << 0) | (1 << 3));

        for _ in 0..55 {
            h.tick_scanline(0);
        }

        let fb = h.vic.framebuffer();
        // Pixel 0: both opaque -> Sprite 0 (White=1) wins over Sprite 3 (Red=2).
        assert_eq!(fb[51 * 504 + 128], 1);
        // Pixel 1: Sprite 0 transparent, Sprite 3 opaque -> Red (2) shows through.
        assert_eq!(fb[51 * 504 + 129], 2);
        // Pixel 2: both transparent -> Background (0).
        assert_eq!(fb[51 * 504 + 130], 0);
    }

    #[test]
    fn sprite_in_front_of_and_behind_background_priority_d01b() {
        let mut h = TestHarness::new();
        h.vic.write(0x21, 0); // Background = Black (0)

        // Character at col 0: 1010_0000 in Green (5) -> px 0, 2 are FG; px 1, 3 are BG.
        h.ram[0x0400] = 1;
        h.color_ram[0] = 5;
        h.char_rom[8] = 0b1010_0000;

        // Sprite 0 (in front of bg, $D01B bit 0 = 0): solid White (1) at X=24.
        // Sprite 1 (behind bg, $D01B bit 1 = 1): solid Red (2) at X=24.
        h.ram[0x07F8] = 13;
        h.ram[0x0340] = 0xFF;
        h.ram[0x07F9] = 14;
        h.ram[0x0380] = 0xFF;

        // First test Sprite 0 in front of FG.
        h.vic.write(0x00, 24);
        h.vic.write(0x01, 50);
        h.vic.write(0x27, 1);
        h.vic.write(0x1B, 0x00);
        h.vic.write(0x15, 0x01);

        for _ in 0..55 {
            h.tick_scanline(0);
        }
        assert_eq!(
            &h.vic.framebuffer()[51 * 504 + 128..51 * 504 + 132],
            &[1, 1, 1, 1]
        );

        // Now test Sprite 1 BEHIND foreground ($D01B bit 1 = 1).
        let mut h2 = TestHarness::new();
        h2.vic.write(0x21, 0);
        h2.ram[0x0400] = 1;
        h2.color_ram[0] = 5;
        h2.char_rom[8] = 0b1010_0000;
        h2.ram[0x07F9] = 14;
        h2.ram[0x0380] = 0xFF;
        h2.vic.write(0x02, 24);
        h2.vic.write(0x03, 50);
        h2.vic.write(0x28, 2);
        h2.vic.write(0x1B, 1 << 1);
        h2.vic.write(0x15, 1 << 1);

        for _ in 0..55 {
            h2.tick_scanline(0);
        }
        // px 0 & 2 are FG Green (5) covering Sprite 1; px 1 & 3 are BG so Sprite 1 Red (2) shows!
        assert_eq!(
            &h2.vic.framebuffer()[51 * 504 + 128..51 * 504 + 132],
            &[5, 2, 5, 2]
        );
    }

    #[test]
    fn sprite_multicolor_bg_priority_treats_01_as_background_and_10_11_as_foreground() {
        let mut h = TestHarness::new();
        h.vic.write(0x16, 0x18); // MCM = 1, CSEL = 1
        h.vic.write(0x21, 0); // BG0 = 0
        h.vic.write(0x22, 3); // BG1 (01) = Cyan (3) — counts as BACKGROUND!
        h.vic.write(0x23, 4); // BG2 (10) = Purple (4) — counts as FOREGROUND!

        // Col 0 multicolor char (color bit 3 set -> 0x08 | 7 = Yellow (7) for pair 11).
        h.ram[0x0400] = 1;
        h.color_ram[0] = 0x08 | 7;
        h.char_rom[8] = 0b00_01_10_11;

        // Sprite 0 behind background ($D01B = 1), solid White (1) at X=24.
        h.ram[0x07F8] = 13;
        h.ram[0x0340] = 0xFF;
        h.vic.write(0x00, 24);
        h.vic.write(0x01, 50);
        h.vic.write(0x27, 1);
        h.vic.write(0x1B, 0x01);
        h.vic.write(0x15, 0x01);

        for _ in 0..55 {
            h.tick_scanline(0);
        }

        let fb = h.vic.framebuffer();
        // 00 (px 0..1) and 01 (px 2..3) are background -> Sprite 0 White (1) wins!
        // 10 (px 4..5) is foreground Purple (4), 11 (px 6..7) is foreground Yellow (7) -> cover Sprite 0!
        assert_eq!(
            &fb[51 * 504 + 128..51 * 504 + 136],
            &[1, 1, 1, 1, 4, 4, 7, 7]
        );
    }

    #[test]
    fn sprite_is_clipped_by_left_border_when_straddling_x_24() {
        let mut h = TestHarness::new();
        h.vic.write(0x20, 14); // Border = Light Blue (14)
        h.vic.write(0x21, 0);

        h.ram[0x07F8] = 13;
        h.ram[0x0340] = 0xFF;
        h.ram[0x0341] = 0xFF;
        h.ram[0x0342] = 0xFF;

        // X = 16 -> first 8px (vic_x 16..24, fb_x 120..128) are under left border;
        // remaining 16px (vic_x 24..40, fb_x 128..144) are visible in display!
        h.vic.write(0x00, 16);
        h.vic.write(0x01, 50);
        h.vic.write(0x27, 1);
        h.vic.write(0x15, 0x01);

        for _ in 0..55 {
            h.tick_scanline(0);
        }

        let fb = h.vic.framebuffer();
        assert!(fb[51 * 504 + 120..51 * 504 + 128].iter().all(|&c| c == 14));
        assert!(fb[51 * 504 + 128..51 * 504 + 144].iter().all(|&c| c == 1));
        assert_eq!(fb[51 * 504 + 144], 0);
    }

    #[test]
    fn sprite_x_above_255_uses_d010_msb() {
        let mut h = TestHarness::new();
        h.vic.write(0x21, 0);

        h.ram[0x07F8] = 13;
        h.ram[0x0340] = 0b1000_0000;

        // X = 300 = 256 + 44 -> fb_x = 300 + 104 = 404.
        h.vic.write(0x00, 44);
        h.vic.write(0x10, 0x01);
        h.vic.write(0x01, 50);
        h.vic.write(0x27, 7);
        h.vic.write(0x15, 0x01);

        for _ in 0..55 {
            h.tick_scanline(0);
        }

        let fb = h.vic.framebuffer();
        assert_eq!(fb[51 * 504 + 403], 0);
        assert_eq!(fb[51 * 504 + 404], 7);
        assert_eq!(fb[51 * 504 + 405], 0);
    }

    #[test]
    fn sprite_sprite_collision_latches_d01e_triggers_irq_and_clears_on_read() {
        let mut h = TestHarness::new();
        h.vic.write(0x1A, 1 << 2); // Enable Sprite-Sprite collision IRQ ($D01A bit 2)

        // Sprite 0: bit 0 set (1000_0000); Sprite 2: bit 0 set (1000_0000) -> overlap at X=24!
        h.ram[0x07F8] = 13;
        h.ram[0x0340] = 0b1000_0000;
        h.ram[0x07FA] = 14;
        h.ram[0x0380] = 0b1000_0000;

        h.vic.write(0x00, 24);
        h.vic.write(0x01, 50);
        h.vic.write(0x04, 24);
        h.vic.write(0x05, 50);
        h.vic.write(0x15, (1 << 0) | (1 << 2));

        assert!(!h.vic.irq());
        for _ in 0..55 {
            h.tick_scanline(0);
        }

        assert!(h.vic.irq(), "Sprite-sprite collision must assert IRQ");
        assert_eq!(h.vic.read(0x1E), (1 << 0) | (1 << 2));
        // Clear-on-read: second read returns 0.
        assert_eq!(h.vic.read(0x1E), 0x00);
    }

    #[test]
    fn sprite_bg_collision_latches_d01f_even_when_behind_fg_and_triggers_irq() {
        let mut h = TestHarness::new();
        h.vic.write(0x1A, 1 << 1); // Enable Sprite-BG collision IRQ ($D01A bit 1)

        // Foreground pixel at col 0, px 0.
        h.ram[0x0400] = 1;
        h.color_ram[0] = 5;
        h.char_rom[8] = 0b1000_0000;

        // Sprite 1 BEHIND foreground ($D01B bit 1 = 1), opaque at X=24 -> collides with FG!
        // Sprite 3 opaque at X=25 (over background 0) -> must NOT collide!
        h.ram[0x07F9] = 13;
        h.ram[0x0340] = 0b1000_0000;
        h.ram[0x07FB] = 14;
        h.ram[0x0380] = 0b1000_0000;

        h.vic.write(0x02, 24);
        h.vic.write(0x03, 50);
        h.vic.write(0x06, 25);
        h.vic.write(0x07, 50);
        h.vic.write(0x1B, 1 << 1);
        h.vic.write(0x15, (1 << 1) | (1 << 3));

        for _ in 0..55 {
            h.tick_scanline(0);
        }

        assert!(h.vic.irq(), "Sprite-background collision must assert IRQ");
        assert_eq!(
            h.vic.read(0x1F),
            1 << 1,
            "Only Sprite 1 overlapped foreground; Sprite 3 over background must not collide"
        );
        assert_eq!(h.vic.read(0x1F), 0x00);
    }

    #[test]
    fn sprite_multicolor_and_xy_expansion_render_end_to_end_in_vic() {
        let mut h = TestHarness::new();
        h.vic.write(0x21, 0);

        // Sprite 0: all 21 rows have pair 0 = 01 (mc0=3), pair 1 = 10 (sp0=5), pair 2 = 11 (mc1=9).
        h.ram[0x07F8] = 13;
        for row in 0..21usize {
            h.ram[0x0340 + row * 3] = 0b01_10_11_00;
        }

        h.vic.write(0x00, 24);
        h.vic.write(0x01, 50);
        h.vic.write(0x25, 3); // SPMC0 = 3
        h.vic.write(0x26, 9); // SPMC1 = 9
        h.vic.write(0x27, 5); // SP0COL = 5
        h.vic.write(0x1C, 0x01); // Multicolor
        h.vic.write(0x1D, 0x01); // X-expand (48px wide, 4px per pair)
        h.vic.write(0x17, 0x01); // Y-expand (42 lines: 51..=92)
        h.vic.write(0x15, 0x01); // Enable

        for _ in 0..95 {
            h.tick_scanline(0);
        }

        let fb = h.vic.framebuffer();
        // Check first line (51) and last line (92) of the 42-line Y-expanded sprite.
        for line in [51usize, 92] {
            assert_eq!(
                &fb[line * 504 + 128..line * 504 + 140],
                &[3, 3, 3, 3, 5, 5, 5, 5, 9, 9, 9, 9],
                "line {line} must show X-expanded multicolor pairs"
            );
        }
        // Line 93 is past the 42nd row -> background (0).
        assert_eq!(fb[93 * 504 + 128], 0);
    }

    // =========================================================================
    // STAGE 3: SPRITE BA CYCLE-STEALING TESTS
    // =========================================================================

    #[test]
    fn sprite_ba_stays_high_when_no_sprites_have_dma_active() {
        let mut h = TestHarness::new();
        // Advance to line 50 (non-bad-line since default YSCROLL=3 and 50 & 7 == 2).
        for _ in 0..50 {
            h.tick_scanline(0);
        }
        for c in 0..63 {
            h.tick(0);
            assert!(
                h.vic.ba(),
                "BA must stay high on non-bad-line cycle {c} with no sprites"
            );
        }
    }

    #[test]
    fn sprite0_dma_pulls_ba_low_for_exact_5_cycles_55_to_59() {
        let mut h = TestHarness::new();
        h.vic.write(0x01, 50); // Sprite 0 Y = 50
        h.vic.write(0x15, 0x01); // Enable Sprite 0

        for _ in 0..50 {
            h.tick_scanline(0);
        }

        for c in 0..63u8 {
            h.tick(0);
            let expected_ba = !(55..=59).contains(&c);
            assert_eq!(
                h.vic.ba(),
                expected_ba,
                "Sprite 0 BA mismatch on line 50 cycle {c}"
            );
        }
    }

    #[test]
    fn sprite2_dma_ba_wraps_across_scanline_boundary_59_to_0() {
        let mut h = TestHarness::new();
        h.vic.write(0x05, 50); // Sprite 2 Y = 50
        h.vic.write(0x15, 1 << 2); // Enable Sprite 2

        for _ in 0..50 {
            h.tick_scanline(0);
        }

        // Line 50: BA low on cycles 59..=62.
        for c in 0..63u8 {
            h.tick(0);
            let expected_ba = !(59..=62).contains(&c);
            assert_eq!(
                h.vic.ba(),
                expected_ba,
                "Sprite 2 BA mismatch on line 50 cycle {c}"
            );
        }

        // Line 51: BA stays low on cycle 0, then releases on cycle 1..=11.
        h.tick(0);
        assert!(!h.vic.ba(), "Sprite 2 BA must stay low on line 51 cycle 0");
        for c in 1..=11u8 {
            h.tick(0);
            assert!(h.vic.ba(), "Sprite 2 BA must release by line 51 cycle {c}");
        }
    }

    #[test]
    fn non_adjacent_sprites_0_and_7_produce_two_separate_ba_low_windows() {
        let mut h = TestHarness::new();
        h.vic.write(0x01, 50); // Sprite 0 Y = 50
        h.vic.write(0x0F, 50); // Sprite 7 Y = 50
        h.vic.write(0x15, (1 << 0) | (1 << 7));

        for _ in 0..50 {
            h.tick_scanline(0);
        }

        // Line 50: Sprite 0 pulls BA low on 55..=59; 60..=62 are high.
        for c in 0..63u8 {
            h.tick(0);
            let expected_ba = !(55..=59).contains(&c);
            assert_eq!(h.vic.ba(), expected_ba, "line 50 cycle {c}");
        }

        // Line 51: 0..=5 high; Sprite 7 pulls BA low on 6..=10; cycle 11 high.
        for c in 0..=11u8 {
            h.tick(0);
            let expected_ba = !(6..=10).contains(&c);
            assert_eq!(h.vic.ba(), expected_ba, "line 51 cycle {c}");
        }
    }

    #[test]
    fn all_8_sprites_pull_ba_low_continuously_for_19_cycles_and_release_after_row_20() {
        let mut h = TestHarness::new();
        for i in 0..8u8 {
            h.vic.write(i * 2 + 1, 50);
        }
        h.vic.write(0x15, 0xFF); // Enable all 8 sprites at Y = 50

        for _ in 0..50 {
            h.tick_scanline(0);
        }

        // Line 50 cycles 0..=54: high; 55..=62: low (8 cycles).
        let mut low_count = 0;
        for c in 0..63u8 {
            h.tick(0);
            if c < 55 {
                assert!(h.vic.ba(), "line 50 cycle {c} must be high");
            } else {
                assert!(!h.vic.ba(), "line 50 cycle {c} must be low");
                low_count += 1;
            }
        }

        // Line 51 cycles 0..=10: low (11 cycles -> total 19 consecutive cycles!); cycle 11: high.
        for c in 0..=11u8 {
            h.tick(0);
            if c <= 10 {
                assert!(!h.vic.ba(), "line 51 cycle {c} must be low");
                low_count += 1;
            } else {
                assert!(h.vic.ba(), "line 51 cycle 11 must be high");
            }
        }
        assert_eq!(low_count, 19);

        // Finish line 51 and advance through line 70 (lines 51..=71 are the 21 sprite rows).
        for _ in 12..63 {
            h.tick(0);
        }
        for _ in 52..=70 {
            h.tick_scanline(0);
        }

        // On line 71, cycle 15 finishes row 20 and turns DMA off, so cycles 55..=62 must have BA high!
        for c in 0..63u8 {
            h.tick(0);
            if c >= 55 {
                assert!(
                    h.vic.ba(),
                    "BA must stay high on line 71 cycle {c} after all 21 sprite rows completed"
                );
            }
        }
    }
}
