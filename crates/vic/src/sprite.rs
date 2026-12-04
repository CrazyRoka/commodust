/// A single VIC-II hardware sprite (MOB 0..=7).
///
/// Tracks DMA state, 6-bit data counter (`mc` / `mc_base`), Y-expansion
/// flip-flop, and the 24-bit horizontal pixel shift register.
pub struct Sprite {
    dma_active: bool,
    display_active: bool,
    mc: u8,
    mc_base: u8,
    y_expand_ff: bool,
    shift_reg: u32,
    shifting: bool,
    bits_remaining: u8,
    subpixel_counter: u8,
}

impl Sprite {
    pub fn new() -> Self {
        Self {
            dma_active: false,
            display_active: false,
            mc: 0,
            mc_base: 0,
            y_expand_ff: true,
            shift_reg: 0,
            shifting: false,
            bits_remaining: 0,
            subpixel_counter: 0,
        }
    }

    #[inline(always)]
    pub fn is_dma_active(&self) -> bool {
        self.dma_active
    }

    #[inline(always)]
    pub fn is_display_active(&self) -> bool {
        self.display_active
    }

    #[inline(always)]
    pub fn mc(&self) -> u8 {
        self.mc
    }

    /// Cycle 55–56: Update Y-expansion flip-flop and start DMA if enabled and
    /// `sprite_y == (current_line & 0xFF)`.
    pub fn eval_y_expansion_and_dma_start(
        &mut self,
        enabled: bool,
        sprite_y: u8,
        current_line: u16,
        y_expand: bool,
    ) {
        if !y_expand {
            self.y_expand_ff = true;
        } else if self.dma_active {
            self.y_expand_ff = !self.y_expand_ff;
        }
        if !self.dma_active && enabled && sprite_y == (current_line & 0xFF) as u8 {
            self.dma_active = true;
            self.mc_base = 0;
            self.y_expand_ff = !y_expand;
        }
    }

    /// Cycle 58: Copy `mc_base -> mc`, enable display if DMA is active and Y matches,
    /// or disable display if DMA is inactive.
    pub fn prepare_display(&mut self, sprite_y: u8, current_line: u16) {
        self.mc = self.mc_base;
        if self.dma_active && sprite_y == (current_line & 0xFF) as u8 {
            self.display_active = true;
        }
        if !self.dma_active {
            self.display_active = false;
        }
    }

    /// S-access: Load the 3 sprite data bytes (24 bits) for the upcoming scanline
    /// and advance `mc` by 3 (wrapping modulo 64).
    pub fn load_row_bytes(&mut self, bytes: [u8; 3]) {
        self.shift_reg = ((bytes[0] as u32) << 16) | ((bytes[1] as u32) << 8) | (bytes[2] as u32);
        self.shifting = false;
        self.mc = (self.mc + 3) & 63;
    }

    /// Cycle 15–16: If DMA is active and the Y-expansion flip-flop is set,
    /// advance `mc_base` by 3; once `mc_base == 63`, turn off DMA.
    pub fn advance_mc_base(&mut self) {
        if self.dma_active && self.y_expand_ff {
            self.mc_base += 3;
            if self.mc_base == 63 {
                self.dma_active = false;
            }
        }
    }

    /// Clock one horizontal pixel at `vic_x`.
    /// Returns `Some(color_index)` for an opaque pixel or `None` for transparent / inactive.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub fn clock_pixel(
        &mut self,
        vic_x: u16,
        sprite_x: u16,
        x_expand: bool,
        multicolor: bool,
        sprite_color: u8,
        mc0: u8,
        mc1: u8,
    ) -> Option<u8> {
        if !self.display_active {
            return None;
        }

        if !self.shifting {
            if vic_x != sprite_x {
                return None;
            }
            self.shifting = true;
            self.bits_remaining = 24;
            self.subpixel_counter = 0;
        }

        let (color, step, width) = if !multicolor {
            let bit = (self.shift_reg >> (self.bits_remaining - 1)) & 0b1;
            let color = if bit != 0 { Some(sprite_color) } else { None };
            (color, 1, if x_expand { 2 } else { 1 })
        } else {
            let shift = self.bits_remaining.saturating_sub(2);
            let color = match (self.shift_reg >> shift) & 0b11 {
                0b00 => None,
                0b01 => Some(mc0),
                0b10 => Some(sprite_color),
                _ => Some(mc1),
            };
            (color, 2, if x_expand { 4 } else { 2 })
        };

        self.subpixel_counter += 1;
        if self.subpixel_counter >= width {
            self.subpixel_counter = 0;
            self.bits_remaining = self.bits_remaining.saturating_sub(step);
            if self.bits_remaining == 0 {
                self.shifting = false;
            }
        }

        color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: render a full scanline of `vic_x` values `0..504` for a single sprite.
    fn render_line(
        sprite: &mut Sprite,
        sprite_x: u16,
        x_expand: bool,
        multicolor: bool,
        color: u8,
        mc0: u8,
        mc1: u8,
    ) -> Vec<Option<u8>> {
        (0..504u16)
            .map(|x| sprite.clock_pixel(x, sprite_x, x_expand, multicolor, color, mc0, mc1))
            .collect()
    }

    /// Helper: activate a sprite for one display line with given row bytes.
    fn activate_single_row(sprite: &mut Sprite, bytes: [u8; 3]) {
        sprite.eval_y_expansion_and_dma_start(true, 50, 50, false);
        sprite.prepare_display(50, 50);
        sprite.load_row_bytes(bytes);
    }

    #[test]
    fn new_sprite_is_inactive_and_emits_no_pixels() {
        let mut s = Sprite::new();
        assert!(!s.is_dma_active());
        assert!(!s.is_display_active());
        assert_eq!(s.mc(), 0);

        let line = render_line(&mut s, 24, false, false, 1, 2, 3);
        assert!(line.iter().all(|p| p.is_none()));
    }

    #[test]
    fn disabled_sprite_does_not_start_dma_even_when_y_matches() {
        let mut s = Sprite::new();
        s.eval_y_expansion_and_dma_start(false, 50, 50, false);
        s.prepare_display(50, 50);
        assert!(!s.is_dma_active());
        assert!(!s.is_display_active());
    }

    #[test]
    fn hires_sprite_renders_exact_24_pixels_at_sprite_x() {
        let mut s = Sprite::new();
        // Pattern: 1010_0000, 0000_0000, 0000_0001 -> bits 0, 2, and 23 set.
        activate_single_row(&mut s, [0b1010_0000, 0x00, 0b0000_0001]);

        let line = render_line(&mut s, 100, false, false, 7, 2, 3);
        assert_eq!(line[99], None);
        assert_eq!(line[100], Some(7));
        assert_eq!(line[101], None);
        assert_eq!(line[102], Some(7));
        assert_eq!(line[122], None);
        assert_eq!(line[123], Some(7));
        assert_eq!(line[124], None);
    }

    #[test]
    fn hires_x_expanded_sprite_doubles_each_pixel_to_48_wide() {
        let mut s = Sprite::new();
        // Bit 0 = 1, bit 1 = 0, bit 23 = 1.
        activate_single_row(&mut s, [0b1000_0000, 0x00, 0b0000_0001]);

        let line = render_line(&mut s, 40, true, false, 5, 2, 3);
        assert_eq!(line[39], None);
        assert_eq!(line[40], Some(5));
        assert_eq!(line[41], Some(5));
        assert_eq!(line[42], None);
        assert_eq!(line[43], None);
        // Last bit (bit 23) spans offsets 46 and 47 -> x = 86, 87.
        assert_eq!(line[85], None);
        assert_eq!(line[86], Some(5));
        assert_eq!(line[87], Some(5));
        assert_eq!(line[88], None);
    }

    #[test]
    fn multicolor_sprite_decodes_2bit_pairs_at_24_pixels_wide() {
        let mut s = Sprite::new();
        // First byte pairs: 00 (transparent), 01 (mc0=2), 10 (sprite_color=5), 11 (mc1=9).
        activate_single_row(&mut s, [0b00_01_10_11, 0x00, 0b00_00_00_10]);

        let line = render_line(&mut s, 60, false, true, 5, 2, 9);
        // 00 -> transparent (x=60, 61)
        assert_eq!(line[60], None);
        assert_eq!(line[61], None);
        // 01 -> mc0 = 2 (x=62, 63)
        assert_eq!(line[62], Some(2));
        assert_eq!(line[63], Some(2));
        // 10 -> sprite_color = 5 (x=64, 65)
        assert_eq!(line[64], Some(5));
        assert_eq!(line[65], Some(5));
        // 11 -> mc1 = 9 (x=66, 67)
        assert_eq!(line[66], Some(9));
        assert_eq!(line[67], Some(9));
        // Last pair 10 -> x=82, 83; x=84 is past end
        assert_eq!(line[82], Some(5));
        assert_eq!(line[83], Some(5));
        assert_eq!(line[84], None);
    }

    #[test]
    fn multicolor_x_expanded_sprite_stretches_each_pair_to_4_pixels_48_wide() {
        let mut s = Sprite::new();
        // First pair = 01 (mc0=3), second pair = 11 (mc1=8), last pair = 10 (sprite_color=4).
        activate_single_row(&mut s, [0b01_11_00_00, 0x00, 0b00_00_00_10]);

        let line = render_line(&mut s, 30, true, true, 4, 3, 8);
        assert_eq!(line[29], None);
        assert_eq!(&line[30..34], &[Some(3), Some(3), Some(3), Some(3)]);
        assert_eq!(&line[34..38], &[Some(8), Some(8), Some(8), Some(8)]);
        assert_eq!(&line[38..42], &[None, None, None, None]);
        assert_eq!(&line[74..78], &[Some(4), Some(4), Some(4), Some(4)]);
        assert_eq!(line[78], None);
    }

    #[test]
    fn dma_lifecycle_runs_exactly_21_rows_without_y_expand() {
        let mut s = Sprite::new();
        let mut displayed_lines = Vec::new();
        let mut fetched_mcs = Vec::new();

        for line in 49..=75u16 {
            // Cycle 15: advance mc_base from previous line's fetch
            if line > 49 {
                s.advance_mc_base();
            }
            // Cycle 55: evaluate Y-expand & DMA start
            s.eval_y_expansion_and_dma_start(true, 50, line, false);
            // Cycle 58: prepare display for line + 1
            s.prepare_display(50, line);
            // S-access if DMA active
            if s.is_dma_active() {
                fetched_mcs.push(s.mc());
                s.load_row_bytes([0xFF, 0xFF, 0xFF]);
            }
            if s.is_display_active() {
                displayed_lines.push(line + 1);
            }
        }

        // Displayed on lines 51..=71 (21 lines), fetching mc = 0, 3, 6, ..., 60.
        assert_eq!(displayed_lines.len(), 21);
        assert_eq!(displayed_lines[0], 51);
        assert_eq!(*displayed_lines.last().unwrap(), 71);
        assert_eq!(fetched_mcs.len(), 21);
        assert_eq!(fetched_mcs[0], 0);
        assert_eq!(*fetched_mcs.last().unwrap(), 60);
        assert!(!s.is_dma_active());
        assert!(!s.is_display_active());
    }

    #[test]
    fn dma_lifecycle_runs_exactly_42_rows_with_y_expand_repeating_each_mc() {
        let mut s = Sprite::new();
        let mut displayed_lines = Vec::new();
        let mut fetched_mcs = Vec::new();

        for line in 49..=96u16 {
            if line > 49 {
                s.advance_mc_base();
            }
            s.eval_y_expansion_and_dma_start(true, 50, line, true);
            s.prepare_display(50, line);
            if s.is_dma_active() {
                fetched_mcs.push(s.mc());
                s.load_row_bytes([0xFF, 0xFF, 0xFF]);
            }
            if s.is_display_active() {
                displayed_lines.push(line + 1);
            }
        }

        // Displayed on lines 51..=92 (42 lines), with each mc repeated twice: [0, 0, 3, 3, ..., 60, 60].
        assert_eq!(displayed_lines.len(), 42);
        assert_eq!(displayed_lines[0], 51);
        assert_eq!(*displayed_lines.last().unwrap(), 92);
        assert_eq!(fetched_mcs.len(), 42);
        for row in 0..21u8 {
            assert_eq!(fetched_mcs[(row * 2) as usize], row * 3);
            assert_eq!(fetched_mcs[(row * 2 + 1) as usize], row * 3);
        }
        assert!(!s.is_dma_active());
        assert!(!s.is_display_active());
    }

    #[test]
    fn sprite_x_above_raster_width_produces_no_pixels() {
        let mut s = Sprite::new();
        activate_single_row(&mut s, [0xFF, 0xFF, 0xFF]);

        // X = 510 is never reached on a 504-pixel PAL scanline.
        let line = render_line(&mut s, 510, false, false, 1, 2, 3);
        assert!(line.iter().all(|p| p.is_none()));
    }

    #[test]
    fn all_zero_row_emits_no_pixels_and_all_ones_emits_exact_width() {
        let mut s = Sprite::new();
        activate_single_row(&mut s, [0x00, 0x00, 0x00]);
        let line = render_line(&mut s, 50, false, false, 7, 2, 3);
        assert!(line.iter().all(|p| p.is_none()));

        activate_single_row(&mut s, [0xFF, 0xFF, 0xFF]);
        let line_hires = render_line(&mut s, 50, false, false, 7, 2, 3);
        assert_eq!(line_hires.iter().filter(|p| p.is_some()).count(), 24);
        assert!(line_hires[50..74].iter().all(|&p| p == Some(7)));

        activate_single_row(&mut s, [0xFF, 0xFF, 0xFF]);
        let line_xexp = render_line(&mut s, 50, true, false, 7, 2, 3);
        assert_eq!(line_xexp.iter().filter(|p| p.is_some()).count(), 48);
        assert!(line_xexp[50..98].iter().all(|&p| p == Some(7)));
    }

    #[test]
    fn sprite_at_x_zero_and_right_edge_does_not_leak_onto_next_line() {
        let mut s = Sprite::new();

        // X = 0: first 24 pixels of scanline.
        activate_single_row(&mut s, [0xFF, 0xFF, 0xFF]);
        let line0 = render_line(&mut s, 0, false, false, 1, 2, 3);
        assert!(line0[0..24].iter().all(|&p| p == Some(1)));
        assert_eq!(line0[24], None);

        // X = 496: only 8 pixels fit before end of 504px PAL line (496..504).
        // Loading the next row's bytes must reset any unfinished shift state so
        // leftover bits do NOT spill into x = 0..16 of the next scanline!
        activate_single_row(&mut s, [0xFF, 0xFF, 0xFF]);
        let line_clipped = render_line(&mut s, 496, false, false, 1, 2, 3);
        assert!(line_clipped[496..504].iter().all(|&p| p == Some(1)));

        s.load_row_bytes([0x00, 0x00, 0x00]);
        let next_line = render_line(&mut s, 496, false, false, 1, 2, 3);
        assert!(
            next_line[0..20].iter().all(|p| p.is_none()),
            "Unfinished shift from previous line must not leak onto next scanline"
        );
    }

    #[test]
    fn disabling_sprite_mid_dma_does_not_abort_current_21_rows() {
        let mut s = Sprite::new();
        let mut displayed = 0;

        for line in 50..=75u16 {
            if line > 50 {
                s.advance_mc_base();
            }
            // Enabled only on the trigger line (50), disabled immediately after.
            let enabled = line == 50;
            s.eval_y_expansion_and_dma_start(enabled, 50, line, false);
            s.prepare_display(50, line);
            if s.is_dma_active() {
                s.load_row_bytes([0xFF, 0xFF, 0xFF]);
            }
            if s.is_display_active() {
                displayed += 1;
            }
        }

        assert_eq!(
            displayed, 21,
            "Clearing $D015 after DMA starts must not abort the remaining rows"
        );
    }

    #[test]
    fn clearing_y_expand_mid_sprite_stops_doubling_remaining_rows() {
        let mut s = Sprite::new();
        let mut fetched_mcs = Vec::new();

        for line in 50..=80u16 {
            if line > 50 {
                s.advance_mc_base();
            }
            // Y-expand is ON for the first 2 lines (50, 51 -> row 0 drawn twice),
            // then turned OFF from line 52 onward -> remaining 20 rows drawn once each.
            let y_expand = line < 52;
            s.eval_y_expansion_and_dma_start(true, 50, line, y_expand);
            s.prepare_display(50, line);
            if s.is_dma_active() {
                fetched_mcs.push(s.mc());
                s.load_row_bytes([0xFF, 0xFF, 0xFF]);
            }
        }

        // Row 0 twice (mc=0, 0) + rows 1..=20 once each (mc=3, 6, ..., 60) = 22 rows total.
        assert_eq!(fetched_mcs.len(), 22);
        assert_eq!(fetched_mcs[0], 0);
        assert_eq!(fetched_mcs[1], 0);
        assert_eq!(fetched_mcs[2], 3);
        assert_eq!(*fetched_mcs.last().unwrap(), 60);
    }

    #[test]
    fn sprite_y_matches_low_8_bits_of_raster_line_above_255() {
        let mut s = Sprite::new();
        // Raster line 266 has (266 & 0xFF) == 10, so sprite_y == 10 must trigger DMA.
        s.eval_y_expansion_and_dma_start(true, 10, 266, false);
        s.prepare_display(10, 266);
        assert!(s.is_dma_active());
        assert!(s.is_display_active());
    }

    #[test]
    fn sprite_multiplexing_allows_retriggering_same_sprite_later_in_frame() {
        let mut s = Sprite::new();
        let mut displayed_lines = Vec::new();

        for line in 49..=130u16 {
            if line > 49 {
                s.advance_mc_base();
            }
            // First copy at Y=50 (lines 51..=71), then software moves Y to 100 (lines 101..=121).
            let sprite_y = if line < 80 { 50 } else { 100 };
            s.eval_y_expansion_and_dma_start(true, sprite_y, line, false);
            s.prepare_display(sprite_y, line);
            if s.is_dma_active() {
                s.load_row_bytes([0xFF, 0xFF, 0xFF]);
            }
            if s.is_display_active() {
                displayed_lines.push(line + 1);
            }
        }

        assert_eq!(displayed_lines.len(), 42);
        assert_eq!(displayed_lines[0], 51);
        assert_eq!(displayed_lines[20], 71);
        assert_eq!(displayed_lines[21], 101);
        assert_eq!(displayed_lines[41], 121);
    }

    #[test]
    fn idle_and_finished_sprite_over_multiple_frames_never_overflows_mc_base() {
        let mut s = Sprite::new();
        // Run 3 full 312-line PAL frames: first disabled, then enabled on frame 2, then idle again.
        for frame in 0..3u16 {
            let enabled = frame == 1;
            for line in 0..312u16 {
                s.advance_mc_base();
                s.eval_y_expansion_and_dma_start(enabled, 50, line, false);
                s.prepare_display(50, line);
                if s.is_dma_active() {
                    s.load_row_bytes([0xAA, 0x55, 0xAA]);
                }
            }
        }
        assert!(!s.is_dma_active());
        assert!(!s.is_display_active());
    }

    #[test]
    fn mid_scanline_mode_toggles_never_panic_or_underflow() {
        let mut s = Sprite::new();
        activate_single_row(&mut s, [0xFF, 0xAA, 0x55]);

        // Toggle x_expand and multicolor mid-shift (including at odd bits_remaining).
        for x in 0..504u16 {
            let x_expand = (x & 4) != 0;
            let multicolor = (x & 1) != 0;
            let _ = s.clock_pixel(x, 50, x_expand, multicolor, 1, 2, 3);
        }
    }
}
