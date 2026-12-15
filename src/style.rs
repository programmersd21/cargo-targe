// all the colours live in this one file. 16-colour ansi only, so terminal themes win.

// cargo's green for headers, bold so it reads like cargo
pub const HEADER: anstyle::Style = anstyle::AnsiColor::Green
    .on_default()
    .effects(anstyle::Effects::BOLD);
// package names stand out without shouting
pub const PACKAGE: anstyle::Style = anstyle::Style::new().effects(anstyle::Effects::BOLD);
// growth is red, with + still there for people who cannot see colour
pub const GROWTH: anstyle::Style = anstyle::AnsiColor::Red.on_default();
// shrinkage is green, with - still there too
pub const SHRINK: anstyle::Style = anstyle::AnsiColor::Green.on_default();
// the little size bars
pub const BAR: anstyle::Style = anstyle::AnsiColor::Cyan.on_default();
// profile names, why text and secondary numbers
pub const DIM: anstyle::Style = anstyle::Style::new().effects(anstyle::Effects::DIMMED);
// errors are red and bold
pub const ERROR: anstyle::Style = anstyle::AnsiColor::Red
    .on_default()
    .effects(anstyle::Effects::BOLD);
// warnings are yellow, not quite an error
pub const WARN: anstyle::Style = anstyle::AnsiColor::Yellow.on_default();

// everything the pure renderer needs to know about the terminal
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderConfig {
    // emit ansi codes or keep it plain
    pub color: bool,
    // use '#' bars instead of unicode blocks
    pub ascii: bool,
    // terminal width in columns
    pub width: usize,
}

// --color, with auto doing the polite thing
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ColorMode {
    // decide from the terminal and env vars
    Auto,
    // force ansi codes even when piped
    Always,
    // never emit ansi codes
    Never,
}

// NO_COLOR is set to anything non-empty
pub fn no_color() -> bool {
    // empty NO_COLOR does not count
    std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty())
}

// TERM=dumb means no colours, no fancy glyphs and no spinner
pub fn dumb_term() -> bool {
    // exact match, that is what terminfo uses
    std::env::var("TERM").ok().as_deref() == Some("dumb")
}

// anstream's choice, with --color winning over the environment
pub fn stream_choice(mode: ColorMode) -> anstream::ColorChoice {
    // an explicit flag overrides NO_COLOR and TERM=dumb
    match mode {
        // force plain ansi codes so tests and pipes can see them
        ColorMode::Always => anstream::ColorChoice::AlwaysAnsi,
        // strip everything
        ColorMode::Never => anstream::ColorChoice::Never,
        // let anstream detect the terminal, but honour our two extra checks
        ColorMode::Auto => {
            // no colour or animation in these cases
            if no_color() || dumb_term() {
                // keep it plain
                anstream::ColorChoice::Never
            } else {
                // anstream also checks CLICOLOR, CI and non-terminal streams
                anstream::ColorChoice::Auto
            }
        }
    }
}

// read --color straight from argv before clap renders help
pub fn early_choice(args: &[String]) -> anstream::ColorChoice {
    // walk args looking for --color or --color=value
    let mut index = 0;
    // one arg at a time
    while index < args.len() {
        // the current argument
        let arg = args[index].as_str();
        // attached form, like --color=always
        if let Some(value) = arg.strip_prefix("--color=") {
            // map the value to an anstream choice
            return choice_from_word(value);
        }
        // separate form, like --color always
        if arg == "--color" {
            // look at the next argument if there is one
            return args
                .get(index + 1)
                .map(|value| choice_from_word(value))
                .unwrap_or_else(|| stream_choice(ColorMode::Auto));
        }
        // try the next argument
        index += 1;
    }
    // no explicit flag, let auto and the environment decide
    stream_choice(ColorMode::Auto)
}

// turn the --color word into an anstream choice
fn choice_from_word(value: &str) -> anstream::ColorChoice {
    // match the clap ValueEnum values
    match value {
        // force ansi codes
        "always" => anstream::ColorChoice::AlwaysAnsi,
        // strip everything
        "never" => anstream::ColorChoice::Never,
        // auto or anything else clap will reject later
        _ => stream_choice(ColorMode::Auto),
    }
}

// whether the pure renderer should emit ansi codes
pub fn render_color(mode: ColorMode, is_terminal: bool) -> bool {
    // explicit flag wins over everything
    match mode {
        // always ansi, even on a pipe
        ColorMode::Always => true,
        // never ansi, even on a tty
        ColorMode::Never => false,
        // auto needs a terminal and no env veto
        ColorMode::Auto => is_terminal && !no_color() && !dumb_term(),
    }
}

// use ASCII bars when the locale probably cannot show block characters
pub fn render_ascii(ascii: bool) -> bool {
    // explicit flag from the caller wins, otherwise sniff the locale
    ascii || dumb_term() || !utf8_locale()
}

// check the locale variables for utf-8
fn utf8_locale() -> bool {
    // unset means assume a modern utf-8 terminal
    let mut saw_locale = false;
    // LC_ALL beats the others, then LC_CTYPE, then LANG
    for key in ["LC_ALL", "LC_CTYPE", "LANG"] {
        // missing variables are fine
        let Ok(value) = std::env::var(key) else {
            continue;
        };
        // an empty value is like unset
        if value.is_empty() {
            continue;
        }
        // we saw at least one locale setting
        saw_locale = true;
        // look for utf-8 or utf8 in the encoding part
        if value.to_lowercase().contains("utf-8") || value.to_lowercase().contains("utf8") {
            // safe to use unicode blocks
            return true;
        }
        // first non-empty locale decides, no need to check the rest
        break;
    }
    // if nothing was set, assume utf-8; if a non-utf-8 one was set, use ascii
    !saw_locale
}

// terminal columns, with COLUMNS for scripts and 80 as a sane default
pub fn terminal_width() -> usize {
    // COLUMNS is set by most shells and by our tests
    std::env::var("COLUMNS")
        // parse it, ignore nonsense
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        // zero width would be nonsense
        .filter(|value| *value >= 20)
        // clap and cargo both assume 80 when they cannot tell
        .unwrap_or(80)
}

// wrap text in ansi codes when colour is on, leave it alone otherwise
pub fn paint(enabled: bool, style: anstyle::Style, text: &str) -> String {
    // anstyle's alternate flag prints the right reset code for this style
    // no point emitting ansi codes around an empty cell
    if enabled && !text.is_empty() {
        format!("{style}{text}{style:#}")
    } else {
        // no colour, or nothing to paint
        text.to_string()
    }
}

// checks on the colour switches
#[cfg(test)]
mod tests {
    // pull the style constants in
    use super::*;

    // explicit flags never depend on the environment
    #[test]
    fn explicit_flags_win() {
        // always beats NO_COLOR
        assert_eq!(
            stream_choice(ColorMode::Always),
            anstream::ColorChoice::AlwaysAnsi
        );
        // never beats CLICOLOR_FORCE
        assert_eq!(
            stream_choice(ColorMode::Never),
            anstream::ColorChoice::Never
        );
        // render_color follows the same rule
        assert!(render_color(ColorMode::Always, false));
        assert!(!render_color(ColorMode::Never, true));
    }

    // paint emits ansi only when asked
    #[test]
    fn paint_respects_the_switch() {
        // coloured header
        assert!(paint(true, HEADER, "package").contains("\x1b["));
        // plain header
        assert_eq!(paint(false, HEADER, "package"), "package");
    }
}
