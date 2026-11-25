//! Terminal styling that matches Laravel Rust's console palette, since the CLI doesn't depend on the framework.

use std::fmt::Display;
use std::io::IsTerminal;

use clap::builder::styling::{Ansi256Color, Color, RgbColor, Style, Styles};

/// A role in console output, with the framework's Tailwind shade for each.
#[derive(Clone, Copy)]
pub enum Tone {
    /// blue-400, for `●`.
    Info,
    /// emerald-400, for `◆`.
    Success,
    /// amber-400, for `▲` and invalid prompt input.
    Warning,
    /// rose-400, for `■`.
    Error,
    /// sky-300, for commands and options.
    Accent,
    /// zinc-500, for placeholders.
    Muted,
}

impl Tone {
    const fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Info => (0x51, 0xa2, 0xff),
            Self::Success => (0x00, 0xd4, 0x92),
            Self::Warning => (0xff, 0xb9, 0x00),
            Self::Error => (0xff, 0x63, 0x7e),
            Self::Accent => (0x74, 0xd4, 0xff),
            Self::Muted => (0x71, 0x71, 0x7b),
        }
    }

    /// The nearest xterm 256-color index.
    const fn indexed(self) -> u8 {
        match self {
            Self::Info => 75,
            Self::Success => 42,
            Self::Warning => 214,
            Self::Error => 204,
            Self::Accent => 117,
            Self::Muted => 243,
        }
    }

    /// The nearest of the 16 ANSI colors.
    const fn ansi(self) -> u8 {
        match self {
            Self::Info => 4,
            Self::Success => 2,
            Self::Warning => 3,
            Self::Error => 1,
            Self::Accent => 6,
            Self::Muted => 8,
        }
    }

    fn color(self, colors: Colors) -> Color {
        match colors {
            Colors::Rgb => {
                let (red, green, blue) = self.rgb();
                Color::Rgb(RgbColor(red, green, blue))
            }
            Colors::Indexed => Color::Ansi256(Ansi256Color(self.indexed())),
            Colors::Plain | Colors::Ansi => Color::Ansi256(Ansi256Color(self.ansi())),
        }
    }

    /// `text` in this tone, or unchanged for plain output.
    pub fn paint(self, text: impl Display, colors: Colors) -> String {
        if matches!(colors, Colors::Plain) {
            return text.to_string();
        }
        let style = Style::new().fg_color(Some(self.color(colors)));
        format!("{style}{text}{style:#}")
    }
}

/// The colors a stream supports.
#[derive(Clone, Copy)]
pub enum Colors {
    Plain,
    Ansi,
    Indexed,
    Rgb,
}

impl Colors {
    fn detect(terminal: bool) -> Self {
        if !terminal || !color_allowed() {
            Self::Plain
        } else if std::env::var("COLORTERM").is_ok_and(|value| value == "truecolor" || value == "24bit") {
            Self::Rgb
        } else if std::env::var("TERM").is_ok_and(|term| term.contains("256color")) {
            Self::Indexed
        } else {
            Self::Ansi
        }
    }

    pub fn stdout() -> Self {
        Self::detect(std::io::stdout().is_terminal())
    }

    /// Plain while messages go to the agent log.
    pub fn stderr() -> Self {
        Self::detect(LOG.get().is_none() && std::io::stderr().is_terminal())
    }
}

/// Where messages go while an agent runs the CLI, instead of stderr.
static LOG: std::sync::OnceLock<std::sync::Mutex<std::fs::File>> = std::sync::OnceLock::new();

/// Send messages to `file` instead of stderr, without colors, markers, or spinners.
pub fn log_to(file: std::fs::File) {
    let _ = LOG.set(std::sync::Mutex::new(file));
}

/// Whether messages show markers, spinners, and boxes: on a terminal, outside agent runs.
fn styled() -> bool {
    LOG.get().is_none() && std::io::stderr().is_terminal() && !dumb()
}

/// Write one line of a message to stderr, or to the agent log.
fn line(text: std::fmt::Arguments) {
    match LOG.get() {
        Some(log) => {
            use std::io::Write;
            let mut log = log.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let _ = writeln!(log, "{text}");
        }
        None => eprintln!("{text}"),
    }
}

fn color_allowed() -> bool {
    std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty()) && !dumb()
}

fn dumb() -> bool {
    std::env::var_os("TERM").is_some_and(|value| value == "dumb")
}

/// Help styles for clap, matching the hand-written CLI help.
pub fn styles() -> Styles {
    let colors = Colors::stdout();
    let tone = |tone: Tone| Style::new().fg_color(Some(tone.color(colors)));
    Styles::styled()
        .header(Style::new().bold())
        .usage(Style::new().bold())
        .literal(tone(Tone::Accent))
        .placeholder(tone(Tone::Muted))
}

/// Print a neutral message on stderr. A first line followed by indented lines reads as a titled note.
pub fn info(message: impl Display) {
    status(Tone::Info, "●", message);
}

/// Print a success message on stderr.
pub fn success(message: impl Display) {
    status(Tone::Success, "◆", message);
}

/// Print a warning on stderr.
pub fn warn(message: impl Display) {
    status(Tone::Warning, "▲", message);
}

/// Print an error message on stderr.
pub fn error(message: impl Display) {
    status(Tone::Error, "■", message);
}

/// A terminal shows the marker, uncolored under `NO_COLOR`, and indents continuations under it.
/// Redirected output and `TERM=dumb` are plain text.
fn status(tone: Tone, marker: &str, message: impl Display) {
    let message = message.to_string();
    if !styled() {
        line(format_args!("{message}"));
        return;
    }
    let indented = message
        .lines()
        .map(|line| {
            if line.is_empty() {
                String::new()
            } else {
                format!("  {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let indented = indented.get(2..).unwrap_or_default();
    line(format_args!("{} {indented}", tone.paint(marker, Colors::stderr())));
}

/// How long something took, as `12.3ms` or `1.25s`, matching the framework's durations.
pub fn elapsed(duration: std::time::Duration) -> String {
    if duration < std::time::Duration::from_secs(1) {
        format!("{:.1}ms", duration.as_secs_f64() * 1000.0)
    } else {
        format!("{:.2}s", duration.as_secs_f64())
    }
}

/// `tone` as a `console` style for prompts and spinners, which write to stderr.
fn style(tone: Tone) -> console::Style {
    let colors = Colors::stderr();
    let style = console::Style::new().force_styling(!matches!(colors, Colors::Plain));
    match colors {
        Colors::Rgb => {
            let (red, green, blue) = tone.rgb();
            style.true_color(red, green, blue)
        }
        Colors::Indexed => style.color256(tone.indexed()),
        Colors::Plain | Colors::Ansi => style.color256(tone.ansi()),
    }
}

/// Uncolored text that keeps attributes such as dim and reverse while stderr shows colors.
fn plain() -> console::Style {
    console::Style::new().force_styling(!matches!(Colors::stderr(), Colors::Plain))
}

/// `text` with each line indented two spaces, in `style`.
fn indented(text: &str, style: &console::Style) -> String {
    let mut text = text.to_owned();
    if text.ends_with('\n') {
        text.push('\n');
    }
    text.lines().fold(String::new(), |mut output, line| {
        output.push_str(&format!("  {}\n", style.apply_to(line)));
        output
    })
}

/// The framework's prompt and spinner presentation, for the parts of `cliclack` the CLI uses.
///
/// Questions start with `›`, which is sky while active, zinc once answered, amber while invalid, and
/// rose when cancelled. Choices are indented two spaces, without rails. Finished spinners use the
/// message markers.
struct Theme;

pub fn install_theme() {
    cliclack::set_theme(Theme);
}

impl cliclack::Theme for Theme {
    fn bar_color(&self, state: &cliclack::ThemeState) -> console::Style {
        use cliclack::ThemeState;

        style(match state {
            ThemeState::Active => Tone::Accent,
            ThemeState::Submit => Tone::Muted,
            ThemeState::Error(_) => Tone::Warning,
            ThemeState::Cancel => Tone::Error,
        })
    }

    fn state_symbol(&self, state: &cliclack::ThemeState) -> String {
        self.bar_color(state).apply_to("›").to_string()
    }

    fn radio_symbol(&self, state: &cliclack::ThemeState, selected: bool) -> String {
        match state {
            cliclack::ThemeState::Active if selected => style(Tone::Accent).apply_to("●").to_string(),
            cliclack::ThemeState::Active => style(Tone::Muted).apply_to("○").to_string(),
            _ => String::new(),
        }
    }

    fn warning_symbol(&self) -> String {
        style(Tone::Warning).apply_to("▲").to_string()
    }

    fn error_symbol(&self) -> String {
        style(Tone::Error).apply_to("■").to_string()
    }

    fn active_symbol(&self) -> String {
        style(Tone::Success).apply_to("◆").to_string()
    }

    fn format_header(&self, state: &cliclack::ThemeState, prompt: &str) -> String {
        format!("{} {prompt}\n", self.state_symbol(state))
    }

    fn format_footer_with_message(&self, state: &cliclack::ThemeState, message: &str) -> String {
        match state {
            cliclack::ThemeState::Active if !message.is_empty() => {
                format!("  {}\n", style(Tone::Muted).apply_to(message))
            }
            cliclack::ThemeState::Error(error) if !error.is_empty() => {
                format!("  {} {error}\n", self.warning_symbol())
            }
            _ => String::new(),
        }
    }

    fn input_style(&self, state: &cliclack::ThemeState) -> console::Style {
        match state {
            cliclack::ThemeState::Cancel => plain().dim().strikethrough(),
            cliclack::ThemeState::Submit => plain().dim(),
            _ => plain(),
        }
    }

    fn placeholder_style(&self, state: &cliclack::ThemeState) -> console::Style {
        match state {
            cliclack::ThemeState::Cancel => plain().hidden(),
            _ => plain().dim(),
        }
    }

    fn cursor_with_style(&self, cursor: &cliclack::StringCursor, style: &console::Style) -> String {
        let (left, cursor, right) = cursor.split();
        format!(
            "{}{}{}",
            style.apply_to(left),
            plain().reverse().apply_to(cursor),
            style.apply_to(right)
        )
    }

    fn format_input(&self, state: &cliclack::ThemeState, cursor: &cliclack::StringCursor) -> String {
        let input_style = self.input_style(state);
        match state {
            cliclack::ThemeState::Active | cliclack::ThemeState::Error(_) => {
                indented(&self.cursor_with_style(cursor, &input_style), &console::Style::new())
            }
            _ => indented(&cursor.to_string(), &input_style),
        }
    }

    fn format_placeholder(&self, state: &cliclack::ThemeState, cursor: &cliclack::StringCursor) -> String {
        let placeholder_style = self.placeholder_style(state);
        match state {
            cliclack::ThemeState::Active | cliclack::ThemeState::Error(_) => indented(
                &self.cursor_with_style(cursor, &placeholder_style),
                &console::Style::new(),
            ),
            cliclack::ThemeState::Cancel => String::new(),
            cliclack::ThemeState::Submit => indented(&cursor.to_string(), &placeholder_style),
        }
    }

    fn format_confirm(&self, state: &cliclack::ThemeState, confirm: bool) -> String {
        let yes = self.radio_item(state, confirm, "Yes", "");
        let no = self.radio_item(state, !confirm, "No", "");
        let divider = match state {
            cliclack::ThemeState::Active => style(Tone::Muted).apply_to(" / ").to_string(),
            _ => String::new(),
        };
        format!(
            "  {}\n",
            format!("{}{divider}{}", yes.trim_end(), no.trim_end()).trim_end()
        )
    }

    fn format_select_item(&self, state: &cliclack::ThemeState, selected: bool, label: &str, hint: &str) -> String {
        match state {
            cliclack::ThemeState::Cancel | cliclack::ThemeState::Submit if !selected => String::new(),
            _ => format!("  {}\n", self.radio_item(state, selected, label, hint).trim_end()),
        }
    }

    fn format_progress_start(&self, template: &str, _grouped: bool, _last: bool) -> String {
        let spinner = match Colors::stderr() {
            Colors::Plain => String::new(),
            Colors::Rgb => {
                let (red, green, blue) = Tone::Accent.rgb();
                format!(".#{red:02x}{green:02x}{blue:02x}")
            }
            Colors::Indexed => format!(".{}", Tone::Accent.indexed()),
            Colors::Ansi => format!(".{}", Tone::Accent.ansi()),
        };
        format!("{{spinner:{spinner}}} {template}")
    }

    fn format_progress_with_state(
        &self,
        message: &str,
        _grouped: bool,
        _last: bool,
        state: &cliclack::ThemeState,
    ) -> String {
        use cliclack::ThemeState;

        let marker = match state {
            ThemeState::Active => return message.replace('{', "{{").replace('}', "}}"),
            ThemeState::Submit => self.active_symbol(),
            ThemeState::Cancel => self.warning_symbol(),
            ThemeState::Error(_) => self.error_symbol(),
        };
        format!("{marker} {}", message.replace('\n', "\n  "))
    }
}

/// Run one step of work behind a spinner, then replace the spinner with `◆ done` and how long it
/// took. Redirected output prints only the finished line. A failed step leaves no line, so its error
/// reads on its own.
pub fn task<T>(running: &str, done: &str, work: impl FnOnce() -> anyhow::Result<T>) -> anyhow::Result<T> {
    let started = std::time::Instant::now();
    let spinner = styled().then(|| {
        let spinner = cliclack::spinner();
        spinner.start(running);
        spinner
    });
    let result = work();
    let line = format!(
        "{done}  {}",
        Tone::Muted.paint(elapsed(started.elapsed()), Colors::stderr())
    );
    match (&result, spinner) {
        (Ok(_), Some(spinner)) => spinner.stop(line),
        (Err(_), Some(spinner)) => spinner.clear(),
        (Ok(_), None) => success(line),
        (Err(_), None) => {}
    }
    result
}

/// `text` in bold, or unchanged for plain output.
pub fn bold(text: &str, colors: Colors) -> String {
    match colors {
        Colors::Plain => text.to_owned(),
        _ => format!("\x1b[1m{text}\x1b[0m"),
    }
}

/// A boxed callout on stderr. Only the installer's closing message uses one; other output uses the
/// message markers. Redirected output and `TERM=dumb` print the label and lines without the box.
pub fn callout(label: &str, lines: &[String]) {
    if !styled() {
        line(format_args!("{label}\n"));
        for text in lines {
            line(format_args!("{text}"));
        }
        return;
    }
    let colors = Colors::stderr();
    let border = |text: &str| Tone::Success.paint(text, colors);
    let label_width = console::measure_text_width(label);
    let content_width = lines
        .iter()
        .map(|line| console::measure_text_width(line))
        .max()
        .unwrap_or_default();
    // Two spaces of padding on each side, and room for the label in the top border.
    let width = (content_width + 4).max(label_width + 4);
    let row = |line: &str| {
        let padding = " ".repeat(width - 4 - console::measure_text_width(line));
        self::line(format_args!("{}  {line}{padding}  {}", border("│"), border("│")));
    };

    eprintln!();
    eprintln!(
        "{} {} {}",
        border("┌"),
        bold(label, colors),
        border(&format!("{}┐", "─".repeat(width - label_width - 2)))
    );
    row("");
    for line in lines {
        row(line);
    }
    row("");
    eprintln!("{}", border(&format!("└{}┘", "─".repeat(width))));
}
