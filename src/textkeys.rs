//! VS Code style keyboard commands for the Script Editor: move and copy lines, comment, indent and so on.
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange},
    Event, Id, Key, Modifiers, Ui,
};

const INDENT: &str = "    ";

/// Text and a selection, as byte offsets. `anchor` stays put while `cursor` moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub text: String,
    pub anchor: usize,
    pub cursor: usize,
}

impl Doc {
    pub fn new(text: &str, anchor: usize, cursor: usize) -> Self {
        Self {
            text: text.into(),
            anchor,
            cursor,
        }
    }
    fn lo(&self) -> usize {
        self.anchor.min(self.cursor)
    }
    fn hi(&self) -> usize {
        self.anchor.max(self.cursor)
    }
    fn line_start(&self, i: usize) -> usize {
        self.text[..i].rfind('\n').map_or(0, |p| p + 1)
    }
    fn line_end(&self, i: usize) -> usize {
        self.text[i..].find('\n').map_or(self.text.len(), |p| i + p)
    }
    /// How many bytes of spaces and tabs start the line that holds `i`.
    fn indent_len(&self, i: usize) -> usize {
        let s = self.line_start(i);
        let line = &self.text[s..self.line_end(s)];
        line.len() - line.trim_start_matches([' ', '\t']).len()
    }
    /// The whole lines the selection touches, without the newline after the last one.
    /// A selection that ends at the very start of a line leaves that line out.
    fn block(&self) -> (usize, usize) {
        let (lo, mut hi) = (self.lo(), self.hi());
        if hi > lo && self.line_start(hi) == hi {
            hi -= 1
        }
        (self.line_start(lo), self.line_end(hi))
    }
    fn multi_line(&self) -> bool {
        self.text[self.lo()..self.hi()].contains('\n')
    }
    fn set(&mut self, at: usize) {
        self.anchor = at;
        self.cursor = at
    }
    /// Replace several ranges at once (sorted, not overlapping) and keep the selection on the same text.
    fn apply(&mut self, changes: Vec<(usize, usize, String)>) {
        let map = |p: usize| {
            let mut out = p as isize;
            for (at, len, new) in &changes {
                let (at, len, n) = (*at, *len, new.len() as isize);
                if p >= at + len {
                    out += n - len as isize
                } else if p > at {
                    out += at as isize - p as isize + n
                }
            }
            out.max(0) as usize
        };
        let (a, c) = (map(self.anchor), map(self.cursor));
        for (at, len, new) in changes.iter().rev() {
            self.text.replace_range(*at..*at + *len, new)
        }
        (self.anchor, self.cursor) = (a.min(self.text.len()), c.min(self.text.len()));
    }
    /// Starts of the lines in the selected block.
    fn starts(&self) -> Vec<usize> {
        let (s, e) = self.block();
        std::iter::once(s)
            .chain(self.text[s..e].match_indices('\n').map(|(i, _)| s + i + 1))
            .collect()
    }

    /// Alt+Up / Alt+Down
    pub fn move_lines(&mut self, up: bool) -> bool {
        let (s, e) = self.block();
        let block = self.text[s..e].to_string();
        if up {
            if s == 0 {
                return false;
            }
            let ps = self.line_start(s - 1);
            let above = self.text[ps..s - 1].to_string();
            self.text.replace_range(ps..e, &format!("{block}\n{above}"));
            let d = s - ps;
            self.anchor -= d;
            self.cursor -= d;
        } else {
            if e == self.text.len() {
                return false;
            }
            let ne = self.line_end(e + 1);
            let below = self.text[e + 1..ne].to_string();
            self.text.replace_range(s..ne, &format!("{below}\n{block}"));
            let d = ne - e;
            self.anchor += d;
            self.cursor += d;
        }
        true
    }
    /// Shift+Alt+Up / Shift+Alt+Down: the selection ends up on the copy in that direction.
    pub fn copy_lines(&mut self, up: bool) {
        let (s, e) = self.block();
        let block = self.text[s..e].to_string();
        self.text.insert_str(e, &format!("\n{block}"));
        if !up {
            self.anchor += e - s + 1;
            self.cursor += e - s + 1;
        }
    }
    /// Ctrl+Shift+K. Returns what was removed, with its newline.
    pub fn delete_lines(&mut self) -> String {
        let (s, e) = self.block();
        let col = self.cursor - self.line_start(self.cursor);
        let removed = format!("{}\n", &self.text[s..e]);
        let (from, to) = if e < self.text.len() {
            (s, e + 1)
        } else {
            (s.saturating_sub(1), e)
        };
        self.text.replace_range(from..to, "");
        let ls = self.line_start(from.min(self.text.len()));
        let le = self.line_end(ls);
        let mut at = (ls + col).min(le);
        while !self.text.is_char_boundary(at) {
            at -= 1
        }
        self.set(at);
        removed
    }
    /// Ctrl+/: comment the lines out, or back in if they all already are.
    pub fn toggle_comment(&mut self) -> bool {
        let starts = self.starts();
        let lines: Vec<(usize, &str)> = starts
            .iter()
            .map(|&s| (s, &self.text[s..self.line_end(s)]))
            .filter(|(_, l)| !l.trim().is_empty())
            .collect();
        if lines.is_empty() {
            return false;
        }
        let ind = |l: &str| l.len() - l.trim_start_matches([' ', '\t']).len();
        let all = lines.iter().all(|(_, l)| l.trim_start().starts_with("//"));
        let min = lines.iter().map(|(_, l)| ind(l)).min().unwrap_or(0);
        let changes = lines
            .iter()
            .map(|&(s, l)| {
                if all {
                    let at = s + ind(l);
                    let len = if l[ind(l)..].starts_with("// ") { 3 } else { 2 };
                    (at, len, String::new())
                } else {
                    (s + min, 0, "// ".to_string())
                }
            })
            .collect();
        self.apply(changes);
        true
    }
    /// Tab: indent the selected lines, or put spaces up to the next tab stop.
    pub fn indent(&mut self) {
        if self.multi_line() {
            let changes = self
                .starts()
                .into_iter()
                .filter(|&s| s != self.line_end(s))
                .map(|s| (s, 0, INDENT.to_string()))
                .collect();
            return self.apply(changes);
        }
        let (lo, hi) = (self.lo(), self.hi());
        let col = self.text[self.line_start(lo)..lo].chars().count();
        let spaces = " ".repeat(4 - col % 4);
        self.text.replace_range(lo..hi, &spaces);
        self.set(lo + spaces.len());
    }
    /// Shift+Tab
    pub fn outdent(&mut self) {
        let changes = self
            .starts()
            .into_iter()
            .filter_map(|s| {
                let line = &self.text[s..self.line_end(s)];
                let n = if line.starts_with('\t') {
                    1
                } else {
                    line.len() - line.trim_start_matches(' ').len()
                }
                .min(4);
                (n > 0).then(|| (s, n, String::new()))
            })
            .collect();
        self.apply(changes)
    }
    /// Enter: keep the indentation, and add a level after an opening bracket.
    pub fn newline(&mut self) {
        let (lo, hi) = (self.lo(), self.hi());
        let ls = self.line_start(lo);
        let ind = self.text[ls..ls + self.indent_len(ls).min(lo - ls)].to_string();
        let before = self.text[ls..lo].trim_end();
        let after = self.text[hi..self.line_end(hi)].trim_start();
        let open = before.chars().last().filter(|c| "{([".contains(*c));
        let close = open.is_some_and(|o| {
            after.starts_with(match o {
                '{' => '}',
                '(' => ')',
                _ => ']',
            })
        });
        let mut insert = format!("\n{ind}");
        if open.is_some() {
            insert.push_str(INDENT)
        }
        let at = lo + insert.len();
        if close {
            insert.push_str(&format!("\n{ind}"))
        }
        self.text.replace_range(lo..hi, &insert);
        self.set(at);
    }
    /// Ctrl+Enter / Ctrl+Shift+Enter: start a new line below or above, wherever the cursor is.
    pub fn open_line(&mut self, above: bool) {
        let ls = self.line_start(self.cursor);
        let ind = self.text[ls..ls + self.indent_len(ls)].to_string();
        if above {
            self.text.insert_str(ls, &format!("{ind}\n"));
            self.set(ls + ind.len());
        } else {
            let le = self.line_end(self.cursor);
            let extra = if self.text[ls..le].trim_end().ends_with('{') {
                INDENT
            } else {
                ""
            };
            let insert = format!("\n{ind}{extra}");
            self.text.insert_str(le, &insert);
            self.set(le + insert.len());
        }
    }
    /// Home: to the first thing on the line, then to the very start.
    pub fn home(&mut self, extend: bool) {
        let ls = self.line_start(self.cursor);
        let first = ls + self.indent_len(ls);
        self.cursor = if self.cursor == first { ls } else { first };
        if !extend {
            self.anchor = self.cursor
        }
    }
    /// Ctrl+L: select the whole line, then the next one too.
    pub fn select_line(&mut self) {
        let (s, e) = self.block();
        let whole = self.lo() == s
            && self.hi() > s
            && (self.hi() == self.text.len() || self.line_start(self.hi()) == self.hi());
        let end = if whole && self.hi() < self.text.len() {
            self.line_end(self.hi())
        } else {
            e
        };
        self.anchor = s;
        self.cursor = (end + 1).min(self.text.len());
    }
    /// Backspace in the indentation takes away a whole level.
    pub fn backspace(&mut self) -> bool {
        if self.anchor != self.cursor {
            return false;
        }
        let ls = self.line_start(self.cursor);
        let lead = &self.text[ls..self.cursor];
        if lead.is_empty() || !lead.bytes().all(|b| b == b' ') {
            return false;
        }
        let n = match lead.len() % 4 {
            0 => 4,
            r => r,
        };
        self.text.replace_range(self.cursor - n..self.cursor, "");
        self.set(self.cursor - n);
        true
    }
    /// The line the cursor is on, with its newline, for copying when nothing is selected.
    pub fn line_text(&self) -> String {
        let (s, e) = self.block();
        format!("{}\n", &self.text[s..e])
    }
    /// Ctrl+] and Ctrl+[: indent or outdent the lines, wherever the cursor is.
    pub fn indent_lines(&mut self) {
        let changes = self
            .starts()
            .into_iter()
            .map(|s| (s, 0, INDENT.to_string()))
            .collect();
        self.apply(changes)
    }
}

/// The keys this module knows, shown in the Script Editor's help.
pub const HELP: &[(&str, &str)] = &[
    ("Alt+Up / Alt+Down", "move line(s)"),
    ("Shift+Alt+Up / Down", "copy line(s)"),
    ("Ctrl+Shift+K", "delete line(s)"),
    ("Ctrl+/", "comment / uncomment"),
    ("Tab / Shift+Tab", "indent / outdent"),
    ("Ctrl+] / Ctrl+[", "indent / outdent line(s)"),
    ("Ctrl+Enter", "new line below"),
    ("Ctrl+Shift+Enter", "new line above"),
    ("Ctrl+L", "select line"),
    (
        "Ctrl+C / Ctrl+X",
        "copy / cut line when nothing is selected",
    ),
    ("Home", "first character, then line start"),
    ("F8 / Shift+F8", "next / previous problem"),
    ("Ctrl+Space", "suggestions"),
    ("Ctrl+Z / Ctrl+Shift+Z", "undo / redo"),
];

fn byte_at(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |c| c.0)
}
fn char_at(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

/// Run the keys pressed this frame on the focused text box. Call before the text box is shown.
/// Returns true if the text changed.
pub fn keys(ui: &Ui, id: Id, text: &mut String) -> bool {
    if !ui.memory(|m| m.has_focus(id)) {
        return false;
    }
    let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) else {
        return false;
    };
    let Some(range) = state.cursor.char_range() else {
        return false;
    };
    let mut doc = Doc::new(
        text,
        byte_at(text, range.secondary.index),
        byte_at(text, range.primary.index),
    );
    let m = ui.input(|i| i.modifiers);
    // Exactly these modifiers: egui's own matching lets extra Shift or Alt through.
    let hit = |want: Modifiers, k: Key| {
        (m.alt, m.shift, m.command || m.ctrl) == (want.alt, want.shift, want.command || want.ctrl)
            && ui.input_mut(|i| i.consume_key(want, k))
    };
    let (cmd, shift, alt) = (Modifiers::COMMAND, Modifiers::SHIFT, Modifiers::ALT);
    let before = doc.clone();
    let mut clip = None;
    if hit(shift | alt, Key::ArrowUp) {
        doc.copy_lines(true)
    } else if hit(shift | alt, Key::ArrowDown) {
        doc.copy_lines(false)
    } else if hit(alt, Key::ArrowUp) {
        doc.move_lines(true);
    } else if hit(alt, Key::ArrowDown) {
        doc.move_lines(false);
    } else if hit(cmd | shift, Key::K) {
        doc.delete_lines();
    } else if hit(cmd, Key::Slash) {
        doc.toggle_comment();
    } else if hit(shift, Key::Tab) {
        doc.outdent()
    } else if hit(Modifiers::NONE, Key::Tab) {
        doc.indent()
    } else if hit(cmd, Key::CloseBracket) {
        doc.indent_lines()
    } else if hit(cmd, Key::OpenBracket) {
        doc.outdent()
    } else if hit(cmd | shift, Key::Enter) {
        doc.open_line(true)
    } else if hit(cmd, Key::Enter) {
        doc.open_line(false)
    } else if hit(Modifiers::NONE, Key::Enter) {
        doc.newline()
    } else if hit(Modifiers::NONE, Key::Home) {
        doc.home(false)
    } else if hit(shift, Key::Home) {
        doc.home(true)
    } else if hit(cmd, Key::L) {
        doc.select_line()
    } else if hit(Modifiers::NONE, Key::Backspace) && !doc.backspace() {
        // Not in the indentation: give the key back to the text box.
        ui.input_mut(|i| {
            i.events.push(Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
        });
    } else if doc.anchor == doc.cursor {
        // Copy or cut with nothing selected takes the whole line.
        let ev = ui.input_mut(|i| {
            let p = i
                .events
                .iter()
                .position(|e| matches!(e, Event::Copy | Event::Cut))?;
            Some(i.events.remove(p))
        });
        match ev {
            Some(Event::Copy) => clip = Some(doc.line_text()),
            Some(_) => clip = Some(doc.delete_lines()),
            None => {}
        }
    }
    if let Some(c) = clip {
        ui.ctx().copy_text(c)
    }
    if doc == before {
        return false;
    }
    let changed = doc.text != *text;
    *text = doc.text;
    state.cursor.set_char_range(Some(CCursorRange::two(
        CCursor::new(char_at(text, doc.anchor)),
        CCursor::new(char_at(text, doc.cursor)),
    )));
    egui::TextEdit::store_state(ui.ctx(), id, state);
    ui.ctx().request_repaint();
    changed
}

/// Put the text cursor somewhere, as a byte offset, and give the text box focus.
pub fn place(ui: &Ui, id: Id, text: &str, byte: usize) {
    let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(char_at(
            text,
            byte.min(text.len()),
        )))));
    egui::TextEdit::store_state(ui.ctx(), id, state);
    ui.memory_mut(|m| m.request_focus(id));
}

#[cfg(test)]
mod tests {
    use super::*;
    /// `[` and `]` mark the selection's anchor and cursor; `|` an empty selection.
    fn doc(s: &str) -> Doc {
        if let Some(i) = s.find('|') {
            return Doc::new(&s.replacen('|', "", 1), i, i);
        }
        let a = s.find('[').unwrap();
        let t = s.replacen('[', "", 1);
        let c = t.find(']').unwrap();
        Doc::new(&t.replacen(']', "", 1), a, c)
    }
    fn show(d: &Doc) -> String {
        let mut t = d.text.clone();
        if d.anchor == d.cursor {
            t.insert(d.cursor, '|')
        } else if d.anchor < d.cursor {
            t.insert(d.cursor, ']');
            t.insert(d.anchor, '[')
        } else {
            t.insert(d.anchor, ']');
            t.insert(d.cursor, '[')
        }
        t
    }
    fn run(s: &str, f: impl FnOnce(&mut Doc)) -> String {
        let mut d = doc(s);
        f(&mut d);
        show(&d)
    }

    #[test]
    fn moving_lines() {
        assert_eq!(
            run("a\nb|b\nc", |d| {
                d.move_lines(true);
            }),
            "b|b\na\nc"
        );
        assert_eq!(
            run("a\nb|b\nc", |d| {
                d.move_lines(false);
            }),
            "a\nc\nb|b"
        );
        assert_eq!(
            run("a|\nb", |d| {
                d.move_lines(true);
            }),
            "a|\nb"
        );
        assert_eq!(
            run("a\nb|", |d| {
                d.move_lines(false);
            }),
            "a\nb|"
        );
        // Two lines at once; the selection ending at the start of a line leaves that line alone.
        assert_eq!(
            run("x\n[a\nb\n]c", |d| {
                d.move_lines(true);
            }),
            "[a\nb\n]x\nc"
        );
        assert_eq!(
            run("é\nü|日", |d| {
                d.move_lines(true);
            }),
            "ü|日\né"
        );
    }
    #[test]
    fn copying_and_deleting_lines() {
        assert_eq!(run("a|b\nc", |d| d.copy_lines(false)), "ab\na|b\nc");
        assert_eq!(run("a|b\nc", |d| d.copy_lines(true)), "a|b\nab\nc");
        assert_eq!(
            run("a\nb|b\nc", |d| {
                d.delete_lines();
            }),
            "a\nc|"
        );
        assert_eq!(
            run("a\nbb|", |d| {
                d.delete_lines();
            }),
            "a|"
        );
        assert_eq!(
            run("only|", |d| {
                d.delete_lines();
            }),
            "|"
        );
    }
    #[test]
    fn comments() {
        assert_eq!(
            run("    [a\n\n      b]", |d| {
                d.toggle_comment();
            }),
            "    // [a\n\n    //   b]"
        );
        assert_eq!(
            run("    // a|\n", |d| {
                d.toggle_comment();
            }),
            "    a|\n"
        );
        assert_eq!(
            run("//a|", |d| {
                d.toggle_comment();
            }),
            "a|"
        );
    }
    #[test]
    fn indenting() {
        assert_eq!(run("ab|", |d| d.indent()), "ab  |");
        assert_eq!(run("[a\n\nb]", |d| d.indent()), "    [a\n\n    b]");
        assert_eq!(run("      a|", |d| d.outdent()), "  a|");
        assert_eq!(
            run("  |  a", |d| {
                d.backspace();
            }),
            "|  a"
        );
        assert_eq!(
            run("        |a", |d| {
                d.backspace();
            }),
            "    |a"
        );
    }
    #[test]
    fn new_lines_keep_indentation() {
        assert_eq!(
            run("    let a = 1;|", |d| d.newline()),
            "    let a = 1;\n    |"
        );
        assert_eq!(run("fn a() {|}", |d| d.newline()), "fn a() {\n    |\n}");
        assert_eq!(run("  if x {|", |d| d.newline()), "  if x {\n      |");
        assert_eq!(run("  a|b\nc", |d| d.open_line(false)), "  ab\n  |\nc");
        assert_eq!(run("  a|b", |d| d.open_line(true)), "  |\n  ab");
    }
    #[test]
    fn home_and_select_line() {
        assert_eq!(run("  ab|", |d| d.home(false)), "  |ab");
        assert_eq!(run("  |ab", |d| d.home(false)), "|  ab");
        assert_eq!(run("a\nb|c\nd", |d| d.select_line()), "a\n[bc\n]d");
        assert_eq!(run("a\n[bc\n]d\ne", |d| d.select_line()), "a\n[bc\nd\n]e");
    }
}
