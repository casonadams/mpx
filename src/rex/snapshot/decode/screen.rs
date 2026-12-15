use super::{Decoder, MAX_HISTORY_CELLS, Reader, check, invalid, printable};
use crate::keys::{MouseTracking, TermModes};
use crate::rex::Result;
use crate::vt::{CellStyle, Color, Cursor, CursorShape, Underline, VtScreen, grid::SavedCursor};

impl Reader<'_> {
    fn color(&mut self) -> Result<Option<Color>> {
        Ok(match self.take(4)? {
            [0, ..] => None,
            [1, i, ..] => Some(Color::Indexed(*i)),
            [2, r, g, b] => Some(Color::Rgb(*r, *g, *b)),
            _ => return Err(invalid()),
        })
    }

    pub(super) fn style(&mut self) -> Result<CellStyle> {
        let fg = self.color()?;
        let bg = self.color()?;
        let underline_color = self.color()?;
        let flags = self.u8()?;
        let underline = match self.u8()? {
            0 => Underline::None,
            1 => Underline::Single,
            2 => Underline::Double,
            3 => Underline::Curly,
            4 => Underline::Dotted,
            5 => Underline::Dashed,
            _ => return Err(invalid()),
        };
        self.take(2)?;
        Ok(CellStyle {
            fg,
            bg,
            underline_color,
            underline,
            bold: flags & 1 != 0,
            italic: flags & 2 != 0,
            faint: flags & 4 != 0,
            blink: flags & 8 != 0,
            reverse: flags & 16 != 0,
            conceal: flags & 32 != 0,
            strike: flags & 64 != 0,
            link: None,
        })
    }
}

impl Decoder {
    pub(super) fn terminal(&mut self, r: &mut Reader<'_>) -> Result<()> {
        let cols = usize::from(r.u16()?);
        let rows = usize::from(r.u16()?);
        check((1..=1000).contains(&cols) && (1..=1000).contains(&rows))?;
        let w = r.u32()? / cols as u32;
        let h = r.u32()? / rows as u32;
        let mut screen = Box::new(crate::rex::snapshot::client_screen(cols, rows));
        screen.set_cell_size(u16::try_from(w).ok().zip(u16::try_from(h).ok()));
        let g = screen.grid_mut();
        g.set_history_limit(20_000.min(MAX_HISTORY_CELLS / cols));
        g.scroll_top = usize::from(r.u16()?);
        g.scroll_bottom = usize::from(r.u16()?);
        g.scroll_left = usize::from(r.u16()?);
        g.scroll_right = usize::from(r.u16()?);
        check(
            g.scroll_top <= g.scroll_bottom
                && g.scroll_bottom < rows
                && g.scroll_left <= g.scroll_right
                && g.scroll_right < cols,
        )?;
        r.u8()?;
        self.active = usize::from(r.u16()?);
        self.screens = usize::from(r.u16()?);
        check((1..=2).contains(&self.screens) && self.active < self.screens)?;
        let last = match r.u32()? {
            u32::MAX | 0 => None,
            c => Some(printable(c)?),
        };
        self.default_cursor = r.u8()? != 0;
        r.take(3)?;
        let modify_other_keys = if r.u8()? == 1 { 2 } else { 0 };
        let mouse_tracking = match r.u8()? {
            0 => MouseTracking::None,
            1 => MouseTracking::PressOnly,
            2 => MouseTracking::X10,
            3 => MouseTracking::ButtonEvent,
            4 => MouseTracking::AnyEvent,
            _ => return Err(invalid()),
        };
        use crate::keys::MouseFormat;
        let mouse_format = match r.u8()? {
            0 => MouseFormat::X10,
            1 => MouseFormat::Utf8,
            2 => MouseFormat::Sgr,
            3 => MouseFormat::Urxvt,
            4 => MouseFormat::SgrPixels,
            _ => return Err(invalid()),
        };
        r.take(3)?;
        let flags = r.u64()?;
        let on = |bit: u8| flags & (1u64 << bit) != 0;
        g.insert_mode = on(1);
        g.origin_mode = on(8);
        g.autowrap = on(9);
        self.blink = on(12);
        g.cursor.visible = on(13);
        g.lr_margins = on(19);
        self.saved_visible = r.u64()? & (1 << 13) != 0;
        r.take(8)?; // default modes
        let colors = r.take(24)?;
        r.take(16)?; // history limits
        g.restore_tabs(r.take(cols.div_ceil(8))?);
        let mut theme = crate::vt::Theme::default();
        let palette = r.take(256 * 3)?.as_chunks::<3>().0;
        for (i, &rgb) in palette.iter().enumerate() {
            if rgb != crate::vt::parser::PALETTE[i] {
                theme.palette.insert(i as u8, rgb);
            }
        }
        let meta = screen.metadata_mut();
        meta.modes = flags;
        for (&i, record) in [1, 0, 2].iter().zip(colors.as_chunks::<8>().0) {
            check(record[0] <= 1 && record[4] <= 1)?;
            if record[0] == 1 {
                theme.colors[i] = Some([record[1], record[2], record[3]]);
            }
            if record[4] == 1 {
                meta.colors[i] = Some([record[5], record[6], record[7]])
            }
        }
        let mask = r.take(32)?;
        for slot in 0..=255u8 {
            if mask[usize::from(slot / 8)] & (1 << (slot % 8)) != 0 {
                meta.palette.insert(slot, r.take(3)?.try_into().unwrap());
            }
        }
        let pwd = r.string()?;
        if pwd.len() <= 4096
            && let Ok(text) = std::str::from_utf8(pwd)
        {
            meta.pwd = text.trim_end_matches('\0').replace(char::is_control, "");
        }
        let title = r.string()?;
        if theme.colors.iter().any(Option::is_some) || !theme.palette.is_empty() {
            theme.light = theme.light_background();
            screen.set_theme(theme.into());
        }
        check(title.len() <= 64 * 1024)?;
        let title = String::from_utf8_lossy(title).replace(char::is_control, "");
        screen.restore_metadata(title, last);
        screen.set_modes(TermModes {
            app_cursor: on(4),
            bracketed_paste: on(36),
            focus_events: on(23),
            mouse_tracking,
            mouse_format,
            modify_other_keys,
            kitty_keys: 0,
        });
        self.screen = Some(screen);
        Ok(())
    }

    pub(super) fn header(&mut self, r: &mut Reader<'_>) -> Result<()> {
        check(usize::from(r.u16()?) == self.key)?;
        self.pages = u32::from(r.u16()?);
        self.history[self.key] = r.u64()?;
        let screen = self.screen.as_mut().ok_or_else(invalid)?;
        let mut modes = screen.modes();
        let g = screen.grid_mut();
        check(self.pages > 0 && self.pages as usize <= g.rows)?;
        g.set_alternate_screen(self.key == 1);
        let cursor = |x: u16, y: u16, pending: bool| -> Result<Cursor> {
            check(usize::from(x) < g.cols && usize::from(y) < g.rows)?;
            Ok(Cursor {
                x: usize::from(x) + usize::from(pending),
                y: usize::from(y),
                visible: g.cursor.visible,
            })
        };
        let (x, y) = (r.u16()?, r.u16()?);
        let shape = r.u8()?;
        let cursor_flags = r.u8()?;
        let current = cursor(x, y, cursor_flags & 1 != 0)?;
        let mut pen = r.style()?;
        r.take(4)?;
        let charset = r.u16()?;
        r.u8()?; // protection mode
        let idx = usize::from(r.u8()?);
        let kitty = *r.take(8)?.get(idx).ok_or_else(invalid)?;
        r.take(2)?;
        let mut saved_meta = None;
        let saved = if r.u8()? == 1 {
            let (x, y) = (r.u16()?, r.u16()?);
            let style = r.style()?;
            let flags = r.u8()?;
            saved_meta = Some((r.u16()?, flags & 1 != 0));
            Some(SavedCursor {
                cursor: Cursor {
                    visible: self.saved_visible,
                    ..cursor(x, y, flags & 2 != 0)?
                },
                style,
                origin_mode: flags & 4 != 0,
            })
        } else {
            None
        };
        pen.link = r.link(true)?;
        if self.key == 0 {
            g.saved_cursor = saved;
        }
        if self.key == self.active {
            g.cursor = current;
            g.current_style = pen;
            g.cursor_shape = match (self.default_cursor, shape, self.blink) {
                (true, _, _) => CursorShape::Default,
                (_, 0, true) => CursorShape::BlinkingBar,
                (_, 0, false) => CursorShape::SteadyBar,
                (_, 2, true) => CursorShape::BlinkingUnderline,
                (_, 2, false) => CursorShape::SteadyUnderline,
                (_, _, true) => CursorShape::BlinkingBlock,
                _ => CursorShape::SteadyBlock,
            };
            modes.kitty_keys = kitty & 31;
            screen.set_modes(modes);
            screen.metadata_mut().protected = cursor_flags & 2 != 0;
            restore_charset(screen, charset, false);
        }
        if self.key == 0
            && let Some((saved, protected)) = saved_meta
        {
            restore_charset(screen, saved, true);
            screen.metadata_mut().saved_protected = protected;
        }
        Ok(())
    }
}

fn restore_charset(screen: &mut VtScreen, raw: u16, saved: bool) {
    screen.restore_graphics(
        saved,
        raw & 3 == 3,
        (raw >> 2) & 3 == 3,
        (raw >> 8) & 3 == 1,
    );
}
