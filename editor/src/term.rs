// A terminal backend that never clears the screen. Ratatui clears it on every
// resize and draws the frame again, and the blank screen in between shows
// as a flicker. Instead, a clear marks the next frame to be written whole,
// every cell, blanks included, over the old one.
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::{Position, Size};
use unicode_width::UnicodeWidthStr;

/// An RGB colour
pub type Rgb = (u8, u8, u8);

/// The terminal's default text and background colours, asked for with OSC 10
/// and 11 and read back before anything else reads the terminal. A DA1
/// query after them ends the wait at once on a terminal that doesn't answer
/// colour queries; the deadline covers one that answers neither.
pub fn query_colors(deadline: std::time::Duration) -> (Option<Rgb>, Option<Rgb>) {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    let mut out = std::io::stdout();
    if out.write_all(b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[c").and_then(|()| out.flush()).is_err() {
        return (None, None);
    }
    let stdin = std::io::stdin();
    let fd = stdin.as_raw_fd();
    let end = std::time::Instant::now() + deadline;
    let mut reply = Vec::new();
    // the DA1 answer, ESC [ ? … c, comes last
    while !da1_answered(&reply) {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd for the length given
        if unsafe { libc::poll(&mut pfd, 1, left.as_millis().max(1) as libc::c_int) } <= 0 {
            break;
        }
        let mut chunk = [0u8; 256];
        // SAFETY: reads at most the buffer's length into it; unbuffered, so
        // nothing past the answers is kept from the editor's input
        let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n <= 0 {
            break;
        }
        reply.extend_from_slice(&chunk[..n as usize]);
    }
    parse_colors(&String::from_utf8_lossy(&reply))
}

fn da1_answered(reply: &[u8]) -> bool {
    let s = String::from_utf8_lossy(reply);
    s.find("\x1b[?").is_some_and(|i| s[i..].contains('c'))
}

/// The text and background colours in a terminal's answers to OSC 10 and 11:
/// `ESC ] 1x ; rgb:RRRR/GGGG/BBBB`, each channel 1 to 4 hex digits
pub fn parse_colors(reply: &str) -> (Option<Rgb>, Option<Rgb>) {
    let find = |which: &str| -> Option<Rgb> {
        let at = reply.find(&format!("\x1b]{which};rgb:"))? + 9;
        let rest = &reply[at..];
        let end = rest.find(|c: char| !(c.is_ascii_hexdigit() || c == '/')).unwrap_or(rest.len());
        let ch: Vec<u8> = rest[..end]
            .split('/')
            .map(|h| u32::from_str_radix(h, 16).ok().filter(|_| (1..=4).contains(&h.len())).map(|v| (v * 255 / ((1 << (4 * h.len())) - 1)) as u8))
            .collect::<Option<_>>()?;
        (ch.len() == 3).then(|| (ch[0], ch[1], ch[2]))
    };
    (find("10"), find("11"))
}

/// What the backend writes to: each frame held until it's flushed, then
/// sent in one write as a synchronized update (mode 2026), which a terminal
/// that knows it paints whole. A frame that sets the cursor's visibility
/// (ratatui's do, last) hides it first, so a terminal that paints part way
/// through doesn't show it hopping over the cells being written.
pub struct Frames<W: std::io::Write> {
    out: W,
    buf: Vec<u8>,
}

impl<W: std::io::Write> Frames<W> {
    pub fn new(out: W) -> Self {
        Frames { out, buf: Vec::new() }
    }
}

impl<W: std::io::Write> std::io::Write for Frames<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if !self.buf.is_empty() {
            let frame = std::mem::take(&mut self.buf);
            let mut all = Vec::with_capacity(frame.len() + 20);
            all.extend_from_slice(b"\x1b[?2026h");
            if frame.windows(5).any(|w| w == b"\x1b[?25") {
                all.extend_from_slice(b"\x1b[?25l");
            }
            all.extend_from_slice(&frame);
            all.extend_from_slice(b"\x1b[?2026l");
            self.out.write_all(&all)?;
        }
        self.out.flush()
    }
}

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

    #[test]
    fn a_frame_goes_out_whole_with_the_cursor_hidden_while_it_is_written() {
        use std::io::Write;
        let mut f = Frames::new(Vec::new());
        f.write_all(b"\x1b[1;1Hab\x1b[5;1Hcd").unwrap();
        assert!(f.out.is_empty(), "nothing before the flush");
        f.write_all(b"\x1b[?25h\x1b[2;3H").unwrap();
        f.flush().unwrap();
        assert_eq!(f.out, b"\x1b[?2026h\x1b[?25l\x1b[1;1Hab\x1b[5;1Hcd\x1b[?25h\x1b[2;3H\x1b[?2026l");
        f.out.clear();
        f.write_all(b"\x1b]52;c;eA==\x07").unwrap();
        f.flush().unwrap();
        assert_eq!(f.out, b"\x1b[?2026h\x1b]52;c;eA==\x07\x1b[?2026l", "the cursor left alone without a frame's");
        f.out.clear();
        f.flush().unwrap();
        assert!(f.out.is_empty());
    }

    #[test]
    fn the_terminals_colours_are_read_from_its_answers() {
        let reply = "\x1b]10;rgb:c8c8/cccc/d4d4\x1b\\\x1b]11;rgb:28/2c/34\x07\x1b[?62;22c";
        assert_eq!(parse_colors(reply), (Some((0xc8, 0xcc, 0xd4)), Some((0x28, 0x2c, 0x34))));
        assert_eq!(parse_colors("\x1b]11;rgb:f/0/8\x1b\\"), (None, Some((0xff, 0, 0x88))));
        assert_eq!(parse_colors("\x1b[?62c"), (None, None));
        assert!(da1_answered(b"\x1b]11;rgb:0/0/0\x07\x1b[?62;22c") && !da1_answered(b"\x1b]11;rgb:0/0/0\x07"));
    }
}
