// A terminal backend that never clears the screen. Ratatui clears it on every
// resize and draws the frame again, and the blank screen in between shows
// as a flicker. Instead, a clear marks the next frame to be written whole,
// every cell, blanks included, over the old one.
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::{Position, Size};
use unicode_width::UnicodeWidthStr;

pub struct NoClear<B: Backend> {
    inner: B,
    cleared: bool,
}

impl<B: Backend> NoClear<B> {
    pub fn new(inner: B) -> Self {
        NoClear { inner, cleared: false }
    }

    /// Writes the whole frame when the screen was meant to be cleared since
    /// the last one, then puts the cursor back
    pub fn repaint_if_cleared(&mut self, buf: &Buffer, cursor: Option<Position>) -> Result<(), B::Error> {
        if !std::mem::take(&mut self.cleared) {
            return Ok(());
        }
        let area = buf.area;
        let mut cells = Vec::with_capacity(area.area() as usize);
        for y in area.top()..area.bottom() {
            let mut skip = 0;
            for x in area.left()..area.right() {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let cell = &buf[(x, y)];
                // a wide character's second column is its own; writing the
                // cell after it would cut it in half
                skip = cell.symbol().width().saturating_sub(1);
                cells.push((x, y, cell));
            }
        }
        self.inner.draw(cells.into_iter())?;
        if let Some(p) = cursor {
            self.inner.set_cursor_position(p)?;
        }
        self.inner.flush()
    }
}

impl<B: Backend> Backend for NoClear<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.inner.draw(content)
    }

    fn append_lines(&mut self, n: u16) -> Result<(), Self::Error> {
        self.inner.append_lines(n)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.cleared = true;
        Ok(())
    }

    fn clear_region(&mut self, _: ClearType) -> Result<(), Self::Error> {
        self.cleared = true;
        Ok(())
    }

    fn size(&self) -> Result<Size, Self::Error> {
        self.inner.size()
    }

    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    #[test]
    fn a_resize_overwrites_the_old_frame_instead_of_clearing() {
        let mut term = Terminal::new(NoClear::new(TestBackend::new(10, 2))).unwrap();
        term.draw(|f| f.buffer_mut().set_string(0, 0, "old text", ratatui::style::Style::default())).unwrap();
        term.backend_mut().inner.resize(8, 2);
        let buf = term.draw(|f| f.buffer_mut().set_string(0, 1, "new", ratatui::style::Style::default())).unwrap().buffer.clone();
        term.backend_mut().repaint_if_cleared(&buf, None).unwrap();
        let shown = term.backend().inner.buffer().clone();
        assert_eq!(shown[(0, 0)].symbol(), " ", "the old text is overwritten by the new frame's blanks");
        assert_eq!(shown[(0, 1)].symbol(), "n");
    }
}
