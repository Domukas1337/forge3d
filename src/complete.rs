//! Suggestions while typing in the Script Editor.

use crate::{
    api,
    highlight::{self, pieces, Kind},
    theme,
};
use eframe::egui::{
    self, pos2,
    text::{CCursor, CCursorRange},
    Align, EventFilter, Id, Key, Modifiers, Pos2, Rect, RichText, Sense, Ui,
};

/// One suggestion.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    /// What gets written.
    insert: String,
    /// Put the text cursor between the brackets.
    inside: bool,
    note: &'static str,
}

/// Words the engine gives every script, besides its functions.
const WORDS: &str = "\
    this transform gameObject rigidbody light renderer collider camera audio controller \
    particles Input Time Debug GameObject Mathf Random Vector3 Quaternion Color Physics \
    SceneManager Application PlayerPrefs Screen Cursor GUI Camera AudioSource RenderSettings \
    KeyCode ForceMode Space CursorLockMode";

/// Names behind a dot that aren't in the documentation list.
const CHOICES: [(&str, &str); 4] = [
    ("ForceMode", "Force Impulse Acceleration VelocityChange"),
    ("Space", "Self World"),
    ("CursorLockMode", "None Locked"),
    (
        "KeyCode",
        "Space Return Escape Tab Backspace LeftShift LeftControl LeftAlt \
        UpArrow DownArrow LeftArrow RightArrow \
        A B C D E F G H I J K L M N O P Q R S T U V W X Y Z \
        Alpha0 Alpha1 Alpha2 Alpha3 Alpha4 Alpha5 Alpha6 Alpha7 Alpha8 Alpha9",
    ),
];

/// Names that are always a vector or a colour.
const VECTORS: &str = " \
    point normal localEulerAngles lossyScale angularVelocity center size gravity down left \
    back endColor position localPosition eulerAngles localScale forward right up velocity \
    color emission mousePosition zero one normalized ";
const KEYWORDS: &str =
    "let const fn if else switch while loop for in break continue return true false";

fn has(list: &str, w: &str) -> bool {
    list.split(' ').any(|x| x == w)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The suggestions found so far.
struct List {
    out: Vec<Item>,
    brackets: bool,
}

impl List {
    fn add(&mut self, name: &str, insert: String, inside: bool, note: &'static str) {
        if !self
            .out
            .iter()
            .any(|i| i.name == name && i.insert == insert)
        {
            self.out.push(Item {
                name: name.into(),
                insert,
                inside,
                note,
            })
        }
    }

    fn word(&mut self, name: &str, note: &'static str) {
        self.add(name, name.into(), false, note)
    }

    fn function(&mut self, name: &str, params: bool, note: &'static str) {
        // Brackets that are already there are kept.
        let b = if self.brackets { "" } else { "()" };
        self.add(name, format!("{name}{b}"), params && !self.brackets, note)
    }

    fn api(&mut self, owner: &str) {
        for e in api::owner(owner) {
            match e.params() {
                Some(p) => self.function(e.name(), p, "engine function"),
                None => self.word(e.name(), "engine"),
            }
        }
    }

    fn words(&mut self, names: &str) {
        for n in names.split(' ') {
            self.word(n, "engine")
        }
    }
}

/// Suggestions for the word that ends at byte `at`, and where that word starts. `asked` means
/// Ctrl+Space.
pub fn suggest(src: &str, at: usize, asked: bool) -> Option<(usize, Vec<Item>)> {
    let before = &src[..at];
    if src[at..].starts_with(is_word) {
        return None;
    } // in the middle of a word
    let start = before.trim_end_matches(is_word).len();
    let typed = &src[start..at];
    // Inside a comment, text or a number there is nothing to suggest. Checked on the code so far,
    // since
    // that is what the cursor is in.
    let probe = format!("{before}~");
    let done = pieces(&probe);
    if matches!(done.last()?.0, Kind::Comment | Kind::Text)
        || typed.starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let code: Vec<(Kind, &str)> = pieces(&src[..start])
        .into_iter()
        .filter(|p| p.0 != Kind::Comment && !p.1.trim().is_empty())
        .collect();
    let all: Vec<(Kind, &str)> = pieces(src)
        .into_iter()
        .filter(|p| p.0 != Kind::Comment && !p.1.trim().is_empty())
        .collect();
    let name = |p: Option<&(Kind, &'_ str)>| {
        p.is_some_and(|p| {
            p.0 != Kind::Text && p.1.starts_with(|c: char| c.is_alphabetic() || c == '_')
        })
    };
    let last = code.last().map_or("", |p| p.1);
    let mut list = List {
        out: vec![],
        brackets: src[at..].starts_with('('),
    };

    // The script's own variables (top level) and functions, wherever they are in the file.
    let mut fields: Vec<&str> = vec![];
    let mut fns: Vec<(&str, bool)> = vec![];
    let mut depth = 0;
    for (i, p) in all.iter().enumerate() {
        match p.1 {
            "{" => depth += 1,
            "}" => depth -= 1,
            "let" | "const" if depth == 0 && name(all.get(i + 1)) => {
                // Not the line being typed: that variable doesn't exist yet.
                let offset = all[i + 1].1.as_ptr() as usize - src.as_ptr() as usize;
                let own = offset < at && !src[offset..at].contains([';', '\n']);
                if !own {
                    fields.push(all[i + 1].1)
                }
            }
            "fn" if name(all.get(i + 1)) => {
                fns.push((all[i + 1].1, all.get(i + 3).is_some_and(|p| p.1 != ")")))
            }
            "this"
                if all.get(i + 1).is_some_and(|p| p.1 == ".")
                    && name(all.get(i + 2))
                    && all.get(i + 3).is_some_and(|p| p.1 == "=")
                    && all.get(i + 4).is_some_and(|p| p.1 != "=") =>
            {
                let offset = all[i + 2].1.as_ptr() as usize - src.as_ptr() as usize;
                if offset != start {
                    fields.push(all[i + 2].1)
                }
            }
            _ => {}
        }
    }

    if last == "." {
        let n = code.len();
        if n > 1 && code[n - 2].1 == "." {
            return None;
        } // a range, 0..n
        let owner = n.checked_sub(2).map_or("", |i| code[i].1);
        match owner {
            "this" => {
                for f in fields {
                    list.word(f, "variable")
                }
            }
            o if CHOICES.iter().any(|c| c.0 == o) => {
                for c in CHOICES {
                    if c.0 == o {
                        list.words(c.1)
                    }
                }
            }
            o if !api::owner(o).is_empty() => list.api(o),
            o if has(VECTORS, o) => list.api("vector"),
            // Something we can't work out: anything an object could have, once a letter is typed.
            _ if typed.is_empty() && !asked => return None,
            _ => {
                for o in [
                    "gameObject",
                    "transform",
                    "rigidbody",
                    "light",
                    "renderer",
                    "collider",
                    "camera",
                    "audio",
                    "controller",
                    "particles",
                    "script",
                    "vector",
                ] {
                    list.api(o)
                }
            }
        }
    } else if last == "fn" {
        for c in api::owner("fn") {
            let insert = if list.brackets { c.name() } else { c.sig };
            if !fns.iter().any(|f| c.name() == f.0) {
                list.add(c.name(), insert.into(), false, "called by the engine")
            }
        }
    } else {
        if matches!(last, "let" | "const" | "for") || typed.is_empty() && !asked {
            return None;
        }

        // What can be seen from here: one list of names for each open { }.
        let mut scopes: Vec<Vec<&str>> = vec![vec![]];
        let (mut pending, mut coming): (Vec<&str>, Vec<&str>) = (vec![], vec![]);
        let (mut in_fn, mut params) = (None, false);
        for (i, p) in code.iter().enumerate() {
            let prev = i.checked_sub(1).map_or("", |j| code[j].1);
            match p.1 {
                "fn" => {
                    in_fn = in_fn.or(Some(scopes.len()));
                    params = true
                }

                // Being typed: the names in a function's own brackets are new ones.
                ")" if params => params = false,
                "{" => {
                    scopes.last_mut()?.append(&mut pending);
                    scopes.push(std::mem::take(&mut coming))
                }
                "}" => {
                    pending.clear();
                    if scopes.len() > 1 {
                        scopes.pop();
                    }
                    if in_fn == Some(scopes.len()) {
                        in_fn = None
                    }
                }
                ";" => scopes.last_mut()?.append(&mut pending),
                _ if name(Some(p)) => match prev {
                    "let" | "const" => {
                        scopes.last_mut()?.append(&mut pending);
                        pending.push(p.1)
                    }
                    "for" => coming.push(p.1),
                    "(" | "," if params => coming.push(p.1),
                    // for (item, index) in list
                    "(" if i > 1 && matches!(code[i - 2].1, "for" | "catch") => coming.push(p.1),
                    "," if i > 3 && code[i - 4].1 == "for" => coming.push(p.1),
                    _ => {}
                },
                _ => {}
            }
        }
        if params {
            return None;
        }

        // Nearest first. At the top level the only names are the script's variables.
        for v in scopes.iter().rev().flat_map(|s| s.iter().rev()) {
            if in_fn.is_none() {
                list.word(v, "variable")
            }
        }
        if let Some(f) = in_fn {
            for v in scopes[f.min(scopes.len())..]
                .iter()
                .rev()
                .flat_map(|s| s.iter().rev())
            {
                list.word(v, "variable")
            }

            // Functions reach the script's variables through `this`.
            for v in &fields {
                list.add(v, format!("this.{v}"), false, "this.variable")
            }
        }
        for (f, p) in &fns {
            if !api::owner("fn").iter().any(|c| c.name() == *f) {
                list.function(f, *p, "function")
            }
        }
        list.words(WORDS);
        list.api("");
        for k in KEYWORDS.split(' ') {
            list.word(k, "keyword")
        }
    }

    // Names that start with what was typed. An exact match goes first, then the same capital
    // letters.
    let low = typed.to_lowercase();
    let mut out = list.out;
    out.retain(|i| i.name.to_lowercase().starts_with(&low));
    out.sort_by_key(|i| (i.name != typed, !i.name.starts_with(typed)));
    if out.iter().all(|i| i.insert == typed) {
        return None;
    }
    Some((start, out))
}

/// The box of suggestions for one open script.
#[derive(Default)]
pub struct Popup {
    items: Vec<Item>,
    start: usize,
    end: usize,
    pick: usize,
    moved: bool,
    area: Option<Rect>,
    spot: Option<Rect>,
    clicked: bool,
}

impl Popup {
    pub fn close(&mut self) {
        *self = Self::default()
    }

    fn open(&self) -> bool {
        !self.items.is_empty()
    }

    /// Call before the text box, so it doesn't see the keys used here. Returns true if Ctrl+Space
    /// was pressed.
    pub fn keys(&mut self, ui: &Ui, id: Id, text: &mut String) -> bool {
        let focus = ui.memory(|m| m.has_focus(id));
        let asked = focus && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space));
        if self.open() && (focus || self.clicked) {
            let mut accept = std::mem::take(&mut self.clicked);
            if focus {
                let plain = ui.input(|i| i.modifiers.is_none());
                let hit = |k| plain && ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
                let n = self.items.len();
                if hit(Key::ArrowDown) {
                    self.pick = (self.pick + 1) % n;
                    self.moved = true
                }
                if hit(Key::ArrowUp) {
                    self.pick = (self.pick + n - 1) % n;
                    self.moved = true
                }
                if hit(Key::Escape) {
                    self.close();
                    return asked;
                }

                // Finished typing the whole word? Then Enter is just a new line.
                let whole = !self.moved
                    && text.get(self.start..self.end)
                        == Some(self.items[self.pick].insert.as_str());
                accept |= hit(Key::Tab) || !whole && hit(Key::Enter);
            }
            if accept {
                self.accept(ui, id, text)
            }
        }
        asked
    }

    fn accept(&mut self, ui: &Ui, id: Id, text: &mut String) {
        let item = self.items[self.pick].clone();
        if text.get(self.start..self.end).is_some() {
            text.replace_range(self.start..self.end, &item.insert);
            let end = self.start + item.insert.len() - item.inside as usize;
            let c = CCursor::new(text[..end].chars().count());
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::one(c)));
            egui::TextEdit::store_state(ui.ctx(), id, state);
            ui.memory_mut(|m| m.request_focus(id));
        }
        self.close();
    }

    /// Call after the text box. `cursor` is where the text cursor is, as a character number and on
    /// screen.
    pub fn show(
        &mut self,
        ui: &Ui,
        id: Id,
        text: &str,
        changed: bool,
        asked: bool,
        cursor: Option<(usize, Rect)>,
    ) {
        let over = self
            .area
            .zip(ui.input(|i| i.pointer.interact_pos()))
            .is_some_and(|(a, p)| a.contains(p));
        // A click on the box takes focus from the text for a moment.
        if !ui.memory(|m| m.has_focus(id)) && !over {
            return self.close();
        }
        if let Some((index, _)) = cursor {
            let at = text.char_indices().nth(index).map_or(text.len(), |c| c.0);
            if changed || asked {
                self.close();
                if let Some((start, items)) = suggest(text, at, asked) {
                    (self.items, self.start, self.end) = (items, start, at)
                }
            } else if at != self.end {
                self.close()
            }
        }
        if !self.open() {
            return;
        }

        // Let Escape close the box instead of leaving the text.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
        // Without focus there is no cursor, so stay where it last was until the click is over.
        if let Some((_, r)) = cursor {
            self.spot = Some(r)
        }
        let Some(at) = self.spot else { return };
        const ROW: f32 = 18.0;
        let size = egui::vec2(300.0, ROW * self.items.len().min(8) as f32 + 20.0);
        let screen = ui.ctx().screen_rect();
        let y = if at.bottom() + size.y + 4.0 > screen.bottom() {
            at.top() - size.y - 4.0
        } else {
            at.bottom() + 2.0
        };
        let mut chosen = None;
        let r = egui::Area::new(id.with("suggestions"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(at.left(), y))
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(theme::FIELD)
                    .stroke(egui::Stroke::new(1.0_f32, theme::BRIGHT))
                    .show(ui, |ui| {
                        ui.set_width(size.x);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        egui::ScrollArea::vertical()
                            .max_height(ROW * 8.0)
                            .min_scrolled_height(ROW * 8.0)
                            .show(ui, |ui| {
                                for (i, it) in self.items.iter().enumerate() {
                                    let (r, resp) = ui.allocate_exact_size(
                                        egui::vec2(size.x, ROW),
                                        Sense::click(),
                                    );
                                    if i == self.pick {
                                        ui.painter().rect_filled(r, 0.0, theme::SELECT);
                                    } else if resp.hovered() {
                                        ui.painter().rect_filled(r, 0.0, theme::HOVER);
                                    }
                                    let write = |p: Pos2, a, t: &str, size, c| {
                                        ui.painter()
                                            .with_clip_rect(r.intersect(ui.clip_rect()))
                                            .text(p, a, t, egui::FontId::monospace(size), c);
                                    };
                                    let kind = if it.note.contains("function")
                                        || it.note.contains("called")
                                    {
                                        Kind::Function
                                    } else if it.note == "keyword" {
                                        Kind::Keyword
                                    } else if it.note == "engine" {
                                        Kind::Engine
                                    } else {
                                        Kind::Plain
                                    };
                                    write(
                                        r.left_center() + egui::vec2(6.0, 0.0),
                                        egui::Align2::LEFT_CENTER,
                                        &it.insert,
                                        12.0,
                                        highlight::color(kind),
                                    );
                                    write(
                                        r.right_center() - egui::vec2(8.0, 0.0),
                                        egui::Align2::RIGHT_CENTER,
                                        it.note,
                                        10.0,
                                        theme::DIM,
                                    );
                                    if i == self.pick && (self.moved || changed) {
                                        ui.scroll_to_rect(r, None::<Align>)
                                    }
                                    if resp.clicked() {
                                        chosen = Some(i)
                                    }
                                }
                            });
                        ui.label(
                            RichText::new(" Tab or Enter: use   Esc: close")
                                .small()
                                .color(theme::DIM),
                        );
                    });
            });
        self.area = Some(r.response.rect);
        // Used at the start of the next frame, before the text is drawn.
        if let Some(i) = chosen {
            (self.pick, self.clicked) = (i, true);
            ui.ctx().request_repaint()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// `|` marks the text cursor.
    fn at(s: &str) -> Vec<Item> {
        let i = s.find('|').unwrap();
        suggest(&s.replacen('|', "", 1), i, false).map_or(vec![], |r| r.1)
    }

    fn inserts(s: &str) -> Vec<String> {
        at(s).into_iter().map(|i| i.insert).collect()
    }

    #[test]
    fn variables_and_functions_are_suggested() {
        assert_eq!(inserts("fn Update() { let health = 1; hea| }"), ["health"]);
        assert_eq!(inserts("fn a(target) { tar| }"), ["target"]);
        assert_eq!(inserts("fn a() { for enemy in 0..3 { ene| } }"), ["enemy"]);
        assert_eq!(inserts("fn a() { for (item, idx) in x { id| } }"), ["idx"]);
        assert_eq!(
            inserts("fn Update() { jum| }\nfn jumpHigh(x) {}\nfn jumpLow() {}"),
            ["jumpHigh()", "jumpLow()"]
        );
        // The cursor goes inside the brackets only if there is something to fill in.
        assert_eq!(
            at("fn Update() { jum| }\nfn jumpHigh(x) {}\nfn jumpLow() {}")
                .iter()
                .map(|i| i.inside)
                .collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(inserts("fn f() { hel|(1) } fn helper(x) {}"), ["helper"]);
        assert_eq!(inserts("fn f() { let Speed = 1; spe| }"), ["Speed"]);
    }

    #[test]
    fn script_variables_go_through_this() {
        assert_eq!(
            inserts("let speed = 9.0;\nfn Update() { spe| }"),
            ["this.speed"]
        );
        assert_eq!(
            inserts("let speed = 9.0;\nfn Update() { this.s| }"),
            ["speed"]
        );
        assert_eq!(
            inserts("fn Start() { this.hits = 0; }\nfn Update() { this.hi| }"),
            ["hits"]
        );
        assert_eq!(inserts("let speed = 9.0;\nlet twice = spe|"), ["speed"]);
    }

    #[test]
    fn names_out_of_reach_are_left_out() {
        assert!(inserts("fn a() { let secret = 1; }\nfn b() { sec| }").is_empty());
        assert!(inserts("fn a() { if true { let inner = 1; } inn| }").is_empty());
        assert!(inserts("fn a() { let health = hea| }").is_empty());
        assert!(inserts("fn a() { let val| }").is_empty()); // naming something new
        assert!(inserts("fn a(tra| ) {}").is_empty());
    }

    #[test]
    fn engine_names_follow_the_dot() {
        assert_eq!(inserts("fn a() { Input.GetKeyD| }"), ["GetKeyDown()"]);
        assert_eq!(inserts("fn a() { transform.position.m| }"), ["magnitude"]);
        assert_eq!(inserts("fn Fix|"), ["FixedUpdate()"]);
        assert_eq!(inserts("fn a() { Time.| }")[..2], ["deltaTime", "time"]);
        assert_eq!(inserts("fn a() { ForceMode.Imp| }"), ["Impulse"]);
        assert_eq!(inserts("fn OnTriggerEn|"), ["OnTriggerEnter(other)"]);
        assert!(inserts("fn a() { for i in 0..| }").is_empty());
    }

    #[test]
    fn quiet_in_comments_and_text() {
        for s in [
            "// tra|",
            "let a = \"tra|\";",
            "fn a() { /* tra| */ }",
            "let a = 1|",
        ] {
            assert!(inserts(s).is_empty(), "{s}")
        }
    }

    #[test]
    fn any_cursor_place_is_safe() {
        let src =
            "let s = \"é日\"; fn f(a, b) { this.x = 1; for (i, j) in s { if a { f( } } } } /* ü";
        for (i, _) in src.char_indices().chain([(src.len(), ' ')]) {
            for asked in [true, false] {
                suggest(src, i, asked);
                suggest(&src[..i], i, asked);
            }
        }
    }
}
