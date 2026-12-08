//! The animated banner that opens `laravel new`. `scripts/encode-banner.py` builds `banner.bin`
//! from the designer's shell preview; see it for the layout.

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{Colors, begin_block, hide_cursor, rail, show_cursor};

const DATA: &[u8] = include_bytes!("banner.bin");

/// How long the animation takes from its first frame to its last.
const DURATION: Duration = Duration::from_secs(3);

/// When `frame` of `last` shows, after the first. The frames ease out: quick at the start, slowing
/// into the last one.
fn due(frame: usize, last: usize) -> Duration {
    let progress = frame as f64 / last as f64;
    DURATION.mul_f64(1.0 - (1.0 - progress).sqrt())
}

/// The version the artwork spells out, which [`Drawing::render`] swaps for the running one.
const DRAWN_VERSION: &[u8] = b"0.4.0";

/// Each language's color, by its label in the language prompt: a 256-color shade, or none for the
/// terminal's own text color. The banner is the one place output leaves the 16 ANSI colors.
const COLORS: [(&str, Option<u8>); 3] = [("PHP", None), ("Rust", Some(202)), ("Go", Some(70))];

/// The index in [`COLORS`] of the color the banner shows.
static COLOR: AtomicUsize = AtomicUsize::new(0);

fn color() -> Option<u8> {
    COLORS[COLOR.load(Ordering::Relaxed)].1
}

/// Replay the banner in `language`'s color, if it's still playing behind the language prompt and
/// showing another language's. Without colors there's nothing to replay for.
pub fn highlight(language: &str) {
    if matches!(Colors::stderr(), Colors::Plain) {
        return;
    }
    let Some(index) = COLORS.iter().position(|(label, _)| *label == language) else {
        return;
    };
    let playing = PLAYING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((replay, _)) = playing.as_ref()
        && COLOR.swap(index, Ordering::Relaxed) != index
    {
        let _ = replay.send(());
    }
}

/// The cell shape most terminals use, for one that won't report its own.
const DEFAULT_SHAPE: f64 = 2.0;

/// One drawing of the animation, made for cells of one shape. Taller cells get fewer rows, so the
/// banner keeps its proportions.
struct Drawing<'a> {
    rows: usize,
    columns: usize,
    /// A cell's height ÷ its width.
    shape: f64,
    frames: Vec<&'a [u8]>,
}

impl Drawing<'_> {
    /// A frame's rows, each hung off the rail and ending the line from its cursor.
    fn rows(&self, frame: &[u8], rail: &str, colors: Colors) -> Vec<String> {
        let cells = self.rows * self.columns;
        let (kinds, codes) = frame.split_at(cells);
        let (mut kinds, mut codes) = (kinds.to_vec(), codes.to_vec());
        for row in 0..self.rows {
            let span = row * self.columns..(row + 1) * self.columns;
            stamp_version(
                &mut kinds[span.clone()],
                &mut codes[span],
                env!("CARGO_PKG_VERSION").as_bytes(),
            );
        }
        let ansi = matches!(colors, Colors::Ansi);
        // Read once, so a highlight landing mid-frame can't split the frame between two colors.
        let shade = color().filter(|_| ansi);
        let mut rows = Vec::with_capacity(self.rows);
        for row in 0..self.rows {
            let mut out = String::new();
            let span = row * self.columns..(row + 1) * self.columns;
            let end = span
                .clone()
                .rev()
                .find(|&cell| kinds[cell] != 0)
                .map_or(span.start, |cell| cell + 1);
            out.push_str(rail);
            out.push_str("  ");
            if end > span.start
                && let Some(shade) = shade
            {
                out.push_str(&format!("\x1b[38;5;{shade}m"));
            }
            let mut dim = false;
            for cell in span.start..end {
                let (kind, code) = (kinds[cell], codes[cell]);
                let wants_dim = kind & 1 == 1 && ansi;
                if wants_dim != dim {
                    // Normal intensity rather than a reset, so the row keeps its color.
                    out.push_str(if wants_dim { "\x1b[2m" } else { "\x1b[22m" });
                    dim = wants_dim;
                }
                out.push(if kind & 2 == 2 {
                    char::from_u32(0x2800 + u32::from(code)).unwrap_or(' ')
                } else {
                    char::from(code)
                });
            }
            if ansi && end > span.start {
                out.push_str("\x1b[0m");
            }
            out.push_str("\x1b[K");
            rows.push(out);
        }
        rows
    }

    /// A frame drawn down from the cursor, leaving it on the line below.
    fn render(&self, frame: &[u8], rail: &str, colors: Colors) -> String {
        self.rows(frame, rail, colors)
            .iter()
            .map(|row| format!("{row}\n"))
            .collect()
    }

    /// A frame drawn from screen row `top` without moving the cursor, so it can land between a
    /// prompt's writes.
    fn render_at(&self, frame: &[u8], top: usize, rail: &str, colors: Colors) -> String {
        let rows: String = self
            .rows(frame, rail, colors)
            .iter()
            .enumerate()
            .map(|(offset, row)| format!("\x1b[{};1H{row}", top + offset))
            .collect();
        format!("\x1b7{rows}\x1b8")
    }
}

/// Write `version` as dim text over the drawn version in a row, if the row spells it out.
fn stamp_version(kinds: &mut [u8], codes: &mut [u8], version: &[u8]) {
    let Some(start) = codes.windows(DRAWN_VERSION.len()).enumerate().position(|(at, window)| {
        window == DRAWN_VERSION && kinds[at..at + DRAWN_VERSION.len()].iter().all(|&kind| kind & 2 == 0)
    }) else {
        return;
    };
    for (offset, &byte) in version.iter().enumerate().take(codes.len() - start) {
        kinds[start + offset] = 1;
        codes[start + offset] = byte;
    }
}

/// The frames, inflated and with each one XORed back from the one before it.
fn load() -> Option<Vec<u8>> {
    let mut data = miniz_oxide::inflate::decompress_to_vec_zlib(DATA).ok()?;
    let mut at = 1;
    for _ in 0..data[0] {
        let header = &data[at..at + 5];
        let size = usize::from(header[0]) * usize::from(header[1]) * 2;
        let frames = usize::from(header[4]);
        at += 5;
        for frame in 1..frames {
            let (before, rest) = data[at + (frame - 1) * size..].split_at_mut(size);
            rest[..size]
                .iter_mut()
                .zip(before.iter())
                .for_each(|(cell, before)| *cell ^= before);
        }
        at += frames * size;
    }
    Some(data)
}

fn drawings(data: &[u8]) -> Vec<Drawing<'_>> {
    let mut drawings = Vec::new();
    let mut at = 1;
    for _ in 0..data[0] {
        let header = &data[at..at + 5];
        let (rows, columns) = (usize::from(header[0]), usize::from(header[1]));
        let shape = f64::from(u16::from_le_bytes([header[2], header[3]])) / 1000.0;
        at += 5;
        let size = rows * columns * 2;
        let frames = (0..header[4])
            .map(|_| {
                at += size;
                &data[at - size..at]
            })
            .collect();
        drawings.push(Drawing {
            rows,
            columns,
            shape,
            frames,
        });
    }
    drawings
}

/// The drawing made for the cell shape nearest `shape` among those with room in `height` rows.
fn pick<'a, 'b>(drawings: &'b [Drawing<'a>], shape: f64, height: usize) -> Option<&'b Drawing<'a>> {
    drawings
        .iter()
        .filter(|drawing| drawing.rows < height)
        .min_by(|a, b| (a.shape - shape).abs().total_cmp(&(b.shape - shape).abs()))
}

/// Lines kept free under the banner for the first prompt, so drawing it doesn't scroll the banner
/// out from under its playback.
const PROMPT_ROOM: usize = 8;

/// The banner playing on behind the first prompt, which [`highlight`] replays and [`settle`] stops.
static PLAYING: std::sync::Mutex<Option<(std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>)>> =
    std::sync::Mutex::new(None);

/// Start the banner. Where the terminal can say where its cursor is, the banner plays on behind
/// whatever comes next until [`settle`]; otherwise it plays through here, and a keypress jumps to
/// its end. It starts in `language`'s color. Returns false, drawing nothing, when the terminal
/// is too small for it.
pub fn play(language: &str) -> bool {
    let Some(data) = load() else {
        return false;
    };
    if let Some(index) = COLORS.iter().position(|(label, _)| *label == language) {
        COLOR.store(index, Ordering::Relaxed);
    }
    let (columns, rows) = terminal_size();
    let (index, behind) = {
        let drawings = drawings(&data);
        if drawings.iter().any(|drawing| drawing.columns + super::GUTTER > columns) {
            return false;
        }
        let shape = cell_shape().unwrap_or(DEFAULT_SHAPE);
        let nearest = |height| {
            pick(&drawings, shape, height)
                .and_then(|picked| drawings.iter().position(|drawing| std::ptr::eq(drawing, picked)))
        };
        match nearest(rows.saturating_sub(PROMPT_ROOM)) {
            Some(index) => (index, true),
            None => match nearest(rows) {
                Some(index) => (index, false),
                None => return false,
            },
        }
    };

    let mut stderr = std::io::stderr();
    let drawing = &drawings(&data)[index];
    let _ = write!(stderr, "{}", begin_block());
    let _ = write!(
        stderr,
        "{}",
        drawing.render(drawing.frames[0], &rail(), Colors::stderr())
    );
    if behind && let Some(top) = make_room(drawing.rows) {
        let (replay, replays) = std::sync::mpsc::channel();
        let player = std::thread::spawn(move || play_behind(&data, index, top, &replays));
        *PLAYING.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((replay, player));
        return true;
    }
    play_here(drawing);
    true
}

/// Snap a banner playing behind the prompts to its last frame and stop it.
pub fn settle() {
    let playing = PLAYING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    if let Some((stop, player)) = playing {
        drop(stop);
        let _ = player.join();
    }
}

/// Keep [`PROMPT_ROOM`] lines free below the banner, scrolling now if the screen is short of them,
/// and return the screen row the banner starts on.
fn make_room(rows: usize) -> Option<usize> {
    let mut stderr = std::io::stderr();
    let _ = write!(stderr, "{}\x1b[{PROMPT_ROOM}A", "\n".repeat(PROMPT_ROOM));
    let _ = stderr.flush();
    cursor_row()?.checked_sub(rows).filter(|&top| top > 0)
}

/// The rest of the frames, drawn at screen row `top` from another thread, starting over from the
/// first on each message in `replays` until it disconnects, which jumps to the last one.
fn play_behind(data: &[u8], index: usize, top: usize, replays: &std::sync::mpsc::Receiver<()>) {
    use std::sync::mpsc::RecvTimeoutError;

    let drawing = &drawings(data)[index];
    let (colors, rail) = (Colors::stderr(), rail());
    let size = terminal_size();
    let mut start = Instant::now();
    let last = drawing.frames.len() - 1;
    let mut shown = 0;
    loop {
        let message = if shown < last {
            replays.recv_timeout((start + due(shown + 1, last)).saturating_duration_since(Instant::now()))
        } else {
            replays.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let stop = matches!(message, Err(RecvTimeoutError::Disconnected));
        shown = match message {
            Ok(()) => {
                start = Instant::now();
                0
            }
            Err(RecvTimeoutError::Timeout) => shown + 1,
            Err(RecvTimeoutError::Disconnected) => last,
        };
        // A resized terminal rewraps or moves the lines, so the banner's row no longer holds it.
        if terminal_size() != size {
            return;
        }
        let mut stderr = std::io::stderr().lock();
        let _ = stderr.write_all(drawing.render_at(drawing.frames[shown], top, &rail, colors).as_bytes());
        let _ = stderr.flush();
        if stop {
            return;
        }
    }
}

/// The rest of the frames, drawn here before anything else, for terminals that won't say where the
/// cursor is or are too short to keep room for a prompt.
fn play_here(drawing: &Drawing) {
    let (colors, rail) = (Colors::stderr(), rail());
    let mut stderr = std::io::stderr();
    hide_cursor();
    let mut keys = Keys::watch();
    let start = Instant::now();
    let last = drawing.frames.len() - 1;
    for frame in 1..=last {
        let _ = stderr.flush();
        std::thread::sleep((start + due(frame, last)).saturating_duration_since(Instant::now()));
        // Rows wrap or scroll away in a terminal that shrank, so moving up would draw over the
        // wrong lines.
        let (columns, rows) = terminal_size();
        if drawing.columns + super::GUTTER > columns || drawing.rows >= rows {
            break;
        }
        let shown = if keys.as_mut().is_some_and(Keys::pressed) {
            last
        } else {
            frame
        };
        let _ = write!(
            stderr,
            "\x1b[{}A{}",
            drawing.rows,
            drawing.render(drawing.frames[shown], &rail, colors)
        );
        if shown == last {
            break;
        }
    }
    drop(keys);
    show_cursor();
}

/// The columns [`super::usable`] allows and the terminal's rows.
fn terminal_size() -> (usize, usize) {
    let rows = console::Term::stderr().size_checked().map_or(24, |(rows, _)| rows);
    (super::usable(), usize::from(rows))
}

/// The terminal set to hand over keypresses as they come, without echoing them, so one can skip
/// the banner. Dropping it discards whatever was typed and restores the terminal.
#[cfg(unix)]
struct Keys {
    tty: std::fs::File,
}

/// The terminal's settings before [`Keys`] changed them, for the signal handler to restore.
#[cfg(unix)]
static ORIGINAL: std::sync::Mutex<Option<(i32, libc::termios)>> = std::sync::Mutex::new(None);

#[cfg(unix)]
impl Keys {
    fn watch() -> Option<Self> {
        use std::os::fd::AsRawFd;

        let tty = std::fs::OpenOptions::new().read(true).open("/dev/tty").ok()?;
        let fd = tty.as_raw_fd();
        // SAFETY: tcgetattr fills the termios it points to.
        let original = unsafe {
            let mut original: libc::termios = std::mem::zeroed();
            (libc::tcgetattr(fd, &mut original) == 0).then_some(original)?
        };
        let mut watching = original;
        // Ctrl+C still signals, since ISIG stays on.
        watching.c_lflag &= !(libc::ICANON | libc::ECHO);
        watching.c_cc[libc::VMIN] = 0;
        watching.c_cc[libc::VTIME] = 0;
        *ORIGINAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((fd, original));
        // SAFETY: fd is open and watching is a valid termios.
        if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &watching) } != 0 {
            restore_keys();
            return None;
        }
        Some(Self { tty })
    }

    fn pressed(&mut self) -> bool {
        use std::io::Read;
        self.tty.read(&mut [0; 16]).is_ok_and(|read| read > 0)
    }
}

#[cfg(unix)]
impl Drop for Keys {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        // SAFETY: the descriptor is open until self drops. Flushing drops the rest of an escape
        // sequence, which would otherwise reach the first prompt.
        unsafe { libc::tcflush(self.tty.as_raw_fd(), libc::TCIFLUSH) };
        restore_keys();
    }
}

/// Put back the terminal settings [`Keys`] changed, if it's watching.
#[cfg(unix)]
pub fn restore_keys() {
    let original = ORIGINAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some((fd, original)) = original {
        // SAFETY: the descriptor stays open while Keys holds it, and original came from tcgetattr.
        unsafe { libc::tcsetattr(fd, libc::TCSANOW, &original) };
    }
}

/// Windows plays the banner through.
#[cfg(not(unix))]
struct Keys;

#[cfg(not(unix))]
impl Keys {
    fn watch() -> Option<Self> {
        None
    }

    fn pressed(&mut self) -> bool {
        false
    }
}

#[cfg(not(unix))]
pub fn restore_keys() {}

/// A cell's height ÷ its width, from the pixel size the terminal reports.
#[cfg(unix)]
fn cell_shape() -> Option<f64> {
    window_pixels().or_else(ask_cell_pixels)
}

#[cfg(not(unix))]
fn cell_shape() -> Option<f64> {
    None
}

#[cfg(unix)]
fn window_pixels() -> Option<f64> {
    // SAFETY: TIOCGWINSZ fills the winsize it points to.
    let size = unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        (libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut size) == 0).then_some(size)?
    };
    if size.ws_xpixel == 0 || size.ws_ypixel == 0 || size.ws_col == 0 || size.ws_row == 0 {
        return None;
    }
    Some((f64::from(size.ws_ypixel) / f64::from(size.ws_row)) / (f64::from(size.ws_xpixel) / f64::from(size.ws_col)))
}

/// Ask the terminal for its cell size in pixels (`CSI 16 t`), for terminals that leave the window's
/// pixel size out of TIOCGWINSZ.
#[cfg(unix)]
fn ask_cell_pixels() -> Option<f64> {
    parse_cell_pixels(&ask(b"\x1b[16t", b't')?)
}

/// The screen row the cursor is on, counted from 1 (`CSI 6 n`).
#[cfg(unix)]
fn cursor_row() -> Option<usize> {
    parse_cursor_row(&ask(b"\x1b[6n", b'R')?)
}

#[cfg(not(unix))]
fn cursor_row() -> Option<usize> {
    None
}

/// Send the terminal `request` and read its reply, up to `end`. One that doesn't answer within 0.3
/// seconds gets none.
#[cfg(unix)]
fn ask(request: &[u8], end: u8) -> Option<String> {
    use std::io::Read;
    use std::os::fd::AsRawFd;

    let mut tty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .ok()?;
    let fd = tty.as_raw_fd();
    // SAFETY: tcgetattr fills the termios it points to, and the original settings are restored
    // before returning.
    let original = unsafe {
        let mut original: libc::termios = std::mem::zeroed();
        (libc::tcgetattr(fd, &mut original) == 0).then_some(original)?
    };
    let mut raw = original;
    // SAFETY: raw is a valid termios.
    unsafe { libc::cfmakeraw(&mut raw) };
    raw.c_cc[libc::VMIN] = 0;
    raw.c_cc[libc::VTIME] = 3;
    // SAFETY: fd is open and raw is a valid termios.
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } != 0 {
        return None;
    }
    let mut reply = Vec::new();
    if tty.write_all(request).and_then(|()| tty.flush()).is_ok() {
        let mut buffer = [0; 32];
        while reply.len() < 64 && reply.last() != Some(&end) {
            match tty.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => reply.extend_from_slice(&buffer[..read]),
            }
        }
    }
    // SAFETY: fd is still open and original came from tcgetattr.
    unsafe { libc::tcsetattr(fd, libc::TCSANOW, &original) };
    Some(String::from_utf8_lossy(&reply).into_owned())
}

/// The row in a `CSI row ; column R` reply.
#[cfg(any(unix, test))]
fn parse_cursor_row(reply: &str) -> Option<usize> {
    let fields = &reply[reply.rfind("\x1b[")? + 2..];
    fields[..fields.find('R')?].split_once(';')?.0.parse().ok()
}

/// The shape in a `CSI 6 ; height ; width t` reply.
#[cfg(any(unix, test))]
fn parse_cell_pixels(reply: &str) -> Option<f64> {
    let fields = &reply[reply.find("\x1b[6;")? + 4..];
    let (height, width) = fields[..fields.find('t')?].split_once(';')?;
    let (height, width) = (height.parse::<f64>().ok()?, width.parse::<f64>().ok()?);
    (height > 0.0 && width > 0.0).then(|| height / width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Vec<u8> {
        load().unwrap()
    }

    #[test]
    fn every_drawing_has_whole_frames() {
        let data = data();
        let drawings = drawings(&data);
        assert_eq!(drawings.len(), 15);
        let end = drawings.last().and_then(|drawing| drawing.frames.last()).unwrap();
        assert_eq!(end.as_ptr_range().end, data.as_ptr_range().end);
        for drawing in &drawings {
            assert_eq!(drawing.frames.len(), 88);
        }
    }

    #[test]
    fn picks_the_nearest_shape_that_fits() {
        let data = data();
        let drawings = drawings(&data);
        assert_eq!(pick(&drawings, 2.0, 50).unwrap().shape, 2.0);
        assert_eq!(pick(&drawings, 2.45, 50).unwrap().shape, 2.4);
        assert_eq!(pick(&drawings, 9.0, 50).unwrap().shape, 4.0);
        assert_eq!(pick(&drawings, 1.0, 20).unwrap().rows, 19);
        assert!(pick(&drawings, 2.0, 12).is_none());
    }

    #[test]
    fn renders_dim_runs_and_trims_trailing_blanks() {
        let drawing = Drawing {
            rows: 1,
            columns: 5,
            shape: 2.0,
            frames: Vec::new(),
        };
        let frame = [3, 3, 2, 1, 0, 0xff, 0x01, 0x80, b'L', b' '];
        assert_eq!(
            drawing.render(&frame, "|", Colors::Ansi),
            "|  \x1b[2m⣿⠁\x1b[22m⢀\x1b[2mL\x1b[0m\x1b[K\n"
        );
        assert_eq!(drawing.render(&frame, "|", Colors::Plain), "|  ⣿⠁⢀L\x1b[K\n");
    }

    #[test]
    fn stamps_the_running_version_over_the_drawn_one() {
        let mut kinds = vec![0, 1, 1, 1, 1, 1, 0, 0, 2];
        let mut codes = b" 0.4.0  \x01".to_vec();
        stamp_version(&mut kinds, &mut codes, b"0.10.2");
        assert_eq!(codes, b" 0.10.2 \x01");
        assert_eq!(kinds, [0, 1, 1, 1, 1, 1, 1, 0, 2]);

        let mut braille = b"0.4.0".to_vec();
        stamp_version(&mut [2; 5], &mut braille, b"9.9.9");
        assert_eq!(braille, b"0.4.0");
    }

    #[test]
    fn the_last_frame_shows_the_running_version() {
        let data = data();
        let drawings = drawings(&data);
        let drawing = pick(&drawings, 2.0, 50).unwrap();
        let text = drawing.render(drawing.frames.last().unwrap(), "", Colors::Plain);
        assert!(
            text.contains(&format!("Laravel CLI {}", env!("CARGO_PKG_VERSION"))),
            "{text}"
        );
    }

    #[test]
    fn draws_a_frame_in_place_without_moving_the_cursor() {
        let drawing = Drawing {
            rows: 2,
            columns: 1,
            shape: 2.0,
            frames: Vec::new(),
        };
        assert_eq!(
            drawing.render_at(&[0, 2, b' ', 0x01], 5, "|", Colors::Plain),
            "\x1b7\x1b[5;1H|  \x1b[K\x1b[6;1H|  ⠁\x1b[K\x1b8"
        );
    }

    #[test]
    fn parses_the_cursor_position_reply() {
        assert_eq!(parse_cursor_row("\x1b[31;1R"), Some(31));
        assert_eq!(parse_cursor_row("\x1b[6;36;16t\x1b[4;12R"), Some(4));
        assert_eq!(parse_cursor_row(""), None);
    }

    #[test]
    fn frames_ease_out_over_the_duration() {
        let times: Vec<Duration> = (0..=87).map(|frame| due(frame, 87)).collect();
        assert_eq!(times[0], Duration::ZERO);
        assert_eq!(times[87], DURATION);
        let gaps: Vec<Duration> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(gaps.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn parses_the_cell_size_reply() {
        assert_eq!(parse_cell_pixels("\x1b[6;36;16t"), Some(2.25));
        assert_eq!(parse_cell_pixels("\x1b[6;0;16t"), None);
        assert_eq!(parse_cell_pixels(""), None);
    }
}
