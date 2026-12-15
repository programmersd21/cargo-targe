// turning sizes into a table. pure rendering, so snapshot tests need no terminal.

use serde::Serialize;

// our own types and colour config
use crate::diff::DiffResult;
use crate::model::Snapshot;
use crate::size::{format_change, format_size};
use crate::style::{self, RenderConfig};

// maximum width of the cyan size bar, in characters
const BAR_WIDTH: usize = 12;
// eighth-block characters for smooth unicode bars
const EIGHTHS: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];

// columns we might print, in order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Column {
    // package name, bold
    Package,
    // current size, right aligned
    Size,
    // cyan bar against the largest visible row
    Bar,
    // signed change, red for growth and green for shrinkage
    Change,
    // proven reason, dim
    Why,
}

// column labels and alignment rules
impl Column {
    // header text for this column
    fn header(self) -> &'static str {
        // match every column
        match self {
            // left aligned name
            Column::Package => "package",
            // right aligned size
            Column::Size => "size",
            // no header for the bar, it sits between the numbers
            Column::Bar => "",
            // right aligned change
            Column::Change => "change",
            // left aligned reason
            Column::Why => "why",
        }
    }

    // whether numbers in this column hug the right edge
    fn right_aligned(self) -> bool {
        // only the numeric columns
        matches!(self, Column::Size | Column::Change)
    }
}

// one rendered row, with ansi already applied where allowed
struct Row {
    // bold package name
    package: String,
    // formatted size
    size: String,
    // cyan bar
    bar: String,
    // signed change, empty in plain mode
    change: String,
    // proven reason, empty when we cannot tell
    why: String,
}

// pull one cell out of a rendered row
impl Row {
    // pick the cell text for one column
    fn cell(&self, column: Column) -> &str {
        // straight mapping, no cleverness
        match column {
            // package name
            Column::Package => &self.package,
            // size
            Column::Size => &self.size,
            // bar
            Column::Bar => &self.bar,
            // change
            Column::Change => &self.change,
            // why
            Column::Why => &self.why,
        }
    }
}

// the 'right now' table, biggest row on top
pub fn plain_text(snapshot: &Snapshot, top: Option<usize>, config: RenderConfig) -> String {
    // do not mutate the caller's packages
    let mut packages = snapshot.packages.clone();
    // remember total count before --top truncation
    let total_count = packages.len();
    // sort biggest first, name breaks ties so the order stays stable
    packages.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
    // --top n, if asked
    if let Some(limit) = top {
        // everything after n goes
        packages.truncate(limit);
    }
    // first-run state, with the next command to run
    if packages.is_empty() {
        // no packages at all is not a table, it is a friendly nudge
        return empty_state(config.color, &snapshot.profile);
    }
    // largest visible size sets the bar scale
    let max = packages.iter().map(|pkg| pkg.size).max().unwrap_or(0);
    // build the cells
    let rows: Vec<Row> = packages
        .iter()
        .map(|pkg| Row {
            // bold name
            package: style::paint(config.color, style::PACKAGE, &pkg.name),
            // human size
            size: format_size(pkg.size),
            // bar against the biggest row
            bar: paint_bar(config, u128::from(pkg.size), u128::from(max)),
            // no change column in plain mode
            change: String::new(),
            // no why column in plain mode
            why: String::new(),
        })
        .collect();
    // columns for plain mode
    let columns = [Column::Package, Column::Size, Column::Bar];
    // header on the left, total on the right
    let header = header_line(
        &snapshot.profile,
        format_size(snapshot.total),
        None,
        snapshot.partial,
        false,
        config,
    );
    // put it together, with a dim hint if --top hid rows
    let mut out = format!("{header}\n\n{}\n", render_table(&columns, &rows, config));
    if packages.len() < total_count {
        let hidden = total_count - packages.len();
        let note = format!("  ... and {hidden} more");
        out.push_str(&format!(
            "{}\n",
            style::paint(config.color, style::DIM, &note)
        ));
    }
    out
}

// the before/after table, with change and why
pub fn diff_text(
    result: &DiffResult,
    profile: &str,
    top: Option<usize>,
    partial: bool,
    rustc_differs: bool,
    config: RenderConfig,
) -> String {
    // --top n, if asked
    let mut rows = result.rows.clone();
    // remember total count before --top truncation
    let total_count = rows.len();
    // rows already come sorted by size of change
    if let Some(limit) = top {
        // keep the biggest changes only
        rows.truncate(limit);
    }
    // empty diff, still worth a friendly hint
    if rows.is_empty() {
        // no packages on either side
        return empty_state(config.color, profile);
    }
    // bars follow the biggest absolute change
    let max = rows
        .iter()
        .map(|row| row.change.unsigned_abs())
        .max()
        .unwrap_or(0);
    // build the cells
    let rendered: Vec<Row> = rows
        .into_iter()
        .map(|row| {
            // growth red, shrinkage green, zero stays plain
            let change_style = if row.change > 0 {
                // grew
                style::GROWTH
            } else if row.change < 0 {
                // shrank
                style::SHRINK
            } else {
                // no change, no colour
                anstyle::Style::new()
            };
            // formatted and coloured signed change
            let change = style::paint(config.color, change_style, &format_change(row.change));
            // bold package name
            let package = style::paint(config.color, style::PACKAGE, &row.package);
            // dim reason, or empty cell
            let why = style::paint(config.color, style::DIM, &row.why);
            // fill the row
            Row {
                // name
                package,
                // after size
                size: format_size(row.after),
                // bar of the absolute change
                bar: paint_bar(config, row.change.unsigned_abs(), max),
                // signed change
                change,
                // proven reason
                why,
            }
        })
        .collect();
    // columns for diff mode
    let columns = [
        Column::Package,
        Column::Size,
        Column::Bar,
        Column::Change,
        Column::Why,
    ];
    // header carries before -> after plus the signed total change
    let header = header_line(
        profile,
        format!(
            "{} -> {}",
            format_size(result.total_before),
            format_size(result.total_after)
        ),
        Some(result.total_change),
        partial,
        rustc_differs,
        config,
    );
    // put it together, with a dim hint if --top hid rows
    let mut out = format!(
        "{header}\n\n{}\n",
        render_table(&columns, &rendered, config)
    );
    if rendered.len() < total_count {
        let hidden = total_count - rendered.len();
        let note = format!("  ... and {hidden} more");
        out.push_str(&format!(
            "{}\n",
            style::paint(config.color, style::DIM, &note)
        ));
    }
    out
}

// first-run line with the next command to run
fn empty_state(color: bool, profile: &str) -> String {
    // explain what is empty and what to do next
    let line =
        format!("nothing in {profile} yet. try `cargo build`, then `cargo targe save base.json`");
    // dim the hint, it is not data
    format!("{}\n", style::paint(color, style::DIM, &line))
}

// top line: cargo targe · profile on the left, totals on the right
#[allow(clippy::too_many_arguments)]
fn header_line(
    profile: &str,
    totals: String,
    change: Option<i128>,
    partial: bool,
    rustc_differs: bool,
    config: RenderConfig,
) -> String {
    // cargo-style green bold title, dim profile
    let left = format!(
        "{} {}",
        style::paint(config.color, style::HEADER, "cargo targe"),
        style::paint(config.color, style::DIM, &format!("· {profile}"))
    );
    // signed total change, red for growth and green for shrinkage
    let signed = change.map(|value| {
        // colour the sign too, + and - are always there
        let chosen = if value > 0 {
            // grew
            style::GROWTH
        } else if value < 0 {
            // shrank
            style::SHRINK
        } else {
            // unchanged
            anstyle::Style::new()
        };
        // format and colour
        style::paint(config.color, chosen, &format_change(value))
    });
    // build the right side
    let mut right = totals;
    // append the signed delta when this is a diff
    if let Some(signed) = signed {
        // two spaces between total and delta
        right.push_str("  ");
        right.push_str(&signed);
    }
    // partial data is not trustworthy, mark it visibly
    if partial {
        // dim marker
        right.push_str(&style::paint(config.color, style::DIM, " (partial)"));
    }
    // different rustc gets a dim note too
    if rustc_differs {
        // dim marker
        right.push_str(&style::paint(config.color, style::DIM, " (rustc differs)"));
    }
    // fit both sides into the terminal width without wrapping
    fit_header(&left, &right, config.width)
}

// squeeze the header into one line, dropping the right side if truly tiny
fn fit_header(left: &str, right: &str, width: usize) -> String {
    // visible lengths, ansi codes do not take up columns
    let left_len = visible_len(left);
    // same for the right side
    let right_len = visible_len(right);
    // need at least two spaces between them
    if left_len + 2 + right_len <= width {
        // pad between left and right so the totals hug the right edge
        let pad = width - left_len - right_len;
        // join with spaces
        return format!("{left}{}{right}", " ".repeat(pad));
    }
    // narrow terminal, put a single space between if that fits
    if left_len + 1 + right_len <= width {
        // one space is enough
        return format!("{left} {right}");
    }
    // right side is the important number, so trim the left label first
    let available = width.saturating_sub(right_len + 2);
    // truncate by visible characters, keeping ansi intact
    let trimmed = truncate_visible(left, available);
    // if even that cannot fit, drop the right side entirely
    if visible_len(&trimmed) + 2 + right_len <= width {
        // pad out to the full width
        let pad = width - visible_len(&trimmed) - right_len;
        // done
        return format!("{trimmed}{}{right}", " ".repeat(pad));
    }
    // last resort, just the right side
    right.to_string()
}

// render the table, dropping bars then why when the terminal gets narrow
fn render_table(columns: &[Column], rows: &[Row], config: RenderConfig) -> String {
    // start with all columns
    let mut active: Vec<Column> = columns.to_vec();
    // loop until the widest row fits, or we run out of things to drop
    loop {
        // build the lines for this column set
        let lines = table_lines(&active, rows, config.color);
        // widest visible line decides whether we fit
        let widest = lines
            .iter()
            .map(|line| visible_len(line))
            .max()
            .unwrap_or(0);
        // drop bars first, then why, never wrap
        if widest <= config.width || active.len() <= 2 {
            // good enough, or nothing left to drop
            return lines.join("\n");
        }
        // bars go first, they are decoration
        if let Some(pos) = active.iter().position(|col| *col == Column::Bar) {
            // remove the bar column and try again
            active.remove(pos);
            continue;
        }
        // then the why column goes
        if let Some(pos) = active.iter().position(|col| *col == Column::Why) {
            // remove why and try again
            active.remove(pos);
            continue;
        }
        // no more columns to drop, return what we have
        return lines.join("\n");
    }
}

// build header plus each row as one padded string
fn table_lines(columns: &[Column], rows: &[Row], color: bool) -> Vec<String> {
    // work out the width of each column in visible characters
    let widths: Vec<usize> = columns
        .iter()
        .map(|column| {
            // header plus every cell in this column
            std::iter::once(column.header().len())
                .chain(rows.iter().map(|row| visible_len(row.cell(*column))))
                .max()
                .unwrap_or(0)
        })
        .collect();
    // header first, green and bold like cargo's output
    let plain_header = format_line(
        columns,
        &columns
            .iter()
            .map(|c| c.header().to_string())
            .collect::<Vec<_>>(),
        &widths,
    );
    // only colour when the renderer says so
    let header = style::paint(color, style::HEADER, plain_header.trim_end());
    // header line, indented two spaces
    let mut lines = vec![format!("  {header}")];
    // one line per row
    for row in rows {
        // cells in column order
        let cells: Vec<String> = columns.iter().map(|c| row.cell(*c).to_string()).collect();
        // pad and join, then indent
        let line = format!("  {}", format_line(columns, &cells, &widths).trim_end());
        // never wrap, already truncated if needed
        lines.push(line);
    }
    // all the lines
    lines
}

// pad one line of cells to the column widths, two spaces between columns
fn format_line(columns: &[Column], cells: &[String], widths: &[usize]) -> String {
    // pad each cell according to its column
    cells
        .iter()
        .enumerate()
        .map(|(index, cell)| {
            // width of this column
            let width = widths.get(index).copied().unwrap_or(0);
            // visible length ignores ansi codes
            let pad = width.saturating_sub(visible_len(cell));
            // numbers go right, words go left
            if columns.get(index).is_some_and(|col| col.right_aligned()) {
                // leading spaces, then the coloured text
                format!("{}{cell}", " ".repeat(pad))
            } else {
                // coloured text, then trailing spaces
                format!("{cell}{}", " ".repeat(pad))
            }
        })
        // two spaces between columns
        .collect::<Vec<_>>()
        .join("  ")
}

// cyan bar sized against the largest visible row
fn paint_bar(config: RenderConfig, value: u128, max: u128) -> String {
    // zero max means no bars anywhere, avoid division by zero
    if max == 0 {
        // blank column
        return String::new();
    }
    // scale to eighths of a character, capped at the bar width
    let eighths = ((value * (BAR_WIDTH * 8) as u128) / max).min(BAR_WIDTH as u128 * 8) as usize;
    // build the bar string
    let bar: String = if config.ascii {
        // ASCII bars for terminals that probably cannot do block glyphs
        let full = eighths / 8;
        // round up a partial block so small rows still show something
        let extra = if eighths % 8 >= 4 { 1 } else { 0 };
        // hashes for the filled part
        "#".repeat((full + extra).min(BAR_WIDTH))
    } else {
        // full blocks plus one eighth-block fraction
        let full = eighths / 8;
        // fractional character at the end
        let fraction = EIGHTHS[eighths % 8];
        // pad to a fixed bar width so columns stay straight
        let mut text = "█".repeat(full);
        // only add the fractional glyph if there is room
        if full < BAR_WIDTH && fraction != ' ' {
            // tiny remainder
            text.push(fraction);
        }
        // pad with spaces to the full width
        text
    };
    // visible width of the bar, to pad ASCII to the same width
    let pad = BAR_WIDTH.saturating_sub(visible_len(&bar));
    // colour only the bar itself, not the padding
    let painted = style::paint(config.color, style::BAR, &bar);
    // trailing spaces stay outside the ansi codes
    format!("{painted}{}", " ".repeat(pad))
}

// count visible characters, ignoring ansi escape sequences
fn visible_len(text: &str) -> usize {
    // walk chars, skip CSI sequences
    let mut len = 0;
    // peekable so we can spot '[' after ESC
    let mut chars = text.chars().peekable();
    // one char at a time
    while let Some(ch) = chars.next() {
        // start of an ansi sequence
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            // consume '['
            chars.next();
            // consume until the final letter
            for code in chars.by_ref() {
                // end of the CSI sequence
                if code.is_ascii_alphabetic() {
                    // done with this sequence
                    break;
                }
            }
        } else {
            // an ordinary visible character
            len += 1;
        }
    }
    // total visible width
    len
}

// truncate to a visible character count without cutting ansi sequences
fn truncate_visible(text: &str, max: usize) -> String {
    // keep whole ansi sequences and only count visible chars
    let mut out = String::new();
    // visible chars kept so far
    let mut visible = 0;
    // peekable to spot CSI sequences
    let mut chars = text.chars().peekable();
    // walk the whole string
    while let Some(ch) = chars.next() {
        // an ansi sequence, keep it only if we still have room
        if ch == '\x1b' && chars.peek() == Some(&'[') {
            // start capturing the sequence
            let mut seq = String::from("\x1b[");
            // consume '['
            chars.next();
            // consume the rest
            for code in chars.by_ref() {
                // include this char
                seq.push(code);
                // final letter ends it
                if code.is_ascii_alphabetic() {
                    // done
                    break;
                }
            }
            // only keep styling when there is still text to style
            if visible < max {
                // copy the sequence
                out.push_str(&seq);
            }
        } else if visible < max {
            // an ordinary char, keep it
            out.push(ch);
            // one more visible character
            visible += 1;
        } else {
            // we hit the limit, stop
            break;
        }
    }
    // possibly unbalanced ansi, so reset at the end if needed
    out
}

// json wrapper so 'partial' sits next to the diff fields
#[derive(Serialize)]
struct DiffOutput<'a> {
    // same partial flag as the text output
    partial: bool,
    // flatten so rows and totals stay at the top level
    #[serde(flatten)]
    // the diff itself, borrowed
    diff: &'a DiffResult,
}

// --json for diff, with --top respected just like text
pub fn diff_json(
    result: &DiffResult,
    top: Option<usize>,
    partial: bool,
) -> Result<String, serde_json::Error> {
    // do not mutate the caller's rows
    let mut trimmed = result.clone();
    // --top n, if asked
    if let Some(limit) = top {
        // chop the copy
        trimmed.rows.truncate(limit);
    }
    // wrap it up
    let output = DiffOutput {
        // partial flag
        partial,
        // diff data
        diff: &trimmed,
    };
    // let the caller deal with serialization errors instead of printing "{}"
    serde_json::to_string_pretty(&output)
}

// snapshot-style tests for the renderer, no terminal needed
#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::diff;
    use crate::model::{PackageData, SCHEMA_VERSION};

    // snapshot settings for tests, no terminal needed
    fn config(color: bool, ascii: bool, width: usize) -> RenderConfig {
        // plain settings
        RenderConfig {
            color,
            ascii,
            width,
        }
    }

    // make a package row for tests
    fn pkg(name: &str, size: u64) -> PackageData {
        // fill in the boring fields
        PackageData {
            // name
            name: name.to_string(),
            // size
            size,
            // versions
            versions: vec![],
            // features
            features: vec![],
        }
    }

    // make a snapshot for tests
    fn snapshot(total: u64, packages: Vec<PackageData>) -> Snapshot {
        // boring defaults except the bits the test cares about
        Snapshot {
            // schema
            schema_version: SCHEMA_VERSION,
            // compiler
            rustc: "rustc 1.100.1".to_string(),
            // dev profile
            profile: "dev".to_string(),
            // host build
            target_triple: None,
            // caller's total
            total,
            // complete data
            partial: false,
            // caller's rows
            packages,
        }
    }

    // wide coloured diff, the main look
    #[test]
    fn wide_coloured_diff() {
        // before and after snapshots
        let before = snapshot(
            100 * 1024 * 1024,
            vec![
                pkg("incremental", 40 * 1024 * 1024),
                pkg("tokio", 30 * 1024 * 1024),
                pkg("syn", 30 * 1024 * 1024),
            ],
        );
        // tokio grew, syn shrank
        let after = snapshot(
            140 * 1024 * 1024,
            vec![
                pkg("incremental", 80 * 1024 * 1024),
                pkg("tokio", 50 * 1024 * 1024),
                pkg("syn", 10 * 1024 * 1024),
            ],
        );
        // diff them
        let result = diff(&before, &after);
        // render wide with colour
        let text = diff_text(&result, "dev", None, false, false, config(true, false, 100));
        // header has green bold cargo targe
        assert!(text.contains(&format!("{}", style::HEADER)));
        // growth is red with a plus
        assert!(text.contains("+40.0 MiB") && text.contains(&format!("{}", style::GROWTH)));
        // shrinkage is green with a minus
        assert!(text.contains("-20.0 MiB") && text.contains(&format!("{}", style::SHRINK)));
        // cyan bars
        assert!(text.contains(&format!("{}", style::BAR)));
        // no line wraps
        assert!(text.lines().all(|line| visible_len(line) <= 100));
    }

    // narrow terminal drops bars first, then why
    #[test]
    fn narrow_drops_bars_then_why() {
        // snapshot with a long reason
        let before = snapshot(100, vec![pkg("syn", 100)]);
        let after = snapshot(
            200,
            vec![PackageData {
                name: "syn".into(),
                size: 200,
                versions: vec!["2.0.1".into(), "3.0.0".into()],
                features: vec!["full".into()],
            }],
        );
        // diff them
        let result = diff(&before, &after);
        // medium width: bars gone, why still there
        let medium = diff_text(&result, "dev", None, false, false, config(false, false, 85));
        // no bar glyphs
        assert!(!medium.contains('█'));
        // why still present
        assert!(medium.contains("versions:"));
        // very narrow: why gone too
        let tiny = diff_text(&result, "dev", None, false, false, config(false, false, 60));
        // no reason column
        assert!(!tiny.contains("versions:"));
        // nothing wraps
        assert!(tiny.lines().all(|line| visible_len(line) <= 60));
    }

    // no colour means no ansi bytes at all
    #[test]
    fn no_color_output_is_plain() {
        // one package
        let snap = snapshot(1024, vec![pkg("syn", 1024)]);
        // render with colour off
        let text = plain_text(&snap, None, config(false, false, 80));
        // no escape codes
        assert!(!text.contains('\x1b'));
        // still has the header and the row
        assert!(text.contains("cargo targe · dev"));
        assert!(text.contains("syn"));
    }

    // ascii mode uses hashes instead of block glyphs
    #[test]
    fn ascii_bars() {
        // one package
        let snap = snapshot(1024 * 1024, vec![pkg("syn", 1024 * 1024)]);
        // render in ascii mode
        let text = plain_text(&snap, None, config(false, true, 80));
        // hashes present
        assert!(text.contains('#'));
        // no unicode blocks
        assert!(!text.contains('█') && !text.contains('▏'));
    }

    // empty state prints the next command
    #[test]
    fn empty_state_hints_next_command() {
        // no packages
        let snap = snapshot(0, vec![]);
        // render it
        let text = plain_text(&snap, None, config(false, false, 80));
        // friendly hint with the commands
        assert!(text.contains("cargo build"));
        assert!(text.contains("cargo targe save base.json"));
    }

    // error rendering has colour only when enabled, and always names the path
    #[test]
    fn error_output() {
        // simulate main's error line
        let rendered = format!(
            "error: {}",
            style::paint(true, style::ERROR, "i could not read snapshot base.json")
        );
        // contains the path
        assert!(rendered.contains("base.json"));
        // and ansi when colour is on
        assert!(rendered.contains('\x1b'));
        // plain version has no ansi
        let plain = format!(
            "error: {}",
            style::paint(false, style::ERROR, "i could not read snapshot base.json")
        );
        assert_eq!(plain, "error: i could not read snapshot base.json");
    }

    // json rendering should hand errors back instead of printing "{}"
    #[test]
    fn diff_json_returns_a_result() {
        // small snapshot pair
        let snap = snapshot(100, vec![]);
        let result = diff(&snap, &snap);
        // contract: serialization errors are the caller's problem, not hidden
        let json: Result<String, serde_json::Error> = diff_json(&result, None, false);
        // and for these types it should succeed
        assert!(json.is_ok());
    }
}
